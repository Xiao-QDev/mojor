//! MCPE 0.14.1 `util/Random.h` 的逐行移植。
//!
//! 与 `std::mt19937` 的差别都保留了，人口阶段依赖这些细节：
//! * `set_seed` 之后 `index = 624`，首次取值时归零而不是立刻跑一轮 twist
//! * `genrand_int32` 的 twist 是**原地**逐元素更新，`i >= 227` 时读到的是
//!   本轮已改写的 `mt[i-227]`
//! * `index > 624` 的重初始化分支（种子 5489）在实际调用序列里不可达，但保留
//! * `next_int(n)` 是 `u32 % n`，`next_int()` 是 `u32 >> 1`
//!
//! 所有人口阶段代码只接受这个类型，禁止混用 `NukkitRandom`（Java LCG）。

/// MT19937 状态字数量
const N: usize = 624;
/// twist 中 `i < N - M` 的分界
const M: usize = 397;
/// `nextInt()` 与 `nextFloat()` 共用的圆整系数 2^-32
const RECIP: f32 = 2.328_306_4e-10;

/// MCPE 的 `Random`（成员布局与 `Random.h` 一致）
#[derive(Clone)]
pub struct McpeRandom {
    seed_bits: u32,
    mt: [u32; N],
    index: u32,
    have_next_next_gaussian: bool,
    next_next_gaussian: f32,
}

impl McpeRandom {
    pub fn new(seed: u32) -> Self {
        // mt 全零只是占位，set_seed 会整体重写
        let mut random = Self {
            seed_bits: 0,
            mt: [0u32; N],
            index: N as u32,
            have_next_next_gaussian: false,
            next_next_gaussian: 0.0,
        };
        random.set_seed(seed);
        random
    }

    /// MT 状态全零、`index == 624`。
    ///
    /// `BlockTickingQueue` 的液体 tick 用这个状态（`Random.h` 的零初始化构造），
    /// 与 `new(0)` 不同：所有 genrand 输出恒为 0。
    pub fn zero_state() -> Self {
        Self {
            seed_bits: 0,
            mt: [0u32; N],
            index: N as u32,
            have_next_next_gaussian: false,
            next_next_gaussian: 0.0,
        }
    }

    pub fn set_seed(&mut self, seed: u32) {
        self.seed_bits = seed;
        self.have_next_next_gaussian = false;
        self.next_next_gaussian = 0.0;
        self.mt[0] = seed;
        // C++ 的 for 循环结束后 index == 624
        for i in 1..N {
            let prev = self.mt[i - 1];
            self.mt[i] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        self.index = N as u32;
    }

    pub fn seed(&self) -> u32 {
        self.seed_bits
    }

    pub fn genrand_int32(&mut self) -> u32 {
        const MAG01: [u32; 2] = [0x0, 0x9908_b0df];
        if self.index > N as u32 {
            self.mt[0] = 5489;
            for i in 1..N {
                let prev = self.mt[i - 1];
                self.mt[i] = 1_812_433_253u32
                    .wrapping_mul(prev ^ (prev >> 30))
                    .wrapping_add(i as u32);
            }
            self.index = 0;
        } else if self.index == N as u32 {
            self.index = 0;
        }
        let i = self.index as usize;
        let y;
        if i < N - M {
            y = (self.mt[i] & 0x8000_0000) | (self.mt[i + 1] & 0x7fff_ffff);
            self.mt[i] = self.mt[i + M] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
        } else if i < N - 1 {
            y = (self.mt[i] & 0x8000_0000) | (self.mt[i + 1] & 0x7fff_ffff);
            self.mt[i] = self.mt[i - (N - M)] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
        } else {
            y = (self.mt[N - 1] & 0x8000_0000) | (self.mt[0] & 0x7fff_ffff);
            self.mt[N - 1] = self.mt[M - 1] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
        }
        let mut y = self.mt[i];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// `Random::nextFloat()`：先乘 2^-32 再截成 f32
    pub fn next_float(&mut self) -> f32 {
        self.genrand_int32() as f32 * RECIP
    }

    /// `Random::nextInt(n)`：无符号取模，n == 0 返回 0
    pub fn next_int(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            self.genrand_int32() % n
        }
    }

    /// `Random::nextInt()`：`[0, 2^31)` 的无参版本
    pub fn next_int31(&mut self) -> i32 {
        (self.genrand_int32() >> 1) as i32
    }

    pub fn next_boolean(&mut self) -> bool {
        (self.genrand_int32() & 0x0800_0000) != 0
    }

    /// `Random::nextGaussian()`：极坐标法，第二次调用直接返回缓存值
    pub fn next_gaussian(&mut self) -> f32 {
        if self.have_next_next_gaussian {
            self.have_next_next_gaussian = false;
            return self.next_next_gaussian;
        }
        let mut v1;
        let mut v2;
        let mut s;
        loop {
            v1 = self.next_float() * 2.0 - 1.0;
            v2 = self.next_float() * 2.0 - 1.0;
            s = v1 * v1 + v2 * v2;
            if !(s >= 1.0 || s == 0.0) {
                break;
            }
        }
        let multiplier = (s.ln() * -2.0 / s).sqrt();
        self.next_next_gaussian = v2 * multiplier;
        self.have_next_next_gaussian = true;
        v1 * multiplier
    }
}

#[cfg(test)]
// 黄金向量必须写满 f32 的有效数字才能逐位复现 C++ 的 float
#[allow(clippy::excessive_precision)]
mod tests {
    use super::*;

