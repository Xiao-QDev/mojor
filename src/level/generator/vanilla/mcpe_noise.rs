//! MCPE 0.14.3 地形噪声引擎（按 libminecraftpe.so 反汇编还原）。
//!
//! 与 `example/mcpe_reader/mcpe_noise.py` 逐点等价：
//! * 随机数用 [`McpeRandom`]（见 `mcpe_random.rs`，即真源码 `util/Random.h`）
//! * `ImprovedNoise`：3 个 offset = `nextFloat()*256`，再 256 次 `nextInt(256-i)` 洗牌
//! * 多八度第 i 层：坐标与 scale 都乘 `0.5^i`，输出乘 `2^i`（div 约定）

use super::mcpe_random::McpeRandom;

/// 真源码的 `ImprovedNoise` 全程用 `float`，这里必须逐位照抄 f32 运算，
/// 否则地形密度会在阈值附近出现少量翻转，无法与存档逐格一致。
#[derive(Clone)]
pub struct ImprovedNoise {
    xo: f32,
    yo: f32,
    zo: f32,
    p: [u8; 512],
}

#[inline]
fn fade(t: f32) -> f32 {
    t * t * t * ((t * 6.0 - 15.0) * t + 10.0)
}

#[inline]
fn grad(hash: usize, x: f32, y: f32, z: f32) -> f32 {
    let h = hash & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 {
        y
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    (if h & 1 != 0 { -u } else { u }) + (if h & 2 != 0 { -v } else { v })
}

/// `ImprovedNoise::_grad2`：2D 快速路径的梯度，y 分量恒为 0
#[inline]
fn grad2(hash: usize, x: f32, z: f32) -> f32 {
    let h = hash & 15;
    let u = x * (1 - ((h & 8) >> 3)) as f32;
    let v = if h < 4 {
        0.0
    } else if h == 12 || h == 14 {
        x
    } else {
        z
    };
    (if h & 1 != 0 { -u } else { u }) + (if h & 2 != 0 { -v } else { v })
}

#[inline]
fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + (b - a) * t
}

impl ImprovedNoise {
    pub fn new(rnd: &mut McpeRandom) -> Self {
        // `nextFloat()` 是 float，乘 256 也在 float 里完成
        let xo = rnd.next_float() * 256.0;
        let yo = rnd.next_float() * 256.0;
        let zo = rnd.next_float() * 256.0;
        let mut perm = [0u8; 256];
        for (i, v) in perm.iter_mut().enumerate() {
            *v = i as u8;
        }
        for i in 0..256usize {
            let j = i + rnd.next_int((256 - i) as u32) as usize;
            perm.swap(i, j);
        }
        let mut p = [0u8; 512];
        p[..256].copy_from_slice(&perm);
        p[256..].copy_from_slice(&perm);
        Self { xo, yo, zo, p }
    }

    /// 坐标为“世界坐标 + offset”，即 `ImprovedNoise::_noise`
    pub fn sample(&self, x: f32, y: f32, z: f32) -> f32 {
        let x = x + self.xo;
        let y = y + self.yo;
        let z = z + self.zo;
        let xf0 = x.floor();
        let yf0 = y.floor();
        let zf0 = z.floor();
        let dx = x - xf0;
        let dy = y - yf0;
        let dz = z - zf0;
        let ix = (xf0 as i64 & 255) as usize;
        let iy = (yf0 as i64 & 255) as usize;
        let iz = (zf0 as i64 & 255) as usize;
        let u = fade(dx);
        let v = fade(dy);
        let w = fade(dz);
        let p = |i: usize| self.p[i] as usize;
        let a = p(ix) + iy;
        let b = p(ix + 1) + iy;
        let aa = p(a) + iz;
        let ab = p(a + 1) + iz;
        let ba = p(b) + iz;
        let bb = p(b + 1) + iz;
        let l1 = lerp;
        let x1 = l1(u, grad(p(aa), dx, dy, dz), grad(p(ba), dx - 1.0, dy, dz));
        let x2 = l1(u, grad(p(ab), dx, dy - 1.0, dz), grad(p(bb), dx - 1.0, dy - 1.0, dz));
        let y1 = l1(v, x1, x2);
        let x3 = l1(u, grad(p(aa + 1), dx, dy, dz - 1.0),
                  grad(p(ba + 1), dx - 1.0, dy, dz - 1.0));
        let x4 = l1(u, grad(p(ab + 1), dx, dy - 1.0, dz - 1.0),
                  grad(p(bb + 1), dx - 1.0, dy - 1.0, dz - 1.0));
        let y2 = l1(v, x3, x4);
        l1(w, y1, y2)
    }

