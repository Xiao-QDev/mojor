//! 忠实还原 MCPE 0.14.3 原版（vanilla）世界生成。
//!
//! - `terrain`：密度网格 + 三线性插值 + 表面层
//! - `genlayer`：GenLayer biome 链
//! - `mcpe_random`：真源码 `util/Random.h` 的 MT19937（人口阶段唯一随机源）
//! - `mcpe_math`：`Math::sin/cos` 的 65536 项查表与 `floor`
//! - `mcpe_noise`：MCPE 的 Perlin 噪声栈
//! - `population`：loadChunk 后的 postProcess 阶段（湖泊/村庄/废弃矿井/要塞/散落结构/地牢/矿脉/树/植被/液体）
//!
//! 共享基础设施（方块 ID、biome 表、噪声原语、随机数、`GenWorld`）
//! 留在上一层 `super`，不属于任何单一生成器。

pub mod genlayer;
pub mod mcpe_math;
pub mod mcpe_noise;
pub mod mcpe_random;
pub mod population;
pub mod terrain;

pub use terrain::TerrainGenerator;
