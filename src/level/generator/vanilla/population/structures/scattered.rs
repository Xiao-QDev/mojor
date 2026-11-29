//! `RandomScatteredLargeFeature` / `ScatteredFeatureStart` / `ScatteredFeaturePiece`
//! / `DesertPyramidPiece` / `SwamplandHut`
//! （MCPE 0.14.1 `world/level/levelgen/structure/` 下同名文件）。
//!
//! 该源码树没有 JungleTemple，所以“散落结构”只有沙漠金字塔与沼泽女巫小屋。
//! `apply` 阶段在 ±8 区块内按 32/8 的网格找候选点（每个候选都重新 `setSeed`），
//! `postProcess` 阶段才写方块，并且只落当前区块列框内的格子。
//!
//! 与其它结构一样，缓存只省重复计算：起点只依赖坐标、群系与种子。
//! 女巫小屋的 `field48`（平均地面高度）和金字塔的 4 个 `hasPlacedChest`
//! 会随 `postProcess` 改变，必须留在缓存对象里，跨区块保持。

use std::collections::HashMap;

use crate::level::generator::blocks::{
    AIR, CAULDRON_BLOCK, CHEST, FLOWER_POT_BLOCK, LOG, SANDSTONE, STAINED_CLAY, STONE_SLAB,
};
use crate::level::generator::genlayer::BiomeGen;
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::world::GenWorld;

use super::bounding_box::BoundingBox;
use super::monster_room::add_chest_items_with;
use super::piece::{self, OrientedBlock, Piece};

// 结构用到的方块 id（与 MCPE Block.cpp 的注册值一致）
const WOOD_PLANKS: u8 = 5;
const TNT: u8 = 46;
const WORKBENCH: u8 = 58;
const STONE_PRESSURE_PLATE: u8 = 70;
const FENCE: u8 = 85;
const SANDSTONE_STAIRS: u8 = 128;
const SPRUCE_STAIRS: u8 = 134;

// 群系 id（Biome.cpp::initBiomes；mutated = 原 id + 128）
const DESERT: u8 = 2;
const SWAMPLAND: u8 = 6;
const DESERT_HILLS: u8 = 17;
const SWAMPLAND_MUTATED: u8 = 134;

/// `RandomScatteredLargeFeature` 的 spacing / separation
const SPACING: i32 = 32;
const SEPARATION: i32 = 8;
/// `LargeFeature::radius`
const RADIUS: i32 = 8;
/// `ScatteredFeaturePiece` 构造时的 y
const START_Y: i32 = 64;

/// 沙漠金字塔宝箱 `(权重, 最少, 最多)`
const PYRAMID_TREASURE: [(i32, i32, i32); 6] = [
    (3, 1, 3),
    (10, 1, 5),
    (15, 2, 7),
    (2, 1, 3),
    (20, 4, 6),
    (16, 3, 7),
];

/// `Direction::DIRECTION_OPPOSITE`
const DIRECTION_OPPOSITE: [u8; 4] = [2, 3, 0, 1];
/// `Direction::STEP_X` / `STEP_Z`
const STEP_X: [i32; 4] = [0, -1, 0, 1];
const STEP_Z: [i32; 4] = [1, 0, -1, 0];

/// 一个散落结构片段（源码的 `ScatteredFeaturePiece` 及其两个子类）
struct ScatteredPiece {
    base: Piece,
    width: i32,
    depth: i32,
    /// `field48`：首次 `postProcess` 时算出的平均地面高度，-1 表示还没算
    h_pos: i32,
    kind: Kind,
}

enum Kind {
    Pyramid { has_placed_chest: [bool; 4] },
    Hut,
}

/// `ScatteredFeatureStart`：外框 + 片段（本源码树每个起点只有一个片段）
pub struct Start {
    bounding_box: BoundingBox,
    pieces: Vec<ScatteredPiece>,
}

/// `RandomScatteredLargeFeature::apply`：为 `chunk_x/z` 周围 ±8 的候选区块建起点。
pub fn prepare(
    cache: &mut HashMap<(i32, i32), Option<Start>>,
    biomes: &BiomeGen,
    seed: u32,
    chunk_x: i32,
    chunk_z: i32,
) {
    // LargeFeature::apply 先把随机源按世界种子复位，再取两个奇数比例
    let mut random = McpeRandom::new(seed);
    let x_scale = random.next_int31() / 2 * 2 + 1;
    let z_scale = random.next_int31() / 2 * 2 + 1;

    for x in chunk_x - RADIUS..=chunk_x + RADIUS {
        for z in chunk_z - RADIUS..=chunk_z + RADIUS {
            if cache.contains_key(&(x, z)) {
                continue;
            }
            let position_seed = (x as u32)
                .wrapping_mul(x_scale as u32)
                .wrapping_add((z as u32).wrapping_mul(z_scale as u32))
                ^ seed;
            random.set_seed(position_seed);
            // StructureFeature::addFeature：先无条件消耗一次
            random.genrand_int32();
            if !is_feature_chunk(&mut random, biomes, x, z) {
                // 负结果也缓存，避免邻区重复扫描
                cache.insert((x, z), None);
                continue;
            }
            let biome = biomes.biome_at(x * 16 + 8, z * 16 + 8);
            cache.insert((x, z), Some(create_start(biome, x, z)));
        }
    }
}