    /// `ImprovedNoise::_readArea` 在 `ySize == 1` 时的 2D 快速路径：
    /// 完全忽略 `pos.y` 与 `yo`，近角用 `_grad2`、远角用 `_grad(y=0)`。
    /// 地形深度噪声（`depthNoise`）走的就是这条路径。
    fn read_area_2d(
        &self,
        out: &mut [f32],
        pos: (f32, f32),
        sx: usize,
        sz: usize,
        scale: (f32, f32),
        amplitude: f32,
    ) {
        let mut index = 0usize;
        for ix in 0..sx {
            let fx_full = self.xo + (ix as f32 + pos.0) * scale.0;
            let fx_floor = fx_full.floor();
            let x = (fx_floor as i64 & 255) as usize;
            let fx = fx_full - fx_floor;
            let fade_x = fade(fx);
            for iz in 0..sz {
                let fz_full = self.zo + (iz as f32 + pos.1) * scale.1;
                let fz_floor = fz_full.floor();
                let z = (fz_floor as i64 & 255) as usize;
                let fz = fz_full - fz_floor;
                let fade_z = fade(fz);
                let p = |i: usize| self.p[i] as usize;
                let aa = p(p(x)) + z;
                let ba = p(p(x + 1)) + z;
                let near_z = lerp(
                    fade_x,
                    grad2(p(aa), fx, fz),
                    grad(p(ba), fx - 1.0, 0.0, fz),
                );
                let far_z = lerp(
                    fade_x,
                    grad(p(aa + 1), fx, 0.0, fz - 1.0),
                    grad(p(ba + 1), fx - 1.0, 0.0, fz - 1.0),
                );
                out[index] += lerp(fade_z, near_z, far_z) * amplitude;
                index += 1;
            }
        }
    }

