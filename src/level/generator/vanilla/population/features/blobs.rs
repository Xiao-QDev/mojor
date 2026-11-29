//! 小型团块特征：`SandFeature`（沙/砂砾）与 `ClayFeature`（黏土）。
//!
//! 对应真源码 `world/level/levelgen/feature/SandFeature.cpp`、
//! `ClayFeature.cpp`。两者都要求放置点在水里，然后在一个圆柱/球范围内
//! 把泥土/草替换成本方块；随机数只在通过水域检查后才消耗
//! （`nextInt(radius - 2) + 2`）。

use crate::level::generator::blocks::{CLAY, DIRT, GRASS, STONE};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::material;
use crate::level::generator::world::GenWorld;

/// `SandFeature`：沙或砂砾团块，`radius` 是构造参数（沙 7、砂砾 6）
pub struct SandFeature {
    block: u8,
    radius: i32,
}

impl SandFeature {
    pub fn new(block: u8, radius: i32) -> Self {
        Self { block, radius }
    }

    pub fn place(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
    ) -> bool {
        if !material::is_water(world.block(pos.0, pos.1, pos.2)) {
            return false;
        }
        let r = random.next_int((self.radius - 2) as u32) as i32 + 2;
        let yr = 2;
        for x in (pos.0 - r)..=(pos.0 + r) {
            for z in (pos.2 - r)..=(pos.2 + r) {
                let xd = x - pos.0;
                let zd = z - pos.2;
                if xd * xd + zd * zd > r * r {
                    continue;
                }
                for y in (pos.1 - yr)..=(pos.1 + yr) {
                    let id = world.block(x, y, z);
                    if id == DIRT || id == GRASS {
                        world.set_block(x, y, z, self.block);
                        world.set_meta(x, y, z, 0);
                    }
                }
            }
        }
        true
    }
}

/// `ClayFeature`：黏土团块，`count` 是构造参数（原版 4）
pub struct ClayFeature {
    count: i32,
}

impl ClayFeature {
    pub fn new(count: i32) -> Self {
        Self { count }
    }

    pub fn place(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
    ) -> bool {
        let id = world.block(pos.0, pos.1, pos.2);
        if !material::is_water(id) && id != CLAY {
            return false;
        }
        let r = random.next_int((self.count - 2) as u32) as i32 + 2;
        let yr = 1;
        for x in (pos.0 - r)..=(pos.0 + r) {
            for z in (pos.2 - r)..=(pos.2 + r) {
                let xd = x - pos.0;
                let zd = z - pos.2;
                if xd * xd + zd * zd > r * r {
                    continue;
                }
                for y in (pos.1 - yr)..=(pos.1 + yr) {
                    if world.block(x, y, z) == DIRT {
                        world.set_block(x, y, z, CLAY);
                        world.set_meta(x, y, z, 0);
                    }
                }
            }
        }
        true
    }
}

/// `BlockBlobFeature`：苔石团块（`TaigaBiome` 的 `blockBlobFeature`，radius=0）
pub fn place_block_blob(
    world: &mut GenWorld,
    pos: (i32, i32, i32),
    random: &mut McpeRandom,
    block: u8,
    radius: i32,
) -> bool {
    let (mut x, mut y, mut z) = pos;
    while y > 3 {
        if !world.is_empty_block(x, y - 1, z) {
            let id = world.block(x, y - 1, z);
            if id == GRASS || id == DIRT || id == STONE {
                break;
            }
        }
        y -= 1;
    }
    if y <= 3 {
        return false;
    }
    for _ in 0..3 {
        let rx = radius + random.next_int(2) as i32;
        let ry = radius + random.next_int(2) as i32;
        let rz = radius + random.next_int(2) as i32;
        let r = 0.5f32 + (rx + ry + rz) as f32 * 0.333;
        for bx in (x - rx)..=(x + rx) {
            for by in (y - ry)..=(y + ry) {
                for bz in (z - rz)..=(z + rz) {
                    let dx = (bx - x) as f32;
                    let dy = (by - y) as f32;
                    let dz = (bz - z) as f32;
                    if dx * dx + dy * dy + dz * dz <= r * r {
                        world.set_block(bx, by, bz, block);
                        world.set_meta(bx, by, bz, 0);
                    }
                }
            }
        }
        let offset_x = -(radius + 1) + random.next_int((2 + radius * 2) as u32) as i32;
        let offset_y = random.next_int(2) as i32;
        let offset_z = -(radius + 1) + random.next_int((2 + radius * 2) as u32) as i32;
        x += offset_x;
        y -= offset_y;
        z += offset_z;
    }
    true
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::{SAND, STILL_WATER};

    /// 3×3 区块：y<59 泥土、y=59 放 `top`、y=60..62 水、上面空气
    fn lagoon_world(top: u8) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..59 {
                            chunk.set_block(x, y, z, DIRT);
                        }
                        chunk.set_block(x, 59, z, top);
                        for y in 60..63 {
                            chunk.set_block(x, y, z, STILL_WATER);
                        }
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
    fn sand_needs_water_and_replaces_dirt() {
        let mut chunks = lagoon_world(GRASS);
        {
            let mut world = GenWorld::new(&mut chunks);
            // 水面 y=60 是水，满足条件
            let mut random = McpeRandom::new(5);
            let sand = SandFeature::new(SAND, 7);
            assert!(sand.place(&mut world, (8, 60, 8), &mut random));
        }
        let sand = count(&chunks, SAND);
        assert!(sand > 0, "没有替换出沙子");
        assert!(count(&chunks, GRASS) < 16 * 16 * 9, "草被沙子替换");

        // 不在水里 -> 失败且写入为零
        let mut chunks = lagoon_world(GRASS);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(5);
            let sand = SandFeature::new(SAND, 7);
            assert!(!sand.place(&mut world, (8, 70, 8), &mut random));
        }
        assert_eq!(count(&chunks, SAND), 0);
    }

    #[test]
    fn clay_needs_water_and_replaces_dirt() {
        // 湖底是泥土（不是草）时黏土才会生成
        let mut chunks = lagoon_world(DIRT);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(9);
            let clay = ClayFeature::new(4);
            assert!(clay.place(&mut world, (8, 60, 8), &mut random));
        }
        assert!(count(&chunks, CLAY) > 0, "没有替换出黏土");
        assert_eq!(count(&chunks, GRASS), 0, "黏土只换泥土");
    }
}
