//! `VillageFeature` / `VillageStart` 与全部村庄片段
//! （MCPE 0.14.1 `world/level/levelgen/structure/Village*`、`Well`、各类房屋）。
//!
//! - `apply` 阶段：40×40 区块网格里找一个种子点，位于平原/沙漠/热带草原才生成；
//!   与矿井一样，候选点的判定会重新 `setSeed`，与生成顺序无关。
//! - 生成阶段：`StartPiece`（井）向四方铺路，路两侧随机挂房屋，直到权重耗尽。
//! - `postProcess` 阶段：片段第一次与本区块相交时用地面高度校正 y（`hPos`），
//!   之后所有区块复用这份已校正的片段（与源码的持久化结构一致）。
//!
//! 村民/铁傀儡等实体属于 `postProcessMobsAt`，不在世界生成阶段。

use std::collections::HashMap;

use crate::level::generator::blocks::{
    AIR, COBBLESTONE, DIRT, FARMLAND, FURNACE, LOG, LOG2, SANDSTONE, STILL_WATER, STONE_SLAB, TORCH,
};
use crate::level::generator::genlayer::BiomeGen;
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::world::GenWorld;

use super::bounding_box::BoundingBox;
use super::monster_room::add_chest_items_with;
use super::piece::{self, OrientedBlock, Piece};

// 村庄用到的方块 id（与 MCPE Block.cpp 的注册值一致）
const WOOD_PLANKS: u8 = 5;
const FLOWING_LAVA: u8 = 10;
const WOOL: u8 = 35;
const DOUBLE_STONE_SLAB: u8 = 43;
const BOOKSHELF: u8 = 47;
const OAK_STAIRS: u8 = 53;
const WORKBENCH: u8 = 58;
const WHEAT_CROP: u8 = 59;
const LADDER: u8 = 65;
const STONE_STAIRS: u8 = 67;
const FENCE: u8 = 85;
const IRON_FENCE: u8 = 101;
const GLASS_PANE: u8 = 102;
const SANDSTONE_STAIRS: u8 = 128;
const CARROT_CROP: u8 = 141;
const POTATO_CROP: u8 = 142;
const WOOL_CARPET: u8 = 171;
const GRASS_PATH: u8 = 198;
const BEETROOT_CROP: u8 = 244;
/// `WoolCarpetBlock::getBlockDataForItemAuxValue(3)` = `(~3) & 15`
const WOOL_CARPET_DATA: u8 = 12;

const PLAINS: u8 = 1;
const DESERT: u8 = 2;
const DESERT_HILLS: u8 = 17;
const SAVANNA: u8 = 35;

/// 扫描半径：`LargeFeature::radius(4)` + 片段最远 112 格（8 区块）外扩
const SCAN_RADIUS: i32 = 12;
/// `VillagePiece::generateAndAddPiece` 的距离/深度上限
const MAX_OFFSET: i32 = 112;
const MAX_DEPTH: i32 = 50;

/// 铁匠铺宝箱掉落表 `(权重, 最少, 最多)`
const SMITHY_TREASURE: [(i32, i32, i32); 15] = [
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
    (5, 3, 7),
    (5, 3, 7),
    (15, 3, 14),
    (3, 1, 1),
];

/// `PieceWeight`
#[derive(Clone)]
struct PieceWeight {
    name: &'static str,
    weight: i32,
    generated: i32,
    max: i32,
    min_depth: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Well,
    SimpleHouse,
    SmallTemple,
    BookHouse,
    SmallHut,
    PigHouse,
    TwoRoomHouse,
    Smithy,
    Farmland,
    DoubleFarmland,
    LightPost,
    Road,
}

struct VillagePieceData {
    base: Piece,
    h_pos: i32,
    desert: bool,
    kind: KindState,
}

enum KindState {
    Well,
    SimpleHouse { terrace: bool },
    SmallTemple,
    BookHouse,
    SmallHut { hut_type: i32, has_chest: bool },
    PigHouse,
    TwoRoomHouse,
    Smithy { has_made_chest: bool },
    Farmland { crop_a: u8, crop_b: u8 },
    DoubleFarmland { crop_a: u8, crop_b: u8, crop_c: u8, crop_d: u8 },
    LightPost,
    Road,
}

impl KindState {
    fn kind(&self) -> Kind {
        match self {
            KindState::Well => Kind::Well,
            KindState::SimpleHouse { .. } => Kind::SimpleHouse,
            KindState::SmallTemple => Kind::SmallTemple,
            KindState::BookHouse => Kind::BookHouse,
            KindState::SmallHut { .. } => Kind::SmallHut,
            KindState::PigHouse => Kind::PigHouse,
            KindState::TwoRoomHouse => Kind::TwoRoomHouse,
            KindState::Smithy { .. } => Kind::Smithy,
            KindState::Farmland { .. } => Kind::Farmland,
            KindState::DoubleFarmland { .. } => Kind::DoubleFarmland,
            KindState::LightPost => Kind::LightPost,
            KindState::Road => Kind::Road,
        }
    }
}

/// 一座村庄：起点 + 全部片段 + 权重和待处理队列
pub struct Village {
    pieces: Vec<VillagePieceData>,
    weights: Vec<PieceWeight>,
    pending_side: Vec<usize>,
    pending_forward: Vec<usize>,
    last_piece: &'static str,
    desert: bool,
    /// `StartPiece` 的初始外框（子片段距离判定用，不随 postProcess 下沉）
    start_box: BoundingBox,
    village_type: i32,
    locator: (i32, i32, i32),
}

/// `VillageFeature::apply`：在 `chunk_x/z` 周围扫描候选点并生成村庄
pub fn prepare(
    cache: &mut HashMap<(i32, i32), Option<Village>>,
    biomes: &BiomeGen,
    seed: u32,
    chunk_x: i32,
    chunk_z: i32,
) {
    let mut random = McpeRandom::new(seed);
    for x in chunk_x - SCAN_RADIUS..=chunk_x + SCAN_RADIUS {
        for z in chunk_z - SCAN_RADIUS..=chunk_z + SCAN_RADIUS {
            if cache.contains_key(&(x, z)) {
                continue;
            }
            if !is_feature_chunk(&mut random, biomes, seed, x, z) {
                cache.insert((x, z), None);
                continue;
            }
            let desert = is_desert(biomes.biome_at(x * 16 + 2, z * 16 + 2));
            cache.insert((x, z), Some(Village::create(desert, &mut random, x * 16 + 2, z * 16 + 2, 0)));
        }
    }
}

/// `VillageFeature::postProcess`：把所有与当前区块相交的村庄片段写进世界
pub fn post_process(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    chunk_x: i32,
    chunk_z: i32,
    cache: &mut HashMap<(i32, i32), Option<Village>>,
) -> bool {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    let column = BoundingBox::new(base_x, 1, base_z, base_x + 15, 512, base_z + 15);
    // 按特征区块坐标排序，保证跨区块结果可复现
    let mut keys: Vec<(i32, i32)> = cache
        .iter()
        .filter_map(|(key, village)| village.as_ref().map(|_| *key))
        .collect();
    keys.sort_unstable();

    let mut touched = false;
    for key in keys {
        let Some(entry) = cache.get_mut(&key) else {
            continue;
        };
        let Some(village) = entry.as_mut() else {
            continue;
        };
        for index in 0..village.pieces.len() {
            if !village.pieces[index].base.bounding_box.intersects(&column) {
                continue;
            }
            village.post_process_piece(world, random, index, &column);
            touched = true;
        }
    }
    touched
}

fn is_desert(biome: u8) -> bool {
    biome == DESERT || biome == DESERT_HILLS
}

