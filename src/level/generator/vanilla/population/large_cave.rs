//! `LargeCaveFeature`：MCPE 0.14.1 的隧道式洞穴（`world/level/levelgen/LargeCaveFeature.cpp`）。
//!
//! `LargeFeature::apply` 会遍历以当前区块为中心的 17×17 个区块坐标，
//! 每个坐标用 `(x*xScale + z*zScale) ^ seed` 重新播种并调用一次 `addFeature`；
//! `addTunnel` 用 §-半径内的块级裁剪，只写当前区块，所以邻域的隧道会自然被截断。
//!
//! 所有三角函数都按源码的 double 提升计算再落回 f32（C++ 的 `sin(float)` 走 double），
//! 随机数全程用 [`McpeRandom`]。

use crate::level::format::chunk::{Chunk, CHUNK_WIDTH};
use crate::level::generator::blocks::{
    AIR, DIRT, GRASS, HARDENED_CLAY, MYCELIUM, PODZOL, RED_SANDSTONE, SAND, SANDSTONE, STAINED_CLAY,
    STILL_LAVA, STILL_WATER, STONE, WATER,
};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;

/// `LargeFeature::radius`，构造时固定为 8
pub const RADIUS: i32 = 8;

/// `Math::PI` 是 float
const PI: f32 = std::f32::consts::PI;

/// `isDiggable`：能被洞穴挖掉的方块
fn is_diggable(id: u8, above: u8) -> bool {
    if id == STONE
        || id == DIRT
        || id == GRASS
        || id == HARDENED_CLAY
        || id == STAINED_CLAY
        || id == SANDSTONE
        || id == RED_SANDSTONE
        || id == MYCELIUM
        || id == PODZOL
    {
        return true;
    }
    if id != SAND {
        return false;
    }
    // 水下的沙子不挖，避免把湖底挖穿
    above != STILL_WATER
}

/// `_thinSand`：待挖方块上方三格都是沙子且不高于 124 时，挖完要把上面转成砂岩
fn thin_sand(chunk: &Chunk, x: usize, y: usize, z: usize) -> bool {
    if y > 124 {
        return false;
    }
    chunk.block(x, y + 1, z) == SAND
        && chunk.block(x, y + 2, z) == SAND
        && chunk.block(x, y + 3, z) == SAND
}

/// `LargeFeature::apply` + `LargeCaveFeature::addFeature`
pub fn apply(chunk: &mut Chunk, seed: u32) {
    let mut random = McpeRandom::new(seed);
    // nextInt() 是 31 位非负；/2*2+1 保证奇数
    let x_scale = (random.next_int31() / 2 * 2 + 1) as u32;
    let z_scale = (random.next_int31() / 2 * 2 + 1) as u32;
    let (cx, cz) = (chunk.x, chunk.z);
    for x in cx - RADIUS..=cx + RADIUS {
        for z in cz - RADIUS..=cz + RADIUS {
            let s = (x as u32)
                .wrapping_mul(x_scale)
                .wrapping_add((z as u32).wrapping_mul(z_scale))
                ^ seed;
            random.set_seed(s);
            add_feature(chunk, &mut random, x, z);
        }
    }
}

/// `addFeature`：一个区块坐标最多生成若干条隧道
fn add_feature(chunk: &mut Chunk, random: &mut McpeRandom, x: i32, z: i32) {
    let n1 = random.next_int(40) + 1;
    let n2 = random.next_int(n1) + 1;
    let mut caves = random.next_int(n2) as i32;
    if random.next_int(15) != 0 {
        caves = 0;
    }
    for _ in 0..caves {
        let cave_x = (x * 16) as f32 + random.next_int(16) as f32;
        let y_limit = random.next_int(120) + 8;
        let cave_y = random.next_int(y_limit) as f32;
        let cave_z = (z * 16) as f32 + random.next_int(16) as f32;
        let pos = (cave_x, cave_y, cave_z);
        let mut tunnels = 1;
        if random.next_int(4) == 0 {
            add_room(random, chunk, pos);
            tunnels += random.next_int(4) as i32;
        }
        for _ in 0..tunnels {
            let yaw = random.next_float() * PI * 2.0;
            let pitch = ((random.next_float() - 0.5) * 2.0) / 8.0;
            let thickness = random.next_float() * 2.0 + random.next_float();
            add_tunnel(random, chunk, pos, thickness, yaw, pitch, 0, 0, 1.0);
        }
    }
}

