//! `StructurePiece` 的公共部分：局部坐标换算与批量写方块助手
//! （MCPE 0.14.1 `world/level/levelgen/structure/StructurePiece.*`）。
//!
//! 约定与源码一致：`generate_box` / `place_block` 的 x/y/z 都是**片段局部坐标**，
//! 由 `orientation` 换算成世界坐标；朝向 255 表示不旋转（房间/十字）。
//! 所有写入都要落在 `column`（当前区块的 1..=512 列框）里，与项目
//! “区块装饰隔离生成”的约定一致。

use crate::level::generator::vanilla::population::material;
use crate::level::generator::world::GenWorld;

use super::bounding_box::BoundingBox;

/// 结构片段：外框 + 朝向 + 递归深度（对应 `StructurePiece` 的 3 个字段）
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub bounding_box: BoundingBox,
    pub orientation: i32,
    pub piece_type: i32,
}

impl Piece {
    pub fn new(piece_type: i32) -> Self {
        Self {
            bounding_box: BoundingBox::EMPTY,
            orientation: 255,
            piece_type,
        }
    }

    pub fn get_world_x(&self, x: i32, z: i32) -> i32 {
        match self.orientation {
            0 | 2 => self.bounding_box.x0 + x,
            1 => self.bounding_box.x1 - z,
            3 => self.bounding_box.x0 + z,
            _ => x,
        }
    }

    pub fn get_world_y(&self, y: i32) -> i32 {
        if self.orientation == 255 {
            y
        } else {
            self.bounding_box.y0 + y
        }
    }

    pub fn get_world_z(&self, x: i32, z: i32) -> i32 {
        match self.orientation {
            0 => self.bounding_box.z0 + z,
            1 | 3 => self.bounding_box.z0 + x,
            2 => self.bounding_box.z1 - z,
            _ => z,
        }
    }

    fn world_pos(&self, x: i32, y: i32, z: i32) -> (i32, i32, i32) {
        (self.get_world_x(x, z), self.get_world_y(y), self.get_world_z(x, z))
    }

    /// `getTorchData`：火把朝向随片段旋转
    pub fn torch_data(&self, data: u8) -> u8 {
        if data == 255 {
            return 5;
        }
        match self.orientation {
            2 => match data {
                2 => 3,
                0 => 4,
                1 => 1,
                3 => 2,
                _ => 5,
            },
            0 => match data {
                2 => 4,
                0 => 3,
                1 => 1,
                3 => 2,
                _ => 5,
            },
            1 => match data {
                2 => 1,
                0 => 2,
                1 => 3,
                3 => 4,
                _ => 5,
            },
            3 => match data {
                2 => 2,
                0 => 1,
                1 => 3,
                3 => 4,
                _ => 5,
            },
            _ => 5,
        }
    }

    /// `getOrientationData(Block::mRail, 0)`：南北向 0、东西向 1
    pub fn rail_data(&self) -> u8 {
        if self.orientation == 1 || self.orientation == 3 {
            1
        } else {
            0
        }
    }
}

/// 把方块写到世界；不在当前区块列框内的一律丢弃
#[allow(clippy::too_many_arguments)]
pub fn place_block(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    id: u8,
    data: u8,
    x: i32,
    y: i32,
    z: i32,
) {
    let (wx, wy, wz) = piece.world_pos(x, y, z);
    place_block_world(world, column, id, data, wx, wy, wz);
}

/// 直接用世界坐标写方块（源码里少数调用就是这样传的）
pub fn place_block_world(
    world: &mut GenWorld,
    column: &BoundingBox,
    id: u8,
    data: u8,
    wx: i32,
    wy: i32,
    wz: i32,
) {
    if !column.is_inside(wx, wy, wz) {
        return;
    }
    world.set_block(wx, wy, wz, id);
    world.set_meta(wx, wy, wz, data);
}

/// `getBlock`：片段局部坐标 → 世界坐标；列框外按空气处理
pub fn get_block(world: &GenWorld, piece: &Piece, column: &BoundingBox, x: i32, y: i32, z: i32) -> u8 {
    let (wx, wy, wz) = piece.world_pos(x, y, z);
    if column.is_inside(wx, wy, wz) {
        world.block(wx, wy, wz)
    } else {
        0
    }
}

