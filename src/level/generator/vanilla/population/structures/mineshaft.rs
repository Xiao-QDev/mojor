//! `MineshaftFeature` / `MineshaftStart` / 四种片段
//! （MCPE 0.14.1 `world/level/levelgen/structure/Mineshaft*.cpp`）。
//!
//! 与源码一致：`apply` 阶段只在区块 ±8 范围内建“候选起点”，每个候选位置
//! 都会重新 `setSeed`，因此与生成顺序无关；`postProcess` 阶段才真正写方块，
//! 并且只写当前区块列框内的格子。
//!
//! 宝箱与矿车实体属于 `postProcessMobsAt`（区块加载后的事件），不在世界生成
//! 阶段，这里不实现；铁轨与支撑柱会照常写。

use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::biome_config;
use crate::level::generator::vanilla::population::material;
use crate::level::generator::world::GenWorld;
use crate::level::generator::blocks::{AIR, DIRT, MOB_SPAWNER, TORCH};

use super::bounding_box::BoundingBox;
use super::piece::{
    self, find_collision_boxes, generate_box, generate_box_same, generate_maybe_box,
    get_block, get_brightness, is_air, is_supporting_box, maybe_generate_block, place_block,
    Piece,
};

/// 木板（`Block::mWoodPlanks`）
const WOOD_PLANKS: u8 = 5;
/// 蜘蛛网（`Block::mWeb`）
const WEB: u8 = 30;
/// 铁轨（`Block::mRail`）
const RAIL: u8 = 66;
/// 栅栏（`Block::mFence`）
const FENCE: u8 = 85;

/// `LargeFeature::radius`
const RADIUS: i32 = 8;

/// 源码里空的列框（碰撞检查失败时的返回值）
fn empty_box() -> BoundingBox {
    BoundingBox::EMPTY
}

#[derive(Clone, Copy)]
struct MineshaftData {
    block: u8,
    block_data: u8,
    fence: u8,
    fence_data: u8,
    probability: f32,
}

impl MineshaftData {
    /// `MineshaftData::MineshaftData(bool mesa)`：台地地表矿井换成金合欢木板
    fn new(surface: bool) -> Self {
        Self {
            block: WOOD_PLANKS,
            block_data: if surface { 5 } else { 0 },
            fence: FENCE,
            fence_data: if surface { 5 } else { 0 },
            probability: if surface { 0.5 } else { 1.0 },
        }
    }
}

struct Room {
    piece: Piece,
    entrances: Vec<BoundingBox>,
}

struct Corridor {
    piece: Piece,
    has_rails: bool,
    has_spiders: bool,
    corridor_length: i32,
}

struct Crossing {
    piece: Piece,
    direction: i32,
    is_two_way: bool,
}

struct Stairs {
    piece: Piece,
}

enum Shaft {
    Room(Room),
    Corridor(Corridor),
    Crossing(Crossing),
    Stairs(Stairs),
}

impl Shaft {
    fn piece(&self) -> &Piece {
        match self {
            Shaft::Room(p) => &p.piece,
            Shaft::Corridor(p) => &p.piece,
            Shaft::Crossing(p) => &p.piece,
            Shaft::Stairs(p) => &p.piece,
        }
    }
}

/// 一个矿井起点：整体外框 + 全部片段 + 木板材质
pub struct Start {
    data: MineshaftData,
    bounding_box: BoundingBox,
    pieces: Vec<Shaft>,
}

/// 参与结构碰撞判定（供 `find_collision_boxes` 使用）
fn find_collision(pieces: &[Shaft], box_: &BoundingBox) -> bool {
    find_collision_boxes(pieces.iter().map(|p| p.piece().bounding_box), box_)
}

/// `MineshaftFeature::apply`：为 `chunk_x/z` 周围 ±8 的候选区块建起点。
///
/// `cache` 对应源码的 `cachedStructures`：起点只依赖候选坐标与种子，
/// 缓存不改变结果，只是避免在相邻区块的 ±8 圈里重复递归生成。
pub fn prepare(
    cache: &mut std::collections::HashMap<(i32, i32), Option<Start>>,
    seed: u32,
    chunk_x: i32,
    chunk_z: i32,
    biome_at: impl Fn(i32, i32) -> u8,
) {
    // LargeFeature::apply 先按世界种子取两个奇数比例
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
            if !is_feature_chunk(&mut random, x, z) {
                // 记下“这里没有结构”，下次邻区再扫到就不用重算 RNG
                cache.insert((x, z), None);
                continue;
            }
            let surface = biome_config::is_mesa(biome_at(x << 4, z << 4));
            cache.insert(
                (x, z),
                Some(create_start(&MineshaftData::new(surface), surface, &mut random, x, z)),
            );
        }
    }
}

/// `MineshaftFeature::isFeatureChunk`
fn is_feature_chunk(random: &mut McpeRandom, x: i32, z: i32) -> bool {
    if random.next_float() >= 0.004 {
        return false;
    }
    (random.next_int(80) as i32) < x.abs().max(z.abs())
}

