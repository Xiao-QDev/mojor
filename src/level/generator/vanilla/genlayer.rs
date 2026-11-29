//! MCPE 0.14.1 biome 生成器 —— 逐行移植自原版源码
//! `src/common/world/level/newbiome/layer/*.cpp` 与 `world/level/biome/BiomeSource.cpp`。
//!
//! 与旧版（按 JE 1.7.10 猜的 build_old）的关键差异，全部以原版源码为准：
//! - `Layer::init` 先递归 parent，再用 3 轮 LCG + baseSeed 混合出 worldGenSeed；
//! - `initRandom(x,z)` 以混合后的 worldGenSeed 为起点跑 4 轮（x,z,x,z）；
//! - `nextRandom(n)` 末尾 `chunkSeed = chunkSeed*(chunkSeed*A+B) + worldGenSeed`；
//! - `_modeOrRandom` 四值互不相同时**要消耗随机数**，不是直接取第一个；
//! - `Zoom` 的左右/上下取值是 `values[nextRandom(2)]`（0 取左/上），不是反过来；
//! - 尾部 `AddIsland(3)` / `Shore(1000)` 在 zoom 循环内（VoronoiZoom 之前）；
//! - `zoom(seed, layer, n)` 每层种子都是 `seed + 1`（`getDefaultLayers` 的写法）。
//!
//! 链序（`GeneratorType::Infinite`，即 level.dat `Generator=1`）：
//! ```text
//! Island(1) -> FuzzyZoom(2000) -> AddIsland(1) -> Zoom(2001)
//!   -> AddIsland(2/50/70) -> RemoveTooMuchOcean(2) -> AddSnow(2)
//!   -> AddIsland(3) -> AddEdge(2,CoolWarm) -> AddEdge(2,HeatIce)
//!   -> AddEdge(3,IntroduceSpecial) -> Zoom(2002) -> Zoom(2003)
//!   -> AddIsland(4) -> AddMushroomIsland(5) -> AddDeepOcean(4)
//!   -> BiomeInit(200) -> Zoom(1001)x2 -> BiomeEdge(1000) -> RegionHills(1000)
//!   -> RareBiomeSpot(1001) -> [Zoom(1000+i), i=0 后 AddIsland(3), i=1 后 Shore(1000)]x4
//!   -> Smooth(1000) -> RiverMixer(100) -> VoronoiZoom(10)
//! 支线：RiverInit(100) -> Zoom(1001)x2 (RegionHills 用) / Zoom(1001)x6 -> River(1)
//!   -> Smooth(1000)（RiverMixer 用）
//! ```
//! 最终 `VoronoiZoom` 是 1 cell = 1 方块，区块直接取 16x16。

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const A: u64 = 6364136223846793005;
const B: u64 = 1442695040888963407;

// ---------- biome ids（Biome.cpp::initBiomes） ----------
const OCEAN: i32 = 0;
const PLAINS: i32 = 1;
const DESERT: i32 = 2;
const EXTREME_HILLS: i32 = 3;
const FOREST: i32 = 4;
const TAIGA: i32 = 5;
const SWAMPLAND: i32 = 6;
const RIVER: i32 = 7;
const FROZEN_OCEAN: i32 = 10;
const FROZEN_RIVER: i32 = 11;
const ICE_PLAINS: i32 = 12;
const ICE_MOUNTAINS: i32 = 13;
const MUSHROOM_ISLAND: i32 = 14;
const MUSHROOM_ISLAND_SHORE: i32 = 15;
const BEACH: i32 = 16;
const DESERT_HILLS: i32 = 17;
const FOREST_HILLS: i32 = 18;
const TAIGA_HILLS: i32 = 19;
const SMALLER_EXTREME_HILLS: i32 = 20;
const JUNGLE: i32 = 21;
const JUNGLE_HILLS: i32 = 22;
const JUNGLE_EDGE: i32 = 23;
const DEEP_OCEAN: i32 = 24;
const STONE_BEACH: i32 = 25;
const COLD_BEACH: i32 = 26;
const BIRCH_FOREST: i32 = 27;
const BIRCH_FOREST_HILLS: i32 = 28;
const ROOFED_FOREST: i32 = 29;
const COLD_TAIGA: i32 = 30;
const COLD_TAIGA_HILLS: i32 = 31;
const REDWOOD_TAIGA: i32 = 32;
const REDWOOD_TAIGA_HILLS: i32 = 33;
const EXTREME_HILLS_WITH_TREES: i32 = 34;
const SAVANNA: i32 = 35;
const SAVANNA_ROCK: i32 = 36;
const MESA: i32 = 37;
const MESA_ROCK: i32 = 38;
const MESA_CLEAR_ROCK: i32 = 39;

/// level.dat 的 `Generator`：0 Legacy / 1 Infinite / 2 Flat。
/// 0.14 新建世界写的是 1。
#[derive(Clone, Copy, PartialEq)]
pub enum GeneratorType {
    Legacy,
    Infinite,
    Flat,
}

// ---------- Biome 静态属性（Biome.cpp / *Biome.cpp） ----------
/// `Biome::getBiome(id)` 的 256 项表里有哪些 id（不含 mutated 的 40..127 空档）。
fn biome_type(id: i32) -> Option<i32> {
    Some(match id {
        0 | 10 | 24 => 10,                // OceanBiome
        1 => 11,                          // PlainsBiome
        2 | 17 => 1,                      // DesertBiome
        3 | 20 | 34 => 2,                 // ExtremeHillsBiome
        4 | 18 | 27 | 28 | 29 => 4,       // ForestBiome
        5 | 19 | 30 | 31 | 32 | 33 => 16, // TaigaBiome
        6 => 15,                          // SwampBiome
        7 | 11 => 12,                     // RiverBiome
        8 => 5,                           // HellBiome
        9 => 17,                          // TheEndBiome
        12 | 13 => 6,                     // IceBiome
        14 | 15 => 9,                     // MushroomIslandBiome
        16 | 26 => 0,                     // BeachBiome
        21 | 22 | 23 => 7,                // JungleBiome
        25 => 14,                         // StoneBeachBiome
        35 | 36 => 13,                    // SavannaBiome
        37 | 38 | 39 => 8,                // MesaBiome
        // MutatedBiome 与 base 同 type。
        129 => 11,
        130 => 1,
        131 | 162 => 2,
        132 | 155 | 156 | 157 => 4,
        133 | 158 | 160 | 161 => 16,
        134 => 15,
        140 => 6,
        149 | 151 => 7,
        163 | 164 => 13,
        165 | 166 | 167 => 8,
        _ => return None,
    })
}