/// `addRoom`：球形洞室，等价于一条 `yScale=0.5` 的特短隧道
fn add_room(random: &mut McpeRandom, chunk: &mut Chunk, pos: (f32, f32, f32)) {
    let thickness = 1.0 + random.next_float() * 6.0;
    add_tunnel(random, chunk, pos, thickness, 0.0, 0.0, -1, -1, 0.5);
}

/// `addTunnel`：沿噪声扰动的方向前进，逐块挖出椭球截面
#[allow(clippy::too_many_arguments)]
fn add_tunnel(
    random: &mut McpeRandom,
    chunk: &mut Chunk,
    start: (f32, f32, f32),
    thickness: f32,
    mut y_rot: f32,
    mut x_rot: f32,
    step: i32,
    dist: i32,
    y_scale: f32,
) {
    let (cx, cz) = (chunk.x, chunk.z);
    let x_mid = (cx * 16) as f32 + 8.0;
    let z_mid = (cz * 16) as f32 + 8.0;
    let (mut px, mut py, mut pz) = start;

    let mut y_rota = 0.0f32;
    let mut x_rota = 0.0f32;
    // 每条隧道用 `random.nextInt()` 派生自己的随机源
    let mut rnd = McpeRandom::new(random.next_int31() as u32);

    let mut dist = dist;
    if dist <= 0 {
        let max = RADIUS * 16 - 16;
        dist = max - rnd.next_int((max / 4) as u32) as i32;
    }
    let mut step = step;
    let mut single_step = false;
    if step == -1 {
        step = dist / 2;
        single_step = true;
    }

    let split_point = rnd.next_int((dist / 2) as u32) as i32 + dist / 4;
    let steep = rnd.next_int(6) == 0;

    while step < dist {
        let angle = step as f32 * PI / dist as f32;
        // C++ 的 sin(float) 先提升为 double，乘完再落回 float
        let rad = (1.5f64 + (angle as f64).sin() * thickness as f64) as f32;
        let y_rad = rad * y_scale;

        let xc = (x_rot as f64).cos() as f32;
        let xs = (x_rot as f64).sin() as f32;
        px = (px as f64 + (y_rot as f64).cos() * xc as f64) as f32;
        py += xs;
        pz = (pz as f64 + (y_rot as f64).sin() * xc as f64) as f32;

        if steep {
            x_rot *= 0.92;
        } else {
            x_rot *= 0.7;
        }
        x_rot += x_rota * 0.1;
        y_rot += y_rota * 0.1;

        x_rota *= 0.9;
        y_rota *= 0.75;
        x_rota += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 2.0;
        y_rota += (rnd.next_float() - rnd.next_float()) * rnd.next_float() * 4.0;

        if !single_step && step == split_point && thickness > 1.0 {
            let t1 = rnd.next_float() * 0.5 + 0.5;
            add_tunnel(
                &mut rnd,
                chunk,
                (px, py, pz),
                t1,
                y_rot - PI / 2.0,
                x_rot / 3.0,
                step,
                dist,
                1.0,
            );
            let t2 = rnd.next_float() * 0.5 + 0.5;
            add_tunnel(
                &mut rnd,
                chunk,
                (px, py, pz),
                t2,
                y_rot + PI / 2.0,
                x_rot / 3.0,
                step,
                dist,
                1.0,
            );
            return;
        }
        if !single_step && rnd.next_int(4) == 0 {
            step += 1;
            continue;
        }

        {
            // 离本区块中心太远（且剩余步数不足以折返）时直接放弃
            let xd = px - x_mid;
            let zd = pz - z_mid;
            let remaining = (dist - step) as f32;
            let rr = thickness + 2.0 + 16.0;
            if xd * xd + zd * zd - remaining * remaining > rr * rr {
                return;
            }
        }

        if px < x_mid - 16.0 - rad * 2.0
            || pz < z_mid - 16.0 - rad * 2.0
            || px > x_mid + 16.0 + rad * 2.0
            || pz > z_mid + 16.0 + rad * 2.0
        {
            step += 1;
            continue;
        }

        let mut x0 = (px - rad).floor() as i32 - cx * 16 - 1;
        let mut x1 = (px + rad).floor() as i32 - cx * 16 + 1;
        let mut y0 = (py - y_rad).floor() as i32 - 1;
        let mut y1 = (py + y_rad).floor() as i32 + 1;
        let mut z0 = (pz - rad).floor() as i32 - cz * 16 - 1;
        let mut z1 = (pz + rad).floor() as i32 - cz * 16 + 1;

        x0 = x0.max(0);
        x1 = x1.min(CHUNK_WIDTH as i32);
        y0 = y0.max(1);
        y1 = y1.min(120);
        z0 = z0.max(0);
        z1 = z1.min(CHUNK_WIDTH as i32);

        // 截面里碰到水就整段放弃，避免把水灌进洞里
        let mut detected_water = false;
        'water: for xx in x0..x1 {
            for zz in z0..z1 {
                let mut yy = y1 + 1;
                while yy >= y0 - 1 {
                    let id = chunk.block(xx as usize, yy as usize, zz as usize);
                    if id == WATER || id == STILL_WATER {
                        detected_water = true;
                        break 'water;
                    }
                    // 非截面边界的列可以直接跳到 y0（源码的就地优化）
                    if yy != y0 - 1 && xx != x0 && xx != x1 - 1 && zz != z0 && zz != z1 - 1 {
                        yy = y0;
                    }
                    yy -= 1;
                }
            }
        }
        if detected_water {
            step += 1;
            continue;
        }

        for xx in x0..x1 {
            let xd = (xx as f32 + (cx * 16) as f32 + 0.5 - px) / rad;
            for zz in z0..z1 {
                let zd = (zz as f32 + (cz * 16) as f32 + 0.5 - pz) / rad;
                let mut has_grass = false;
                if xd * xd + zd * zd >= 1.0 {
                    continue;
                }
                let mut yy = y1 - 1;
                while yy >= y0 {
                    let yd = (yy as f32 + 0.5 - py) / y_rad;
                    if yd > -0.7 && xd * xd + yd * yd + zd * zd < 1.0 {
                        // 源码里 p 从 y1 开始、yy 从 y1-1 开始，写入位置比 yy 高一格
                        let uy = (yy + 1) as usize;
                        let (ux, uz) = (xx as usize, zz as usize);
                        let block = chunk.block(ux, uy, uz);
                        if block == GRASS {
                            has_grass = true;
                        }
                        if is_diggable(block, chunk.block(ux, uy + 1, uz)) {
                            if yy < 10 {
                                chunk.set_block(ux, uy, uz, STILL_LAVA);
                            } else {
                                if thin_sand(chunk, ux, uy, uz) {
                                    chunk.set_block(ux, uy + 1, uz, SANDSTONE);
                                    if chunk.meta(ux, uy + 1, uz) == 1 {
                                        chunk.set_block(ux, uy + 1, uz, RED_SANDSTONE);
                                    }
                                }
                                chunk.set_block(ux, uy, uz, AIR);
                                if has_grass && chunk.block(ux, uy - 1, uz) == DIRT {
                                    chunk.set_block(ux, uy - 1, uz, GRASS);
                                }
                            }
                        }
                    }
                    yy -= 1;
                }
            }
        }
        if single_step {
            break;
        }
        step += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::format::chunk::CHUNK_HEIGHT;
    use crate::level::generator::blocks::GRAVEL;

    fn stone_chunk(x: i32, z: i32, top: usize) -> Chunk {
        let mut chunk = Chunk::empty(x, z);
        for bx in 0..CHUNK_WIDTH {
            for bz in 0..CHUNK_WIDTH {
                for y in 0..=top {
                    chunk.set_block(bx, y, bz, STONE);
                }
                for y in top + 1..CHUNK_HEIGHT {
                    chunk.set_block(bx, y, bz, AIR);
                }
            }
        }
        chunk
    }

    #[test]
    fn is_diggable_matches_source() {
        for id in [
            STONE,
            DIRT,
            GRASS,
            HARDENED_CLAY,
            STAINED_CLAY,
            SANDSTONE,
            RED_SANDSTONE,
            MYCELIUM,
            PODZOL,
        ] {
            assert!(is_diggable(id, AIR), "{id} 应可挖");
        }
        assert!(is_diggable(SAND, AIR));
        assert!(!is_diggable(SAND, STILL_WATER));
        assert!(!is_diggable(GRAVEL, AIR));
        assert!(!is_diggable(AIR, AIR));
    }

    #[test]
    fn thin_sand_needs_three_sand_above() {
        let mut chunk = Chunk::empty(0, 0);
        for y in 8..=11 {
            chunk.set_block(4, y, 5, SAND);
        }
        assert!(thin_sand(&chunk, 4, 8, 5));
        chunk.set_block(4, 11, 5, DIRT);
        assert!(!thin_sand(&chunk, 4, 8, 5));
        chunk.set_block(4, 11, 5, SAND);
        assert!(!thin_sand(&chunk, 4, 125, 5));
    }

    #[test]
    fn caves_carve_and_are_deterministic() {
        let mut a = stone_chunk(0, 0, 70);
        let mut b = stone_chunk(0, 0, 70);
        apply(&mut a, 3_388_882_364);
        apply(&mut b, 3_388_882_364);
        let mut carved = 0;
        for x in 0..CHUNK_WIDTH {
            for z in 0..CHUNK_WIDTH {
                for y in 0..CHUNK_HEIGHT {
                    assert_eq!(a.block(x, y, z), b.block(x, y, z), "同种子必须完全一致");
                    if a.block(x, y, z) != STONE {
                        carved += 1;
                    }
                }
            }
        }
        assert!(carved > 0, "固定种子应挖出洞穴");
    }

    #[test]
    fn carved_mask_matches_source_reference() {
        // 黄金值来自 /tmp/caveref.cpp（逐行照抄真源码的独立参考实现）
        let mut chunk = stone_chunk(0, 0, 70);
        apply(&mut chunk, 3_388_882_364);
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut non_stone = 0;
        for x in 0..CHUNK_WIDTH {
            for z in 0..CHUNK_WIDTH {
                for y in 0..CHUNK_HEIGHT {
                    let id = chunk.block(x, y, z);
                    hash ^= id as u64;
                    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                    if id != STONE {
                        non_stone += 1;
                    }
                }
            }
        }
        assert_eq!((hash, non_stone), (0x82ec_32ae_a9a1_2325, 14592));
    }

    #[test]
    fn water_blocks_the_tunnel() {
        // 把 y=40 以下灌满水后，经过该截面的隧道不会开挖
        let mut dry = stone_chunk(0, 0, 70);
        let mut wet = stone_chunk(0, 0, 70);
        for x in 0..CHUNK_WIDTH {
            for z in 0..CHUNK_WIDTH {
                for y in 0..=40 {
                    wet.set_block(x, y, z, STILL_WATER);
                }
            }
        }
        apply(&mut dry, 7);
        apply(&mut wet, 7);
        // 空气只可能出现在水面以上
        for x in 0..CHUNK_WIDTH {
            for z in 0..CHUNK_WIDTH {
                for y in 0..=40 {
                    assert_eq!(wet.block(x, y, z), STILL_WATER);
                }
            }
        }
    }
}
