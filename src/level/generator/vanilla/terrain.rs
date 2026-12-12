// 地形生成器：忠实还原 MCPE 0.14.3 地形 = JE 1.6.4 ChunkProviderGenerate
// 高度场用 5×17×5 网格（世界高 128），密度公式见 example/mcpe_reader/je164.py
use crate::level::generator::biome;
use crate::level::generator::genlayer::BiomeGen;
use crate::level::generator::blocks::{AIR, STILL_WATER, STONE};
use crate::level::generator::mcpe_noise::NoiseStack;
use crate::level::generator::world::GenWorld;

use super::mcpe_random::McpeRandom;
use super::population::decorator::DecoState;
use super::population::{biome_config, biome_surface};

pub const SEA_LEVEL: i32 = 62;
pub const BEDROCK_DEPTH: i32 = 5;

// JE 1.6.4 的 scale 三元组（aet.java:217-223）
const S_MAIN: (f32, f32, f32) = (684.412 / 80.0, 684.412 / 160.0, 684.412 / 80.0);
// MCPE 的 lperlinNoise1 用 yScale 855.515，lperlinNoise2 用 684.412（不对称）
const S_MIN: (f32, f32, f32) = (684.412, 855.515, 684.412);
const S_MAX: (f32, f32, f32) = (684.412, 684.412, 684.412);
// MCPE 的 depthNoise 走 2D 快速路径（ySize==1），只用到 x/z scale
const S_DEPTH: (f32, f32, f32) = (200.0, 1.0, 200.0);

/// `RandomLevelSource` 构造函数里预计算的 5×5 双线性权重
fn biome_weights() -> [[f32; 5]; 5] {
    let mut w = [[0.0f32; 5]; 5];
    for i in -2i32..=2 {
        for j in -2i32..=2 {
            w[(i + 2) as usize][(j + 2) as usize] =
                10.0 / (((i * i + j * j) as f32) + 0.2).sqrt();
        }
    }
    w
}

/// biome 的 depth / scale：直接取 `biome_config`（MCPE `initBiomes` 的 `HEIGHTS_*`）
fn biome_de(id: u8) -> (f32, f32) {
    let cfg = biome_config::get(id);
    (cfg.depth, cfg.scale)
}

pub struct TerrainGenerator {
    seed: u32,
    stack: NoiseStack,
    biomes: BiomeGen,
    /// `data.random`：按 `x * 341872712 + z * 132899541` 播种，地表层唯一随机源
    random: McpeRandom,
    /// 群系级地表噪声（沼泽草色噪声、Mesa 色带与柱状岩）
    surface_noise: biome_surface::SurfaceNoise,
    /// 跨区块保留的装饰器状态（Plains/Sunflower 的花/草数量）
    deco_state: DecoState,
    /// `MineshaftFeature::cachedStructures`：候选起点缓存
    /// 起点只依赖坐标与种子，缓存只是避免相邻区块重复递归生成
    mineshaft_starts: std::collections::HashMap<
        (i32, i32),
        Option<super::population::structures::mineshaft::Start>,
    >,
    /// `VillageFeature::cachedStructures`：候选村庄缓存（含“无结构”负结果）
    villages: std::collections::HashMap<
        (i32, i32),
        Option<super::population::structures::village::Village>,
    >,
    /// `RandomScatteredLargeFeature::cachedStructures`：金字塔/女巫小屋缓存
    scattered_starts: std::collections::HashMap<
        (i32, i32),
        Option<super::population::structures::scattered::Start>,
    >,
    /// `StrongholdFeature::cachedStructures`：要塞起点缓存
    stronghold_starts: std::collections::HashMap<
        (i32, i32),
        Option<super::population::structures::stronghold::Start>,
    >,
    /// `StrongholdFeature::strongholds` + `strongholdsCalculated`
    strongholds: super::population::structures::stronghold::Positions,
}

// biome 链内部有可变随机状态，clone 时重建一份而不是共享
impl Clone for TerrainGenerator {
    fn clone(&self) -> Self {
        Self {
            seed: self.seed,
            stack: self.stack.clone(),
            biomes: BiomeGen::new(self.seed as i64),
            random: self.random.clone(),
            surface_noise: biome_surface::SurfaceNoise::new(self.seed),
            deco_state: self.deco_state.clone(),
            // 结构缓存只是省重复计算，克隆时清空即可
            mineshaft_starts: std::collections::HashMap::new(),
            villages: std::collections::HashMap::new(),
            scattered_starts: std::collections::HashMap::new(),
            stronghold_starts: std::collections::HashMap::new(),
            strongholds: None,
        }
    }
}

impl TerrainGenerator {
    pub fn new(seed: u32) -> Self {
        let stack = NoiseStack::new(seed);
        // biome 改由 GenLayer 链生成（对齐 MCPE 0.14.3），不再用 Nukkit 噪声选择器
        let biomes = BiomeGen::new(seed as i64);
        Self {
            seed,
            stack,
            biomes,
            random: McpeRandom::new(seed),
            surface_noise: biome_surface::SurfaceNoise::new(seed),
            deco_state: DecoState::default(),
            mineshaft_starts: std::collections::HashMap::new(),
            villages: std::collections::HashMap::new(),
            scattered_starts: std::collections::HashMap::new(),
            stronghold_starts: std::collections::HashMap::new(),
            strongholds: None,
        }
    }

    fn pick_biome(&self, x: i32, z: i32) -> u8 {
        self.biomes.biome_at(x, z)
    }