    /// `ImprovedNoise::_readArea` 的 `ySize > 1` 路径。
    ///
    /// 源码里有一个 `lastY` 缓存：当 y 方向格点没变时直接复用上一轮算出的
    /// 四角梯度值（`a/b/c/d`），而 `a/b/c/d` 里其实含上一轮的 `fy`。
    /// 这是真源码的行为（不是等价优化），地形密度必须照抄才能对上存档。
    #[allow(clippy::too_many_arguments)]
    fn read_area_3d(
        &self,
        out: &mut [f32],
        pos: (f32, f32, f32),
        sx: usize,
        sy: usize,
        sz: usize,
        scale: (f32, f32, f32),
        amplitude: f32,
    ) {
        let p = |i: usize| self.p[i] as usize;
        let mut index = 0usize;
        let mut last_y = i32::MIN;
        let mut a = 0.0f32;
        let mut b = 0.0f32;
        let mut c = 0.0f32;
        let mut d = 0.0f32;
        for ix in 0..sx {
            let fx_full = self.xo + (ix as f32 + pos.0) * scale.0;
            let fx_floor = fx_full.floor();
            let x = (fx_floor as i64 & 255) as usize;
            let fx = fx_full - fx_floor;
            let fade_x = fade(fx);
            for iz in 0..sz {
                let fz_full = self.zo + (iz as f32 + pos.2) * scale.2;
                let fz_floor = fz_full.floor();
                let z = (fz_floor as i64 & 255) as usize;
                let fz = fz_full - fz_floor;
                let fade_z = fade(fz);
                for iy in 0..sy {
                    let fy_full = self.yo + (iy as f32 + pos.1) * scale.1;
                    let fy_floor = fy_full.floor();
                    let y = (fy_floor as i64 & 255) as usize;
                    let fy = fy_full - fy_floor;
                    let fade_y = fade(fy);
                    if iy == 0 || y as i32 != last_y {
                        last_y = y as i32;
                        let aa = p(x) + y;
                        let ab = p(x) + y + 1;
                        let ba = p(x + 1) + y;
                        let bb = p(x + 1) + y + 1;
                        let aa = p(aa) + z;
                        let ab = p(ab) + z;
                        let ba = p(ba) + z;
                        let bb = p(bb) + z;
                        a = lerp(
                            fade_x,
                            grad(p(aa), fx, fy, fz),
                            grad(p(ba), fx - 1.0, fy, fz),
                        );
                        b = lerp(
                            fade_x,
                            grad(p(ab), fx, fy - 1.0, fz),
                            grad(p(bb), fx - 1.0, fy - 1.0, fz),
                        );
                        c = lerp(
                            fade_x,
                            grad(p(aa + 1), fx, fy, fz - 1.0),
                            grad(p(ba + 1), fx - 1.0, fy, fz - 1.0),
                        );
                        d = lerp(
                            fade_x,
                            grad(p(ab + 1), fx, fy - 1.0, fz - 1.0),
                            grad(p(bb + 1), fx - 1.0, fy - 1.0, fz - 1.0),
                        );
                    }
                    let near_z = lerp(fade_y, a, b);
                    let far_z = lerp(fade_y, c, d);
                    out[index] += lerp(fade_z, near_z, far_z) * amplitude;
                    index += 1;
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct OctavesNoise {
    pub levels: Vec<ImprovedNoise>,
}

impl OctavesNoise {
    pub fn new(rnd: &mut McpeRandom, octaves: usize) -> Self {
        Self {
            levels: (0..octaves).map(|_| ImprovedNoise::new(rnd)).collect(),
        }
    }

    /// 下标 `x * (sz*sy) + z * sy + y`，即 `PerlinNoise::getRegion` 的填充顺序
    pub fn get_region(
        &self,
        pos: (f32, f32, f32),
        sx: usize,
        sy: usize,
        sz: usize,
        scale: (f32, f32, f32),
    ) -> Vec<f32> {
        let mut out = vec![0.0f32; sx * sz * sy];
        let mut amp = 1.0f32;
        for lvl in &self.levels {
            let inv = 1.0 / amp;
            if sy == 1 {
                // `_readArea` 的 ySize==1 快速路径：忽略 y，走 2D 梯度
                lvl.read_area_2d(
                    &mut out,
                    (pos.0, pos.2),
                    sx,
                    sz,
                    (scale.0 * amp, scale.2 * amp),
                    inv,
                );
            } else {
                // 与 `PerlinNoise::getRegion` 一致：pos 不做缩放，只缩放 scale，振幅取 1/octave
                lvl.read_area_3d(
                    &mut out,
                    pos,
                    sx,
                    sy,
                    sz,
                    (scale.0 * amp, scale.1 * amp, scale.2 * amp),
                    inv,
                );
            }
            amp *= 0.5;
        }
        out
    }
}

// ---------- SimplexNoise / PerlinSimplexNoise ----------
//
// `world/level/levelgen/synth/SimplexNoise.cpp` 与 `PerlinSimplexNoise.cpp` 的逐行移植。
// 与 `ImprovedNoise` 一样，每个层级构造消耗 3 次 nextFloat + 256 次 nextInt，
// 所以它在 `RandomLevelSource` 构造序列里的位置与 `NoiseStack` 完全对应。
// 全程用 f32，才能复现 C++ 的分支判定（Mesa 色带、沼泽水面都依赖它）。

const GRAD3: [[f32; 3]; 12] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
];

/// `Math::sqrt(3.0f)` 的 f32 结果
const SQRT3: f32 = 1.732_050_8;
const F2: f32 = 0.5 * (SQRT3 - 1.0);
const G2: f32 = (3.0 - SQRT3) / 6.0;
const K_F3: f32 = 1.0 / 3.0;
const K_G3: f32 = 1.0 / 6.0;
const K_G3_TWICE: f32 = 2.0 * K_G3;

/// 源码里的 `fastfloor`：负数直接截断再减一（-2.0 会得到 -3）
#[inline]
fn fast_floor(v: f32) -> i32 {
    if v > 0.0 { v as i32 } else { v as i32 - 1 }
}

#[inline]
fn dot2(gi: i32, x: f32, y: f32) -> f32 {
    let g = GRAD3[gi as usize];
    g[0] * x + g[1] * y
}

#[inline]
fn dot3(gi: i32, x: f32, y: f32, z: f32) -> f32 {
    let g = GRAD3[gi as usize];
    x * g[0] + y * g[1] + z * g[2]
}

#[derive(Clone)]
pub struct SimplexNoise {
    xo: f32,
    yo: f32,
    zo: f32,
    p: [i32; 512],
}

impl SimplexNoise {
    pub fn new(random: &mut McpeRandom) -> Self {
        let xo = random.next_float() * 256.0;
        let yo = random.next_float() * 256.0;
        let zo = random.next_float() * 256.0;
        let mut p = [0i32; 512];
        for (i, v) in p.iter_mut().take(256).enumerate() {
            *v = i as i32;
        }
        for i in 0..256usize {
            let j = i + random.next_int((256 - i) as u32) as usize;
            p.swap(i, j);
            p[i + 256] = p[i];
        }
        Self { xo, yo, zo, p }
    }

    /// `SimplexNoise::_getValue(const Vec2&)`
    pub fn value2d(&self, x: f32, y: f32) -> f32 {
        let s = (x + y) * F2;
        let i = fast_floor(x + s);
        let j = fast_floor(y + s);
        let t = (i + j) as f32 * G2;
        let x0 = x - (i as f32 - t);
        let y0 = y - (j as f32 - t);
        let (ox, oy) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let x1 = (G2 - ox as f32) + x0;
        let y1 = (G2 - oy as f32) + y0;
        let x2 = x0 - 1.0 + 2.0 * G2;
        let y2 = y0 - 1.0 + 2.0 * G2;
        let ii = i & 255;
        let jj = j & 255;
        let gi0 = self.p[(ii + self.p[jj as usize]) as usize] % 12;
        let gi1 = self.p[(ii + ox + self.p[(jj + oy) as usize]) as usize] % 12;
        let gi2 = self.p[(ii + 1 + self.p[(jj + 1) as usize]) as usize] % 12;

        let mut n0 = 0.0f32;
        let mut n1 = 0.0f32;
        let mut n2 = 0.0f32;
        let mut t0 = 0.5 - (x0 * x0 + y0 * y0);
        if t0 >= 0.0 {
            t0 *= t0;
            n0 = t0 * t0 * dot2(gi0, x0, y0);
        }
        let mut t1 = 0.5 - (y1 * y1 + x1 * x1);
        if t1 >= 0.0 {
            t1 *= t1;
            n1 = t1 * t1 * dot2(gi1, x1, y1);
        }
        let mut t2 = 0.5 - (x2 * x2 + y2 * y2);
        if t2 >= 0.0 {
            t2 *= t2;
            n2 = t2 * t2 * dot2(gi2, x2, y2);
        }
        (n0 + n1 + n2) * 70.0
    }

    /// `SimplexNoise::_getValue(const Vec3&)`
    pub fn value3d(&self, x: f32, y: f32, z: f32) -> f32 {
        let s = (x + y + z) * K_F3;
        let i = fast_floor(x + s);
        let j = fast_floor(y + s);
        let k = fast_floor(z + s);
        let t = (i + j + k) as f32 * K_G3;
        let x0 = x - (i as f32 - t);
        let y0 = y - (j as f32 - t);
        let z0 = z - (k as f32 - t);
        let (o1, o2) = if x0 >= y0 {
            if y0 >= z0 {
                ([1, 0, 0], [1, 1, 0])
            } else if x0 >= z0 {
                ([1, 0, 0], [1, 0, 1])
            } else {
                ([0, 0, 1], [1, 0, 1])
            }
        } else if y0 < z0 {
            ([0, 0, 1], [0, 1, 1])
        } else if x0 < z0 {
            ([0, 1, 0], [0, 1, 1])
        } else {
            ([0, 1, 0], [1, 1, 0])
        };
        let x1 = (K_G3 - o1[0] as f32) + x0;
        let y1 = (K_G3 - o1[1] as f32) + y0;
        let z1 = (K_G3 - o1[2] as f32) + z0;
        let x2 = (K_G3_TWICE - o2[0] as f32) + x0;
        let y2 = (K_G3_TWICE - o2[1] as f32) + y0;
        let z2 = (K_G3_TWICE - o2[2] as f32) + z0;
        let x3 = x0 - 1.0 + 3.0 * K_G3;
        let y3 = y0 - 1.0 + 3.0 * K_G3;
        let z3 = z0 - 1.0 + 3.0 * K_G3;
        let ii = i & 255;
        let jj = j & 255;
        let kk = k & 255;
        let gi0 = self.p[(ii + self.p[(jj + self.p[kk as usize]) as usize]) as usize] % 12;
        let gi1 = self.p[(ii + o1[0]
            + self.p[(jj + o1[1] + self.p[(kk + o1[2]) as usize]) as usize]) as usize]
            % 12;
        let gi2 = self.p[(ii + o2[0]
            + self.p[(jj + o2[1] + self.p[(kk + o2[2]) as usize]) as usize]) as usize]
            % 12;
        let gi3 = self.p[(ii + 1 + self.p[(jj + 1 + self.p[(kk + 1) as usize]) as usize]) as usize]
            % 12;

        let mut n0 = 0.0f32;
        let mut n1 = 0.0f32;
        let mut n2 = 0.0f32;
        let mut n3 = 0.0f32;
        let mut t0 = 0.6 - x0 * x0 - y0 * y0 - z0 * z0;
        if t0 >= 0.0 {
            t0 *= t0;
            n0 = t0 * t0 * dot3(gi0, x0, y0, z0);
        }
        let mut t1 = 0.6 - y1 * y1 - x1 * x1 - z1 * z1;
        if t1 >= 0.0 {
            t1 *= t1;
            n1 = t1 * t1 * dot3(gi1, x1, y1, z1);
        }
        let mut t2 = 0.6 - x2 * x2 - y2 * y2 - z2 * z2;
        if t2 >= 0.0 {
            t2 *= t2;
            n2 = t2 * t2 * dot3(gi2, x2, y2, z2);
        }
        let mut t3 = 0.6 - y3 * y3 - x3 * x3 - z3 * z3;
        if t3 >= 0.0 {
            t3 *= t3;
            n3 = t3 * t3 * dot3(gi3, x3, y3, z3);
        }
        (n0 + n1 + n2 + n3) * 32.0
    }
}

/// `PerlinSimplexNoise`：`levels` 层 `SimplexNoise`，每层振幅减半。
#[derive(Clone)]
pub struct PerlinSimplexNoise {
    levels: Vec<SimplexNoise>,
}

impl PerlinSimplexNoise {
    /// `PerlinSimplexNoise(unsigned int seed, int levels)`：内部新建 `Random(seed)`
    pub fn new(seed: u32, levels: usize) -> Self {
        let mut random = McpeRandom::new(seed);
        Self::from_random(&mut random, levels)
    }

    /// `PerlinSimplexNoise(Random&, int levels)`
    pub fn from_random(random: &mut McpeRandom, levels: usize) -> Self {
        Self {
            levels: (0..levels).map(|_| SimplexNoise::new(random)).collect(),
        }
    }

    /// `getValue(float x, float y)`：注意**不加** noise 的 offset，与源码一致
    pub fn value2d(&self, x: f32, y: f32) -> f32 {
        let mut value = 0.0f32;
        let mut scale = 1.0f32;
        for level in &self.levels {
            value += level.value2d(scale * x, scale * y) / scale;
            scale *= 0.5;
        }
        value
    }

    /// `getValue(const Vec3&)`
    pub fn value3d(&self, x: f32, y: f32, z: f32) -> f32 {
        let mut value = 0.0f32;
        let mut scale = 1.0f32;
        for level in &self.levels {
            value += level.value3d(scale * x, scale * y, scale * z) / scale;
            scale *= 0.5;
        }
        value
    }

    /// `getRegion(buffer, const Vec2&, xSize, zSize, const Vec2& scale, float)`。
    /// 2D 版本在源码里包了一层 `Vec3(pos.x, 10, pos.y)` + `Vec3(scale.x, 1, scale.y)`，
    /// 所以实际是 3D simplex 在固定 y 上采样，且这里**要**加 offset。
    pub fn region2d(
        &self,
        pos: (f32, f32),
        x_size: usize,
        z_size: usize,
        scale: (f32, f32),
    ) -> Vec<f32> {
        let mut buffer = vec![0.0f32; x_size * z_size];
        let mut octave = 1.0f32;
        for level in &self.levels {
            let mut index = 0;
            for ix in 0..x_size {
                let fx = level.xo + (ix as f32 + pos.0) * (scale.0 * octave);
                for iz in 0..z_size {
                    let fz = level.zo + (iz as f32 + pos.1) * (scale.1 * octave);
                    let fy = level.yo + (0.0 + 10.0) * (1.0 * octave);
                    buffer[index] += level.value3d(fx, fy, fz) * octave;
                    index += 1;
                }
            }
            octave *= 0.5;
        }
        buffer
    }
}

/// MCPE 的 7 个噪声对象（构造顺序即随机数消耗顺序）
#[derive(Clone)]
pub struct NoiseStack {
    pub min_limit: OctavesNoise,   // n16a, 16 八度, scale 684.412
    pub max_limit: OctavesNoise,   // n16b, 16 八度, scale 684.412
    pub main_noise: OctavesNoise,  // n8,   8 八度,  scale 684.412/80 · /160 · /80
    pub surface: PerlinSimplexNoise, // n4, 4 层 Simplex，scale 1/16（地表厚度）
    pub scale_noise: OctavesNoise, // n10,  10 八度, scale 1.121
    pub depth_noise: OctavesNoise, // n16c, 16 八度, scale 200
    pub mob_spawner: OctavesNoise, // n8b,  8 八度
}

impl NoiseStack {
    pub fn new(seed: u32) -> Self {
        let mut r = McpeRandom::new(seed);
        let min_limit = OctavesNoise::new(&mut r, 16);
        let max_limit = OctavesNoise::new(&mut r, 16);
        let main_noise = OctavesNoise::new(&mut r, 8);
        // 真源码这里是 `perlinNoise2 = PerlinSimplexNoise(random, 4)`；
        // 与 ImprovedNoise 消耗同样的随机数，后续噪声的序列不变。
        let surface = PerlinSimplexNoise::from_random(&mut r, 4);
        let scale_noise = OctavesNoise::new(&mut r, 10);
        let depth_noise = OctavesNoise::new(&mut r, 16);
        let mob_spawner = OctavesNoise::new(&mut r, 8);
        Self {
            min_limit,
            max_limit,
            main_noise,
            surface,
            scale_noise,
            depth_noise,
            mob_spawner,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 与 `example/mcpe_reader/mcpe_noise.py` 的独立对照（不同来源，交叉验证）
    #[test]
    fn mt19937_matches_python() {
        let mut r = McpeRandom::new(1_152_860_609);
        let got: Vec<u32> = (0..4).map(|_| r.genrand_int32()).collect();
        assert_eq!(got, vec![1733503684, 3779099160, 3616625770, 2648414837]);

        let mut r = McpeRandom::new(1_152_860_609);
        let f: Vec<f64> = (0..3).map(|_| r.next_float() as f64).collect();
        assert!((f[0] - 0.403612792).abs() < 1e-9, "{f:?}");
        assert!((f[1] - 0.879890084).abs() < 1e-9, "{f:?}");
        assert!((f[2] - 0.842061281).abs() < 1e-9, "{f:?}");

        let mut r = McpeRandom::new(1_152_860_609);
        let i: Vec<u32> = (0..4).map(|_| r.next_int(1000)).collect();
        assert_eq!(i, vec![684, 160, 770, 837]);
    }

    /// 跨越 624 边界后的值，检验 twist 是否为原地更新
    #[test]
    fn mt19937_twist_matches_python() {
        let mut r = McpeRandom::new(1_152_860_609);
        let v: Vec<u32> = (0..700).map(|_| r.genrand_int32()).collect();
        assert_eq!(
            &v[600..604],
            &[3223613968, 1713635667, 350986015, 2813329668]
        );
        assert_eq!(v[699], 3894413063);
    }

    /// 噪声对象的 offset 与置换表只取决于种子，同种子必然同结果
    #[test]
    fn noise_stack_is_deterministic() {
        let a = NoiseStack::new(3_388_882_364);
        let b = NoiseStack::new(3_388_882_364);
        let ra = a.surface.region2d((0.0, 0.0), 2, 2, (0.0625, 0.0625));
        let rb = b.surface.region2d((0.0, 0.0), 2, 2, (0.0625, 0.0625));
        assert_eq!(ra, rb);
        assert_ne!(ra[0], 0.0);
    }

    // 黄金向量来自 /tmp/simplexgen：直接编译真源码
    // `SimplexNoise.cpp` / `PerlinSimplexNoise.cpp`（util/Random.h 为 0.14.1 原版）。
    // 断言用 f32 位模式，避免浮点打印误差。

    #[test]
    fn simplex_noise_matches_source() {
        let mut r = McpeRandom::new(42);
        let sn = SimplexNoise::new(&mut r);
        assert_eq!(sn.value2d(0.0, 0.0).to_bits(), 0x0000_0000);
        assert_eq!(sn.value2d(3.5, -2.25).to_bits(), 0x3f0f_eede);
        assert_eq!(sn.value3d(0.0, 0.0, 0.0).to_bits(), 0x0000_0000);
        assert_eq!(sn.value3d(3.5, -2.25, 7.75).to_bits(), 0xbed0_8389);
    }

    #[test]
    fn perlin_simplex_value_matches_source() {
        // 沼泽草色噪声：PerlinSimplexNoise(2345u, 1)
        let noise = PerlinSimplexNoise::new(2345, 1);
        let pts = [
            (0.0f32, 0.0f32),
            (1.0, 1.0),
            (12.5, -7.25),
            (220.0, 212.0),
            (-1000.5, 3000.25),
        ];
        let expected = [
            0x0000_0000u32,
            0xbf61_6ac5,
            0x3dbf_8776,
            0x3f12_9802,
            0xbf1f_7fa5,
        ];
        for (i, (x, y)) in pts.iter().enumerate() {
            assert_eq!(noise.value2d(*x, *y).to_bits(), expected[i], "点 {i}");
        }
    }

    #[test]
    fn surface_region_matches_source() {
        // 对齐 RandomLevelSource 的构造顺序：16+16+8 层 ImprovedNoise 之后才是 4 层 simplex
        let mut r = McpeRandom::new(3_388_882_364);
        consume_levels(&mut r, 16);
        consume_levels(&mut r, 16);
        consume_levels(&mut r, 8);
        let noise = PerlinSimplexNoise::from_random(&mut r, 4);
        let mut hash = 2_166_136_261u32;
        for (bx, bz) in [(0.0f32, 0.0f32), (880.0, 848.0)] {
            let region = noise.region2d((bx, bz), 16, 16, (1.0 / 16.0, 1.0 / 16.0));
            for v in &region {
                hash = (hash ^ v.to_bits()).wrapping_mul(16_777_619);
            }
        }
        assert_eq!(hash, 0xd559_61f4, "512 个采样值的顺序或数值不一致");
        let region = noise.region2d((0.0, 0.0), 16, 16, (1.0 / 16.0, 1.0 / 16.0));
        assert_eq!(region[0].to_bits(), 0xbe79_6034);
        assert_eq!(region[255].to_bits(), 0x3f84_7b47);
    }

    /// 与 ImprovedNoise / SimplexNoise 构造函数相同的随机数消耗
    fn consume_levels(r: &mut McpeRandom, n: usize) {
        for _ in 0..n {
            r.next_float();
            r.next_float();
            r.next_float();
            for k in 0..256 {
                r.next_int((256 - k) as u32);
            }
        }
    }
}
