//! `Seasons::postProcess`（`world/level/Seasons.cpp`）的积雪后处理。
//!
//! 区块生成完成后，按列在“最高挡雨方块的上方”铺 `TopSnow`：
//! * `canSnow = snowAccumulationMax > 0 && temperature < 0.15`
//! * `layers = int(snowAccumulationMin * 8)`，多数冷群系是 1 层
//! * 1/10 概率把深度提到 `min(int(max*8), layers+1)`（源码用全局 `Level::random`，
//!   无法复现其状态；这里用区块相关种子，只影响 `data`，不影响是否有雪）
//!
//! 雪只在温度 `<= RAIN_TEMP_THRESHOLD` 的群系出现；`snowAccumulation*`
//! 的取值见 [`snow_accumulation`]。

use crate::level::generator::blocks::{AIR, ICE, PACKED_ICE, SNOW_LAYER};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::{biome_config, material, post_process_seed};
use crate::level::generator::world::GenWorld;

/// `Biome::RAIN_TEMP_THRESHOLD`
const RAIN_TEMP_THRESHOLD: f32 = 0.15;

/// `(snowAccumulationMin, snowAccumulationMax)`。
///
/// 基类默认 `(0.0, 0.125)`；`setSnowAccumulation` 的显式调用见
/// `Biome::initBiomes`，变异群系（`id + 128`）由 `MutatedBiome` 复制字段。
fn snow_accumulation(id: u8) -> (f32, f32) {
    match id {
        10 | 11 | 26 => (0.125, 0.25),       // FrozenOcean / FrozenRiver / ColdBeach
        12 | 13 | 140 => (0.25, if id == 13 { 1.5 } else { 1.0 }), // Ice Plains / Ice Mountains / Ice Plains Spikes
        30 | 31 | 158 => (0.125, 0.5),       // Cold Taiga / Cold Taiga Hills / Cold Taiga M
        _ => (0.0, 0.125),
    }
}

/// `TopSnowBlock::mRecoverableLookupSet`：高草、两种花、两种蘑菇
fn is_recoverable(id: u8) -> bool {
    matches!(id, 31 | 37 | 38 | 39 | 40)
}

/// 在当前区块的所有列上执行积雪。
pub fn post_process(world: &mut GenWorld, chunk_x: i32, chunk_z: i32, seed: u32) {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    let mut random = McpeRandom::new(post_process_seed(seed, chunk_x, chunk_z));

    for dz in 0..16 {
        for dx in 0..16 {
            let x = base_x + dx;
            let z = base_z + dz;
            let biome = world.biome(x, z);
            let temperature = biome_config::get(biome).temperature;
            let (min, max) = snow_accumulation(biome);
            if max <= 0.0 || temperature >= RAIN_TEMP_THRESHOLD {
                continue;
            }

            let top = world.top_rain_block_y(x, z);
            if !(0..128).contains(&top) {
                continue;
            }
            let here = world.block(x, top, z);
            if here != AIR && !is_recoverable(here) {
                continue;
            }
            let support = world.block(x, top - 1, z);
            if support == ICE || support == PACKED_ICE {
                continue;
            }
            if !material::blocks_motion(support) {
                continue;
            }

            // 通过 `canPlaceTopSnow` 后才抽随机（源码顺序）
            let layers = (min * 8.0) as i32;
            let depth = if random.next_int(10) == 0 {
                ((max * 8.0) as i32).min(layers + 1)
            } else {
                layers
            };
            if depth <= 0 {
                continue;
            }
            let data = ((depth - 1) & 7) as u8;
            world.set_block(x, top, z, SNOW_LAYER);
            world.set_meta(x, top, z, data);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::GRASS;

    /// 平地表层：y<63 石头，y=63 草，其上空气
    fn flat_world(biome: u8) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..63 {
                            chunk.set_block(x, y, z, crate::level::generator::blocks::STONE);
                        }
                        chunk.set_block(x, 63, z, GRASS);
                        chunk.set_biome(x, z, biome, 0);
                    }
                }
                super::super::recalc_heightmap(&mut chunk);
                chunks.insert((cx, cz), chunk);
            }
        }
        chunks
    }

    #[test]
    fn cold_taiga_gets_one_snow_layer() {
        let mut chunks = flat_world(30);
        {
            let mut world = GenWorld::new(&mut chunks);
            post_process(&mut world, 0, 0, 1337);
        }
        let chunk = &chunks[&(0, 0)];
        assert_eq!(chunk.block(8, 64, 8), SNOW_LAYER, "冷针叶林草上方应有一层雪");
        assert_eq!(chunk.block(8, 63, 8), GRASS);
    }

    #[test]
    fn warm_biome_stays_clear() {
        let mut chunks = flat_world(1);
        {
            let mut world = GenWorld::new(&mut chunks);
            post_process(&mut world, 0, 0, 1337);
        }
        assert_eq!(chunks[&(0, 0)].block(8, 64, 8), AIR);
    }

    #[test]
    fn ice_plains_snow_stacks_on_snow_block() {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..63 {
                            chunk.set_block(x, y, z, crate::level::generator::blocks::STONE);
                        }
                        chunk.set_block(x, 63, z, crate::level::generator::blocks::SNOW_BLOCK);
                        chunk.set_biome(x, z, 12, 0);
                    }
                }
                super::super::recalc_heightmap(&mut chunk);
                chunks.insert((cx, cz), chunk);
            }
        }
        {
            let mut world = GenWorld::new(&mut chunks);
            post_process(&mut world, 0, 0, 1337);
        }
        assert_eq!(chunks[&(0, 0)].block(8, 64, 8), SNOW_LAYER);
    }
}