/// `RandomScatteredLargeFeature::isFeatureChunk`：32 格网格 + 四种群系
fn is_feature_chunk(
    random: &mut McpeRandom,
    biomes: &BiomeGen,
    chunk_x: i32,
    chunk_z: i32,
) -> bool {
    let mut x = chunk_x;
    let mut z = chunk_z;
    if x < 0 {
        x += 1 - SPACING;
    }
    if z < 0 {
        z += 1 - SPACING;
    }
    let span = (SPACING - SEPARATION) as u32;
    let sx = x / SPACING * SPACING + random.next_int(span) as i32;
    let sz = z / SPACING * SPACING + random.next_int(span) as i32;
    if chunk_x != sx || chunk_z != sz {
        return false;
    }
    matches!(
        biomes.biome_at(chunk_x * 16 + 8, chunk_z * 16 + 8),
        DESERT | DESERT_HILLS | SWAMPLAND | SWAMPLAND_MUTATED
    )
}

/// `ScatteredFeatureStart` 构造：按群系放女巫小屋或沙漠金字塔
fn create_start(biome: u8, chunk_x: i32, chunk_z: i32) -> Start {
    let x = chunk_x * 16;
    let z = chunk_z * 16;
    let piece = if biome == SWAMPLAND || biome == SWAMPLAND_MUTATED {
        ScatteredPiece::hut(x, z)
    } else {
        // isFeatureChunk 已保证只剩沙漠系；源码里其它群系会得到空 components
        ScatteredPiece::pyramid(x, z)
    };
    let bounding_box = piece.base.bounding_box;
    Start {
        bounding_box,
        pieces: vec![piece],
    }
}

impl ScatteredPiece {
    fn new(x: i32, z: i32, width: i32, height: i32, depth: i32, kind: Kind) -> Self {
        Self {
            // ScatteredFeaturePiece 构造：朝向固定 0，piece_type 0
            base: Piece {
                bounding_box: BoundingBox::new(
                    x,
                    START_Y,
                    z,
                    x + width - 1,
                    START_Y + height - 1,
                    z + depth - 1,
                ),
                orientation: 0,
                piece_type: 0,
            },
            width,
            depth,
            h_pos: -1,
            kind,
        }
    }

    /// `DesertPyramidPiece`：21×15×21
    fn pyramid(x: i32, z: i32) -> Self {
        Self::new(
            x,
            z,
            21,
            15,
            21,
            Kind::Pyramid {
                has_placed_chest: [false; 4],
            },
        )
    }

    /// `SwamplandHut`：7×7×9
    fn hut(x: i32, z: i32) -> Self {
        Self::new(x, z, 7, 7, 9, Kind::Hut)
    }

    /// `postProcess`：返回 false 时源码会把该片段从起点里删掉
    fn post_process(
        &mut self,
        world: &mut GenWorld,
        random: &mut McpeRandom,
        column: &BoundingBox,
    ) -> bool {
        // 先做小屋的地面高度校正（需要 &mut self），再拆字段借用
        if matches!(&self.kind, Kind::Hut) && !self.update_average_ground_height(world, column, 1) {
            return false;
        }
        let base = &self.base;
        match &mut self.kind {
            Kind::Pyramid { has_placed_chest } => {
                pyramid_post(
                    world,
                    random,
                    base,
                    self.width,
                    self.depth,
                    column,
                    has_placed_chest,
                );
                true
            }
            Kind::Hut => {
                hut_post(world, random, base, column);
                true
            }
        }
    }

    /// `ScatteredFeaturePiece::updateAverageGroundHeight`
    fn update_average_ground_height(
        &mut self,
        world: &GenWorld,
        column: &BoundingBox,
        y_offset: i32,
    ) -> bool {
        if self.h_pos >= 0 {
            return true;
        }
        let bb = self.base.bounding_box;
        let mut sum = 0i32;
        let mut count = 0i32;
        for z in bb.z0..=bb.z1 {
            for x in bb.x0..=bb.x1 {
                if column.is_inside(x, START_Y, z) {
                    count += 1;
                    // `getTopSolidBlock(BlockPos(x, 64, z), true)`：从 y=64 往下扫。
                    // 恢复出的 `Dimension::getSpawnYPosition()` 返回 0，所以
                    // `top < ground ? ground : top` 实际就是 top。
                    sum += world.top_solid_block(x, START_Y, z, true) as i32;
                }
            }
        }
        if count == 0 {
            return false;
        }
        self.h_pos = sum / count;
        let dy = self.h_pos - self.base.bounding_box.y0 + y_offset;
        self.base.bounding_box.shift_y(dy);
        true
    }
}

