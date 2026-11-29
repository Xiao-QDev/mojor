// 0.14 的方块 id 与 solid/transparent 判定 对齐 Nukkit 的 Block 静态表
pub const AIR: u8 = 0;
pub const STONE: u8 = 1;
pub const GRASS: u8 = 2;
pub const DIRT: u8 = 3;
pub const COBBLESTONE: u8 = 4;
pub const SAPLING: u8 = 6;
pub const BEDROCK: u8 = 7;
pub const WATER: u8 = 8;
pub const STILL_WATER: u8 = 9;
pub const LAVA: u8 = 10;
pub const STILL_LAVA: u8 = 11;
pub const SAND: u8 = 12;
pub const GRAVEL: u8 = 13;
pub const GOLD_ORE: u8 = 14;
pub const IRON_ORE: u8 = 15;
pub const COAL_ORE: u8 = 16;
pub const LOG: u8 = 17;
pub const LEAVES: u8 = 18;
pub const LAPIS_ORE: u8 = 21;
pub const SANDSTONE: u8 = 24;
pub const TALL_GRASS: u8 = 31;
pub const DEAD_BUSH: u8 = 32;
pub const DANDELION: u8 = 37;
pub const RED_FLOWER: u8 = 38;
pub const BROWN_MUSHROOM: u8 = 39;
pub const RED_MUSHROOM: u8 = 40;
pub const FARMLAND: u8 = 60;
pub const VINE: u8 = 106;
pub const COCOA: u8 = 127;
pub const DIAMOND_ORE: u8 = 56;
pub const FURNACE: u8 = 61;
pub const BURNING_FURNACE: u8 = 62;
pub const REDSTONE_ORE: u8 = 73;
pub const SNOW_LAYER: u8 = 78;
pub const SNOW_BLOCK: u8 = 80;
pub const ICE: u8 = 79;
pub const CACTUS: u8 = 81;
pub const CLAY: u8 = 82;
pub const SUGARCANE: u8 = 83;
pub const PUMPKIN: u8 = 86;
pub const LIT_PUMPKIN: u8 = 91;
pub const BROWN_MUSHROOM_BLOCK: u8 = 99;
pub const RED_MUSHROOM_BLOCK: u8 = 100;
pub const MONSTER_EGG: u8 = 97;
pub const EMERALD_ORE: u8 = 129;
pub const MELON: u8 = 103;
pub const PACKED_ICE: u8 = 174;
pub const MOSSY_COBBLESTONE: u8 = 48;
pub const OBSIDIAN: u8 = 49;
pub const FIRE: u8 = 51;
pub const MOB_SPAWNER: u8 = 52;
pub const CHEST: u8 = 54;
pub const STONE_SLAB: u8 = 44;
pub const MYCELIUM: u8 = 110;
pub const WATER_LILY: u8 = 111;
pub const STAINED_CLAY: u8 = 159;
pub const HARDENED_CLAY: u8 = 172;
pub const RED_SANDSTONE: u8 = 179;
pub const PODZOL: u8 = 243;
pub const LEAVES2: u8 = 161;
pub const LOG2: u8 = 162;
pub const DOUBLE_PLANT: u8 = 175;

