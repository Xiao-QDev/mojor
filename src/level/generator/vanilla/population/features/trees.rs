//! `TreeFeature` 与常见树种（`world/level/levelgen/feature/TreeFeature.cpp`、
//! `OakFeature.cpp`、`BirchFeature.cpp`、`SpruceFeature.cpp`、`PineFeature.cpp`）。
//!
//! 树的随机数消耗是 population 里最敏感的部分：`_prepareSpawn` 只在不满足
//! 条件时提前返回，`_placeTrunk` 里 `nextInt(80)` 的「倒树」分支、
//! `nextInt(12)` 的藤蔓分支、以及叶层的对角 `nextInt(2)` 都必须逐行照抄。
//!
//! 这里只实现基类与四个简单树种；Fancy/Roof/Swamp/Jungle/Mega/Acacia/
//! GroundBush/HugeMushroom 在后续步骤补。

use crate::level::generator::blocks::{
    AIR, BROWN_MUSHROOM, BROWN_MUSHROOM_BLOCK, COCOA, DIRT, FARMLAND, GRASS, LEAVES, LEAVES2, LOG,
    LOG2, LIT_PUMPKIN, MELON, MYCELIUM, PODZOL, PUMPKIN, RED_MUSHROOM, RED_MUSHROOM_BLOCK,
    STILL_WATER, VINE,
};
use crate::level::generator::vanilla::mcpe_math;
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::material;
use crate::level::generator::world::GenWorld;

/// `BiomeDecorator` 里的树木种类（对应各个 `*TreeFeature` 字段）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeKind {
    Oak,
    BigTree,
    Birch,
    TallBirch,
    Spruce,
    Pine,
    MegaPine,
    MegaSpruce,
    Roof,
    Swamp,
    Jungle,
    MegaJungle,
    GroundBush,
    Acacia,
    HugeMushroom,
}

/// `Facing::DIRECTION`
const DIRECTION: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];
/// `logAxisData`
const LOG_AXIS: [u8; 6] = [0, 0, 8, 8, 4, 4];
/// `Direction::DIRECTION_OPPOSITE`
const DIRECTION_OPPOSITE: [usize; 4] = [2, 3, 0, 1];
/// `Direction::STEP_X / STEP_Z`
const DIR_STEP_X: [i32; 4] = [0, -1, 0, 1];
const DIR_STEP_Z: [i32; 4] = [1, 0, -1, 0];

/// `VineBlock::VINE_NORTH/SOUTH/WEST/EAST`
const VINE_NORTH: u8 = 4;
const VINE_SOUTH: u8 = 1;
const VINE_WEST: u8 = 2;
const VINE_EAST: u8 = 8;

/// `TreeFeature`：树干/树叶类型 + `field20`（丛林藤蔓/可可）
pub struct TreeFeature {
    manually_placed: bool,
    trunk_type: i32,
    leaf_type: i32,
    field20: bool,
}

/// `setBlockAndData` 的薄封装：总是写 data（`GenWorld::set_block` 不清 data）
fn put(world: &mut GenWorld, pos: (i32, i32, i32), id: u8, data: u8) {
    world.set_block(pos.0, pos.1, pos.2, id);
    world.set_meta(pos.0, pos.1, pos.2, data);
}

/// `Block::mSolid[id]`，供 `_placeLeaf` 使用。
///
/// 不能直接用 `material::is_solid`：树叶（`LeafBlock` 继承 `TransparentBlock`）、
/// 水/岩浆（`LiquidBlock`）、藤蔓/可可都显式 `setSolid(false)`，
/// 树叶只是在注册表里额外 `setLightBlock(1)`（所以 heightmap 仍把树叶当遮挡）。
fn is_block_solid(id: u8) -> bool {
    material::is_solid(id)
        && !material::is_leaves(id)
        && !material::is_liquid(id)
        && id != VINE
        && id != COCOA
}

impl TreeFeature {
    pub fn new(manually_placed: bool, trunk_type: i32, leaf_type: i32, field20: bool) -> Self {
        Self {
            manually_placed,
            trunk_type,
            leaf_type,
            field20,
        }
    }

    /// `_isFree(BlockID)`
    fn is_free(id: u8) -> bool {
        id == AIR || material::is_leaves(id) || id == GRASS || id == DIRT
    }

    /// `_placeLeaf`
    fn place_leaf(&self, world: &mut GenWorld, pos: (i32, i32, i32)) {
        if !is_block_solid(world.block(pos.0, pos.1, pos.2)) {
            put(world, pos, LEAVES, self.leaf_type as u8);
        }
    }

    /// `_addVine`：放一格藤蔓并向下延伸最多 4 格
    fn add_vine(&self, world: &mut GenWorld, pos: (i32, i32, i32), data: u8) {
        put(world, pos, VINE, data);
        let mut y = pos.1 - 1;
        let mut count = 5;
        while world.block(pos.0, y, pos.2) == AIR && {
            count -= 1;
            count != 0
        } {
            put(world, (pos.0, y, pos.2), VINE, data);
            y -= 1;
        }
    }

    /// `_prepareSpawn`：树下必须是草/土/耕地/灰化土，整棵树的包围盒要通透
    fn prepare_spawn(&self, world: &mut GenWorld, pos: (i32, i32, i32), height: i32) -> bool {
        let mut allowed = false;
        if pos.1 > 0 && pos.1 + height <= 127 {
            let below = world.block(pos.0, pos.1 - 1, pos.2);
            allowed = matches!(below, GRASS | DIRT | FARMLAND | PODZOL);
            if allowed {
                let mut free_all = true;
                for y in pos.1..=pos.1 + height + 1 {
                    let r = if height + pos.1 - 1 > y {
                        if y != pos.1 { 1 } else { 0 }
                    } else {
                        2
                    };
                    let mut x = pos.0 - r;
                    while x <= pos.0 + r && free_all {
                        let mut z = pos.2 - r;
                        while z <= pos.2 + r && free_all {
                            if (0..128).contains(&y) && Self::is_free(world.block(x, y, z)) {
                                // 通透
                            } else {
                                free_all = false;
                            }
                            z += 1;
                        }
                        x += 1;
                    }
                }
                if free_all {
                    put(world, (pos.0, pos.1 - 1, pos.2), DIRT, 0);
                } else {
                    allowed = false;
                }
            }
        }
        allowed
    }

    /// `_placeFallenTrunk`：1/80 概率倒下的树干
    fn place_fallen_trunk(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
        height: i32,
    ) {
        let dir_index = random.next_int(4) as usize + 2;
        let dir = DIRECTION[dir_index];
        let length = random.next_int(2) as i32 + 2;
        let mut start = (
            pos.0 + dir.0 * length,
            pos.1 + dir.1 * length,
            pos.2 + dir.2 * length,
        );
        start.1 = world.heightmap(start.0, start.2) as i32;
        if start.1 > pos.1 + 1 {
            return;
        }
        let mut cur = start;
        let mut gap = 0;
        for _ in 0..height - 2 {
            if !world.is_empty_block(cur.0, cur.1, cur.2) {
                return;
            }
            gap += 1;
            if material::blocks_motion(world.block(cur.0, cur.1 - 1, cur.2)) {
                gap = 0;
            } else if gap > 2 {
                return;
            }
            cur = (cur.0 + dir.0, cur.1 + dir.1, cur.2 + dir.2);
        }
        cur = start;
        for _ in 0..height - 2 {
            put(
                world,
                cur,
                LOG,
                LOG_AXIS[dir_index] | self.trunk_type as u8,
            );
            if random.next_int(10) == 0 && world.is_empty_block(cur.0, cur.1 + 1, cur.2) {
                let id = if random.next_float() < 0.5 {
                    BROWN_MUSHROOM
                } else {
                    RED_MUSHROOM
                };
                put(world, (cur.0, cur.1 + 1, cur.2), id, 0);
            }
            cur = (cur.0 + dir.0, cur.1 + dir.1, cur.2 + dir.2);
        }
    }