/// `MineshaftStart` 构造：房间 + 递归生成子片段，再整体下沉
fn create_start(data: &MineshaftData, surface: bool, random: &mut McpeRandom, cx: i32, cz: i32) -> Start {
    let room = new_room(0, random, cx * 16 + 2, cz * 16 + 2);
    let start_box = room.piece.bounding_box;
    let mut pieces = vec![Shaft::Room(room)];
    add_children_at(&mut pieces, 0, start_box, data, random);

    let mut bounding_box = BoundingBox::EMPTY;
    for shaft in &pieces {
        merge_box(&mut bounding_box, shaft.piece().bounding_box);
    }
    if surface {
        // `_moveToSurface`：让外框中点落到 y=68
        let offset = bounding_box.y_span() / 2 - bounding_box.y1 + 68;
        shift_all(&mut pieces, &mut bounding_box, offset);
    } else {
        move_below_sea_level(&mut pieces, &mut bounding_box, random, 10);
    }
    Start { data: *data, bounding_box, pieces }
}

fn merge_box(acc: &mut BoundingBox, b: BoundingBox) {
    acc.x0 = acc.x0.min(b.x0);
    acc.y0 = acc.y0.min(b.y0);
    acc.z0 = acc.z0.min(b.z0);
    acc.x1 = acc.x1.max(b.x1);
    acc.y1 = acc.y1.max(b.y1);
    acc.z1 = acc.z1.max(b.z1);
}

fn shift_all(pieces: &mut [Shaft], bounding_box: &mut BoundingBox, dy: i32) {
    bounding_box.shift_y(dy);
    for shaft in pieces.iter_mut() {
        match shaft {
            Shaft::Room(p) => p.piece.bounding_box.shift_y(dy),
            Shaft::Corridor(p) => p.piece.bounding_box.shift_y(dy),
            Shaft::Crossing(p) => p.piece.bounding_box.shift_y(dy),
            Shaft::Stairs(p) => p.piece.bounding_box.shift_y(dy),
        }
    }
}

/// `StructureStart::moveBelowSeaLevel`：把整体抬到海平面以下
fn move_below_sea_level(pieces: &mut [Shaft], bounding_box: &mut BoundingBox, random: &mut McpeRandom, low: i32) {
    let limit = 63 - low;
    let mut top = bounding_box.y_span() + 1;
    if top < limit {
        top += random.next_int((limit - top) as u32) as i32;
    }
    let shift = top - bounding_box.y1;
    shift_all(pieces, bounding_box, shift);
}

/// `MineshaftRoom` 构造：起点房间
fn new_room(piece_type: i32, random: &mut McpeRandom, x: i32, z: i32) -> Room {
    let max_x = x + 7 + random.next_int(6) as i32;
    let max_y = 54 + random.next_int(6) as i32;
    let max_z = z + 7 + random.next_int(6) as i32;
    Room {
        piece: Piece {
            bounding_box: BoundingBox::new(x, 50, z, max_x, max_y, max_z),
            orientation: 255,
            piece_type,
        },
        entrances: Vec::new(),
    }
}

/// `postProcess`：把与当前区块相交的所有片段写进世界
pub fn post_process(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    chunk_x: i32,
    chunk_z: i32,
    cache: &std::collections::HashMap<(i32, i32), Option<Start>>,
) -> bool {
    let base_x = chunk_x << 4;
    let base_z = chunk_z << 4;
    let column = BoundingBox::new(base_x, 1, base_z, base_x + 15, 512, base_z + 15);
    let mut touched = false;
    // 固定按 apply 的行优先顺序遍历；源码的 unordered_map 顺序不可复现
    for x in chunk_x - RADIUS..=chunk_x + RADIUS {
        for z in chunk_z - RADIUS..=chunk_z + RADIUS {
            let Some(Some(start)) = cache.get(&(x, z)) else {
                continue;
            };
            if !start.bounding_box.intersects(&column) {
                continue;
            }
            for shaft in &start.pieces {
                if shaft.piece().bounding_box.intersects(&column) {
                    // 片段自己判断是否因接触液体而放弃
                    let _ = piece_post_process(world, random, shaft, &start.data, &column);
                    touched = true;
                }
            }
        }
    }
    touched
}

fn piece_post_process(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    shaft: &Shaft,
    data: &MineshaftData,
    column: &BoundingBox,
) -> bool {
    match shaft {
        Shaft::Room(p) => room_post_process(world, &p.piece, column, p),
        Shaft::Corridor(p) => corridor_post_process(world, random, &p.piece, column, p, data),
        Shaft::Crossing(p) => crossing_post_process(world, random, &p.piece, column, p, data),
        Shaft::Stairs(p) => stairs_post_process(world, &p.piece, column),
    }
}