// 放置对照表用到的方块 id 与 BlockIds.php 一致
pub const BED_BLOCK: u8 = 26;
pub const SLAB: u8 = 44;
pub const TORCH: u8 = 50;
pub const REDSTONE_WIRE: u8 = 55;
pub const WHEAT_BLOCK: u8 = 59;
pub const SIGN_POST: u8 = 63;
pub const WOOD_DOOR_BLOCK: u8 = 64;
pub const WALL_SIGN: u8 = 68;
pub const IRON_DOOR_BLOCK: u8 = 71;
pub const CAKE_BLOCK: u8 = 92;
pub const PUMPKIN_STEM: u8 = 104;
pub const MELON_STEM: u8 = 105;
pub const BREWING_STAND_BLOCK: u8 = 117;
pub const CAULDRON_BLOCK: u8 = 118;
pub const FLOWER_POT_BLOCK: u8 = 140;
pub const CARROT_BLOCK: u8 = 141;
pub const POTATO_BLOCK: u8 = 142;
pub const SKULL_BLOCK: u8 = 144;
pub const WOOD_SLAB: u8 = 158;
pub const RED_SANDSTONE_SLAB: u8 = 182;
pub const SPRUCE_DOOR_BLOCK: u8 = 193;
pub const BIRCH_DOOR_BLOCK: u8 = 194;
pub const JUNGLE_DOOR_BLOCK: u8 = 195;
pub const ACACIA_DOOR_BLOCK: u8 = 196;
pub const DARK_OAK_DOOR_BLOCK: u8 = 197;
pub const BEETROOT_BLOCK: u8 = 244;

// 挖不动的方块 与 Nukkit Block::isBreakable 一致 0.14 里只有基岩
pub fn is_breakable(id: u8) -> bool {
    id != BEDROCK
}

// 双格门 上下两半是同一个 id 拆一边要连带另一边
pub fn is_door(id: u8) -> bool {
    matches!(
        id,
        WOOD_DOOR_BLOCK
            | IRON_DOOR_BLOCK
            | SPRUCE_DOOR_BLOCK
            | BIRCH_DOOR_BLOCK
            | JUNGLE_DOOR_BLOCK
            | ACACIA_DOOR_BLOCK
            | DARK_OAK_DOOR_BLOCK
    )
}

// 树干元数据 与 BlockWood 一致
pub const WOOD_OAK: u8 = 0;
pub const WOOD_SPRUCE: u8 = 1;
pub const WOOD_BIRCH: u8 = 2;
pub const WOOD_JUNGLE: u8 = 3;

// 树苗类型 与 BlockSapling 一致
pub const SAPLING_OAK: u8 = 0;
pub const SAPLING_SPRUCE: u8 = 1;
pub const SAPLING_BIRCH: u8 = 2;
pub const SAPLING_JUNGLE: u8 = 3;

// BlockFlowable 与 BlockAir 一类 这些方块不阻挡
pub fn is_solid(id: u8) -> bool {
    !matches!(
        id,
        AIR | SAPLING
            | WATER
            | STILL_WATER
            | LAVA
            | STILL_LAVA
            | TALL_GRASS
            | DEAD_BUSH
            | DANDELION
            | RED_FLOWER
            | SNOW_LAYER
            | SUGARCANE
            | WATER_LILY
            | DOUBLE_PLANT
    )
}

// BlockTransparent 的子类 阳光可以透过它们继续向下
pub fn is_transparent(id: u8) -> bool {
    matches!(
        id,
        AIR | SAPLING
            | WATER
            | STILL_WATER
            | LAVA
            | STILL_LAVA
            | LEAVES
            | TALL_GRASS
            | DEAD_BUSH
            | DANDELION
            | RED_FLOWER
            | SNOW_LAYER
            | ICE
            | CACTUS
            | SUGARCANE
            | WATER_LILY
            | LEAVES2
            | DOUBLE_PLANT
    )
}

// ObjectTree 允许覆盖的方块
pub fn is_overridable(id: u8) -> bool {
    matches!(
        id,
        AIR | SAPLING | LOG | LEAVES | SNOW_LAYER | LOG2 | LEAVES2
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stone_blocks_light_and_water_does_not() {
        assert!(is_solid(STONE));
        assert!(!is_transparent(STONE));
        assert!(!is_solid(STILL_WATER));
        assert!(is_transparent(STILL_WATER));
        assert!(!is_solid(SNOW_LAYER));
        assert!(is_transparent(SNOW_LAYER));
    }

    #[test]
    fn leaves_block_movement_but_pass_light() {
        assert!(is_solid(LEAVES));
        assert!(is_transparent(LEAVES));
    }
}
