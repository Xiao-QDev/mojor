//! `StrongholdFeature` / `StrongholdStart` / `StrongholdPiece` 与全部要塞片段
//! （MCPE 0.14.1 `world/level/levelgen/structure/Stronghold*.cpp`、`SH*.cpp`）。
//!
//! `apply` 阶段：第一次扫描时按世界种子算出 3 个要塞中心区块（候选点来自
//! `VillageFeature::isFeatureChunk` 的命中位置），之后只做坐标比对。
//! `postProcess` 阶段才写方块，并只落当前区块列框内的格子。
//!
//! 两个容易忽略的源码细节：
//! - `StrongholdPiece::generatePieceFromSmallDoor(Random random, ...)` 的随机源
//!   是**按值**传入的，所以片段选择/构造消耗的随机数不会回写调用方；调用方
//!   在 `StrongholdStart` 的待处理队列里只消耗 `nextInt(pending.size())`。
//! - 外壳多用 `SmoothStoneSelector`：每个“边缘”格抽一次 `nextFloat`，
//!   内部格直接写空气，且抽随机与写方块是否落在本区块无关。

use std::collections::HashMap;

use crate::level::generator::genlayer::BiomeGen;
use crate::level::generator::vanilla::mcpe_math;
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::world::GenWorld;

use super::bounding_box::BoundingBox;
use super::monster_room::add_chest_items_with;
use super::piece::{self, OrientedBlock, Piece};
use super::village;

// 方块 id（MCPE Block.cpp 的注册值）
const AIR: u8 = 0;
const COBBLESTONE: u8 = 4;
const WOOD_PLANKS: u8 = 5;
const FLOWING_WATER: u8 = 8;
const STILL_LAVA: u8 = 11;
const WEB: u8 = 30;
const DOUBLE_STONE_SLAB: u8 = 43;
const STONE_SLAB: u8 = 44;
const BOOKSHELF: u8 = 47;
const TORCH: u8 = 50;
const MOB_SPAWNER: u8 = 52;
const CHEST: u8 = 54;
const WOOD_DOOR: u8 = 64;
const LADDER: u8 = 65;
const STONE_STAIRS: u8 = 67;
const IRON_DOOR: u8 = 71;
const FENCE: u8 = 85;
const MONSTER_EGG: u8 = 97;
const STONE_BRICK: u8 = 98;
const IRON_FENCE: u8 = 101;
const STONE_BRICK_STAIRS: u8 = 109;
const END_PORTAL_FRAME: u8 = 120;
const WOOD_BUTTON: u8 = 143;

/// `SmallDoorType`
const OPENING: i32 = 0;
const WOOD_DOOR_TYPE: i32 = 1;
const GRATES: i32 = 2;
const IRON_DOOR_TYPE: i32 = 3;

/// `LargeFeature::radius`
const RADIUS: i32 = 8;
/// `StrongholdPiece::generateAndAddPiece` 的深度上限
const MAX_DEPTH: i32 = 50;
/// 起点片段外扩 112 格
const MAX_OFFSET: i32 = 112;

/// 走廊宝箱掉落表（权重, 最少, 最多）
const CORRIDOR_TREASURE: [(i32, i32, i32); 12] = [
    (3, 1, 3),
    (10, 1, 5),
    (5, 1, 3),
    (15, 1, 3),
    (15, 1, 3),
    (5, 1, 1),
    (5, 1, 1),
    (5, 1, 1),
    (5, 1, 1),
    (5, 1, 1),
    (5, 1, 1),
    (15, 3, 14),
];
/// 图书馆宝箱掉落表
const LIBRARY_TREASURE: [(i32, i32, i32); 2] = [(20, 1, 3), (20, 2, 7)];

/// `PieceWeight`
#[derive(Clone, Copy)]
struct Weight {
    name: &'static str,
    weight: i32,
    generated: i32,
    max_count: i32,
    min_depth: i32,
}

fn weight(name: &'static str, weight: i32, max_count: i32, min_depth: i32) -> Weight {
    Weight {
        name,
        weight,
        generated: 0,
        max_count,
        min_depth,
    }
}

fn weight_do_place(w: &Weight, depth: i32) -> bool {
    (w.max_count == 0 || w.generated < w.max_count) && w.min_depth <= depth
}

fn weight_is_valid(w: &Weight) -> bool {
    w.max_count == 0 || w.generated < w.max_count
}

fn is_ok_box(b: &BoundingBox) -> bool {
    b.y0 > 10
}

/// 各片段的私有状态
#[derive(Clone, Copy)]
enum Kind {
    StairsDown { source: bool },
    Straight { left_child: bool, right_child: bool },
    StraightStairsDown,
    LeftTurn,
    RightTurn,
    RoomCrossing { room_type: i32 },
    FiveCrossing {
        left_low: bool,
        left_high: bool,
        right_low: bool,
        right_high: bool,
    },
    PrisonHall,
    ChestCorridor { has_placed_chest: bool },
    FillerCorridor { steps: i32 },
    Library { is_tall: bool },
    PortalRoom { has_placed_mob_spawner: bool },
}

/// 一个要塞片段
struct PieceData {
    base: Piece,
    entry_door: i32,
    kind: Kind,
}

/// `StrongholdStart`：外框 + 全部片段 + 生成期状态
pub struct Start {
    bounding_box: BoundingBox,
    pieces: Vec<PieceData>,
    pending: Vec<usize>,
    weights: Vec<Weight>,
    next_piece: Option<&'static str>,
    previous_piece: Option<&'static str>,
    portal_room: Option<usize>,
    valid: bool,
}

/// `StrongholdFeature` 的 3 个中心区块（`strongholdsCalculated == false` 时为 None）
pub type Positions = Option<[(i32, i32); 3]>;

/// `StrongholdFeature::apply`
pub fn prepare(
    starts: &mut HashMap<(i32, i32), Option<Start>>,
    positions: &mut Positions,
    biomes: &BiomeGen,
    seed: u32,
    chunk_x: i32,
    chunk_z: i32,
) {
    // LargeFeature::apply 先取两个奇数比例
    let mut random = McpeRandom::new(seed);
    let x_scale = random.next_int31() / 2 * 2 + 1;
    let z_scale = random.next_int31() / 2 * 2 + 1;

    for x in chunk_x - RADIUS..=chunk_x + RADIUS {
        for z in chunk_z - RADIUS..=chunk_z + RADIUS {
            if starts.contains_key(&(x, z)) {
                continue;
            }
            let position_seed = (x as u32)
                .wrapping_mul(x_scale as u32)
                .wrapping_add((z as u32).wrapping_mul(z_scale as u32))
                ^ seed;
            random.set_seed(position_seed);
            // StructureFeature::addFeature：先无条件消耗一次
            random.genrand_int32();
            if !is_feature_chunk(positions, &mut random, biomes, seed, x, z) {
                starts.insert((x, z), None);
                continue;
            }
            starts.insert((x, z), Some(create_start(&mut random, x, z)));
        }
    }
}