/// `MineshaftRoom::postProcess`
fn room_post_process(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, room: &Room) -> bool {
    if piece::edges_liquid(world, piece, column) {
        return false;
    }
    let bb = piece.bounding_box;
    // 底板：只把已有的非空气格子换成泥土
    generate_box(
        world, piece, column, bb.x0, bb.y0, bb.z0, bb.x1, bb.y0, bb.z1, DIRT, 0, AIR, 0, true,
    );
    generate_box_same(
        world,
        piece,
        column,
        bb.x0,
        bb.y0 + 1,
        bb.z0,
        bb.x1,
        (bb.y0 + 3).min(bb.y1),
        bb.z1,
        AIR,
        false,
    );
    for entrance in &room.entrances {
        generate_box_same(
            world,
            piece,
            column,
            entrance.x0,
            entrance.y1 - 2,
            entrance.z0,
            entrance.x1,
            entrance.y1,
            entrance.z1,
            AIR,
            false,
        );
    }
    piece::generate_upper_half_sphere(
        world,
        piece,
        column,
        bb.x0,
        bb.y0 + 4,
        bb.z0,
        bb.x1,
        bb.y1,
        bb.z1,
        AIR,
        false,
    );
    true
}

/// `MineshaftStairs::postProcess`
fn stairs_post_process(world: &mut GenWorld, piece: &Piece, column: &BoundingBox) -> bool {
    if piece::edges_liquid(world, piece, column) {
        return false;
    }
    generate_box_same(world, piece, column, 0, 5, 0, 2, 7, 1, AIR, false);
    generate_box_same(world, piece, column, 0, 0, 7, 2, 2, 8, AIR, false);
    for i in 0..5 {
        let y0 = 5 - i - if i < 4 { 1 } else { 0 };
        let y1 = 7 - i;
        let z = i + 2;
        generate_box_same(world, piece, column, 0, y0, z, 2, y1, z, AIR, false);
    }
    true
}

/// `MineshaftCrossing::postProcess`
fn crossing_post_process(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    crossing: &Crossing,
    data: &MineshaftData,
) -> bool {
    let _ = random;
    if piece::edges_liquid(world, piece, column) {
        return false;
    }
    let bb = piece.bounding_box;
    if crossing.is_two_way {
        generate_box_same(
            world, piece, column, bb.x0 + 1, bb.y0, bb.z0, bb.x1 - 1, bb.y0 + 2, bb.z1, AIR, false,
        );
        generate_box_same(
            world, piece, column, bb.x0, bb.y0, bb.z0 + 1, bb.x1, bb.y0 + 2, bb.z1 - 1, AIR, false,
        );
        generate_box_same(
            world, piece, column, bb.x0 + 1, bb.y1 - 2, bb.z0, bb.x1 - 1, bb.y1, bb.z1, AIR, false,
        );
        generate_box_same(
            world, piece, column, bb.x0, bb.y1 - 2, bb.z0 + 1, bb.x1, bb.y1, bb.z1 - 1, AIR, false,
        );
        generate_box_same(
            world,
            piece,
            column,
            bb.x0 + 1,
            bb.y0 + 3,
            bb.z0 + 1,
            bb.x1 - 1,
            bb.y0 + 3,
            bb.z1 - 1,
            AIR,
            false,
        );
    } else {
        generate_box_same(
            world, piece, column, bb.x0 + 1, bb.y0, bb.z0, bb.x1 - 1, bb.y1, bb.z1, AIR, false,
        );
        generate_box_same(
            world, piece, column, bb.x0, bb.y0, bb.z0 + 1, bb.x1, bb.y1, bb.z1 - 1, AIR, false,
        );
    }
    place_support_pillar(world, piece, column, bb.x0 + 1, bb.y0, bb.z0 + 1, bb.y1, data);
    place_support_pillar(world, piece, column, bb.x0 + 1, bb.y0, bb.z1 - 1, bb.y1, data);
    place_support_pillar(world, piece, column, bb.x1 - 1, bb.y0, bb.z0 + 1, bb.y1, data);
    place_support_pillar(world, piece, column, bb.x1 - 1, bb.y0, bb.z1 - 1, bb.y1, data);
    for x in bb.x0..=bb.x1 {
        for z in bb.z0..=bb.z1 {
            if is_air(world, piece, column, x, bb.y0 - 1, z)
                && get_brightness(world, piece, x, bb.y0 - 1, z) <= 7
            {
                place_block(world, piece, column, data.block, data.block_data, x, bb.y0 - 1, z);
            }
        }
    }
    true
}

/// `MineshaftCrossing::_placeSupportPillar`
#[allow(clippy::too_many_arguments)]
fn place_support_pillar(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    x: i32,
    y0: i32,
    z: i32,
    y1: i32,
    data: &MineshaftData,
) {
    if get_block(world, piece, column, x, y1 + 1, z) == 0 {
        return;
    }
    generate_box(
        world, piece, column, x, y0, z, x, y1, z, data.block, data.block_data, AIR, 0, false,
    );
}

