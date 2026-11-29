//! `BiomeDecorator`（`world/level/biome/BiomeDecorator.cpp`）的移植。
//!
//! `decorate` 的调用顺序、数量与随机数消耗都必须照抄源码；各群系的
//! `decorate` 覆写（Plains/Forest/Taiga/Jungle/Desert/ExtremeHills/
//! Ice/Savanna）在其前后追加内容，见 `decorate_prefix` 的分派。

use crate::level::generator::blocks::{
    AIR, BROWN_MUSHROOM, COAL_ORE, DIAMOND_ORE, DIRT, EMERALD_ORE, GOLD_ORE, GRAVEL, IRON_ORE,
    LAPIS_ORE, LAVA, MONSTER_EGG, MOSSY_COBBLESTONE, RED_MUSHROOM, REDSTONE_ORE, SAND, STONE,
    WATER,
};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::world::GenWorld;

use super::biome_config::{self, DecorateParams, DecoratePrefix};
use super::biome_surface::SurfaceNoise;
use super::features::blobs::{self, ClayFeature, SandFeature};
use super::features::ore::OreFeature;
use super::features::{plants, trees};

/// 跨区块保留的装饰器状态。
///
/// 源码里 `flowerPerChunk/grassPerChunk` 是挂在 Biome 对象上的字段：
/// `PlainsBiome::decorate` 会按草色噪声改写它们，之后其它群系命中
/// `nextInt(10)==0` 时读的是 **biome 1 当前的 grassPerChunk**。
#[derive(Clone, Debug)]
pub struct DecoState {
    /// biome 1 的 (flowerPerChunk, grassPerChunk)，初始 (4, 10)
    pub plains: (i32, i32),
    /// biome 129（Sunflower Plains）的对应字段
    pub sunflower: (i32, i32),
}

impl Default for DecoState {
    fn default() -> Self {
        Self {
            plains: (4, 10),
            sunflower: (4, 10),
        }
    }
}

/// `decorateDepthSpan`：在 `minY..maxY` 的高度带里随机撒 `count` 条矿脉
fn decorate_depth_span(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    count: i32,
    feature: &OreFeature,
    min_y: i32,
    max_y: i32,
) {
    for _ in 0..count {
        let dx = random.next_int(16) as i32;
        let dy = random.next_int((max_y - min_y) as u32) as i32 + min_y;
        let dz = random.next_int(16) as i32;
        feature.place(
            world,
            (origin.0 + dx, origin.1 + dy, origin.2 + dz),
            random,
        );
    }
}

/// `decorateDepthAverage`：两个 `nextInt(spread)` 之和决定高度，中心更密集
fn decorate_depth_average(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    count: i32,
    feature: &OreFeature,
    center: i32,
    spread: i32,
) {
    for _ in 0..count {
        let dx = random.next_int(16) as i32;
        let first = random.next_int(spread as u32) as i32;
        let second = random.next_int(spread as u32) as i32;
        let dy = first + second + center - spread;
        let dz = random.next_int(16) as i32;
        feature.place(
            world,
            (origin.0 + dx, origin.1 + dy, origin.2 + dz),
            random,
        );
    }
}

/// `BiomeDecorator::decorateOres`：12 组矿脉，调用顺序即随机数消耗顺序
pub fn decorate_ores(world: &mut GenWorld, random: &mut McpeRandom, origin: (i32, i32, i32)) {
    let dirt = OreFeature::new(DIRT, 33);
    let gravel = OreFeature::new(GRAVEL, 33);
    let stone_a = OreFeature::with_data(STONE, 3, 33);
    let stone_b = OreFeature::with_data(STONE, 1, 33);
    let stone_c = OreFeature::with_data(STONE, 5, 33);
    let coal = OreFeature::new(COAL_ORE, 17);
    let iron = OreFeature::new(IRON_ORE, 9);
    let gold = OreFeature::new(GOLD_ORE, 9);
    let redstone = OreFeature::new(REDSTONE_ORE, 8);
    let diamond = OreFeature::new(DIAMOND_ORE, 8);
    let lapis = OreFeature::new(LAPIS_ORE, 7);

    decorate_depth_span(world, random, origin, 10, &dirt, 0, 128);
    decorate_depth_span(world, random, origin, 8, &gravel, 0, 128);
    if random.next_int(16) == 0 {
        decorate_depth_span(world, random, origin, 80, &gravel, 0, 50);
    }
    decorate_depth_span(world, random, origin, 10, &stone_a, 0, 80);
    decorate_depth_span(world, random, origin, 10, &stone_b, 0, 80);
    decorate_depth_span(world, random, origin, 10, &stone_c, 0, 80);
    decorate_depth_span(world, random, origin, 20, &coal, 0, 128);
    decorate_depth_span(world, random, origin, 20, &iron, 0, 64);
    decorate_depth_span(world, random, origin, 2, &gold, 0, 32);
    decorate_depth_span(world, random, origin, 8, &redstone, 0, 16);
    decorate_depth_span(world, random, origin, 1, &diamond, 0, 16);
    decorate_depth_average(world, random, origin, 1, &lapis, 16, 16);
}

