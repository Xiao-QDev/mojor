//! `loadChunk` 末尾的地表铺层：逐列移植 `Biome::buildSurfaceAt*`。
//!
//! 对应真源码：
//! * `Biome::_placeBedrock` / `Biome::buildSurfaceAtDefault`（`Biome.cpp`）
//! * 子类覆盖：`ExtremeHillsBiome`、`TaigaBiome`、`SwampBiome`、`MesaBiome`、
//!   `MutatedSavannaBiome`（`MutatedBiome` 直接转发给基类群系）
//!
//! 调用顺序与 `RandomLevelSource::buildSurfaces` 一致：`x` 外层、`z` 内层，
//! 每列按列内顺序消耗随机数（默认：先 `nextFloat` 算厚度，再 `nextInt(4)` 铺基岩；
//! Mesa 反过来）。`chunk` 用区块本地坐标，`world_x/world_z` 供 Mesa 的色带
//! 与柱状噪声使用（源码里传的是世界坐标 `BlockPos`）。

use crate::level::format::chunk::Chunk;
use crate::level::generator::blocks::{
    AIR, BEDROCK, DIRT, GRAVEL, GRASS, HARDENED_CLAY, ICE, PODZOL, SAND, SANDSTONE, STAINED_CLAY,
    STILL_WATER, STONE, WATER_LILY,
};
use crate::level::generator::vanilla::mcpe_noise::PerlinSimplexNoise;
use crate::level::generator::vanilla::mcpe_random::McpeRandom;

use super::biome_config::{BiomeConfig, SurfaceKind};
use super::material;

/// `Math::PI`（`Math.cpp:12`，与 `f32::consts::PI` 同值）
const MATH_PI: f32 = core::f32::consts::PI;

/// 群系级别的地表噪声状态。每张地图（种子）一份。
pub struct SurfaceNoise {
    /// 每个 `Biome` 构造函数里都会新建一份 `PerlinSimplexNoise(2345u, 1)`，
    /// 种子固定，所以全表共用一份即可。
    grass_color_noise: PerlinSimplexNoise,
    mesa: MesaNoise,
}

struct MesaNoise {
    /// `MesaBiome::clayBands`
    bands: [u8; 64],
    /// `clayBandsOffsetNoise`：`PerlinSimplexNoise(random, 1)`
    band_offset: PerlinSimplexNoise,
    /// `pillarNoise`：`PerlinSimplexNoise(random, 4)`
    pillar: PerlinSimplexNoise,
    /// `pillarRoofNoise`：`PerlinSimplexNoise(random, 1)`
    pillar_roof: PerlinSimplexNoise,
}

impl SurfaceNoise {
    /// `Biome::grassColorNoise`：所有群系都用 `PerlinSimplexNoise(2345, 1)`，
    /// 装饰阶段选花时共用这一份。
    pub fn grass_color(&self, x: f32, z: f32) -> f32 {
        self.grass_color_noise.value2d(x, z)
    }

    /// `Biome::refreshBiomes(seed)`：所有 Mesa 实例拿同一个种子，
    /// 色带与柱状噪声完全相同，因此只需要一份。
    pub fn new(seed: u32) -> Self {
        let grass_color_noise = PerlinSimplexNoise::new(2345, 1);

        // MesaBiome::refreshBiome：先生成色带（内部新建 Random(seed)），
        // 再用同一个种子新建 Random 生成柱状噪声。
        let mut band_random = McpeRandom::new(seed);
        let band_offset = PerlinSimplexNoise::from_random(&mut band_random, 1);
        let bands = generate_bands(&mut band_random);
        let mut pillar_random = McpeRandom::new(seed);
        let pillar = PerlinSimplexNoise::from_random(&mut pillar_random, 4);
        let pillar_roof = PerlinSimplexNoise::from_random(&mut pillar_random, 1);
        Self {
            grass_color_noise,
            mesa: MesaNoise {
                bands,
                band_offset,
                pillar,
                pillar_roof,
            },
        }
    }

    /// `MesaBiome::getBand`：`clayBands[(y + shift + 64) % 64]`
    fn band_at(&self, x: i32, y: i32, z: i32) -> u8 {
        let offset = self
            .mesa
            .band_offset
            .value2d(x as f32 * 0.001_953_125, z as f32 * 0.001_953_125);
        let shift = ((offset * 2.0) as f64).round_ties_even() as i32;
        self.mesa.bands[((y + shift + 64) % 64) as usize]
    }
}