    /// `_placeTrunk`：返回 false 表示这棵是「倒树」，调用方应直接结束
    fn place_trunk(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
        height: i32,
    ) -> bool {
        let mut result = self.manually_placed;
        let mut trunk_height = height;
        let vine_chance;
        if !result && random.next_int(80) == 0 {
            vine_chance = if self.trunk_type == 2 { 0.0 } else { 0.75 };
            trunk_height = 1;
        } else {
            result = true;
            vine_chance = if self.trunk_type == 2 {
                0.0
            } else if self.field20 {
                0.333_333_34
            } else if random.next_int(12) == 0 {
                1.0
            } else {
                0.0
            };
        }
        if !result {
            self.place_fallen_trunk(world, pos, random, height);
        }
        for i in 0..trunk_height {
            let p = (pos.0, pos.1 + i, pos.2);
            let id = world.block(p.0, p.1, p.2);
            if id == AIR || id == LEAVES {
                put(world, p, LOG, self.trunk_type as u8);
                if vine_chance != 0.0 {
                    for (dx, dz, data) in [
                        (-1, 0, VINE_EAST),
                        (1, 0, VINE_WEST),
                        (0, -1, VINE_SOUTH),
                        (0, 1, VINE_NORTH),
                    ] {
                        let side = (p.0 + dx, p.1, p.2 + dz);
                        if random.next_float() < vine_chance
                            && world.is_empty_block(side.0, side.1, side.2)
                        {
                            put(world, side, VINE, data);
                        }
                    }
                }
            }
        }
        result
    }

    /// `_addJungleFeatures`：叶子旁的藤蔓
    fn add_jungle_features(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
    ) {
        if world.block(pos.0, pos.1, pos.2) != LEAVES {
            return;
        }
        for (dx, dz, data) in [
            (-1, 0, VINE_EAST),
            (1, 0, VINE_WEST),
            (0, -1, VINE_SOUTH),
            (0, 1, VINE_NORTH),
        ] {
            if random.next_int(4) == 0 {
                let side = (pos.0 + dx, pos.1, pos.2 + dz);
                if world.block(side.0, side.1, side.2) == AIR {
                    self.add_vine(world, side, data);
                }
            }
        }
    }

    /// `_addCocoaPlants`
    fn add_cocoa_plants(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
        height: i32,
    ) {
        for i in (3..=4).rev() {
            for (j, &dir) in DIRECTION_OPPOSITE.iter().enumerate() {
                if random.next_int(i as u32) == 0 {
                    let age = random.next_int(3) as u8;
                    let target = (
                        pos.0 + DIR_STEP_X[dir],
                        pos.1 + (height - 1 - i),
                        pos.2 + DIR_STEP_Z[dir],
                    );
                    put(world, target, COCOA, age << 2 | j as u8);
                }
            }
        }
    }

    /// `TreeFeature::place(source, pos, random, height)`
    pub fn place_with_height(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
        height: i32,
    ) -> bool {
        if !self.prepare_spawn(world, pos, height) {
            return false;
        }
        if !self.place_trunk(world, pos, random, height) {
            return true;
        }

        for y in (pos.1 - 3 + height)..=(pos.1 + height) {
            let level = y - (pos.1 + height);
            let r = 1 - level / 2;
            for x in (pos.0 - r)..=(pos.0 + r) {
                let dx = x - pos.0;
                for z in (pos.2 - r)..=(pos.2 + r) {
                    let dz = z - pos.2;
                    if dx.abs() == r
                        && dz.abs() == r
                        && (random.next_int(2) == 0 || level == 0)
                    {
                        continue;
                    }
                    self.place_leaf(world, (x, y, z));
                }
            }
        }

        if self.field20 {
            for y in (pos.1 - 3 + height)..=(pos.1 + height) {
                let level = y - (pos.1 + height);
                let r = 2 - level / 2;
                for x in (pos.0 - r)..=(pos.0 + r) {
                    for z in (pos.2 - r)..=(pos.2 + r) {
                        self.add_jungle_features(world, (x, y, z), random);
                    }
                }
            }
            if random.next_int(5) == 0 && height > 5 {
                self.add_cocoa_plants(world, pos, random, height);
            }
        }

        put(world, (pos.0, pos.1 - 1, pos.2), DIRT, 0);
        true
    }

    /// `TreeFeature::place(source, pos, random)`（基类高度）
    pub fn place(&self, world: &mut GenWorld, pos: (i32, i32, i32), random: &mut McpeRandom) -> bool {
        let height = random.next_int(3) as i32 + 5;
        self.place_with_height(world, pos, random, height)
    }
}

/// `OakFeature`：高度 `nextInt(3)+4`
pub fn place_oak(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let tree = TreeFeature::new(false, 0, 0, false);
    let height = random.next_int(3) as i32 + 4;
    tree.place_with_height(world, pos, random, height)
}

/// `BirchFeature`：`tall` 对应构造参数 `field21`（高桦木）
pub fn place_birch(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    tall: bool,
) -> bool {
    let tree = TreeFeature::new(false, 2, 2, false);
    let mut height = random.next_int(3) as i32 + 5;
    if tall {
        height += random.next_int(7) as i32;
    }
    tree.place_with_height(world, pos, random, height)
}

/// `SpruceFeature`：分层收缩的针叶冠
pub fn place_spruce(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let tree = TreeFeature::new(false, 1, 1, false);
    let height = random.next_int(4) as i32 + 6;
    if !tree.prepare_spawn(world, pos, height) {
        return false;
    }
    let crown = random.next_int(2) as i32 + 1;
    let cap = random.next_int(2) as i32 + 2;
    let trunk_height = height - random.next_int(3) as i32;
    if !tree.place_trunk(world, pos, random, trunk_height) {
        return true;
    }

    let mut radius = random.next_int(2) as i32;
    let mut state = 1;
    let mut reset = 0;
    let last_layer = height - crown;
    for layer in 0..=last_layer {
        let y = pos.1 + height - layer;
        for x in (pos.0 - radius)..=(pos.0 + radius) {
            let dx = x - pos.0;
            for z in (pos.2 - radius)..=(pos.2 + radius) {
                let dz = z - pos.2;
                if dx.abs() == radius && dz.abs() == radius && radius > 0 {
                    continue;
                }
                tree.place_leaf(world, (x, y, z));
            }
        }
        if radius >= state {
            radius = reset;
            reset = 1;
            state += 1;
            if state > cap {
                state = cap;
            }
        } else {
            radius += 1;
        }
    }
    true
}

/// `PineFeature`：先检查整柱通透，再放锥形树叶与树干
pub fn place_pine(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let v59 = random.next_int(5) as i32;
    let v51 = v59 + 7;    let v6 = random.next_int(2) as i32;
    let v58 = v51 - v6 - 3;
    let divisor = v6 + 4;
    let v57 = random.next_int(divisor as u32) as i32 + 1;

    let (x0, y0, z0) = pos;
    if y0 <= 0 || y0 + v51 > 127 {
        return false;
    }

    let mut y = y0;
    loop {
        let r = if v58 > (y - y0) { 0 } else { v57 };
        for x in (x0 - r)..=(x0 + r) {
            if y > 127 {
                return false;
            }
            for z in (z0 - r)..=(z0 + r) {
                let id = world.block(x, y, z);
                if id != AIR && id != LEAVES {
                    return false;
                }
            }
        }
        if y0 + 1 + v51 < y + 1 {
            break;
        }
        y += 1;
    }

    let below = world.block(x0, y0 - 1, z0);
    if below != GRASS && below != DIRT {
        return false;
    }
    if y0 >= 120 - v59 {
        return false;
    }
    put(world, (x0, y0 - 1, z0), DIRT, 0);

    let v60 = y0 + v58 - 1;
    let mut ycur = y0 + v51;
    let mut r5 = 0;
    loop {
        for x in (x0 - r5)..=(x0 + r5) {
            for z in (z0 - r5)..=(z0 + r5) {
                if r5 != 0 && (x - x0).abs() == r5 && (z - z0).abs() == r5 {
                    continue;
                }
                if !is_block_solid(world.block(x, ycur, z)) {
                    put(world, (x, ycur, z), LEAVES, 1);
                }
            }
        }
        if r5 == 0 {
            r5 += 1;
        } else if y0 + v58 + 1 == ycur {
            r5 -= 1;
        } else if r5 < v57 {
            r5 += 1;
        }
        ycur -= 1;
        if ycur == v60 {
            break;
        }
    }

    let mut i = 0;
    loop {
        let id = world.block(x0, y0 + i, z0);
        if id == AIR || id == LEAVES {
            put(world, (x0, y0 + i, z0), LOG, 1);
        }
        if i + 1 == v59 + 6 {
            break;
        }
        i += 1;
    }
    true
}

