//! 结构 Feature 的移植。
//!
//! 已移植：村庄（`VillageFeature`，T18）、废弃矿井（`MineshaftFeature`，T17）、
//! 要塞（`StrongholdFeature` 与 12 种片段，T19）、散落结构
//! （`RandomScatteredLargeFeature`：沙漠金字塔 + 沼泽女巫小屋，T20）
//! 与地牢（`MonsterRoomFeature`）。

pub mod bounding_box;
pub mod mineshaft;
pub mod monster_room;
pub mod piece;
pub mod scattered;
pub mod stronghold;
pub mod village;