/// `MesaBiome::generateBands`
fn generate_bands(random: &mut McpeRandom) -> [u8; 64] {
    use super::biome_config::{
        MESA_BROWN, MESA_HARDENED, MESA_ORANGE, MESA_RED, MESA_SILVER, MESA_WHITE, MESA_YELLOW,
    };
    let mut bands = [MESA_HARDENED; 64];

    let mut i = 0i32;
    while i < 64 {
        i += random.next_int(5) as i32 + 1;
        if i < 64 {
            bands[i as usize] = MESA_ORANGE;
        }
        i += 1;
    }

    let yellow_bands = random.next_int(4) as i32 + 2;
    for _ in 0..yellow_bands {
        let length = random.next_int(3) as i32 + 1;
        let start = random.next_int(64) as i32;
        for j in 0..length {
            if start + j < 64 {
                bands[(start + j) as usize] = MESA_YELLOW;
            }
        }
    }

    let brown_bands = random.next_int(4) as i32 + 2;
    for _ in 0..brown_bands {
        let length = random.next_int(3) as i32 + 2;
        let start = random.next_int(64) as i32;
        for j in 0..length {
            if start + j < 64 {
                bands[(start + j) as usize] = MESA_BROWN;
            }
        }
    }

    let red_bands = random.next_int(4) as i32 + 2;
    for _ in 0..red_bands {
        let length = random.next_int(3) as i32 + 1;
        let start = random.next_int(64) as i32;
        for j in 0..length {
            if start + j < 64 {
                bands[(start + j) as usize] = MESA_RED;
            }
        }
    }

    let white_bands = random.next_int(3) as i32 + 3;
    let mut position = 0i32;
    for _ in 0..white_bands {
        position += random.next_int(16) as i32 + 4;
        if position < 64 {
            bands[position as usize] = MESA_WHITE;
            if position > 1 && random.next_boolean() {
                bands[(position - 1) as usize] = MESA_SILVER;
            }
            if position < 63 && random.next_boolean() {
                bands[(position + 1) as usize] = MESA_SILVER;
            }
        }
    }
    bands
}

/// 铺层用到的 top/filler。子类在调用 `buildSurfaceAtDefault` 前会改自己的
/// `topBlock/topBlockData/fillerBlock` 成员，这里用局部值复现同样的语义。
#[derive(Clone, Copy)]
struct SurfaceMaterial {
    top: u8,
    top_data: u8,
    filler: u8,
}

impl SurfaceMaterial {
    fn of(cfg: &BiomeConfig) -> Self {
        Self {
            top: cfg.top_block,
            top_data: cfg.top_block_data,
            filler: cfg.filler_block,
        }
    }

    const fn new(top: u8, top_data: u8, filler: u8) -> Self {
        Self {
            top,
            top_data,
            filler,
        }
    }
}

