//! 植被与小特征：高草/花/双格植物/睡莲/仙人掌/甘蔗/南瓜/西瓜/枯灌木/
//! 藤蔓/冰刺/冰斑/泉。
//!
//! 对应真源码 `world/level/levelgen/feature/*.cpp`。所有 `canSurvive` /
//! `mayPlace` 都按方块子类实现复制（BushBlock、CactusBlock、ReedBlock 等），
//! 随机数消耗顺序与源码一致。

use crate::level::generator::blocks::{
    AIR, CACTUS, DEAD_BUSH, DIRT, DOUBLE_PLANT, FARMLAND, GRASS, HARDENED_CLAY, ICE, MELON,
    PACKED_ICE, PODZOL, PUMPKIN, SAND, SANDSTONE, SNOW_BLOCK, STAINED_CLAY, STILL_WATER, STONE,
    STONE_SLAB, SUGARCANE, TALL_GRASS, VINE, WATER_LILY,
};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::material;
use crate::level::generator::vanilla::population::liquid;
use crate::level::generator::world::GenWorld;

fn put(world: &mut GenWorld, pos: (i32, i32, i32), id: u8, data: u8) {
    world.set_block(pos.0, pos.1, pos.2, id);
    world.set_meta(pos.0, pos.1, pos.2, data);
}

/// `BushBlock::mayPlaceOn`：草/土/耕地/灰化土
fn bush_soil(id: u8) -> bool {
    matches!(id, GRASS | DIRT | FARMLAND | PODZOL)
}

fn is_free_material(id: u8) -> bool {
    id == AIR || material::is_leaves(id)
}

/// `TallGrassFeature::place(pos, random, count, range)`。
///
/// 先向下穿过空气/树叶找到地面，再在 `range` 范围内撒 `count` 次；
/// 草/蕨共用 `TALL_GRASS`，只差 data。
pub fn place_tall_grass(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    data: u8,
    count: i32,
    range: i32,
) -> bool {
    let mut p = pos;
    loop {
        let id = world.block(p.0, p.1, p.2);
        if is_free_material(id) && p.1 > 0 {
            p.1 -= 1;
        } else {
            break;
        }
    }
    for _ in 0..count {
        let dx = random.next_int(range as u32) as i32 - random.next_int(range as u32) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(range as u32) as i32 - random.next_int(range as u32) as i32;
        let target = (p.0 + dx, p.1 + dy, p.2 + dz);
        if world.block(target.0, target.1, target.2) == AIR
            && bush_soil(world.block(target.0, target.1 - 1, target.2))
        {
            put(world, target, TALL_GRASS, data);
        }
    }
    true
}

/// `FlowerFeature::placeFlower`：64 次尝试，目标必须是空气
pub fn place_flower(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    id: u8,
    data: u8,
) -> bool {
    for _ in 0..64 {
        let dx = random.next_int(8) as i32 - random.next_int(8) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(8) as i32 - random.next_int(8) as i32;
        let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if world.block(target.0, target.1, target.2) != AIR {
            continue;
        }
        if !bush_soil(world.block(target.0, target.1 - 1, target.2)) {
            continue;
        }
        put(world, target, id, data);
    }
    true
}

/// `DoublePlantFeature::place(pos, random, data)`
pub fn place_double_plant(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    data: u8,
) -> bool {
    let mut placed = false;
    for _ in 0..64 {
        let dx = random.next_int(8) as i32 - random.next_int(8) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(8) as i32 - random.next_int(8) as i32;
        let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if world.block(target.0, target.1, target.2) == AIR
            && target.1 <= 125
            && bush_soil(world.block(target.0, target.1 - 1, target.2))
            && world.block(target.0, target.1 + 1, target.2) == AIR
        {
            placed = true;
            put(world, target, DOUBLE_PLANT, data);
            put(world, (target.0, target.1 + 1, target.2), DOUBLE_PLANT, data | 8);
        }
    }
    placed
}

/// `WaterlilyFeature::place`：睡莲只长在静止水面上
pub fn place_waterlily(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    for _ in 0..10 {
        let dx = random.next_int(8) as i32 - random.next_int(8) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(8) as i32 - random.next_int(8) as i32;
        let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if world.block(target.0, target.1, target.2) == AIR
            && world.block(target.0, target.1 - 1, target.2) == STILL_WATER
        {
            put(world, target, WATER_LILY, 0);
        }
    }
    true
}

