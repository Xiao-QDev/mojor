//! `OreFeature`（`world/level/levelgen/feature/OreFeature.cpp`）。
//!
//! 矿脉是一条从 `from` 到 `to` 的椭球串：每步随机半径 `r`，半径随
//! `sin(i*PI/size)` 收放，只在石头/下界岩里替换（`_isDiggable`），
//! 写入带 data（石头变种 1/3/5 用）。

use crate::level::generator::blocks::STONE;
use crate::level::generator::vanilla::mcpe_math;
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::world::GenWorld;

/// 下界岩：`_isDiggable` 放行的第二种方块（主世界生成不会遇到）
pub const NETHERRACK: u8 = 87;

/// 一条矿脉的参数
pub struct OreFeature {
    block: u8,
    data: u8,
    size: i32,
}

impl OreFeature {
    pub fn new(block: u8, size: i32) -> Self {
        Self {
            block,
            data: 0,
            size,
        }
    }

    /// `OreFeature(block, data, size)`：石头变种（苔石/花岗岩/闪长岩）
    pub fn with_data(block: u8, data: u8, size: i32) -> Self {
        Self { block, data, size }
    }

    /// `_isDiggable`：只挖石头和下界岩
    fn is_diggable(id: u8) -> bool {
        id == STONE || id == NETHERRACK
    }

    /// `OreFeature::place`：`pos` 是矿脉起点的区块内坐标（已含 0..15 偏移）
    pub fn place(
        &self,
        world: &mut GenWorld,
        pos: (i32, i32, i32),
        random: &mut McpeRandom,
    ) -> bool {
        let angle = random.next_float() * mcpe_math::PI;
        let sx = mcpe_math::sin(angle) * self.size as f32 / 8.0;
        let sz = mcpe_math::cos(angle) * self.size as f32 / 8.0;
        let (px, py, pz) = (pos.0 as f32, pos.1 as f32, pos.2 as f32);
        // Vec3(pos) + Vec3(sx + 8, nextInt(3) - 2, sz + 8)
        let from = (
            px + (sx + 8.0),
            py + (random.next_int(3) as f32 - 2.0),
            pz + (sz + 8.0),
        );
        let to = (
            px + (8.0 - sx),
            py + (random.next_int(3) as f32 - 2.0),
            pz + (8.0 - sz),
        );

        for i in 0..self.size {
            let t = i as f32 / self.size as f32;
            let c = (
                from.0 + (to.0 - from.0) * t,
                from.1 + (to.1 - from.1) * t,
                from.2 + (to.2 - from.2) * t,
            );
            let r = random.next_float() * self.size as f32 / 16.0;
            let d = (mcpe_math::sin(i as f32 * mcpe_math::PI / self.size as f32) + 1.0) * r + 1.0;
            let h = d * 0.5;
            let inv = 2.0 / d;
            // BlockPos(Vec3) 走 floorf
            let lo = (
                mcpe_math::floor_to_i32(c.0 - h),
                mcpe_math::floor_to_i32(c.1 - h),
                mcpe_math::floor_to_i32(c.2 - h),
            );
            let hi = (
                mcpe_math::floor_to_i32(c.0 + h),
                mcpe_math::floor_to_i32(c.1 + h),
                mcpe_math::floor_to_i32(c.2 + h),
            );
            for x in lo.0..=hi.0 {
                let dx = (x as f32 + 0.5 - c.0) * inv;
                if dx * dx >= 1.0 {
                    continue;
                }
                for y in lo.1..=hi.1 {
                    let dy = (y as f32 + 0.5 - c.1) * inv;
                    if dx * dx + dy * dy >= 1.0 {
                        continue;
                    }
                    for z in lo.2..=hi.2 {
                        let dz = (z as f32 + 0.5 - c.2) * inv;
                        if dx * dx + dy * dy + dz * dz >= 1.0 {
                            continue;
                        }
                        if Self::is_diggable(world.block(x, y, z)) {
                            world.set_block(x, y, z, self.block);
                            world.set_meta(x, y, z, self.data);
                        }
                    }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::blocks::DIRT;

    fn stone_world() -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..80 {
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
    fn ore_only_replaces_stone_and_writes_data() {
        let mut chunks = stone_world();
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(7);
            // 石头变种 data=3，尺寸 33
            let ore = OreFeature::with_data(STONE, 3, 33);
            assert!(ore.place(&mut world, (8, 40, 8), &mut random));
        }
        let chunk = &chunks[&(0, 0)];
        let mut written = 0;
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..128 {
                    if chunk.block(x, y, z) == STONE && chunk.meta(x, y, z) == 3 {
                        written += 1;
                    }
                }
            }
        }
        assert!(written > 0, "矿脉没有写入任何方块");
    }

    #[test]
    fn ore_never_replaces_air_or_dirt() {
        let mut chunks = stone_world();
        // 在 y=70 放一层土，矿脉穿过时不能替换它
        for x in 0..16 {
            for z in 0..16 {
                chunks.get_mut(&(0, 0)).unwrap().set_block(x, 70, z, DIRT);
            }
        }
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(11);
            let ore = OreFeature::new(DIRT, 33);
            ore.place(&mut world, (8, 70, 8), &mut random);
        }
        let chunk = &chunks[&(0, 0)];
        for x in 0..16 {
            for z in 0..16 {
                assert_eq!(chunk.block(x, 70, z), DIRT, "土不该被矿脉替换");
            }
        }
        // 下方石头里应该已经被替换出一些土
        let mut dug = 0;
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..70 {
                    if chunk.block(x, y, z) == DIRT {
                        dug += 1;
                    }
                }
            }
        }
        assert!(dug > 0, "矿脉没有写入下方的石头");
    }
}