/// `_isFree(material)`：空气或树叶材质
fn is_free_material(id: u8) -> bool {
    id == AIR || material::is_leaves(id)
}

/// `isSolidBlockingBlock`：材质会阻挡运动（`Material::getBlocksMotion`）
fn is_solid_blocking(id: u8) -> bool {
    material::blocks_motion(id)
}

/// `JungleTreeFeature`：`TreeFeature(3, 3, true)`，高度 `nextInt(7)+4`
pub fn place_jungle(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let tree = TreeFeature::new(false, 3, 3, true);
    let height = random.next_int(7) as i32 + 4;
    tree.place_with_height(world, pos, random, height)
}

/// `SwampTreeFeature::_addVine`：向下延伸最多 4 格
fn swamp_add_vine(world: &mut GenWorld, pos: (i32, i32, i32), data: u8) {
    put(world, pos, VINE, data);
    let mut y = pos.1 - 1;
    let mut remaining = 5;
    while world.block(pos.0, y, pos.2) == AIR && {
        remaining -= 1;
        remaining > 0
    } {
        put(world, (pos.0, y, pos.2), VINE, data);
        y -= 1;
    }
}

/// `SwampTreeFeature::place`：从水面/原木往下找地面，3 层叶冠 + 垂藤
pub fn place_swamp(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let origin = pos;
    let height_offset = random.next_int(4) as i32;
    let height = height_offset + 5;
    let mut oy = origin.1;
    while material::is_water(world.block(origin.0, oy - 1, origin.2))
        || world.block(origin.0, oy - 1, origin.2) == LOG
    {
        oy -= 1;
    }
    let ground_y = oy - 1;
    if oy <= 0 || height + oy > 127 {
        return false;
    }

    let mut free = true;
    'outer: for level in oy..=oy + 1 + height {
        let radius = if level == oy {
            0
        } else if level >= oy + 1 + height - 2 {
            3
        } else {
            1
        };
        for bx in (origin.0 - radius)..=(origin.0 + radius) {
            for bz in (origin.2 - radius)..=(origin.2 + radius) {
                if !(0..128).contains(&level) {
                    free = false;
                    break 'outer;
                }
                let id = world.block(bx, level, bz);
                if id != LOG
                    && !is_free_material(id)
                    && (!material::is_water(id) || level > oy)
                {
                    free = false;
                    break 'outer;
                }
            }
        }
    }
    if !free {
        return false;
    }

    let ground = world.block(origin.0, ground_y, origin.2);
    if (ground != GRASS && ground != DIRT) || oy >= 122 - height_offset {
        return false;
    }
    put(world, (origin.0, ground_y, origin.2), DIRT, 0);

    for level in (oy - 3 + height)..=(oy + height) {
        let rel = level - (oy + height);
        let radius = 2 - rel / 2;
        for bx in (origin.0 - radius)..=(origin.0 + radius) {
            let dx = bx - origin.0;
            for bz in (origin.2 - radius)..=(origin.2 + radius) {
                let dz = bz - origin.2;
                if dx.abs() == radius && dz.abs() == radius && (random.next_int(2) == 0 || rel == 0) {
                    continue;
                }
                if !is_solid_blocking(world.block(bx, level, bz)) {
                    put(world, (bx, level, bz), LEAVES, 0);
                }
            }
        }
    }

    for i in 0..height {
        let id = world.block(origin.0, oy + i, origin.2);
        if is_free_material(id) || material::is_water(id) {
            put(world, (origin.0, oy + i, origin.2), LOG, 0);
        }
    }

    for level in (oy - 3 + height)..=(oy + height) {
        let rel = level - (oy + height);
        let radius = 2 - rel / 2;
        for bx in (origin.0 - radius)..=(origin.0 + radius) {
            for bz in (origin.2 - radius)..=(origin.2 + radius) {
                if world.block(bx, level, bz) != LEAVES {
                    continue;
                }
                if random.next_int(4) == 0 && world.block(bx - 1, level, bz) == AIR {
                    swamp_add_vine(world, (bx - 1, level, bz), VINE_EAST);
                }
                if random.next_int(4) == 0 && world.block(bx + 1, level, bz) == AIR {
                    swamp_add_vine(world, (bx + 1, level, bz), VINE_WEST);
                }
                if random.next_int(4) == 0 && world.block(bx, level, bz - 1) == AIR {
                    swamp_add_vine(world, (bx, level, bz - 1), VINE_SOUTH);
                }
                if random.next_int(4) == 0 && world.block(bx, level, bz + 1) == AIR {
                    swamp_add_vine(world, (bx, level, bz + 1), VINE_NORTH);
                }
            }
        }
    }
    true
}

/// `SavannaTreeFeature::_placeLeafAt`
fn acacia_leaf_at(world: &mut GenWorld, pos: (i32, i32, i32)) {
    if !is_free_material(world.block(pos.0, pos.1, pos.2)) {
        return;
    }
    put(world, pos, LEAVES2, 0);
}

/// `SavannaTreeFeature`（金合欢）：主干弯折 + 可选第二根侧枝
pub fn place_acacia(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let height = random.next_int(3) as i32 + random.next_int(3) as i32 + 5;
    let tree = TreeFeature::new(false, 0, 0, false);
    if !tree.prepare_spawn(world, pos, height) || pos.1 >= 128 - height - 1 {
        return false;
    }
    put(world, (pos.0, pos.1 - 1, pos.2), DIRT, 0);

    let dir = random.next_int(4) as usize;
    let bend_start = height - random.next_int(4) as i32 - 1;
    let mut bend_count = 3 - random.next_int(3) as i32;
    let mut tree_pos = pos;
    let mut top = 0;
    for i in 0..height {
        let y = pos.1 + i;
        if i >= bend_start && bend_count > 0 {
            tree_pos.0 += DIR_STEP_X[dir];
            tree_pos.2 += DIR_STEP_Z[dir];
            bend_count -= 1;
        }
        tree_pos.1 = y;
        if is_free_material(world.block(tree_pos.0, tree_pos.1, tree_pos.2)) {
            top = y;
            put(world, tree_pos, LOG2, 0);
        }
    }

    tree_pos.1 = top;
    for x in -1..=1 {
        for z in -1..=1 {
            acacia_leaf_at(world, (tree_pos.0 + x, tree_pos.1 + 1, tree_pos.2 + z));
        }
    }
    acacia_leaf_at(world, (tree_pos.0 + 2, tree_pos.1 + 1, tree_pos.2));
    acacia_leaf_at(world, (tree_pos.0 - 2, tree_pos.1 + 1, tree_pos.2));
    acacia_leaf_at(world, (tree_pos.0, tree_pos.1 + 1, tree_pos.2 + 2));
    acacia_leaf_at(world, (tree_pos.0, tree_pos.1 + 1, tree_pos.2 - 2));
    for x in -3i32..=3 {
        for z in -3i32..=3 {
            if x.abs() == 3 && z.abs() == 3 {
                continue;
            }
            acacia_leaf_at(world, (tree_pos.0 + x, tree_pos.1, tree_pos.2 + z));
        }
    }

    tree_pos.0 = pos.0;
    tree_pos.2 = pos.2;
    let dir2 = random.next_int(4) as usize;
    if dir2 != dir {
        let start = bend_start - random.next_int(2) as i32 - 1;
        let mut count = 1 + random.next_int(3) as i32;
        top = 0;
        let mut i = start;
        while i < height && count > 0 {
            if i >= 1 {
                tree_pos.0 += DIR_STEP_X[dir2];
                tree_pos.2 += DIR_STEP_Z[dir2];
                tree_pos.1 = pos.1 + i;
                if is_free_material(world.block(tree_pos.0, tree_pos.1, tree_pos.2)) {
                    top = tree_pos.1;
                    put(world, tree_pos, LOG2, 0);
                }
            }
            i += 1;
            count -= 1;
        }
        if top > 0 {
            tree_pos.1 = top;
            for x in -1..=1 {
                for z in -1..=1 {
                    acacia_leaf_at(world, (tree_pos.0 + x, tree_pos.1 + 1, tree_pos.2 + z));
                }
            }
            for x in -2i32..=2 {
                for z in -2i32..=2 {
                    if x.abs() == 2 && z.abs() == 2 {
                        continue;
                    }
                    acacia_leaf_at(world, (tree_pos.0 + x, tree_pos.1, tree_pos.2 + z));
                }
            }
        }
    }
    true
}