    /// `RandomLevelSource::loadChunk`：`data.random.setSeed(xSeed + zSeed)`，
    /// 两个 `unsigned int` 乘法都按 u32 回绕，且**不**混入世界种子。
    fn chunk_seed(&self, chunk_x: i32, chunk_z: i32) -> u32 {
        (chunk_x as u32)
            .wrapping_mul(341_872_712)
            .wrapping_add((chunk_z as u32).wrapping_mul(132_899_541))
    }

    /// 5×5 网格点的 biome 加权 depth/scale（`getHeights` 的列循环前半段）
    ///
    /// 真源码只累加 3×3 邻域（offsetX/offsetZ 取 -1..1），且全部是 f32 运算。
    fn biome_grid(&self, bio: &[[u8; 10]; 10]) -> ([[f32; 5]; 5], [[f32; 5]; 5]) {
        let kern = biome_weights();
        let mut dm = [[0.0f32; 5]; 5];
        let mut em = [[0.0f32; 5]; 5];
        for i in 0..5usize {
            for j in 0..5usize {
                let (center_depth, _) = biome_de(bio[i + 2][j + 2]);
                let (mut se, mut sd, mut sw) = (0.0f32, 0.0f32, 0.0f32);
                for dx in -1i32..=1 {
                    for dz in -1i32..=1 {
                        let (d, e) = biome_de(
                            bio[(i as i32 + dx + 2) as usize][(j as i32 + dz + 2) as usize],
                        );
                        let mut w = kern[(dx + 2) as usize][(dz + 2) as usize] / (d + 2.0);
                        if d > center_depth {
                            w /= 2.0;
                        }
                        se += e * w;
                        sd += d * w;
                        sw += w;
                    }
                }
                em[i][j] = se / sw * 0.9 + 0.1;
                dm[i][j] = (sd / sw * 4.0 - 1.0) / 8.0;
            }
        }
        (dm, em)
    }

    pub fn generate_chunk(&mut self, world: &mut GenWorld, chunk_x: i32, chunk_z: i32) {
        self.random.set_seed(self.chunk_seed(chunk_x, chunk_z));
        // 4 格分辨率 biome（`fillRawBiomeData`，未经 VoronoiZoom），覆盖 -2..+7
        let bio = self.biomes.raw_biomes(chunk_x, chunk_z);
        self.build_chunk(world, chunk_x, chunk_z, &bio);
    }

    /// 用给定 4 格分辨率 biome 生成区块（biome 由外部提供时用，便于定点验证）
    pub(crate) fn build_chunk(
        &mut self,
        world: &mut GenWorld,
        chunk_x: i32,
        chunk_z: i32,
        bio: &[[u8; 10]; 10],
    ) {
        self.random.set_seed(self.chunk_seed(chunk_x, chunk_z));
        let base_x = chunk_x * 16;
        let base_z = chunk_z * 16;
        let dens = self.height_density(chunk_x, chunk_z, bio);

        // surface 噪声（`perlinNoise2->getRegion`）：16×16 区域、块坐标 /16
        let surf = self
            .stack
            .surface
            .region2d((base_x as f32, base_z as f32), 16, 16, (1.0 / 16.0, 1.0 / 16.0));

        let Some(chunk) = world.chunk_mut(chunk_x, chunk_z) else {
            return;
        };

        // biome 存每 block 的精确值（GenLayer 链是逐 block 的），4 格数组只用于密度插值
        for z in 0..16usize {
            for x in 0..16usize {
                let b = self.pick_biome(base_x + x as i32, base_z + z as i32);
                let color = biome::biome(b).color;
                chunk.set_biome(x, z, b, color);
            }
        }

        // `prepareHeights`：三线性插值用增量步进（f32），与源码逐位一致
        for xc in 0..4usize {
            for zc in 0..4usize {
                let p00 = dens[xc * 5 + zc];
                let p01 = dens[xc * 5 + zc + 1];
                let p10 = dens[(xc + 1) * 5 + zc];
                let p11 = dens[(xc + 1) * 5 + zc + 1];
                for yc in 0..16usize {
                    let (mut d00, mut d01, mut d10, mut d11) =
                        (p00[yc], p01[yc], p10[yc], p11[yc]);
                    let s00 = (p00[yc + 1] - d00) * 0.125;
                    let s01 = (p01[yc + 1] - d01) * 0.125;
                    let s10 = (p10[yc + 1] - d10) * 0.125;
                    let s11 = (p11[yc + 1] - d11) * 0.125;
                    for j in (1..=8usize).rev() {
                        let y = yc * 8 + 8 - j;
                        let mut at_z0 = d00;
                        let mut at_z1 = d01;
                        let x_step0 = (d10 - d00) * 0.25;
                        let x_step1 = (d11 - d01) * 0.25;
                        for k in 0..4usize {
                            let z_step = (at_z1 - at_z0) * 0.25;
                            let mut density = at_z0 - z_step;
                            let x = xc * 4 + k;
                            for l in 0..4usize {
                                density += z_step;
                                let z = zc * 4 + l;
                                let id = if density > 0.0 {
                                    STONE
                                } else if y < 63 {
                                    STILL_WATER
                                } else {
                                    AIR
                                };
                                chunk.set_block(x, y, z, id);
                            }
                            at_z0 += x_step0;
                            at_z1 += x_step1;
                        }
                        d00 += s00;
                        d01 += s01;
                        d10 += s10;
                        d11 += s11;
                    }
                }
            }
        }

        // 表面层（`Biome::buildSurfaceAt`）：x 外层、z 内层，逐列消耗 `data.random`
        for x in 0..16usize {
            for z in 0..16usize {
                let cfg = biome_config::get(chunk.biome_id(x, z));
                biome_surface::build_surface_at(
                    &self.surface_noise,
                    chunk,
                    cfg,
                    base_x + x as i32,
                    base_z + z as i32,
                    surf[x * 16 + z],
                    &mut self.random,
                );
            }
        }

        // `data.caveFeature.apply(...)`：用世界种子派生，与地表 random 无关
        super::population::large_cave::apply(chunk, self.seed);
        // `loadChunk` 末尾 recalcHeightmap：postProcess 期间读到的就是这份快照
        super::population::recalc_heightmap(chunk);
    }