    // 以下常量由 `g++ -I. /tmp/mtgen2.cpp` 直接包含真源码 util/Random.h 生成

    /// seed 0 的前 16 个 genrand_int32
    #[test]
    fn golden_genrand_seed_0() {
        let mut r = McpeRandom::new(0);
        let got: Vec<u32> = (0..16).map(|_| r.genrand_int32()).collect();
        assert_eq!(
            got,
            vec![
                2357136044, 2546248239, 3071714933, 3626093760, 2588848963, 3684848379,
                2340255427, 3638918503, 1819583497, 2678185683, 2774094101, 1650906866,
                1879422756, 1277901399, 3830135878, 243580376,
            ]
        );
    }

    #[test]
    fn golden_genrand_seed_1() {
        let mut r = McpeRandom::new(1);
        let got: Vec<u32> = (0..16).map(|_| r.genrand_int32()).collect();
        assert_eq!(
            got,
            vec![
                1791095845, 4282876139, 3093770124, 4005303368, 491263, 550290313, 1298508491,
                4290846341, 630311759, 1013994432, 396591248, 1703301249, 799981516, 1666063943,
                1484172013, 2876537340,
            ]
        );
    }

    #[test]
    fn golden_genrand_seed_42() {
        let mut r = McpeRandom::new(42);
        let got: Vec<u32> = (0..16).map(|_| r.genrand_int32()).collect();
        assert_eq!(
            got,
            vec![
                1608637542, 3421126067, 4083286876, 787846414, 3143890026, 3348747335, 2571218620,
                2563451924, 670094950, 1914837113, 669991378, 429389014, 249467210, 1972458954,
                3720198231, 1433267572,
            ]
        );
    }

    /// test2 存档的种子（`0xCA00E0FC`）
    #[test]
    fn golden_genrand_seed_test2() {
        let mut r = McpeRandom::new(3_388_882_364);
        let got: Vec<u32> = (0..16).map(|_| r.genrand_int32()).collect();
        assert_eq!(
            got,
            vec![
                1535556904, 446586623, 3895337500, 2511194601, 218024252, 2663420116, 1097897496,
                864932385, 4195840719, 3227460302, 899214484, 1216842624, 2879964105, 3200316301,
                3337744971, 3378665658,
            ]
        );
    }

    #[test]
    fn golden_next_int16() {
        for (seed, want) in [
            (
                0u32,
                vec![12u32, 15, 5, 0, 3, 11, 3, 7, 9, 3, 5, 2, 4, 7, 6, 8],
            ),
            (
                1,
                vec![5, 11, 12, 8, 15, 9, 11, 5, 15, 0, 0, 1, 12, 7, 13, 12],
            ),
            (
                42,
                vec![6, 3, 12, 14, 10, 7, 12, 4, 6, 9, 2, 6, 10, 10, 7, 4],
            ),
            (
                3_388_882_364,
                vec![8, 15, 12, 9, 12, 4, 8, 1, 15, 14, 4, 0, 9, 13, 11, 10],
            ),
        ] {
            let mut r = McpeRandom::new(seed);
            let got: Vec<u32> = (0..16).map(|_| r.next_int(16)).collect();
            assert_eq!(got, want, "seed {seed}");
        }
        // n == 0 直接返回 0 且不消耗随机数
        let mut r = McpeRandom::new(42);
        for _ in 0..16 {
            assert_eq!(r.next_int(0), 0);
        }
        assert_eq!(r.genrand_int32(), 1608637542);
    }

    #[test]
    fn golden_next_int31() {
        for (seed, want) in [
            (
                0u32,
                vec![
                    1178568022i32, 1273124119, 1535857466, 1813046880, 1294424481, 1842424189,
                    1170127713, 1819459251, 909791748, 1339092841, 1387047050, 825453433, 939711378,
                    638950699, 1915067939, 121790188,
                ],
            ),
            (
                3_388_882_364,
                vec![
                    767778452, 223293311, 1947668750, 1255597300, 109012126, 1331710058, 548948748,
                    432466192, 2097920359, 1613730151, 449607242, 608421312, 1439982052, 1600158150,
                    1668872485, 1689332829,
                ],
            ),
        ] {
            let mut r = McpeRandom::new(seed);
            let got: Vec<i32> = (0..16).map(|_| r.next_int31()).collect();
            assert_eq!(got, want, "seed {seed}");
        }
    }