/// `Biome::getBiome(id) != nullptr`
fn biome_exists(id: i32) -> bool {
    biome_type(id).is_some()
}

fn is_mutated_id(id: i32) -> bool {
    matches!(
        id,
        129 | 130
            | 131
            | 132
            | 133
            | 134
            | 140
            | 149
            | 151
            | 155
            | 156
            | 157
            | 158
            | 160
            | 161
            | 162
            | 163
            | 164
            | 165
            | 166
            | 167
    )
}

/// `Biome::temperature`（MutatedBiome 的构造直接拷 base 的值）。
fn biome_temperature(id: i32) -> Option<f32> {
    if is_mutated_id(id) {
        return biome_temperature(id - 128);
    }
    if !biome_exists(id) {
        return None;
    }
    Some(match id {
        2 | 17 => 2.0,
        3 | 20 | 34 => 0.2,
        5 | 19 => 0.25,
        6 => 0.8,
        8 => 2.0,
        10 | 11 | 12 | 13 => 0.0,
        14 | 15 => 0.9,
        16 => 0.8,
        21 | 22 | 23 => 0.95,
        25 => 0.2,
        26 => 0.05,
        30 | 31 => -0.5,
        32 | 33 => 0.3,
        35 => 1.2,
        36 => 1.0,
        37 | 38 | 39 => 2.0,
        0..=127 => 0.5,
        _ => return None,
    })
}

/// `Biome::getTemperatureCategory`：<0.2 → 1，<1.0 → 2，否则 3。
fn temperature_category(id: i32) -> Option<i32> {
    biome_temperature(id).map(|t| {
        if t < 0.2 {
            1
        } else if t < 1.0 {
            2
        } else {
            3
        }
    })
}

/// `Biome::isSnowCovered()`（snowAccumulationMin > 0）。
fn is_snow_covered(id: i32) -> bool {
    matches!(
        id,
        FROZEN_OCEAN
            | FROZEN_RIVER
            | ICE_PLAINS
            | ICE_MOUNTAINS
            | COLD_BEACH
            | COLD_TAIGA
            | COLD_TAIGA_HILLS
            | 140
            | 158
    )
}

/// `Layer::_isSame`，注意 38/39 的特判是**非对称**的。
fn is_same(a: i32, b: i32) -> bool {
    if a == b {
        return true;
    }
    if a == MESA_ROCK || a == MESA_CLEAR_ROCK {
        return b == MESA_ROCK || b == MESA_CLEAR_ROCK;
    }
    match (biome_type(a), biome_type(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

fn is_ocean(id: i32) -> bool {
    id == OCEAN || id == FROZEN_OCEAN || id == DEEP_OCEAN
}

fn is_valid_temperature_edge(a: i32, b: i32) -> bool {
    if is_same(a, b) {
        return true;
    }
    match (temperature_category(a), temperature_category(b)) {
        (Some(x), Some(y)) => x == y || x == 2 || y == 2,
        _ => false,
    }
}

// ---------- 随机数：Layer 的 Java LCG（不是 mt19937） ----------
// 用 AtomicU64 保证整条链 Send + Sync；BiomeGen::clone 会重建链，实际不会并发写同一份状态。
struct Lcg {
    /// `Layer::baseSeed`：构造时用层种子混合 3 轮。
    base: u64,
    world: AtomicU64,
    chunk: AtomicU64,
}

impl Lcg {
    fn new(seed: u32) -> Self {
        let seed = seed as u64;
        let mut base = seed;
        for _ in 0..3 {
            base = base
                .wrapping_mul(base.wrapping_mul(A).wrapping_add(B))
                .wrapping_add(seed);
        }
        Self {
            base,
            world: AtomicU64::new(0),
            chunk: AtomicU64::new(0),
        }
    }

    /// `Layer::init(long long seed)`
    fn init(&self, seed: i64) {
        let mut w = seed as u64;
        for _ in 0..3 {
            w = w
                .wrapping_mul(w.wrapping_mul(A).wrapping_add(B))
                .wrapping_add(self.base);
        }
        self.world.store(w, Ordering::Relaxed);
    }

    /// `Layer::initRandom(x, z)`
    fn init_random(&self, x: i32, z: i32) {
        let mut c = self.world.load(Ordering::Relaxed);
        for v in [
            x as i64 as u64,
            z as i64 as u64,
            x as i64 as u64,
            z as i64 as u64,
        ] {
            c = c
                .wrapping_mul(c.wrapping_mul(A).wrapping_add(B))
                .wrapping_add(v);
        }
        self.chunk.store(c, Ordering::Relaxed);
    }

    /// `Layer::nextRandom(bound)`
    fn next(&self, bound: u32) -> u32 {
        let c = self.chunk.load(Ordering::Relaxed) as i64;
        let mut v = (c >> 24) % bound as i64;
        if v < 0 {
            v += bound as i64;
        }
        let cur = self.chunk.load(Ordering::Relaxed);
        let world = self.world.load(Ordering::Relaxed);
        self.chunk.store(
            cur.wrapping_mul(cur.wrapping_mul(A).wrapping_add(B))
                .wrapping_add(world),
            Ordering::Relaxed,
        );
        v as u32
    }

    /// `Layer::_random(values, count)`
    fn pick(&self, values: &[i32]) -> i32 {
        values[self.next(values.len() as u32) as usize]
    }

    /// `Layer::_modeOrRandom`（FuzzyZoom 覆写成直接 `_random`）。
    fn mode_or_random(&self, a: i32, b: i32, c: i32, d: i32) -> i32 {
        if b == c && c == d {
            return b;
        }
        if a == b && a == c {
            return a;
        }
        if a == b && a == d {
            return a;
        }
        if a == c && a == d {
            return a;
        }
        if a == b && c != d {
            return a;
        }
        if a == c && b != d {
            return a;
        }
        if a == d && b != c {
            return a;
        }
        if b == c && a != d {
            return b;
        }
        if b == d && a != c {
            return b;
        }
        if c == d && a != b {
            return c;
        }
        self.pick(&[a, b, c, d])
    }
}

pub trait GenLayer: Send + Sync {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32>;
    fn init(&self, seed: i64);
}

macro_rules! seed_impl {
    () => {
        fn init(&self, seed: i64) {
            self.lcg.init(seed);
            self.parent.init(seed);
        }
    };
}

// ---------- IslandLayer ----------
struct Island {
    lcg: Lcg,
}

impl GenLayer for Island {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                self.lcg.init_random(x + j as i32, z + i as i32);
                out[j + i * w] = if self.lcg.next(10) == 0 { 1 } else { 0 };
            }
        }
        if x > -(w as i32) && x <= 0 && z > -(h as i32) && z <= 0 {
            out[(-x) as usize + (-z) as usize * w] = 1;
        }
        out
    }

    fn init(&self, seed: i64) {
        self.lcg.init(seed);
    }
}

