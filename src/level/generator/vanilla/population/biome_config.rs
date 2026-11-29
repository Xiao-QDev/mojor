//! 每个 biome 的地表参数：`Biome` 基类字段与各子类构造函数里的覆盖。
//!
//! 来源：`world/level/biome/Biome.cpp` 的 `initBiomes`（id → 类、`HEIGHTS_*`、
//! 温度/降雨）+ 各 `*Biome.cpp` 构造函数里的 `topBlock/fillerBlock` 赋值。
//!
//! 表里只放人口阶段真正用到的字段：
//! * `top_block/top_block_data/filler_block`：`buildSurfaceAtDefault` 的铺层
//! * `temperature`：`needsLiquid` 的结冰判定（`< 0.15f`）
//! * `depth/scale`：地形密度阶段（`RandomLevelSource::getHeights`）的群系加权
//! * `surface`：`buildSurfaceAt` 的虚函数分派目标
//!
//! `depth/scale` 的变异副本按 `MutatedBiome` 构造函数的规则在 f32 上累加
//! （`depth + 0.1f`、`scale + 0.2f`），Ice 的冰刺与 Flower Forest 走各自子类规则。

use crate::level::generator::blocks::{
    DIRT, GRASS, HARDENED_CLAY, MYCELIUM, SAND, SNOW_BLOCK, STONE,
};

/// `buildSurfaceAt` 的虚函数分派目标，参数是子类构造函数里的 `type` 字段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    /// `Biome::buildSurfaceAt` → `buildSurfaceAtDefault`
    Default,
    /// `ExtremeHillsBiome`：`variant` 即成员 `type`（0/1/2）
    ExtremeHills { variant: u8 },
    /// `TaigaBiome`：`variant` 即成员 `type`（0/1/2）
    Taiga { variant: u8 },
    /// `SwampBiome`：先按草色噪声决定 y=62 的水面
    Swamp,
    /// `MesaBiome`：整段自定义铺层；`bryce` 决定柱状岩，`forest` 决定高处草皮
    Mesa { bryce: bool, forest: bool },
    /// `MutatedSavannaBiome`
    MutatedSavanna,
}

#[derive(Clone, Copy, Debug)]
pub struct BiomeConfig {
    pub top_block: u8,
    pub top_block_data: u8,
    pub filler_block: u8,
    pub temperature: f32,
    pub depth: f32,
    pub scale: f32,
    pub surface: SurfaceKind,
}

/// `HEIGHTS_DEFAULT = {0.1f, 0.2f}`，同时是 `Biome` 基类的默认值
const D_DEPTH: f32 = 0.1;
const D_SCALE: f32 = 0.2;

const fn cfg(
    top_block: u8,
    top_block_data: u8,
    filler_block: u8,
    temperature: f32,
    depth: f32,
    scale: f32,
    surface: SurfaceKind,
) -> BiomeConfig {
    BiomeConfig {
        top_block,
        top_block_data,
        filler_block,
        temperature,
        depth,
        scale,
        surface,
    }
}