/// `MesaBiome::Decorator::decorateOres`：基类矿脉之后再补 20 条 32..80 的金矿。
pub fn decorate_ores_for_biome(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    biome_id: u8,
) {
    decorate_ores(world, random, origin);
    if super::biome_config::is_mesa(biome_id) {
        let gold = OreFeature::new(GOLD_ORE, 9);
        decorate_depth_span(world, random, origin, 20, &gold, 32, 80);
    }
}

/// `BiomeDecorator::decorate` 的群系覆写入口：
/// 先跑各群系的 `decorate` 覆写（前缀），再调用基类装饰流程。
pub fn decorate(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    biome_id: u8,
    noises: &SurfaceNoise,
    state: &mut DecoState,
    queue: &mut super::liquid::TickQueue,
) {
    let mut params = biome_config::decorate_params(biome_id);
    match biome_config::decorate_prefix(biome_id) {
        DecoratePrefix::None => {
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue)
        }
        DecoratePrefix::Plains { mutated } => {
            plains_prefix(
                world, random, origin, biome_id, mutated, &mut params, noises, state,
            );
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
        }
        DecoratePrefix::Desert => {
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
            desert_prefix(world, random, origin);
        }
        DecoratePrefix::ExtremeHills => {
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
            extreme_hills_prefix(world, random, origin);
        }
        DecoratePrefix::Forest { variant } => {
            forest_prefix(world, random, origin, biome_id, variant);
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
        }
        DecoratePrefix::Taiga { variant } => {
            taiga_prefix(world, random, origin, variant);
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
        }
        DecoratePrefix::Jungle => {
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
            jungle_prefix(world, random, origin);
        }
        DecoratePrefix::Ice { spikes } => {
            ice_prefix(world, random, origin, spikes);
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
        }
        DecoratePrefix::Savanna => {
            savanna_prefix(world, random, origin);
            base_decorate(world, random, origin, biome_id, &mut params, state, noises, queue);
        }
    }
}

/// `_getRandomHeight`：`heightmap*2` 后 `nextInt`
fn random_height(
    world: &GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    dx: i32,
    dz: i32,
) -> i32 {
    let height = world.heightmap(origin.0 + dx, origin.2 + dz) as i32 * 2;
    if height == 0 {
        0
    } else {
        random.next_int(height as u32) as i32
    }
}

/// `_getRandomTreePosition`：x/z 内缩 1，y 取 heightmap
fn random_tree_position(
    world: &GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
) -> (i32, i32, i32) {
    let x = origin.0 + 1 + random.next_int(14) as i32;
    let z = origin.2 + 1 + random.next_int(14) as i32;
    (x, world.heightmap(x, z) as i32, z)
}