/// `Biome::buildSurfaceAt` 的分派入口。
pub fn build_surface_at(
    noises: &SurfaceNoise,
    chunk: &mut Chunk,
    cfg: BiomeConfig,
    world_x: i32,
    world_z: i32,
    noise: f32,
    random: &mut McpeRandom,
) {
    let x = (world_x & 0xf) as usize;
    let z = (world_z & 0xf) as usize;
    match cfg.surface {
        SurfaceKind::Default => build_surface_at_default(
            chunk,
            &cfg,
            x,
            z,
            noise,
            random,
            SurfaceMaterial::of(&cfg),
        ),
        SurfaceKind::ExtremeHills { variant } => {
            let mut surface = SurfaceMaterial::new(GRASS, 0, DIRT);
            if !(-0.1..=0.2).contains(&noise) && variant == 2 {
                surface = SurfaceMaterial::new(GRAVEL, 0, GRAVEL);
            } else if noise > 1.0 && variant != 1 {
                surface = SurfaceMaterial::new(STONE, 0, STONE);
            }
            build_surface_at_default(chunk, &cfg, x, z, noise, random, surface)
        }
        SurfaceKind::Taiga { variant } => {
            let mut surface = SurfaceMaterial::new(GRASS, 0, DIRT);
            if variant == 1 || variant == 2 {
                if noise > 1.75 {
                    surface = SurfaceMaterial::new(DIRT, 1, DIRT);
                } else if noise > -0.95 {
                    surface = SurfaceMaterial::new(PODZOL, 0, DIRT);
                }
            }
            build_surface_at_default(chunk, &cfg, x, z, noise, random, surface)
        }
        SurfaceKind::Swamp => {
            let value = noises
                .grass_color_noise
                .value2d(world_x as f32 * 0.25, world_z as f32 * 0.25);
            if value > 0.0 {
                // `SwampBiome::buildSurfaceAt` 原样：从 y=127 往下找第一格 Air 材质，
                // 只有它正好在 y=62 时才补水/睡莲。
                // 注意正常地形 y=127 就是空气，所以循环第一轮即 break，这段实际上
                // 不会触发；test2 存档里 52.5 万个沼泽列的水面与草色噪声符号
                // 完全无关（约各占一半），与此一致。
                let mut y = 127i32;
                while y >= 0 {
                    let id = chunk.block(x, y as usize, z);
                    if id == AIR {
                        if y == 62 && id != STILL_WATER {
                            chunk.set_block(x, 62, z, STILL_WATER);
                            if value < 0.12 {
                                chunk.set_block(x, 63, z, WATER_LILY);
                            }
                        }
                        break;
                    }
                    y -= 1;
                }
            }
            build_surface_at_default(chunk, &cfg, x, z, noise, random, SurfaceMaterial::of(&cfg))
        }
        SurfaceKind::Mesa { bryce, forest } => {
            build_surface_at_mesa(noises, chunk, &cfg, world_x, world_z, noise, random, bryce, forest)
        }
        SurfaceKind::MutatedSavanna => {
            let mut surface = SurfaceMaterial::new(GRASS, 0, DIRT);
            if noise > 1.75 {
                surface = SurfaceMaterial::new(STONE, 0, STONE);
            } else if noise > -0.5 {
                surface = SurfaceMaterial::new(DIRT, 1, DIRT);
            }
            build_surface_at_default(chunk, &cfg, x, z, noise, random, surface)
        }
    }
}

/// `Biome::_placeBedrock`：0 到 `nextInt(4) + 2 - 1` 层基岩
fn place_bedrock(chunk: &mut Chunk, x: usize, z: usize, random: &mut McpeRandom) {
    let height = random.next_int(4) as i32 + 2;
    for y in 0..height {
        chunk.set_block(x, y as usize, z, BEDROCK);
    }
}

/// `Biome::buildSurfaceAtDefault`
fn build_surface_at_default(
    chunk: &mut Chunk,
    cfg: &BiomeConfig,
    x: usize,
    z: usize,
    noise: f32,
    random: &mut McpeRandom,
    surface: SurfaceMaterial,
) {
    let depth = (noise * 0.333_333_34 + 3.0 + random.next_float() * 0.25) as i32;
    place_bedrock(chunk, x, z, random);

    let mut top = surface.top;
    let mut top_data = surface.top_data;
    let mut filler = surface.filler;
    let mut run = -1i32;
    let mut y = 127i32;
    while y > 0 {
        let id = chunk.block(x, y as usize, z);
        if id == BEDROCK {
            break;
        }
        if id == AIR {
            run = -1;
        } else if id == STONE {
            if run == -1 {
                if depth <= 0 {
                    top = AIR;
                    top_data = 0;
                    filler = STONE;
                } else if (59..=64).contains(&y) {
                    top = surface.top;
                    top_data = surface.top_data;
                    filler = surface.filler;
                }
                // 水面以下且没有顶块时补水/补冰
                if y < 63 && top == AIR {
                    top = if cfg.temperature < 0.15 { ICE } else { STILL_WATER };
                    top_data = 0;
                }
                run = depth;
                if y >= 62 {
                    chunk.set_block(x, y as usize, z, top);
                    chunk.set_meta(x, y as usize, z, top_data);
                } else if y < 56 - depth {
                    top = AIR;
                    filler = STONE;
                    chunk.set_block(x, y as usize, z, GRAVEL);
                } else {
                    chunk.set_block(x, y as usize, z, filler);
                }
            } else if run > 0 {
                run -= 1;
                chunk.set_block(x, y as usize, z, filler);
                // 砂层铺完后再往下延伸一段砂岩
                if run == 0 && filler == SAND {
                    run = random.next_int(4) as i32 + (y - 63).max(0);
                    filler = SANDSTONE;
                }
            }
        }
        y -= 1;
    }
}

