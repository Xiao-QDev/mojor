//! MCPE 0.14.1 的人口（装饰）阶段。
//!
//! 结构对应真源码 `world/level/levelgen`：
//! * `material`：方块材质/光照表，`heightmap`、`getTopSolidBlock` 等助手的依据
//! * `large_cave`：`loadChunk` 里的 `LargeCaveFeature`
//! * `lake`：`postProcess` 开头的 `LakeFeature`（水湖/岩浆湖）
//! * `decorator` / `features` / `structures`：`postProcess` 里的装饰与结构
//!
//! 所有随机数都来自 [`McpeRandom`](crate::level::generator::vanilla::mcpe_random::McpeRandom)，
//! 与地形阶段共用同一个实例，阶段之间不重新播种。

pub mod biome_config;
pub mod biome_surface;
pub mod decorator;
pub mod features;
pub mod lake;
pub mod large_cave;
pub mod liquid;
pub mod material;
pub mod seasons;
pub mod structures;
pub mod water;

use crate::level::format::chunk::Chunk;
use crate::level::generator::vanilla::mcpe_random::McpeRandom;

use self::material::light_block;

/// `LevelChunk::recalcHeightmap`：最高遮光方块 y + 1，整列透光时为 0。
///
/// `loadChunk` 结束、`postProcess` 开始前算一次；之后的装饰写方块不再更新它，
/// 所以装饰器里的 `getHeightmap` 读到的始终是“纯地形 + 洞穴”的快照。
pub fn recalc_heightmap(chunk: &mut Chunk) {
    for x in 0..16usize {
        for z in 0..16usize {
            let mut height = 127usize;
            while height > 0 && light_block(chunk.block(x, height - 1, z)) == 0 {
                height -= 1;
            }
            chunk.set_height(x, z, height as u8);
        }
    }
}

/// `RandomLevelSource::postProcess` 的湖泊/装饰种子。
///
/// 源码先 `setSeed(世界种子)` 抽两个奇数比例，再按
/// `世界种子 ^ (cz*j1 + cx*i1)` 播种；湖泊（第 340-344 行）与群系装饰
/// （第 378-383 行）抽的是同一对比例，所以两者的初始随机源相同。
pub fn post_process_seed(level_seed: u32, chunk_x: i32, chunk_z: i32) -> u32 {
    let mut random = McpeRandom::new(level_seed);
    let i1 = random.next_int31() / 2 * 2 + 1;
    let j1 = random.next_int31() / 2 * 2 + 1;
    let seed = chunk_z
        .wrapping_mul(j1)
        .wrapping_add(chunk_x.wrapping_mul(i1));
    level_seed ^ seed as u32
}