/// `BiomeDecorator::decorate` 的基类流程（矿 → 沙/黏土/砂砾 → 树 → …）
#[allow(clippy::too_many_arguments)]
fn base_decorate(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    biome_id: u8,
    params: &mut DecorateParams,
    state: &DecoState,
    noises: &SurfaceNoise,
    queue: &mut super::liquid::TickQueue,
) {
    decorate_ores_for_biome(world, random, origin, biome_id);

    let sand = SandFeature::new(SAND, 7);
    let clay = ClayFeature::new(4);
    let gravel = SandFeature::new(GRAVEL, 6);
    for _ in 0..params.sand_per_chunk {
        let x = origin.0 + random.next_int(16) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        let y = world.top_solid_block(x, 127, z, false) as i32;
        sand.place(world, (x, y, z), random);
    }
    for _ in 0..params.clay_per_chunk {
        let x = origin.0 + random.next_int(16) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        let y = world.top_solid_block(x, 127, z, false) as i32;
        clay.place(world, (x, y, z), random);
    }
    for _ in 0..params.gravel_per_chunk {
        let x = origin.0 + random.next_int(16) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        let y = world.top_solid_block(x, 127, z, false) as i32;
        gravel.place(world, (x, y, z), random);
    }

    // ---- 树 ----
    let mut grass_count = params.grass_per_chunk;
    if params.tree_density > 0.0 {
        let trees;
        if random.next_int(10) == 0 {
            grass_count = state.plains.1;
            trees = (random.next_float() * params.tree_density) as i32;
        } else if params.tree_density < 1.0 {
            trees = if random.next_float() < params.tree_density {
                1
            } else {
                0
            };
        } else {
            let base = params.tree_density as i32;
            let delta = random.next_int(10) as i32 - 7;
            trees = if delta >= 0 { base + delta } else { base };
        }
        for _ in 0..trees {
            let kind = select_tree(biome_id, random);
            let pos = random_tree_position(world, random, origin);
            trees::place_tree(kind, world, pos, random, biome_id);
            plants::place_tall_grass(world, pos, random, 1, 23, 3);
        }
    }

    // ---- 巨型蘑菇 ----
    for _ in 0..params.huge_mushroom_per_chunk {
        let x = origin.0 + random.next_int(16) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        let y = world.top_solid_block(x, 127, z, false) as i32;
        trees::place_huge_mushroom(world, (x, y, z), random, biome_id);
    }

    // ---- 花 ----
    for _ in 0..params.flower_per_chunk {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let x = origin.0 + dx;
        let z = origin.2 + dz;
        let height = world.heightmap(x, z) as i32;
        let y = random.next_int((height + 32) as u32) as i32;
        let pos = (x, origin.1 + y, z);
        let (id, data) = select_flower(biome_id, random, noises, pos.0, pos.2);
        if world.block(pos.0, pos.1, pos.2) != AIR {
            plants::place_flower(world, pos, random, id, data);
        }
    }

    // ---- 草/蕨 ----
    if grass_count > 0 {
        for _ in 0..grass_count {
            let dx = random.next_int(16) as i32;
            let dz = random.next_int(16) as i32;
            let y = random_height(world, random, origin, dx, dz);
            let kind = select_grass(biome_id, random);
            let pos = (origin.0 + dx, origin.1 + y, origin.2 + dz);
            match kind {
                GrassKind::Grass => {
                    plants::place_tall_grass(world, pos, random, 1, 90, 8);
                }
                GrassKind::Fern => {
                    plants::place_tall_grass(world, pos, random, 2, 90, 8);
                }
            }
        }
    }

    // ---- 枯灌木 ----
    for _ in 0..params.dead_bush_per_chunk {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let y = random_height(world, random, origin, dx, dz);
        plants::place_dead_bush(
            world,
            (origin.0 + dx, origin.1 + y, origin.2 + dz),
            random,
        );
    }

    // ---- 睡莲 ----
    for _ in 0..params.waterlily_per_chunk {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let x = origin.0 + dx;
        let z = origin.2 + dz;
        let mut y = origin.1 + random_height(world, random, origin, dx, dz);
        while y > 0 {
            if !world.is_empty_block(x, y - 1, z) {
                break;
            }
            y -= 1;
        }
        plants::place_waterlily(world, (x, y, z), random);
    }

    // ---- 蘑菇 ----
    for _ in 0..params.mushrooms_per_chunk {
        if random.next_int(4) != 0 {
            if random.next_int(8) != 0 {
                continue;
            }
        } else {
            let dx = random.next_int(16) as i32;
            let dz = random.next_int(16) as i32;
            let x = origin.0 + dx;
            let z = origin.2 + dz;
            let y = world.heightmap(x, z) as i32;
            plants::place_flower(world, (x, y, z), random, BROWN_MUSHROOM, 0);
            if random.next_int(8) != 0 {
                continue;
            }
        }
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let y = random_height(world, random, origin, dx, dz);
        plants::place_flower(
            world,
            (origin.0 + dx, origin.1 + y, origin.2 + dz),
            random,
            RED_MUSHROOM,
            0,
        );
    }
    if random.next_int(4) == 0 {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let y = random_height(world, random, origin, dx, dz);
        plants::place_flower(
            world,
            (origin.0 + dx, origin.1 + y, origin.2 + dz),
            random,
            BROWN_MUSHROOM,
            0,
        );
    }
    if random.next_int(8) == 0 {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let y = random_height(world, random, origin, dx, dz);
        plants::place_flower(
            world,
            (origin.0 + dx, origin.1 + y, origin.2 + dz),
            random,
            RED_MUSHROOM,
            0,
        );
    }

    // ---- 甘蔗：参数数量 + 额外 10 次 ----
    for _ in 0..params.reeds_per_chunk {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let y = random_height(world, random, origin, dx, dz);
        plants::place_reeds(world, (origin.0 + dx, origin.1 + y, origin.2 + dz), random);
    }
    for _ in 0..10 {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let y = random_height(world, random, origin, dx, dz);
        plants::place_reeds(world, (origin.0 + dx, origin.1 + y, origin.2 + dz), random);
    }

    // ---- 南瓜 1/32 ----
    if random.next_int(32) == 0 {
        let x = origin.0 + random.next_int(16) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        let y = random.next_int(world.heightmap(x, z) as u32) as i32;
        plants::place_pumpkin(world, (x, y, z), random);
    }

    // ---- 仙人掌 ----
    for _ in 0..params.cactus_per_chunk {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        let y = random_height(world, random, origin, dx, dz);
        plants::place_cactus(world, (origin.0 + dx, origin.1 + y, origin.2 + dz), random);
    }

    // ---- 泉：50 次水 + 20 次岩浆（distance 恒为极大值，distance<length 不成立） ----
    for _ in 0..50 {
        let x = origin.0 + random.next_int(16) as i32;
        let limit = random.next_int(120);
        let y = random.next_int(limit + 8) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        plants::place_spring(world, queue, (x, origin.1 + y, z), WATER, random);
    }
    for _ in 0..20 {
        let x = origin.0 + random.next_int(16) as i32;
        let inner = random.next_int(112);
        let limit = random.next_int(inner + 8);
        let y = random.next_int(limit + 8) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        plants::place_spring(world, queue, (x, origin.1 + y, z), LAVA, random);
    }

    // `FoliageColor::buildGrassColor`：每列一次 `nextInt(8)`（只改草色）。
    // 但 Jungle/Desert/ExtremeHills 的 decorate 在基类之后还要继续用随机数，
    // 所以这里必须照样消耗 256 次。
    for _ in 0..256 {
        random.next_int(8);
    }
}

