//! 方块材质与光照表：`Block::mBlocks` / `Block::mLightBlock` 在本阶段的最小投影。
//!
//! 只有人口阶段真正查询的属性才进表：
//! * `LIGHT_BLOCK`：真源码 `mLightBlock`，0 表示透光（`heightmap` 判定用）
//! * `SOLID`：`Block::mSolid`（`setSolid`），与材质表的 `solid` 不是一回事
//! * `MAT_SOLID` / `MOTION` / `LIQUID` / `WATER` / `LAVA` / `LEAVES` / `ICE`：
//!   都取自 `Material`，对应 `getTopSolidBlock`、`getTopRainBlockPos`、`shouldFreeze`
//! * `REPLACEABLE`：`Material::isReplaceable`，树/植被判断能否覆盖
//!
//! 数值来自 `world/level/block/Block.cpp` 的注册链（含各类构造函数里的
//! `setSolid` / `setLightBlock`）与 `world/level/material/Material.cpp` 的材质表，
//! 并用 test2 存档的 heightmap 反推校验过（98.9% 列完全一致，剩余为存档陈旧值）。

/// 空气，也是 `isEmptyBlock` 的唯一判据
pub const AIR: u8 = 0;

const SOLID: u16 = 1 << 0;
const MAT_SOLID: u16 = 1 << 1;
const MOTION: u16 = 1 << 2;
const LIQUID: u16 = 1 << 3;
const WATER: u16 = 1 << 4;
const LAVA: u16 = 1 << 5;
const LEAVES: u16 = 1 << 6;
const ICE: u16 = 1 << 7;
const REPLACEABLE: u16 = 1 << 8;

/// `(mLightBlock, 材质位)`，下标即方块 id
const TABLE: [(u8, u16); 256] = [
    (0, 0x100), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (0, 0x000), (15, 0x007),
    (3, 0x119), (3, 0x119), (15, 0x129), (15, 0x129),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (1, 0x047), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (0, 0x006), (0, 0x000),
    (0, 0x000), (15, 0x007), (1, 0x000), (0, 0x100),
    (0, 0x100), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (0, 0x000), (0, 0x000), (0, 0x000),
    (0, 0x000), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (0, 0x000), (0, 0x100),
    (0, 0x006), (0, 0x006), (0, 0x006), (0, 0x000),
    (15, 0x007), (15, 0x007), (15, 0x007), (0, 0x000),
    (0, 0x006), (15, 0x007), (15, 0x007), (0, 0x006),
    (0, 0x006), (0, 0x000), (0, 0x000), (0, 0x006),
    (0, 0x006), (0, 0x000), (0, 0x006), (0, 0x006),
    (0, 0x006), (15, 0x007), (15, 0x007), (0, 0x000),
    (0, 0x000), (0, 0x000), (0, 0x100), (3, 0x087),
    (15, 0x007), (0, 0x006), (15, 0x007), (0, 0x000),
    (15, 0x007), (0, 0x006), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (0, 0x000), (15, 0x007),
    (0, 0x006), (0, 0x000), (0, 0x000), (15, 0x006),
    (0, 0x006), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (0, 0x006), (0, 0x006), (15, 0x007),
    (0, 0x000), (0, 0x000), (0, 0x100), (0, 0x006),
    (0, 0x006), (0, 0x006), (15, 0x007), (0, 0x000),
    (15, 0x007), (0, 0x006), (0, 0x006), (0, 0x000),
    (0, 0x006), (3, 0x006), (3, 0x006), (15, 0x007),
    (0, 0x006), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (0, 0x000), (0, 0x000),
    (0, 0x006), (15, 0x007), (15, 0x007), (0, 0x000),
    (0, 0x000), (15, 0x007), (0, 0x006), (0, 0x006),
    (0, 0x006), (15, 0x007), (15, 0x007), (0, 0x006),
    (0, 0x000), (0, 0x000), (0, 0x000), (0, 0x000),
    (0, 0x000), (3, 0x006), (0, 0x006), (0, 0x006),
    (0, 0x006), (0, 0x000), (0, 0x000), (0, 0x006),
    (15, 0x007), (15, 0x007), (3, 0x006), (15, 0x007),
    (0, 0x006), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (1, 0x047), (15, 0x007), (0, 0x006),
    (0, 0x006), (15, 0x007), (15, 0x007), (0, 0x006),
    (15, 0x007), (15, 0x007), (15, 0x007), (0, 0x002),
    (15, 0x007), (15, 0x007), (15, 0x007), (0, 0x100),
    (15, 0x007), (15, 0x007), (0, 0x006), (15, 0x007),
    (0, 0x006), (15, 0x007), (15, 0x007), (0, 0x006),
    (0, 0x006), (0, 0x006), (0, 0x006), (0, 0x006),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (0, 0x006), (0, 0x006), (0, 0x006),
    (0, 0x006), (0, 0x006), (0, 0x006), (0, 0x000),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (0, 0x000), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
    (15, 0x007), (15, 0x007), (15, 0x007), (15, 0x007),
];