/// `RandomScatteredLargeFeature::postProcess`：处理与当前区块相交的起点
pub fn post_process(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    chunk_x: i32,
    chunk_z: i32,
    cache: &mut HashMap<(i32, i32), Option<Start>>,
) -> bool {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    let column = BoundingBox::new(base_x, 1, base_z, base_x + 15, 512, base_z + 15);
    // 按特征区块坐标排序，保证跨区块结果可复现（源码用 std::map 顺序）
    let mut keys: Vec<(i32, i32)> = cache
        .iter()
        .filter_map(|(key, start)| start.as_ref().map(|_| *key))
        .collect();
    keys.sort_unstable();

    let mut touched = false;
    for key in keys {
        let Some(entry) = cache.get_mut(&key) else {
            continue;
        };
        let Some(start) = entry.as_mut() else {
            continue;
        };
        // StructureFeature::postProcess 用的是 `baseX + 16` 的 XZ 相交
        if !intersects_xz(&start.bounding_box, base_x, base_z) {
            continue;
        }
        start.post_process(world, random, &column);
        touched = true;
    }
    touched
}

/// `StructureFeature::postProcess` 里的 XZ 相交（y 不参与）
fn intersects_xz(bounds: &BoundingBox, base_x: i32, base_z: i32) -> bool {
    bounds.x1 >= base_x
        && bounds.x0 <= base_x + 16
        && bounds.z1 >= base_z
        && bounds.z0 <= base_z + 16
}

impl Start {
    fn post_process(&mut self, world: &mut GenWorld, random: &mut McpeRandom, column: &BoundingBox) {
        self.pieces.retain_mut(|piece| {
            if !piece.base.bounding_box.intersects(column) {
                return true;
            }
            piece.post_process(world, random, column)
        });
    }
}