/// `Biome::getBiome(id, Biome::DEFAULT)`：未注册的 id 回落到 Plains（`DEFAULT`）
pub fn get(id: u8) -> BiomeConfig {
    use SurfaceKind::*;
    match id {
        0 => cfg(GRASS, 0, DIRT, 0.5, -1.0, 0.1, Default), // Ocean（HEIGHTS_OCEAN）
        1 => cfg(GRASS, 0, DIRT, 0.5, 0.125, 0.05, Default), // Plains（PlainsBiome 构造里设 HEIGHTS_LOWLANDS）
        2 => cfg(SAND, 0, SAND, 2.0, 0.125, 0.05, Default), // Desert
        3 => cfg(GRASS, 0, DIRT, 0.2, 1.0, 0.5, ExtremeHills { variant: 0 }), // Extreme Hills
        4 => cfg(GRASS, 0, DIRT, 0.7, D_DEPTH, D_SCALE, Default), // Forest
        // Taiga 没有调 setDepthAndScale，用 Biome 基类默认值（不是 HEIGHTS_TAIGA）
        5 => cfg(GRASS, 0, DIRT, 0.25, D_DEPTH, D_SCALE, Taiga { variant: 0 }), // Taiga
        6 => cfg(GRASS, 0, DIRT, 0.8, -0.2, 0.1, Swamp), // Swampland（HEIGHTS_SWAMPLAND）
        7 => cfg(GRASS, 0, DIRT, 0.5, -0.5, 0.0, Default), // River（HEIGHTS_RIVER）
        8 => cfg(GRASS, 0, DIRT, 2.0, D_DEPTH, D_SCALE, Default), // Hell
        9 => cfg(DIRT, 0, DIRT, 0.5, D_DEPTH, D_SCALE, Default), // Sky（TheEndBiome）
        10 => cfg(GRASS, 0, DIRT, 0.0, -1.0, 0.1, Default), // FrozenOcean
        11 => cfg(GRASS, 0, DIRT, 0.0, -0.5, 0.0, Default), // FrozenRiver
        12 => cfg(GRASS, 0, DIRT, 0.0, 0.125, 0.05, Default), // Ice Plains
        13 => cfg(GRASS, 0, DIRT, 0.0, 0.45, 0.3, Default), // Ice Mountains（HEIGHTS_MOUNTAINS）
        14 => cfg(MYCELIUM, 0, DIRT, 0.9, 0.2, 0.3, Default), // MushroomIsland
        15 => cfg(MYCELIUM, 0, DIRT, 0.9, 0.0, 0.025, Default), // MushroomIslandShore（HEIGHTS_BEACH）
        16 => cfg(SAND, 0, SAND, 0.8, 0.0, 0.025, Default), // Beach
        17 => cfg(SAND, 0, SAND, 2.0, 0.45, 0.3, Default), // DesertHills
        18 => cfg(GRASS, 0, DIRT, 0.7, 0.45, 0.3, Default), // ForestHills
        19 => cfg(GRASS, 0, DIRT, 0.25, 0.45, 0.3, Taiga { variant: 0 }), // TaigaHills
        20 => cfg(GRASS, 0, DIRT, 0.2, 0.8, 0.4, ExtremeHills { variant: 1 }), // Extreme Hills Edge
        21 => cfg(GRASS, 0, DIRT, 0.95, D_DEPTH, D_SCALE, Default), // Jungle
        22 => cfg(GRASS, 0, DIRT, 0.95, 0.45, 0.3, Default), // JungleHills
        23 => cfg(GRASS, 0, DIRT, 0.95, D_DEPTH, D_SCALE, Default), // JungleEdge
        24 => cfg(GRASS, 0, DIRT, 0.5, -1.8, 0.1, Default), // Deep Ocean（HEIGHTS_DEEP_OCEAN）
        25 => cfg(STONE, 0, STONE, 0.2, 0.1, 0.8, Default), // Stone Beach（HEIGHTS_STONE_BEACH）
        26 => cfg(SAND, 0, SAND, 0.05, 0.0, 0.025, Default), // Cold Beach
        27 => cfg(GRASS, 0, DIRT, 0.6, D_DEPTH, D_SCALE, Default), // Birch Forest
        28 => cfg(GRASS, 0, DIRT, 0.6, 0.45, 0.3, Default), // Birch Forest Hills
        29 => cfg(GRASS, 0, DIRT, 0.7, D_DEPTH, D_SCALE, Default), // Roofed Forest
        30 => cfg(GRASS, 0, DIRT, -0.5, 0.2, 0.2, Taiga { variant: 0 }), // Cold Taiga
        31 => cfg(GRASS, 0, DIRT, -0.5, 0.45, 0.3, Taiga { variant: 0 }), // Cold Taiga Hills
        32 => cfg(GRASS, 0, DIRT, 0.3, 0.2, 0.2, Taiga { variant: 1 }), // Mega Taiga
        33 => cfg(GRASS, 0, DIRT, 0.3, 0.45, 0.3, Taiga { variant: 1 }), // Mega Taiga Hills
        34 => cfg(GRASS, 0, DIRT, 0.2, 1.0, 0.5, ExtremeHills { variant: 1 }), // Extreme Hills+
        35 => cfg(GRASS, 0, DIRT, 1.2, 0.125, 0.05, Default), // Savanna
        36 => cfg(GRASS, 0, DIRT, 1.0, 1.5, 0.025, Default), // Savanna Plateau（HEIGHTS_HIGHLANDS）
        37 => cfg(SAND, 1, HARDENED_CLAY, 2.0, D_DEPTH, D_SCALE, Mesa { bryce: false, forest: false }),
        38 => cfg(SAND, 1, HARDENED_CLAY, 2.0, D_DEPTH, D_SCALE, Mesa { bryce: false, forest: true }),
        39 => cfg(SAND, 1, HARDENED_CLAY, 2.0, 1.5, 0.025, Mesa { bryce: false, forest: false }),

        // ---- 变异群系（id + 128）----
        // `MutatedBiome` 构造会复制 base 的 top/filler/depth/scale；
        // 只有 Forest/Ice/Savanna/Mesa 等少数子类在 createMutatedCopy 里改了高度。
        129 => cfg(GRASS, 0, DIRT, 0.5, 0.125, 0.05, Default), // Sunflower Plains（PlainsBiome 构造）
        130 => cfg(SAND, 0, SAND, 2.0, 0.125, 0.05, Default), // Desert M（复制 Desert）
        131 => cfg(GRASS, 0, DIRT, 0.2, 1.0, 0.5, ExtremeHills { variant: 2 }), // Extreme Hills M（复制）
        132 => cfg(GRASS, 0, DIRT, 0.7, D_DEPTH, D_SCALE + 0.2, Default), // Flower Forest（只有 scale +0.2）
        133 => cfg(GRASS, 0, DIRT, 0.25, D_DEPTH, D_SCALE, Taiga { variant: 0 }), // Taiga M（复制 Taiga）
        134 => cfg(GRASS, 0, DIRT, 0.8, -0.2, 0.1, Swamp), // Swampland M（复制 Swampland）
        140 => cfg(SNOW_BLOCK, 0, DIRT, 0.0, 0.125 + 0.3, 0.05 + 0.4, Default), // Ice Plains Spikes
        149 => cfg(GRASS, 0, DIRT, 0.95, D_DEPTH, D_SCALE, Default), // Jungle M（复制 Jungle）
        151 => cfg(GRASS, 0, DIRT, 0.95, D_DEPTH, D_SCALE, Default), // JungleEdge M（复制）
        155 => cfg(GRASS, 0, DIRT, 0.6, D_DEPTH, D_SCALE, Default), // Birch Forest M（复制）
        156 => cfg(GRASS, 0, DIRT, 0.6, 0.45, 0.3, Default), // Birch Forest Hills M（复制）
        157 => cfg(GRASS, 0, DIRT, 0.7, D_DEPTH, D_SCALE, Default), // Roofed Forest M（复制）
        158 => cfg(GRASS, 0, DIRT, -0.5, 0.2, 0.2, Taiga { variant: 0 }), // Cold Taiga M（复制）
        160 => cfg(GRASS, 0, DIRT, 0.25, 0.2, 0.2, Taiga { variant: 2 }), // Mega Spruce Taiga
        161 => cfg(GRASS, 0, DIRT, 0.3, 0.45, 0.3, Taiga { variant: 1 }), // Redwood Taiga Hills M（复制）
        162 => cfg(GRASS, 0, DIRT, 0.2, 1.0, 0.5, ExtremeHills { variant: 2 }), // Extreme Hills+ M（复制）
        163 => cfg(GRASS, 0, DIRT, 1.2, 0.125 * 0.5 + 0.3, 0.05 * 0.5 + 1.2, MutatedSavanna), // Savanna M
        164 => cfg(GRASS, 0, DIRT, 1.0, 1.5 * 0.5 + 0.3, 0.025 * 0.5 + 1.2, MutatedSavanna), // Savanna Plateau M
        165 => cfg(SAND, 1, HARDENED_CLAY, 2.0, D_DEPTH, D_SCALE, Mesa { bryce: true, forest: false }),
        166 => cfg(SAND, 1, HARDENED_CLAY, 2.0, 0.45, 0.3, Mesa { bryce: false, forest: true }),
        167 => cfg(SAND, 1, HARDENED_CLAY, 2.0, 0.45, 0.3, Mesa { bryce: false, forest: false }),

        // 未注册的 id（40..127 空档）回落到 DEFAULT（Plains）
        _ => get(1),
    }
}