pub fn is_air(world: &GenWorld, piece: &Piece, column: &BoundingBox, x: i32, y: i32, z: i32) -> bool {
    get_block(world, piece, column, x, y, z) == 0
}

/// `getBrightness`：源码先 `_getWorldPos(x, y+1, z)` 再对 y 加 1 取天空光
pub fn get_brightness(world: &GenWorld, piece: &Piece, x: i32, y: i32, z: i32) -> u8 {
    let (wx, wy, wz) = piece.world_pos(x, y + 1, z);
    world.sky_light(wx, wy + 1, wz)
}

/// `boxesHit`：源码 `findCollisionPiece` 用的非对称相交判定（y 轴只比一侧）
/// `findCollisionPiece` 的判定：对称包围盒相交
///
/// 反编译出的 `boxesHit` 把 z/y 条件写成了同向比较（缺少另一侧），
/// 用 world1 存档比对后确认实际行为是标准 `BoundingBox::intersects`：
/// 矿井起点 (23,6) 的片段外框只有按对称相交生成时才与存档落点一致。
pub fn boxes_hit(a: &BoundingBox, b: &BoundingBox) -> bool {
    a.intersects(b)
}

/// `findCollisionPiece`：已有片段里是否有和 `box_` 相撞的
pub fn find_collision_boxes(boxes: impl Iterator<Item = BoundingBox>, box_: &BoundingBox) -> bool {
    boxes.into_iter().any(|b| boxes_hit(box_, &b))
}

/// `edgesLiquid`：片段外框四周（含 y 上下）是否接触液体
pub fn edges_liquid(world: &GenWorld, piece: &Piece, column: &BoundingBox) -> bool {
    let bb = &piece.bounding_box;
    let min_x = (bb.x0 - 1).max(column.x0);
    let min_y = (bb.y0 - 1).max(column.y0);
    let min_z = (bb.z0 - 1).max(column.z0);
    let max_x = (bb.x1 + 1).min(column.x1);
    let max_y = (bb.y1 + 1).min(column.y1);
    let max_z = (bb.z1 + 1).min(column.z1);

    for x in min_x..=max_x {
        for z in min_z..=max_z {
            if material::is_liquid(world.block(x, min_y, z)) || material::is_liquid(world.block(x, max_y, z)) {
                return true;
            }
        }
    }
    for x in min_x..=max_x {
        for y in min_y..=max_y {
            if material::is_liquid(world.block(x, y, min_z)) || material::is_liquid(world.block(x, y, max_z)) {
                return true;
            }
        }
    }
    for z in min_z..=max_z {
        for y in min_y..=max_y {
            if material::is_liquid(world.block(min_x, y, z)) || material::is_liquid(world.block(max_x, y, z)) {
                return true;
            }
        }
    }
    false
}

/// `generateBox`：外壳用 `block`，内部用 `edge`
#[allow(clippy::too_many_arguments)]
pub fn generate_box(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    x0: i32,
    y0: i32,
    z0: i32,
    x1: i32,
    y1: i32,
    z1: i32,
    block: u8,
    block_data: u8,
    edge: u8,
    edge_data: u8,
    skip_air: bool,
) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if skip_air && get_block(world, piece, column, x, y, z) == 0 {
                    continue;
                }
                let on_edge = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                if on_edge {
                    place_block(world, piece, column, block, block_data, x, y, z);
                } else {
                    place_block(world, piece, column, edge, edge_data, x, y, z);
                }
            }
        }
    }
}

/// `generateBox` 的“外壳与内部同一种方块”重载
#[allow(clippy::too_many_arguments)]
pub fn generate_box_same(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    x0: i32,
    y0: i32,
    z0: i32,
    x1: i32,
    y1: i32,
    z1: i32,
    block: u8,
    skip_air: bool,
) {
    generate_box(world, piece, column, x0, y0, z0, x1, y1, z1, block, 0, block, 0, skip_air);
}

