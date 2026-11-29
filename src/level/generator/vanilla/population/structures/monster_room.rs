//! `MonsterRoomFeature`（地牢）与宝箱随机数
//! （MCPE 0.14.1 `levelgen/feature/MonsterRoomFeature.cpp`、
//! `levelgen/structure/WeighedTreasureItem.cpp`）。
//!
//! 村庄/废弃矿井/要塞/神殿尚未移植；它们与地牢使用不同的随机源，
//! 因此不影响这里的随机数序列。

use crate::level::generator::blocks::{
    AIR, CHEST, COBBLESTONE, MOB_SPAWNER, MOSSY_COBBLESTONE,
};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::material;
use crate::level::generator::world::GenWorld;

/// `WeighedTreasureItem::addChestItems` 只看随机数序列：每个条目 (权重, min, max)。
const TREASURE: [(i32, i32, i32); 6] = [(10, 1, 4), (10, 1, 1), (10, 1, 4), (10, 1, 4), (10, 1, 4), (5, 1, 1)];

/// `Math::nextInt(random, lower, upper)`：lower >= upper 时不消耗随机数
fn math_next_int(r: &mut McpeRandom, lower: i32, upper: i32) -> i32 {
    if lower >= upper {
        return lower;
    }
    lower + r.next_int((upper - lower + 1) as u32) as i32
}

/// `WeighedTreasureItem::addChestItems(random, items, container, count)`
pub fn add_chest_items(r: &mut McpeRandom, container_size: u32, count: i32) {
    add_chest_items_with(r, container_size, count, &TREASURE);
}

/// 指定权重表的版本：村庄铁匠铺等结构有自己的掉落表
pub fn add_chest_items_with(
    r: &mut McpeRandom,
    container_size: u32,
    count: i32,
    table: &[(i32, i32, i32)],
) {
    let total: i32 = table.iter().map(|t| t.0).sum();
    for _ in 0..count {
        let mut remainder = r.next_int(total as u32) as i32;
        let mut picked = None;
        for t in table.iter() {
            remainder -= t.0;
            if remainder < 0 {
                picked = Some(*t);
                break;
            }
        }
        let Some((_, lo, hi)) = picked else { continue };
        let _wanted = math_next_int(r, lo, hi);
        let _slot = r.next_int(container_size);
    }
}

fn get(world: &GenWorld, x: i32, y: i32, z: i32) -> u8 {
    world.block(x, y, z)
}

fn set(world: &mut GenWorld, x: i32, y: i32, z: i32, id: u8) {
    world.set_block(x, y, z, id);
    world.set_meta(x, y, z, 0);
}

fn is_empty(world: &GenWorld, x: i32, y: i32, z: i32) -> bool {
    get(world, x, y, z) == AIR
}

fn mat_solid(id: u8) -> bool {
    material::is_material_solid(id)
}

