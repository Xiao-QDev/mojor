//! MCPE `util/Math.h` / `Math.cpp` 的最小移植：常量与正弦查找表。
//!
//! 0.14 的 `Math::sin/cos` 不是 libm，而是 65536 项查表：
//! `mSin[i] = (float)sin((double)((float)i * 9.58738019e-05f))`，
//! 下标为 `(int)(value * 10430.3779f) & 0xffff`，cos 在取整前先加 16384。
//! 矿物、树木等特征的方向计算依赖这份表的精确值，不能用 `f32::sin` 代替。

// 常量保留 Math.cpp 的完整字面量，方便逐字对照（f32 下与短写同值）
#![allow(clippy::excessive_precision)]

use std::sync::LazyLock;

/// `Math::PI`
pub const PI: f32 = 3.141_592_74;
/// `Math::TAU`
pub const TAU: f32 = 6.283_185_48;

/// `Math::mSinScale`
const SIN_SCALE: f32 = 10_430.377_9;

static SIN_TABLE: LazyLock<Box<[f32; 65536]>> = LazyLock::new(|| {
    let mut table = Box::new([0.0f32; 65536]);
    for (i, slot) in table.iter_mut().enumerate().skip(1) {
        // 与 Math.cpp 的 SinTableInit 完全一致：先落 f32 再提升为 double 求 sin。
        let angle = i as f32 * 9.587_380_19e-05;
        *slot = (angle as f64).sin() as f32;
    }
    table
});

/// `Math::sin`：查表，不插值
#[inline]
pub fn sin(value: f32) -> f32 {
    SIN_TABLE[((value * SIN_SCALE) as i32 & 0xffff) as usize]
}

/// `Math::cos`
#[inline]
pub fn cos(value: f32) -> f32 {
    SIN_TABLE[((value * SIN_SCALE + 16384.0) as i32 & 0xffff) as usize]
}

/// `BlockPos(float,float,float)` / `BlockPos(Vec3)` 的取整规则：`floorf`
#[inline]
pub fn floor_to_i32(value: f32) -> i32 {
    value.floor() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_table_matches_source_formula() {
        // 对若干角度按源码公式重算期望值（下标口径也照抄）
        for angle in [0.0f32, 0.25, 0.5, 1.0, -0.5, 3.0] {
            let idx = ((angle * SIN_SCALE) as i32 & 0xffff) as usize;
            let expected = if idx == 0 {
                0.0f32
            } else {
                ((idx as f32 * 9.587_380_19e-05) as f64).sin() as f32
            };
            assert_eq!(sin(angle), expected, "angle={angle}");
        }
    }

    #[test]
    fn cos_is_quarter_turn_shifted() {
        // cos(0) = 1, sin(0) = 0
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(sin(0.0), 0.0);
        // 表格不是精确的 libm：pi/2 处只会非常接近 1
        assert!((sin(PI / 2.0) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn floor_matches_floorf() {
        assert_eq!(floor_to_i32(2.9), 2);
        assert_eq!(floor_to_i32(-2.1), -3);
        assert_eq!(floor_to_i32(0.0), 0);
    }
}