/// `CactusBlock::canSurvive`
fn cactus_can_survive(world: &GenWorld, pos: (i32, i32, i32)) -> bool {
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        if material::is_material_solid(world.block(pos.0 + dx, pos.1, pos.2 + dz)) {
            return false;
        }
    }
    let below = world.block(pos.0, pos.1 - 1, pos.2);
    below == CACTUS || below == SAND
}

/// `CactusFeature::place`
pub fn place_cactus(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    for _ in 0..10 {
        let dx = random.next_int(8) as i32 - random.next_int(8) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(8) as i32 - random.next_int(8) as i32;
        let p = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if world.block(p.0, p.1, p.2) != AIR {
            continue;
        }
        let inner = random.next_int(3) + 1;
        let height = 1 + random.next_int(inner) as i32;
        for h in 0..height {
            if cactus_can_survive(world, (p.0, p.1 + h, p.2)) {
                put(world, (p.0, p.1 + h, p.2), CACTUS, 0);
            }
        }
    }
    true
}

/// `ReedBlock::mayPlace`
fn reeds_can_survive(world: &GenWorld, pos: (i32, i32, i32)) -> bool {
    let below = (pos.0, pos.1 - 1, pos.2);
    let below_id = world.block(below.0, below.1, below.2);
    if below_id == SUGARCANE {
        return true;
    }
    if !matches!(below_id, GRASS | DIRT | SAND) {
        return false;
    }
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        if material::is_water(world.block(below.0 + dx, below.1, below.2 + dz)) {
            return true;
        }
    }
    false
}

/// `ReedsFeature::place`
pub fn place_reeds(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    for _ in 0..20 {
        let d1 = random.next_int(4) as i32;
        let d2 = random.next_int(4) as i32;
        let d3 = random.next_int(4) as i32;
        let d4 = random.next_int(4) as i32;
        let candidate = (pos.0 + d1 - d2, pos.1, pos.2 + d3 - d4);
        if world.block(candidate.0, candidate.1, candidate.2) != AIR {
            continue;
        }
        let below = (candidate.0, candidate.1 - 1, candidate.2);
        let mut near_water = false;
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            if material::is_water(world.block(below.0 + dx, below.1, below.2 + dz)) {
                near_water = true;
                break;
            }
        }
        if !near_water {
            continue;
        }
        let inner = random.next_int(3) + 1;
        let height = random.next_int(inner) as i32 + 2;
        for level in 0..height {
            let at = (candidate.0, candidate.1 + level, candidate.2);
            if reeds_can_survive(world, at) {
                put(world, at, SUGARCANE, 0);
            }
        }
    }
    true
}

/// `PumpkinFeature::place`
pub fn place_pumpkin(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    for _ in 0..64 {
        let dx = random.next_int(8) as i32 - random.next_int(8) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(8) as i32 - random.next_int(8) as i32;
        let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if world.block(target.0, target.1, target.2) == AIR
            && world.block(target.0, target.1 - 1, target.2) == GRASS
            && material::is_replaceable(world.block(target.0, target.1, target.2))
        {
            let data = random.next_int(4) as u8;
            put(world, target, PUMPKIN, data);
        }
    }
    true
}

/// `MelonFeature::place`
pub fn place_melon(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    for _ in 0..64 {
        let dx = random.next_int(8) as i32 - random.next_int(8) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(8) as i32 - random.next_int(8) as i32;
        let target = (pos.0 + dx, pos.1 + dy, pos.2 + dz);
        if material::is_replaceable(world.block(target.0, target.1, target.2))
            && world.block(target.0, target.1 - 1, target.2) == GRASS
        {
            put(world, target, MELON, 0);
        }
    }
    true
}

/// `DeadBush::mayPlaceOn`
fn dead_bush_can_survive(world: &GenWorld, pos: (i32, i32, i32)) -> bool {
    matches!(
        world.block(pos.0, pos.1 - 1, pos.2),
        SAND | HARDENED_CLAY | STAINED_CLAY | PODZOL
    )
}

/// `DeadBushFeature::place`
pub fn place_dead_bush(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let mut p = pos;
    let mut previous_free = true;
    while previous_free && p.1 > 0 {
        previous_free = is_free_material(world.block(p.0, p.1, p.2));
        p.1 -= 1;
    }
    for _ in 0..4 {
        let dx = random.next_int(8) as i32 - random.next_int(8) as i32;
        let dy = random.next_int(4) as i32 - random.next_int(4) as i32;
        let dz = random.next_int(8) as i32 - random.next_int(8) as i32;
        let target = (p.0 + dx, p.1 + dy, p.2 + dz);
        if world.block(target.0, target.1, target.2) == AIR && dead_bush_can_survive(world, target) {
            put(world, target, DEAD_BUSH, 0);
        }
    }
    true
}