/// `StrongholdFeature::isFeatureChunk`
fn is_feature_chunk(
    positions: &mut Positions,
    random: &mut McpeRandom,
    biomes: &BiomeGen,
    seed: u32,
    x: i32,
    z: i32,
) -> bool {
    if positions.is_none() {
        *positions = Some(calculate_strongholds(biomes, seed, random));
    }
    positions
        .as_ref()
        .expect("要塞中心已计算")
        .iter()
        .any(|(sx, sz)| *sx == x && *sz == z)
}

/// 首次调用时按源码的“角度 + 半径 + 村庄候选”找 3 个中心区块
// 角度增量与源码 f32 字面量保持一致（clippy 会提示可用 FRAC_PI_4 等常量）
#[allow(clippy::approx_constant)]
fn calculate_strongholds(biomes: &BiomeGen, seed: u32, random: &mut McpeRandom) -> [(i32, i32); 3] {
    random.set_seed(seed);
    let mut angle = random.next_float() * 6.2831855f32;
    let mut radius = random.next_int(16) as i32 + 40;
    let mut found = 0usize;
    let mut result = [(0i32, 0i32); 3];
    while found < 3 {
        let center_x = mcpe_math::floor_to_i32(radius as f32 * mcpe_math::cos(angle));
        let center_z = mcpe_math::floor_to_i32(radius as f32 * mcpe_math::sin(angle));
        let mut hit = false;
        for x in center_x - 8..=center_x + 7 {
            if hit {
                break;
            }
            for z in center_z - 8..=center_z + 7 {
                // VillageFeature::isFeatureChunk 会自己按坐标重播种
                if village::is_feature_chunk(random, biomes, seed, x, z) {
                    result[found] = (x, z);
                    found += 1;
                    angle += 1.8849558f32;
                    radius += 8;
                    hit = true;
                    break;
                }
            }
        }
        if !hit {
            angle += 0.7853982f32;
            radius += 4;
        }
    }
    result
}

/// `StrongholdStart` 构造：起点 + 权重 + 递归片段 + 下沉
fn create_start(random: &mut McpeRandom, chunk_x: i32, chunk_z: i32) -> Start {
    let x = chunk_x * 16 + 2;
    let z = chunk_z * 16 + 2;
    let orientation = random.next_int(4) as i32;
    // SHStairsDown(depth, random, x, z)：5×11×5，朝向只影响后续子片段
    let bbox = BoundingBox::new(x, 64, z, x + 4, 74, z + 4);
    let piece = PieceData {
        base: Piece {
            bounding_box: bbox,
            orientation,
            piece_type: 0,
        },
        entry_door: OPENING,
        kind: Kind::StairsDown { source: true },
    };
    let mut start = Start {
        bounding_box: bbox,
        pieces: vec![piece],
        pending: Vec::new(),
        weights: vec![
            weight("Straight", 40, 0, 0),
            weight("PrisonHall", 5, 5, 0),
            weight("LeftTurn", 20, 0, 0),
            weight("RightTurn", 20, 0, 0),
            weight("RoomCrossing", 10, 6, 0),
            weight("StraightStairsDown", 5, 5, 0),
            weight("StairsDown", 5, 5, 0),
            weight("FiveCrossing", 5, 4, 0),
            weight("ChestCorridor", 5, 4, 0),
            weight("Library", 10, 2, 5),
            weight("PortalRoom", 10, 1, 6),
        ],
        next_piece: None,
        previous_piece: None,
        portal_room: None,
        valid: false,
    };
    start.add_children(0, random);
    while !start.pending.is_empty() {
        let index = random.next_int(start.pending.len() as u32) as usize;
        let piece = start.pending.remove(index);
        start.add_children(piece, random);
    }
    start.calculate_bounding_box();
    start.move_below_sea_level(random, 5);
    start.valid = true;
    start
}

impl Start {
    fn calculate_bounding_box(&mut self) {
        let mut b = BoundingBox::EMPTY;
        for piece in &self.pieces {
            let other = piece.base.bounding_box;
            b.x0 = b.x0.min(other.x0);
            b.y0 = b.y0.min(other.y0);
            b.z0 = b.z0.min(other.z0);
            b.x1 = b.x1.max(other.x1);
            b.y1 = b.y1.max(other.y1);
            b.z1 = b.z1.max(other.z1);
        }
        self.bounding_box = b;
    }

    /// `StructureStart::moveBelowSeaLevel(random, 5)`
    fn move_below_sea_level(&mut self, random: &mut McpeRandom, low: i32) {
        let limit = 63 - low;
        let mut top = self.bounding_box.y_span() + 1;
        if top < limit {
            top += random.next_int((limit - top) as u32) as i32;
        }
        let shift = top - self.bounding_box.y1;
        self.bounding_box.shift_y(shift);
        for piece in &mut self.pieces {
            piece.base.bounding_box.shift_y(shift);
        }
    }

    /// 片段自己的 `addChildren`
    fn add_children(&mut self, index: usize, random: &mut McpeRandom) {
        let base = self.pieces[index].base;
        match self.pieces[index].kind {
            Kind::StairsDown { source } => {
                if source {
                    self.next_piece = Some("FiveCrossing");
                }
                self.child_forward(base, random, 1, 1);
            }
            Kind::Straight {
                left_child,
                right_child,
            } => {
                self.child_forward(base, random, 1, 1);
                if left_child {
                    self.child_left(base, random, 1, 2);
                }
                if right_child {
                    self.child_right(base, random, 1, 2);
                }
            }
            Kind::StraightStairsDown | Kind::PrisonHall | Kind::ChestCorridor { .. } => {
                self.child_forward(base, random, 1, 1);
            }
            Kind::LeftTurn => {
                if (base.orientation - 2) as u32 > 1 {
                    self.child_right(base, random, 1, 1);
                } else {
                    self.child_left(base, random, 1, 1);
                }
            }
            Kind::RightTurn => {
                if (base.orientation - 2) as u32 > 1 {
                    self.child_left(base, random, 1, 1);
                } else {
                    self.child_right(base, random, 1, 1);
                }
            }
            Kind::RoomCrossing { .. } => {
                self.child_forward(base, random, 4, 1);
                self.child_left(base, random, 1, 4);
                self.child_right(base, random, 1, 4);
            }
            Kind::FiveCrossing {
                left_low,
                left_high,
                right_low,
                right_high,
            } => {
                let (a, b) = if base.orientation == 1 || base.orientation == 2 {
                    (5, 3)
                } else {
                    (3, 5)
                };
                self.child_forward(base, random, 5, 1);
                if left_low {
                    self.child_left(base, random, a, 1);
                }
                if left_high {
                    self.child_left(base, random, b, 7);
                }
                if right_low {
                    self.child_right(base, random, a, 1);
                }
                if right_high {
                    self.child_right(base, random, b, 7);
                }
            }
            Kind::Library { .. } | Kind::FillerCorridor { .. } => {}
            Kind::PortalRoom { .. } => {
                self.portal_room = Some(index);
            }
        }
    }