/// `MesaBiome::buildSurfaceAt`：整段自定义（色带 / 柱状岩 / 高地草皮）
#[allow(clippy::too_many_arguments)]
fn build_surface_at_mesa(
    noises: &SurfaceNoise,
    chunk: &mut Chunk,
    cfg: &BiomeConfig,
    world_x: i32,
    world_z: i32,
    noise: f32,
    random: &mut McpeRandom,
    bryce: bool,
    forest: bool,
) {
    let x = (world_x & 0xf) as usize;
    let z = (world_z & 0xf) as usize;
    place_bedrock(chunk, x, z, random);

    // 柱状岩：只有 bryce 变体（id 165）才有
    let mut pillar_top = 0.0f32;
    if bryce {
        let fx = world_x as f32;
        let fz = world_z as f32;
        let pillar = noise
            .abs()
            .min(noises.mesa.pillar.value2d(fx * 0.1, fz * 0.1));
        if pillar > 0.0 {
            let roof = noises
                .mesa
                .pillar_roof
                .value2d(fx * 0.001_953_125, fz * 0.001_953_125);
            let height = pillar * pillar * 35.5;
            let cap = (roof.abs() * 50.0).ceil() + 14.0;
            pillar_top = height.min(cap) + 64.0;
        }
    }
    let pillar_y = pillar_top as i32;

    let mut filler = cfg.filler_block;
    let mut run = -1i32;
    let mut layers = 0i32;
    let mut under_top = false;
    let depth = (noise * 0.333_333_34 + 3.0 + random.next_float() * 0.25) as i32;
    let coarse = (noise * MATH_PI).cos() > 0.5;

    let mut y = 127i32;
    loop {
        let mut id = chunk.block(x, y as usize, z);
        if id == BEDROCK {
            break;
        }
        // 柱状岩范围内的空气与水都变成石头
        if (id == AIR || material::is_water(id)) && y < pillar_y {
            chunk.set_block(x, y as usize, z, STONE);
            id = STONE;
        }
        if id == AIR {
            run = -1;
        } else if id == STONE {
            if run == -1 {
                under_top = false;
                if depth <= 0 {
                    filler = STONE;
                } else if (59..=64).contains(&y) {
                    filler = cfg.filler_block;
                }
                run = depth + (y - 63).max(0);
                if y < 62 {
                    chunk.set_block(x, y as usize, z, filler);
                    if filler == STAINED_CLAY {
                        chunk.set_meta(x, y as usize, z, super::biome_config::MESA_ORANGE);
                    }
                } else if forest && y > 86 + depth * 2 {
                    if coarse {
                        chunk.set_block(x, y as usize, z, DIRT);
                        chunk.set_meta(x, y as usize, z, 1);
                    } else {
                        chunk.set_block(x, y as usize, z, GRASS);
                    }
                } else if y <= 66 + depth {
                    chunk.set_block(x, y as usize, z, cfg.top_block);
                    chunk.set_meta(x, y as usize, z, cfg.top_block_data);
                    under_top = true;
                } else {
                    let band = if !(64..=127).contains(&y) {
                        super::biome_config::MESA_ORANGE
                    } else if !coarse {
                        noises.band_at(world_x, y, world_z)
                    } else {
                        super::biome_config::MESA_HARDENED
                    };
                    write_band(chunk, x, y, z, band);
                    layers += 1;
                }
            } else if run > 0 {
                run -= 1;
                if under_top {
                    chunk.set_block(x, y as usize, z, STAINED_CLAY);
                    chunk.set_meta(x, y as usize, z, super::biome_config::MESA_ORANGE);
                } else {
                    let band = noises.band_at(world_x, y, world_z);
                    write_band(chunk, x, y, z, band);
                    layers += 1;
                }
            }
        }
        y -= 1;
        if layers > 14 || y == 0 {
            break;
        }
    }
}