/// `VineBlock::_isAcceptableNeighbor`
fn vine_acceptable(id: u8) -> bool {
    id != AIR && material::blocks_motion(id)
}

/// `VineBlock::mayPlace(source, pos, face)`
fn vine_may_place(world: &GenWorld, pos: (i32, i32, i32), face: i32) -> bool {
    let neighbor = match face {
        1 => (pos.0, pos.1 + 1, pos.2),
        2 => (pos.0, pos.1, pos.2 + 1),
        3 => (pos.0, pos.1, pos.2 - 1),
        4 => (pos.0 + 1, pos.1, pos.2),
        5 => (pos.0 - 1, pos.1, pos.2),
        _ => return false,
    };
    vine_acceptable(world.block(neighbor.0, neighbor.1, neighbor.2))
}

/// `VinesFeature::place`
pub fn place_vines(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let mut current = pos;
    while current.1 <= 127 {
        if world.block(current.0, current.1, current.2) == AIR {
            for face in 2..6 {
                if vine_may_place(world, current, face) {
                    // 1 << FACING_DIRECTION[OPPOSITE_FACING[face]]
                    let data = match face {
                        2 => 1,
                        3 => 4,
                        4 => 8,
                        _ => 2,
                    };
                    put(world, current, VINE, data);
                    break;
                }
            }
        } else {
            current.0 = pos.0 + random.next_int(4) as i32 - random.next_int(4) as i32;
            current.2 = pos.2 + random.next_int(4) as i32 - random.next_int(4) as i32;
        }
        current.1 += 1;
    }
    true
}

/// `IceSpikeFeature::_isValidPlaceBlock`
fn ice_spike_valid(id: u8) -> bool {
    matches!(id, AIR | DIRT | SNOW_BLOCK | ICE)
}

/// `IceSpikeFeature::place`
pub fn place_ice_spike(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let mut base = pos;
    while world.block(base.0, base.1, base.2) == AIR && base.1 > 2 {
        base.1 -= 1;
    }
    if world.block(base.0, base.1, base.2) != SNOW_BLOCK {
        return false;
    }
    base.1 += random.next_int(4) as i32;
    let height = random.next_int(4) as i32 + 7;
    let radius = height / 4 + random.next_int(2) as i32;
    if radius > 1 && random.next_int(60) == 0 {
        base.1 += 10 + random.next_int(30) as i32;
    }

    for level in 0..height {
        let scale = (1.0f32 - level as f32 / height as f32) * radius as f32;
        let r = scale.ceil() as i32;
        for dx in -r..=r {
            let fx = dx.abs() as f32 - 0.25;
            for dz in -r..=r {
                let fz = dz.abs() as f32 - 0.25;
                if ((dx == 0 && dz == 0) || fx * fx + fz * fz <= scale * scale)
                    && ((dx != -r && dx != r && dz != -r && dz != r)
                        || random.next_float() <= 0.75)
                {
                    let at = (base.0 + dx, base.1 + level, base.2 + dz);
                    if ice_spike_valid(world.block(at.0, at.1, at.2)) {
                        put(world, at, PACKED_ICE, 0);
                    }
                    if level != 0 && r > 1 {
                        let below = (base.0 + dx, base.1 - level, base.2 + dz);
                        if ice_spike_valid(world.block(below.0, below.1, below.2)) {
                            put(world, below, PACKED_ICE, 0);
                        }
                    }
                }
            }
        }
    }

    let span = (radius - 1).clamp(0, 1);
    for dx in -span..=span {
        for dz in -span..=span {
            let mut column = (base.0 + dx, base.1 - 1, base.2 + dz);
            let mut left = 50;
            if dx.abs() == 1 && dz.abs() == 1 {
                left = random.next_int(5) as i32;
            }
            while column.1 > 50 {
                let id = world.block(column.0, column.1, column.2);
                if !ice_spike_valid(id) && id != PACKED_ICE {
                    break;
                }
                put(world, column, PACKED_ICE, 0);
                column.1 -= 1;
                left -= 1;
                if left <= 0 {
                    column.1 -= random.next_int(5) as i32 + 1;
                    left = random.next_int(5) as i32;
                }
            }
        }
    }
    true
}