    fn child_forward(&mut self, base: Piece, random: &mut McpeRandom, x: i32, y: i32) {
        let b = base.bounding_box;
        let target = match base.orientation {
            0 => (b.x0 + x, b.y0 + y, b.z1 + 1, 0),
            1 => (b.x0 - 1, b.y0 + y, b.z0 + x, 1),
            2 => (b.x0 + x, b.y0 + y, b.z0 - 1, 2),
            3 => (b.x1 + 1, b.y0 + y, b.z0 + x, 3),
            _ => return,
        };
        self.generate_and_add_piece(random, target.0, target.1, target.2, target.3, base.piece_type);
    }

    fn child_left(&mut self, base: Piece, random: &mut McpeRandom, x: i32, y: i32) {
        let b = base.bounding_box;
        let target = match base.orientation {
            0 | 2 => (b.x0 - 1, b.y0 + x, b.z0 + y, 1),
            1 | 3 => (b.x0 + y, b.y0 + x, b.z0 - 1, 2),
            _ => return,
        };
        self.generate_and_add_piece(random, target.0, target.1, target.2, target.3, base.piece_type);
    }

    fn child_right(&mut self, base: Piece, random: &mut McpeRandom, x: i32, y: i32) {
        let b = base.bounding_box;
        let target = match base.orientation {
            0 | 2 => (b.x1 + 1, b.y0 + x, b.z0 + y, 3),
            1 | 3 => (b.x0 + y, b.y0 + x, b.z1 + 1, 0),
            _ => return,
        };
        self.generate_and_add_piece(random, target.0, target.1, target.2, target.3, base.piece_type);
    }

    fn generate_and_add_piece(
        &mut self,
        random: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        orientation: i32,
        depth: i32,
    ) -> Option<usize> {
        if depth > MAX_DEPTH {
            return None;
        }
        let start_box = self.pieces[0].base.bounding_box;
        let near = (x - start_box.x0).abs() <= MAX_OFFSET && (z - start_box.z0).abs() <= MAX_OFFSET;
        if !near {
            return None;
        }
        let piece =
            self.generate_piece_from_small_door(random, x, y, z, orientation, depth + 1)?;
        let index = self.pieces.len();
        self.pieces.push(piece);
        self.pending.push(index);
        Some(index)
    }

    /// `StrongholdPiece::generatePieceFromSmallDoor`
    ///
    /// 源码的参数是 `Random random`（按值），这里用克隆的随机源复现：
    /// 片段选择与构造的随机消耗都不回写调用方。
    fn generate_piece_from_small_door(
        &mut self,
        random: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        orientation: i32,
        depth: i32,
    ) -> Option<PieceData> {
        let mut rng = random.clone();
        if let Some(name) = self.next_piece.take() {
            let piece = self.build_piece(name, &mut rng, x, y, z, orientation, depth);
            if piece.is_some() {
                return piece;
            }
        }
        let total: i32 = self.weights.iter().map(|w| w.weight).sum();
        if total <= 0 {
            // 源码在这里直接返回 null（不补填充走廊）
            return None;
        }
        let mut tries = 0;
        while tries < 5 {
            tries += 1;
            let mut remainder = rng.next_int(total as u32) as i32;
            for i in 0..self.weights.len() {
                remainder -= self.weights[i].weight;
                if remainder >= 0 {
                    continue;
                }
                let w = self.weights[i];
                if !weight_do_place(&w, depth)
                    || (Some(w.name) == self.previous_piece && self.weights.len() > 1)
                {
                    break;
                }
                if let Some(piece) = self.build_piece(w.name, &mut rng, x, y, z, orientation, depth) {
                    self.weights[i].generated += 1;
                    self.previous_piece = Some(w.name);
                    if !weight_is_valid(&self.weights[i]) {
                        self.weights.remove(i);
                    }
                    return Some(piece);
                }
                // 源码在创建失败后没有 break，remainder 仍为负，
                // 会继续尝试后面的权重。
            }
        }
        self.filler(depth, &mut rng, x, y, z, orientation)
    }

    /// 权重抽干后尝试补一段填充走廊
    fn filler(
        &self,
        depth: i32,
        rng: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        orientation: i32,
    ) -> Option<PieceData> {
        let bbox = filler_find_piece_box(&self.pieces, x, y, z, orientation);
        if !bbox.valid() || bbox.y0 <= 1 {
            return None;
        }
        let steps = if orientation & !2 == 0 {
            bbox.z_span()
        } else {
            bbox.x_span()
        };
        Some(PieceData {
            base: Piece {
                bounding_box: bbox,
                orientation,
                piece_type: depth,
            },
            entry_door: random_small_door(rng),
            kind: Kind::FillerCorridor { steps },
        })
    }

    /// `StrongholdPiece::findAndCreatePieceFactory`
    #[allow(clippy::too_many_arguments)]
    fn build_piece(
        &self,
        name: &'static str,
        rng: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        orientation: i32,
        depth: i32,
    ) -> Option<PieceData> {
        let (off_x, off_y, off_z, width, height, depth_span) = match name {
            "Straight" => (-1, -1, 0, 5, 5, 7),
            "PrisonHall" => (-1, -1, 0, 9, 5, 11),
            "LeftTurn" | "RightTurn" => (-1, -1, 0, 5, 5, 5),
            "RoomCrossing" => (-4, -1, 0, 11, 7, 11),
            "StraightStairsDown" => (-1, -7, 0, 5, 11, 8),
            "StairsDown" => (-1, -7, 0, 5, 11, 5),
            "FiveCrossing" => (-4, -3, 0, 10, 9, 11),
            "ChestCorridor" => (-1, -1, 0, 5, 5, 7),
            "Library" => (-4, -1, 0, 14, 11, 15),
            "PortalRoom" => (-4, -1, 0, 11, 8, 16),
            _ => return None,
        };
        let mut bbox = BoundingBox::orient_box(
            x, y, z, off_x, off_y, off_z, width, height, depth_span, orientation,
        );
        if name == "Library" && (!is_ok_box(&bbox) || self.collides(&bbox)) {
            // 高图书馆放不下时退回 6 格高的版本
            bbox = BoundingBox::orient_box(x, y, z, -4, -1, 0, 14, 6, 15, orientation);
        }
        if !is_ok_box(&bbox) || self.collides(&bbox) {
            return None;
        }
        // 构造顺序与源码一致：entryDoor 先抽，其余字段随后
        let entry_door = if name == "PortalRoom" {
            OPENING
        } else {
            random_small_door(rng)
        };
        let kind = match name {
            "Straight" => Kind::Straight {
                left_child: rng.next_int(2) == 0,
                right_child: rng.next_int(2) == 0,
            },
            "PrisonHall" => Kind::PrisonHall,
            "LeftTurn" => Kind::LeftTurn,
            "RightTurn" => Kind::RightTurn,
            "RoomCrossing" => Kind::RoomCrossing {
                room_type: rng.next_int(5) as i32,
            },
            "StraightStairsDown" => Kind::StraightStairsDown,
            "StairsDown" => Kind::StairsDown { source: false },
            "FiveCrossing" => Kind::FiveCrossing {
                left_low: rng.next_boolean(),
                left_high: rng.next_boolean(),
                right_low: rng.next_boolean(),
                right_high: rng.next_int(3) > 0,
            },
            "ChestCorridor" => Kind::ChestCorridor {
                has_placed_chest: false,
            },
            "Library" => Kind::Library {
                is_tall: bbox.y_span() > 6,
            },
            "PortalRoom" => Kind::PortalRoom {
                has_placed_mob_spawner: false,
            },
            _ => return None,
        };
        Some(PieceData {
            base: Piece {
                bounding_box: bbox,
                orientation,
                piece_type: depth,
            },
            entry_door,
            kind,
        })
    }