/// `DesertPyramidPiece::postProcess`
#[allow(clippy::too_many_arguments)]
fn pyramid_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    width: i32,
    depth: i32,
    column: &BoundingBox,
    has_placed_chest: &mut [bool; 4],
) {
    let sandstone = SANDSTONE;
    piece::generate_box(
        world, piece, column, 0, -4, 0, width - 1, 0, depth - 1, sandstone, 0, sandstone, 0, false,
    );
    for i in 1..=9 {
        piece::generate_box(
            world,
            piece,
            column,
            i,
            i,
            i,
            width - 1 - i,
            i,
            depth - 1 - i,
            sandstone,
            0,
            sandstone,
            0,
            false,
        );
        piece::generate_box(
            world,
            piece,
            column,
            i + 1,
            i,
            i + 1,
            width - 2 - i,
            i,
            depth - 2 - i,
            AIR,
            0,
            AIR,
            0,
            false,
        );
    }
    for x in 0..width {
        for z in 0..depth {
            piece::fill_column_down(world, piece, column, sandstone, 0, x, -5, z);
        }
    }

    let stairs3 = piece.orientation_data(OrientedBlock::Stairs, 3);
    let stairs2 = piece.orientation_data(OrientedBlock::Stairs, 2);
    let stairs0 = piece.orientation_data(OrientedBlock::Stairs, 0);
    let stairs1 = piece.orientation_data(OrientedBlock::Stairs, 1);
    let orange = stained_clay_data(14);
    let blue = stained_clay_data(4);

    piece::generate_box(world, piece, column, 0, 0, 0, 4, 9, 4, sandstone, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 1, 10, 1, 3, 10, 3, sandstone, 0, sandstone, 0, false);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs3, 2, 10, 0);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs2, 2, 10, 4);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs0, 0, 10, 2);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs1, 4, 10, 2);
    piece::generate_box(
        world,
        piece,
        column,
        width - 5,
        0,
        0,
        width - 1,
        9,
        4,
        sandstone,
        0,
        AIR,
        0,
        false,
    );
    piece::generate_box(
        world,
        piece,
        column,
        width - 4,
        10,
        1,
        width - 2,
        10,
        3,
        sandstone,
        0,
        sandstone,
        0,
        false,
    );
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs3, width - 3, 10, 0);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs2, width - 3, 10, 4);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs0, width - 5, 10, 2);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs1, width - 1, 10, 2);

    piece::generate_box(world, piece, column, 8, 0, 0, 12, 4, 4, sandstone, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 9, 1, 0, 11, 3, 4, AIR, 0, AIR, 0, false);
    for (x, y, z) in [
        (9, 1, 1),
        (9, 2, 1),
        (9, 3, 1),
        (10, 3, 1),
        (11, 3, 1),
        (11, 2, 1),
        (11, 1, 1),
    ] {
        piece::place_block(world, piece, column, SANDSTONE, 2, x, y, z);
    }
    piece::generate_box(world, piece, column, 4, 1, 1, 8, 3, 3, sandstone, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 4, 1, 2, 8, 2, 2, AIR, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 12, 1, 1, 16, 3, 3, sandstone, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 12, 1, 2, 16, 2, 2, AIR, 0, AIR, 0, false);

    piece::generate_box(
        world,
        piece,
        column,
        5,
        4,
        5,
        width - 6,
        4,
        depth - 6,
        sandstone,
        0,
        sandstone,
        0,
        false,
    );
    piece::generate_box(world, piece, column, 9, 4, 9, 11, 4, 11, AIR, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 8, 1, 8, 8, 3, 8, sandstone, 2, sandstone, 0, false);
    piece::generate_box(world, piece, column, 12, 1, 8, 12, 3, 8, sandstone, 2, sandstone, 0, false);
    piece::generate_box(world, piece, column, 8, 1, 12, 8, 3, 12, sandstone, 2, sandstone, 0, false);
    piece::generate_box(world, piece, column, 12, 1, 12, 12, 3, 12, sandstone, 2, sandstone, 0, false);
    piece::generate_box(world, piece, column, 1, 1, 5, 4, 4, 11, sandstone, 0, sandstone, 0, false);
    piece::generate_box(
        world,
        piece,
        column,
        width - 5,
        1,
        5,
        width - 2,
        4,
        11,
        sandstone,
        0,
        sandstone,
        0,
        false,
    );
    piece::generate_box(world, piece, column, 6, 7, 9, 6, 7, 11, sandstone, 0, sandstone, 0, false);
    piece::generate_box(
        world,
        piece,
        column,
        width - 7,
        7,
        9,
        width - 7,
        7,
        11,
        sandstone,
        0,
        sandstone,
        0,
        false,
    );
    piece::generate_box(world, piece, column, 5, 5, 9, 5, 7, 11, sandstone, 2, sandstone, 2, false);
    piece::generate_box(
        world,
        piece,
        column,
        width - 6,
        5,
        9,
        width - 6,
        7,
        11,
        sandstone,
        2,
        sandstone,
        2,
        false,
    );
    for (x, y, z) in [
        (5, 5, 10),
        (5, 6, 10),
        (6, 6, 10),
        (width - 6, 5, 10),
        (width - 6, 6, 10),
        (width - 7, 6, 10),
    ] {
        piece::place_block(world, piece, column, AIR, 0, x, y, z);
    }

    piece::generate_box(world, piece, column, 2, 4, 4, 2, 6, 4, AIR, 0, AIR, 0, false);
    piece::generate_box(
        world,
        piece,
        column,
        width - 3,
        4,
        4,
        width - 3,
        6,
        4,
        AIR,
        0,
        AIR,
        0,
        false,
    );
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs3, 2, 4, 5);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs3, 2, 3, 4);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs3, width - 3, 4, 5);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs3, width - 3, 3, 4);
    piece::generate_box(world, piece, column, 1, 1, 3, 2, 2, 3, sandstone, 0, sandstone, 0, false);
    piece::generate_box(
        world,
        piece,
        column,
        width - 3,
        1,
        3,
        width - 2,
        2,
        3,
        sandstone,
        0,
        sandstone,
        0,
        false,
    );
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, 0, 1, 1, 2);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, 0, width - 2, 1, 2);
    piece::place_block(world, piece, column, STONE_SLAB, 1, 1, 2, 2);
    piece::place_block(world, piece, column, STONE_SLAB, 1, width - 2, 2, 2);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs1, 2, 1, 2);
    piece::place_block(world, piece, column, SANDSTONE_STAIRS, stairs0, width - 3, 1, 2);
    piece::generate_box(world, piece, column, 4, 3, 5, 4, 3, 18, sandstone, 0, sandstone, 0, false);
    piece::generate_box(
        world,
        piece,
        column,
        width - 5,
        3,
        5,
        width - 5,
        3,
        17,
        sandstone,
        0,
        sandstone,
        0,
        false,
    );
    piece::generate_box(world, piece, column, 3, 1, 5, 4, 2, 16, AIR, 0, AIR, 0, false);
    piece::generate_box(
        world,
        piece,
        column,
        width - 6,
        1,
        5,
        width - 5,
        2,
        16,
        AIR,
        0,
        AIR,
        0,
        false,
    );
    let mut z = 5;
    while z <= 17 {
        piece::place_block(world, piece, column, SANDSTONE, 2, 4, 1, z);
        piece::place_block(world, piece, column, SANDSTONE, 1, 4, 2, z);
        piece::place_block(world, piece, column, SANDSTONE, 2, width - 5, 1, z);
        piece::place_block(world, piece, column, SANDSTONE, 1, width - 5, 2, z);
        z += 2;
    }

    for (x, y, z) in [
        (10, 0, 7),
        (10, 0, 8),
        (9, 0, 9),
        (11, 0, 9),
        (8, 0, 10),
        (12, 0, 10),
        (7, 0, 10),
        (13, 0, 10),
        (9, 0, 11),
        (11, 0, 11),
        (10, 0, 12),
        (10, 0, 13),
    ] {
        piece::place_block(world, piece, column, STAINED_CLAY, orange, x, y, z);
    }
    piece::place_block(world, piece, column, STAINED_CLAY, blue, 10, 0, 10);

    let mut x = 0;
    while x < width {
        let row = [
            (2, 1, SANDSTONE, 2),
            (2, 2, STAINED_CLAY, orange),
            (2, 3, SANDSTONE, 2),
            (3, 1, SANDSTONE, 2),
            (3, 2, STAINED_CLAY, orange),
            (3, 3, SANDSTONE, 2),
            (4, 1, STAINED_CLAY, orange),
            (4, 2, SANDSTONE, 1),
            (4, 3, STAINED_CLAY, orange),
            (5, 1, SANDSTONE, 2),
            (5, 2, STAINED_CLAY, orange),
            (5, 3, SANDSTONE, 2),
            (6, 1, STAINED_CLAY, orange),
            (6, 2, SANDSTONE, 1),
            (6, 3, STAINED_CLAY, orange),
            (7, 1, STAINED_CLAY, orange),
            (7, 2, STAINED_CLAY, orange),
            (7, 3, STAINED_CLAY, orange),
            (8, 1, SANDSTONE, 2),
            (8, 2, SANDSTONE, 2),
            (8, 3, SANDSTONE, 2),
        ];
        for (y, z, id, data) in row {
            piece::place_block(world, piece, column, id, data, x, y, z);
        }
        x += width - 1;
    }

    // x 从 2 起、到 width-2 之前，步长 width-5（本尺寸下只有 2 和 18）
    let mut x = 2;
    while x < width - 2 {
        let row = [
            (2, x - 1, SANDSTONE, 2),
            (2, x, STAINED_CLAY, orange),
            (2, x + 1, SANDSTONE, 2),
            (3, x - 1, SANDSTONE, 2),
            (3, x, STAINED_CLAY, orange),
            (3, x + 1, SANDSTONE, 2),
            (4, x - 1, STAINED_CLAY, orange),
            (4, x, SANDSTONE, 1),
            (4, x + 1, STAINED_CLAY, orange),
            (5, x - 1, SANDSTONE, 2),
            (5, x, STAINED_CLAY, orange),
            (5, x + 1, SANDSTONE, 2),
            (6, x - 1, STAINED_CLAY, orange),
            (6, x, SANDSTONE, 1),
            (6, x + 1, STAINED_CLAY, orange),
            (7, x - 1, STAINED_CLAY, orange),
            (7, x, STAINED_CLAY, orange),
            (7, x + 1, STAINED_CLAY, orange),
            (8, x - 1, SANDSTONE, 2),
            (8, x, SANDSTONE, 2),
            (8, x + 1, SANDSTONE, 2),
        ];
        // 局部坐标 (xx, y, 0)
        for (y, xx, id, data) in row {
            piece::place_block(world, piece, column, id, data, xx, y, 0);
        }
        x += width - 2 - 3;
    }

    piece::generate_box(world, piece, column, 8, 4, 0, 12, 6, 0, sandstone, 2, sandstone, 2, false);
    piece::place_block(world, piece, column, AIR, 0, 8, 6, 0);
    piece::place_block(world, piece, column, AIR, 0, 12, 6, 0);
    piece::place_block(world, piece, column, STAINED_CLAY, orange, 9, 5, 0);
    piece::place_block(world, piece, column, SANDSTONE, 1, 10, 5, 0);
    piece::place_block(world, piece, column, STAINED_CLAY, orange, 11, 5, 0);
    piece::generate_box(world, piece, column, 8, -14, 8, 12, -11, 12, sandstone, 2, sandstone, 2, false);
    piece::generate_box(world, piece, column, 8, -10, 8, 12, -10, 12, sandstone, 1, sandstone, 1, false);
    piece::generate_box(world, piece, column, 8, -9, 8, 12, -9, 12, sandstone, 2, sandstone, 2, false);
    piece::generate_box(world, piece, column, 8, -8, 8, 12, -1, 12, sandstone, 0, sandstone, 0, false);
    piece::generate_box(world, piece, column, 9, -11, 9, 11, -1, 11, AIR, 0, AIR, 0, false);
    piece::place_block(world, piece, column, STONE_PRESSURE_PLATE, 0, 10, -11, 10);
    piece::generate_box(world, piece, column, 9, -13, 9, 11, -13, 11, TNT, 0, AIR, 0, false);
    for (x, y, z) in [(8, -11, 10), (8, -10, 10), (12, -11, 10), (12, -10, 10)] {
        piece::place_block(world, piece, column, AIR, 0, x, y, z);
    }
    piece::place_block(world, piece, column, SANDSTONE, 1, 7, -10, 10);
    piece::place_block(world, piece, column, SANDSTONE, 2, 7, -11, 10);
    piece::place_block(world, piece, column, SANDSTONE, 1, 13, -10, 10);
    piece::place_block(world, piece, column, SANDSTONE, 2, 13, -11, 10);
    for (x, y, z) in [(10, -11, 8), (10, -10, 8), (10, -11, 12), (10, -10, 12)] {
        piece::place_block(world, piece, column, AIR, 0, x, y, z);
    }
    piece::place_block(world, piece, column, SANDSTONE, 1, 10, -10, 7);
    piece::place_block(world, piece, column, SANDSTONE, 2, 10, -11, 7);
    piece::place_block(world, piece, column, SANDSTONE, 1, 10, -10, 13);
    piece::place_block(world, piece, column, SANDSTONE, 2, 10, -11, 13);

    for i in 0..4 {
        if has_placed_chest[i] {
            continue;
        }
        let x = STEP_X[i] * 2;
        let z = STEP_Z[i] * 2;
        // 参数里的 `random.nextInt(5)` 先求值，即使箱子不在本区块也照常消耗
        let count = 2 + random.next_int(5) as i32;
        has_placed_chest[i] = create_chest(
            world,
            piece,
            column,
            random,
            10 + x,
            -11,
            10 + z,
            DIRECTION_OPPOSITE[i],
            &PYRAMID_TREASURE,
            count,
        );
    }
}