// ---------- ZoomLayer / FuzzyZoomLayer ----------
struct Zoom {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
    fuzzy: bool,
}

impl Zoom {
    fn new(seed: u32, parent: Arc<dyn GenLayer>, fuzzy: bool) -> Self {
        Self {
            lcg: Lcg::new(seed),
            parent,
            fuzzy,
        }
    }

    fn mode_or_random(&self, a: i32, b: i32, c: i32, d: i32) -> i32 {
        if self.fuzzy {
            return self.lcg.pick(&[a, b, c, d]);
        }
        self.lcg.mode_or_random(a, b, c, d)
    }
}

impl GenLayer for Zoom {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let px = x >> 1;
        let pz = z >> 1;
        let pw = (w >> 1) + 2;
        let ph = (h >> 1) + 2;
        let src = self.parent.fill_area(px, pz, pw, ph);
        let tw = (pw - 1) << 1;
        let mut tmp = vec![0i32; tw * ((ph - 1) << 1)];
        for row in 0..ph - 1 {
            let mut index = (row << 1) * tw;
            let mut top_left = src[row * pw];
            let mut bottom_left = src[(row + 1) * pw];
            for col in 0..pw - 1 {
                self.lcg
                    .init_random(((col as i32) + px) << 1, ((row as i32) + pz) << 1);
                let top_right = src[col + 1 + row * pw];
                let bottom_right = src[col + 1 + (row + 1) * pw];
                tmp[index] = top_left;
                // _random({topLeft, bottomLeft}, 2)
                tmp[index + tw] = self.lcg.pick(&[top_left, bottom_left]);
                index += 1;
                // _random({topLeft, topRight}, 2)
                tmp[index] = self.lcg.pick(&[top_left, top_right]);
                tmp[index + tw] =
                    self.mode_or_random(top_left, top_right, bottom_left, bottom_right);
                index += 1;
                top_left = top_right;
                bottom_left = bottom_right;
            }
        }
        let mut out = vec![0i32; w * h];
        for row in 0..h {
            let off = (row + (z & 1) as usize) * tw + (x & 1) as usize;
            out[row * w..(row + 1) * w].copy_from_slice(&tmp[off..off + w]);
        }
        out
    }

    seed_impl!();
}

// ---------- AddIslandLayer ----------
struct AddIsland {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for AddIsland {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                let top_left = src[j + i * pw];
                let top_right = src[j + 2 + i * pw];
                let bottom_left = src[j + (i + 2) * pw];
                let bottom_right = src[j + 2 + (i + 2) * pw];
                let center = src[j + 1 + (i + 1) * pw];
                self.lcg.init_random(x + j as i32, z + i as i32);
                if center == 0
                    && (top_left != 0 || top_right != 0 || bottom_left != 0 || bottom_right != 0)
                {
                    let mut bound = 1u32;
                    let mut chosen = 1i32;
                    if top_left != 0 {
                        let b = bound;
                        bound += 1;
                        if self.lcg.next(b) == 0 {
                            chosen = top_left;
                        }
                    }
                    if top_right != 0 {
                        let b = bound;
                        bound += 1;
                        if self.lcg.next(b) == 0 {
                            chosen = top_right;
                        }
                    }
                    if bottom_left != 0 {
                        let b = bound;
                        bound += 1;
                        if self.lcg.next(b) == 0 {
                            chosen = bottom_left;
                        }
                    }
                    if bottom_right != 0 && self.lcg.next(bound) == 0 {
                        chosen = bottom_right;
                    }
                    out[j + i * w] = if self.lcg.next(3) == 0 {
                        chosen
                    } else if chosen == 4 {
                        4
                    } else {
                        0
                    };
                } else if center > 0
                    && (top_left == 0 || top_right == 0 || bottom_left == 0 || bottom_right == 0)
                {
                    out[j + i * w] = if self.lcg.next(5) == 0 {
                        if center == 4 { 4 } else { 0 }
                    } else {
                        center
                    };
                } else {
                    out[j + i * w] = center;
                }
            }
        }
        out
    }

    seed_impl!();
}

// ---------- RemoveTooMuchOceanLayer ----------
struct RemoveTooMuchOcean {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for RemoveTooMuchOcean {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                let north = src[j + 1 + i * pw];
                let east = src[j + 2 + (i + 1) * pw];
                let west = src[j + (i + 1) * pw];
                let south = src[j + 1 + (i + 2) * pw];
                let center = src[j + 1 + (i + 1) * pw];
                out[j + i * w] = center;
                self.lcg.init_random(x + j as i32, z + i as i32);
                if center == 0
                    && north == 0
                    && east == 0
                    && west == 0
                    && south == 0
                    && self.lcg.next(2) == 0
                {
                    out[j + i * w] = 1;
                }
            }
        }
        out
    }

    seed_impl!();
}