/// `band < 16` 时是染色黏土（data=band），否则是硬化黏土
fn write_band(chunk: &mut Chunk, x: usize, y: i32, z: usize, band: u8) {
    let index = y as usize;
    if band < 16 {
        chunk.set_block(x, index, z, STAINED_CLAY);
        chunk.set_meta(x, index, z, band);
    } else {
        chunk.set_block(x, index, z, HARDENED_CLAY);
    }
}

#[cfg(test)]
mod tests {
    use super::super::biome_config;
    use super::*;
    use crate::level::generator::blocks::SNOW_BLOCK;

    const SEED: u32 = 3_388_882_364;

    fn stone_chunk(top: i32) -> Chunk {
        let mut chunk = Chunk::empty(0, 0);
        for y in 1..=top as usize {
            for x in 0..16 {
                for z in 0..16 {
                    chunk.set_block(x, y, z, STONE);
                }
            }
        }
        chunk
    }

    /// 与 `random` 同一状态重放：先 nextFloat（厚度）再 nextInt(4)（基岩）
    fn replay_default(random: &mut McpeRandom) -> (i32, i32) {
        let depth = (0.5f32 * 0.333_333_34 + 3.0 + random.next_float() * 0.25) as i32;
        let bedrock = random.next_int(4) as i32 + 2;
        (depth, bedrock)
    }

    #[test]
    fn default_places_grass_dirt_and_bedrock() {
        let noises = SurfaceNoise::new(SEED);
        let cfg = biome_config::get(1);
        let mut chunk = stone_chunk(70);
        let mut random = McpeRandom::new(12345);
        let mut probe = random.clone();
        build_surface_at(&noises, &mut chunk, cfg, 3, 5, 0.5, &mut random);
        let (depth, bedrock) = replay_default(&mut probe);

        for y in 0..bedrock {
            assert_eq!(chunk.block(3, y as usize, 5), BEDROCK, "基岩 y={y}");
        }
        assert_ne!(chunk.block(3, bedrock as usize, 5), BEDROCK, "基岩层数");
        assert_eq!(chunk.block(3, 70, 5), GRASS, "地表");
        assert_eq!(chunk.meta(3, 70, 5), 0);
        // 地表以下 thickness-1 层泥土（run 从 depth 开始递减）
        for y in (70 - depth) as usize..70 {
            assert_eq!(chunk.block(3, y, 5), DIRT, "泥土 y={y}");
        }
        assert_eq!(chunk.block(3, (70 - depth - 1) as usize, 5), STONE);
        // 两次随机数用完，状态一致
        assert_eq!(random.genrand_int32(), probe.genrand_int32());
    }

    #[test]
    fn desert_sand_extends_into_sandstone() {
        let noises = SurfaceNoise::new(SEED);
        let cfg = biome_config::get(2);
        let mut chunk = stone_chunk(70);
        let mut random = McpeRandom::new(777);
        build_surface_at(&noises, &mut chunk, cfg, 0, 0, 0.5, &mut random);
        // noise 0.5 → depth 恒为 3
        assert_eq!(chunk.block(0, 70, 0), SAND);
        assert_eq!(chunk.block(0, 69, 0), SAND);
        assert_eq!(chunk.block(0, 68, 0), SAND);
        assert_eq!(chunk.block(0, 67, 0), SAND);
        // 砂层结束 → nextInt(4) + max(0, 67-63) = 4..7 层砂岩
        assert_eq!(chunk.block(0, 66, 0), SANDSTONE);
        assert_eq!(chunk.block(0, 63, 0), SANDSTONE);
        assert_eq!(chunk.block(0, 59, 0), STONE);
    }

    #[test]
    fn swamp_branch_is_noop_on_normal_terrain() {
        let noises = SurfaceNoise::new(SEED);
        let cfg = biome_config::get(6);
        let mut chunk = stone_chunk(61);
        let mut random = McpeRandom::new(1);
        // 世界坐标 (50, -29) → 草色噪声参数 (12.5, -7.25)，值约 0.0936（>0 且 <0.12）
        build_surface_at(&noises, &mut chunk, cfg, 50, -29, 0.0, &mut random);
        // 正常地形 y=127 就是空气，源码里的循环第一轮即 break
        assert_eq!(chunk.block(2, 62, 3), AIR);
        assert_eq!(chunk.block(2, 63, 3), AIR);
        // 默认铺层：y=61 是 filler，往下再铺 depth 层泥土
        assert_eq!(chunk.block(2, 61, 3), DIRT);
        assert_eq!(chunk.block(2, 58, 3), DIRT);
        assert_eq!(chunk.block(2, 57, 3), STONE);
    }