/// `PlainsBiome::decorate`：按草色噪声改花/草数量，非向日葵时先放 7 次双格植物
#[allow(clippy::too_many_arguments)]
fn plains_prefix(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    biome_id: u8,
    mutated: bool,
    params: &mut DecorateParams,
    noises: &SurfaceNoise,
    state: &mut DecoState,
) {
    let noise = noises.grass_color((origin.0 + 8) as f32 * 0.005, (origin.2 + 8) as f32 * 0.005) as f64;
    if noise < -0.8 {
        params.flower_per_chunk = 15;
        params.grass_per_chunk = 5;
    } else {
        params.flower_per_chunk = 4;
        params.grass_per_chunk = 10;
        for _ in 0..7 {
            let dx = random.next_int(16) as i32;
            let dz = random.next_int(16) as i32;
            let x = origin.0 + dx;
            let z = origin.2 + dz;
            let y = random.next_int((world.heightmap(x, z) as i32 + 32) as u32) as i32;
            plants::place_double_plant(world, (x, y, z), random, 2);
        }
    }
    // 源码把这两个值写回 Biome 对象的 decorator 字段，会跨区块保留
    let slot = if biome_id == 1 {
        &mut state.plains
    } else {
        &mut state.sunflower
    };
    *slot = (params.flower_per_chunk, params.grass_per_chunk);

    if mutated {
        for _ in 0..10 {
            let dx = random.next_int(16) as i32;
            let dz = random.next_int(16) as i32;
            let x = origin.0 + dx;
            let z = origin.2 + dz;
            let y = random.next_int((world.heightmap(x, z) as i32 + 32) as u32) as i32;
            plants::place_double_plant(world, (x, y, z), random, 0);
        }
    }
}

/// `DesertBiome::decorate`：基类之后 1/500 概率放沙漠井
fn desert_prefix(world: &mut GenWorld, random: &mut McpeRandom, origin: (i32, i32, i32)) {
    if random.next_int(500) == 0 {
        let dx = random.next_int(16) as i32;
        let dz = random.next_int(16) as i32;
        plants::place_desert_well(world, (origin.0 + dx, origin.1 + 128, origin.2 + dz));
    }
}