/// `VillageFeature::isFeatureChunk`：40 区块网格 + 三种群系
///
/// 要塞的 `StrongholdFeature::isFeatureChunk` 会复用它来挑中心点。
pub(super) fn is_feature_chunk(
    random: &mut McpeRandom,
    biomes: &BiomeGen,
    world_seed: u32,
    chunk_x: i32,
    chunk_z: i32,
) -> bool {
    let mut x = chunk_x;
    let mut z = chunk_z;
    if x < 0 {
        x -= 39;
    }
    if z < 0 {
        z -= 39;
    }
    let grid_x = x / 40;
    let grid_z = z / 40;
    let seed = (x as i64) * 341_873_128_712
        + (z as i64) * 132_897_987_541
        + world_seed as i64
        + 10_387_312;
    random.set_seed(seed as u32);
    let grid_x = grid_x * 40 + random.next_int(28) as i32;
    let grid_z = grid_z * 40 + random.next_int(28) as i32;
    if chunk_x != grid_x || chunk_z != grid_z {
        return false;
    }
    // containsOnly(x*16+8, z*16+8, 0)：中心方块的 4 格分辨率原始 biome
    let biome = biomes.raw_biome_at(chunk_x * 4 + 2, chunk_z * 4 + 2);
    matches!(biome, PLAINS | DESERT | SAVANNA)
}

impl Village {
    fn create(desert: bool, random: &mut McpeRandom, x: i32, z: i32, village_type: i32) -> Self {
        let t = village_type;
        let mut weights = vec![
            weight("SimpleHouse", 4, math_next_int(random, t + 2, 2 * t + 4)),
            weight("SmallTemple", 20, math_next_int(random, t, t + 1)),
            weight("BookHouse", 20, math_next_int(random, t, t + 2)),
            weight("SmallHut", 3, math_next_int(random, t + 2, 3 * t + 5)),
            weight("PigHouse", 15, math_next_int(random, t, t + 2)),
            weight("DoubleFarmland", 3, math_next_int(random, t + 1, t + 4)),
            weight("Farmland", 3, math_next_int(random, t + 2, 2 * t + 4)),
            weight("Smithy", 15, math_next_int(random, 0, t + 1)),
            weight("TwoRoomHouse", 8, math_next_int(random, t, 2 * t + 3)),
        ];
        weights.retain(|w| w.max != 0);

        // Well 构造：朝向随机 + 6×15×6 的井壳
        let orientation = random.next_int(4) as i32;
        let bbox = BoundingBox::new(x, 64, z, x + 5, 78, z + 5);
        let locator = (x + 3, 71, z + 3);
        let mut village = Self {
            pieces: vec![VillagePieceData {
                base: Piece {
                    bounding_box: bbox,
                    orientation,
                    piece_type: 0,
                },
                h_pos: -1,
                desert,
                kind: KindState::Well,
            }],
            weights,
            pending_side: Vec::new(),
            pending_forward: Vec::new(),
            last_piece: "",
            desert,
            start_box: bbox,
            village_type,
            locator,
        };
        village.add_start_children(random);
        village.run_pending(random);
        village
    }

    /// `StartPiece::addChildren`：井的四方铺路
    fn add_start_children(&mut self, random: &mut McpeRandom) {
        let b = self.start_box;
        let _ = self.generate_and_add_road(random, b.x0 - 1, b.y1 - 4, b.z0 + 1, 1, 0);
        let _ = self.generate_and_add_road(random, b.x1 + 1, b.y1 - 4, b.z0 + 1, 3, 0);
        let _ = self.generate_and_add_road(random, b.x0 + 1, b.y1 - 4, b.z0 - 1, 2, 0);
        let _ = self.generate_and_add_road(random, b.x0 + 1, b.y1 - 4, b.z1 + 1, 0, 0);
    }

    fn run_pending(&mut self, random: &mut McpeRandom) {
        while !self.pending_forward.is_empty() || !self.pending_side.is_empty() {
            if self.pending_forward.is_empty() {
                let index = random.next_int(self.pending_side.len() as u32) as usize;
                let piece = self.pending_side.remove(index);
                self.road_add_children(piece, random);
            } else {
                let index = random.next_int(self.pending_forward.len() as u32) as usize;
                let piece = self.pending_forward.remove(index);
                self.road_add_children(piece, random);
            }
        }
    }

    fn push(&mut self, piece: VillagePieceData) -> usize {
        let index = self.pieces.len();
        self.pieces.push(piece);
        index
    }

    /// `StructurePiece::getTotalWeight`
    fn total_weight(&self) -> i32 {
        if self.weights.is_empty() {
            return -1;
        }
        let remaining = self.weights.iter().any(|w| w.max > 0 && w.max > w.generated);
        if !remaining {
            return -1;
        }
        self.weights.iter().map(|w| w.weight).sum()
    }

    /// `VillagePiece::generateAndAddRoadPiece`
    fn generate_and_add_road(
        &mut self,
        random: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        dir: i32,
        depth: i32,
    ) -> Option<usize> {
        if depth > self.village_type + 3 {
            return None;
        }
        if (x - self.start_box.x0).abs() > MAX_OFFSET || (z - self.start_box.z0).abs() > MAX_OFFSET {
            return None;
        }
        let bbox = find_road_box(&self.pieces, random, x, y, z, dir);
        if !bbox.valid() || bbox.y0 <= 10 {
            return None;
        }
        let index = self.push(village_piece(KindState::Road, bbox, dir, depth, self.desert));
        self.pending_forward.push(index);
        Some(index)
    }

    /// `VillagePiece::generateAndAddPiece`：房子/灯柱进入待处理队列
    fn generate_and_add_piece(
        &mut self,
        random: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        dir: i32,
        depth: i32,
    ) -> Option<usize> {
        if depth > MAX_DEPTH {
            return None;
        }
        if (x - self.start_box.x0).abs() > MAX_OFFSET || (z - self.start_box.z0).abs() > MAX_OFFSET {
            return None;
        }
        let piece = self.generate_piece_from_small_door(random, x, y, z, dir, depth + 1)?;
        let index = self.push(piece);
        self.pending_side.push(index);
        Some(index)
    }

    /// `VillagePiece::generatePieceFromSmallDoor`：权重抽取 + 灯柱兜底
    fn generate_piece_from_small_door(
        &mut self,
        random: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        dir: i32,
        depth: i32,
    ) -> Option<VillagePieceData> {
        let total = self.total_weight();
        if total <= 0 {
            return None;
        }
        for _ in 0..5 {
            let mut roll = random.next_int(total as u32) as i32;
            let mut index = 0;
            while index < self.weights.len() {
                let weight = self.weights[index].clone();
                roll -= weight.weight;
                if roll >= 0 {
                    index += 1;
                    continue;
                }
                if (weight.max != 0 && weight.max <= weight.generated) || weight.min_depth > depth {
                    break;
                }
                if weight.name == self.last_piece && self.weights.len() > 1 {
                    break;
                }
                let Some(piece) = self.find_and_create_piece(weight.name, random, x, y, z, dir, depth) else {
                    index += 1;
                    continue;
                };
                self.weights[index].generated += 1;
                self.last_piece = weight.name;
                if self.weights[index].max != 0 && self.weights[index].generated >= self.weights[index].max {
                    self.weights.remove(index);
                }
                return Some(piece);
            }
        }

        let bbox = BoundingBox::orient_box(x, y, z, 0, 0, 0, 3, 4, 2, dir);
        if find_collision(&self.pieces, &bbox) {
            return None;
        }
        Some(village_piece(KindState::LightPost, bbox, dir, depth, self.desert))
    }