/// `generateMaybeBox`：逐格按概率放置，可要求“足够暗”才放
#[allow(clippy::too_many_arguments)]
pub fn generate_maybe_box(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    random: &mut crate::level::generator::vanilla::mcpe_random::McpeRandom,
    probability: f32,
    x0: i32,
    y0: i32,
    z0: i32,
    x1: i32,
    y1: i32,
    z1: i32,
    block: u8,
    edge: u8,
    skip_air: bool,
    brightness_min: u8,
) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            for z in z0..=z1 {
                if random.next_float() > probability {
                    continue;
                }
                if skip_air && get_block(world, piece, column, x, y, z) == 0 {
                    continue;
                }
                if brightness_min != 0 && get_brightness(world, piece, x, y, z) >= brightness_min {
                    continue;
                }
                let on_edge = y == y0 || y == y1 || x == x0 || x == x1 || z == z0 || z == z1;
                if on_edge {
                    place_block(world, piece, column, block, 0, x, y, z);
                } else {
                    place_block(world, piece, column, edge, 0, x, y, z);
                }
            }
        }
    }
}

/// `maybeGenerateBlock`：一次随机决定是否放这一格
#[allow(clippy::too_many_arguments)]
pub fn maybe_generate_block(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    random: &mut crate::level::generator::vanilla::mcpe_random::McpeRandom,
    probability: f32,
    x: i32,
    y: i32,
    z: i32,
    id: u8,
    data: u8,
) {
    if random.next_float() < probability {
        place_block(world, piece, column, id, data, x, y, z);
    }
}

/// `generateUpperHalfSphere`：椭球上半部掏空
#[allow(clippy::too_many_arguments)]
pub fn generate_upper_half_sphere(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    x0: i32,
    y0: i32,
    z0: i32,
    x1: i32,
    y1: i32,
    z1: i32,
    block: u8,
    skip_air: bool,
) {
    let width = (x1 - x0 + 1) as f32;
    let height = (y1 - y0 + 1) as f32;
    let length = (z1 - z0 + 1) as f32;
    let center_x = x0 as f32 + width / 2.0;
    let center_z = z0 as f32 + length / 2.0;
    for y in y0..=y1 {
        let fy = (y - y0) as f32 / height;
        for x in x0..=x1 {
            let fx = (x as f32 - center_x) / (width * 0.5);
            for z in z0..=z1 {
                let fz = (z as f32 - center_z) / (length * 0.5);
                if skip_air && get_block(world, piece, column, x, y, z) == 0 {
                    continue;
                }
                if fx * fx + fy * fy + fz * fz <= 1.05 {
                    place_block(world, piece, column, block, 0, x, y, z);
                }
            }
        }
    }
}