/// Mesa 的色带常量（`MesaBiome.cpp` 匿名命名空间）
pub const MESA_WHITE: u8 = 0;
pub const MESA_ORANGE: u8 = 1;
pub const MESA_YELLOW: u8 = 4;
pub const MESA_SILVER: u8 = 8;
pub const MESA_BROWN: u8 = 12;
pub const MESA_RED: u8 = 14;
pub const MESA_HARDENED: u8 = 16;

/// `BiomeDecorator` 的计数参数。
///
/// 默认值取自 `BiomeDecorator::BiomeDecorator`（C++ 构造函数），
/// 各 biome 在自己的构造函数里覆盖；变异群系里由 `MutatedBiome` 包装的
/// 直接沿用 base 群系的 decorator 数值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecorateParams {
    pub tree_density: f32,
    pub flower_per_chunk: i32,
    pub grass_per_chunk: i32,
    pub dead_bush_per_chunk: i32,
    pub mushrooms_per_chunk: i32,
    pub reeds_per_chunk: i32,
    pub cactus_per_chunk: i32,
    pub sand_per_chunk: i32,
    pub clay_per_chunk: i32,
    pub gravel_per_chunk: i32,
    pub waterlily_per_chunk: i32,
    pub huge_mushroom_per_chunk: i32,
    pub spring_enabled: bool,
}