    /// `VillagePiece::findAndCreatePieceFactory`
    #[allow(clippy::too_many_arguments)]
    fn find_and_create_piece(
        &self,
        name: &'static str,
        random: &mut McpeRandom,
        x: i32,
        y: i32,
        z: i32,
        dir: i32,
        depth: i32,
    ) -> Option<VillagePieceData> {
        let (width, height, depth_size) = match name {
            "SimpleHouse" => (5, 6, 5),
            "SmallTemple" => (5, 12, 9),
            "BookHouse" => (9, 9, 6),
            "SmallHut" => (4, 6, 5),
            "PigHouse" => (9, 7, 11),
            "DoubleFarmland" => (13, 4, 9),
            "Farmland" => (7, 4, 9),
            "Smithy" => (10, 6, 7),
            "TwoRoomHouse" => (9, 7, 12),
            _ => return None,
        };
        let bbox = BoundingBox::orient_box(x, y, z, 0, 0, 0, width, height, depth_size, dir);
        if find_collision(&self.pieces, &bbox) {
            return None;
        }
        let state = match name {
            "SimpleHouse" => KindState::SimpleHouse {
                terrace: random.next_boolean(),
            },
            "SmallTemple" => KindState::SmallTemple,
            "BookHouse" => KindState::BookHouse,
            "SmallHut" => KindState::SmallHut {
                has_chest: random.next_boolean(),
                hut_type: random.next_int(3) as i32,
            },
            "PigHouse" => KindState::PigHouse,
            "DoubleFarmland" => KindState::DoubleFarmland {
                crop_a: select_crops(random, self.locator),
                crop_b: select_crops(random, self.locator),
                crop_c: select_crops(random, self.locator),
                crop_d: select_crops(random, self.locator),
            },
            "Farmland" => KindState::Farmland {
                crop_a: select_crops(random, self.locator),
                crop_b: select_crops(random, self.locator),
            },
            "Smithy" => KindState::Smithy { has_made_chest: false },
            "TwoRoomHouse" => KindState::TwoRoomHouse,
            _ => return None,
        };
        Some(village_piece(state, bbox, dir, depth, self.desert))
    }

    /// `VillagePiece::generateHouseNorthernLeft/Right` 的统一入口
    fn generate_house(
        &mut self,
        road: usize,
        y: i32,
        z: i32,
        right: bool,
        random: &mut McpeRandom,
    ) -> Option<usize> {
        let piece = &self.pieces[road];
        let bbox = piece.base.bounding_box;
        let orientation = piece.base.orientation;
        let piece_type = piece.base.piece_type;
        match (orientation, right) {
            (0 | 2, false) => {
                self.generate_and_add_piece(random, bbox.x0 - 1, bbox.y0 + y, bbox.z0 + z, 1, piece_type)
            }
            (0 | 2, true) => {
                self.generate_and_add_piece(random, bbox.x1 + 1, bbox.y0 + y, bbox.z0 + z, 3, piece_type)
            }
            (1 | 3, false) => {
                self.generate_and_add_piece(random, bbox.x0 + z, bbox.y0 + y, bbox.z0 - 1, 2, piece_type)
            }
            (1 | 3, true) => {
                self.generate_and_add_piece(random, bbox.x0 + z, bbox.y0 + y, bbox.z1 + 1, 0, piece_type)
            }
            _ => None,
        }
    }

    /// `StraightRoad::addChildren`：两侧挂房子，再尝试接下一段路
    fn road_add_children(&mut self, road: usize, random: &mut McpeRandom) {
        let piece = &self.pieces[road];
        let bbox = piece.base.bounding_box;
        let orientation = piece.base.orientation;
        let piece_type = piece.base.piece_type;
        let length = match piece.kind.kind() {
            Kind::Road => bbox.x_span().max(bbox.z_span()),
            _ => return,
        };

        let mut has_house = false;
        let mut offset = random.next_int(5) as i32;
        while offset < length - 8 {
            if let Some(child) = self.generate_house(road, 0, offset, false, random) {
                has_house = true;
                offset += larger_span(self.pieces[child].base.bounding_box);
            }
            offset += random.next_int(5) as i32 + 2;
        }
        let mut offset = random.next_int(5) as i32;
        while offset < length - 8 {
            if let Some(child) = self.generate_house(road, 0, offset, true, random) {
                has_house = true;
                offset += larger_span(self.pieces[child].base.bounding_box);
            }
            offset += random.next_int(5) as i32 + 2;
        }

        if !has_house {
            return;
        }
        if random.next_int(3) != 0 {
            match orientation {
                0 => {
                    let _ = self.generate_and_add_road(random, bbox.x0 - 1, bbox.y0, bbox.z1 - 2, 1, piece_type);
                }
                1 => {
                    let _ = self.generate_and_add_road(random, bbox.x0, bbox.y0, bbox.z0 - 1, 2, piece_type);
                }
                2 => {
                    let _ = self.generate_and_add_road(random, bbox.x0 - 1, bbox.y0, bbox.z0, 1, piece_type);
                }
                3 => {
                    let _ = self.generate_and_add_road(random, bbox.x1 - 2, bbox.y0, bbox.z0 - 1, 2, piece_type);
                }
                _ => {}
            }
        }
        if random.next_int(3) != 0 {
            match orientation {
                0 => {
                    let _ = self.generate_and_add_road(random, bbox.x1 + 1, bbox.y0, bbox.z1 - 2, 3, piece_type);
                }
                1 => {
                    let _ = self.generate_and_add_road(random, bbox.x0, bbox.y0, bbox.z1 + 1, 0, piece_type);
                }
                2 => {
                    let _ = self.generate_and_add_road(random, bbox.x1 + 1, bbox.y0, bbox.z0, 3, piece_type);
                }
                3 => {
                    let _ = self.generate_and_add_road(random, bbox.x1 - 2, bbox.y0, bbox.z1 + 1, 0, piece_type);
                }
                _ => {}
            }
        }
    }

    /// 单个片段的 `postProcess`（含首次相交时的 y 校正）
    fn post_process_piece(
        &mut self,
        world: &mut GenWorld,
        random: &mut McpeRandom,
        index: usize,
        column: &BoundingBox,
    ) {
        let piece = &mut self.pieces[index];
        let shift = match piece.kind.kind() {
            Kind::Well => Some(3),
            Kind::SimpleHouse => Some(5),
            Kind::SmallTemple => Some(11),
            Kind::BookHouse => Some(8),
            Kind::SmallHut => Some(5),
            Kind::PigHouse | Kind::TwoRoomHouse => Some(6),
            Kind::Smithy => Some(5),
            Kind::Farmland | Kind::DoubleFarmland | Kind::LightPost => Some(3),
            Kind::Road => None,
        };
        if piece.h_pos < 0 && let Some(offset) = shift {
            let height = average_ground_height(world, &piece.base, column);
            piece.h_pos = height;
            if height < 0 {
                return;
            }
            let dy = height - piece.base.bounding_box.y1 + offset;
            piece.base.bounding_box.shift_y(dy);
        }

        let desert = piece.desert;
        match &mut piece.kind {
            KindState::Well => well_post(world, &piece.base, column, desert),
            KindState::SimpleHouse { terrace } => {
                simple_house_post(world, &piece.base, column, desert, *terrace)
            }
            KindState::SmallTemple => small_temple_post(world, &piece.base, column, desert),
            KindState::BookHouse => book_house_post(world, &piece.base, column, desert),
            KindState::SmallHut { hut_type, has_chest } => {
                small_hut_post(world, &piece.base, column, desert, *hut_type, *has_chest)
            }
            KindState::PigHouse => pig_house_post(world, &piece.base, column, desert),
            KindState::TwoRoomHouse => two_room_house_post(world, &piece.base, column, desert),
            KindState::Smithy { has_made_chest } => {
                smithy_post(world, random, &piece.base, column, desert, has_made_chest)
            }
            KindState::Farmland { crop_a, crop_b } => {
                farmland_post(world, random, &piece.base, column, desert, *crop_a, *crop_b)
            }
            KindState::DoubleFarmland {
                crop_a,
                crop_b,
                crop_c,
                crop_d,
            } => double_farmland_post(
                world, random, &piece.base, column, desert, *crop_a, *crop_b, *crop_c, *crop_d,
            ),
            KindState::LightPost => light_post_post(world, &piece.base, column, desert),
            KindState::Road => road_post(world, &piece.base, column, desert),
        }
    }
}