/// `SwamplandHut::postProcess`
fn hut_post(world: &mut GenWorld, random: &mut McpeRandom, piece: &Piece, column: &BoundingBox) {
    piece::generate_box(world, piece, column, 0, 2, 0, 6, 3, 8, AIR, 0, AIR, 0, true);
    piece::generate_box(world, piece, column, 1, 1, 1, 5, 1, 7, WOOD_PLANKS, 1, WOOD_PLANKS, 1, false);
    piece::generate_box(world, piece, column, 1, 5, 2, 5, 5, 7, WOOD_PLANKS, 1, WOOD_PLANKS, 1, false);
    piece::generate_box(world, piece, column, 2, 1, 0, 4, 1, 0, WOOD_PLANKS, 1, WOOD_PLANKS, 1, false);
    piece::generate_box(world, piece, column, 2, 2, 2, 3, 4, 2, WOOD_PLANKS, 1, WOOD_PLANKS, 1, false);
    piece::generate_box(world, piece, column, 1, 2, 3, 1, 4, 6, WOOD_PLANKS, 1, WOOD_PLANKS, 1, false);
    piece::generate_box(world, piece, column, 5, 2, 3, 5, 4, 6, WOOD_PLANKS, 1, WOOD_PLANKS, 1, false);
    piece::generate_box(world, piece, column, 2, 2, 7, 4, 4, 7, WOOD_PLANKS, 1, WOOD_PLANKS, 1, false);
    piece::generate_box(world, piece, column, 1, 0, 2, 1, 4, 2, LOG, 0, LOG, 0, false);
    piece::generate_box(world, piece, column, 5, 0, 2, 5, 4, 2, LOG, 0, LOG, 0, false);
    piece::generate_box(world, piece, column, 1, 0, 7, 1, 4, 7, LOG, 0, LOG, 0, false);
    piece::generate_box(world, piece, column, 5, 0, 7, 5, 4, 7, LOG, 0, LOG, 0, false);

    piece::place_block(world, piece, column, FENCE, 0, 2, 3, 2);
    piece::place_block(world, piece, column, FENCE, 0, 3, 3, 7);
    piece::place_block(world, piece, column, AIR, 0, 1, 3, 4);
    piece::place_block(world, piece, column, AIR, 0, 5, 3, 4);
    piece::place_block(world, piece, column, AIR, 0, 5, 3, 5);
    piece::place_block(world, piece, column, FLOWER_POT_BLOCK, 0, 1, 3, 5);
    piece::place_block(world, piece, column, WOOD_PLANKS, 1, 4, 4, 2);
    piece::place_block(world, piece, column, WORKBENCH, 0, 3, 2, 6);
    place_cauldron(world, random, piece, column, 4, 2, 6);
    piece::place_block(world, piece, column, FENCE, 0, 1, 2, 1);
    piece::place_block(world, piece, column, FENCE, 0, 5, 2, 1);

    // 源码用橡木楼梯算 data，再套到云杉楼梯上（两者映射相同）
    let stairs3 = piece.orientation_data(OrientedBlock::Stairs, 3);
    let stairs1 = piece.orientation_data(OrientedBlock::Stairs, 1);
    let stairs0 = piece.orientation_data(OrientedBlock::Stairs, 0);
    let stairs2 = piece.orientation_data(OrientedBlock::Stairs, 2);
    piece::generate_box(world, piece, column, 0, 5, 1, 6, 5, 1, SPRUCE_STAIRS, stairs3, SPRUCE_STAIRS, stairs3, false);
    piece::generate_box(world, piece, column, 0, 5, 2, 0, 5, 7, SPRUCE_STAIRS, stairs0, SPRUCE_STAIRS, stairs0, false);
    piece::generate_box(world, piece, column, 6, 5, 2, 6, 5, 7, SPRUCE_STAIRS, stairs1, SPRUCE_STAIRS, stairs1, false);
    piece::generate_box(world, piece, column, 0, 5, 8, 6, 5, 8, SPRUCE_STAIRS, stairs2, SPRUCE_STAIRS, stairs2, false);

    for z in [2, 7] {
        for x in [1, 5] {
            piece::fill_column_down(world, piece, column, LOG, 0, x, -1, z);
        }
    }
}

