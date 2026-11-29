//! 人口阶段的 `Feature` 实现。
//!
//! 每个子模块对应真源码 `world/level/levelgen/feature/*.cpp` 里的一个类，
//! 统一以 `GenWorld` + `McpeRandom` 为接口，不直接持有区块。

pub mod blobs;
pub mod ore;
pub mod plants;
pub mod trees;