// ---- 生成期小助手 ----

fn weight(name: &'static str, weight: i32, max: i32) -> PieceWeight {
    PieceWeight {
        name,
        weight,
        generated: 0,
        max,
        min_depth: 0,
    }
}

fn village_piece(kind: KindState, bounding_box: BoundingBox, orientation: i32, piece_type: i32, desert: bool) -> VillagePieceData {
    VillagePieceData {
        base: Piece {
            bounding_box,
            orientation,
            piece_type,
        },
        h_pos: -1,
        desert,
        kind,
    }
}

/// `Math::nextInt(random, lower, upper)`：两端都包含；`lower >= upper` 时不消耗随机数
fn math_next_int(random: &mut McpeRandom, lower: i32, upper: i32) -> i32 {
    if lower >= upper {
        return lower;
    }
    lower + random.next_int((upper - lower + 1) as u32) as i32
}

fn select_crops(random: &mut McpeRandom, locator: (i32, i32, i32)) -> u8 {
    match random.next_int(3) {
        1 => {
            let hash = ((8976890u32
                .wrapping_mul(locator.0 as u32)
                .wrapping_add(981131u32.wrapping_mul(locator.1 as u32))
                .wrapping_add(locator.2 as u32))
                >> 3)
                % 3;
            match hash {
                0 => POTATO_CROP,
                1 => BEETROOT_CROP,
                _ => CARROT_CROP,
            }
        }
        _ => WHEAT_CROP,
    }
}

fn larger_span(bbox: BoundingBox) -> i32 {
    bbox.x_span().max(bbox.z_span())
}

fn find_collision(pieces: &[VillagePieceData], box_: &BoundingBox) -> bool {
    piece::find_collision_boxes(pieces.iter().map(|p| p.base.bounding_box), box_)
}

/// `StraightRoad::findPieceBox`：7 的倍数长度，撞了就缩短再试
fn find_road_box(
    pieces: &[VillagePieceData],
    random: &mut McpeRandom,
    x: i32,
    y: i32,
    z: i32,
    orientation: i32,
) -> BoundingBox {
    let mut road_length = 7 * math_next_int(random, 3, 5);
    while road_length > 6 {
        let bbox = BoundingBox::orient_box(x, y, z, 0, 0, 0, 3, 3, road_length, orientation);
        if !find_collision(pieces, &bbox) {
            return bbox;
        }
        road_length -= 7;
    }
    BoundingBox::EMPTY
}

/// `VillagePiece::getAverageGroundHeight`：只看与本区块相交的列
fn average_ground_height(world: &GenWorld, piece: &Piece, column: &BoundingBox) -> i32 {
    let bbox = piece.bounding_box;
    let mut sum = 0i32;
    let mut count = 0i32;
    for z in bbox.z0..=bbox.z1 {
        for x in bbox.x0..=bbox.x1 {
            if column.is_inside(x, 64, z) {
                let top = world.top_solid_block(x, 127, z, false) as i32;
                sum += top.max(64);
                count += 1;
            }
        }
    }
    if count == 0 { -1 } else { sum / count }
}

/// `VillagePiece::biomeBlock`：沙漠村庄换砂岩材质
fn biome_block(desert: bool, id: u8, data: u8) -> (u8, u8) {
    if !desert {
        return (id, data);
    }
    match id {
        LOG | LOG2 | COBBLESTONE => (SANDSTONE, 0),
        WOOD_PLANKS => (SANDSTONE, 2),
        OAK_STAIRS | STONE_STAIRS => (SANDSTONE_STAIRS, data),
        GRASS_PATH => (SANDSTONE, 0),
        _ => (id, data),
    }
}

#[allow(clippy::too_many_arguments)]
fn v_place(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    desert: bool,
    id: u8,
    data: u8,
    x: i32,
    y: i32,
    z: i32,
) {
    let (id, data) = biome_block(desert, id, data);
    piece::place_block(world, piece, column, id, data, x, y, z);
}

#[allow(clippy::too_many_arguments)]
fn v_box(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    desert: bool,
    x0: i32,
    y0: i32,
    z0: i32,
    x1: i32,
    y1: i32,
    z1: i32,
    id: u8,
    data: u8,
    edge: u8,
    edge_data: u8,
    skip_air: bool,
) {
    let (id, data) = biome_block(desert, id, data);
    let (edge, edge_data) = biome_block(desert, edge, edge_data);
    piece::generate_box(
        world, piece, column, x0, y0, z0, x1, y1, z1, id, data, edge, edge_data, skip_air,
    );
}

fn stairs_data(piece: &Piece, data: u8) -> u8 {
    piece.orientation_data(OrientedBlock::Stairs, data)
}

fn door_data(piece: &Piece) -> u8 {
    piece.orientation_data(OrientedBlock::Door, 1)
}

fn ladder_data(piece: &Piece, data: u8) -> u8 {
    piece.orientation_data(OrientedBlock::Ladder, data)
}

fn furnace_data(piece: &Piece) -> u8 {
    const FACING: [u8; 4] = [3, 4, 2, 5];
    const OPPOSITE: [usize; 4] = [2, 3, 0, 1];
    FACING[OPPOSITE[piece.orientation as usize & 3]]
}

// ---- 各片段的 postProcess ----

fn well_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool) {
    v_box(
        world, piece, column, desert, 1, 0, 1, 4, 12, 4, COBBLESTONE, 0, STILL_WATER, 0, false,
    );
    for (x, z) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
        v_place(world, piece, column, desert, AIR, 0, x, 12, z);
    }
    for (x, z) in [(1, 1), (4, 1), (1, 4), (4, 4)] {
        v_place(world, piece, column, desert, FENCE, 0, x, 13, z);
        v_place(world, piece, column, desert, FENCE, 0, x, 14, z);
    }
    v_box(
        world, piece, column, desert, 1, 15, 1, 4, 15, 4, COBBLESTONE, 0, COBBLESTONE, 0, false,
    );
    for i in 0..=5 {
        for j in 0..=5 {
            if j != 0 && j != 5 && i != 0 && i != 5 {
                continue;
            }
            v_place(world, piece, column, desert, GRASS_PATH, 0, j, 11, i);
            piece::generate_air_column_up(world, piece, column, j, 12, i);
        }
    }
}