/// `SwamplandHut::placeCauldron`
fn place_cauldron(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    x: i32,
    y: i32,
    z: i32,
) {
    let (wx, wy, wz) = (piece.get_world_x(x, z), piece.get_world_y(y), piece.get_world_z(x, z));
    if !column.is_inside(wx, wy, wz) {
        return;
    }
    if world.block(wx, wy, wz) == CAULDRON_BLOCK {
        return;
    }
    // `CauldronBlock::MAX_FILL_LEVEL - 2` = 4，填充等级 2..5
    let level = random.next_int(4) as u8 + 2;
    world.set_block(wx, wy, wz, CAULDRON_BLOCK);
    world.set_meta(wx, wy, wz, level);
    // 药水 id 只写给方块实体，这里保留这次随机消耗
    let _roll = random.next_int(100);
}

/// `StructurePiece::createChest`
#[allow(clippy::too_many_arguments)]
fn create_chest(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    random: &mut McpeRandom,
    x: i32,
    y: i32,
    z: i32,
    data: u8,
    table: &[(i32, i32, i32)],
    count: i32,
) -> bool {
    let (wx, wy, wz) = (piece.get_world_x(x, z), piece.get_world_y(y), piece.get_world_z(x, z));
    let chest_data = piece.orientation_data(OrientedBlock::Chest, data);
    if !column.is_inside(wx, wy, wz) {
        return false;
    }
    if world.block(wx, wy, wz) == CHEST {
        return false;
    }
    world.set_block(wx, wy, wz, CHEST);
    world.set_meta(wx, wy, wz, chest_data);
    // ChestBlockEntity 固定 27 格
    add_chest_items_with(random, 27, count, table);
    true
}