/// `MineshaftCorridor::postProcess`
fn corridor_post_process(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    piece: &Piece,
    column: &BoundingBox,
    corridor: &Corridor,
    data: &MineshaftData,
) -> bool {
    if piece::edges_liquid(world, piece, column) {
        return false;
    }
    let z_max = 5 * corridor.corridor_length - 1;
    generate_box_same(world, piece, column, 0, 0, 0, 2, 1, z_max, AIR, false);

    // 掏空走廊上半部
    generate_maybe_box(
        world, piece, column, random, 0.8, 0, 2, 0, 2, 2, z_max, AIR, AIR, false, 0,
    );
    if corridor.has_spiders {
        generate_maybe_box(
            world, piece, column, random, 0.6, 0, 0, 0, 2, 1, z_max, WEB, AIR, false, 8,
        );
    }

    let mut spider_spawner_placed = false;
    if corridor.corridor_length > 0 {
        let mut index = 0;
        let mut z = 2;
        while index < corridor.corridor_length {
            place_support(world, piece, column, random, 0, 0, z, 2, 2, data);
            place_cob_web(world, piece, column, random, 0.1, 0, 2, z);
            place_cob_web(world, piece, column, random, 0.1, 2, 2, z - 1);
            place_cob_web(world, piece, column, random, 0.1, 0, 2, z + 1);
            place_cob_web(world, piece, column, random, 0.1, 2, 2, z + 1);
            place_cob_web(world, piece, column, random, 0.05, 0, 2, 5 * index);
            place_cob_web(world, piece, column, random, 0.05, 2, 2, 5 * index);
            place_cob_web(world, piece, column, random, 0.05, 0, 2, z + 2);
            place_cob_web(world, piece, column, random, 0.05, 2, 2, z + 2);

            if corridor.has_spiders && !spider_spawner_placed {
                let world_y = piece.get_world_y(0);
                let sz = random.next_int(3) as i32 + z - 1;
                let world_x = piece.get_world_x(1, sz);
                let world_z = piece.get_world_z(1, sz);
                let bb = piece.bounding_box;
                if world_x >= bb.x0
                    && world_x <= bb.x1
                    && world_z >= bb.z0
                    && world_z <= bb.z1
                    && world_y >= bb.y0
                    && world_y <= bb.y1
                    && get_brightness(world, piece, world_x, world_y, world_z) <= 7
                {
                    spider_spawner_placed = true;
                    piece::place_block_world(world, column, MOB_SPAWNER, 0, world_x, world_y, world_z);
                }
            }
            index += 1;
            z += 5;
        }
    }

    // 底部补地板（低矮处没有支撑时铺木板）
    for x in 0..3 {
        for z in 0..=z_max {
            let id = get_block(world, piece, column, x, -1, z);
            if id == 0 && get_brightness(world, piece, x, -1, z) <= 7 {
                place_block(world, piece, column, data.block, data.block_data, x, -1, z);
            }
        }
    }

    if corridor.has_rails {
        for z in 0..=z_max {
            let id = get_block(world, piece, column, 1, -1, z);
            if id != 0 && material::is_solid(id) {
                let chance = if get_brightness(world, piece, 1, -1, z) < 9 { 0.7 } else { 0.9 };
                maybe_generate_block(
                    world,
                    piece,
                    column,
                    random,
                    chance,
                    1,
                    0,
                    z,
                    RAIL,
                    piece.rail_data(),
                );
            }
        }
    }
    true
}

/// `MineshaftCorridor::_placeCobWeb`：只有足够暗才尝试放蜘蛛网
#[allow(clippy::too_many_arguments)]
fn place_cob_web(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    random: &mut McpeRandom,
    chance: f32,
    x: i32,
    y: i32,
    z: i32,
) {
    if get_brightness(world, piece, x, y, z) <= 7 {
        maybe_generate_block(world, piece, column, random, chance, x, y, z - 1, WEB, 0);
    }
}

/// `MineshaftCorridor::_placeSupport`
#[allow(clippy::too_many_arguments)]
fn place_support(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    random: &mut McpeRandom,
    x0: i32,
    y0: i32,
    z0: i32,
    y1: i32,
    x1: i32,
    data: &MineshaftData,
) {
    if !is_supporting_box(world, piece, x0, x1, y1, z0) {
        return;
    }
    generate_box(
        world, piece, column, x0, y0, z0, x0, y1 - 1, z0, data.fence, data.fence_data, AIR, 0, false,
    );
    generate_box(
        world, piece, column, x1, y0, z0, x1, y1 - 1, z0, data.fence, data.fence_data, AIR, 0, false,
    );
    if random.next_int(4) == 0 {
        generate_box(
            world, piece, column, x0, y1, z0, x0, y1, z0, data.block, data.block_data, AIR, 0, false,
        );
        generate_box(
            world, piece, column, x1, y1, z0, x1, y1, z0, data.block, data.block_data, AIR, 0, false,
        );
    } else {
        generate_box(
            world, piece, column, x0, y1, z0, x1, y1, z0, data.block, data.block_data, AIR, 0, false,
        );
        let tx = x0 + 1;
        maybe_generate_block(
            world, piece, column, random, 0.05, tx, y1, z0 - 1, TORCH, piece.torch_data(2),
        );
        maybe_generate_block(
            world, piece, column, random, 0.05, tx, y1, z0 + 1, TORCH, piece.torch_data(0),
        );
    }
}