/// `GroundBushFeature(3, 3)`：丛林木的小型地面灌木
pub fn place_ground_bush(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let mut p = pos;
    while is_free_material(world.block(p.0, p.1, p.2)) && p.1 > 0 {
        p.1 -= 1;
    }
    let ground = world.block(p.0, p.1, p.2);
    if ground != DIRT && ground != GRASS {
        return true;
    }
    // 源码这里写的是 LOG + `_getLeafType()`（3），不是叶子
    put(world, p, LOG, 3);
    for y in p.1..p.1 + 3 {
        let yo = y - p.1;
        let offs = 2 - yo;
        for x in (p.0 - offs)..=(p.0 + offs) {
            let xo = x - p.0;
            for z in (p.2 - offs)..=(p.2 + offs) {
                let zo = z - p.2;
                if xo.abs() != offs || zo.abs() != offs || random.next_int(2) != 0 {
                    let id = world.block(x, y, z);
                    if !is_block_solid(id) {
                        put(world, (x, y, z), LEAVES, 3);
                    }
                }
            }
        }
    }
    true
}

/// `HugeMushroomFeature::_canSurvive`
fn mushroom_can_survive(id: u8) -> bool {
    id == DIRT || id == GRASS || id == MYCELIUM
}

/// `HugeMushroomFeature::place`：`type<0` 时随机红/棕，`biome_id` 只用于沼泽水面蘑菇
pub fn place_huge_mushroom(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    biome_id: u8,
) -> bool {
    let mut origin = pos;
    let mushroom_type = random.next_int(2) as u8;
    let mut height = random.next_int(3) as i32 + 4;
    if random.next_int(12) == 0 {
        height *= 2;
    }
    if origin.1 < 1 || origin.1 + height + 1 >= 128 {
        return false;
    }

    let mut free = true;
    'outer: for y in origin.1..=origin.1 + 1 + height {
        let radius = if y <= origin.1 + 3 { 0 } else { 3 };
        for x in (origin.0 - radius)..=(origin.0 + radius) {
            for z in (origin.2 - radius)..=(origin.2 + radius) {
                if !(0..128).contains(&y) {
                    free = false;
                    break 'outer;
                }
                let id = world.block(x, y, z);
                if !is_free_material(id) {
                    free = false;
                    break 'outer;
                }
            }
        }
    }
    if !free {
        return false;
    }

    let below = world.block(origin.0, origin.1 - 1, origin.2);
    if !mushroom_can_survive(below) {
        // `BiomeType 15` = Swamp
        if !matches!(biome_id, 6 | 134) {
            return false;
        }
        let two_below = world.block(origin.0, origin.1 - 2, origin.2);
        let three_below = world.block(origin.0, origin.1 - 3, origin.2);
        if below != STILL_WATER
            || (!mushroom_can_survive(two_below)
                && (two_below != STILL_WATER || !mushroom_can_survive(three_below)))
        {
            return false;
        }
        let depth = if two_below == STILL_WATER { 2 } else { 1 };
        height += depth;
        origin.1 -= depth;
    }

    let cap_start = if mushroom_type == 1 {
        origin.1 + height - 3
    } else {
        origin.1 + height
    };
    for y in cap_start..=origin.1 + height {
        let mut radius = if y < origin.1 + height { 2 } else { 1 };
        if mushroom_type == 0 {
            radius = 3;
        }
        for x in (origin.0 - radius)..=(origin.0 + radius) {
            for z in (origin.2 - radius)..=(origin.2 + radius) {
                let mut data = 5i32;
                if x == origin.0 - radius {
                    data -= 1;
                }
                if x == origin.0 + radius {
                    data += 1;
                }
                if z == origin.2 - radius {
                    data -= 3;
                }
                if z == origin.2 + radius {
                    data += 3;
                }
                if mushroom_type == 0 || y < origin.1 + height {
                    if (x == origin.0 - radius || x == origin.0 + radius)
                        && (z == origin.2 - radius || z == origin.2 + radius)
                    {
                        continue;
                    }
                    if x == origin.0 - (radius - 1) && z == origin.2 - radius {
                        data = 1;
                    }
                    if x == origin.0 - radius && z == origin.2 - (radius - 1) {
                        data = 1;
                    }
                    if x == origin.0 + (radius - 1) && z == origin.2 - radius {
                        data = 3;
                    }
                    if x == origin.0 + radius && z == origin.2 - (radius - 1) {
                        data = 3;
                    }
                    if x == origin.0 - (radius - 1) && z == origin.2 + radius {
                        data = 7;
                    }
                    if x == origin.0 - radius && z == origin.2 + (radius - 1) {
                        data = 7;
                    }
                    if x == origin.0 + (radius - 1) && z == origin.2 + radius {
                        data = 9;
                    }
                    if x == origin.0 + radius && z == origin.2 + (radius - 1) {
                        data = 9;
                    }
                }
                if data == 5 && y < origin.1 + height {
                    data = 0;
                }
                if (data == 0 && origin.1 < origin.1 + height - 1)
                    || is_solid_blocking(world.block(x, y, z))
                {
                    continue;
                }
                let block = if mushroom_type == 0 {
                    BROWN_MUSHROOM_BLOCK
                } else {
                    RED_MUSHROOM_BLOCK
                };
                put(world, (x, y, z), block, data as u8);
            }
        }
    }

    for i in 0..height {
        let at = (origin.0, origin.1 + i, origin.2);
        if !is_solid_blocking(world.block(at.0, at.1, at.2)) {
            let block = if mushroom_type == 0 {
                BROWN_MUSHROOM_BLOCK
            } else {
                RED_MUSHROOM_BLOCK
            };
            put(world, at, block, 10);
        }
    }
    true
}

/// `MegaTreeFeature` 的公共部分（MegaPine / MegaJungle 共用）
struct MegaTree {
    base_height: i32,
    height_interval: i32,
    trunk_type: i32,
    leaf_type: i32,
}

impl MegaTree {
    /// `_calcTreeHeigth`
    fn calc_height(&self, random: &mut McpeRandom) -> i32 {
        let mut height = random.next_int(3) as i32 + self.base_height;
        if self.height_interval > 1 {
            height += random.next_int(self.height_interval as u32) as i32;
        }
        height
    }