// ---------- AddSnowLayer（输出温度码 1/3/4） ----------
struct AddSnow {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for AddSnow {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                let center = src[j + 1 + (i + 1) * pw];
                self.lcg.init_random(x + j as i32, z + i as i32);
                out[j + i * w] = if center == 0 {
                    0
                } else {
                    let climate = self.lcg.next(6);
                    if climate == 0 {
                        4
                    } else if climate <= 1 {
                        3
                    } else {
                        1
                    }
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- AddEdgeLayer（三种模式） ----------
#[derive(Clone, Copy)]
enum EdgeMode {
    CoolWarm,
    HeatIce,
    IntroduceSpecial,
}

struct AddEdge {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
    mode: EdgeMode,
}

impl GenLayer for AddEdge {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        match self.mode {
            EdgeMode::IntroduceSpecial => {
                let src = self.parent.fill_area(x, z, w, h);
                let mut out = vec![0i32; w * h];
                for i in 0..h {
                    for j in 0..w {
                        self.lcg.init_random(x + j as i32, z + i as i32);
                        let mut value = src[j + i * w];
                        if value != 0 && self.lcg.next(13) == 0 {
                            value |= ((self.lcg.next(15) as i32 + 1) << 8) & 0xf00;
                        }
                        out[j + i * w] = value;
                    }
                }
                out
            }
            EdgeMode::CoolWarm | EdgeMode::HeatIce => {
                let pw = w + 2;
                let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
                let mut out = vec![0i32; w * h];
                let cool_warm = matches!(self.mode, EdgeMode::CoolWarm);
                for i in 0..h {
                    for j in 0..w {
                        self.lcg.init_random(x + j as i32, z + i as i32);
                        let mut center = src[j + 1 + (i + 1) * pw];
                        let north = src[j + 1 + i * pw];
                        let east = src[j + 2 + (i + 1) * pw];
                        let west = src[j + (i + 1) * pw];
                        let south = src[j + 1 + (i + 2) * pw];
                        if cool_warm {
                            if center == 1
                                && (north == 3
                                    || east == 3
                                    || west == 3
                                    || south == 3
                                    || north == 4
                                    || east == 4
                                    || west == 4
                                    || south == 4)
                            {
                                center = 2;
                            }
                        } else if center == 4
                            && (north == 1
                                || east == 1
                                || west == 1
                                || south == 1
                                || north == 2
                                || east == 2
                                || west == 2
                                || south == 2)
                        {
                            center = 3;
                        }
                        out[j + i * w] = center;
                    }
                }
                out
            }
        }
    }

    seed_impl!();
}

// ---------- AddMushroomIslandLayer ----------
struct AddMushroomIsland {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for AddMushroomIsland {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                let top_left = src[j + i * pw];
                let top_right = src[j + 2 + i * pw];
                let bottom_left = src[j + (i + 2) * pw];
                let bottom_right = src[j + 2 + (i + 2) * pw];
                let center = src[j + 1 + (i + 1) * pw];
                self.lcg.init_random(x + j as i32, z + i as i32);
                out[j + i * w] = if center == 0
                    && top_left == 0
                    && top_right == 0
                    && bottom_left == 0
                    && bottom_right == 0
                    && self.lcg.next(100) == 0
                {
                    MUSHROOM_ISLAND
                } else {
                    center
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- AddDeepOceanLayer ----------
struct AddDeepOcean {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for AddDeepOcean {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                let north = src[j + 1 + i * pw];
                let east = src[j + 2 + (i + 1) * pw];
                let west = src[j + (i + 1) * pw];
                let south = src[j + 1 + (i + 2) * pw];
                let center = src[j + 1 + (i + 1) * pw];
                let oceans = [north, east, west, south]
                    .iter()
                    .filter(|&&v| v == 0)
                    .count();
                out[j + i * w] = if center == 0 && oceans > 3 {
                    DEEP_OCEAN
                } else {
                    center
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- RiverInitLayer ----------
struct RiverInit {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for RiverInit {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let src = self.parent.fill_area(x, z, w, h);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                self.lcg.init_random(x + j as i32, z + i as i32);
                out[j + i * w] = if src[j + i * w] > 0 {
                    self.lcg.next(299999) as i32 + 2
                } else {
                    0
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- BiomeInitLayer（温度码 -> biome） ----------
struct BiomeInit {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
    medium: Vec<i32>,
}

impl BiomeInit {
    fn new(seed: u32, parent: Arc<dyn GenLayer>, kind: GeneratorType) -> Self {
        let mut medium = vec![FOREST];
        if kind == GeneratorType::Infinite {
            medium.push(ROOFED_FOREST);
        }
        medium.extend_from_slice(&[
            EXTREME_HILLS,
            PLAINS,
            PLAINS,
            PLAINS,
            BIRCH_FOREST,
            SWAMPLAND,
        ]);
        Self {
            lcg: Lcg::new(seed),
            parent,
            medium,
        }
    }
}

impl GenLayer for BiomeInit {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        const WARM: [i32; 6] = [DESERT, DESERT, DESERT, SAVANNA, SAVANNA, PLAINS];
        const COLD: [i32; 4] = [FOREST, EXTREME_HILLS, TAIGA, PLAINS];
        const ICE: [i32; 4] = [ICE_PLAINS, ICE_PLAINS, ICE_PLAINS, COLD_TAIGA];

        let src = self.parent.fill_area(x, z, w, h);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                self.lcg.init_random(x + j as i32, z + i as i32);
                let raw = src[j + i * w];
                let special = (raw & 0xf00) >> 8;
                let biome = raw & !0xf00;
                out[j + i * w] = if is_ocean(biome) || biome == MUSHROOM_ISLAND {
                    biome
                } else if biome == 1 {
                    if special > 0 {
                        if self.lcg.next(3) == 0 {
                            MESA_CLEAR_ROCK
                        } else {
                            MESA_ROCK
                        }
                    } else {
                        WARM[self.lcg.next(6) as usize]
                    }
                } else if biome == 2 {
                    if special > 0 {
                        JUNGLE
                    } else {
                        self.medium[self.lcg.next(self.medium.len() as u32) as usize]
                    }
                } else if biome == 3 {
                    if special > 0 {
                        REDWOOD_TAIGA
                    } else {
                        COLD[self.lcg.next(4) as usize]
                    }
                } else if biome == 4 {
                    ICE[self.lcg.next(4) as usize]
                } else {
                    MUSHROOM_ISLAND
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- BiomeEdgeLayer ----------
struct BiomeEdge {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
    swamp_edges: bool,
}

impl BiomeEdge {
    fn check_edge(
        src: &[i32],
        pw: usize,
        j: usize,
        i: usize,
        center: i32,
        target: i32,
        replacement: i32,
    ) -> Option<i32> {
        if !is_same(center, target) {
            return None;
        }
        let north = src[j + 1 + i * pw];
        let east = src[j + 2 + (i + 1) * pw];
        let west = src[j + (i + 1) * pw];
        let south = src[j + 1 + (i + 2) * pw];
        if !is_valid_temperature_edge(north, target)
            || !is_valid_temperature_edge(east, target)
            || !is_valid_temperature_edge(west, target)
            || !is_valid_temperature_edge(south, target)
        {
            Some(replacement)
        } else {
            Some(center)
        }
    }

    fn check_edge_strict(
        src: &[i32],
        pw: usize,
        j: usize,
        i: usize,
        center: i32,
        target: i32,
        replacement: i32,
    ) -> Option<i32> {
        if center != target {
            return None;
        }
        let north = src[j + 1 + i * pw];
        let east = src[j + 2 + (i + 1) * pw];
        let west = src[j + (i + 1) * pw];
        let south = src[j + 1 + (i + 2) * pw];
        Some(
            if is_same(north, center)
                && is_same(east, center)
                && is_same(west, center)
                && is_same(south, center)
            {
                center
            } else {
                replacement
            },
        )
    }
}

impl GenLayer for BiomeEdge {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                self.lcg.init_random(x + j as i32, z + i as i32);
                let center = src[j + 1 + (i + 1) * pw];
                if let Some(v) =
                    Self::check_edge(&src, pw, j, i, center, EXTREME_HILLS, SMALLER_EXTREME_HILLS)
                {
                    out[j + i * w] = v;
                    continue;
                }
                if let Some(v) = Self::check_edge_strict(&src, pw, j, i, center, MESA_ROCK, MESA) {
                    out[j + i * w] = v;
                    continue;
                }
                if let Some(v) =
                    Self::check_edge_strict(&src, pw, j, i, center, MESA_CLEAR_ROCK, MESA)
                {
                    out[j + i * w] = v;
                    continue;
                }
                if let Some(v) =
                    Self::check_edge_strict(&src, pw, j, i, center, REDWOOD_TAIGA, TAIGA)
                {
                    out[j + i * w] = v;
                    continue;
                }
                let north = src[j + 1 + i * pw];
                let east = src[j + 2 + (i + 1) * pw];
                let west = src[j + (i + 1) * pw];
                let south = src[j + 1 + (i + 2) * pw];
                out[j + i * w] = if center == DESERT {
                    if north == ICE_PLAINS
                        || east == ICE_PLAINS
                        || west == ICE_PLAINS
                        || south == ICE_PLAINS
                    {
                        EXTREME_HILLS_WITH_TREES
                    } else {
                        center
                    }
                } else if self.swamp_edges && center == SWAMPLAND {
                    if north == DESERT
                        || east == DESERT
                        || west == DESERT
                        || south == DESERT
                        || north == COLD_TAIGA
                        || east == COLD_TAIGA
                        || west == COLD_TAIGA
                        || south == COLD_TAIGA
                        || north == ICE_PLAINS
                        || east == ICE_PLAINS
                        || west == ICE_PLAINS
                        || south == ICE_PLAINS
                    {
                        PLAINS
                    } else if north == JUNGLE || south == JUNGLE || east == JUNGLE || west == JUNGLE
                    {
                        JUNGLE_EDGE
                    } else {
                        center
                    }
                } else {
                    center
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- RegionHillsLayer ----------
struct RegionHills {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
    river: Arc<dyn GenLayer>,
}

impl GenLayer for RegionHills {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let river = self.river.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                self.lcg.init_random(x + j as i32, z + i as i32);
                let biome = src[j + 1 + (i + 1) * pw];
                let river_value = river[j + 1 + (i + 1) * pw];
                let mutate_hills = (river_value - 2) % 29 == 0;
                if biome != 0 && river_value >= 2 && (river_value - 2) % 29 == 1 && biome < 128 {
                    let candidate = biome + 128;
                    out[j + i * w] = if biome_exists(candidate) {
                        candidate
                    } else {
                        biome
                    };
                    continue;
                }
                if self.lcg.next(3) != 0 && !mutate_hills {
                    out[j + i * w] = biome;
                    continue;
                }
                let mut hills = biome;
                let mut leftover = false;
                if biome == DESERT {
                    hills = DESERT_HILLS;
                } else if biome == FOREST {
                    hills = FOREST_HILLS;
                } else if biome == BIRCH_FOREST {
                    hills = BIRCH_FOREST_HILLS;
                } else if biome == ROOFED_FOREST {
                    hills = PLAINS;
                } else if biome == TAIGA {
                    hills = TAIGA_HILLS;
                } else if biome == REDWOOD_TAIGA {
                    hills = REDWOOD_TAIGA_HILLS;
                } else if biome == COLD_TAIGA {
                    hills = COLD_TAIGA_HILLS;
                } else if biome == PLAINS {
                    hills = if self.lcg.next(3) == 0 {
                        FOREST_HILLS
                    } else {
                        FOREST
                    };
                } else if biome == ICE_PLAINS {
                    hills = ICE_MOUNTAINS;
                } else if biome == JUNGLE {
                    hills = JUNGLE_HILLS;
                } else if biome == OCEAN {
                    hills = DEEP_OCEAN;
                } else if biome == EXTREME_HILLS {
                    hills = EXTREME_HILLS_WITH_TREES;
                } else if biome == SAVANNA {
                    hills = SAVANNA_ROCK;
                } else if is_same(biome, MESA_ROCK) {
                    hills = MESA;
                } else {
                    if biome != DEEP_OCEAN || self.lcg.next(3) != 0 {
                        out[j + i * w] = biome;
                        leftover = true;
                    } else {
                        hills = if self.lcg.next(2) == 0 {
                            PLAINS
                        } else {
                            FOREST
                        };
                    }
                }
                if leftover {
                    continue;
                }
                if mutate_hills && hills != biome {
                    if biome_exists(hills + 128) {
                        hills += 128;
                    } else {
                        hills = biome;
                    }
                }
                if hills == biome {
                    out[j + i * w] = biome;
                } else {
                    let north = src[j + 1 + i * pw];
                    let east = src[j + 2 + (i + 1) * pw];
                    let west = src[j + (i + 1) * pw];
                    let south = src[j + 1 + (i + 2) * pw];
                    let same = [north, east, west, south]
                        .iter()
                        .filter(|&&n| is_same(n, biome))
                        .count();
                    out[j + i * w] = if same >= 3 { hills } else { biome };
                }
            }
        }
        out
    }

    fn init(&self, seed: i64) {
        self.lcg.init(seed);
        self.parent.init(seed);
        self.river.init(seed);
    }
}

// ---------- RiverLayer ----------
struct RiverLayer {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

fn river_filter(value: i32) -> i32 {
    if value > 1 { 2 + (value & 1) } else { value }
}

impl GenLayer for RiverLayer {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                let west = river_filter(src[j + (i + 1) * pw]);
                let east = river_filter(src[j + 2 + (i + 1) * pw]);
                let north = river_filter(src[j + 1 + i * pw]);
                let south = river_filter(src[j + 1 + (i + 2) * pw]);
                let center = river_filter(src[j + 1 + (i + 1) * pw]);
                out[j + i * w] =
                    if center != west || center != north || center != east || center != south {
                        RIVER
                    } else {
                        -1
                    };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- SmoothLayer ----------
struct Smooth {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for Smooth {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                let west = src[j + (i + 1) * pw];
                let east = src[j + 2 + (i + 1) * pw];
                let north = src[j + 1 + i * pw];
                let south = src[j + 1 + (i + 2) * pw];
                let mut center = src[j + 1 + (i + 1) * pw];
                if west == east && north == south {
                    self.lcg.init_random(x + j as i32, z + i as i32);
                    center = if self.lcg.next(2) == 0 { west } else { north };
                } else {
                    if west == east {
                        center = west;
                    }
                    if north == south {
                        center = north;
                    }
                }
                out[j + i * w] = center;
            }
        }
        out
    }

    seed_impl!();
}

// ---------- RareBiomeSpotLayer ----------
struct RareBiomeSpot {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

impl GenLayer for RareBiomeSpot {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                self.lcg.init_random(x + j as i32, z + i as i32);
                let center = src[j + 1 + (i + 1) * pw];
                out[j + i * w] = if self.lcg.next(57) == 0 && center == PLAINS {
                    center + 128
                } else {
                    center
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- ShoreLayer ----------
struct Shore {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

fn is_jungle_compatible(id: i32) -> bool {
    biome_type(id) == Some(7)
        || id == JUNGLE_EDGE
        || id == JUNGLE
        || id == JUNGLE_HILLS
        || id == FOREST
        || id == TAIGA
        || is_ocean(id)
}

fn is_mesa(id: i32) -> bool {
    biome_type(id) == Some(8)
}

impl Shore {
    fn replace_if_neighbor_ocean(
        &self,
        src: &[i32],
        pw: usize,
        j: usize,
        i: usize,
        center: i32,
        replacement: i32,
    ) -> i32 {
        if is_ocean(center) {
            return center;
        }
        let north = src[j + 1 + i * pw];
        let east = src[j + 2 + (i + 1) * pw];
        let west = src[j + (i + 1) * pw];
        let south = src[j + 1 + (i + 2) * pw];
        if !is_ocean(north) && !is_ocean(east) && !is_ocean(west) && !is_ocean(south) {
            center
        } else {
            replacement
        }
    }
}

impl GenLayer for Shore {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let pw = w + 2;
        let src = self.parent.fill_area(x - 1, z - 1, pw, h + 2);
        let mut out = vec![0i32; w * h];
        for i in 0..h {
            for j in 0..w {
                self.lcg.init_random(x + j as i32, z + i as i32);
                let center = src[j + 1 + (i + 1) * pw];
                let north = src[j + 1 + i * pw];
                let east = src[j + 2 + (i + 1) * pw];
                let west = src[j + (i + 1) * pw];
                let south = src[j + 1 + (i + 2) * pw];
                out[j + i * w] = if center == MUSHROOM_ISLAND {
                    if north == OCEAN || east == OCEAN || west == OCEAN || south == OCEAN {
                        MUSHROOM_ISLAND_SHORE
                    } else {
                        center
                    }
                } else if biome_type(center) == Some(7) {
                    if !is_jungle_compatible(north)
                        || !is_jungle_compatible(east)
                        || !is_jungle_compatible(west)
                        || !is_jungle_compatible(south)
                    {
                        JUNGLE_EDGE
                    } else if is_ocean(north) || is_ocean(east) || is_ocean(west) || is_ocean(south)
                    {
                        BEACH
                    } else {
                        center
                    }
                } else if center == EXTREME_HILLS
                    || center == EXTREME_HILLS_WITH_TREES
                    || center == SMALLER_EXTREME_HILLS
                {
                    self.replace_if_neighbor_ocean(&src, pw, j, i, center, STONE_BEACH)
                } else if is_snow_covered(center) {
                    self.replace_if_neighbor_ocean(&src, pw, j, i, center, COLD_BEACH)
                } else if center == MESA || center == MESA_ROCK {
                    if is_ocean(north) || is_ocean(east) || is_ocean(west) || is_ocean(south) {
                        center
                    } else if !is_mesa(north) || !is_mesa(east) || !is_mesa(west) || !is_mesa(south)
                    {
                        DESERT
                    } else {
                        center
                    }
                } else if center != OCEAN
                    && center != DEEP_OCEAN
                    && center != RIVER
                    && center != SWAMPLAND
                {
                    if !is_ocean(north) && !is_ocean(east) && !is_ocean(west) && !is_ocean(south) {
                        center
                    } else {
                        BEACH
                    }
                } else {
                    center
                };
            }
        }
        out
    }

    seed_impl!();
}

// ---------- RiverMixerLayer ----------
struct RiverMixer {
    lcg: Lcg,
    main: Arc<dyn GenLayer>,
    river: Arc<dyn GenLayer>,
}

impl GenLayer for RiverMixer {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let main = self.main.fill_area(x, z, w, h);
        let river = self.river.fill_area(x, z, w, h);
        let mut out = vec![0i32; w * h];
        for k in 0..w * h {
            out[k] = if main[k] != OCEAN && main[k] != DEEP_OCEAN {
                if river[k] == RIVER {
                    if main[k] == ICE_PLAINS {
                        FROZEN_RIVER
                    } else if main[k] != MUSHROOM_ISLAND && main[k] != MUSHROOM_ISLAND_SHORE {
                        river[k] & 255
                    } else {
                        MUSHROOM_ISLAND_SHORE
                    }
                } else {
                    main[k]
                }
            } else {
                main[k]
            };
        }
        out
    }

    fn init(&self, seed: i64) {
        self.main.init(seed);
        self.river.init(seed);
        self.lcg.init(seed);
    }
}

// ---------- VoronoiZoom ----------
struct VoronoiZoom {
    lcg: Lcg,
    parent: Arc<dyn GenLayer>,
}

fn quadrupled(value: i32) -> i32 {
    ((value as u32) << 2) as i32
}

impl GenLayer for VoronoiZoom {
    fn fill_area(&self, x: i32, z: i32, w: usize, h: usize) -> Vec<i32> {
        let x = x - 2;
        let z = z - 2;
        let px = x >> 2;
        let pz = z >> 2;
        let pw = (w >> 2) + 2;
        let ph = (h >> 2) + 2;
        let src = self.parent.fill_area(px, pz, pw, ph);
        let tw = (pw - 1) << 2;
        let mut tmp = vec![0i32; tw * ((ph - 1) << 2)];
        if ph != 1 {
            for row in 0..ph - 1 {
                let mut top_left = src[row * pw];
                let mut bottom_left = src[(row + 1) * pw];
                for col in 0..pw - 1 {
                    self.lcg
                        .init_random(quadrupled(col as i32 + px), quadrupled(row as i32 + pz));
                    let top_left_x = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6;
                    let top_left_z = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6;
                    self.lcg
                        .init_random(quadrupled(col as i32 + px + 1), quadrupled(row as i32 + pz));
                    let top_right_x = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6 + 4.0;
                    let top_right_z = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6;
                    self.lcg
                        .init_random(quadrupled(col as i32 + px), quadrupled(row as i32 + pz + 1));
                    let bottom_left_x = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6;
                    let bottom_left_z = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6 + 4.0;
                    self.lcg.init_random(
                        quadrupled(col as i32 + px + 1),
                        quadrupled(row as i32 + pz + 1),
                    );
                    let bottom_right_x = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6 + 4.0;
                    let bottom_right_z = (self.lcg.next(1024) as f32 / 1024.0 - 0.5) * 3.6 + 4.0;
                    let top_right = src[col + 1 + row * pw] & 255;
                    let bottom_right = src[col + 1 + (row + 1) * pw] & 255;
                    for dz in 0..4usize {
                        let mut index = ((row << 2) + dz) * tw + (col << 2);
                        let fz = dz as f32;
                        for dx in 0..4usize {
                            let fx = dx as f32;
                            let to_top_left = (fz - top_left_z) * (fz - top_left_z)
                                + (fx - top_left_x) * (fx - top_left_x);
                            let to_top_right = (fz - top_right_z) * (fz - top_right_z)
                                + (fx - top_right_x) * (fx - top_right_x);
                            let to_bottom_left = (fz - bottom_left_z) * (fz - bottom_left_z)
                                + (fx - bottom_left_x) * (fx - bottom_left_x);
                            let to_bottom_right = (fz - bottom_right_z) * (fz - bottom_right_z)
                                + (fx - bottom_right_x) * (fx - bottom_right_x);
                            tmp[index] = if to_top_left < to_top_right
                                && to_top_left < to_bottom_left
                                && to_top_left < to_bottom_right
                            {
                                top_left
                            } else if to_top_right < to_top_left
                                && to_top_right < to_bottom_left
                                && to_top_right < to_bottom_right
                            {
                                top_right
                            } else if to_bottom_left < to_top_left
                                && to_bottom_left < to_top_right
                                && to_bottom_left < to_bottom_right
                            {
                                bottom_left
                            } else {
                                bottom_right
                            };
                            index += 1;
                        }
                    }
                    top_left = top_right;
                    bottom_left = bottom_right;
                }
            }
        }
        let mut out = vec![0i32; w * h];
        for row in 0..h {
            let off = (row + (z & 3) as usize) * tw + (x & 3) as usize;
            out[row * w..(row + 1) * w].copy_from_slice(&tmp[off..off + w]);
        }
        out
    }

    seed_impl!();
}

// ---------- Layer::getDefaultLayers ----------

/// `ZoomLayer::zoom`：每层种子都是 `seed + 1`。
fn zoom(seed: u32, layer: Arc<dyn GenLayer>, count: i32) -> Arc<dyn GenLayer> {
    let mut result = layer;
    for _ in 0..count {
        result = Arc::new(Zoom::new(seed + 1, result, false));
    }
    result
}

fn get_default_layers(_seed: i64, kind: GeneratorType) -> (Arc<dyn GenLayer>, Arc<dyn GenLayer>) {
    let mut layer: Arc<dyn GenLayer> = Arc::new(Island { lcg: Lcg::new(1) });
    layer = Arc::new(Zoom::new(2000, layer, true)); // FuzzyZoom
    layer = Arc::new(AddIsland {
        lcg: Lcg::new(1),
        parent: layer,
    });
    layer = Arc::new(Zoom::new(2001, layer, false));
    layer = Arc::new(AddIsland {
        lcg: Lcg::new(2),
        parent: layer,
    });
    layer = Arc::new(AddIsland {
        lcg: Lcg::new(50),
        parent: layer,
    });
    layer = Arc::new(AddIsland {
        lcg: Lcg::new(70),
        parent: layer,
    });
    layer = Arc::new(RemoveTooMuchOcean {
        lcg: Lcg::new(2),
        parent: layer,
    });
    layer = Arc::new(AddSnow {
        lcg: Lcg::new(2),
        parent: layer,
    });
    layer = Arc::new(AddIsland {
        lcg: Lcg::new(3),
        parent: layer,
    });
    layer = Arc::new(AddEdge {
        lcg: Lcg::new(2),
        parent: layer,
        mode: EdgeMode::CoolWarm,
    });
    layer = Arc::new(AddEdge {
        lcg: Lcg::new(2),
        parent: layer,
        mode: EdgeMode::HeatIce,
    });
    layer = Arc::new(AddEdge {
        lcg: Lcg::new(3),
        parent: layer,
        mode: EdgeMode::IntroduceSpecial,
    });
    layer = Arc::new(Zoom::new(2002, layer, false));
    layer = Arc::new(Zoom::new(2003, layer, false));
    layer = Arc::new(AddIsland {
        lcg: Lcg::new(4),
        parent: layer,
    });
    layer = Arc::new(AddMushroomIsland {
        lcg: Lcg::new(5),
        parent: layer,
    });
    layer = Arc::new(AddDeepOcean {
        lcg: Lcg::new(4),
        parent: layer,
    });
    // 源码这里是 zoom(1000, layer, 0)，无操作。

    let zoom_count = if kind == GeneratorType::Legacy { 2 } else { 4 };

    let mut river: Arc<dyn GenLayer> = layer.clone();
    river = Arc::new(RiverInit {
        lcg: Lcg::new(100),
        parent: river,
    });

    let mut biome: Arc<dyn GenLayer> = Arc::new(BiomeInit::new(200, layer, kind));
    biome = zoom(1000, biome, 2);
    biome = Arc::new(BiomeEdge {
        lcg: Lcg::new(1000),
        parent: biome,
        swamp_edges: kind == GeneratorType::Infinite,
    });

    let hills_river = zoom(1000, river.clone(), 2);
    biome = Arc::new(RegionHills {
        lcg: Lcg::new(1000),
        parent: biome,
        river: hills_river,
    });

    river = zoom(1000, river, 2);
    river = zoom(1000, river, zoom_count);
    river = Arc::new(RiverLayer {
        lcg: Lcg::new(1),
        parent: river,
    });
    river = Arc::new(Smooth {
        lcg: Lcg::new(1000),
        parent: river,
    });

    biome = Arc::new(RareBiomeSpot {
        lcg: Lcg::new(1001),
        parent: biome,
    });
    for i in 0..zoom_count {
        biome = Arc::new(Zoom::new(1000 + i as u32, biome, false));
        if i == 0 {
            biome = Arc::new(AddIsland {
                lcg: Lcg::new(3),
                parent: biome,
            });
        }
        if i == 1 {
            biome = Arc::new(Shore {
                lcg: Lcg::new(1000),
                parent: biome,
            });
        }
    }
    biome = Arc::new(Smooth {
        lcg: Lcg::new(1000),
        parent: biome,
    });
    biome = Arc::new(RiverMixer {
        lcg: Lcg::new(100),
        main: biome,
        river,
    });
    let block: Arc<dyn GenLayer> = Arc::new(VoronoiZoom {
        lcg: Lcg::new(10),
        parent: biome.clone(),
    });
    (biome, block)
}

/// biome 生成器。内部链只在构造时建一次，`chunk_biomes` 可反复调用。
#[derive(Clone)]
pub struct BiomeGen {
    chain: Arc<dyn GenLayer>,
    /// `biomeLayer`：4 格分辨率、未经 VoronoiZoom 的原始 biome（`getHeights` 用）
    raw: Arc<dyn GenLayer>,
    cache: RefCell<HashMap<(i32, i32), Arc<[u8; 256]>>>,
    /// 4 格分辨率原始 biome 的单点缓存（村庄 `containsOnly` 用）
    raw_cells: RefCell<HashMap<(i32, i32), u8>>,
}

impl BiomeGen {
    pub fn new(seed: i64) -> Self {
        let (raw, block) = get_default_layers(seed, GeneratorType::Infinite);
        block.init(seed);
        raw.init(seed);
        Self {
            chain: block,
            raw,
            cache: RefCell::new(HashMap::new()),
            raw_cells: RefCell::new(HashMap::new()),
        }
    }

    /// 4 格分辨率原始 biome 的单点查询（坐标是 raw 网格坐标）
    pub fn raw_biome_at(&self, rx: i32, rz: i32) -> u8 {
        if let Some(value) = self.raw_cells.borrow().get(&(rx, rz)) {
            return *value;
        }
        let src = self.raw.fill_area(rx, rz, 1, 1);
        let value = (src[0] & 0xFF) as u8;
        self.raw_cells.borrow_mut().insert((rx, rz), value);
        value
    }

    /// 16x16 个 block 的 biome id，索引为 `x + z * 16`（带 chunk 级缓存）。
    pub fn chunk_biomes(&self, cx: i32, cz: i32) -> Arc<[u8; 256]> {
        if let Some(v) = self.cache.borrow().get(&(cx, cz)) {
            return v.clone();
        }
        let v: Arc<[u8; 256]> = Arc::new(self.compute_chunk(cx, cz));
        self.cache.borrow_mut().insert((cx, cz), v.clone());
        v
    }

    /// `BiomeSource::fillBiomeData` 用 `blockLayer` 按区块方块坐标取 16x16。
    fn compute_chunk(&self, cx: i32, cz: i32) -> [u8; 256] {
        const N: i32 = 16;
        let src = self.chain.fill_area(cx * N, cz * N, N as usize, N as usize);
        let mut out = [0u8; 256];
        for i in 0..N as usize * N as usize {
            out[i] = (src[i] & 0xFF) as u8;
        }
        out
    }

    /// 单个 block 的 biome。
    pub fn biome_at(&self, x: i32, z: i32) -> u8 {
        self.chunk_biomes(x >> 4, z >> 4)[(x & 15) as usize + (z & 15) as usize * 16]
    }

    /// `BiomeSource::fillRawBiomeData(biomes, chunkX*4-2, chunkZ*4-2)`：
    /// 4 格分辨率的 10×10 原始 biome，索引 `[x][z]`。
    /// 这是 `getHeights` 加权用的那一份，**不是** VoronoiZoom 之后的逐 block biome。
    pub fn raw_biomes(&self, chunk_x: i32, chunk_z: i32) -> [[u8; 10]; 10] {
        let src = self
            .raw
            .fill_area(chunk_x * 4 - 2, chunk_z * 4 - 2, 10, 10);
        let mut out = [[0u8; 10]; 10];
        for i in 0..10usize {
            for j in 0..10usize {
                out[i][j] = (src[i + j * 10] & 0xFF) as u8;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_is_deterministic() {
        let a = BiomeGen::new(1152860609);
        let b = BiomeGen::new(1152860609);
        for cx in -3..3 {
            for cz in -3..3 {
                assert_eq!(*a.chunk_biomes(cx, cz), *b.chunk_biomes(cx, cz));
            }
        }
    }

    #[test]
    fn generated_ids_are_valid_biomes() {
        let biomes = BiomeGen::new(1152860609);
        for cx in -8..8 {
            for cz in -8..8 {
                for id in biomes.chunk_biomes(cx, cz).iter() {
                    assert!(biome_exists(*id as i32), "未定义的 biome id {id}");
                }
            }
        }
    }

    #[test]
    fn land_and_ocean_both_exist() {
        let biomes = BiomeGen::new(1152860609);
        let mut ocean = 0;
        let mut land = 0;
        for cx in -16..16 {
            for cz in -16..16 {
                for id in biomes.chunk_biomes(cx, cz).iter() {
                    if is_ocean(*id as i32) {
                        ocean += 1;
                    } else {
                        land += 1;
                    }
                }
            }
        }
        assert!(ocean > 0 && land > 0, "ocean={ocean} land={land}");
    }
}