impl DecorateParams {
    /// `BiomeDecorator::BiomeDecorator` 的初值
    pub const DEFAULT: Self = Self {
        tree_density: 0.0,
        flower_per_chunk: 2,
        grass_per_chunk: 1,
        dead_bush_per_chunk: 0,
        mushrooms_per_chunk: 0,
        reeds_per_chunk: 0,
        cactus_per_chunk: 0,
        sand_per_chunk: 3,
        clay_per_chunk: 1,
        gravel_per_chunk: 1,
        waterlily_per_chunk: 0,
        huge_mushroom_per_chunk: 0,
        spring_enabled: true,
    };
}

/// `Biome::decorate` 的覆写形态。
///
/// 注意 `MutatedBiome` / `MutatedBirchForest` 的 `decorate` 是直接调用
/// base 群系的 decorator（不经过 base 的 `decorate` 覆写），所以多数
/// id+128 的群系是 `None`；只有被 `createMutatedCopy` 换成独立子类
/// （Plains/Ice/Taiga/Forest/ExtremeHills）的才有覆写。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecoratePrefix {
    /// 基类流程原样
    None,
    /// `PlainsBiome`：按草色噪声改花/草数量，非向日葵时先放 7 次双格植物
    Plains { mutated: bool },
    /// `DesertBiome`：基类之后 1/500 概率放沙漠井
    Desert,
    /// `ExtremeHillsBiome`：基类之后埋绿宝石 + 7 次怪物蛋
    ExtremeHills,
    /// `ForestBiome`，`variant` 即 `forestType`
    Forest { variant: u8 },
    /// `TaigaBiome`，`variant` 即 `type`
    Taiga { variant: u8 },
    /// `JungleBiome`：基类之后西瓜 + 50 次藤蔓
    Jungle,
    /// `IceBiome`：`spikes` 时先放 3 次冰刺 + 2 次冰斑
    Ice { spikes: bool },
    /// `SavannaBiome`：先放 1 次双格植物
    Savanna,
}

/// 群系的装饰计数参数（`*Biome.cpp` 构造函数里的 `decorator->...` 赋值）
pub fn decorate_params(id: u8) -> DecorateParams {
    let mut p = DecorateParams::DEFAULT;
    match id {
        // Plains / Sunflower Plains
        1 | 129 => {
            p.tree_density = 0.05;
            p.flower_per_chunk = 4;
            p.grass_per_chunk = 10;
        }
        // Desert / DesertHills / Desert M
        2 | 17 | 130 => {
            p.tree_density = -999.0;
            p.dead_bush_per_chunk = 2;
            p.reeds_per_chunk = 50;
            p.cactus_per_chunk = 10;
        }
        // Extreme Hills+ / Edge：extraTrees=true
        20 | 34 => p.tree_density = 3.0,
        // Forest / ForestHills / Birch(2) / Roofed(3) / Birch M
        4 | 18 | 27 | 28 | 29 | 155 | 156 | 157 => {
            p.tree_density = 10.0;
            p.grass_per_chunk = 0;
        }
        // Flower Forest（ForestBiome type=1）
        132 => {
            p.tree_density = 1.0;
            p.flower_per_chunk = 100;
            p.grass_per_chunk = 1;
        }
        // Taiga 系 type=0：grass 1、mushroom 1
        5 | 19 | 30 | 31 | 133 | 158 => {
            p.tree_density = 10.0;
            p.grass_per_chunk = 1;
            p.mushrooms_per_chunk = 1;
        }
        // Taiga 系 type=1/2：grass 7、dead bush 1、mushroom 3
        32 | 33 | 160 | 161 => {
            p.tree_density = 10.0;
            p.grass_per_chunk = 7;
            p.dead_bush_per_chunk = 1;
            p.mushrooms_per_chunk = 3;
        }
        // Swampland / Swampland M
        6 | 134 => {
            p.mushrooms_per_chunk = 8;
            p.reeds_per_chunk = 10;
            p.waterlily_per_chunk = 4;
            p.grass_per_chunk = 5;
            p.tree_density = 2.0;
            p.flower_per_chunk = 1;
            p.sand_per_chunk = 0;
            p.gravel_per_chunk = 0;
            p.dead_bush_per_chunk = 1;
            p.clay_per_chunk = 1;
        }
        // Mushroom Island（含 shore / M）
        14 | 15 => {
            p.tree_density = -100.0;
            p.flower_per_chunk = -100;
            p.grass_per_chunk = -100;
            p.mushrooms_per_chunk = 1;
            p.huge_mushroom_per_chunk = 1;
        }
        // Beach / Cold Beach / Stone Beach
        16 | 25 | 26 => {
            p.tree_density = -999.0;
            p.dead_bush_per_chunk = 0;
            p.reeds_per_chunk = 0;
            p.cactus_per_chunk = 0;
        }
        // Jungle（big=false：tree 25；big=true：tree 2）
        21 | 22 | 149 => {
            p.grass_per_chunk = 25;
            p.flower_per_chunk = 4;
            p.tree_density = 25.0;
        }
        23 | 151 => {
            p.grass_per_chunk = 25;
            p.flower_per_chunk = 4;
            p.tree_density = 2.0;
        }
        // Savanna（含 plateau / M）
        35 | 36 | 163 | 164 => {
            p.tree_density = 1.0;
            p.flower_per_chunk = 4;
            p.grass_per_chunk = 20;
        }
        // Mesa（forest=false）
        37 | 39 | 165 | 167 => {
            p.tree_density = -999.0;
            p.flower_per_chunk = 0;
            p.dead_bush_per_chunk = 20;
            p.reeds_per_chunk = 3;
            p.cactus_per_chunk = 5;
        }
        // Mesa（forest=true，多长树）
        38 | 166 => {
            p.tree_density = 5.0;
            p.flower_per_chunk = 0;
            p.dead_bush_per_chunk = 20;
            p.reeds_per_chunk = 3;
            p.cactus_per_chunk = 5;
        }
        _ => {}
    }
    p
}