    /// `RandomLevelSource::getHeights`：5×17×5 密度场（全 f32，逐行照抄）
    fn height_density(
        &self,
        chunk_x: i32,
        chunk_z: i32,
        bio: &[[u8; 10]; 10],
    ) -> [[f32; 17]; 25] {
        let (dm, em) = self.biome_grid(bio);
        let pos = (chunk_x as f32 * 4.0, 0.0, chunk_z as f32 * 4.0);
        let min_l = self.stack.min_limit.get_region(pos, 5, 17, 5, S_MIN);
        let max_l = self.stack.max_limit.get_region(pos, 5, 17, 5, S_MAX);
        let main_n = self.stack.main_noise.get_region(pos, 5, 17, 5, S_MAIN);
        let depth_n = self.stack.depth_noise.get_region(pos, 5, 1, 5, S_DEPTH);

        let mut dens = [[0.0f32; 17]; 25];
        for i in 0..5usize {
            for j in 0..5usize {
                let idx = i * 5 + j;
                let mut depth_noise_value = depth_n[idx] / 8000.0;
                if depth_noise_value < 0.0 {
                    depth_noise_value = -depth_noise_value * 0.3;
                }
                depth_noise_value = depth_noise_value * 3.0 - 2.0;
                if depth_noise_value < 0.0 {
                    depth_noise_value /= 2.0;
                    if depth_noise_value < -1.0 {
                        depth_noise_value = -1.0;
                    }
                    depth_noise_value /= 1.4;
                    depth_noise_value /= 2.0;
                } else {
                    if depth_noise_value > 1.0 {
                        depth_noise_value = 1.0;
                    }
                    depth_noise_value /= 8.0;
                }
                let mut height = dm[i][j];
                height += depth_noise_value * 0.2;
                height = height * 8.5 / 8.0;
                let base_height = 8.5 + height * 4.0;
                let scale = em[i][j];
                for k in 0..17usize {
                    let mut offset = (k as f32 - base_height) * 12.0 / scale;
                    if offset < 0.0 {
                        offset *= 4.0;
                    }
                    let low = min_l[idx * 17 + k] / 256.0;
                    let high = max_l[idx * 17 + k] / 512.0;
                    let blend = (main_n[idx * 17 + k] / 10.0 + 1.0) / 2.0;
                    let mut density = if blend < 0.0 {
                        low
                    } else if blend > 1.0 {
                        high
                    } else {
                        low + (high - low) * blend
                    };
                    density -= offset;
                    if k > 13 {
                        let slide = (k as f32 - 13.0) / 3.0;
                        density = density * (1.0 - slide) + -10.0 * slide;
                    }
                    dens[idx][k] = density;
                }
            }
        }
        dens
    }

    pub fn populate_chunk(&mut self, world: &mut GenWorld, chunk_x: i32, chunk_z: i32) {
        // `RandomLevelSource::postProcess`：湖泊在装饰最前面
        super::population::lake::apply(world, chunk_x, chunk_z, self.seed);

        // 结构：apply 只在 ±8 区块建候选起点（每个位置按坐标重新播种），
        // postProcess 才真正写方块；两者都只落当前区块的列框内。
        super::population::structures::village::prepare(
            &mut self.villages,
            &self.biomes,
            self.seed,
            chunk_x,
            chunk_z,
        );
        super::population::structures::mineshaft::prepare(
            &mut self.mineshaft_starts,
            self.seed,
            chunk_x,
            chunk_z,
            |x, z| self.biomes.biome_at(x, z),
        );
        super::population::structures::stronghold::prepare(
            &mut self.stronghold_starts,
            &mut self.strongholds,
            &self.biomes,
            self.seed,
            chunk_x,
            chunk_z,
        );
        super::population::structures::scattered::prepare(
            &mut self.scattered_starts,
            &self.biomes,
            self.seed,
            chunk_x,
            chunk_z,
        );
        // 结构 postProcess 与地牢共用同一条随机流（源码 378-397 行）
        let mut structure_rng = McpeRandom::new(super::population::post_process_seed(
            self.seed, chunk_x, chunk_z,
        ));
        super::population::structures::village::post_process(
            world,
            &mut structure_rng,
            chunk_x,
            chunk_z,
            &mut self.villages,
        );
        super::population::structures::mineshaft::post_process(
            world,
            &mut structure_rng,
            chunk_x,
            chunk_z,
            &self.mineshaft_starts,
        );
        super::population::structures::stronghold::post_process(
            world,
            &mut structure_rng,
            chunk_x,
            chunk_z,
            &mut self.stronghold_starts,
        );
        super::population::structures::scattered::post_process(
            world,
            &mut structure_rng,
            chunk_x,
            chunk_z,
            &mut self.scattered_starts,
        );
        super::population::structures::monster_room::dungeons(
            world,
            &mut structure_rng,
            chunk_x << 4,
            chunk_z << 4,
        );
        // 结冰在 biome.decorate 之前（源码顺序，且不消耗随机数）
        super::population::water::freeze(world, chunk_x, chunk_z);
        let mut liquid_queue = super::population::liquid::TickQueue::new();

        // `BiomeDecorator::decorateOres`：源码在 decorate 前重新 setSeed，
        // 与湖泊同一个初始种子，所以这里新建一个随机源。Mesa 系群系额外补金矿。
        let biome_id = world.biome((chunk_x << 4) + 15, (chunk_z << 4) + 15);
        let mut decorate_random = McpeRandom::new(super::population::post_process_seed(
            self.seed, chunk_x, chunk_z,
        ));
        super::population::decorator::decorate(
            world,
            &mut decorate_random,
            (chunk_x << 4, 0, chunk_z << 4),
            biome_id,
            &self.surface_noise,
            &mut self.deco_state,
            &mut liquid_queue,
        );

        // `_fixWaterAlongEdges`：装饰完成后再修边界水，然后统一跑液体 tick
        super::population::water::fix_water_along_edges(
            world,
            chunk_x,
            chunk_z,
            &mut decorate_random,
            &mut liquid_queue,
        );
        super::population::liquid::tick_all(world, &mut liquid_queue);
        // `Seasons::postProcess`：装饰完成后在最上方铺雪层
        super::population::seasons::post_process(world, chunk_x, chunk_z, self.seed);
    }
}

