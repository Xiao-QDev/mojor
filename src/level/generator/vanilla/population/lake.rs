//! `LakeFeature`（`world/level/levelgen/feature/LakeFeature.cpp`）与
//! `RandomLevelSource::postProcess` 里的水/岩浆湖分支。
//!
//! 湖用 16×16×8 的布尔掩码描述：3..6 个椭球体叠加出湖形，掩码下半（y<4）
//! 填湖块，上半（y>=4）填 `edge`（原版两处构造都传空气）。写入前先验证掩码
//! 边界：上半不能再挨着液体（否则会漏进旁边的水/岩浆），下半必须是实心方块
//! 或湖块本身。写完把湖上方的泥土转草，岩浆湖再把边界实心方块换成石头封口。
//!
//! 与洞穴一样，写入不更新光照和高度图（`BlockSource::setBlockNoUpdate`）。

use crate::level::generator::blocks::{AIR, DIRT, GRASS, STILL_LAVA, STILL_WATER, STONE};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::material;
use crate::level::generator::world::GenWorld;

/// 沙漠：`postProcess` 里跳过 `nextInt(4)`，直接走岩浆湖分支
const DESERT: u8 = 2;
/// 沙漠丘陵，同上
const DESERT_HILLS: u8 = 17;

/// 湖掩码大小：16×16 列 × 8 层
const LAKE_CELLS: usize = 16 * 16 * 8;

/// 掩码下标，与源码 `(x * 16 + z) * 8 + y` 一致
#[inline]
fn index(x: usize, y: usize, z: usize) -> usize {
    (x * 16 + z) * 8 + y
}

/// `LakeFeature::_check`：自身不在湖里、但六邻域有一个在湖里
fn is_edge(x: usize, y: usize, z: usize, lake: &[bool; LAKE_CELLS]) -> bool {
    !lake[index(x, y, z)]
        && ((x < 15 && lake[index(x + 1, y, z)])
            || (x > 0 && lake[index(x - 1, y, z)])
            || (z < 15 && lake[index(x, y, z + 1)])
            || (z > 0 && lake[index(x, y, z - 1)])
            || (y < 7 && lake[index(x, y + 1, z)])
            || (y > 0 && lake[index(x, y - 1, z)]))
}

/// `LakeFeature::place`：在 `pos` 处尝试挖一个湖，成功返回 true。
///
/// `pos` 是湖的中心上方（源码里已加上 `nextInt(9)+3` 的偏移），
/// 先沿 y 向下找到第一个非空气方块，再往下退 4 格作为掩码原点。
pub fn place(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    block: u8,
    edge: u8,
    random: &mut McpeRandom,
) -> bool {
    let (ox, mut oy, oz) = (pos.0 - 8, pos.1, pos.2 - 8);
    while oy > 0 && world.is_empty_block(ox, oy, oz) {
        oy -= 1;
    }
    oy -= 4;

    let mut lake = [false; LAKE_CELLS];
    let ellipsoids = random.next_int(4) + 4;
    for _ in 0..ellipsoids {
        let size_x = random.next_float() * 6.0 + 3.0;
        let size_y = random.next_float() * 4.0 + 2.0;
        let size_z = random.next_float() * 6.0 + 3.0;
        let half_x = size_x / 2.0;
        let half_y = size_y / 2.0;
        let half_z = size_z / 2.0;
        let center_x = random.next_float() * (16.0 - size_x - 2.0 + 1.0 + half_x);
        let center_y = random.next_float() * (8.0 - size_y - 4.0 + 2.0 + half_y);
        let center_z = random.next_float() * (16.0 - size_z - 2.0 + 1.0 + half_z);
        for x in 1..15usize {
            for z in 1..15usize {
                for y in 1..7usize {
                    let dx = (x as f32 - center_x) / half_x;
                    let dy = (y as f32 - center_y) / half_y;
                    let dz = (z as f32 - center_z) / half_z;
                    if dx * dx + dy * dy + dz * dz < 1.0 {
                        lake[index(x, y, z)] = true;
                    }
                }
            }
        }
    }

    // 边界校验：上半不能挨液体，下半不能露出空气
    for x in 0..16usize {
        for z in 0..16usize {
            for y in 0..8usize {
                if !is_edge(x, y, z, &lake) {
                    continue;
                }
                let (wx, wy, wz) = (ox + x as i32, oy + y as i32, oz + z as i32);
                let id = world.block(wx, wy, wz);
                if y >= 4 && material::is_liquid(id) {
                    return false;
                }
                if y < 4 && !material::is_material_solid(id) && id != block {
                    return false;
                }
            }
        }
    }

    // 填湖：下半湖块、上半 edge（空气）
    for x in 0..16usize {
        for z in 0..16usize {
            for y in 0..8usize {
                if !lake[index(x, y, z)] {
                    continue;
                }
                let id = if y >= 4 { edge } else { block };
                let (wx, wy, wz) = (ox + x as i32, oy + y as i32, oz + z as i32);
                world.set_block(wx, wy, wz, id);
                world.set_meta(wx, wy, wz, 0);
            }
        }
    }

    // 湖面上方若盖着泥土且见得到天空，把泥土转成草
    for x in 0..16usize {
        for z in 0..16usize {
            for y in 4..8usize {
                if !lake[index(x, y, z)] {
                    continue;
                }
                let (wx, wy, wz) = (ox + x as i32, oy + y as i32, oz + z as i32);
                if world.block(wx, wy - 1, wz) == DIRT && world.sky_light(wx, wy, wz) > 0 {
                    world.set_block(wx, wy - 1, wz, GRASS);
                    world.set_meta(wx, wy - 1, wz, 0);
                }
            }
        }
    }

    // 岩浆湖：边界上暴露的实心方块换成石头封口。
    // y<4 短路不消耗随机数，y>=4 每格无条件抽一次 nextInt(2)。
    if material::is_lava(block) {
        for x in 0..16usize {
            for z in 0..16usize {
                for y in 0..8usize {
                    if !is_edge(x, y, z, &lake) {
                        continue;
                    }
                    if !(y < 4 || random.next_int(2) != 0) {
                        continue;
                    }
                    let (wx, wy, wz) = (ox + x as i32, oy + y as i32, oz + z as i32);
                    if material::is_material_solid(world.block(wx, wy, wz)) {
                        world.set_block(wx, wy, wz, STONE);
                        world.set_meta(wx, wy, wz, 0);
                    }
                }
            }
        }
    }

    true
}