/// 群系 `decorate` 覆写的分派目标
pub fn decorate_prefix(id: u8) -> DecoratePrefix {
    use DecoratePrefix::*;
    match id {
        1 => Plains { mutated: false },
        129 => Plains { mutated: true },
        2 | 17 => Desert,
        3 | 20 | 34 | 131 | 162 => ExtremeHills,
        4 | 18 => Forest { variant: 0 },
        27 | 28 => Forest { variant: 2 },
        29 => Forest { variant: 3 },
        132 => Forest { variant: 1 },
        5 | 19 | 30 | 31 => Taiga { variant: 0 },
        32 | 33 => Taiga { variant: 1 },
        160 => Taiga { variant: 2 },
        12 | 13 => Ice { spikes: false },
        140 => Ice { spikes: true },
        21..=23 => Jungle,
        35 | 36 => Savanna,
        _ => None,
    }
}

/// Mesa 系群系的 decorator 会在基类矿脉后再补 20 条 32..80 的金矿
/// （`MesaBiome::Decorator::decorateOres`）
pub fn is_mesa(id: u8) -> bool {
    matches!(id, 37 | 38 | 39 | 165 | 166 | 167)
}

/// 决定 `getTreeFeature` / `getGrassFeature` / `getRandomFlowerTypeAndData`
/// 三个虚函数行为的群系类别。
///
/// 与 [`DecoratePrefix`] 不同：`MutatedBiome` 只把 `getTreeFeature` 转给
/// base 群系，`getGrassFeature` / `getRandomFlowerTypeAndData` 仍用
/// `Biome` 基类实现；而 `MutatedBirchForest` 又单独覆写了树的选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureKind {
    /// `Biome` 基类：树 nextInt(10) 选大树/橡树，草用普通草，花用蒲公英
    Default,
    /// `PlainsBiome`：树 nextInt(3)；花按草色噪声选
    Plains,
    /// `ForestBiome`，`variant` 即 `forestType`
    Forest { variant: u8 },
    /// `MutatedBirchForest`：nextBoolean 选高桦木/桦木
    BirchMutated,
    /// `TaigaBiome`，`variant` 即 `type`
    Taiga { variant: u8 },
    /// `SwampBiome`
    Swamp,
    /// `JungleBiome`，`big` 即 `bigJungle`
    Jungle { big: bool },
    /// `IceBiome`：树固定云杉
    Ice,
    /// `SavannaBiome`：nextInt(5) 选金合欢/橡树
    Savanna,
    /// `MesaBiome`：树固定橡树
    Mesa,
    /// `ExtremeHillsBiome`：nextInt(3) 决定基类/云杉
    ExtremeHills,
}