// ---- 片段生成：递归 addChildren ----

/// 取出递归所需的标量，避免在 `&mut pieces` 调用期间持有借用
enum ShaftInfo {
    Room { bbox: BoundingBox, piece_type: i32 },
    Corridor { bbox: BoundingBox, orientation: i32, piece_type: i32 },
    Crossing { bbox: BoundingBox, direction: i32, is_two_way: bool, piece_type: i32 },
    Stairs { bbox: BoundingBox, orientation: i32, piece_type: i32 },
}

fn add_children_at(
    pieces: &mut Vec<Shaft>,
    index: usize,
    start_box: BoundingBox,
    data: &MineshaftData,
    random: &mut McpeRandom,
) {
    let info = match &pieces[index] {
        Shaft::Room(p) => ShaftInfo::Room {
            bbox: p.piece.bounding_box,
            piece_type: p.piece.piece_type,
        },
        Shaft::Corridor(p) => ShaftInfo::Corridor {
            bbox: p.piece.bounding_box,
            orientation: p.piece.orientation,
            piece_type: p.piece.piece_type,
        },
        Shaft::Crossing(p) => ShaftInfo::Crossing {
            bbox: p.piece.bounding_box,
            direction: p.direction,
            is_two_way: p.is_two_way,
            piece_type: p.piece.piece_type,
        },
        Shaft::Stairs(p) => ShaftInfo::Stairs {
            bbox: p.piece.bounding_box,
            orientation: p.piece.orientation,
            piece_type: p.piece.piece_type,
        },
    };
    match info {
        ShaftInfo::Room { bbox, piece_type } => {
            room_add_children(pieces, index, start_box, bbox, piece_type, data, random)
        }
        ShaftInfo::Corridor {
            bbox,
            orientation,
            piece_type,
        } => corridor_add_children(pieces, start_box, bbox, orientation, piece_type, data, random),
        ShaftInfo::Crossing {
            bbox,
            direction,
            is_two_way,
            piece_type,
        } => crossing_add_children(pieces, start_box, bbox, direction, is_two_way, piece_type, data, random),
        ShaftInfo::Stairs {
            bbox,
            orientation,
            piece_type,
        } => stairs_add_children(pieces, start_box, bbox, orientation, piece_type, data, random),
    }
}

/// `MineshaftPiece::generateAndAddPiece`：创建子片段、入列并继续递归
#[allow(clippy::too_many_arguments)]
fn generate_and_add_piece(
    start_box: BoundingBox,
    pieces: &mut Vec<Shaft>,
    data: &MineshaftData,
    random: &mut McpeRandom,
    x: i32,
    y: i32,
    z: i32,
    dir: i32,
    depth: i32,
) -> Option<BoundingBox> {
    if depth > 8 {
        return None;
    }
    if (x - start_box.x0).abs() > 80 || (z - start_box.z0).abs() > 80 {
        return None;
    }
    let shaft = create_random_shaft_piece(pieces, random, x, y, z, dir, depth + 1)?;
    let bbox = shaft.piece().bounding_box;
    pieces.push(shaft);
    let index = pieces.len() - 1;
    add_children_at(pieces, index, start_box, data, random);
    Some(bbox)
}

/// `MineshaftPiece::createRandomShaftPiece`
#[allow(clippy::too_many_arguments)]
fn create_random_shaft_piece(
    pieces: &[Shaft],
    random: &mut McpeRandom,
    x: i32,
    y: i32,
    z: i32,
    dir: i32,
    depth: i32,
) -> Option<Shaft> {
    let roll = random.next_int(100) as i32;
    if roll > 79 {
        let bbox = find_crossing(pieces, random, x, y, z, dir);
        if !bbox.valid() {
            return None;
        }
        Some(Shaft::Crossing(Crossing {
            piece: Piece {
                bounding_box: bbox,
                // 源码没有给十字片段设置 orientation，保持 255（世界坐标）
                orientation: 255,
                piece_type: depth,
            },
            direction: dir,
            is_two_way: bbox.y_span() > 3,
        }))
    } else if roll > 69 {
        let bbox = find_stairs(pieces, x, y, z, dir);
        if !bbox.valid() {
            return None;
        }
        Some(Shaft::Stairs(Stairs {
            piece: Piece {
                bounding_box: bbox,
                orientation: dir,
                piece_type: depth,
            },
        }))
    } else {
        let bbox = find_corridor_size(pieces, random, x, y, z, dir);
        if !bbox.valid() {
            return None;
        }
        let has_rails = random.next_int(3) == 0;
        let has_spiders = !has_rails && random.next_int(23) == 0 && bbox.y1 <= 49;
        let corridor_length = if (dir & !2) == 0 {
            (bbox.z1 - bbox.z0 + 1) / 5
        } else {
            (bbox.x1 - bbox.x0 + 1) / 5
        };
        Some(Shaft::Corridor(Corridor {
            piece: Piece {
                bounding_box: bbox,
                orientation: dir,
                piece_type: depth,
            },
            has_rails,
            has_spiders,
            corridor_length,
        }))
    }
}