/// `RandomLevelSource::postProcess` 的湖泊分支（`RandomLevelSource.cpp:340-368`）。
///
/// 随机源是线程私有的 `td->random`：先按世界种子抽两个奇数比例，
/// 再用 `世界种子 ^ (cx*xScale + cz*zScale)` 播种。沙漠（含丘陵）直接走
/// 岩浆湖；其余群系 3/4 概率尝试岩浆湖、1/4 概率尝试水湖。
pub fn apply(world: &mut GenWorld, chunk_x: i32, chunk_z: i32, level_seed: u32) {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    let mut random = McpeRandom::new(super::post_process_seed(level_seed, chunk_x, chunk_z));

    let biome_id = world.biome(base_x + 15, base_z + 15);
    let desert = biome_id == DESERT || biome_id == DESERT_HILLS;
    if desert || random.next_int(4) != 0 {
        if random.next_int(8) == 0 {
            let dx = random.next_int(9) as i32 + 3;
            // C++ 参数先求值：nextInt(120) 在里层
            let y_limit = random.next_int(120);
            let y = random.next_int(y_limit + 8) as i32;
            let dz = random.next_int(9) as i32 + 3;
            if y > 59 && (y <= 63 || random.next_int(10) == 0) {
                place(
                    world,
                    (base_x + dx, y, base_z + dz),
                    STILL_LAVA,
                    AIR,
                    &mut random,
                );
            }
        }
    } else {
        let dx = random.next_int(9) as i32 + 3;
        let y = random.next_int(128) as i32;
        let dz = random.next_int(9) as i32 + 3;
        place(
            world,
            (base_x + dx, y, base_z + dz),
            STILL_WATER,
            AIR,
            &mut random,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::{STILL_WATER, WATER};

    /// 3×3 区块的平地：y=0..63 全是石头，指定群系
    fn flat_world(biome_id: u8) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..64 {
                            chunk.set_block(x, y, z, STONE);
                        }
                        chunk.set_biome(x, z, biome_id, 0);
                    }
                }
                chunks.insert((cx, cz), chunk);
            }
        }
        chunks
    }

    fn count(chunks: &HashMap<(i32, i32), Chunk>, id: u8) -> usize {
        let mut n = 0;
        for chunk in chunks.values() {
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        if chunk.block(x, y, z) == id {
                            n += 1;
                        }
                    }
                }
            }
        }
        n
    }

    #[test]
    fn edge_check_looks_at_six_neighbors() {
        let mut lake = [false; LAKE_CELLS];
        assert!(!is_edge(1, 1, 1, &lake), "孤立空格不是边界");
        lake[index(1, 1, 1)] = true;
        assert!(!is_edge(1, 1, 1, &lake), "湖内方块本身不算边界");
        assert!(is_edge(0, 1, 1, &lake), "x-1");
        assert!(is_edge(2, 1, 1, &lake), "x+1");
        assert!(is_edge(1, 0, 1, &lake), "y-1");
        assert!(is_edge(1, 2, 1, &lake), "y+1");
        assert!(is_edge(1, 1, 0, &lake), "z-1");
        assert!(is_edge(1, 1, 2, &lake), "z+1");
        assert!(!is_edge(1, 1, 3, &lake), "隔一格不相邻");
    }

    #[test]
    fn water_lake_carves_a_pool() {
        let mut chunks = flat_world(1);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(12345);
            assert!(place(&mut world, (8, 70, 8), STILL_WATER, AIR, &mut random));
        }
        let water = count(&chunks, STILL_WATER);
        assert!(water > 0, "平地上没挖出水池");
        // 4 层深的湖不会超过 16×16×4 个水方块
        assert!(water < 16 * 16 * 4, "水量异常: {water}");
        assert_eq!(count(&chunks, WATER), 0, "源码只写静止水");
    }

    #[test]
    fn lava_lake_places_lava_and_seals_edges() {
        let mut chunks = flat_world(1);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(999);
            assert!(place(&mut world, (8, 70, 8), STILL_LAVA, AIR, &mut random));
        }
        assert!(count(&chunks, STILL_LAVA) > 0, "没有岩浆");
        assert_eq!(count(&chunks, STILL_WATER), 0, "岩浆湖不应出现水");
    }

    /// 3×3 区块的平地：`top` 是 y=63 的方块，下面是石头，指定群系
    fn flat_world_with_top(biome_id: u8, top: u8) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..63 {
                            chunk.set_block(x, y, z, STONE);
                        }
                        chunk.set_block(x, 63, z, top);
                        chunk.set_biome(x, z, biome_id, 0);
                    }
                }
                chunks.insert((cx, cz), chunk);
            }
        }
        chunks
    }

    /// 与 `/tmp/lakeref` 相同的遍历顺序（cx,cz,x,z,y）做 FNV-1a
    fn fnv_world(chunks: &HashMap<(i32, i32), Chunk>) -> u64 {
        let mut h = 1_469_598_103_934_665_603u64;
        for cx in -1..=1 {
            for cz in -1..=1 {
                let chunk = &chunks[&(cx, cz)];
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            h ^= chunk.block(x, y, z) as u64;
                            h = h.wrapping_mul(1_099_511_628_211);
                        }
                    }
                }
            }
        }
        h
    }

    fn run(seed: u32, biome_id: u8, top: u8) -> (u64, usize, usize) {
        let mut chunks = flat_world_with_top(biome_id, top);
        {
            let mut world = GenWorld::new(&mut chunks);
            apply(&mut world, 0, 0, seed);
        }
        (
            fnv_world(&chunks),
            count(&chunks, STILL_WATER),
            count(&chunks, STILL_LAVA),
        )
    }

    /// 黄金向量来自 `/tmp/lakeref.cpp`（真源码 `LakeFeature.cpp` + `RandomLevelSource.cpp`
    /// 的 postProcess 湖泊分支，只把世界换成平坦 3×3 区块）。
    #[test]
    fn matches_source_reference() {
        // 平原，石头顶：0/2/15 有水湖，1/3 没有湖
        for (seed, hash, water) in [
            (0u32, 0x9960_2f96_96b4_7aa0u64, 282usize),
            (1, 0xea3e_ace5_941d_4383, 0),
            (2, 0x1f5f_e045_3e4d_dbb8, 207),
            (15, 0x35ae_da4d_c3fd_1955, 154),
            (999, 0xbb4d_9eaa_5656_6d70, 124),
        ] {
            let (h, w, l) = run(seed, 1, STONE);
            assert_eq!(h, hash, "seed {seed} 方块哈希");
            assert_eq!(w, water, "seed {seed} 水量");
            assert_eq!(l, 0, "seed {seed} 不应有岩浆");
        }

        // 沙漠：seed 249 出岩浆湖
        let (h, w, l) = run(249, DESERT, STONE);
        assert_eq!(h, 0x5287_02d5_1eb1_30f1, "沙漠 lava 哈希");
        assert_eq!((w, l), (0, 177), "沙漠只出岩浆");

        // 泥土顶：只影响湖区边缘的地表，哈希同样来自参考实现
        let (h, w, _) = run(0, 1, DIRT);
        assert_eq!(h, 0x35c8_53b1_8a40_6706, "泥土顶 seed 0");
        assert_eq!(w, 282);
        let (h, w, _) = run(2, 1, DIRT);
        assert_eq!(h, 0x7509_6369_2533_657e, "泥土顶 seed 2");
        assert_eq!(w, 207);
    }

    #[test]
    fn apply_is_deterministic() {
        for seed in 0..16u32 {
            let mut a = flat_world(1);
            {
                let mut world = GenWorld::new(&mut a);
                apply(&mut world, 0, 0, seed);
            }
            let mut b = flat_world(1);
            {
                let mut world = GenWorld::new(&mut b);
                apply(&mut world, 0, 0, seed);
            }
            assert_eq!(
                a[&(0, 0)].serialize(),
                b[&(0, 0)].serialize(),
                "seed {seed} 两次结果不同"
            );
        }
    }

    #[test]
    fn apply_places_water_lakes_on_land() {
        let mut found = false;
        for seed in 0..32u32 {
            let mut chunks = flat_world(1);
            {
                let mut world = GenWorld::new(&mut chunks);
                apply(&mut world, 0, 0, seed);
            }
            if count(&chunks, STILL_WATER) > 0 {
                found = true;
                break;
            }
        }
        assert!(found, "32 个种子里没有生成水湖");
    }

    #[test]
    fn desert_never_gets_water_lakes() {
        for seed in 0..32u32 {
            let mut chunks = flat_world(DESERT);
            {
                let mut world = GenWorld::new(&mut chunks);
                apply(&mut world, 0, 0, seed);
            }
            assert_eq!(
                count(&chunks, STILL_WATER),
                0,
                "沙漠 seed {seed} 出现了水湖"
            );
        }
    }
}