/// 与存档比对脚本的 CLEAN 掩码完全一致：只算地形实心方块，
/// 排除水/冰/植被/树，否则「水面高度 62」会把统计抬起来（原口径不可比）。
#[cfg(test)]
fn is_clean_ground(id: u8) -> bool {
    matches!(
        id,
        1 | 2 | 3 | 12 | 13 | 24 | 80 | 82 | 96 | 110 | 159 | 161 | 172 | 243
    )
}

#[cfg(test)]
fn ground_top(chunk: &crate::level::format::chunk::Chunk, x: usize, z: usize) -> i32 {
    (0..crate::level::format::chunk::CHUNK_HEIGHT)
        .rev()
        .find(|y| is_clean_ground(chunk.block(x, *y, z)))
        .map(|y| y as i32)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::{CHUNK_HEIGHT, CHUNK_WIDTH, Chunk};
    use crate::level::generator::blocks::{
        AIR, BEDROCK, COAL_ORE, DIAMOND_ORE, IRON_ORE, LEAVES, LOG, STILL_WATER, STONE, WATER,
    };
    use crate::level::generator::{Generator, world::GenWorld};

    fn build(seed: u32, chunk_x: i32, chunk_z: i32) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                chunks.insert(
                    (chunk_x + dx, chunk_z + dz),
                    Chunk::empty(chunk_x + dx, chunk_z + dz),
                );
            }
        }
        let mut generator = Generator::terrain(seed);
        {
            let mut world = GenWorld::new(&mut chunks);
            for dx in -1..=1 {
                for dz in -1..=1 {
                    generator.generate_chunk(&mut world, chunk_x + dx, chunk_z + dz);
                }
            }
            generator.populate_chunk(&mut world, chunk_x, chunk_z);
        }
        chunks
    }

    fn center(chunks: &HashMap<(i32, i32), Chunk>) -> &Chunk {
        chunks.get(&(0, 0)).expect("中心区块")
    }

    fn at(chunks: &HashMap<(i32, i32), Chunk>, chunk_x: i32, chunk_z: i32) -> &Chunk {
        chunks.get(&(chunk_x, chunk_z)).expect("区块")
    }

    fn column_top(chunk: &Chunk, x: usize, z: usize) -> usize {
        (0..CHUNK_HEIGHT)
            .rev()
            .find(|y| chunk.block(x, *y, z) != AIR)
            .unwrap()
    }


    // 同种子两次生成结果必须一模一样
    #[test]
    fn deterministic_for_same_seed() {
        let a = build(1337, 0, 0);
        let b = build(1337, 0, 0);
        let (a, b) = (center(&a), center(&b));
        for y in 0..CHUNK_HEIGHT {
            for x in 0..CHUNK_WIDTH {
                for z in 0..CHUNK_WIDTH {
                    assert_eq!(a.block(x, y, z), b.block(x, y, z), "{x},{y},{z}");
                }
            }
        }
    }

    // 最底层一定是基岩
    #[test]
    fn bedrock_fills_bottom() {
        let chunks = build(7, 0, 0);
        let chunk = center(&chunks);
        for x in 0..CHUNK_WIDTH {
            for z in 0..CHUNK_WIDTH {
                assert_eq!(chunk.block(x, 0, z), BEDROCK);
            }
        }
        let mut count = 0;
        for y in 1..=BEDROCK_DEPTH as usize {
            for x in 0..CHUNK_WIDTH {
                for z in 0..CHUNK_WIDTH {
                    if chunk.block(x, y, z) == BEDROCK {
                        count += 1;
                    }
                }
            }
        }
        assert!(count > 100, "基岩太少: {count}");
    }

    // 大范围上要同时有海洋和陆地 高度差不能太小
    // 注：地形密度算法已与真实存档对齐（RMSE 2.47），但 biome 仍用 Nukkit 的
    // pick_biome 近似，不产生海洋。等 GenLayer 实现后恢复。
    #[test]
    #[ignore = "等待 GenLayer biome 实现（pick_biome 不产生海洋）"]
    fn has_ocean_land_and_relief() {
        let mut min = i32::MAX;
        let mut max = i32::MIN;
        let mut water = 0;
        for cx in -4..=4 {
            let chunks = build(1337, cx, 0);
            let chunk = at(&chunks, cx, 0);
            for x in 0..CHUNK_WIDTH {
                for z in 0..CHUNK_WIDTH {
                    let top = column_top(chunk, x, z) as i32;
                    min = min.min(top);
                    max = max.max(top);
                    let id = chunk.block(x, top as usize, z);
                    if id == WATER || id == STILL_WATER {
                        water += 1;
                    }
                }
            }
        }
        assert!(water > 0, "没有水面");
        assert!(max > SEA_LEVEL + 1, "没有陆地: {min}..{max}");
        assert!(max - min >= 10, "起伏太小: {min}..{max}");
    }

    // 水面不会高过海平面（只看地形阶段；湖泊属于 postProcess，会产生高山水池）
    #[test]
    fn water_never_above_sea_level() {
        let mut generator = Generator::terrain(2024);
        let chunk = generator.generate(0, 0);
        for x in 0..CHUNK_WIDTH {
            for z in 0..CHUNK_WIDTH {
                for y in (SEA_LEVEL as usize + 1)..CHUNK_HEIGHT {
                    let id = chunk.block(x, y, z);
                    assert!(
                        id != WATER && id != STILL_WATER,
                        "y={y} 有水 id={id}"
                    );
                }
            }
        }
    }

    // 煤铁钻石矿应该存在（钻石稀少，扫多个区块）
    #[test]
    fn ores_are_generated() {
        let mut coal = 0;
        let mut iron = 0;
        for cx in -1..=1i32 {
            for cz in -1..=1i32 {
                let chunks = build(42, cx, cz);
                let chunk = at(&chunks, cx, cz);
                for y in 0..CHUNK_HEIGHT {
                    for x in 0..CHUNK_WIDTH {
                        for z in 0..CHUNK_WIDTH {
                            match chunk.block(x, y, z) {
                                COAL_ORE => coal += 1,
                                IRON_ORE => iron += 1,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        assert!(coal > 0, "没有煤矿 coal={coal} iron={iron}");
        assert!(iron > 0, "没有铁矿");

        // 钻石生成概率低，扫多个区块
        let mut diamond = 0;
        'diamond: for cx in -4..=4i32 {
            for cz in -4..=4i32 {
                let chunks = build(42, cx, cz);
                let chunk = at(&chunks, cx, cz);
                for y in 0..16usize {
                    for x in 0..CHUNK_WIDTH {
                        for z in 0..CHUNK_WIDTH {
                            if chunk.block(x, y, z) == DIAMOND_ORE {
                                diamond += 1;
                                break 'diamond;
                            }
                        }
                    }
                }
            }
        }
        assert!(diamond > 0, "没有钻石矿");
    }

    // 陆地表面要么被树盖住 要么是草/沙 扫描多个种子和区块确保覆盖
    #[test]
    fn surface_is_decorated() {
        let mut trees = 0;
        'outer: for seed in [11u32, 100, 999, 1337, 42] {
            for cx in -3..=3i32 {
                let chunks = build(seed, cx, 0);
                let chunk = at(&chunks, cx, 0);
                for x in 0..CHUNK_WIDTH {
                    for z in 0..CHUNK_WIDTH {
                        let top = column_top(chunk, x, z);
                        if matches!(chunk.block(x, top, z), LOG | LEAVES) {
                            trees += 1;
                            break 'outer;
                        }
                    }
                }
            }
        }
        assert!(trees > 0, "没有树");

        // 石头裸露检查：陆地区块不应该满是裸石
        let chunks = build(1337, 0, 0);
        let chunk = center(&chunks);
        let mut stone_exposed = 0;
        for x in 0..CHUNK_WIDTH {
            for z in 0..CHUNK_WIDTH {
                let top = column_top(chunk, x, z);
                if chunk.block(x, top, z) == STONE {
                    stone_exposed += 1;
                }
            }
        }
        assert!(stone_exposed < 32, "石头裸露太多: {stone_exposed}");
    }
}

#[cfg(test)]
mod probe {
    use super::*;
    use std::collections::HashMap;
    use crate::level::format::chunk::Chunk;
    use crate::level::generator::{Generator, world::GenWorld};

    fn build(seed: u32, cx: i32, cz: i32) -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for dx in -1..=1 { for dz in -1..=1 {
            chunks.insert((cx+dx, cz+dz), Chunk::empty(cx+dx, cz+dz));
        }}
        let mut generator = Generator::terrain(seed);
        {
            let mut world = GenWorld::new(&mut chunks);
            for dx in -1..=1 { for dz in -1..=1 {
                generator.generate_chunk(&mut world, cx+dx, cz+dz);
            }}
            generator.populate_chunk(&mut world, cx, cz);
        }
        chunks
    }

    #[test]
    #[ignore]
    fn biome_debug() {
        for cx in -2..=2i32 {
            let chunks = build(11, cx, 0);
            let chunk = chunks.get(&(cx, 0)).unwrap();
            let biome = chunk.biome_id(7, 7);
            let top = (0..128usize).rev()
                .find(|y| chunk.block(7, *y, 7) != 0)
                .unwrap_or(0);
            let top_block = chunk.block(7, top, 7);
            println!("cx={cx} biome={biome} top={top} block={top_block}");
        }
    }

    #[test]
    #[ignore]
    fn split_timing() {
        let start = std::time::Instant::now();
        for cx in -8..=8 { for cz in -8..=8 {
            build(42, cx, cz);
        }}
        println!("17x17 chunks: {:?}", start.elapsed());
    }

    // 真实分片的调用方式：一个生成器连续装饰 17×17 区块（结构缓存可复用）
    #[test]
    #[ignore]
    fn split_timing_shared_generator() {
        let mut generator = match Generator::terrain(42) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        let mut terrain = HashMap::new();
        for cx in -10..=18 {
            for cz in -10..=18 {
                terrain.insert((cx, cz), Chunk::empty(cx, cz));
            }
        }
        {
            let mut world = GenWorld::new(&mut terrain);
            for cx in -10..=18 {
                for cz in -10..=18 {
                    generator.generate_chunk(&mut world, cx, cz);
                }
            }
        }
        let start = std::time::Instant::now();
        let mut working = HashMap::new();
        for cx in -8..=8 {
            for cz in -8..=8 {
                working.clear();
                let mut world = GenWorld::with_base(&mut working, &terrain);
                generator.populate_chunk(&mut world, cx, cz);
            }
        }
        println!("17x17 populate, shared generator: {:?}", start.elapsed());
    }

    // 临时探针：(-11,-4) 的地表噪声值
    #[test]
    #[ignore]
    fn probe_surface_values() {
        let generator = match Generator::terrain(1337) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        let surf = generator
            .stack
            .surface
            .region2d((-176.0, -64.0), 16, 16, (1.0 / 16.0, 1.0 / 16.0));
        for x in 0..16 {
            for z in 0..16 {
                println!("V {x} {z} {}", surf[x * 16 + z]);
            }
        }
    }

    // 只测结构起点的生成耗时（含 ±8 扫描与缓存命中）
    #[test]
    #[ignore]
    fn mineshaft_prepare_timing() {
        let mut generator = match Generator::terrain(42) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        let start = std::time::Instant::now();
        for cx in -8..=8 {
            for cz in -8..=8 {
                crate::level::generator::vanilla::population::structures::mineshaft::prepare(
                    &mut generator.mineshaft_starts,
                    42,
                    cx,
                    cz,
                    |x, z| generator.biomes.biome_at(x, z),
                );
            }
        }
        println!(
            "17x17 mineshaft prepare: {:?}, starts={}",
            start.elapsed(),
            generator.mineshaft_starts.values().flatten().count()
        );
    }

    // 导出用于与真实存档逐列对比的高度（test1: seed 1152860609, chunk 63,0）
    #[test]
    #[ignore]
    fn dump_heights_test1() {
        let chunks = build(1_152_860_609, 63, 0);
        let c = chunks.get(&(63, 0)).unwrap();
        for z in 0..16 {
            let row: Vec<i32> = (0..16)
                .map(|x| {
                    (0..128)
                        .rev()
                        .find(|y| c.block(x, *y, z) != 0)
                        .map(|y| y as i32)
                        .unwrap_or(0)
                })
                .collect();
            println!("HEIGHT {row:?}");
        }
    }

    // chunk 63,0 的真实 4 格分辨率 biome（由 exp_bio.py 从存档导出）
    const REAL_BIO: [[u8; 10]; 10] = [
        [7, 7, 7, 16, 16, 0, 0, 0, 0, 0],
        [7, 7, 7, 7, 16, 0, 0, 16, 16, 0],
        [7, 7, 19, 16, 16, 16, 16, 16, 16, 16],
        [19, 19, 19, 19, 19, 16, 16, 16, 16, 16],
        [19, 19, 19, 19, 19, 19, 16, 16, 16, 16],
        [19, 19, 19, 19, 19, 19, 19, 19, 5, 16],
        [19, 19, 19, 19, 19, 19, 19, 19, 16, 5],
        [19, 19, 19, 19, 19, 19, 19, 19, 19, 5],
        [19, 19, 19, 19, 19, 19, 19, 19, 19, 19],
        [19, 19, 19, 19, 19, 19, 19, 19, 19, 19],
    ];

    // 批量导出多个 chunk 高度，供外部脚本统计（test1: seed 1152860609）
    #[test]
    #[ignore]
    fn dump_heights_multi() {
        let list = [
            (63, 0), (63, 1), (64, 0), (65, -1), (60, 0),
            (68, -2), (70, -5), (75, -6), (52, 9), (56, 12),
        ];
        for (cx, cz) in list {
            let chunks = build(1_152_860_609, cx, cz);
            let c = match chunks.get(&(cx, cz)) {
                Some(c) => c,
                None => continue,
            };
            for z in 0..16 {
                let row: Vec<i32> = (0..16).map(|x| ground_top(c, x, z)).collect();
                println!("H {cx} {cz} {row:?}");
            }
        }
    }

    #[test]
    #[ignore]
    fn dump_heights_realbio() {
        let mut chunks = HashMap::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                chunks.insert((63 + dx, dz), Chunk::empty(63 + dx, dz));
            }
        }
        let mut g = match Generator::terrain(1_152_860_609) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        {
            let mut world = GenWorld::new(&mut chunks);
            g.build_chunk(&mut world, 63, 0, &REAL_BIO);
        }
        let c = chunks.get(&(63, 0)).unwrap();
        for z in 0..16 {
            let row: Vec<i32> = (0..16)
                .map(|x| {
                    (0..128)
                        .rev()
                        .find(|y| c.block(x, *y, z) != 0)
                        .map(|y| y as i32)
                        .unwrap_or(0)
                })
                .collect();
            println!("HEIGHT {row:?}");
        }
    }

    /// 把生成的区块导出为二进制，供 Python 与 test2 存档逐格比对。
    /// 输入 `/tmp/compare_chunks.txt`（每行 `cx cz`），输出 `/tmp/gen_chunks.bin`：
    /// 每区块 `cx, cz, 32768 方块（x,z,y）, 256 biome（x,z）`。
    #[test]
    #[ignore]
    fn export_chunks_for_compare() {
        use std::io::Write;

        let list = std::fs::read_to_string("/tmp/compare_chunks.txt").expect("区块列表");
        let coords: Vec<(i32, i32)> = list
            .lines()
            .filter_map(|line| {
                let mut it = line.split_whitespace();
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
            })
            .collect();
        let mut out =
            std::io::BufWriter::new(std::fs::File::create("/tmp/gen_chunks.bin").expect("输出"));
        let seed: u32 = std::env::var("GEN_SEED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3_388_882_364);
        let mut generator = match Generator::terrain(seed) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        for (cx, cz) in coords {
            let mut chunks = HashMap::new();
            chunks.insert((cx, cz), Chunk::empty(cx, cz));
            {
                let mut world = GenWorld::new(&mut chunks);
                generator.generate_chunk(&mut world, cx, cz);
            }
            let chunk = chunks.get(&(cx, cz)).unwrap();
            out.write_all(&cx.to_le_bytes()).unwrap();
            out.write_all(&cz.to_le_bytes()).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        out.write_all(&[chunk.block(x, y, z)]).unwrap();
                    }
                }
            }
            for x in 0..16 {
                for z in 0..16 {
                    out.write_all(&[chunk.biome_id(x, z)]).unwrap();
                }
            }
        }
    }

    /// T8/T9 验证：3×3 地形 + 中心区块的湖泊与矿脉，输出格式同 `gen_chunks.bin`。
    /// 输出 `/tmp/gen_post.bin`。
    #[test]
    #[ignore]
    fn export_chunks_after_postprocess() {
        use std::io::Write;

        let list = std::fs::read_to_string("/tmp/compare_chunks.txt").expect("区块列表");
        let coords: Vec<(i32, i32)> = list
            .lines()
            .filter_map(|line| {
                let mut it = line.split_whitespace();
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
            })
            .collect();
        let mut out =
            std::io::BufWriter::new(std::fs::File::create("/tmp/gen_post.bin").expect("输出"));
        // 逐格对比时用 GEN_SEED 选择存档种子
        let seed: u32 = std::env::var("GEN_SEED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3_388_882_364);
        let mut generator = match Generator::terrain(seed) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        for (cx, cz) in coords {
            let mut chunks = HashMap::new();
            for dx in -1..=1 {
                for dz in -1..=1 {
                    chunks.insert((cx + dx, cz + dz), Chunk::empty(cx + dx, cz + dz));
                }
            }
            {
                let mut world = GenWorld::new(&mut chunks);
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        generator.generate_chunk(&mut world, cx + dx, cz + dz);
                    }
                }
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        let (ccx, ccz) = (cx + dx, cz + dz);
                        super::super::population::lake::apply(
                            &mut world,
                            ccx,
                            ccz,
                            seed,
                        );
                        super::super::population::structures::village::prepare(
                            &mut generator.villages,
                            &generator.biomes,
                            seed,
                            ccx,
                            ccz,
                        );
                        super::super::population::structures::mineshaft::prepare(
                            &mut generator.mineshaft_starts,
                            seed,
                            ccx,
                            ccz,
                            |x, z| generator.biomes.biome_at(x, z),
                        );
                        super::super::population::structures::stronghold::prepare(
                            &mut generator.stronghold_starts,
                            &mut generator.strongholds,
                            &generator.biomes,
                            seed,
                            ccx,
                            ccz,
                        );
                        super::super::population::structures::scattered::prepare(
                            &mut generator.scattered_starts,
                            &generator.biomes,
                            seed,
                            ccx,
                            ccz,
                        );
                        let mut monster_rng =
                            McpeRandom::new(super::super::population::post_process_seed(
                                seed,
                                ccx,
                                ccz,
                            ));
                        super::super::population::structures::village::post_process(
                            &mut world,
                            &mut monster_rng,
                            ccx,
                            ccz,
                            &mut generator.villages,
                        );
                        super::super::population::structures::mineshaft::post_process(
                            &mut world,
                            &mut monster_rng,
                            ccx,
                            ccz,
                            &generator.mineshaft_starts,
                        );
                        super::super::population::structures::stronghold::post_process(
                            &mut world,
                            &mut monster_rng,
                            ccx,
                            ccz,
                            &mut generator.stronghold_starts,
                        );
                        super::super::population::structures::scattered::post_process(
                            &mut world,
                            &mut monster_rng,
                            ccx,
                            ccz,
                            &mut generator.scattered_starts,
                        );
                        super::super::population::structures::monster_room::dungeons(
                            &mut world,
                            &mut monster_rng,
                            ccx << 4,
                            ccz << 4,
                        );
                        // 结冰在环境装饰之前（源码顺序，不消耗随机数）
                        super::super::population::water::freeze(&mut world, ccx, ccz);
                        let mut liquid_queue =
                            super::super::population::liquid::TickQueue::new();
                        let mut random =
                            McpeRandom::new(super::super::population::post_process_seed(
                                seed,
                                ccx,
                                ccz,
                            ));
                        let biome_id = world.biome((ccx << 4) + 15, (ccz << 4) + 15);
                        super::super::population::decorator::decorate(
                            &mut world,
                            &mut random,
                            (ccx << 4, 0, ccz << 4),
                            biome_id,
                            &generator.surface_noise,
                            &mut generator.deco_state,
                            &mut liquid_queue,
                        );
                        super::super::population::water::fix_water_along_edges(
                            &mut world,
                            ccx,
                            ccz,
                            &mut random,
                            &mut liquid_queue,
                        );
                        super::super::population::liquid::tick_all(
                            &mut world,
                            &mut liquid_queue,
                        );
                        super::super::population::seasons::post_process(
                            &mut world,
                            ccx,
                            ccz,
                            seed,
                        );
                    }
                }
            }
            let chunk = chunks.get(&(cx, cz)).unwrap();
            out.write_all(&cx.to_le_bytes()).unwrap();
            out.write_all(&cz.to_le_bytes()).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        out.write_all(&[chunk.block(x, y, z)]).unwrap();
                    }
                }
            }
            for x in 0..16 {
                for z in 0..16 {
                    out.write_all(&[chunk.biome_id(x, z)]).unwrap();
                }
            }
        }
    }

    /// 导出 4 格 biome 网格与 5×17×5 密度场，供真源码参考实现逐位比对。
    /// 输出 `/tmp/gen_density.bin`：每区块 `cx, cz, 100 biome（x+z*10）, 425 f32`
    #[test]
    #[ignore]
    #[allow(clippy::needless_range_loop)]
    fn export_density_for_compare() {
        use std::io::Write;

        let list = std::fs::read_to_string("/tmp/compare_chunks.txt").expect("区块列表");
        let coords: Vec<(i32, i32)> = list
            .lines()
            .filter_map(|line| {
                let mut it = line.split_whitespace();
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
            })
            .collect();
        let generator = match Generator::terrain(3_388_882_364u32) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        let mut out =
            std::io::BufWriter::new(std::fs::File::create("/tmp/gen_density.bin").expect("输出"));
        for (cx, cz) in coords {
            let bio = generator.biomes.raw_biomes(cx, cz);
            let dens = generator.height_density(cx, cz, &bio);
            out.write_all(&cx.to_le_bytes()).unwrap();
            out.write_all(&cz.to_le_bytes()).unwrap();
            for j in 0..10usize {
                for i in 0..10usize {
                    out.write_all(&[bio[i][j]]).unwrap();
                }
            }
            for column in &dens {
                for v in column {
                    out.write_all(&v.to_le_bytes()).unwrap();
                }
            }
        }
    }

    /// 诊断用：只生成单个区块（周边不生成、不装饰），验证“本区块自身装饰”是否
    /// 与存档一致。存档里没有邻居溢入的区块应当逐格吻合。
    #[test]
    #[ignore]
    fn export_chunks_solo() {
        use std::io::Write;

        let list_path = std::env::var("PROBE_COORDS")
            .unwrap_or_else(|_| "/tmp/compare141.txt".to_string());
        let out_path =
            std::env::var("PROBE_OUT").unwrap_or_else(|_| "/tmp/gen_solo.bin".to_string());
        let list = std::fs::read_to_string(&list_path).expect("区块列表");
        let coords: Vec<(i32, i32)> = list
            .lines()
            .filter_map(|line| {
                let mut it = line.split_whitespace();
                Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
            })
            .collect();
        let mut out = std::io::BufWriter::new(std::fs::File::create(&out_path).expect("输出"));
        let seed: u32 = 1337;
        let mut generator = match Generator::terrain(seed) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        for (cx, cz) in coords {
            let mut chunks = HashMap::new();
            chunks.insert((cx, cz), Chunk::empty(cx, cz));
            {
                let mut world = GenWorld::new(&mut chunks);
                generator.generate_chunk(&mut world, cx, cz);
                generator.populate_chunk(&mut world, cx, cz);
            }
            let chunk = chunks.get(&(cx, cz)).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        out.write_all(&[chunk.block(x, y, z)]).unwrap();
                    }
                }
            }
            for x in 0..16 {
                for z in 0..16 {
                    out.write_all(&[chunk.biome_id(x, z)]).unwrap();
                }
            }
        }
    }

    /// 诊断用：模拟服务器首次加入时 view-distance=8 的区块生成量，
    /// 用来区分“生成太慢导致客户端超时”和“生成 panic”。
    #[test]
    #[ignore]
    fn probe_spawn_view_timing() {
        let seed = 1337u32;
        let radius: i32 = 8;
        let center = (1, 0);
        let t0 = std::time::Instant::now();
        let mut g = match Generator::terrain(seed) {
            Generator::Terrain(t) => t,
            _ => panic!("terrain"),
        };
        let mut chunks = HashMap::new();
        for dx in -radius - 2..=radius + 2 {
            for dz in -radius - 2..=radius + 2 {
                let (cx, cz) = (center.0 + dx, center.1 + dz);
                chunks.insert((cx, cz), Chunk::empty(cx, cz));
                let mut world = GenWorld::new(&mut chunks);
                g.generate_chunk(&mut world, cx, cz);
            }
        }
        println!("terrain {:.2}s", t0.elapsed().as_secs_f64());

        let mut count = 0usize;
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let (cx, cz) = (center.0 + dx, center.1 + dz);
                let mut working = HashMap::new();
                {
                    let bounds = Some(((cx - 2, cz - 2), (cx + 2, cz + 2)));
                    let mut world = GenWorld::with_base(&mut working, &chunks).with_bounds(bounds);
                    for ax in -1..=1 {
                        for az in -1..=1 {
                            g.populate_chunk(&mut world, cx + ax, cz + az);
                        }
                    }
                }
                count += 1;
            }
        }
        println!(
            "populate {} chunks {:.2}s",
            count,
            t0.elapsed().as_secs_f64()
        );
    }

}