/// `ExtremeHillsBiome::decorate`：基类之后埋绿宝石 + 7 次怪物蛋矿脉
fn extreme_hills_prefix(world: &mut GenWorld, random: &mut McpeRandom, origin: (i32, i32, i32)) {
    let count = 3 + random.next_int(6) as i32;
    for _ in 0..count {
        let rx = random.next_int(16) as i32;
        let ry = random.next_int(28) as i32 + 4;
        let rz = random.next_int(16) as i32;
        let target = (origin.0 + rx, origin.1 + ry, origin.2 + rz);
        if world.block(target.0, target.1, target.2) == STONE {
            world.set_block(target.0, target.1, target.2, EMERALD_ORE);
            world.set_meta(target.0, target.1, target.2, 0);
        }
    }
    let egg = OreFeature::new(MONSTER_EGG, 8);
    for _ in 0..7 {
        let rx = random.next_int(16) as i32;
        let ry = random.next_int(32) as i32;
        let rz = random.next_int(16) as i32;
        egg.place(world, (origin.0 + rx, origin.1 + ry, origin.2 + rz), random);
    }
}

/// `ForestBiome::decorate`：深色森林的 4×4 网格种树 + 双格植物
fn forest_prefix(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    biome_id: u8,
    variant: u8,
) {
    if variant == 3 {
        let mut i = 1;
        while i != 17 {
            let mut j = 1;
            while j != 17 {
                let dx = i + random.next_int(3) as i32;
                let dz = random.next_int(3) as i32 + j;
                let x = origin.0 + dx;
                let z = origin.2 + dz;
                let tree_pos = (x, world.heightmap(x, z) as i32, z);
                if random.next_int(20) == 0 {
                    trees::place_huge_mushroom(world, tree_pos, random, biome_id);
                } else {
                    let kind = select_tree(biome_id, random);
                    trees::place_tree(kind, world, tree_pos, random, biome_id);
                    plants::place_tall_grass(world, tree_pos, random, 1, 20, 3);
                }
                j += 4;
            }
            i += 4;
        }
    }

    let roll = random.next_int(5);
    let tries = if variant != 1 {
        roll as i32 - 3
    } else {
        roll as i32 - 1
    };
    if tries > 0 {
        for _ in 0..tries {
            let kind = random.next_int(3);
            let data = if kind == 0 {
                1
            } else if kind != 1 {
                5
            } else {
                4
            };
            let mut left = 5;
            loop {
                let dx = random.next_int(16) as i32;
                let dz = random.next_int(16) as i32;
                let x = origin.0 + dx;
                let z = origin.2 + dz;
                let y = random.next_int((world.heightmap(x, z) as i32 + 32) as u32) as i32;
                if plants::place_double_plant(world, (x, y, z), random, data) {
                    break;
                }
                left -= 1;
                if left == 0 {
                    break;
                }
            }
        }
    }
}

/// `TaigaBiome::decorate`：巨型针叶林的苔石团 + 一次双格植物
fn taiga_prefix(
    world: &mut GenWorld,
    random: &mut McpeRandom,
    origin: (i32, i32, i32),
    variant: u8,
) {
    if variant == 1 || variant == 2 {
        let count = random.next_int(3);
        for _ in 0..count {
            let dx = random.next_int(16) as i32;
            let dz = random.next_int(16) as i32;
            let x = origin.0 + dx;
            let z = origin.2 + dz;
            let y = world.heightmap(x, z) as i32;
            blobs::place_block_blob(world, (x, y, z), random, MOSSY_COBBLESTONE, 0);
        }
    }
    let dx = random.next_int(16) as i32;
    let dz = random.next_int(16) as i32;
    let x = origin.0 + dx;
    let z = origin.2 + dz;
    let y = world.heightmap(x, z) as i32;
    plants::place_double_plant(world, (x, y, z), random, 3);
}

/// `JungleBiome::decorate`：基类之后西瓜 + 50 次藤蔓
fn jungle_prefix(world: &mut GenWorld, random: &mut McpeRandom, origin: (i32, i32, i32)) {
    let dx = random.next_int(16) as i32;
    let dz = random.next_int(16) as i32;
    let x = origin.0 + dx;
    let z = origin.2 + dz;
    let height = world.heightmap(x, z) as i32 * 2;
    let y = if height == 0 {
        0
    } else {
        random.next_int(height as u32) as i32
    };
    plants::place_melon(world, (x, y, z), random);
    for _ in 0..50 {
        let rx = random.next_int(16) as i32 + 8;
        let rz = random.next_int(16) as i32 + 8;
        plants::place_vines(world, (origin.0 + rx, origin.1 + 64, origin.2 + rz), random);
    }
}