/// `IcePatchFeature::place`（原版构造参数 radius=4）
pub fn place_ice_patch(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let mut p = pos;
    while world.block(p.0, p.1, p.2) == AIR && p.1 > 2 {
        p.1 -= 1;
    }
    let below = world.block(p.0, p.1, p.2);
    if below != SNOW_BLOCK || below == PACKED_ICE {
        return false;
    }
    let r = random.next_int(2) as i32 + 2;
    for x in (p.0 - r)..=(p.0 + r) {
        for z in (p.2 - r)..=(p.2 + r) {
            let xd = x - p.0;
            let zd = z - p.2;
            if xd * xd + zd * zd > r * r {
                continue;
            }
            for y in (p.1 - 1)..=(p.1 + 1) {
                let id = world.block(x, y, z);
                if id == DIRT || id == SNOW_BLOCK || id == ICE {
                    put(world, (x, y, z), PACKED_ICE, 0);
                }
            }
        }
    }
    true
}

/// `SpringFeature::place`：上下是石头、四周恰好 3 块石头 1 块空气时放泉，
/// 放下后立刻走一次液体 tick（与源码一致）。
pub fn place_spring(
    world: &mut GenWorld,
    queue: &mut liquid::TickQueue,
    pos: (i32, i32, i32),
    block: u8,
    random: &mut McpeRandom,
) -> bool {
    if world.block(pos.0, pos.1 + 1, pos.2) != STONE {
        return false;
    }
    if world.block(pos.0, pos.1 - 1, pos.2) != STONE {
        return false;
    }
    let here = world.block(pos.0, pos.1, pos.2);
    if here != AIR && here != STONE {
        return false;
    }
    let mut stone = 0;
    let mut empty = 0;
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        if world.block(pos.0 + dx, pos.1, pos.2 + dz) == STONE {
            stone += 1;
        }
        if world.block(pos.0 + dx, pos.1, pos.2 + dz) == AIR {
            empty += 1;
        }
    }
    if empty == 1 && stone == 3 {
        put(world, pos, block, 0);
        liquid::tick(world, queue, pos, block, random);
    }
    true
}