/// `_isSupportingBox`：x0..=x1 这一条在 y+1 处是否全部非空气
pub fn is_supporting_box(world: &GenWorld, piece: &Piece, x0: i32, x1: i32, y: i32, z: i32) -> bool {
    let (ax, ay, az) = piece.world_pos(x0, y + 1, z);
    let (bx, _, bz) = piece.world_pos(x1, y + 1, z);
    let mut wx = ax;
    while wx <= bx {
        let mut wz = az;
        while wz <= bz {
            if world.block(wx, ay, wz) == 0 {
                return false;
            }
            wz += 1;
        }
        wx += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(orientation: i32) -> Piece {
        let mut piece = Piece::new(0);
        piece.bounding_box = BoundingBox::new(10, 20, 30, 12, 22, 32);
        piece.orientation = orientation;
        piece
    }

    // 碰撞判定必须是对称相交：只有 y 重叠、x/z 分离的盒子不能算相撞
    #[test]
    fn collision_check_is_symmetric_intersection() {
        let a = BoundingBox::new(0, 0, 0, 5, 5, 5);
        let east = BoundingBox::new(6, 0, 0, 10, 5, 5);
        let north = BoundingBox::new(0, 0, 6, 5, 5, 10);
        let above = BoundingBox::new(0, 6, 0, 5, 10, 5);
        let corner = BoundingBox::new(5, 0, 5, 10, 5, 10);
        for other in [&east, &north, &above] {
            assert!(!boxes_hit(&a, other), "{other:?} 不应与 a 相撞");
            assert!(!boxes_hit(other, &a), "{other:?} 反向也不应相撞");
        }
        assert!(boxes_hit(&a, &corner));
        assert!(boxes_hit(&corner, &a));
    }

    #[test]
    fn world_coords_follow_orientation() {
        let west = piece(1);
        assert_eq!(
            (west.get_world_x(0, 2), west.get_world_y(1), west.get_world_z(0, 2)),
            (10, 21, 30)
        );
        let east = piece(3);
        assert_eq!((east.get_world_x(0, 2), east.get_world_z(0, 2)), (12, 30));
        let north = piece(2);
        assert_eq!((north.get_world_x(0, 2), north.get_world_z(0, 2)), (10, 30));
        let flat = piece(255);
        assert_eq!(
            (flat.get_world_x(0, 2), flat.get_world_y(1), flat.get_world_z(0, 2)),
            (0, 1, 2)
        );
    }

    #[test]
    fn torch_and_rail_data_rotate_with_orientation() {
        assert_eq!(piece(0).torch_data(0), 3);
        assert_eq!(piece(2).torch_data(0), 4);
        assert_eq!(piece(1).torch_data(0), 2);
        assert_eq!(piece(3).torch_data(0), 1);
        assert_eq!(piece(0).rail_data(), 0);
        assert_eq!(piece(2).rail_data(), 0);
        assert_eq!(piece(1).rail_data(), 1);
        assert_eq!(piece(3).rail_data(), 1);
    }
}

// ---- 朝向相关的 data 映射（getOrientationData）----

/// `getOrientationData` 按方块类别分派
#[derive(Clone, Copy)]
pub enum OrientedBlock {
    Rail,
    Door,
    /// StairBlock（源码按 `getBlockShape() == 10` 命中）
    Stairs,
    Ladder,
    Button,
    Chest,
    Torch,
}

/// `Direction::DIRECTION_FACING`
const DIRECTION_FACING: [u8; 4] = [3, 4, 2, 5];
/// `Direction::DIRECTION_OPPOSITE`
const DIRECTION_OPPOSITE: [usize; 4] = [2, 3, 0, 1];
/// 铁轨水平方向常量（`BaseRailBlock::DIR_FLAT_*`）
const RAIL_FLAT_Z: u8 = 0;
const RAIL_FLAT_X: u8 = 1;

impl Piece {
    /// `StructurePiece::getOrientationData`：把局部朝向 data 换成世界朝向
    pub fn orientation_data(&self, kind: OrientedBlock, data: u8) -> u8 {
        match kind {
            OrientedBlock::Rail => {
                if self.orientation == 1 || self.orientation == 3 {
                    if data == RAIL_FLAT_X { RAIL_FLAT_Z } else { RAIL_FLAT_X }
                } else {
                    data
                }
            }
            OrientedBlock::Door => {
                if self.orientation == 0 {
                    match data {
                        0 => 2,
                        2 => 0,
                        _ => data,
                    }
                } else if self.orientation == 1 {
                    data.wrapping_add(1) & 3
                } else if self.orientation == 3 {
                    data.wrapping_add(3) & 3
                } else {
                    data
                }
            }
            OrientedBlock::Stairs => match self.orientation {
                0 => match data {
                    2 => 3,
                    3 => 2,
                    _ => data,
                },
                1 => match data {
                    0 => 2,
                    1 => 3,
                    2 => 0,
                    3 => 1,
                    _ => data,
                },
                3 => match data {
                    0 => 2,
                    1 => 3,
                    2 => 1,
                    3 => 0,
                    _ => data,
                },
                _ => data,
            },
            OrientedBlock::Ladder => match self.orientation {
                0 => match data {
                    2 => 3,
                    3 => 2,
                    _ => data,
                },
                1 => match data {
                    2 => 4,
                    3 => 5,
                    4 => 2,
                    5 => 3,
                    _ => data,
                },
                3 => match data {
                    2 => 5,
                    3 => 4,
                    4 => 2,
                    5 => 3,
                    _ => data,
                },
                _ => data,
            },
            OrientedBlock::Button => match self.orientation {
                0 => match data {
                    3 => 4,
                    4 => 3,
                    _ => data,
                },
                1 => match data {
                    3 => 1,
                    4 => 2,
                    2 => 3,
                    1 => 4,
                    _ => data,
                },
                3 => match data {
                    3 => 2,
                    4 => 1,
                    2 => 3,
                    1 => 4,
                    _ => data,
                },
                _ => data,
            },
            OrientedBlock::Chest => {
                if self.orientation == 2 {
                    return DIRECTION_FACING[data as usize & 3];
                }
                if self.orientation == 0 {
                    if data & 0xfd == 0 {
                        return DIRECTION_FACING[DIRECTION_OPPOSITE[data as usize & 3]];
                    }
                    return DIRECTION_FACING[data as usize & 3];
                }
                if self.orientation == 1 {
                    return match data {
                        2 => 4,
                        0 => 5,
                        1 => 2,
                        _ => data,
                    };
                }
                if self.orientation == 3 {
                    return match data {
                        2 => 5,
                        0 => 4,
                        1 => 2,
                        _ => data,
                    };
                }
                data
            }
            OrientedBlock::Torch => self.torch_data(data),
        }
    }
}

/// 把方块写到世界（村庄的 fillColumnDown / generateAirColumnUp 用世界坐标直接写）
pub fn set_block_world(world: &mut GenWorld, id: u8, data: u8, wx: i32, wy: i32, wz: i32) {
    world.set_block(wx, wy, wz, id);
    world.set_meta(wx, wy, wz, data);
}

/// `StructurePiece::createDoor`：按门朝向放置上下两格木门
///
/// 源码在放置前检查左右相邻的实心情况决定上半格的 8/9 数据；
/// 只有下半格要求落在当前区块列框内，上半格直接写。
pub fn create_door(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, x: i32, y: i32, z: i32, face: u8) {
    let (wx, wy, wz) = piece.world_pos(x, y, z);
    if !column.is_inside(wx, wy, wz) {
        return;
    }
    let (mut dx, mut dz) = (0, 0);
    match face {
        0 => dz = 1,
        1 => dx = -1,
        2 => dz = -1,
        3 => dx = 1,
        _ => {}
    }
    let left_lower = is_solid_blocking(world, wx - dx, wy, wz - dz);
    let left_upper = is_solid_blocking(world, wx - dx, wy + 1, wz - dz);
    let right_lower = is_solid_blocking(world, wx + dx, wy, wz + dz);
    let right_upper = is_solid_blocking(world, wx + dx, wy + 1, wz + dz);
    let door_id = crate::level::generator::blocks::WOOD_DOOR_BLOCK;
    let door_left = world.block(wx - dx, wy, wz - dz) == door_id
        || world.block(wx - dx, wy + 1, wz - dz) == door_id;
    let door_right = world.block(wx + dx, wy, wz + dz) == door_id
        || world.block(wx + dx, wy + 1, wz + dz) == door_id;
    let flip = (door_left && !door_right)
        || (left_lower as i32 + left_upper as i32) < (right_lower as i32 + right_upper as i32);

    set_block_world(world, door_id, face, wx, wy, wz);
    let upper = if flip { 9 } else { 8 };
    set_block_world(world, door_id, upper, wx, wy + 1, wz);
}

fn is_solid_blocking(world: &GenWorld, x: i32, y: i32, z: i32) -> bool {
    material::is_material_solid(world.block(x, y, z))
}

/// `StructurePiece::fillColumnDown`：从 y 往下把空气/液体填成方块
///
/// 只检查起始格是否在当前区块列框内，后续向下写不重复检查（与源码一致）。
#[allow(clippy::too_many_arguments)]
pub fn fill_column_down(
    world: &mut GenWorld,
    piece: &Piece,
    column: &BoundingBox,
    id: u8,
    data: u8,
    x: i32,
    y: i32,
    z: i32,
) {
    let (wx, mut wy, wz) = piece.world_pos(x, y, z);
    if !column.is_inside(wx, wy, wz) {
        return;
    }
    let mut current = world.block(wx, wy, wz);
    while wy > 1 && (current == 0 || material::is_liquid(current)) {
        set_block_world(world, id, data, wx, wy, wz);
        wy -= 1;
        current = world.block(wx, wy, wz);
    }
    if current == crate::level::generator::blocks::GRASS {
        set_block_world(world, crate::level::generator::blocks::DIRT, 0, wx, wy, wz);
    }
}

/// `StructurePiece::generateAirColumnUp`：向上掏空到露天
pub fn generate_air_column_up(world: &mut GenWorld, piece: &Piece, column: &BoundingBox, x: i32, y: i32, z: i32) {
    let (wx, mut wy, wz) = piece.world_pos(x, y, z);
    if !column.is_inside(wx, wy, wz) {
        return;
    }
    while wy < 127 && world.block(wx, wy, wz) != 0 {
        set_block_world(world, 0, 0, wx, wy, wz);
        wy += 1;
    }
}