fn simple_house_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool, terrace: bool) {
    v_box(world, piece, column, desert, 0, 0, 0, 4, 0, 4, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 4, 0, 4, 4, 4, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 1, 4, 1, 3, 4, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    for (x, z) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
        for y in 1..=3 {
            v_place(world, piece, column, desert, COBBLESTONE, 0, x, y, z);
        }
    }
    v_box(world, piece, column, desert, 0, 1, 1, 0, 3, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 4, 1, 1, 4, 3, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 1, 4, 3, 3, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_place(world, piece, column, desert, GLASS_PANE, 0, 0, 2, 2);
    v_place(world, piece, column, desert, GLASS_PANE, 0, 2, 2, 4);
    v_place(world, piece, column, desert, GLASS_PANE, 0, 4, 2, 2);
    for (x, y) in [(1, 1), (1, 2), (1, 3), (3, 3), (3, 2), (3, 1)] {
        v_place(world, piece, column, desert, WOOD_PLANKS, 0, x, y, 0);
    }
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 2, 3, 0);
    if piece::get_block(world, piece, column, 2, 0, -1) == 0
        && piece::get_block(world, piece, column, 2, -1, -1) != 0
    {
        v_place(
            world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 2, 0, -1,
        );
    }
    v_box(world, piece, column, desert, 1, 1, 1, 3, 3, 3, AIR, 0, AIR, 0, false);
    if terrace {
        for (x, z) in [
            (0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (0, 4), (1, 4), (2, 4), (3, 4), (4, 4),
            (4, 1), (4, 2), (4, 3), (0, 1), (0, 2), (0, 3),
        ] {
            v_place(world, piece, column, desert, FENCE, 0, x, 5, z);
        }
        let data = ladder_data(piece, 3);
        for y in 1..=4 {
            v_place(world, piece, column, desert, LADDER, data, 3, y, 3);
        }
    }
    v_place(
        world,
        piece,
        column,
        desert,
        TORCH,
        piece.torch_data(0),
        2,
        3,
        1,
    );
    for z in 0..5 {
        for x in 0..5 {
            piece::generate_air_column_up(world, piece, column, x, 6, z);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
}

fn small_hut_post(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    desert: bool,
    hut_type: i32,
    has_chest: bool,
) {
    v_box(world, piece, column, desert, 1, 1, 1, 3, 5, 4, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 0, 0, 0, 3, 0, 4, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 0, 1, 2, 0, 3, DIRT, 0, DIRT, 0, false);
    let roof_y = if has_chest { 4 } else { 5 };
    v_box(world, piece, column, desert, 1, roof_y, 1, 2, roof_y, 3, LOG, 0, LOG, 0, false);
    for (x, z) in [(1, 0), (2, 0), (1, 4), (2, 4)] {
        v_place(world, piece, column, desert, LOG, 0, x, 4, z);
    }
    for (x, z) in [(0, 1), (0, 2), (0, 3), (3, 1), (3, 2), (3, 3)] {
        v_place(world, piece, column, desert, LOG, 0, x, 4, z);
    }
    v_box(world, piece, column, desert, 0, 1, 0, 0, 3, 0, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 3, 1, 0, 3, 3, 0, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 0, 1, 4, 0, 3, 4, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 3, 1, 4, 3, 3, 4, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 0, 1, 1, 0, 3, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 3, 1, 1, 3, 3, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 1, 0, 2, 3, 0, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 1, 4, 2, 3, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_place(world, piece, column, desert, GLASS_PANE, 0, 0, 2, 2);
    v_place(world, piece, column, desert, GLASS_PANE, 0, 3, 2, 2);
    if hut_type > 0 {
        v_place(world, piece, column, desert, FENCE, 0, hut_type, 1, 3);
        v_place(
            world, piece, column, desert, WOOL_CARPET, WOOL_CARPET_DATA, hut_type, 2, 3,
        );
    }
    v_place(world, piece, column, desert, AIR, 0, 1, 1, 0);
    v_place(world, piece, column, desert, AIR, 0, 1, 2, 0);
    piece::create_door(world, piece, column, 1, 1, 0, door_data(piece));
    if piece::get_block(world, piece, column, 1, 0, -1) == 0
        && piece::get_block(world, piece, column, 1, -1, -1) != 0
    {
        v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 1, 0, -1);
    }
    for x in 0..5 {
        for z in 0..4 {
            piece::generate_air_column_up(world, piece, column, z, 6, x);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, z, -1, x);
        }
    }
}

fn small_temple_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool) {
    v_box(world, piece, column, desert, 1, 1, 1, 3, 3, 7, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 1, 5, 1, 3, 9, 3, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 1, 0, 0, 3, 0, 8, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 1, 0, 3, 10, 0, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 1, 1, 0, 10, 3, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 4, 1, 1, 4, 10, 3, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 0, 4, 0, 4, 7, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 4, 0, 4, 4, 4, 7, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 1, 8, 3, 4, 8, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 5, 4, 3, 10, 4, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 5, 5, 3, 5, 7, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 9, 0, 4, 9, 4, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 4, 0, 4, 4, 4, COBBLESTONE, 0, COBBLESTONE, 0, false);
    for (x, y, z) in [(0, 11, 2), (4, 11, 2), (2, 11, 0), (2, 11, 4), (1, 1, 6), (1, 1, 7), (2, 1, 7), (3, 1, 6), (3, 1, 7)] {
        v_place(world, piece, column, desert, COBBLESTONE, 0, x, y, z);
    }
    v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 1, 1, 5);
    v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 2, 1, 6);
    v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 3, 1, 5);
    v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 1), 1, 2, 7);
    v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 0), 3, 2, 7);
    for (x, y, z) in [
        (0, 2, 2), (0, 3, 2), (4, 2, 2), (4, 3, 2), (0, 6, 2), (0, 7, 2), (4, 6, 2),
        (4, 7, 2), (2, 6, 0), (2, 7, 0), (2, 6, 4), (2, 7, 4), (0, 3, 6), (4, 3, 6), (2, 3, 8),
    ] {
        v_place(world, piece, column, desert, GLASS_PANE, 0, x, y, z);
    }
    v_place(world, piece, column, desert, TORCH, piece.torch_data(2), 2, 4, 7);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(1), 1, 4, 6);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(3), 3, 4, 6);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(0), 2, 4, 5);
    let data = ladder_data(piece, 4);
    for i in 1..10 {
        v_place(world, piece, column, desert, LADDER, data, 3, i, 3);
    }
    v_place(world, piece, column, desert, AIR, 0, 2, 1, 0);
    v_place(world, piece, column, desert, AIR, 0, 2, 2, 0);
    piece::create_door(world, piece, column, 2, 1, 0, door_data(piece));
    if piece::get_block(world, piece, column, 2, 0, -1) == 0
        && piece::get_block(world, piece, column, 2, -1, -1) != 0
    {
        v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 2, 0, -1);
    }
    for i in 0..9 {
        for j in 0..5 {
            piece::generate_air_column_up(world, piece, column, j, 12, i);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, j, -1, i);
        }
    }
}