    fn collides(&self, bbox: &BoundingBox) -> bool {
        self.pieces
            .iter()
            .any(|piece| piece.base.bounding_box.intersects(bbox))
    }
}

/// `SHFillerCorridor::findPieceBox`
fn filler_find_piece_box(
    pieces: &[PieceData],
    x: i32,
    y: i32,
    z: i32,
    direction: i32,
) -> BoundingBox {
    let mut bbox = BoundingBox::orient_box(x, y, z, -1, -1, 0, 5, 5, 4, direction);
    let collision = pieces
        .iter()
        .map(|p| p.base.bounding_box)
        .find(|b| b.intersects(&bbox));
    if let Some(other) = collision
        && other.y0 == bbox.y0
    {
        let mut depth = 3;
        while depth > 0 {
            bbox = BoundingBox::orient_box(x, y, z, -1, -1, 0, 5, 5, depth - 1, direction);
            if !other.intersects(&bbox) {
                break;
            }
            depth -= 1;
        }
        if depth > 0 {
            return BoundingBox::orient_box(x, y, z, -1, -1, 0, 5, 5, depth, direction);
        }
    }
    BoundingBox::EMPTY
}

/// `StrongholdPiece::randomSmallDoor`
fn random_small_door(random: &mut McpeRandom) -> i32 {
    match random.next_int(5) {
        2 => WOOD_DOOR_TYPE,
        3 => GRATES,
        _ => OPENING,
    }
}

/// `StrongholdFeature::postProcess`：处理与当前区块相交的起点
pub fn post_process(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    chunk_x: i32,
    chunk_z: i32,
    starts: &mut HashMap<(i32, i32), Option<Start>>,
) -> bool {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    let column = BoundingBox::new(base_x, 1, base_z, base_x + 15, 512, base_z + 15);
    let mut keys: Vec<(i32, i32)> = starts
        .iter()
        .filter_map(|(key, start)| start.as_ref().map(|_| *key))
        .collect();
    keys.sort_unstable();

    let mut touched = false;
    for key in keys {
        let Some(entry) = starts.get_mut(&key) else {
            continue;
        };
        let Some(start) = entry.as_mut() else {
            continue;
        };
        if !start.valid || !intersects_xz(&start.bounding_box, base_x, base_z) {
            continue;
        }
        start.post_process(world, random, &column);
        touched = true;
    }
    touched
}

/// `StructureFeature::postProcess` 里的 XZ 相交（`baseX + 16`）
fn intersects_xz(bounds: &BoundingBox, base_x: i32, base_z: i32) -> bool {
    bounds.x1 >= base_x
        && bounds.x0 <= base_x + 16
        && bounds.z1 >= base_z
        && bounds.z0 <= base_z + 16
}

impl Start {
    fn post_process(&mut self, world: &mut GenWorld, random: &mut McpeRandom, column: &BoundingBox) {
        for piece in &mut self.pieces {
            if !piece.base.bounding_box.intersects(column) {
                continue;
            }
            piece.post_process(world, random, column);
        }
    }
}

impl PieceData {
    fn post_process(&mut self, world: &mut GenWorld, random: &mut McpeRandom, column: &BoundingBox) {
        let base = &self.base;
        match &mut self.kind {
            Kind::StairsDown { .. } => stairs_down_post(world, random, base, column, self.entry_door),
            Kind::Straight {
                left_child,
                right_child,
            } => straight_post(
                world,
                random,
                base,
                column,
                self.entry_door,
                *left_child,
                *right_child,
            ),
            Kind::StraightStairsDown => {
                straight_stairs_down_post(world, random, base, column, self.entry_door)
            }
            Kind::LeftTurn => left_turn_post(world, random, base, column, self.entry_door),
            Kind::RightTurn => right_turn_post(world, random, base, column, self.entry_door),
            Kind::RoomCrossing { room_type } => {
                room_crossing_post(world, random, base, column, self.entry_door, *room_type)
            }
            Kind::FiveCrossing {
                left_low,
                left_high,
                right_low,
                right_high,
            } => five_crossing_post(
                world,
                random,
                base,
                column,
                self.entry_door,
                *left_low,
                *left_high,
                *right_low,
                *right_high,
            ),
            Kind::PrisonHall => prison_hall_post(world, random, base, column, self.entry_door),
            Kind::ChestCorridor { has_placed_chest } => {
                chest_corridor_post(world, random, base, column, self.entry_door, has_placed_chest)
            }
            Kind::FillerCorridor { steps } => filler_corridor_post(world, base, column, *steps),
            Kind::Library { is_tall } => {
                library_post(world, random, base, column, self.entry_door, *is_tall)
            }
            Kind::PortalRoom {
                has_placed_mob_spawner,
            } => portal_room_post(world, random, base, column, has_placed_mob_spawner),
        }
    }
}

/// `SmoothStoneSelector::next`
fn smooth_stone(random: &mut McpeRandom) -> (u8, u8) {
    let selection = random.next_float();
    if selection < 0.2 {
        (STONE_BRICK, 2)
    } else if selection < 0.5 {
        (STONE_BRICK, 1)
    } else if selection < 0.55 {
        (MONSTER_EGG, 2)
    } else {
        (STONE_BRICK, 0)
    }
}

/// `generateBox(..., skipAir, random, &smoothStoneSelector)`
#[allow(clippy::too_many_arguments)]
fn smooth_box(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    random: &mut McpeRandom,
    x0: i32,
    y0: i32,
    z0: i32,
    x1: i32,
    y1: i32,
    z1: i32,
    skip_air: bool,
) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if skip_air && piece::get_block(world, piece, column, x, y, z) == AIR {
                    continue;
                }
                let edge = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                let (id, data) = if edge {
                    smooth_stone(random)
                } else {
                    (AIR, 0)
                };
                piece::place_block(world, piece, column, id, data, x, y, z);
            }
        }
    }
}