/// `IceBiome::decorate`：冰刺群系先放 3 次冰刺 + 2 次冰斑
fn ice_prefix(world: &mut GenWorld, random: &mut McpeRandom, origin: (i32, i32, i32), spikes: bool) {
    if !spikes {
        return;
    }
    for _ in 0..3 {
        let x = origin.0 + random.next_int(16) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        let y = world.heightmap(x, z) as i32;
        plants::place_ice_spike(world, (x, y, z), random);
    }
    for _ in 0..2 {
        let x = origin.0 + random.next_int(16) as i32;
        let z = origin.2 + random.next_int(16) as i32;
        let y = world.heightmap(x, z) as i32;
        plants::place_ice_patch(world, (x, y, z), random);
    }
}

/// `SavannaBiome::decorate`：先放 1 次双格植物
fn savanna_prefix(world: &mut GenWorld, random: &mut McpeRandom, origin: (i32, i32, i32)) {
    let dx = random.next_int(16) as i32;
    let dz = random.next_int(16) as i32;
    let x = origin.0 + dx;
    let z = origin.2 + dz;
    let y = world.heightmap(x, z) as i32;
    plants::place_double_plant(world, (x, y, z), random, 2);
}

/// `BiomeDecorator` 里的树木种类（定义在 `features::trees`）
pub use super::features::trees::TreeKind;

/// `Biome::getTreeFeature`：返回值之外的副作用是消耗随机数
fn default_tree(random: &mut McpeRandom) -> TreeKind {
    if random.next_int(10) == 0 {
        TreeKind::BigTree
    } else {
        TreeKind::Oak
    }
}

pub fn select_tree(biome_id: u8, random: &mut McpeRandom) -> TreeKind {
    use super::biome_config::FeatureKind::*;
    match super::biome_config::feature_kind(biome_id) {
        Default => default_tree(random),
        Plains => {
            if random.next_int(3) == 0 {
                TreeKind::BigTree
            } else {
                TreeKind::Oak
            }
        }
        ExtremeHills => {
            if random.next_int(3) == 0 {
                default_tree(random)
            } else {
                TreeKind::Spruce
            }
        }
        Forest { variant } => {
            if variant == 3 && random.next_int(3) == 0 {
                return TreeKind::Roof;
            }
            if variant == 2 || random.next_int(5) == 0 {
                return TreeKind::Birch;
            }
            default_tree(random)
        }
        BirchMutated => {
            if random.next_boolean() {
                TreeKind::TallBirch
            } else {
                TreeKind::Birch
            }
        }
        Taiga { variant } => {
            if (variant == 1 || variant == 2) && random.next_int(3) == 0 {
                if variant == 2 || random.next_int(13) == 0 {
                    return TreeKind::MegaSpruce;
                }
                return TreeKind::MegaPine;
            }
            if random.next_int(3) == 0 {
                TreeKind::Pine
            } else {
                TreeKind::Spruce
            }
        }
        Swamp => {
            if random.next_int(20) == 0 {
                TreeKind::HugeMushroom
            } else {
                TreeKind::Swamp
            }
        }
        Jungle { big } => {
            if random.next_int(10) == 0 {
                TreeKind::BigTree
            } else if random.next_int(2) == 0 {
                TreeKind::GroundBush
            } else if !big && random.next_int(10) == 0 {
                TreeKind::MegaJungle
            } else {
                TreeKind::Jungle
            }
        }
        Ice => TreeKind::Spruce,
        Savanna => {
            if random.next_int(5) != 0 {
                TreeKind::Acacia
            } else {
                TreeKind::Oak
            }
        }
        Mesa => TreeKind::Oak,
    }
}

/// `Biome::getGrassFeature` 的两种结果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrassKind {
    Grass,
    Fern,
}

pub fn select_grass(biome_id: u8, random: &mut McpeRandom) -> GrassKind {
    use super::biome_config::FeatureKind::*;
    if super::biome_config::is_mutated_wrapper(biome_id) {
        return GrassKind::Grass;
    }
    match super::biome_config::feature_kind(biome_id) {
        Taiga { .. } => {
            if random.next_int(5) != 0 {
                GrassKind::Fern
            } else {
                GrassKind::Grass
            }
        }
        Jungle { .. } => {
            if random.next_int(4) == 0 {
                GrassKind::Fern
            } else {
                GrassKind::Grass
            }
        }
        _ => GrassKind::Grass,
    }
}