/// `DesertWellFeature::place`：沙漠井（砂岩台 + 水井 + 台阶顶）
pub fn place_desert_well(world: &mut GenWorld, pos: (i32, i32, i32)) -> bool {
    let mut p = pos;
    while world.block(p.0, p.1, p.2) == AIR && p.1 > 2 {
        p.1 -= 1;
    }
    if world.block(p.0, p.1, p.2) != SAND {
        return false;
    }
    for dx in -2..=2 {
        for dz in -2..=2 {
            if world.block(p.0 + dx, p.1 - 1, p.2 + dz) == AIR
                && world.block(p.0 + dx, p.1 - 2, p.2 + dz) == AIR
            {
                return false;
            }
        }
    }

    for dy in -1..=0 {
        for dx in -2..=2 {
            for dz in -2..=2 {
                put(world, (p.0 + dx, p.1 + dy, p.2 + dz), SANDSTONE, 0);
            }
        }
    }
    put(world, p, STILL_WATER, 0);
    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        put(world, (p.0 + dx, p.1, p.2 + dz), STILL_WATER, 0);
    }

    for dx in -2..=2 {
        for dz in -2..=2 {
            if dx == -2 || dx == 2 || dz == -2 || dz == 2 {
                put(world, (p.0 + dx, p.1 + 1, p.2 + dz), SANDSTONE, 0);
            }
        }
    }
    for (dx, dz) in [(2, 0), (-2, 0), (0, 2), (0, -2)] {
        put(world, (p.0 + dx, p.1 + 1, p.2 + dz), STONE_SLAB, 1);
    }

    for dx in -1..=1 {
        for dz in -1..=1 {
            if dx == 0 && dz == 0 {
                put(world, (p.0, p.1 + 4, p.2), SANDSTONE, 0);
            } else {
                put(world, (p.0 + dx, p.1 + 4, p.2 + dz), STONE_SLAB, 1);
            }
        }
    }
    for dy in 1..=3 {
        for (dx, dz) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            put(world, (p.0 + dx, p.1 + dy, p.2 + dz), SANDSTONE, 0);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::{
        DANDELION, RED_FLOWER, STILL_WATER, VINE,
    };

    /// y<63 石头、y=63 指定地表、上面空气
    fn flat(top: u8) -> HashMap<(i32, i32), Chunk> {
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
    fn ground_plants_place_on_grass() {
        let mut chunks = flat(GRASS);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(1);
            place_tall_grass(&mut world, (8, 64, 8), &mut random, 1, 90, 8);
            place_flower(&mut world, (8, 64, 8), &mut random, DANDELION, 0);
            place_flower(&mut world, (8, 64, 8), &mut random, RED_FLOWER, 0);
            place_pumpkin(&mut world, (8, 64, 8), &mut random);
            place_double_plant(&mut world, (8, 64, 8), &mut random, 2);
        }
        assert!(count(&chunks, TALL_GRASS) > 0, "高草");
        assert!(count(&chunks, DANDELION) > 0, "蒲公英");
        assert!(count(&chunks, RED_FLOWER) > 0, "红花");
        assert!(count(&chunks, PUMPKIN) > 0, "南瓜");
        assert!(count(&chunks, DOUBLE_PLANT) > 0, "双格植物");
    }

    #[test]
    fn cactus_and_dead_bush_need_sand() {
        for seed in 0..32u32 {
            let mut chunks = flat(SAND);
            {
                let mut world = GenWorld::new(&mut chunks);
                let mut random = McpeRandom::new(seed);
                place_cactus(&mut world, (8, 64, 8), &mut random);
                place_dead_bush(&mut world, (8, 64, 8), &mut random);
            }
            if count(&chunks, CACTUS) > 0 && count(&chunks, DEAD_BUSH) > 0 {
                return;
            }
        }
        panic!("32 个种子里仙人掌/枯灌木没有同时生成");
    }

    #[test]
    fn reeds_need_water_neighbor() {
        for seed in 0..32u32 {
            let mut chunks = flat(GRASS);
            // 只在旁边放一格水，甘蔗必须长在土上且挨着水
            chunks.get_mut(&(0, 0)).unwrap().set_block(7, 63, 8, STILL_WATER);
            {
                let mut world = GenWorld::new(&mut chunks);
                let mut random = McpeRandom::new(seed);
                place_reeds(&mut world, (8, 64, 8), &mut random);
            }
            if count(&chunks, SUGARCANE) > 0 {
                return;
            }
        }
        panic!("32 个种子里没有长出甘蔗");
    }

    #[test]
    fn lily_grows_on_still_water() {
        for seed in 0..32u32 {
            let mut chunks = flat(STILL_WATER);
            {
                let mut world = GenWorld::new(&mut chunks);
                let mut random = McpeRandom::new(seed);
                place_waterlily(&mut world, (8, 64, 8), &mut random);
            }
            if count(&chunks, WATER_LILY) > 0 {
                return;
            }
        }
        panic!("32 个种子里没有睡莲");
    }

    #[test]
    fn spring_needs_stone_pocket() {
        let mut chunks = flat(STONE);
        {
            let chunk = chunks.get_mut(&(0, 0)).unwrap();
            // 三面石头 + 一面空气，上下（y=63/65）是石头
            chunk.set_block(8, 64, 8, AIR);
            chunk.set_block(9, 64, 8, AIR);
            chunk.set_block(7, 64, 8, STONE);
            chunk.set_block(8, 64, 7, STONE);
            chunk.set_block(8, 64, 9, STONE);
            chunk.set_block(8, 65, 8, STONE);
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(0);
            let mut queue = liquid::TickQueue::new();
            place_spring(&mut world, &mut queue, (8, 64, 8), 8, &mut random);
        }
        let id = chunks[&(0, 0)].block(8, 64, 8);
        assert!(matches!(id, 8 | 9), "泉应放水/流水，实际 {id}");
    }

    #[test]
    fn vines_need_solid_neighbor() {
        let mut chunks = flat(GRASS);
        {
            let chunk = chunks.get_mut(&(0, 0)).unwrap();
            for y in 64..72 {
                chunk.set_block(9, y, 8, STONE);
            }
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(4);
            place_vines(&mut world, (8, 64, 8), &mut random);
        }
        assert!(count(&chunks, VINE) > 0, "藤蔓");
    }

    #[test]
    fn ice_features_need_snow() {
        let mut chunks = flat(SNOW_BLOCK);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(5);
            place_ice_spike(&mut world, (8, 64, 8), &mut random);
            let mut random = McpeRandom::new(6);
            place_ice_patch(&mut world, (8, 64, 8), &mut random);
        }
        assert!(count(&chunks, PACKED_ICE) > 0, "冰刺/冰斑");
    }

    #[test]
    fn desert_well_builds_on_sand() {
        let mut chunks = flat(SAND);
        {
            let mut world = GenWorld::new(&mut chunks);
            assert!(place_desert_well(&mut world, (8, 64, 8)));
        }
        let chunk = &chunks[&(0, 0)];
        assert_eq!(chunk.block(8, 63, 8), STILL_WATER, "井中心是水");
        assert_eq!(chunk.block(10, 63, 8), SANDSTONE, "外圈砂岩");
        assert_eq!(chunk.block(8, 67, 8), SANDSTONE, "顶部中心砂岩");
        assert_eq!(chunk.block(9, 67, 8), STONE_SLAB, "顶部台阶");
    }
}