    #[test]
    fn swamp_branch_fills_water_when_first_air_is_62() {
        let noises = SurfaceNoise::new(SEED);
        let cfg = biome_config::get(6);
        // 人为构造「第一格空气在 y=62」的列：63..127 全是石头
        let mut chunk = stone_chunk(61);
        for y in 63..=127usize {
            chunk.set_block(2, y, 3, STONE);
        }
        let mut random = McpeRandom::new(2);
        build_surface_at(&noises, &mut chunk, cfg, 50, -29, 0.0, &mut random);
        assert_eq!(chunk.block(2, 62, 3), STILL_WATER);
        assert_eq!(chunk.block(2, 63, 3), WATER_LILY);
    }

    #[test]
    fn extreme_hills_gravel_and_grass() {
        let noises = SurfaceNoise::new(SEED);
        // variant 2 + noise 超出 [-0.1, 0.2] → 砂砾
        for (id, noise, expect, filler_expect) in [
            (131u8, 0.5f32, GRAVEL, GRAVEL),
            (131, -0.5, GRAVEL, GRAVEL),
            (34, 1.5, GRASS, DIRT),
            (3, 0.0, GRASS, DIRT),
        ] {
            let cfg = biome_config::get(id);
            let mut chunk = stone_chunk(70);
            let mut random = McpeRandom::new(9);
            build_surface_at(&noises, &mut chunk, cfg, 1, 1, noise, &mut random);
            assert_eq!(chunk.block(1, 70, 1), expect, "id {id} noise {noise}");
            assert_eq!(chunk.block(1, 69, 1), filler_expect, "id {id} noise {noise}");
        }
    }

    #[test]
    fn taiga_and_savanna_surface_rules() {
        let noises = SurfaceNoise::new(SEED);
        // Mega Taiga（type=1）：>1.75 粗土，>-0.95 灰化土，其余草
        let cases = [
            (32u8, 2.0f32, DIRT, 1u8),
            (32, 0.0, PODZOL, 0),
            (32, -1.0, GRASS, 0),
            (5, 0.0, GRASS, 0), // type=0 不参与覆盖
            (163, 0.0, DIRT, 1), // 变异热带草原
            (163, -1.0, GRASS, 0),
        ];
        for (id, noise, block, data) in cases {
            let cfg = biome_config::get(id);
            let mut chunk = stone_chunk(70);
            let mut random = McpeRandom::new(3);
            build_surface_at(&noises, &mut chunk, cfg, 2, 4, noise, &mut random);
            assert_eq!(chunk.block(2, 70, 4), block, "id {id} noise {noise}");
            assert_eq!(chunk.meta(2, 70, 4), data, "id {id} noise {noise}");
        }
    }

    #[test]
    fn ice_biome_uses_snow_top_and_ice_liquid() {
        let noises = SurfaceNoise::new(SEED);
        // 冰刺平原：top = snow block
        let cfg = biome_config::get(140);
        let mut chunk = stone_chunk(70);
        let mut random = McpeRandom::new(4);
        build_surface_at(&noises, &mut chunk, cfg, 5, 5, 0.0, &mut random);
        assert_eq!(chunk.block(5, 70, 5), SNOW_BLOCK);

        // needsLiquid 分支：depth<=0 时顶块变空气，温度 <0.15 结冰（只在 y=62 可见）
        let cfg = biome_config::get(12); // 温度 0.0
        let mut chunk = stone_chunk(62);
        let mut random = McpeRandom::new(5);
        build_surface_at(&noises, &mut chunk, cfg, 6, 6, -20.0, &mut random);
        assert_eq!(chunk.block(6, 62, 6), ICE);
    }