/// `StrongholdPiece::generateSmallDoor`
fn generate_small_door(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    door_type: i32,
    x: i32,
    y: i32,
    z: i32,
) {
    match door_type {
        GRATES => {
            piece::place_block(world, piece, column, AIR, 0, x + 1, y, z);
            piece::place_block(world, piece, column, AIR, 0, x + 1, y + 1, z);
            for (dx, dy) in [(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 1), (2, 0)] {
                piece::place_block(world, piece, column, IRON_FENCE, 0, x + dx, y + dy, z);
            }
        }
        IRON_DOOR_TYPE => {
            for (dx, dy) in [(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 1), (2, 0)] {
                piece::place_block(world, piece, column, STONE_BRICK, 0, x + dx, y + dy, z);
            }
            piece::place_block(world, piece, column, IRON_DOOR, 0, x + 1, y, z);
            let first = piece.orientation_data(OrientedBlock::Button, 4);
            piece::place_block(world, piece, column, WOOD_BUTTON, first, x + 2, y + 1, z + 1);
            let second = piece.orientation_data(OrientedBlock::Button, 3);
            piece::place_block(world, piece, column, WOOD_BUTTON, second, x + 2, y + 1, z - 1);
        }
        WOOD_DOOR_TYPE => {
            for (dx, dy) in [(0, 0), (0, 1), (0, 2), (1, 2), (2, 2), (2, 1), (2, 0)] {
                piece::place_block(world, piece, column, STONE_BRICK, 0, x + dx, y + dy, z);
            }
            piece::place_block(world, piece, column, WOOD_DOOR, 0, x + 1, y, z);
            piece::place_block(world, piece, column, WOOD_DOOR, 8, x + 1, y + 1, z);
        }
        _ => {
            piece::generate_box(
                world, piece, column, x, y, z, x + 2, y + 2, z, AIR, 0, AIR, 0, false,
            );
        }
    }
}

/// `SHStairsDown::postProcess`
fn stairs_down_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 4, 10, 4, false);
    generate_small_door(world, piece, column, entry_door, 1, 7, 0);
    generate_small_door(world, piece, column, OPENING, 1, 1, 4);
    let brick = (STONE_BRICK, 0);
    let slab = (STONE_SLAB, 5);
    for (id, data, x, y, z) in [
        (brick.0, brick.1, 2, 6, 1),
        (brick.0, brick.1, 1, 5, 1),
        (slab.0, slab.1, 1, 6, 1),
        (brick.0, brick.1, 1, 5, 2),
        (brick.0, brick.1, 1, 4, 3),
        (slab.0, slab.1, 1, 5, 3),
        (brick.0, brick.1, 2, 4, 3),
        (brick.0, brick.1, 3, 3, 3),
        (slab.0, slab.1, 3, 4, 3),
        (brick.0, brick.1, 3, 3, 2),
        (brick.0, brick.1, 3, 2, 1),
        (slab.0, slab.1, 3, 3, 1),
        (brick.0, brick.1, 2, 2, 1),
        (brick.0, brick.1, 1, 1, 1),
        (slab.0, slab.1, 1, 2, 1),
        (brick.0, brick.1, 1, 1, 2),
        (slab.0, slab.1, 1, 1, 3),
    ] {
        piece::place_block(world, piece, column, id, data, x, y, z);
    }
}

/// `SHStraight::postProcess`
#[allow(clippy::too_many_arguments)]
fn straight_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
    left_child: bool,
    right_child: bool,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 4, 4, 6, false);
    generate_small_door(world, piece, column, entry_door, 1, 1, 0);
    generate_small_door(world, piece, column, OPENING, 1, 1, 6);
    let torch1 = piece.torch_data(1);
    let torch3 = piece.torch_data(3);
    piece::maybe_generate_block(world, piece, column, random, 0.1, 1, 2, 1, TORCH, torch1);
    piece::maybe_generate_block(world, piece, column, random, 0.1, 3, 2, 1, TORCH, torch3);
    piece::maybe_generate_block(world, piece, column, random, 0.1, 1, 2, 5, TORCH, torch1);
    piece::maybe_generate_block(world, piece, column, random, 0.1, 3, 2, 5, TORCH, torch3);
    if left_child {
        piece::generate_box(world, piece, column, 0, 1, 2, 0, 3, 4, AIR, 0, AIR, 0, false);
    }
    if right_child {
        piece::generate_box(world, piece, column, 4, 1, 2, 4, 3, 4, AIR, 0, AIR, 0, false);
    }
}

/// `SHStraightStairsDown::postProcess`
fn straight_stairs_down_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 4, 10, 7, false);
    generate_small_door(world, piece, column, entry_door, 1, 7, 0);
    generate_small_door(world, piece, column, OPENING, 1, 1, 7);
    let stairs = piece.orientation_data(OrientedBlock::Stairs, 2);
    for step in 0..6 {
        for x in 1..=3 {
            piece::place_block(world, piece, column, STONE_STAIRS, stairs, x, 6 - step, step + 1);
        }
        if step < 5 {
            for x in 1..=3 {
                piece::place_block(world, piece, column, STONE_BRICK, 0, x, 5 - step, step + 1);
            }
        }
    }
}

/// `SHLeftTurn::postProcess`
fn left_turn_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 4, 4, 4, false);
    generate_small_door(world, piece, column, entry_door, 1, 1, 0);
    if (piece.orientation - 2) as u32 <= 1 {
        piece::generate_box(world, piece, column, 0, 1, 1, 0, 3, 3, AIR, 0, AIR, 0, false);
    } else {
        piece::generate_box(world, piece, column, 4, 1, 1, 4, 3, 3, AIR, 0, AIR, 0, false);
    }
}

/// `SHRightTurn::postProcess`
fn right_turn_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 4, 4, 4, false);
    generate_small_door(world, piece, column, entry_door, 1, 1, 0);
    if (piece.orientation - 2) as u32 <= 1 {
        piece::generate_box(world, piece, column, 4, 1, 1, 4, 3, 3, AIR, 0, AIR, 0, false);
    } else {
        piece::generate_box(world, piece, column, 0, 1, 1, 0, 3, 3, AIR, 0, AIR, 0, false);
    }
}