/// `ColoredBlock::getBlockDataForItemAuxValue(data)` = `(~data) & 15`
fn stained_clay_data(item_aux: i32) -> u8 {
    ((!item_aux) & 15) as u8
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::STONE;

    /// 附近区块全部铺石头的世界（y=0..80）
    fn stone_world(cx: i32, cz: i32) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                let mut chunk = Chunk::empty(cx + dx, cz + dz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..80 {
                            chunk.set_block(x, y, z, STONE);
                        }
                    }
                }
                chunks.insert((cx + dx, cz + dz), chunk);
            }
        }
        chunks
    }

    // 32 格网格里能找到候选点，且候选群系一定是四种之一
    #[test]
    fn feature_chunk_candidates_have_expected_biomes() {
        let seed = 3_388_882_364u32;
        let biomes = BiomeGen::new(seed as i64);
        let mut random = McpeRandom::new(seed);
        let mut sample = None;
        for cx in -200..200 {
            for cz in -200..200 {
                if is_feature_chunk(&mut random, &biomes, cx, cz) {
                    sample = Some((cx, cz));
                    break;
                }
            }
            if sample.is_some() {
                break;
            }
        }
        let (cx, cz) = sample.expect("400×400 区块里没有散落结构候选点");
        let biome = biomes.biome_at(cx * 16 + 8, cz * 16 + 8);
        assert!(
            matches!(biome, DESERT | DESERT_HILLS | SWAMPLAND | SWAMPLAND_MUTATED),
            "候选点群系 {biome} 不在允许列表里"
        );
    }

    // 金字塔：地下一层（y=64-4）应该有砂岩外壳，深层宝箱应落在缓存里
    #[test]
    fn pyramid_places_sandstone_shell_and_chest() {
        let chunk_x = 100;
        let chunk_z = 100;
        let mut start = create_start(DESERT, chunk_x, chunk_z);
        let mut chunks = stone_world(chunk_x, chunk_z);
        let column = BoundingBox::new(
            chunk_x << 4,
            1,
            chunk_z << 4,
            (chunk_x << 4) + 15,
            512,
            (chunk_z << 4) + 15,
        );
        let mut random = McpeRandom::new(11);
        {
            let mut world = GenWorld::new(&mut chunks);
            start.post_process(&mut world, &mut random, &column);
        }
        // 金字塔外框最底面局部 (0,-4,0) → 世界 (chunk_x*16, 60, chunk_z*16)
        let chunk = &chunks[&(chunk_x, chunk_z)];
        assert_eq!(chunk.block(0, 60, 0), SANDSTONE, "金字塔底座没写出来");
        // 局部 (12,-11,10) 是 i=3 的宝箱；同高度 (10,-11,10) 是石压力板
        assert_eq!(chunk.block(10, 53, 10), STONE_PRESSURE_PLATE, "压力板没写出来");
        assert_eq!(chunk.block(12, 53, 10), CHEST, "金字塔宝箱没写出来");
        let Kind::Pyramid { has_placed_chest } = &start.pieces[0].kind else {
            panic!("起点不是金字塔");
        };
        assert!(has_placed_chest.iter().any(|placed| *placed), "没有记录放过的宝箱");
    }

    // 女巫小屋：首次 postProcess 会把外框下沉到地面，木板/原木要写出来
    #[test]
    fn hut_sinks_to_ground_and_places_planks() {
        let chunk_x = 100;
        let chunk_z = 100;
        let mut start = create_start(SWAMPLAND, chunk_x, chunk_z);
        let mut chunks = stone_world(chunk_x, chunk_z);
        let column = BoundingBox::new(
            chunk_x << 4,
            1,
            chunk_z << 4,
            (chunk_x << 4) + 15,
            512,
            (chunk_z << 4) + 15,
        );
        let mut random = McpeRandom::new(13);
        {
            let mut world = GenWorld::new(&mut chunks);
            start.post_process(&mut world, &mut random, &column);
        }
        let piece = start.pieces[0].base;
        // 石头填到 y=79，从 y=64 往下扫时第一个挡路方块就是 64，返回 65；
        // dy = 65 - 64 + 1 = 2，所以外框 y0 从 64 落到 66。
        assert_eq!(piece.bounding_box.y0, 66, "小屋没有按平均地面高度下沉");
        let chunk = &chunks[&(chunk_x, chunk_z)];
        // 底板局部 (1,1,1) → 世界 (chunk_x*16+1, y0+1, chunk_z*16+1)
        let floor_y = (piece.bounding_box.y0 + 1) as usize;
        assert_eq!(chunk.block(1, floor_y, 1), WOOD_PLANKS, "小屋地板没写出来");
        // 立柱局部 (1,0,2) → 世界 y = y0
        assert_eq!(chunk.block(1, piece.bounding_box.y0 as usize, 2), LOG, "小屋立柱没写出来");
    }

    // 两次独立生成必须逐格一致（缓存与随机流都不应引入差异）
    #[test]
    fn generation_is_deterministic() {
        let build = |start: &mut Start, chunks: &mut HashMap<(i32, i32), Chunk>| {
            let column = BoundingBox::new(1600, 1, 1600, 1615, 512, 1615);
            let mut random = McpeRandom::new(17);
            let mut world = GenWorld::new(chunks);
            start.post_process(&mut world, &mut random, &column);
        };
        let mut first = stone_world(100, 100);
        let mut second = stone_world(100, 100);
        build(&mut create_start(DESERT, 100, 100), &mut first);
        build(&mut create_start(DESERT, 100, 100), &mut second);
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..128 {
                    assert_eq!(
                        first[&(100, 100)].block(x, y, z),
                        second[&(100, 100)].block(x, y, z),
                        "({x},{y},{z}) 两次生成不一致"
                    );
                }
            }
        }
    }
}