/// `MineshaftCorridor::findCorridorSize`
fn find_corridor_size(
    pieces: &[Shaft],
    random: &mut McpeRandom,
    x: i32,
    y: i32,
    z: i32,
    orientation: i32,
) -> BoundingBox {
    let mut bbox = BoundingBox::new(x, y, z, x, y + 2, z);
    let mut count = random.next_int(3) as i32 + 2;
    while count > 0 {
        let length = count * 5;
        match orientation {
            2 => {
                bbox.x1 = x + 2;
                bbox.z0 = z - (length - 1);
            }
            0 => {
                bbox.x1 = x + 2;
                bbox.z1 = z + (length - 1);
            }
            1 => {
                bbox.x0 = x - (length - 1);
                bbox.z1 = z + 2;
            }
            3 => {
                bbox.x1 = x + (length - 1);
                bbox.z1 = z + 2;
            }
            _ => {}
        }
        if !find_collision(pieces, &bbox) {
            break;
        }
        count -= 1;
    }
    if count > 0 { bbox } else { empty_box() }
}

/// `MineshaftCrossing::findCrossing`
fn find_crossing(
    pieces: &[Shaft],
    random: &mut McpeRandom,
    x: i32,
    y: i32,
    z: i32,
    dir: i32,
) -> BoundingBox {
    let mut bbox = BoundingBox::new(x, y, z, x, y + 2, z);
    if random.next_int(4) == 0 {
        bbox.y1 += 4;
    }
    match dir {
        2 => {
            bbox.x0 = x - 1;
            bbox.x1 = x + 3;
            bbox.z0 = z - 4;
        }
        0 => {
            bbox.x0 = x - 1;
            bbox.x1 = x + 3;
            bbox.z1 = z + 4;
        }
        1 => {
            bbox.x0 = x - 4;
            bbox.z0 = z - 1;
            bbox.z1 = z + 3;
        }
        3 => {
            bbox.x1 = x + 4;
            bbox.z0 = z - 1;
            bbox.z1 = z + 3;
        }
        _ => {}
    }
    if find_collision(pieces, &bbox) {
        empty_box()
    } else {
        bbox
    }
}

/// `MineshaftStairs::findStairs`
fn find_stairs(pieces: &[Shaft], x: i32, y: i32, z: i32, direction: i32) -> BoundingBox {
    let mut bbox = BoundingBox::new(x, y - 5, z, x, y + 2, z);
    match direction {
        0 => {
            bbox.x1 = x + 2;
            bbox.z1 = z + 8;
        }
        1 => {
            bbox.x0 = x - 8;
            bbox.z1 = z + 2;
        }
        2 => {
            bbox.x1 = x + 2;
            bbox.z0 = z - 8;
        }
        3 => {
            bbox.x1 = x + 8;
            bbox.z1 = z + 2;
        }
        _ => {}
    }
    if find_collision(pieces, &bbox) {
        empty_box()
    } else {
        bbox
    }
}

/// `MineshaftRoom::addChildren`：四面随机开口
fn room_add_children(
    pieces: &mut Vec<Shaft>,
    room_index: usize,
    start_box: BoundingBox,
    bbox: BoundingBox,
    piece_type: i32,
    data: &MineshaftData,
    random: &mut McpeRandom,
) {
    if random.next_float() > data.probability {
        return;
    }
    let depth = piece_type;
    let mut y_span = bbox.y_span() - 3 - 1;
    if y_span <= 0 {
        y_span = 1;
    }
    let x_span = bbox.x_span();
    let z_span = bbox.z_span();

    // 北/南两面：沿 x 轴开口
    for side in 0..2 {
        let mut cursor = 0;
        while cursor < x_span {
            cursor += random.next_int(x_span as u32) as i32;
            if cursor + 3 > x_span {
                break;
            }
            let x = bbox.x0 + cursor;
            let y = bbox.y0 + random.next_int(y_span as u32) as i32 + 1;
            let (z, dir) = if side == 0 { (bbox.z0 - 1, 2) } else { (bbox.z1 + 1, 0) };
            if let Some(child) = generate_and_add_piece(start_box, pieces, data, random, x, y, z, dir, depth)
                && let Shaft::Room(room) = &mut pieces[room_index]
            {
                let entrance = if side == 0 {
                    BoundingBox::new(child.x0, child.y0, bbox.z0, child.x1, child.y1, bbox.z0 + 1)
                } else {
                    BoundingBox::new(child.x0, child.y0, bbox.z1 - 1, child.x1, child.y1, bbox.z1)
                };
                room.entrances.push(entrance);
            }
            cursor += 4;
        }
    }
    // 西/东两面：沿 z 轴开口
    for side in 0..2 {
        let mut cursor = 0;
        while cursor < z_span {
            cursor += random.next_int(z_span as u32) as i32;
            if cursor + 3 > z_span {
                break;
            }
            let z = bbox.z0 + cursor;
            let y = bbox.y0 + random.next_int(y_span as u32) as i32 + 1;
            let (x, dir) = if side == 0 { (bbox.x0 - 1, 1) } else { (bbox.x1 + 1, 3) };
            if let Some(child) = generate_and_add_piece(start_box, pieces, data, random, x, y, z, dir, depth)
                && let Shaft::Room(room) = &mut pieces[room_index]
            {
                let entrance = if side == 0 {
                    BoundingBox::new(bbox.x0, child.y0, child.z0, bbox.x0 + 1, child.y1, child.z1)
                } else {
                    BoundingBox::new(bbox.x1 - 1, child.y0, child.z0, bbox.x1, child.y1, child.z1)
                };
                room.entrances.push(entrance);
            }
            cursor += 4;
        }
    }
}