/// `SHRoomCrossing::postProcess`
fn room_crossing_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
    room_type: i32,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 10, 6, 10, false);
    generate_small_door(world, piece, column, entry_door, 4, 1, 0);
    piece::generate_box(world, piece, column, 4, 1, 10, 6, 3, 10, AIR, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 0, 1, 4, 0, 3, 6, AIR, 0, AIR, 0, false);
    piece::generate_box(world, piece, column, 10, 1, 4, 10, 3, 6, AIR, 0, AIR, 0, false);

    match room_type {
        0 => {
            for y in 1..=3 {
                piece::place_block(world, piece, column, STONE_BRICK, 0, 5, y, 5);
            }
            for (data, x, z) in [(3, 4, 5), (1, 6, 5), (2, 5, 4), (0, 5, 6)] {
                let torch = piece.torch_data(data);
                piece::place_block(world, piece, column, TORCH, torch, x, 3, z);
            }
            for (x, z) in [(4, 4), (4, 5), (4, 6), (6, 4), (6, 5), (6, 6), (5, 4), (5, 6)] {
                piece::place_block(world, piece, column, STONE_SLAB, 0, x, 1, z);
            }
        }
        1 => {
            for i in 0..5 {
                piece::place_block(world, piece, column, STONE_BRICK, 0, 3, 1, 3 + i);
                piece::place_block(world, piece, column, STONE_BRICK, 0, 7, 1, 3 + i);
                piece::place_block(world, piece, column, STONE_BRICK, 0, 3 + i, 1, 3);
                piece::place_block(world, piece, column, STONE_BRICK, 0, 3 + i, 1, 7);
            }
            for y in 1..=3 {
                piece::place_block(world, piece, column, STONE_BRICK, 0, 5, y, 5);
            }
            piece::place_block(world, piece, column, FLOWING_WATER, 0, 5, 4, 5);
        }
        2 => {
            for z in 1..=9 {
                piece::place_block(world, piece, column, COBBLESTONE, 0, 1, 3, z);
                piece::place_block(world, piece, column, COBBLESTONE, 0, 9, 3, z);
            }
            for x in 1..=9 {
                piece::place_block(world, piece, column, COBBLESTONE, 0, x, 3, 1);
                piece::place_block(world, piece, column, COBBLESTONE, 0, x, 3, 9);
            }
            for (x, y, z) in [
                (5, 1, 4),
                (5, 1, 6),
                (5, 3, 4),
                (5, 3, 6),
                (4, 1, 5),
                (6, 1, 5),
                (4, 3, 5),
                (6, 3, 5),
            ] {
                piece::place_block(world, piece, column, COBBLESTONE, 0, x, y, z);
            }
            for y in 1..=3 {
                for (x, z) in [(4, 4), (6, 4), (4, 6), (6, 6)] {
                    piece::place_block(world, piece, column, COBBLESTONE, 0, x, y, z);
                }
            }
            piece::place_block(world, piece, column, TORCH, 0, 5, 3, 5);
            for z in 2..=8 {
                piece::place_block(world, piece, column, WOOD_PLANKS, 0, 2, 3, z);
                piece::place_block(world, piece, column, WOOD_PLANKS, 0, 3, 3, z);
                if z <= 3 || z >= 7 {
                    piece::place_block(world, piece, column, WOOD_PLANKS, 0, 4, 3, z);
                    piece::place_block(world, piece, column, WOOD_PLANKS, 0, 5, 3, z);
                    piece::place_block(world, piece, column, WOOD_PLANKS, 0, 6, 3, z);
                }
                piece::place_block(world, piece, column, WOOD_PLANKS, 0, 7, 3, z);
                piece::place_block(world, piece, column, WOOD_PLANKS, 0, 8, 3, z);
            }
            let ladder = piece.orientation_data(OrientedBlock::Ladder, 4);
            for y in 1..=3 {
                piece::place_block(world, piece, column, LADDER, ladder, 9, y, 3);
            }
        }
        _ => {}
    }
}

/// `SHFiveCrossing::postProcess`
#[allow(clippy::too_many_arguments)]
fn five_crossing_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
    left_low: bool,
    left_high: bool,
    right_low: bool,
    right_high: bool,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 9, 8, 10, false);
    generate_small_door(world, piece, column, entry_door, 4, 3, 0);
    if left_low {
        piece::generate_box(world, piece, column, 0, 3, 1, 0, 5, 3, AIR, 0, AIR, 0, false);
    }
    if right_low {
        piece::generate_box(world, piece, column, 9, 3, 1, 9, 5, 3, AIR, 0, AIR, 0, false);
    }
    if left_high {
        piece::generate_box(world, piece, column, 0, 5, 7, 0, 7, 9, AIR, 0, AIR, 0, false);
    }
    if right_high {
        piece::generate_box(world, piece, column, 9, 5, 7, 9, 7, 9, AIR, 0, AIR, 0, false);
    }
    piece::generate_box(world, piece, column, 5, 1, 10, 7, 3, 10, AIR, 0, AIR, 0, false);
    smooth_box(world, piece, column, random, 1, 2, 1, 8, 2, 6, false);
    smooth_box(world, piece, column, random, 4, 1, 5, 4, 4, 9, false);
    smooth_box(world, piece, column, random, 8, 1, 5, 8, 4, 9, false);
    smooth_box(world, piece, column, random, 1, 4, 7, 3, 4, 9, false);
    smooth_box(world, piece, column, random, 1, 3, 5, 3, 3, 6, false);
    piece::generate_box(world, piece, column, 1, 3, 4, 3, 3, 4, STONE_SLAB, 5, AIR, 0, false);
    piece::generate_box(world, piece, column, 1, 4, 6, 3, 4, 6, STONE_SLAB, 5, AIR, 0, false);
    smooth_box(world, piece, column, random, 5, 1, 7, 7, 1, 8, false);
    piece::generate_box(world, piece, column, 5, 1, 9, 7, 1, 9, STONE_SLAB, 5, AIR, 0, false);
    piece::generate_box(world, piece, column, 5, 2, 7, 7, 2, 7, STONE_SLAB, 5, AIR, 0, false);
    piece::generate_box(world, piece, column, 4, 5, 7, 4, 5, 9, STONE_SLAB, 5, AIR, 0, false);
    piece::generate_box(world, piece, column, 8, 5, 7, 8, 5, 9, STONE_SLAB, 5, AIR, 0, false);
    piece::generate_box(
        world,
        piece,
        column,
        5,
        5,
        7,
        7,
        5,
        9,
        DOUBLE_STONE_SLAB,
        0,
        AIR,
        0,
        false,
    );
    let torch = piece.torch_data(2);
    piece::place_block(world, piece, column, TORCH, torch, 6, 5, 6);
}

/// `SHPrisonHall::postProcess`
fn prison_hall_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 8, 4, 10, false);
    generate_small_door(world, piece, column, entry_door, 1, 1, 0);
    piece::generate_box(world, piece, column, 1, 1, 10, 3, 3, 10, AIR, 0, AIR, 0, false);
    for z in [1, 3, 7, 9] {
        smooth_box(world, piece, column, random, 4, 1, z, 4, 3, z, false);
    }
    piece::generate_box(world, piece, column, 4, 1, 4, 4, 3, 6, IRON_FENCE, 0, IRON_FENCE, 0, false);
    piece::generate_box(world, piece, column, 5, 1, 5, 7, 3, 5, IRON_FENCE, 0, IRON_FENCE, 0, false);
    piece::place_block(world, piece, column, IRON_FENCE, 0, 4, 3, 2);
    piece::place_block(world, piece, column, IRON_FENCE, 0, 4, 3, 8);
}