fn book_house_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool) {
    v_box(world, piece, column, desert, 1, 1, 1, 7, 5, 4, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 0, 0, 0, 8, 0, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 5, 0, 8, 5, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 6, 1, 8, 6, 4, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 7, 2, 8, 7, 3, COBBLESTONE, 0, COBBLESTONE, 0, false);
    let south = stairs_data(piece, 3);
    let north = stairs_data(piece, 2);
    for z in -1..3 {
        for x in 0..9 {
            v_place(world, piece, column, desert, OAK_STAIRS, south, x, z + 6, z);
            v_place(world, piece, column, desert, OAK_STAIRS, north, x, z + 6, 5 - z);
        }
    }
    v_box(world, piece, column, desert, 0, 1, 0, 0, 1, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 1, 5, 8, 1, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 8, 1, 0, 8, 1, 4, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 2, 1, 0, 7, 1, 0, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 2, 0, 0, 4, 0, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 2, 5, 0, 4, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 8, 2, 5, 8, 4, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 8, 2, 0, 8, 4, 0, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 2, 1, 0, 4, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 2, 5, 7, 4, 5, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 8, 2, 1, 8, 4, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 2, 0, 7, 4, 0, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    for (x, y, z) in [
        (4, 2, 0), (5, 2, 0), (6, 2, 0), (4, 3, 0), (5, 3, 0), (6, 3, 0), (0, 2, 2),
        (0, 2, 3), (0, 3, 2), (0, 3, 3), (8, 2, 2), (8, 2, 3), (8, 3, 2), (8, 3, 3),
        (2, 2, 5), (3, 2, 5), (5, 2, 5), (6, 2, 5),
    ] {
        v_place(world, piece, column, desert, GLASS_PANE, 0, x, y, z);
    }
    v_box(world, piece, column, desert, 1, 4, 1, 7, 4, 1, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 4, 4, 7, 4, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 3, 4, 7, 3, 4, BOOKSHELF, 0, BOOKSHELF, 0, false);
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 7, 1, 4);
    v_place(world, piece, column, desert, OAK_STAIRS, stairs_data(piece, 0), 7, 1, 3);
    for x in [6, 5, 4, 3] {
        v_place(world, piece, column, desert, OAK_STAIRS, south, x, 1, 4);
    }
    v_place(world, piece, column, desert, FENCE, 0, 6, 1, 3);
    v_place(world, piece, column, desert, WOOL_CARPET, WOOL_CARPET_DATA, 6, 2, 3);
    v_place(world, piece, column, desert, FENCE, 0, 4, 1, 3);
    v_place(world, piece, column, desert, WOOL_CARPET, WOOL_CARPET_DATA, 4, 2, 3);
    v_place(world, piece, column, desert, WORKBENCH, 0, 7, 1, 1);
    v_place(world, piece, column, desert, AIR, 0, 1, 1, 0);
    v_place(world, piece, column, desert, AIR, 0, 1, 2, 0);
    piece::create_door(world, piece, column, 1, 1, 0, door_data(piece));
    if piece::get_block(world, piece, column, 1, 0, -1) == 0
        && piece::get_block(world, piece, column, 1, -1, -1) != 0
    {
        v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 1, 0, -1);
    }
    for z in 0..6 {
        for x in 0..9 {
            piece::generate_air_column_up(world, piece, column, x, 9, z);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
}

fn pig_house_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool) {
    v_box(world, piece, column, desert, 1, 1, 1, 7, 4, 4, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 2, 1, 6, 8, 4, 10, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 2, 0, 6, 8, 0, 10, DIRT, 0, DIRT, 0, false);
    v_place(world, piece, column, desert, COBBLESTONE, 0, 6, 0, 6);
    v_box(world, piece, column, desert, 2, 1, 6, 2, 1, 10, FENCE, 0, FENCE, 0, false);
    v_box(world, piece, column, desert, 8, 1, 6, 8, 1, 10, FENCE, 0, FENCE, 0, false);
    v_box(world, piece, column, desert, 3, 1, 10, 7, 1, 10, FENCE, 0, FENCE, 0, false);
    v_box(world, piece, column, desert, 1, 0, 1, 7, 0, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 0, 0, 0, 3, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 8, 0, 0, 8, 3, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 0, 0, 7, 1, 0, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 0, 5, 7, 1, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 2, 0, 7, 3, 0, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 2, 5, 7, 3, 5, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 4, 1, 8, 4, 1, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 4, 4, 8, 4, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 5, 2, 8, 5, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    for (x, z) in [(0, 2), (0, 3), (8, 2), (8, 3)] {
        v_place(world, piece, column, desert, WOOD_PLANKS, 0, x, 4, z);
    }
    let south = stairs_data(piece, 3);
    let north = stairs_data(piece, 2);
    for z in -1..3 {
        for x in 0..9 {
            v_place(world, piece, column, desert, OAK_STAIRS, south, x, z + 4, z);
            v_place(world, piece, column, desert, OAK_STAIRS, north, x, z + 4, 5 - z);
        }
    }
    for (x, z) in [(0, 1), (0, 4), (8, 1), (8, 4)] {
        v_place(world, piece, column, desert, LOG, 0, x, 2, z);
    }
    for (x, z) in [(0, 2), (0, 3), (8, 2), (8, 3), (2, 5), (3, 5), (5, 0), (6, 5)] {
        v_place(world, piece, column, desert, GLASS_PANE, 0, x, 2, z);
    }
    v_place(world, piece, column, desert, FENCE, 0, 2, 1, 3);
    v_place(world, piece, column, desert, WOOL_CARPET, WOOL_CARPET_DATA, 2, 2, 3);
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 1, 1, 4);
    v_place(world, piece, column, desert, OAK_STAIRS, stairs_data(piece, 3), 2, 1, 4);
    v_place(world, piece, column, desert, OAK_STAIRS, stairs_data(piece, 1), 1, 1, 3);
    v_box(world, piece, column, desert, 5, 0, 1, 7, 0, 3, DOUBLE_STONE_SLAB, 0, DOUBLE_STONE_SLAB, 0, false);
    v_place(world, piece, column, desert, DOUBLE_STONE_SLAB, 0, 6, 1, 1);
    v_place(world, piece, column, desert, DOUBLE_STONE_SLAB, 0, 6, 1, 2);
    v_place(world, piece, column, desert, AIR, 0, 2, 1, 0);
    v_place(world, piece, column, desert, AIR, 0, 2, 2, 0);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(0), 2, 3, 1);
    piece::create_door(world, piece, column, 2, 1, 0, door_data(piece));
    if piece::get_block(world, piece, column, 2, 0, -1) == 0
        && piece::get_block(world, piece, column, 2, -1, -1) != 0
    {
        v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 2, 0, -1);
    }
    v_place(world, piece, column, desert, AIR, 0, 6, 1, 5);
    v_place(world, piece, column, desert, AIR, 0, 6, 2, 5);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(2), 6, 3, 4);
    piece::create_door(world, piece, column, 6, 1, 5, door_data(piece));
    for z in 0..5 {
        for x in 0..9 {
            piece::generate_air_column_up(world, piece, column, x, 7, z);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
}

fn two_room_house_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool) {
    v_box(world, piece, column, desert, 1, 1, 1, 7, 4, 4, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 2, 1, 6, 8, 4, 10, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 2, 0, 5, 8, 0, 10, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 0, 1, 7, 0, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 0, 0, 0, 3, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 8, 0, 0, 8, 3, 10, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 0, 0, 7, 2, 0, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 0, 5, 2, 1, 5, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 2, 0, 6, 2, 3, 10, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 3, 0, 10, 7, 3, 10, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 1, 2, 0, 7, 3, 0, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 2, 5, 2, 3, 5, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 4, 1, 8, 4, 1, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 4, 4, 3, 4, 4, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 5, 2, 8, 5, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    for (x, z) in [(0, 2), (0, 3), (8, 2), (8, 3), (8, 4)] {
        v_place(world, piece, column, desert, WOOD_PLANKS, 0, x, 4, z);
    }
    let south = stairs_data(piece, 3);
    let north = stairs_data(piece, 2);
    for z in -1..=2 {
        for x in 0..=8 {
            v_place(world, piece, column, desert, OAK_STAIRS, south, x, z + 4, z);
            if (z > -1 || x <= 1) && (z > 0 || x <= 3) && (z > 1 || x <= 4 || x >= 6) {
                v_place(world, piece, column, desert, OAK_STAIRS, north, x, z + 4, 5 - z);
            }
        }
    }
    v_box(world, piece, column, desert, 3, 4, 5, 3, 4, 10, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 7, 4, 2, 7, 4, 10, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 4, 5, 4, 4, 5, 10, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 6, 5, 4, 6, 5, 10, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 5, 6, 3, 5, 6, 10, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    let back = stairs_data(piece, 0);
    for x in (1..=4).rev() {
        v_place(world, piece, column, desert, WOOD_PLANKS, 0, x, x + 2, 7 - x);
        for z in 8 - x..=10 {
            v_place(world, piece, column, desert, OAK_STAIRS, back, x, x + 2, z);
        }
    }
    let side = stairs_data(piece, 1);
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 6, 6, 3);
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 7, 5, 4);
    v_place(world, piece, column, desert, OAK_STAIRS, side, 6, 6, 4);
    for x in 6..=8 {
        for z in 5..=10 {
            v_place(world, piece, column, desert, OAK_STAIRS, side, x, 12 - x, z);
        }
    }
    for (x, z) in [(0, 1), (0, 4), (4, 0), (6, 0), (8, 1), (8, 4), (8, 6), (8, 9), (2, 6), (2, 9)] {
        v_place(world, piece, column, desert, LOG, 0, x, 2, z);
    }
    for (x, z) in [(0, 2), (0, 3), (5, 0), (8, 2), (8, 3), (8, 7), (8, 8), (2, 7), (2, 8)] {
        v_place(world, piece, column, desert, GLASS_PANE, 0, x, 2, z);
    }
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 8, 2, 5);
    v_place(world, piece, column, desert, LOG, 0, 4, 4, 10);
    v_place(world, piece, column, desert, GLASS_PANE, 0, 5, 4, 10);
    v_place(world, piece, column, desert, LOG, 0, 6, 4, 10);
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 5, 5, 10);
    v_place(world, piece, column, desert, AIR, 0, 2, 1, 0);
    v_place(world, piece, column, desert, AIR, 0, 2, 2, 0);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(0), 2, 3, 1);
    piece::create_door(world, piece, column, 2, 1, 0, door_data(piece));
    v_box(world, piece, column, desert, 1, 0, -1, 3, 2, -1, AIR, 0, AIR, 0, false);
    if piece::get_block(world, piece, column, 2, 0, -1) == 0
        && piece::get_block(world, piece, column, 2, -1, -1) != 0
    {
        v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), 2, 0, -1);
    }
    for z in 0..5 {
        for x in 0..9 {
            piece::generate_air_column_up(world, piece, column, x, 7, z);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
    for z in 5..11 {
        for x in 2..9 {
            piece::generate_air_column_up(world, piece, column, x, 7, z);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
}

fn smithy_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    desert: bool,
    has_made_chest: &mut bool,
) {
    v_box(world, piece, column, desert, 0, 1, 0, 9, 4, 6, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 0, 0, 0, 9, 0, 6, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 4, 0, 9, 4, 6, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_box(world, piece, column, desert, 0, 5, 0, 9, 5, 6, STONE_SLAB, 0, STONE_SLAB, 0, false);
    v_box(world, piece, column, desert, 1, 5, 1, 8, 5, 5, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 1, 1, 0, 2, 3, 0, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 1, 0, 0, 4, 0, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 3, 1, 0, 3, 4, 0, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 0, 1, 6, 0, 4, 6, LOG, 0, LOG, 0, false);
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 3, 3, 1);
    v_box(world, piece, column, desert, 3, 1, 2, 3, 3, 2, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 4, 1, 3, 5, 3, 3, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 0, 1, 1, 0, 3, 5, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 1, 1, 6, 5, 3, 6, WOOD_PLANKS, 0, WOOD_PLANKS, 0, false);
    v_box(world, piece, column, desert, 5, 1, 0, 5, 3, 0, FENCE, 0, FENCE, 0, false);
    v_box(world, piece, column, desert, 9, 1, 0, 9, 3, 0, FENCE, 0, FENCE, 0, false);
    v_box(world, piece, column, desert, 6, 1, 4, 9, 4, 6, COBBLESTONE, 0, COBBLESTONE, 0, false);
    v_place(world, piece, column, desert, FLOWING_LAVA, 0, 7, 1, 5);
    v_place(world, piece, column, desert, FLOWING_LAVA, 0, 8, 1, 5);
    v_place(world, piece, column, desert, IRON_FENCE, 0, 9, 2, 5);
    v_place(world, piece, column, desert, IRON_FENCE, 0, 9, 2, 4);
    v_box(world, piece, column, desert, 7, 2, 4, 8, 2, 5, AIR, 0, AIR, 0, false);
    v_place(world, piece, column, desert, COBBLESTONE, 0, 6, 1, 3);
    let furnace = furnace_data(piece);
    v_place(world, piece, column, desert, FURNACE, furnace, 6, 2, 3);
    v_place(world, piece, column, desert, FURNACE, furnace, 6, 3, 3);
    v_place(world, piece, column, desert, DOUBLE_STONE_SLAB, 0, 8, 1, 1);
    for (x, z) in [(0, 2), (0, 4), (2, 6), (4, 6)] {
        v_place(world, piece, column, desert, GLASS_PANE, 0, x, 2, z);
    }
    v_place(world, piece, column, desert, FENCE, 0, 2, 1, 4);
    v_place(world, piece, column, desert, WOOL_CARPET, WOOL_CARPET_DATA, 2, 2, 4);
    v_place(world, piece, column, desert, WOOD_PLANKS, 0, 1, 1, 5);
    v_place(world, piece, column, desert, OAK_STAIRS, stairs_data(piece, 3), 2, 1, 5);
    v_place(world, piece, column, desert, OAK_STAIRS, stairs_data(piece, 1), 1, 1, 4);

    if !*has_made_chest {
        let world_y = piece.get_world_y(1);
        let world_x = piece.get_world_x(5, 5);
        let world_z = piece.get_world_z(5, 5);
        if column.is_inside(world_x, world_y, world_z) {
            // 源码先置 true，再尝试放箱子；即使放不下随机数也照常消耗
            *has_made_chest = true;
            let count = random.next_int(6) as i32 + 3;
            if world.block(world_x, world_y, world_z) != crate::level::generator::blocks::CHEST {
                let chest_data = piece.orientation_data(OrientedBlock::Chest, 1);
                piece::place_block_world(
                    world,
                    column,
                    crate::level::generator::blocks::CHEST,
                    chest_data,
                    world_x,
                    world_y,
                    world_z,
                );
                add_chest_items_with(random, 27, count, &SMITHY_TREASURE);
            }
        }
    }

    for x in 6..9 {
        if piece::get_block(world, piece, column, x, 0, -1) == 0
            && piece::get_block(world, piece, column, x, -1, -1) != 0
        {
            v_place(world, piece, column, desert, STONE_STAIRS, stairs_data(piece, 3), x, 0, -1);
        }
    }
    for z in 0..7 {
        for x in 0..10 {
            piece::generate_air_column_up(world, piece, column, x, 6, z);
            let (id, data) = biome_block(desert, COBBLESTONE, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
}

fn farmland_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    desert: bool,
    crop_a: u8,
    crop_b: u8,
) {
    v_box(world, piece, column, desert, 0, 1, 0, 6, 4, 8, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 1, 0, 1, 2, 0, 7, FARMLAND, 0, FARMLAND, 0, false);
    v_box(world, piece, column, desert, 4, 0, 1, 5, 0, 7, FARMLAND, 0, FARMLAND, 0, false);
    v_box(world, piece, column, desert, 0, 0, 0, 0, 0, 8, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 6, 0, 0, 6, 0, 8, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 1, 0, 0, 5, 0, 0, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 1, 0, 8, 5, 0, 8, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 3, 0, 1, 3, 0, 7, STILL_WATER, 0, STILL_WATER, 0, false);
    for z in 1..8 {
        v_place(world, piece, column, desert, crop_a, math_next_int(random, 2, 7) as u8, 1, 1, z);
        v_place(world, piece, column, desert, crop_a, math_next_int(random, 2, 7) as u8, 2, 1, z);
        v_place(world, piece, column, desert, crop_b, math_next_int(random, 2, 7) as u8, 4, 1, z);
        v_place(world, piece, column, desert, crop_b, math_next_int(random, 2, 7) as u8, 5, 1, z);
    }
    for z in 0..9 {
        for x in 0..7 {
            piece::generate_air_column_up(world, piece, column, x, 4, z);
            let (id, data) = biome_block(desert, DIRT, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn double_farmland_post(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    desert: bool,
    crop_a: u8,
    crop_b: u8,
    crop_c: u8,
    crop_d: u8,
) {
    v_box(world, piece, column, desert, 0, 1, 0, 12, 4, 8, AIR, 0, AIR, 0, false);
    v_box(world, piece, column, desert, 1, 0, 1, 2, 0, 7, FARMLAND, 0, FARMLAND, 0, false);
    v_box(world, piece, column, desert, 4, 0, 1, 5, 0, 7, FARMLAND, 0, FARMLAND, 0, false);
    v_box(world, piece, column, desert, 7, 0, 1, 8, 0, 7, FARMLAND, 0, FARMLAND, 0, false);
    v_box(world, piece, column, desert, 10, 0, 1, 11, 0, 7, FARMLAND, 0, FARMLAND, 0, false);
    for x in [0, 6, 12] {
        v_box(world, piece, column, desert, x, 0, 0, x, 0, 8, LOG, 0, LOG, 0, false);
    }
    v_box(world, piece, column, desert, 1, 0, 0, 11, 0, 0, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 1, 0, 8, 11, 0, 8, LOG, 0, LOG, 0, false);
    v_box(world, piece, column, desert, 3, 0, 1, 3, 0, 7, STILL_WATER, 0, STILL_WATER, 0, false);
    v_box(world, piece, column, desert, 9, 0, 1, 9, 0, 7, STILL_WATER, 0, STILL_WATER, 0, false);
    for z in 1..8 {
        for (x, crop) in [(1, crop_a), (2, crop_a), (4, crop_b), (5, crop_b), (7, crop_c), (8, crop_c), (10, crop_d), (11, crop_d)] {
            v_place(world, piece, column, desert, crop, math_next_int(random, 2, 7) as u8, x, 1, z);
        }
    }
    for z in 0..9 {
        for x in 0..13 {
            piece::generate_air_column_up(world, piece, column, x, 4, z);
            let (id, data) = biome_block(desert, DIRT, 0);
            piece::fill_column_down(world, piece, column, id, data, x, -1, z);
        }
    }
}

fn light_post_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool) {
    v_box(world, piece, column, desert, 0, 0, 0, 2, 3, 1, AIR, 0, AIR, 0, false);
    for y in 0..3 {
        v_place(world, piece, column, desert, FENCE, 0, 1, y, 0);
    }
    v_place(world, piece, column, desert, WOOL, 15, 1, 3, 0);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(3), 0, 3, 0);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(0), 1, 3, 1);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(1), 2, 3, 0);
    v_place(world, piece, column, desert, TORCH, piece.torch_data(2), 1, 3, -1);
}

fn road_post(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, desert: bool) {
    let (path, _) = biome_block(desert, GRASS_PATH, 0);
    let (planks, _) = biome_block(desert, WOOD_PLANKS, 0);
    let bbox = piece.bounding_box;
    for x in bbox.x0..=bbox.x1 {
        for z in bbox.z0..=bbox.z1 {
            if column.is_inside(x, 64, z) {
                let y = world.top_solid_block(x, 127, z, true) as i32 - 1;
                let id = if crate::level::generator::vanilla::population::material::is_liquid(
                    world.block(x, y, z),
                ) {
                    planks
                } else {
                    path
                };
                piece::place_block_world(world, column, id, 0, x, y, z);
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

    /// 平原上的实心世界（y=0..80 石头），附近区块全部铺好
    fn stone_world(cx: i32, cz: i32) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for dx in -8..=8 {
            for dz in -8..=8 {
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

    // 40×40 网格里确实能找到村庄候选点，并能生成至少一条路
    #[test]
    fn feature_chunk_exists_and_creates_village() {
        let seed = 3_388_882_364u32;
        let biomes = crate::level::generator::genlayer::BiomeGen::new(seed as i64);
        let mut random = McpeRandom::new(seed);
        let mut sample = None;
        for cx in 0..400 {
            for cz in 0..400 {
                if is_feature_chunk(&mut random, &biomes, seed, cx, cz) {
                    sample = Some((cx, cz));
                    break;
                }
            }
            if sample.is_some() {
                break;
            }
        }
        let (cx, cz) = sample.expect("400×400 区块里没有村庄候选点");
        let desert = is_desert(biomes.biome_at(cx * 16 + 2, cz * 16 + 2));
        let village = Village::create(desert, &mut random, cx * 16 + 2, cz * 16 + 2, 0);
        assert!(village.pieces.len() > 1, "候选村庄没有生成子片段");
    }

    #[test]
    fn village_start_generates_houses_and_roads() {
        let mut random = McpeRandom::new(12345);
        let village = Village::create(false, &mut random, 16 * 100 + 2, 16 * 100 + 2, 0);
        assert!(village.pieces.len() > 1, "村庄没有任何子片段");
        assert!(
            village.pieces.iter().any(|p| p.kind.kind() == Kind::Road),
            "村庄没有道路"
        );
    }

    // 沙漠村庄的木板/圆石/楼梯要换成砂岩系
    #[test]
    fn desert_village_swaps_to_sandstone() {
        assert_eq!(biome_block(true, WOOD_PLANKS, 0), (SANDSTONE, 2));
        assert_eq!(biome_block(true, COBBLESTONE, 0), (SANDSTONE, 0));
        assert_eq!(biome_block(true, LOG, 0), (SANDSTONE, 0));
        assert_eq!(biome_block(true, OAK_STAIRS, 3), (SANDSTONE_STAIRS, 3));
        assert_eq!(biome_block(true, GRASS_PATH, 0), (SANDSTONE, 0));
        assert_eq!(biome_block(false, WOOD_PLANKS, 0), (WOOD_PLANKS, 0));
    }

    // 真实地形上生成井的四壁：检查朝向换算后的角落是圆石
    #[test]
    fn well_places_cobblestone_shell_on_flat_ground() {
        let mut random = McpeRandom::new(7);
        let mut village = Village::create(false, &mut random, 16 * 100 + 2, 16 * 100 + 2, 0);
        let mut chunks = stone_world(100, 100);
        let column = BoundingBox::new(100 << 4, 1, 100 << 4, (100 << 4) + 15, 512, (100 << 4) + 15);
        {
            let mut world = GenWorld::new(&mut chunks);
            village.post_process_piece(&mut world, &mut McpeRandom::new(9), 0, &column);
        }
        let piece = &village.pieces[0].base;
        let bbox = piece.bounding_box;
        let wx = piece.get_world_x(1, 1);
        let wz = piece.get_world_z(1, 1);
        let chunk = &chunks[&(100, 100)];
        let (lx, lz) = ((wx & 15) as usize, (wz & 15) as usize);
        assert_eq!(chunk.block(lx, bbox.y0 as usize, lz), COBBLESTONE, "井壁没写出来");
    }
}