/// `MineshaftCorridor::addChildren`
fn corridor_add_children(
    pieces: &mut Vec<Shaft>,
    start_box: BoundingBox,
    bbox: BoundingBox,
    orientation: i32,
    piece_type: i32,
    data: &MineshaftData,
    random: &mut McpeRandom,
) {
    let depth = piece_type;
    let r = random.next_int(4) as i32;
    match orientation {
        2 => {
            if r <= 1 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x0, y, bbox.z0 - 1, orientation, depth);
            } else if r == 2 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, y, bbox.z0, 1, depth);
            } else {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, y, bbox.z0, 3, depth);
            }
        }
        0 => {
            if r <= 1 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x0, y, bbox.z1 + 1, orientation, depth);
            } else if r == 2 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, y, bbox.z1 - 3, 1, depth);
            } else {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, y, bbox.z1 - 3, 3, depth);
            }
        }
        1 => {
            if r <= 1 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, y, bbox.z0, orientation, depth);
            } else if r == 2 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x0, y, bbox.z0 - 1, 2, depth);
            } else {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x0, y, bbox.z1 + 1, 0, depth);
            }
        }
        3 => {
            if r <= 1 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, y, bbox.z0, orientation, depth);
            } else if r == 2 {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x1 - 3, y, bbox.z0 - 1, 2, depth);
            } else {
                let y = bbox.y0 - 1 + random.next_int(3) as i32;
                generate_and_add_piece(start_box, pieces, data, random, bbox.x1 - 3, y, bbox.z1 + 1, 0, depth);
            }
        }
        _ => {}
    }

    if depth <= 7 {
        if orientation == 0 || orientation == 2 {
            let mut z = bbox.z0 + 3;
            while z + 3 <= bbox.z1 {
                let rr = random.next_int(5) as i32;
                if rr == 0 {
                    generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, bbox.y0, z, 1, depth + 1);
                } else if rr == 1 {
                    generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, bbox.y0, z, 3, depth + 1);
                }
                z += 5;
            }
        } else {
            let mut x = bbox.x0 + 3;
            while x + 3 <= bbox.x1 {
                let rr = random.next_int(5) as i32;
                if rr == 0 {
                    generate_and_add_piece(start_box, pieces, data, random, x, bbox.y0, bbox.z0 - 1, 2, depth + 1);
                } else if rr == 1 {
                    generate_and_add_piece(start_box, pieces, data, random, x, bbox.y0, bbox.z1 + 1, 0, depth + 1);
                }
                x += 5;
            }
        }
    }
}

/// `MineshaftCrossing::addChildren`
#[allow(clippy::too_many_arguments)]
fn crossing_add_children(
    pieces: &mut Vec<Shaft>,
    start_box: BoundingBox,
    bbox: BoundingBox,
    direction: i32,
    is_two_way: bool,
    piece_type: i32,
    data: &MineshaftData,
    random: &mut McpeRandom,
) {
    let depth = piece_type;
    match direction {
        0 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0, bbox.z1 + 1, 0, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, bbox.y0, bbox.z0 + 1, 1, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, bbox.y0, bbox.z0 + 1, 3, depth);
        }
        1 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0, bbox.z0 - 1, 2, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0, bbox.z1 + 1, 0, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, bbox.y0, bbox.z0 + 1, 1, depth);
        }
        2 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0, bbox.z0 - 1, 2, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, bbox.y0, bbox.z0 + 1, 1, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, bbox.y0, bbox.z0 + 1, 3, depth);
        }
        3 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0, bbox.z0 - 1, 2, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0, bbox.z1 + 1, 0, depth);
            generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, bbox.y0, bbox.z0 + 1, 3, depth);
        }
        _ => {}
    }
    if is_two_way {
        if random.next_boolean() {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0 + 4, bbox.z0 - 1, 2, depth);
        }
        if random.next_boolean() {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, bbox.y0 + 4, bbox.z0 + 1, 1, depth);
        }
        if random.next_boolean() {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, bbox.y0 + 4, bbox.z0 + 1, 3, depth);
        }
        if random.next_boolean() {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 + 1, bbox.y0 + 4, bbox.z1 + 1, 0, depth);
        }
    }
}

