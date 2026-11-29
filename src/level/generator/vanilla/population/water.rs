//! `RandomLevelSource::postProcess` 的两个后处理步骤：
//! * 结冰：每列 `getTopRainBlockPos` 下面一格，冷群系的静止水转冰
//! * `_fixWaterAlongEdges`：区块四条边上的第一格静止水转流动水（触发流动更新）
//!
//! 两者都不消耗随机数。

use crate::level::generator::blocks::{ICE, STILL_WATER, WATER};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::liquid;
use crate::level::generator::world::GenWorld;

/// `postProcess` 的结冰循环（`RandomLevelSource.cpp:400-410`）
pub fn freeze(world: &mut GenWorld, chunk_x: i32, chunk_z: i32) {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    for dx in 0..16 {
        for dz in 0..16 {
            let x = base_x + dx;
            let z = base_z + dz;
            let top = world.top_rain_block_y(x, z);
            let below = top - 1;
            if world.should_freeze_ignore_neighbors(x, below, z) {
                world.set_block(x, below, z, ICE);
                world.set_meta(x, below, z, 0);
            }
        }
    }
}

/// `_fixWaterAlongEdges`（`RandomLevelSource.cpp:451-485`）。
///
/// 60 个边界列（顺序照抄源码：z 方向的 x=0 列、x=1..15 的南北两格、
/// 最后 x=15 列的 z=1..15），自上而下扫描到高度图，遇到第一格静止水
/// 且它下面是实心方块时改成流动水；连续的静水只改最上面第一格。
pub fn fix_water_along_edges(
    world: &mut GenWorld,
    chunk_x: i32,
    chunk_z: i32,
    random: &mut McpeRandom,
    queue: &mut liquid::TickQueue,
) {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    let mut edge = Vec::with_capacity(60);
    for z in 0..16 {
        edge.push((0, z));
    }
    for x in 1..=15 {
        edge.push((x, 0));
        if x < 15 {
            edge.push((x, 15));
        }
    }
    for z in 1..16 {
        edge.push((15, z));
    }

    for (dx, dz) in edge {
        let x = base_x + dx;
        let z = base_z + dz;
        let height = world.heightmap(x, z) as i32;
        let mut previous_solid = true;
        for y in 0..height {
            if world.block(x, y, z) == STILL_WATER {
                if previous_solid {
                    previous_solid = false;
                    world.set_block(x, y, z, WATER);
                    world.set_meta(x, y, z, 0);
                    liquid::queue_add(world, queue, (x, y, z), WATER, 1, random);
                }
            } else {
                previous_solid = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::STONE;

    /// y<63 石头、y=63..`water_top` 水、上面空气
    fn water_world(water_top: usize, biome: u8) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..63 {
                            chunk.set_block(x, y, z, STONE);
                        }
                        for y in 63..=water_top {
                            chunk.set_block(x, y, z, STILL_WATER);
                        }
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
    fn cold_biome_freezes_water_surface() {
        let mut chunks = water_world(63, crate::level::generator::biome::ICE_PLAINS);
        {
            let mut world = GenWorld::new(&mut chunks);
            freeze(&mut world, 0, 0);
        }
        assert_eq!(chunks[&(0, 0)].block(8, 63, 8), ICE);
    }

    #[test]
    fn warm_biome_keeps_water() {
        let mut chunks = water_world(63, crate::level::generator::biome::PLAINS);
        {
            let mut world = GenWorld::new(&mut chunks);
            freeze(&mut world, 0, 0);
        }
        assert_eq!(chunks[&(0, 0)].block(8, 63, 8), STILL_WATER);
    }

    #[test]
    fn edges_turn_first_water_into_flowing() {
        let mut chunks = water_world(65, 1);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(1);
            let mut queue = liquid::TickQueue::new();
            fix_water_along_edges(&mut world, 0, 0, &mut random, &mut queue);
        }
        let chunk = &chunks[&(0, 0)];
        // 边界列：实心方块上方第一格静水转流动水
        assert_eq!(chunk.block(0, 63, 5), WATER, "x=0 边界应转流动水");
        assert_eq!(chunk.block(0, 62, 5), STONE);
        // 内部列不动
        assert_eq!(chunk.block(5, 63, 5), STILL_WATER);
        // 同一列连续水只改最下面那格
        assert_eq!(chunk.block(0, 65, 5), STILL_WATER);
    }
}