    #[test]
    fn mesa_bands_match_source() {
        let noises = SurfaceNoise::new(SEED);
        assert_eq!(
            noises.mesa.bands,
            [
                16, 1, 16, 16, 16, 16, 16, 0, 16, 14, 16, 4, 16, 0, 8, 16, 16, 14, 14, 4, 16, 12,
                12, 12, 12, 8, 0, 8, 16, 1, 16, 8, 0, 8, 12, 12, 16, 16, 16, 1, 16, 16, 16, 12, 14,
                14, 12, 16, 16, 16, 14, 16, 1, 16, 16, 16, 16, 1, 16, 1, 16, 1, 16, 12
            ]
        );
        assert_eq!(noises.band_at(880, 64, 848), 1);
        assert_eq!(noises.band_at(880, 65, 848), 16);
        assert_eq!(noises.band_at(880, 70, 848), 0);
        assert_eq!(noises.band_at(880, 72, 848), 14);
        assert_eq!(
            noises.mesa.pillar.value2d(88.0, 84.8).to_bits(),
            0xbf5a_5542
        );
        assert_eq!(
            noises
                .mesa
                .pillar_roof
                .value2d(1.718_75, 1.656_25)
                .to_bits(),
            0xbd63_4171
        );
    }

    #[test]
    fn mesa_layers_follow_band_rules() {
        let noises = SurfaceNoise::new(SEED);
        let cfg = biome_config::get(37); // bryce=false, forest=false
        let mut chunk = stone_chunk(90);
        let mut random = McpeRandom::new(7);
        let mut probe = random.clone();
        build_surface_at(&noises, &mut chunk, cfg, 880, 848, 0.5, &mut random);

        // Mesa 先铺基岩再算厚度
        let bedrock = probe.next_int(4) as i32 + 2;
        let depth = (0.5f32 * 0.333_333_34 + 3.0 + probe.next_float() * 0.25) as i32;
        assert_eq!(depth, 3);
        for y in 0..bedrock {
            assert_eq!(chunk.block(0, y as usize, 0), BEDROCK);
        }
        // y > 66+depth → 色带层；15 层后停止（layers > 14）
        for y in 76..=90 {
            let id = chunk.block(0, y, 0);
            assert!(
                id == STAINED_CLAY || id == crate::level::generator::blocks::HARDENED_CLAY,
                "y={y} id={id}"
            );
        }
        assert_eq!(chunk.block(0, 75, 0), STONE);
        assert_eq!(random.genrand_int32(), probe.genrand_int32());
    }

    #[test]
    fn mesa_forest_puts_sand_top() {
        let noises = SurfaceNoise::new(SEED);
        let cfg = biome_config::get(38); // forest=true
        let mut chunk = stone_chunk(66);
        let mut random = McpeRandom::new(11);
        build_surface_at(&noises, &mut chunk, cfg, 0, 0, 0.5, &mut random);
        // y <= 66+depth(3) → 砂岩顶（sand data 1）
        assert_eq!(chunk.block(0, 66, 0), SAND);
        assert_eq!(chunk.meta(0, 66, 0), 1);
        // underTop 段是橙色染色黏土
        assert_eq!(chunk.block(0, 65, 0), STAINED_CLAY);
        assert_eq!(chunk.meta(0, 65, 0), super::super::biome_config::MESA_ORANGE);
        assert_eq!(chunk.block(0, 60, 0), STAINED_CLAY);
    }

    #[test]
    fn mesa_bryce_fills_pillars() {
        let noises = SurfaceNoise::new(SEED);
        // 找一个柱状噪声为正的列
        let mut found = None;
        for x in 0..16i32 {
            for z in 0..16i32 {
                let v = noises.mesa.pillar.value2d(x as f32 * 0.1, z as f32 * 0.1);
                if v > 0.2 {
                    found = Some((x, z));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        let (bx, bz) = found.expect("需要一个正的柱状噪声列");

        let run = |id: u8| {
            let cfg = biome_config::get(id);
            let mut chunk = Chunk::empty(0, 0);
            for y in 1..=50usize {
                chunk.set_block(bx as usize, y, bz as usize, STONE);
            }
            let mut random = McpeRandom::new(13);
            build_surface_at(&noises, &mut chunk, cfg, bx, bz, 1.0, &mut random);
            chunk
        };
        // 无柱状岩时 y=55..63 仍是空气；有柱状岩时被填成石头/黏土
        assert_eq!(run(37).block(bx as usize, 60, bz as usize), AIR);
        assert_ne!(run(165).block(bx as usize, 60, bz as usize), AIR);
    }
}