/// `MineshaftStairs::addChildren`
fn stairs_add_children(
    pieces: &mut Vec<Shaft>,
    start_box: BoundingBox,
    bbox: BoundingBox,
    orientation: i32,
    piece_type: i32,
    data: &MineshaftData,
    random: &mut McpeRandom,
) {
    let depth = piece_type;
    match orientation {
        0 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0, bbox.y0, bbox.z1 + 1, 0, depth);
        }
        1 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0 - 1, bbox.y0, bbox.z0, 1, depth);
        }
        2 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x0, bbox.y0, bbox.z0 - 1, 2, depth);
        }
        3 => {
            generate_and_add_piece(start_box, pieces, data, random, bbox.x1 + 1, bbox.y0, bbox.z0, 3, depth);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::STONE;

    /// (cx,cz) 周围 5×5 个实心石头区块（y=0..80）
    fn stone_world(cx: i32, cz: i32) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for dx in -2..=2 {
            for dz in -2..=2 {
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

    fn bboxes(start: &Start) -> Vec<BoundingBox> {
        start.pieces.iter().map(|p| p.piece().bounding_box).collect()
    }

    // 同一种子生成的起点必须完全一致，并且包含房间以外的子片段
    #[test]
    fn start_generation_is_deterministic() {
        let data = MineshaftData::new(false);
        let a = create_start(&data, false, &mut McpeRandom::new(7), 100, 100);
        let b = create_start(&data, false, &mut McpeRandom::new(7), 100, 100);
        assert_eq!(bboxes(&a), bboxes(&b));
        assert!(a.pieces.len() > 1, "只生成了房间，没有子片段");
    }

    // world1 存档回归：seed 1337 的起点 (23,6) 必须生成与存档一致的片段布局
    #[test]
    fn seed_1337_start_layout_matches_world1() {
        let seed = 1337u32;
        let mut random = McpeRandom::new(seed);
        let x_scale = random.next_int31() / 2 * 2 + 1;
        let z_scale = random.next_int31() / 2 * 2 + 1;
        let position_seed = 23u32
            .wrapping_mul(x_scale as u32)
            .wrapping_add(6u32.wrapping_mul(z_scale as u32))
            ^ seed;
        random.set_seed(position_seed);
        random.genrand_int32();
        assert!(is_feature_chunk(&mut random, 23, 6), "候选判定变了");
        let start = create_start(&MineshaftData::new(false), false, &mut random, 23, 6);
        assert_eq!(start.pieces.len(), 132);
        assert_eq!(
            start.bounding_box,
            BoundingBox::new(281, 22, 8, 418, 45, 180),
            "矿井片段外框与存档不一致"
        );
    }

    // 房间的地板铺泥土、上层掏空
    #[test]
    fn room_carves_air_and_dirt_floor() {
        let data = MineshaftData::new(false);
        let start = create_start(&data, false, &mut McpeRandom::new(7), 100, 100);
        let room = start.pieces[0].piece().bounding_box;
        let mut chunks = stone_world(100, 100);
        let mut cache = HashMap::new();
        cache.insert((100, 100), Some(start));
        {
            let mut world = GenWorld::new(&mut chunks);
            post_process(&mut world, &mut McpeRandom::new(9), 100, 100, &cache);
        }

        let chunk = &chunks[&(100, 100)];
        // 取房间中心列，避开四边的入口
        let x = (room.x0 + room.x1) / 2;
        let z = (room.z0 + room.z1) / 2;
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        assert_eq!(chunk.block(lx, room.y0 as usize, lz), DIRT, "地板没铺泥土");
        assert_eq!(chunk.block(lx, (room.y0 + 1) as usize, lz), AIR, "房间没掏空");
    }

    // 台地地表矿井整体抬到 y≈68，并使用金合欢材质
    #[test]
    fn surface_start_rises_to_y68() {
        let data = MineshaftData::new(true);
        assert_eq!((data.block_data, data.fence_data), (5, 5));
        let start = create_start(&data, true, &mut McpeRandom::new(3), 40, 40);
        assert!(start.bounding_box.y1 >= 68, "地表矿井没抬到海平面上方");
        assert!(start.bounding_box.y0 <= 68 && start.bounding_box.y1 <= 78);
    }

    // 已有片段挡住走廊时，返回无效范围
    #[test]
    fn corridor_gives_up_when_box_collides() {
        let blocker = Shaft::Stairs(Stairs {
            piece: Piece {
                bounding_box: BoundingBox::new(0, 60, 0, 10, 70, 10),
                orientation: 255,
                piece_type: 0,
            },
        });
        let pieces = vec![blocker];
        let bbox = find_corridor_size(&pieces, &mut McpeRandom::new(1), 5, 60, 5, 0);
        assert!(!bbox.valid());
    }

    // 原点附近的候选判定恒为 false（max(|x|,|z|) 为 0）
    #[test]
    fn origin_never_starts_a_mineshaft() {
        assert!(!is_feature_chunk(&mut McpeRandom::new(1), 0, 0));
    }
}