/// `Biome::getRandomFlowerTypeAndData`：返回 `(block id, data)`
pub fn select_flower(
    biome_id: u8,
    random: &mut McpeRandom,
    noises: &super::biome_surface::SurfaceNoise,
    x: i32,
    z: i32,
) -> (u8, u8) {
    use crate::level::generator::blocks::{DANDELION, RED_FLOWER};
    use super::biome_config::FeatureKind::*;
    if super::biome_config::is_mutated_wrapper(biome_id) {
        return (DANDELION, 0);
    }
    match super::biome_config::feature_kind(biome_id) {
        Plains => {
            let noise = noises.grass_color(x as f32 * 0.005, z as f32 * 0.005);
            if (noise as f64) < -0.8 {
                let kind = random.next_int(4) as u8;
                (RED_FLOWER, kind + 4)
            } else if random.next_int(3) > 0 {
                let kind = random.next_int(3);
                let data = match kind {
                    0 => 0,
                    1 => 3,
                    _ => 8,
                };
                (RED_FLOWER, data)
            } else {
                (DANDELION, 0)
            }
        }
        Forest { variant: 1 } => {
            // `ForestBiome::getRandomFlowerTypeAndData`（flowerType==1）：
            // 0.02083333395421505f = 1/48
            let noise = noises.grass_color(x as f32 * 0.020_833_334, z as f32 * 0.020_833_334);
            let value = (0.5 + noise * 0.5).clamp(0.0, 0.999_9);
            let mut data = (value * 9.0) as u8;
            if data == 1 {
                data = 0;
            }
            (RED_FLOWER, data)
        }
        Swamp => (RED_FLOWER, 1),
        _ => (DANDELION, 0),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::vanilla::population::post_process_seed;

    /// 目标区块周围 3×3 全部填满石头（矿脉只认石头）
    fn stone_world(cx: i32, cz: i32) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                let mut chunk = Chunk::empty(cx + dx, cz + dz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            chunk.set_block(x, y, z, STONE);
                        }
                    }
                }
                chunks.insert((cx + dx, cz + dz), chunk);
            }
        }
        chunks
    }

    /// 与 `/tmp/oreref.cpp` 相同的遍历顺序，方块与 data 都参与哈希
    fn fnv_world(chunks: &HashMap<(i32, i32), Chunk>, cx: i32, cz: i32) -> (u64, usize) {
        let mut h = 1_469_598_103_934_665_603u64;
        let mut non_stone = 0;
        for dx in -1..=1 {
            for dz in -1..=1 {
                let chunk = &chunks[&(cx + dx, cz + dz)];
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            let id = chunk.block(x, y, z);
                            h ^= id as u64;
                            h = h.wrapping_mul(1_099_511_628_211);
                            h ^= chunk.meta(x, y, z) as u64;
                            h = h.wrapping_mul(1_099_511_628_211);
                            if id != STONE {
                                non_stone += 1;
                            }
                        }
                    }
                }
            }
        }
        (h, non_stone)
    }

    fn run(level_seed: u32, cx: i32, cz: i32) -> (u64, usize) {
        let mut chunks = stone_world(cx, cz);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut random = McpeRandom::new(post_process_seed(level_seed, cx, cz));
            decorate_ores(&mut world, &mut random, (cx << 4, 0, cz << 4));
        }
        fnv_world(&chunks, cx, cz)
    }

    /// 黄金哈希来自 `/tmp/oreref.cpp`（真源码 `BiomeDecorator::decorateOres` +
    /// `OreFeature::place`，`Math::sin/cos` 用原版查表）。
    #[test]
    fn matches_source_reference() {
        for (seed, cx, cz, hash, non_stone) in [
            (0u32, 0i32, 0i32, 0xc213_bf39_7235_22b8u64, 2547usize),
            (1, 0, 0, 0xab6f_b503_c0f6_e5bf, 2592),
            (2, 0, 0, 0xafbc_716b_3f7a_a5ca, 2550),
            (42, 0, 0, 0x161d_6b41_b548_7cd0, 9014),
            (3_388_882_364, 0, 0, 0xcc62_94de_bbee_382b, 2641),
            (3_388_882_364, 3, -2, 0xec1b_3cc1_0789_6e1c, 2580),
            (42, 3, -2, 0xee54_d9ea_de8f_0c70, 2452),
        ] {
            let (h, n) = run(seed, cx, cz);
            assert_eq!(h, hash, "seed {seed} chunk ({cx},{cz}) 哈希");
            assert_eq!(n, non_stone, "seed {seed} chunk ({cx},{cz}) 非石头数");
        }
    }

    fn count_id(chunks: &HashMap<(i32, i32), Chunk>, target: u8) -> usize {
        let mut n = 0;
        for chunk in chunks.values() {
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        if chunk.block(x, y, z) == target {
                            n += 1;
                        }
                    }
                }
            }
        }
        n
    }

    #[test]
    fn mesa_adds_extra_gold_after_base_ores() {
        let mut base = stone_world(0, 0);
        {
            let mut world = GenWorld::new(&mut base);
            let mut random = McpeRandom::new(post_process_seed(42, 0, 0));
            decorate_ores(&mut world, &mut random, (0, 0, 0));
        }
        let mut mesa = stone_world(0, 0);
        {
            let mut world = GenWorld::new(&mut mesa);
            let mut random = McpeRandom::new(post_process_seed(42, 0, 0));
            decorate_ores_for_biome(&mut world, &mut random, (0, 0, 0), 37);
        }
        assert!(
            count_id(&mesa, GOLD_ORE) > count_id(&base, GOLD_ORE),
            "Mesa 应在基类矿脉后补 20 条金矿"
        );
    }

    /// 选定树种后，`random` 必须正好前进了 `draws` 个 `genrand_int32`
    fn assert_draws(biome_id: u8, seed: u32, draws: usize) {
        let mut r = McpeRandom::new(seed);
        let _ = select_tree(biome_id, &mut r);
        let mut control = McpeRandom::new(seed);
        for _ in 0..draws {
            control.genrand_int32();
        }
        assert_eq!(
            r.next_int(1 << 30),
            control.next_int(1 << 30),
            "biome {biome_id} 的树选择消耗了 {draws} 次以外的随机数"
        );
    }

    #[test]
    fn tree_selection_consumes_expected_draws() {
        use TreeKind::*;
        // 无随机消耗：Mesa / Ice / 桦木林(type=2)
        assert_draws(37, 1, 0);
        assert_draws(12, 1, 0);
        assert_draws(27, 1, 0);
        assert_eq!(select_tree(37, &mut McpeRandom::new(1)), Oak);
        assert_eq!(select_tree(12, &mut McpeRandom::new(1)), Spruce);
        assert_eq!(select_tree(27, &mut McpeRandom::new(1)), Birch);
        // 固定一次：白桦变异、针叶林 type=0、平原、热带草原、沼泽
        assert_draws(155, 2, 1);
        assert_draws(5, 2, 1);
        assert_draws(1, 2, 1);
        assert_draws(35, 2, 1);
        assert_draws(6, 2, 1);
        // 基类：nextInt(10) == 0 才是大树
        let mut probe = McpeRandom::new(0);
        let expected = if probe.next_int(10) == 0 { BigTree } else { Oak };
        assert_eq!(select_tree(0, &mut McpeRandom::new(0)), expected);
    }

    #[test]
    fn grass_selection_follows_biome() {
        use GrassKind::*;
        // 针叶林：nextInt(5)!=0 出蕨
        for seed in 0..16u32 {
            let mut r = McpeRandom::new(seed);
            let mut control = McpeRandom::new(seed);
            let kind = select_grass(5, &mut r);
            let draw = control.next_int(5);
            assert_eq!(kind, if draw != 0 { Fern } else { Grass }, "seed {seed}");
        }
        // 变异群系走基类：普通草且不抽随机数
        let mut r = McpeRandom::new(9);
        let mut control = McpeRandom::new(9);
        assert_eq!(select_grass(134, &mut r), Grass);
        assert_eq!(r.next_int(1 << 30), control.next_int(1 << 30));
    }

    #[test]
    fn flower_selection_follows_biome() {
        use crate::level::generator::blocks::{DANDELION, RED_FLOWER};
        let noises = crate::level::generator::vanilla::population::biome_surface::SurfaceNoise::new(3);
        // 沼泽：红花 data=1，不抽随机数
        let mut r = McpeRandom::new(4);
        let mut control = McpeRandom::new(4);
        assert_eq!(select_flower(6, &mut r, &noises, 0, 0), (RED_FLOWER, 1));
        assert_eq!(r.next_int(1 << 30), control.next_int(1 << 30));
        // 沼泽变异走基类：蒲公英
        assert_eq!(select_flower(134, &mut r, &noises, 0, 0), (DANDELION, 0));
        // 森林（type=0）也是基类蒲公英
        assert_eq!(select_flower(4, &mut r, &noises, 0, 0), (DANDELION, 0));
    }
}