    /// `_checkIsFree`
    fn check_is_free(&self, world: &GenWorld, pos: (i32, i32, i32), height: i32) -> bool {
        if pos.1 < 1 || pos.1 + height + 1 > 128 {
            return false;
        }
        for yo in 0..height + 2 {
            let radius = if yo == 0 { 1 } else { 2 };
            for xo in -radius..=radius {
                for zo in -radius..=radius {
                    let y = pos.1 + yo;
                    if !(0..128).contains(&y)
                        || !TreeFeature::is_free(world.block(pos.0 + xo, y, pos.2 + zo))
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `_makeDirtFloor`
    fn make_dirt_floor(&self, world: &mut GenWorld, pos: (i32, i32, i32)) -> bool {
        let below = (pos.0, pos.1 - 1, pos.2);
        let id = world.block(below.0, below.1, below.2);
        if (id == GRASS || id == DIRT || id == PODZOL) && pos.1 >= 2 {
            for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                put(world, (below.0 + dx, below.1, below.2 + dz), DIRT, 0);
            }
            return true;
        }
        false
    }

    /// `_prepareTree`
    fn prepare_tree(&self, world: &mut GenWorld, pos: (i32, i32, i32), height: i32) -> bool {
        if !self.check_is_free(world, pos, height) {
            return false;
        }
        self.make_dirt_floor(world, pos)
    }

    /// `_placeDoubleTrunkLeaves`
    fn place_double_trunk_leaves(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        level: i32,
    ) {
        let radius_sq = level * level;
        for dx in -level..level + 2 {
            let k = dx - 1;
            for dz in -level..level + 2 {
                let l = dz - 1;
                if dz * dz + dx * dx > radius_sq
                    && l * l + k * k > radius_sq
                    && l * l + dx * dx > radius_sq
                    && dz * dz + k * k > radius_sq
                {
                    continue;
                }
                let target = (pos.0 + dx, pos.1, pos.2 + dz);
                let existing = world.block(target.0, target.1, target.2);
                if (existing != LEAVES
                    || world.meta(target.0, target.1, target.2) != self.leaf_type as u8)
                    && !is_free_material(existing)
                {
                    continue;
                }
                put(world, target, LEAVES, self.leaf_type as u8);
            }
        }
    }

    /// `_placeSingleTrunkLeaves`
    fn place_single_trunk_leaves(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        level: i32,
    ) {
        let radius_sq = level * level;
        for dx in -level..=level {
            for dz in -level..=level {
                if radius_sq < dx * dx + dz * dz {
                    continue;
                }
                let target = (pos.0 + dx, pos.1, pos.2 + dz);
                if !is_free_material(world.block(target.0, target.1, target.2)) {
                    continue;
                }
                put(world, target, LEAVES, self.leaf_type as u8);
            }
        }
    }
}

/// `MegaPineTreeFeature::createCrown`
fn mega_pine_crown(
    world: &mut GenWorld,
    mega: &MegaTree,
    pos: (i32, i32, i32),
    radius: i32,
    random: &mut McpeRandom,
    is_spruce: bool,
) {
    let extra = random.next_int(5) as i32;
    let height = (if is_spruce { mega.base_height } else { 3 }) + extra;
    let mut previous_width = 0;
    for y in (pos.1 - height)..=pos.1 {
        let dy = pos.1 - y;
        let width = radius + ((dy as f32 / height as f32) * 3.5).floor() as i32;
        let extra_width = if dy > 0 && width == previous_width && (y & 1) == 0 {
            1
        } else {
            0
        };
        mega.place_double_trunk_leaves(world, (pos.0, y, pos.2), width + extra_width);
        previous_width = width;
    }
}

/// `MegaPineTreeFeature::place`（`is_spruce` 对应构造参数）
pub fn place_mega_pine(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    is_spruce: bool,
) -> bool {
    let mega = MegaTree {
        base_height: 13,
        height_interval: 15,
        trunk_type: 1,
        leaf_type: 1,
    };
    let height = mega.calc_height(random);
    if !mega.prepare_tree(world, pos, height) {
        return false;
    }
    mega_pine_crown(world, &mega, (pos.0, pos.1 + height, pos.2), 0, random, is_spruce);
    if height != 0 {
        let last = height - 1;
        let mut i = 0;
        loop {
            if is_free_material(world.block(pos.0, pos.1 + i, pos.2)) {
                put(world, (pos.0, pos.1 + i, pos.2), LOG, mega.trunk_type as u8);
            }
            if i < last {
                for (dx, dz) in [(1, 0), (1, 1), (0, 1)] {
                    let p = (pos.0 + dx, pos.1 + i, pos.2 + dz);
                    if is_free_material(world.block(p.0, p.1, p.2)) {
                        put(world, p, LOG, mega.trunk_type as u8);
                    }
                }
            }
            i += 1;
            if i == height {
                break;
            }
        }
    }
    true
}

/// `MegaJungleTreeFeature::_placeVine`
fn mega_jungle_vine(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    data: u8,
) {
    if random.next_int(3) > 0 && world.block(pos.0, pos.1, pos.2) == AIR {
        put(world, pos, VINE, data);
    }
}

/// `MegaJungleTreeFeature::_placeVines`
fn mega_jungle_vines(
    world: &mut GenWorld,
    mega: &MegaTree,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    y: i32,
    facing_a: u8,
    facing_b: u8,
) {
    if !is_free_material(world.block(pos.0, pos.1, pos.2)) {
        return;
    }
    put(world, pos, LOG, mega.trunk_type as u8);
    if y <= 0 {
        return;
    }
    let side = if facing_a == VINE_EAST {
        (pos.0 - 1, pos.1, pos.2)
    } else {
        (pos.0 + 1, pos.1, pos.2)
    };
    let other = if facing_b == VINE_NORTH {
        (pos.0, pos.1, pos.2 + 1)
    } else {
        (pos.0, pos.1, pos.2 - 1)
    };
    mega_jungle_vine(world, side, random, facing_a);
    mega_jungle_vine(world, other, random, facing_b);
}

/// `MegaJungleTreeFeature::place`（构造参数 10/20/3/3）
pub fn place_mega_jungle(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let mega = MegaTree {
        base_height: 10,
        height_interval: 20,
        trunk_type: 3,
        leaf_type: 3,
    };
    let height = mega.calc_height(random);
    if !mega.prepare_tree(world, pos, height) {
        return false;
    }

    // _createCrown(pos + height, 2)
    for dy in -2..=0 {
        mega.place_double_trunk_leaves(world, (pos.0, pos.1 + height + dy, pos.2), 3 - dy);
    }

    let mut y = pos.1 + height - 2 - random.next_int(4) as i32;
    while pos.1 + height / 2 < y {
        let angle = random.next_float() * mcpe_math::PI * 2.0;
        let mut trunk_x = pos.0;
        let mut trunk_z = pos.2;
        for step in 0..5 {
            trunk_x = pos.0 + (1.5 + mcpe_math::cos(angle) * step as f32) as i32;
            trunk_z = pos.2 + (1.5 + mcpe_math::sin(angle) * step as f32) as i32;
            put(
                world,
                (trunk_x, y - 3 + step / 2, trunk_z),
                LOG,
                mega.trunk_type as u8,
            );
        }
        let leaf_layers = 1 + random.next_int(2) as i32;
        for leaf_y in (y - leaf_layers)..=y {
            mega.place_single_trunk_leaves(
                world,
                (trunk_x, leaf_y, trunk_z),
                1 - (leaf_y - y),
            );
        }
        y -= 2 + random.next_int(4) as i32;
    }

    for level in 0..height {
        let trunk = (pos.0, pos.1 + level, pos.2);
        mega_jungle_vines(world, &mega, trunk, random, level, VINE_EAST, VINE_SOUTH);
        if level < height - 1 {
            mega_jungle_vines(
                world,
                &mega,
                (trunk.0 + 1, trunk.1, trunk.2),
                random,
                level,
                VINE_WEST,
                VINE_SOUTH,
            );
            mega_jungle_vines(
                world,
                &mega,
                (trunk.0 + 1, trunk.1, trunk.2 + 1),
                random,
                level,
                VINE_WEST,
                VINE_NORTH,
            );
            mega_jungle_vines(
                world,
                &mega,
                (trunk.0, trunk.1, trunk.2 + 1),
                random,
                level,
                VINE_EAST,
                VINE_NORTH,
            );
        }
    }
    true
}

/// `FancyTreeFeature` 的叶团坐标
struct FancyCoords {
    pos: (i32, i32, i32),
    branch_base: i32,
}

const FANCY_MAX_HEIGHT: i32 = 12;
const FANCY_BRANCH_RATIO: f32 = 0.618;
const FANCY_CAP_SCALE: f32 = 0.381;
const FANCY_FOLIAGE_LAYERS: i32 = 4;
const FANCY_MIN_BRANCH: i32 = 6;

/// `FancyTreeFeature::_getTreeShape`
fn fancy_tree_shape(height: i32, y: i32) -> f32 {
    let fh = height as f32;
    if (y as f32) < fh * 0.3 {
        return -1.0;
    }
    let half = fh * 0.5;
    let diff = half - y as f32;
    let mut radius = (((half * half - diff * diff) as f64).sqrt()) as f32;
    if diff == 0.0 {
        radius = half;
    } else if half <= diff.abs() {
        return 0.0;
    }
    radius * 0.5
}

/// `FancyTreeFeature::_getSteps`
fn fancy_steps(delta: (i32, i32, i32)) -> i32 {
    let (x, y, z) = (delta.0.abs(), delta.1.abs(), delta.2.abs());
    if x < z && y < z {
        z
    } else {
        x.max(y)
    }
}

/// `FancyTreeFeature::_checkLine`
fn fancy_check_line(world: &GenWorld, from: (i32, i32, i32), to: (i32, i32, i32)) -> i32 {
    let delta = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    let steps = fancy_steps(delta);
    if steps == 0 {
        return -1;
    }
    let inv = 1.0f32 / steps as f32;
    let (fx, fy, fz) = (
        inv * delta.0 as f32,
        inv * delta.1 as f32,
        inv * delta.2 as f32,
    );
    for i in 0..=steps {
        let x = from.0 + (0.5 + i as f32 * fx) as i32;
        let y = from.1 + (0.5 + i as f32 * fy) as i32;
        let z = from.2 + (0.5 + i as f32 * fz) as i32;
        if !TreeFeature::is_free(world.block(x, y, z)) {
            return i;
        }
    }
    -1
}

/// `FancyTreeFeature::_checkLocation`
fn fancy_check_location(world: &GenWorld, pos: (i32, i32, i32), height: &mut i32) -> bool {
    let below = world.block(pos.0, pos.1 - 1, pos.2);
    if below != DIRT && below != GRASS && below != FARMLAND {
        return false;
    }
    let top = (pos.0, pos.1 + (*height - 1), pos.2);
    let found = fancy_check_line(world, pos, top);
    if found == -1 {
        return true;
    }
    if found < FANCY_MIN_BRANCH {
        return false;
    }
    *height = found;
    true
}

/// `FancyTreeFeature::_getFoliageShape`
fn fancy_foliage_shape(layer: i32) -> f32 {
    if !(0..FANCY_FOLIAGE_LAYERS).contains(&layer) {
        return -1.0;
    }
    if layer == 0 || layer == FANCY_FOLIAGE_LAYERS - 1 {
        2.0
    } else {
        3.0
    }
}

/// `FancyTreeFeature::_crossection`
fn fancy_crossection(world: &mut GenWorld, pos: (i32, i32, i32), radius: f32, block: u8) {
    let r = (radius + 0.618) as i32;
    for dx in -r..r + 1 {
        for dz in -r..r + 1 {
            let fx = (dx.abs() as f32 + 0.5) as f64;
            let fz = (dz.abs() as f32 + 0.5) as f64;
            if fx * fx + fz * fz <= (radius * radius) as f64 {
                let target = (pos.0 + dx, pos.1, pos.2 + dz);
                if is_free_material(world.block(target.0, target.1, target.2)) {
                    put(world, target, block, 0);
                }
            }
        }
    }
}

/// `FancyTreeFeature::_getLogFacingData`
fn fancy_log_facing(from: (i32, i32, i32), to: (i32, i32, i32)) -> u8 {
    let dx = (to.0 - from.0).abs();
    let dz = (to.2 - from.2).abs();
    let extent = dx.max(dz);
    let mut data = 0;
    if extent > 0 {
        if dx == extent {
            data = 4;
        } else if dz == extent {
            data = 8;
        }
    }
    data
}

/// `FancyTreeFeature::_limb`
fn fancy_limb(world: &mut GenWorld, from: (i32, i32, i32), to: (i32, i32, i32), block: u8) {
    let delta = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
    let steps = fancy_steps(delta);
    if steps == 0 {
        put(world, from, block, 0);
        return;
    }
    let inv = 1.0f32 / steps as f32;
    let (fx, fy, fz) = (
        inv * delta.0 as f32,
        inv * delta.1 as f32,
        inv * delta.2 as f32,
    );
    for i in 0..=steps {
        let at = (
            from.0 + (i as f32 * fx + 0.5) as i32,
            from.1 + (i as f32 * fy + 0.5) as i32,
            from.2 + (i as f32 * fz + 0.5) as i32,
        );
        put(world, at, block, fancy_log_facing(from, at));
    }
}

/// `FancyTreeFeature::place`：大树（橡树 1/10、平原 1/3 等）
pub fn place_fancy(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let mut height = 5 + random.next_int(FANCY_MAX_HEIGHT as u32) as i32;
    if !fancy_check_location(world, pos, &mut height) {
        return false;
    }

    let mut trunk_height = (height as f32 * FANCY_BRANCH_RATIO) as i32;
    if trunk_height >= height {
        trunk_height = height - 1;
    }
    let clusters_per_y =
        (1.382f32 + (height as f32 / 13.0).powf(2.0)) as i32;
    let clusters_per_y = clusters_per_y.max(1);
    let trunk_top = pos.1 + trunk_height;
    let start = height - FANCY_FOLIAGE_LAYERS;
    let mut foliage = vec![FancyCoords {
        pos: (pos.0, pos.1 + start, pos.2),
        branch_base: trunk_top,
    }];

    for relative_y in (0..=start).rev() {
        let tree_shape = fancy_tree_shape(height, relative_y);
        if tree_shape < 0.0 {
            continue;
        }
        for _ in 0..clusters_per_y {
            let radius = tree_shape * (random.next_float() + 0.328);
            let angle = random.next_float() * 2.0 * mcpe_math::PI;
            let x = (radius * mcpe_math::sin(angle) + 0.5) as i32;
            let z = (radius * mcpe_math::cos(angle) + 0.5) as i32;
            let check_start = (pos.0 + x, pos.1 + relative_y - 1, pos.2 + z);
            let check_end = (
                check_start.0,
                check_start.1 + FANCY_FOLIAGE_LAYERS,
                check_start.2,
            );
            if fancy_check_line(world, check_start, check_end) != -1 {
                continue;
            }
            let dx = pos.0 - check_start.0;
            let dz = pos.2 - check_start.2;
            let distance = ((dx * dx + dz * dz) as f64).sqrt() as f32;
            let branch_height = check_start.1 as f32 - distance * FANCY_CAP_SCALE;
            let branch_top = if branch_height > trunk_top as f32 {
                trunk_top
            } else {
                branch_height as i32
            };
            if fancy_check_line(world, (pos.0, branch_top, pos.2), check_start) != -1 {
                continue;
            }
            foliage.push(FancyCoords {
                pos: check_start,
                branch_base: branch_top,
            });
        }
    }

    for coords in &foliage {
        for layer in 0..FANCY_FOLIAGE_LAYERS {
            fancy_crossection(
                world,
                (coords.pos.0, coords.pos.1 + layer, coords.pos.2),
                fancy_foliage_shape(layer),
                LEAVES,
            );
        }
    }
    fancy_limb(world, pos, (pos.0, pos.1 + trunk_height, pos.2), LOG);
    for coords in &foliage {
        let dy = coords.branch_base - pos.1;
        if dy as f32 >= height as f32 * 0.2 {
            fancy_limb(world, (pos.0, coords.branch_base, pos.2), coords.pos, LOG);
        }
    }
    true
}

/// `RoofTreeFeature::_placeVine`
fn roof_place_vine(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    data: u8,
) {
    if random.next_int(7) > 0 && world.is_empty_block(pos.0, pos.1, pos.2) {
        put(world, pos, VINE, data);
    }
}

/// `RoofTreeFeature::_placeVines`：2×2 深色橡木树干 + 可选藤蔓
fn roof_place_vines(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    vine: bool,
    data_x: u8,
    data_z: u8,
) {
    if !is_free_material(world.block(pos.0, pos.1, pos.2)) {
        return;
    }
    put(world, pos, LOG2, 1);
    if !vine {
        return;
    }
    let side = if data_x == VINE_EAST {
        (pos.0 - 1, pos.1, pos.2)
    } else {
        (pos.0 + 1, pos.1, pos.2)
    };
    let front = if data_z == VINE_NORTH {
        (pos.0, pos.1, pos.2 + 1)
    } else {
        (pos.0, pos.1, pos.2 - 1)
    };
    roof_place_vine(world, side, random, data_x);
    roof_place_vine(world, front, random, data_z);
}

/// `RoofTreeFeature::_placeLeafAt`：空气或**材质 24**。
///
/// 材质 24 在 MCPE 里是南瓜/西瓜（86/91/103），源码确实只让深色橡木叶替换
/// 空气和瓜类；远程实现也照抄了这一行为，这里保持一致。
fn roof_leaf_at(world: &mut GenWorld, pos: (i32, i32, i32)) {
    let id = world.block(pos.0, pos.1, pos.2);
    if id == AIR || matches!(id, PUMPKIN | LIT_PUMPKIN | MELON) {
        put(world, pos, LEAVES2, 1);
    }
}

/// `RoofTreeFeature::_placeLeafs`
fn roof_place_leafs(
    world: &mut GenWorld,
    top: (i32, i32, i32),
    base: (i32, i32, i32),
    random: &mut McpeRandom,
) {
    let leaf = |world: &mut GenWorld, dx: i32, dy: i32, dz: i32| {
        roof_leaf_at(world, (top.0 + dx, top.1 + dy, top.2 + dz));
    };
    for x in -2..1 {
        for z in -2..1 {
            leaf(world, x, -1, z);
            leaf(world, 1 - x, -1, z);
            leaf(world, x, -1, 1 - z);
            leaf(world, 1 - x, -1, 1 - z);
            if (x < -1 && z < 0) || (x == -1 && z == -2) {
                continue;
            }
            leaf(world, x, 1, z);
            leaf(world, 1 - x, 1, z);
            leaf(world, x, 1, 1 - z);
            leaf(world, 1 - x, 1, 1 - z);
        }
    }

    if random.next_boolean() {
        leaf(world, 0, 2, 0);
        leaf(world, 1, 2, 0);
        leaf(world, 1, 2, 1);
        leaf(world, 0, 2, 1);
    }

    for x in -3i32..5 {
        for z in -3i32..5 {
            if (x == -3 && z == -3)
                || (x == -3 && z == 4)
                || (x == 4 && z == -3)
                || (x == 4 && z == 4)
                || (x.abs() >= 3 && z.abs() >= 3)
            {
                continue;
            }
            leaf(world, x, 0, z);
        }
    }

    for x in -1..3 {
        for z in -1..3 {
            if (0..=1).contains(&x) && (0..=1).contains(&z) {
                continue;
            }
            if random.next_int(3) > 0 {
                continue;
            }
            let length = random.next_int(3) as i32 + 2;
            for i in 0..length {
                put(world, (base.0 + x, top.1 - i - 1, base.2 + z), LOG2, 1);
            }
            for lx in -1..2 {
                for lz in -1..2 {
                    leaf(world, x + lx, 0, z + lz);
                }
            }
            for lx in -2i32..3 {
                for lz in -2i32..3 {
                    if lx.abs() == 2 && lz.abs() == 2 {
                        continue;
                    }
                    leaf(world, x + lx, -1, z + lz);
                }
            }
        }
    }
}

/// `RoofTreeFeature::place`：深色橡木（log2/leaves2 data 1）
pub fn place_roof(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
) -> bool {
    let tree = TreeFeature::new(false, 1, 1, false);
    let height = random.next_int(3) as i32 + random.next_int(2) as i32 + 6;
    let mut placed = tree.prepare_spawn(world, pos, height);
    if placed && pos.1 >= 128 - height - 1 {
        placed = false;
    }
    if !placed {
        return false;
    }

    for (dx, dz) in [(0, 0), (1, 0), (1, 1), (0, 1)] {
        put(world, (pos.0 + dx, pos.1 - 1, pos.2 + dz), DIRT, 0);
    }
    let dir = random.next_int(4) as usize;
    let bend_start = height - random.next_int(4) as i32;
    let mut bend_count = 2 - random.next_int(3) as i32;
    let mut tree_pos = pos;
    let vines = random.next_int(6) == 0;
    let mut top = 0;
    for i in 0..height {
        if i >= bend_start && bend_count > 0 {
            tree_pos.0 += DIR_STEP_X[dir];
            tree_pos.2 += DIR_STEP_Z[dir];
            bend_count -= 1;
        }
        tree_pos.1 = pos.1 + i;
        if is_free_material(world.block(tree_pos.0, tree_pos.1, tree_pos.2)) {
            top = tree_pos.1;
            let log_pos = (pos.0, pos.1 + i, pos.2);
            roof_place_vines(world, log_pos, random, vines, VINE_EAST, VINE_SOUTH);
            roof_place_vines(
                world,
                (log_pos.0 + 1, log_pos.1, log_pos.2),
                random,
                vines,
                VINE_WEST,
                VINE_SOUTH,
            );
            roof_place_vines(
                world,
                (log_pos.0 + 1, log_pos.1, log_pos.2 + 1),
                random,
                vines,
                VINE_WEST,
                VINE_NORTH,
            );
            roof_place_vines(
                world,
                (log_pos.0, log_pos.1, log_pos.2 + 1),
                random,
                vines,
                VINE_EAST,
                VINE_NORTH,
            );
        }
    }
    tree_pos.1 = top;
    roof_place_leafs(world, tree_pos, pos, random);
    true
}

/// 按 `select_tree` 的结果分派到具体树种
pub fn place_tree(
    kind: TreeKind,
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    biome_id: u8,
) -> bool {
    match kind {
        TreeKind::Oak => place_oak(world, pos, random),
        TreeKind::BigTree => place_fancy(world, pos, random),
        TreeKind::Birch => place_birch(world, pos, random, false),
        TreeKind::TallBirch => place_birch(world, pos, random, true),
        TreeKind::Spruce => place_spruce(world, pos, random),
        TreeKind::Pine => place_pine(world, pos, random),
        TreeKind::MegaPine => place_mega_pine(world, pos, random, false),
        TreeKind::MegaSpruce => place_mega_pine(world, pos, random, true),
        TreeKind::Roof => place_roof(world, pos, random),
        TreeKind::Swamp => place_swamp(world, pos, random),
        TreeKind::Jungle => place_jungle(world, pos, random),
        TreeKind::MegaJungle => place_mega_jungle(world, pos, random),
        TreeKind::GroundBush => place_ground_bush(world, pos, random),
        TreeKind::Acacia => place_acacia(world, pos, random),
        TreeKind::HugeMushroom => place_huge_mushroom(world, pos, random, biome_id),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::STONE;

    /// 3×3 平地：石头到 y=62、草在 y=63、上面空气
    fn grass_world() -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..63 {
                            chunk.set_block(x, y, z, STONE);
                        }
                        chunk.set_block(x, 63, z, GRASS);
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
    fn oak_places_trunk_and_leaves() {
        let mut chunks = grass_world();
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(17);
            assert!(place_oak(&mut world, (8, 64, 8), &mut random));
        }
        assert!(count(&chunks, LOG) >= 4, "树干太短");
        assert!(count(&chunks, LEAVES) > 0, "没有树叶");
        // 树根下变成泥土
        assert_eq!(chunks[&(0, 0)].block(8, 63, 8), DIRT);
    }

    #[test]
    fn oak_is_deterministic() {
        let mut a = grass_world();
        {
            let mut world = GenWorld::new(&mut a);
            place_oak(&mut world, (8, 64, 8), &mut McpeRandom::new(99));
        }
        let mut b = grass_world();
        {
            let mut world = GenWorld::new(&mut b);
            place_oak(&mut world, (8, 64, 8), &mut McpeRandom::new(99));
        }
        assert_eq!(a[&(0, 0)].serialize(), b[&(0, 0)].serialize());
    }

    fn check_tree(
        name: &str,
        place: fn(&mut GenWorld, (i32, i32, i32), &mut McpeRandom) -> bool,
        log_data: u8,
    ) {
        let mut chunks = grass_world();
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(5);
            assert!(place(&mut world, (8, 64, 8), &mut random), "{name} 放置失败");
        }
        let chunk = &chunks[&(0, 0)];
        let mut logs = 0;
        for y in 0..128 {
            if chunk.block(8, y, 8) == LOG {
                assert_eq!(chunk.meta(8, y, 8), log_data, "{name} 树干 data");
                logs += 1;
            }
        }
        assert!(logs > 0, "{name} 没有树干");
        assert!(count(&chunks, LEAVES) > 0, "{name} 没有树叶");
    }

    #[test]
    fn birch_and_conifers_use_their_own_data() {
        check_tree("birch", |w, p, r| place_birch(w, p, r, false), 2);
        check_tree("spruce", place_spruce, 1);
        check_tree("pine", place_pine, 1);
    }

    #[test]
    fn trees_need_soil_below() {
        let mut chunks = grass_world();
        // 把树根位置换成石头（不是可种植方块）
        chunks.get_mut(&(0, 0)).unwrap().set_block(8, 63, 8, STONE);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(3);
            assert!(!place_oak(&mut world, (8, 64, 8), &mut random));
        }
        assert_eq!(count(&chunks, LOG), 0);
    }

    /// 与 `/tmp/treeref.cpp` 相同的遍历顺序（cx,cz,x,z,y），方块+data 都入哈希
    fn fnv_world(chunks: &HashMap<(i32, i32), Chunk>) -> (u64, usize) {
        let mut h = 1_469_598_103_934_665_603u64;
        let mut non_air = 0;
        for cx in -1..=1 {
            for cz in -1..=1 {
                let chunk = &chunks[&(cx, cz)];
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            let id = chunk.block(x, y, z);
                            h ^= id as u64;
                            h = h.wrapping_mul(1_099_511_628_211);
                            h ^= chunk.meta(x, y, z) as u64;
                            h = h.wrapping_mul(1_099_511_628_211);
                            if id != AIR {
                                non_air += 1;
                            }
                        }
                    }
                }
            }
        }
        (h, non_air)
    }

    fn run_tree(kind: &str, seed: u32) -> (u64, usize) {
        let mut chunks = grass_world();
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(seed);
            match kind {
                "oak" => place_oak(&mut world, (8, 64, 8), &mut random),
                "birch" => place_birch(&mut world, (8, 64, 8), &mut random, false),
                "tallbirch" => place_birch(&mut world, (8, 64, 8), &mut random, true),
                "spruce" => place_spruce(&mut world, (8, 64, 8), &mut random),
                "pine" => place_pine(&mut world, (8, 64, 8), &mut random),
                "roof" => place_roof(&mut world, (8, 64, 8), &mut random),
                _ => unreachable!(),
            };
        }
        fnv_world(&chunks)
    }

    /// 黄金向量来自 `/tmp/treeref.cpp`（真源码 TreeFeature/Oak/Birch/Spruce/Pine，
    /// 平坦草世界，位置 (8,64,8)）。
    #[test]
    fn matches_source_reference() {
        let cases: [(&str, u32, u64, usize); 30] = [
            ("oak", 0, 0x28b2_f149_1224_9a10, 147519),
            ("oak", 1, 0x9d83_f0b0_8cb4_72ef, 147523),
            ("oak", 5, 0x1795_a2cf_facd_1d50, 147515),
            ("oak", 17, 0xf589_d2fb_1d6f_985a, 147514),
            ("oak", 99, 0x8e8a_e2c7_4ec0_2458, 147515),
            ("birch", 0, 0x48f6_7aad_d549_aec1, 147521),
            ("birch", 1, 0x536f_043f_cf7c_b1ca, 147518),
            ("birch", 5, 0xf3d6_0255_fbb0_b451, 147517),
            ("birch", 17, 0x3981_37e3_9fff_6691, 147515),
            ("birch", 99, 0x835d_f4f9_8820_2195, 147516),
            ("tallbirch", 0, 0xfac3_d0fb_ca1c_0c5e, 147523),
            ("tallbirch", 1, 0xa1f8_aabd_7002_c8c5, 147522),
            ("tallbirch", 5, 0x684e_13e7_1b4b_70f2, 147521),
            ("tallbirch", 17, 0x7f1c_d09f_9a22_ee89, 147521),
            ("tallbirch", 99, 0xf12a_361a_6ddf_b2e6, 147521),
            ("spruce", 0, 0x79f0_c29a_ac19_3d3f, 147495),
            ("spruce", 1, 0x35ed_9ff2_e635_0ad9, 147516),
            ("spruce", 5, 0x2ad8_72df_1d47_16dd, 147566),
            ("spruce", 17, 0x9e7f_896a_340e_d3e6, 147562),
            ("spruce", 99, 0x0a83_e75d_f07d_e839, 147496),
            ("pine", 0, 0x3655_df82_3830_9c0a, 147556),
            ("pine", 1, 0x42b3_3e9f_44fa_9a82, 147552),
            ("pine", 5, 0xa473_09e9_1c7b_bc68, 147493),
            ("pine", 17, 0x5a5a_0ad2_1687_348a, 147516),
            ("pine", 99, 0x28ee_157c_2c94_5da0, 147513),
            ("roof", 0, 0xc8c9_c7c5_1191_f5e1, 147623),
            ("roof", 1, 0x6ba7_530b_bea3_6008, 147624),
            ("roof", 5, 0xf226_3794_f633_ada0, 147624),
            ("roof", 17, 0x67ba_8af6_44ae_46ed, 147605),
            ("roof", 99, 0xf0ee_d296_05ed_a89c, 147614),
        ];
        for (kind, seed, hash, non_air) in cases {
            let (h, n) = run_tree(kind, seed);
            assert_eq!(h, hash, "{kind} seed {seed} 哈希");
            assert_eq!(n, non_air, "{kind} seed {seed} 非空气数");
        }
    }

    /// 在平坦草地上尝试放置新树种，返回成功的那份世界
    fn first_ok(kind: &str) -> HashMap<(i32, i32), Chunk> {
        for seed in 0..32u32 {
            let mut chunks = grass_world();
            let ok = {
                let mut world = GenWorld::new(&mut chunks);
                let mut random = McpeRandom::new(seed);
                match kind {
                    "jungle" => place_jungle(&mut world, (8, 64, 8), &mut random),
                    "swamp" => place_swamp(&mut world, (8, 64, 8), &mut random),
                    "acacia" => place_acacia(&mut world, (8, 64, 8), &mut random),
                    "ground_bush" => place_ground_bush(&mut world, (8, 64, 8), &mut random),
                    "mushroom" => place_huge_mushroom(&mut world, (8, 64, 8), &mut random, 1),
                    "mega_pine" => place_mega_pine(&mut world, (8, 64, 8), &mut random, false),
                    "mega_spruce" => place_mega_pine(&mut world, (8, 64, 8), &mut random, true),
                    "mega_jungle" => place_mega_jungle(&mut world, (8, 64, 8), &mut random),
                    "fancy" => place_fancy(&mut world, (8, 64, 8), &mut random),
                    _ => unreachable!(),
                }
            };
            if ok {
                return chunks;
            }
        }
        panic!("{kind} 在 32 个种子里都没放置成功");
    }

    fn has_meta(chunks: &HashMap<(i32, i32), Chunk>, id: u8, data: u8) -> bool {
        chunks.values().any(|chunk| {
            (0..16).any(|x| {
                (0..16).any(|z| {
                    (0..128).any(|y| chunk.block(x, y, z) == id && chunk.meta(x, y, z) == data)
                })
            })
        })
    }

    #[test]
    fn exotic_trees_place_their_blocks() {
        let jungle = first_ok("jungle");
        assert!(has_meta(&jungle, LOG, 3), "丛林树干 data 应为 3");
        assert!(has_meta(&jungle, LEAVES, 3));

        let swamp = first_ok("swamp");
        assert!(has_meta(&swamp, LOG, 0), "沼泽树干 data 0");
        assert!(count(&swamp, LEAVES) > 0);

        let acacia = first_ok("acacia");
        assert!(count(&acacia, LOG2) > 0, "金合欢用 log2");
        assert!(count(&acacia, LEAVES2) > 0, "金合欢用 leaves2");

        let bush = first_ok("ground_bush");
        assert_eq!(bush[&(0, 0)].block(8, 63, 8), LOG, "地面灌木在草地上写原木");
        assert_eq!(bush[&(0, 0)].meta(8, 63, 8), 3);

        let mushroom = first_ok("mushroom");
        assert!(
            count(&mushroom, BROWN_MUSHROOM_BLOCK) + count(&mushroom, RED_MUSHROOM_BLOCK) > 0,
            "巨型蘑菇没有方块"
        );

        let mega_pine = first_ok("mega_pine");
        assert!(has_meta(&mega_pine, LOG, 1), "巨型松树 data 1");
        assert!(count(&mega_pine, LEAVES) > 0);

        let mega_spruce = first_ok("mega_spruce");
        assert!(has_meta(&mega_spruce, LOG, 1));

        let mega_jungle = first_ok("mega_jungle");
        assert!(has_meta(&mega_jungle, LOG, 3), "巨型丛林 data 3");

        let fancy = first_ok("fancy");
        assert!(count(&fancy, LOG) > 0 && count(&fancy, LEAVES) > 0, "Fancy 大树");
    }
}