/// 群系的特征选择类别（含变异副本的委托规则）
pub fn feature_kind(id: u8) -> FeatureKind {    use FeatureKind::*;
    match id {
        // Plains / Sunflower Plains
        1 | 129 => Plains,
        // Extreme Hills（含 Edge / + / M）
        3 | 20 | 34 | 131 | 162 => ExtremeHills,
        // Forest 家族
        4 | 18 => Forest { variant: 0 },
        27 | 28 => Forest { variant: 2 },
        29 => Forest { variant: 3 },
        132 => Forest { variant: 1 },
        155 | 156 => BirchMutated,
        157 => Forest { variant: 3 }, // MutatedBiome 的 getTreeFeature 转给 base
        // Taiga 家族
        5 | 19 | 30 | 31 | 133 | 158 => Taiga { variant: 0 },
        32 | 33 | 161 => Taiga { variant: 1 },
        160 => Taiga { variant: 2 },
        // Swampland（M 也把树的选择转给 base）
        6 | 134 => Swamp,
        // Jungle 家族
        21 | 22 | 149 => Jungle { big: false },
        23 | 151 => Jungle { big: true },
        // Ice
        12 | 13 | 140 => Ice,
        // Savanna
        35 | 36 | 163 | 164 => Savanna,
        // Mesa
        37 | 38 | 39 | 165 | 166 | 167 => Mesa,
        // Ocean / River / Beach / Mushroom / Desert 等
        _ => Default,
    }
}