    /// 9 位有效数字即可让 f32 精确往返，字面量就是 C++ 里那个 float
    #[test]
    fn golden_next_float() {
        for (seed, want) in [
            (
                0u32,
                vec![
                    0.548813522f32, 0.592844605, 0.715189338, 0.844265759, 0.602763355, 0.857945621,
                    0.544883192, 0.847251713, 0.423654795, 0.623563707, 0.64589411, 0.384381711,
                    0.437587202, 0.297534615, 0.891772985, 0.0567129776,
                ],
            ),
            (
                1,
                vec![
                    0.41702199, 0.997184813, 0.720324516, 0.932557344, 0.00011438108, 0.128124446,
                    0.30233258, 0.999040544, 0.146755889, 0.236088976, 0.0923385918, 0.396580726,
                    0.186260208, 0.387910753, 0.34556073, 0.669746041,
                ],
            ),
            (
                42,
                vec![
                    0.37454012, 0.796543002, 0.95071429, 0.183434784, 0.731993914, 0.779690981,
                    0.598658502, 0.596850157, 0.156018645, 0.445832759, 0.15599452, 0.0999749228,
                    0.0580836125, 0.4592489, 0.866176128, 0.333708614,
                ],
            ),
            (
                3_388_882_364,
                vec![
                    0.357524693, 0.103979051, 0.906953931, 0.584683061, 0.0507627279, 0.62012583,
                    0.255624175, 0.201382771, 0.976920307, 0.751451671, 0.209364682, 0.283318251,
                    0.670543909, 0.745131731, 0.777129292, 0.786656916,
                ],
            ),
        ] {
            let mut r = McpeRandom::new(seed);
            for (i, want) in want.iter().enumerate() {
                let got = r.next_float();
                assert_eq!(got.to_bits(), want.to_bits(), "seed {seed} 第 {i} 个");
            }
        }
    }

    #[test]
    fn golden_next_boolean() {
        for (seed, want) in [
            (
                0u32,
                [1u8, 0, 0, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 1, 0, 1].to_vec(),
            ),
            (
                1,
                [1, 1, 1, 1, 0, 0, 1, 1, 0, 1, 0, 0, 1, 0, 1, 1].to_vec(),
            ),
            (
                42,
                [1, 1, 0, 1, 1, 0, 1, 1, 0, 0, 0, 1, 1, 0, 1, 0].to_vec(),
            ),
            (
                3_388_882_364,
                [1, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 1, 1, 0, 1].to_vec(),
            ),
        ] {
            let mut r = McpeRandom::new(seed);
            let got: Vec<u8> = (0..16).map(|_| r.next_boolean() as u8).collect();
            assert_eq!(got, want, "seed {seed}");
        }
    }

    /// 700 个 genrand 的 FNV-1a，跨过 624 边界，检验 twist 是否为原地更新
    #[test]
    fn golden_crosses_twist() {
        for (seed, want) in [
            (0u32, 3_001_260_983u32),
            (1, 2_281_779_361),
            (42, 778_214_090),
            (3_388_882_364, 3_599_723_270),
        ] {
            let mut r = McpeRandom::new(seed);
            let mut hash = 2_166_136_261u32;
            for _ in 0..700 {
                let v = r.genrand_int32();
                for b in 0..4 {
                    hash ^= (v >> (8 * b)) & 0xff;
                    hash = hash.wrapping_mul(16_777_619);
                }
            }
            assert_eq!(hash, want, "seed {seed}");
        }
    }

    /// set_seed 可以重复播种，且回到序列开头
    #[test]
    fn reseed_restarts_sequence() {
        let mut r = McpeRandom::new(1);
        let first: Vec<u32> = (0..8).map(|_| r.genrand_int32()).collect();
        r.set_seed(42);
        let _: Vec<u32> = (0..5).map(|_| r.genrand_int32()).collect();
        r.set_seed(1);
        let again: Vec<u32> = (0..8).map(|_| r.genrand_int32()).collect();
        assert_eq!(first, again);
    }

    #[test]
    fn clone_continues_sequence() {
        let mut r = McpeRandom::new(3_388_882_364);
        let _: Vec<u32> = (0..100).map(|_| r.genrand_int32()).collect();
        let mut c = r.clone();
        let a: Vec<u32> = (0..50).map(|_| r.genrand_int32()).collect();
        let b: Vec<u32> = (0..50).map(|_| c.genrand_int32()).collect();
        assert_eq!(a, b);
    }

    /// 偶数次调用中的第二次直接返回缓存值，不消耗随机数
    #[test]
    fn gaussian_caches_second_value() {
        let mut twice = McpeRandom::new(7);
        let g1 = twice.next_gaussian();
        let g2 = twice.next_gaussian();
        let after_two = twice.genrand_int32();

        let mut once = McpeRandom::new(7);
        let _ = once.next_gaussian();
        let after_one = once.genrand_int32();

        assert_eq!(after_two, after_one);
        assert_ne!(g1, g2);
        assert!(g1.is_finite() && g2.is_finite());
    }
}