/// `SHChestCorridor::postProcess`
fn chest_corridor_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
    has_placed_chest: &mut bool,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 4, 4, 6, false);
    generate_small_door(world, piece, column, entry_door, 1, 1, 0);
    generate_small_door(world, piece, column, OPENING, 1, 1, 6);
    piece::generate_box(world, piece, column, 3, 1, 2, 3, 1, 4, STONE_BRICK, 0, AIR, 0, false);
    piece::place_block(world, piece, column, STONE_SLAB, 5, 3, 1, 1);
    piece::place_block(world, piece, column, STONE_SLAB, 5, 3, 1, 5);
    piece::place_block(world, piece, column, STONE_SLAB, 5, 3, 2, 2);
    piece::place_block(world, piece, column, STONE_SLAB, 5, 3, 2, 4);
    for z in 2..=4 {
        piece::place_block(world, piece, column, STONE_SLAB, 5, 2, 1, z);
    }
    if *has_placed_chest {
        return;
    }
    let world_x = piece.get_world_x(3, 3);
    let world_y = piece.get_world_y(2);
    let world_z = piece.get_world_z(3, 3);
    if !column.is_inside(world_x, world_y, world_z) {
        return;
    }
    *has_placed_chest = true;
    let count = 2 + random.next_int(2) as i32;
    create_chest(
        world,
        piece,
        column,
        random,
        3,
        2,
        3,
        1,
        &CORRIDOR_TREASURE,
        count,
    );
}

/// `SHFillerCorridor::postProcess`
fn filler_corridor_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, steps: i32) {
    for z in 0..steps {
        for x in 0..=4 {
            piece::place_block(world, piece, column, STONE_BRICK, 0, x, 0, z);
        }
        for y in 1..4 {
            piece::place_block(world, piece, column, STONE_BRICK, 0, 0, y, z);
            for x in 1..=3 {
                piece::place_block(world, piece, column, AIR, 0, x, y, z);
            }
            piece::place_block(world, piece, column, STONE_BRICK, 0, 4, y, z);
        }
        for x in 0..=4 {
            piece::place_block(world, piece, column, STONE_BRICK, 0, x, 4, z);
        }
    }
}