/// 是否是被 `MutatedBiome` / `MutatedBirchForest` 包装的变异群系。
///
/// 这类群系只把 `getTreeFeature` 转给 base；`getGrassFeature` 与
/// `getRandomFlowerTypeAndData` 仍是 `Biome` 基类实现（普通草 + 蒲公英），
/// 所以不能直接复用 base 群系的 fern/红花逻辑。
pub fn is_mutated_wrapper(id: u8) -> bool {
    matches!(
        id,
        130 | 133 | 134 | 142 | 143 | 149 | 151 | 155 | 156 | 157 | 158 | 161 | 163 | 164
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_defaults_and_heights() {
        let plains = get(1);
        assert_eq!((plains.top_block, plains.filler_block), (GRASS, DIRT));
        assert_eq!((plains.temperature, plains.depth, plains.scale), (0.5, 0.125, 0.05));
        assert_eq!(plains.surface, SurfaceKind::Default);

        // 海洋/深海/河流/海滩/蘑菇岛 的 HEIGHTS_*
        assert_eq!((get(0).depth, get(0).scale), (-1.0, 0.1));
        assert_eq!((get(24).depth, get(24).scale), (-1.8, 0.1));
        assert_eq!((get(7).depth, get(7).scale), (-0.5, 0.0));
        assert_eq!((get(16).depth, get(16).scale), (0.0, 0.025));
        assert_eq!((get(14).top_block, get(14).filler_block), (MYCELIUM, DIRT));
        assert_eq!((get(25).top_block, get(25).filler_block), (STONE, STONE));
    }

    #[test]
    fn surface_kinds_match_subclasses() {
        assert_eq!(get(3).surface, SurfaceKind::ExtremeHills { variant: 0 });
        assert_eq!(get(20).surface, SurfaceKind::ExtremeHills { variant: 1 });
        assert_eq!(get(34).surface, SurfaceKind::ExtremeHills { variant: 1 });
        assert_eq!(get(131).surface, SurfaceKind::ExtremeHills { variant: 2 });
        assert_eq!(get(5).surface, SurfaceKind::Taiga { variant: 0 });
        assert_eq!(get(32).surface, SurfaceKind::Taiga { variant: 1 });
        assert_eq!(get(160).surface, SurfaceKind::Taiga { variant: 2 });
        assert_eq!(get(6).surface, SurfaceKind::Swamp);
        assert_eq!(get(134).surface, SurfaceKind::Swamp, "Swampland M 走基类 SwampBiome");
        assert_eq!(get(163).surface, SurfaceKind::MutatedSavanna);
        assert_eq!(get(164).surface, SurfaceKind::MutatedSavanna);
        assert_eq!(
            get(37).surface,
            SurfaceKind::Mesa { bryce: false, forest: false }
        );
        assert_eq!(
            get(38).surface,
            SurfaceKind::Mesa { bryce: false, forest: true }
        );
        assert_eq!(
            get(165).surface,
            SurfaceKind::Mesa { bryce: true, forest: false }
        );
        assert_eq!((get(37).top_block, get(37).top_block_data), (SAND, 1));
        assert_eq!(get(37).filler_block, HARDENED_CLAY);
    }

    #[test]
    fn mutated_depth_scale_follow_constructor_rules() {
        // MutatedBiome：直接复制 base，只有少数子类改高度
        assert_eq!((get(129).depth, get(129).scale), (0.125, 0.05)); // Sunflower Plains
        assert_eq!((get(133).depth, get(133).scale), (0.1, 0.2)); // Taiga M = base Taiga
        assert_eq!((get(134).depth, get(134).scale), (-0.2, 0.1)); // Swampland M
        // Ice Plains Spikes：`copy->depth = depth + 0.3f; copy->scale = scale + 0.4f`
        assert_eq!((get(140).depth, get(140).scale), (0.125 + 0.3, 0.05 + 0.4));
        assert_eq!(get(140).top_block, SNOW_BLOCK);
        // Flower Forest：只加 scale
        assert_eq!((get(132).depth, get(132).scale), (0.1, 0.4));
        // Mega Spruce Taiga：拷贝 base 的 depth/scale，但 type=2
        assert_eq!((get(160).depth, get(160).scale), (0.2, 0.2));
        assert_eq!(get(160).temperature, 0.25);
        // Savanna M：depth*0.5+0.3 / scale*0.5+1.2
        assert_eq!(
            (get(163).depth, get(163).scale),
            (0.125 * 0.5 + 0.3, 0.05 * 0.5 + 1.2)
        );
        assert_eq!(
            (get(164).depth, get(164).scale),
            (1.5 * 0.5 + 0.3, 0.025 * 0.5 + 1.2)
        );
        // Mesa M / Mesa Plateau M 走 HEIGHTS_MOUNTAINS
        assert_eq!((get(166).depth, get(166).scale), (0.45, 0.3));
        assert_eq!((get(167).depth, get(167).scale), (0.45, 0.3));
        // 165 是 bryce，不改 depth/scale
        assert_eq!((get(165).depth, get(165).scale), (0.1, 0.2));
    }

    #[test]
    fn unknown_ids_fall_back_to_plains() {
        for id in [40u8, 64, 100, 127, 200, 255] {
            let c = get(id);
            assert_eq!(c.top_block, GRASS);
            assert_eq!(c.depth, 0.125);
        }
    }

    #[test]
    fn mesa_band_constants_match_source() {
        assert_eq!(
            [
                MESA_WHITE,
                MESA_ORANGE,
                MESA_YELLOW,
                MESA_SILVER,
                MESA_BROWN,
                MESA_RED,
                MESA_HARDENED
            ],
            [0, 1, 4, 8, 12, 14, 16]
        );
    }

    #[test]
    fn decorate_defaults_match_biome_decorator_ctor() {
        let p = DecorateParams::DEFAULT;
        assert_eq!(p.tree_density, 0.0);
        assert_eq!(
            (
                p.flower_per_chunk,
                p.grass_per_chunk,
                p.sand_per_chunk,
                p.clay_per_chunk,
                p.gravel_per_chunk
            ),
            (2, 1, 3, 1, 1)
        );
        assert!(p.spring_enabled);
        // 海洋/河流走默认值
        assert_eq!(decorate_params(0), p);
        assert_eq!(decorate_params(7), p);
    }

    #[test]
    fn decorate_params_follow_subclass_ctors() {
        // Plains：tree 0.05 / flower 4 / grass 10
        let plains = decorate_params(1);
        assert_eq!(
            (plains.tree_density, plains.flower_per_chunk, plains.grass_per_chunk),
            (0.05, 4, 10)
        );
        // Desert：不种树、枯灌木 2、甘蔗 50、仙人掌 10
        let desert = decorate_params(2);
        assert_eq!(
            (
                desert.tree_density,
                desert.dead_bush_per_chunk,
                desert.reeds_per_chunk,
                desert.cactus_per_chunk
            ),
            (-999.0, 2, 50, 10)
        );
        // Swampland
        let swamp = decorate_params(6);
        assert_eq!(
            (
                swamp.mushrooms_per_chunk,
                swamp.reeds_per_chunk,
                swamp.waterlily_per_chunk,
                swamp.grass_per_chunk,
                swamp.tree_density,
                swamp.sand_per_chunk,
                swamp.gravel_per_chunk
            ),
            (8, 10, 4, 5, 2.0, 0, 0)
        );
        // Taiga type0 vs type1/2
        assert_eq!(decorate_params(5).grass_per_chunk, 1);
        assert_eq!(decorate_params(5).mushrooms_per_chunk, 1);
        assert_eq!(decorate_params(32).grass_per_chunk, 7);
        assert_eq!(decorate_params(32).mushrooms_per_chunk, 3);
        assert_eq!(decorate_params(32).dead_bush_per_chunk, 1);
        // Jungle big=false 25，big=true 2
        assert_eq!(decorate_params(21).tree_density, 25.0);
        assert_eq!(decorate_params(23).tree_density, 2.0);
        // 蘑菇岛：-100 / 蘑菇 1 + 巨型蘑菇 1
        let mushroom = decorate_params(14);
        assert_eq!(
            (
                mushroom.tree_density,
                mushroom.flower_per_chunk,
                mushroom.grass_per_chunk,
                mushroom.huge_mushroom_per_chunk
            ),
            (-100.0, -100, -100, 1)
        );
        // Flower Forest
        let flower = decorate_params(132);
        assert_eq!(
            (flower.tree_density, flower.flower_per_chunk, flower.grass_per_chunk),
            (1.0, 100, 1)
        );
        // Mesa：forest 变种 tree 5，其余 -999，花 0、枯灌木 20、甘蔗 3、仙人掌 5
        assert_eq!(decorate_params(37).tree_density, -999.0);
        assert_eq!(decorate_params(38).tree_density, 5.0);
        assert_eq!(decorate_params(166).tree_density, 5.0);
        assert_eq!(decorate_params(37).flower_per_chunk, 0);
        assert_eq!(decorate_params(37).dead_bush_per_chunk, 20);
        // 变异群系沿用 base 参数（MutatedBiome）
        assert_eq!(decorate_params(133), decorate_params(5));
        assert_eq!(decorate_params(130), decorate_params(2));
        assert_eq!(decorate_params(157), decorate_params(29));
        assert_eq!(decorate_params(164), decorate_params(36));
    }

    #[test]
    fn decorate_prefix_matches_override_map() {
        use DecoratePrefix::*;
        assert_eq!(decorate_prefix(0), None);
        assert_eq!(decorate_prefix(1), Plains { mutated: false });
        assert_eq!(decorate_prefix(129), Plains { mutated: true });
        assert_eq!(decorate_prefix(2), Desert);
        assert_eq!(decorate_prefix(3), ExtremeHills);
        assert_eq!(decorate_prefix(131), ExtremeHills, "变异高山换成独立子类");
        assert_eq!(decorate_prefix(132), Forest { variant: 1 });
        assert_eq!(decorate_prefix(29), Forest { variant: 3 });
        assert_eq!(decorate_prefix(160), Taiga { variant: 2 });
        assert_eq!(decorate_prefix(140), Ice { spikes: true });
        assert_eq!(decorate_prefix(21), Jungle);
        assert_eq!(decorate_prefix(35), Savanna);
        // MutatedBiome 直接调 base decorator，不经过 base 的 decorate 覆写
        assert_eq!(decorate_prefix(130), None);
        assert_eq!(decorate_prefix(133), None);
        assert_eq!(decorate_prefix(155), None);
        assert_eq!(decorate_prefix(163), None);
        assert!(is_mesa(37) && is_mesa(166) && !is_mesa(36));
    }

    #[test]
    fn feature_kinds_and_mutated_wrappers() {
        use FeatureKind::*;
        assert_eq!(feature_kind(0), Default);
        assert_eq!(feature_kind(1), Plains);
        assert_eq!(feature_kind(3), ExtremeHills);
        assert_eq!(feature_kind(27), Forest { variant: 2 });
        assert_eq!(feature_kind(29), Forest { variant: 3 });
        assert_eq!(feature_kind(132), Forest { variant: 1 });
        assert_eq!(feature_kind(155), BirchMutated);
        // MutatedBiome 把 getTreeFeature 转给 base 森林（type=3）
        assert_eq!(feature_kind(157), Forest { variant: 3 });
        assert_eq!(feature_kind(32), Taiga { variant: 1 });
        assert_eq!(feature_kind(161), Taiga { variant: 1 });
        assert_eq!(feature_kind(160), Taiga { variant: 2 });
        assert_eq!(feature_kind(149), Jungle { big: false });
        assert_eq!(feature_kind(151), Jungle { big: true });
        assert_eq!(feature_kind(140), Ice);
        assert_eq!(feature_kind(164), Savanna);
        assert_eq!(feature_kind(166), Mesa);

        // 只有 MutatedBiome 家族的草/花是基类实现
        for id in [134u8, 133, 151, 157, 161, 164, 155] {
            assert!(is_mutated_wrapper(id), "id {id}");
        }
        for id in [140u8, 160, 131, 132, 165, 1] {
            assert!(!is_mutated_wrapper(id), "id {id}");
        }
    }
}