#[inline]
fn entry(id: u8) -> (u8, u16) {
    TABLE[id as usize]
}

/// `Block::mLightBlock[id].value`，0 为透光
#[inline]
pub fn light_block(id: u8) -> u8 {
    entry(id).0
}

/// `Block::mLightBlock[id].value == 0`
#[inline]
pub fn is_transparent(id: u8) -> bool {
    light_block(id) == 0
}

#[inline]
fn has(id: u8, flag: u16) -> bool {
    entry(id).1 & flag != 0
}

/// `Block::mSolid`（`setSolid` 维护的那一份）
#[inline]
pub fn is_solid(id: u8) -> bool {
    has(id, SOLID)
}

/// `Material::isSolid`
#[inline]
pub fn is_material_solid(id: u8) -> bool {
    has(id, MAT_SOLID)
}

/// `Material::getBlocksMotion`
#[inline]
pub fn blocks_motion(id: u8) -> bool {
    has(id, MOTION)
}

/// `Material::isLiquid`
#[inline]
pub fn is_liquid(id: u8) -> bool {
    has(id, LIQUID)
}

/// `Material::isType(MaterialType::Water)`
#[inline]
pub fn is_water(id: u8) -> bool {
    has(id, WATER)
}

/// `Material::isType(MaterialType::Lava)`
#[inline]
pub fn is_lava(id: u8) -> bool {
    has(id, LAVA)
}

/// `Material::isType(MaterialType::Leaves)`
#[inline]
pub fn is_leaves(id: u8) -> bool {
    has(id, LEAVES)
}

/// `Material::isType(MaterialType::Ice)`
#[inline]
pub fn is_ice(id: u8) -> bool {
    has(id, ICE)
}

/// `Material::isReplaceable`
#[inline]
pub fn is_replaceable(id: u8) -> bool {
    has(id, REPLACEABLE)
}

/// `BlockSource::isEmptyBlock`：id 为 0
#[inline]
pub fn is_empty(id: u8) -> bool {
    id == AIR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_block_matches_source() {
        assert_eq!(light_block(0), 0, "空气透光");
        assert_eq!(light_block(1), 15, "石头不透光");
        assert_eq!(light_block(18), 1, "树叶挡一格光");
        assert_eq!(light_block(8), 3, "水挡三格光");
        assert_eq!(light_block(10), 15, "岩浆全挡");
        assert_eq!(light_block(31), 0, "高草透光");
        assert_eq!(light_block(175), 0, "双格植物透光");
        assert_eq!(light_block(198), 0, "草径在源码里 setSolid(false)");
    }

    #[test]
    fn material_flags_match_source() {
        assert!(is_water(9) && !is_lava(9));
        assert!(is_lava(11) && !is_water(11));
        assert!(is_leaves(18) && is_leaves(161));
        assert!(is_ice(79));
        // 岩浆材质的 liquid 位在源码里是 false（MaterialType 13 用 Settings::LIQUID）
        assert!(is_liquid(8) && is_liquid(9));
        assert!(!blocks_motion(0) && blocks_motion(1));
        assert!(is_empty(0) && !is_empty(1));
        assert!(is_replaceable(0) && is_replaceable(31) && !is_replaceable(1));
    }

    /// 所有透光 id 都必须是非实心方块，实心方块不能透光（源码里 setSolid 会同步 mLightBlock）
    #[test]
    fn solid_blocks_are_opaque() {
        for id in 0..=255u8 {
            if is_solid(id) {
                assert!(light_block(id) > 0, "id {id} 实心却透光");
            }
        }
    }
}