/// `SHLibrary::postProcess`
fn library_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    entry_door: i32,
    is_tall: bool,
) {
    smooth_box(
        world,
        piece,
        column,
        random,
        0,
        0,
        0,
        13,
        if is_tall { 10 } else { 5 },
        14,
        false,
    );
    generate_small_door(world, piece, column, entry_door, 4, 1, 0);
    piece::generate_maybe_box(
        world, piece, column, random, 0.07, 2, 1, 1, 11, 4, 13, WEB, WEB, false, 0,
    );

    for d in 1..=13 {
        if (d - 1) % 4 == 0 {
            piece::generate_box(world, piece, column, 1, 1, d, 1, 4, d, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
            piece::generate_box(world, piece, column, 12, 1, d, 12, 4, d, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
            let torch1 = piece.torch_data(1);
            let torch3 = piece.torch_data(3);
            piece::place_block(world, piece, column, TORCH, torch1, 2, 3, d);
            piece::place_block(world, piece, column, TORCH, torch3, 11, 3, d);
            if is_tall {
                piece::generate_box(world, piece, column, 1, 6, d, 1, 9, d, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
                piece::generate_box(world, piece, column, 12, 6, d, 12, 9, d, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
            }
        } else {
            piece::generate_box(world, piece, column, 1, 1, d, 1, 4, d, BOOKSHELF, 0, BOOKSHELF, 0, false);
            piece::generate_box(world, piece, column, 12, 1, d, 12, 4, d, BOOKSHELF, 0, BOOKSHELF, 0, false);
            if is_tall {
                piece::generate_box(world, piece, column, 1, 6, d, 1, 9, d, BOOKSHELF, 0, BOOKSHELF, 0, false);
                piece::generate_box(world, piece, column, 12, 6, d, 12, 9, d, BOOKSHELF, 0, BOOKSHELF, 0, false);
            }
        }
    }

    let mut d = 3;
    while d < 13 {
        piece::generate_box(world, piece, column, 3, 1, d, 4, 3, d, BOOKSHELF, 0, BOOKSHELF, 0, false);
        piece::generate_box(world, piece, column, 6, 1, d, 7, 3, d, BOOKSHELF, 0, BOOKSHELF, 0, false);
        piece::generate_box(world, piece, column, 9, 1, d, 10, 3, d, BOOKSHELF, 0, BOOKSHELF, 0, false);
        d += 2;
    }

    if is_tall {
        piece::generate_box(world, piece, column, 1, 5, 1, 3, 5, 13, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
        piece::generate_box(world, piece, column, 10, 5, 1, 12, 5, 13, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
        piece::generate_box(world, piece, column, 4, 5, 1, 9, 5, 2, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
        piece::generate_box(world, piece, column, 4, 5, 12, 9, 5, 13, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
        for (x, z) in [(9, 11), (8, 11), (9, 10)] {
            piece::place_block(world, piece, column, WOOD_PLANKS, 0, x, 5, z);
        }
        piece::generate_box(world, piece, column, 3, 6, 2, 3, 6, 12, FENCE, 0, FENCE, 0, false);
        piece::generate_box(world, piece, column, 10, 6, 2, 10, 6, 10, FENCE, 0, FENCE, 0, false);
        piece::generate_box(world, piece, column, 4, 6, 2, 9, 6, 2, FENCE, 0, FENCE, 0, false);
        piece::generate_box(world, piece, column, 4, 6, 12, 8, 6, 12, FENCE, 0, FENCE, 0, false);
        for (x, z) in [(9, 11), (8, 11), (9, 10)] {
            piece::place_block(world, piece, column, FENCE, 0, x, 6, z);
        }
        let ladder = piece.orientation_data(OrientedBlock::Ladder, 3);
        for y in 1..=7 {
            piece::place_block(world, piece, column, LADDER, ladder, 10, y, 13);
        }
        for (x, y, z) in [
            (6, 9, 7),
            (7, 9, 7),
            (6, 8, 7),
            (7, 8, 7),
            (6, 7, 7),
            (7, 7, 7),
            (5, 7, 7),
            (8, 7, 7),
            (6, 7, 6),
            (6, 7, 8),
            (7, 7, 6),
            (7, 7, 8),
        ] {
            piece::place_block(world, piece, column, FENCE, 0, x, y, z);
        }
        let torch = piece.torch_data(255);
        for (x, y, z) in [(5, 8, 7), (8, 8, 7), (6, 8, 6), (6, 8, 8), (7, 8, 6), (7, 8, 8)] {
            piece::place_block(world, piece, column, TORCH, torch, x, y, z);
        }
    }

    let world_x = piece.get_world_x(3, 5);
    let world_y = piece.get_world_y(3);
    let world_z = piece.get_world_z(3, 5);
    if column.is_inside(world_x, world_y, world_z) {
        let count = random.next_int(4) as i32 + 1;
        create_chest(
            world,
            piece,
            column,
            random,
            3,
            3,
            5,
            1,
            &LIBRARY_TREASURE,
            count,
        );
    }

    if is_tall {
        let world_x = piece.get_world_x(12, 1);
        let world_y = piece.get_world_y(8);
        let world_z = piece.get_world_z(12, 1);
        if column.is_inside(world_x, world_y, world_z) {
            let count = random.next_int(4) as i32 + 1;
            create_chest(
                world,
                piece,
                column,
                random,
                12,
                8,
                1,
                3,
                &LIBRARY_TREASURE,
                count,
            );
        }
    }
}

/// `SHPortalRoom::postProcess`
fn portal_room_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    has_placed_mob_spawner: &mut bool,
) {
    smooth_box(world, piece, column, random, 0, 0, 0, 10, 7, 15, false);
    generate_small_door(world, piece, column, GRATES, 4, 1, 0);
    smooth_box(world, piece, column, random, 1, 6, 1, 1, 6, 14, false);
    smooth_box(world, piece, column, random, 9, 6, 1, 9, 6, 14, false);
    smooth_box(world, piece, column, random, 2, 6, 1, 8, 6, 2, false);
    smooth_box(world, piece, column, random, 2, 6, 14, 8, 6, 14, false);
    smooth_box(world, piece, column, random, 1, 1, 1, 2, 1, 4, false);
    smooth_box(world, piece, column, random, 8, 1, 1, 9, 1, 4, false);
    piece::generate_box(world, piece, column, 1, 1, 1, 1, 1, 3, STILL_LAVA, 0, STILL_LAVA, 0, false);
    piece::generate_box(world, piece, column, 9, 1, 1, 9, 1, 3, STILL_LAVA, 0, STILL_LAVA, 0, false);
    smooth_box(world, piece, column, random, 3, 1, 8, 7, 1, 12, false);
    piece::generate_box(world, piece, column, 4, 1, 9, 6, 1, 11, STILL_LAVA, 0, STILL_LAVA, 0, false);
    let mut z = 3;
    while z < 14 {
        piece::generate_box(world, piece, column, 0, 3, z, 0, 4, z, IRON_FENCE, 0, IRON_FENCE, 0, false);
        piece::generate_box(world, piece, column, 10, 3, z, 10, 4, z, IRON_FENCE, 0, IRON_FENCE, 0, false);
        z += 2;
    }
    let mut x = 2;
    while x < 9 {
        piece::generate_box(world, piece, column, x, 3, 15, x, 4, 15, IRON_FENCE, 0, IRON_FENCE, 0, false);
        x += 2;
    }
    let stairs = piece.orientation_data(OrientedBlock::Stairs, 3);
    smooth_box(world, piece, column, random, 4, 1, 5, 6, 1, 7, false);
    smooth_box(world, piece, column, random, 4, 2, 6, 6, 2, 7, false);
    smooth_box(world, piece, column, random, 4, 3, 7, 6, 3, 7, false);
    for x in 4..=6 {
        piece::place_block(world, piece, column, STONE_BRICK_STAIRS, stairs, x, 1, 4);
        piece::place_block(world, piece, column, STONE_BRICK_STAIRS, stairs, x, 2, 5);
        piece::place_block(world, piece, column, STONE_BRICK_STAIRS, stairs, x, 3, 6);
    }

    let (row_a, row_b, col_c, col_d) = match piece.orientation {
        0 => (0, 2, 3, 1),
        3 => (3, 1, 0, 2),
        1 => (1, 3, 0, 2),
        _ => (2, 0, 3, 1),
    };
    for (x, z, row) in [
        (4, 8, row_a),
        (5, 8, row_a),
        (6, 8, row_a),
        (4, 12, row_b),
        (5, 12, row_b),
        (6, 12, row_b),
        (3, 9, col_c),
        (3, 10, col_c),
        (3, 11, col_c),
        (7, 9, col_d),
        (7, 10, col_d),
        (7, 11, col_d),
    ] {
        let extra = if random.next_float() > 0.9 { 4 } else { 0 };
        let data = (extra + row) as u8;
        piece::place_block(world, piece, column, END_PORTAL_FRAME, data, x, 3, z);
    }

    if *has_placed_mob_spawner {
        return;
    }
    let world_x = piece.get_world_x(5, 6);
    let world_y = piece.get_world_y(3);
    let world_z = piece.get_world_z(5, 6);
    if column.is_inside(world_x, world_y, world_z) {
        *has_placed_mob_spawner = true;
        piece::place_block_world(world, column, MOB_SPAWNER, 0, world_x, world_y, world_z);
    }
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
    let world_x = piece.get_world_x(x, z);
    let world_y = piece.get_world_y(y);
    let world_z = piece.get_world_z(x, z);
    let chest_data = piece.orientation_data(OrientedBlock::Chest, data);
    if !column.is_inside(world_x, world_y, world_z) {
        return false;
    }
    if world.block(world_x, world_y, world_z) == CHEST {
        return false;
    }
    world.set_block(world_x, world_y, world_z, CHEST);
    world.set_meta(world_x, world_y, world_z, chest_data);
    add_chest_items_with(random, 27, count, table);
    true
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;

    // 3 个要塞中心都能通过村庄候选判定，且互不重复
    #[test]
    fn strongholds_hit_village_candidates() {
        let seed = 3_388_882_364u32;
        let biomes = BiomeGen::new(seed as i64);
        let mut random = McpeRandom::new(seed);
        let positions = calculate_strongholds(&biomes, seed, &mut random);
        let mut unique = positions.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 3, "要塞中心重复");
        for (x, z) in positions {
            let mut fresh = McpeRandom::new(0);
            assert!(
                village::is_feature_chunk(&mut fresh, &biomes, seed, x, z),
                "要塞中心 ({x},{z}) 不是村庄候选点"
            );
        }
    }

    // 同样的种子必须装配出同样的片段序列
    #[test]
    fn start_generation_is_deterministic() {
        let mut random_a = McpeRandom::new(12345);
        let mut random_b = McpeRandom::new(12345);
        let a = create_start(&mut random_a, 100, 100);
        let b = create_start(&mut random_b, 100, 100);
        assert!(a.pieces.len() > 1, "起点没有生成子片段");
        assert_eq!(a.pieces.len(), b.pieces.len());
        assert_eq!(a.bounding_box, b.bounding_box);
        for (p, q) in a.pieces.iter().zip(b.pieces.iter()) {
            assert_eq!(p.base.bounding_box, q.base.bounding_box);
            assert_eq!(p.base.orientation, q.base.orientation);
            assert_eq!(p.entry_door, q.entry_door);
        }
    }

    // 起点片段的底部外壳应写出平滑石砖（或虫蚀石砖）
    #[test]
    fn post_process_writes_smooth_stone_shell() {
        let mut start = create_start(&mut McpeRandom::new(7), 100, 100);
        let mut chunks = HashMap::new();
        chunks.insert((100, 100), Chunk::empty(100, 100));
        let column = BoundingBox::new(1600, 1, 1600, 1615, 512, 1615);
        {
            let mut world = GenWorld::new(&mut chunks);
            start.post_process(&mut world, &mut McpeRandom::new(9), &column);
        }
        let piece = start.pieces[0].base;
        let b = piece.bounding_box;
        let chunk = &chunks[&(100, 100)];
        let id = chunk.block((b.x0 & 15) as usize, b.y0 as usize, (b.z0 & 15) as usize);
        assert!(
            id == STONE_BRICK || id == MONSTER_EGG,
            "要塞外壳没写出来: id={id}"
        );
    }
}