/// `MonsterRoomFeature::place`
pub fn monster_room(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    r: &mut McpeRandom,
) -> bool {
    let (px, py, pz) = pos;
    let side_x = r.next_int(2) as i32 + 2;
    let side_z = r.next_int(2) as i32 + 2;
    let mut openings = 0;
    for x in px - side_x - 1..=px + side_x + 1 {
        for y in py - 1..=py + 4 {
            for z in pz - side_z - 1..=pz + side_z + 1 {
                let solid = mat_solid(get(world, x, y, z));
                if y == py - 1 && !solid {
                    return false;
                }
                if y == py + 4 && !solid {
                    return false;
                }
                if (x == px - side_x - 1
                    || x == px + side_x + 1
                    || z == pz - side_z - 1
                    || z == pz + side_z + 1)
                    && y == py
                    && is_empty(world, x, y, z)
                    && is_empty(world, x, y + 1, z)
                {
                    openings += 1;
                }
            }
        }
    }
    if !(1..=5).contains(&openings) {
        return false;
    }

    for x in px - side_x - 1..=px + side_x + 1 {
        for y in (py - 1..=py + 3).rev() {
            for z in pz - side_z - 1..=pz + side_z + 1 {
                let boundary = x == px - side_x - 1
                    || y == py - 1
                    || z == pz - side_z - 1
                    || x == px + side_x + 1
                    || y == py + 4
                    || z == pz + side_z + 1;
                if boundary {
                    if y < 0 || mat_solid(get(world, x, y - 1, z)) {
                        if mat_solid(get(world, x, y, z)) {
                            if y == py - 1 && r.next_int(4) != 0 {
                                set(world, x, y, z, MOSSY_COBBLESTONE);
                            } else {
                                set(world, x, y, z, COBBLESTONE);
                            }
                        }
                    } else {
                        set(world, x, y, z, AIR);
                    }
                } else {
                    set(world, x, y, z, AIR);
                }
            }
        }
    }

    for _ in 0..2 {
        for _ in 0..3 {
            let off_x = r.next_int((2 * side_x + 1) as u32) as i32 - side_x;
            let off_z = r.next_int((2 * side_z + 1) as u32) as i32 - side_z;
            let (cx, cz) = (px + off_x, pz + off_z);
            if !is_empty(world, cx, py, cz) {
                continue;
            }
            let mut solid = 0;
            for (ax, az) in [(cx - 1, cz), (cx + 1, cz), (cx, cz - 1), (cx, cz + 1)] {
                if mat_solid(get(world, ax, py, az)) {
                    solid += 1;
                }
            }
            if solid != 1 {
                continue;
            }
            set(world, cx, py, cz, CHEST);
            // 地牢里的箱子不会配对成大箱子
            add_chest_items(r, 27, 8);
            break;
        }
    }

    set(world, px, py, pz, MOB_SPAWNER);
    // `_getRandomEntityId`：四个实体之一
    let _entity = r.next_int(4);
    true
}

/// `RandomLevelSource::postProcess` 里的地牢段（8 次尝试）
pub fn dungeons(world: &mut GenWorld, rng: &mut McpeRandom, base_x: i32, base_z: i32) {
    for _ in 0..8 {
        let x = base_x + rng.next_int(16) as i32 + 8;
        let y = rng.next_int(128) as i32;
        let z = base_z + rng.next_int(16) as i32 + 8;
        monster_room(world, (x, y, z), rng);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::STONE;

    fn stone_world() -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..100 {
                            chunk.set_block(x, y, z, STONE);
                        }
                    }
                }
                chunks.insert((cx, cz), chunk);
            }
        }
        chunks
    }

    #[test]
    fn chest_items_consume_rng() {
        let mut a = McpeRandom::new(11);
        add_chest_items(&mut a, 27, 8);
        let mut b = McpeRandom::new(11);
        for _ in 0..8 {
            let total: i32 = TREASURE.iter().map(|t| t.0).sum();
            let mut remainder = b.next_int(total as u32) as i32;
            let mut picked = None;
            for t in TREASURE.iter() {
                remainder -= t.0;
                if remainder < 0 {
                    picked = Some(*t);
                    break;
                }
            }
            let (_, lo, hi) = picked.unwrap();
            math_next_int(&mut b, lo, hi);
            b.next_int(27);
        }
        assert_eq!(a.genrand_int32(), b.genrand_int32());
    }

    #[test]
    fn monster_room_carves_and_places_spawner() {
        let mut chunks = stone_world();
        {
            let mut world = GenWorld::new(&mut chunks);
            // 制造一个 1 格开口：perimeter y=64/y=65 是空气
            world.set_block(5, 64, 8, AIR);
            world.set_block(5, 65, 8, AIR);
            let mut random = McpeRandom::new(3);
            assert!(monster_room(&mut world, (8, 64, 8), &mut random));
        }
        let chunk = &chunks[&(0, 0)];
        assert_eq!(chunk.block(8, 64, 8), MOB_SPAWNER, "房间中心是刷怪笼");
    }
}
