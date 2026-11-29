//! `BlockTickingQueue` + `LiquidBlockDynamic` / `LiquidBlockStatic`
//! （MCPE 0.14.1 `BlockTickingQueue.cpp`、`block/Liquid*.cpp`）。
//!
//! 泉水在装饰时直接 tick 一次；`_fixWaterAlongEdges` 和流动产生的 tick 进队列，
//! `postProcess` 末尾 `tick_all` 以 instatick 方式一次跑完。
//!
//! 液体的 tick 用的是 `McpeRandom::zero_state()`（MT 全零），与装饰随机源无关。

use crate::level::generator::blocks::{
    AIR, COBBLESTONE, FIRE, LAVA, OBSIDIAN, STILL_LAVA, STILL_WATER, STONE, WATER,
};
use crate::level::generator::vanilla::mcpe_random::McpeRandom;
use crate::level::generator::vanilla::population::material;
use crate::level::generator::world::GenWorld;

#[derive(Clone, Copy)]
struct Entry {
    pos: (i32, i32, i32),
    id: u8,
    tick: u64,
}

/// `BlockTickingQueue`：按 tick 升序的二叉堆（照抄 libstdc++ 的 push/pop_heap）
pub struct TickQueue {
    heap: Vec<Entry>,
    current: u64,
    insta: bool,
}

impl Default for TickQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl TickQueue {
    pub fn new() -> Self {
        Self {
            heap: Vec::new(),
            current: 0,
            insta: false,
        }
    }

    pub fn is_instaticking(&self) -> bool {
        self.insta
    }

    fn push(&mut self, e: Entry) {
        self.heap.push(e);
        let mut hole = self.heap.len() - 1;
        while hole > 0 {
            let parent = (hole - 1) / 2;
            if self.heap[parent].tick > e.tick {
                self.heap[hole] = self.heap[parent];
                hole = parent;
            } else {
                break;
            }
        }
        self.heap[hole] = e;
    }

    fn pop(&mut self) -> Entry {
        let top = self.heap[0];
        let last = self.heap.len() - 1;
        let value = self.heap[last];
        self.heap[last] = top;
        let len = last;
        let mut hole = 0usize;
        let mut second = 0usize;
        while len > 0 && second < (len - 1) / 2 {
            second = 2 * (second + 1);
            if self.heap[second].tick > self.heap[second - 1].tick {
                second -= 1;
            }
            self.heap[hole] = self.heap[second];
            hole = second;
        }
        if len >= 2 && (len & 1) == 0 && second == (len - 2) / 2 {
            second = 2 * (second + 1);
            self.heap[hole] = self.heap[second - 1];
            hole = second - 1;
        }
        while hole > 0 {
            let parent = (hole - 1) / 2;
            if self.heap[parent].tick > value.tick {
                self.heap[hole] = self.heap[parent];
                hole = parent;
            } else {
                break;
            }
        }
        if len > 0 {
            self.heap[hole] = value;
        }
        self.heap.pop();
        top
    }
}

fn get(world: &GenWorld, x: i32, y: i32, z: i32) -> u8 {
    world.block(x, y, z)
}

fn data(world: &GenWorld, x: i32, y: i32, z: i32) -> u8 {
    world.meta(x, y, z)
}

fn set(world: &mut GenWorld, x: i32, y: i32, z: i32, id: u8, d: u8) {
    world.set_block(x, y, z, id);
    world.set_meta(x, y, z, d);
}

/// `BlockSource::hasBlock`：只看该列所在区块是否存在
fn has_block(world: &GenWorld, x: i32, z: i32) -> bool {
    world.contains(x >> 4, z >> 4)
}

/// `BlockSource::hasChunksAt`：±8 格覆盖到的区块全部存在
fn has_chunks_at(world: &GenWorld, x1: i32, z1: i32, x2: i32, z2: i32) -> bool {
    for cx in (x1 >> 4)..=(x2 >> 4) {
        for cz in (z1 >> 4)..=(z2 >> 4) {
            if !world.contains(cx, cz) {
                return false;
            }
        }
    }
    true
}

fn is_water_liquid(id: u8) -> bool {
    material::is_water(id)
}

/// `Material::isSolid`
fn mat_solid(id: u8) -> bool {
    material::is_material_solid(id)
}

/// `Block::isWaterBlocking`（表里只有 55 号与材质 solid 不一致）
fn water_blocking(id: u8) -> bool {
    mat_solid(id) && id != 55
}

/// `Material::isFlammable`
fn flammable(id: u8) -> bool {
    matches!(
        id,
        5 | 17
            | 18
            | 25
            | 31
            | 32
            | 35
            | 46
            | 47
            | 53
            | 54
            | 55
            | 58
            | 63
            | 64
            | 68
            | 72
            | 85
            | 96
            | 99
            | 100
            | 106
            | 107
            | 134
            | 135
            | 136
            | 146
            | 151
            | 157
            | 158
            | 161
            | 162
            | 163
            | 164
            | 175
            | 178
            | 183
            | 184
            | 185
            | 186
            | 187
            | 193
            | 194
            | 195
            | 196
            | 197
    )
}

/// `BlockTickingQueue::add`
pub fn queue_add(
    world: &mut GenWorld,
    queue: &mut TickQueue,
    pos: (i32, i32, i32),
    id: u8,
    delay: i32,
    r: &mut McpeRandom,
) {
    if !has_chunks_at(world, pos.0 - 8, pos.2 - 8, pos.0 + 8, pos.2 + 8) {
        return;
    }
    if delay < 0 {
        if get(world, pos.0, pos.1, pos.2) == id && id != 0 {
            tick(world, queue, pos, id, r);
        }
    } else {
        let t = queue.current.wrapping_add(delay as i64 as u64);
        queue.push(Entry { pos, id, tick: t });
    }
}

/// `BlockTickingQueue::tickAllPendingTicks`
pub fn tick_all(world: &mut GenWorld, queue: &mut TickQueue) {
    let mut rng = McpeRandom::zero_state();
    while !queue.heap.is_empty() {
        queue.insta = true;
        let count = queue.heap.len();
        let mut ticked = 0;
        while !queue.heap.is_empty() && ticked < count {
            let cur = queue.pop();
            queue.current = cur.tick;
            let p = cur.pos;
            if has_chunks_at(world, p.0 - 8, p.2 - 8, p.0 + 8, p.2 + 8)
                && get(world, p.0, p.1, p.2) == cur.id
                && cur.id != 0
            {
                tick(world, queue, p, cur.id, &mut rng);
            }
            ticked += 1;
        }
        queue.current = u64::MAX;
        queue.insta = false;
    }
}

/// `Block::mBlocks[id]->tick(source, pos, random)`（只有液体会进这个队列）
pub fn tick(
    world: &mut GenWorld,
    queue: &mut TickQueue,
    pos: (i32, i32, i32),
    id: u8,
    r: &mut McpeRandom,
) {
    match id {
        WATER | LAVA => dynamic_tick(world, queue, pos, id, r),
        STILL_LAVA => try_spread_fire(world, queue, pos, r),
        _ => {}
    }
}

fn tick_delay(id: u8) -> i32 {
    if is_water_liquid(id) { 5 } else { 30 }
}

/// `LiquidBlock::getDepth`
fn depth(world: &GenWorld, water: bool, x: i32, y: i32, z: i32) -> i32 {
    let id = get(world, x, y, z);
    let same = if water {
        material::is_water(id)
    } else {
        material::is_lava(id)
    };
    if !same {
        return -1;
    }
    data(world, x, y, z) as i32
}

/// `LiquidBlock::trySpreadFire`
fn try_spread_fire(
    world: &mut GenWorld,
    queue: &TickQueue,
    pos: (i32, i32, i32),
    r: &mut McpeRandom,
) {
    if queue.insta {
        return;
    }
    const OFF: [(i32, i32, i32); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    for _ in 0..10 {
        let x = pos.0 + r.next_int(3) as i32 - 1;
        let y = pos.1 + r.next_int(3) as i32 - 1;
        let z = pos.2 + r.next_int(3) as i32 - 1;
        if flammable(get(world, x, y, z)) {
            for o in OFF {
                if get(world, x + o.0, y + o.1, z + o.2) == AIR {
                    set(world, x + o.0, y + o.1, z + o.2, FIRE, 0);
                    return;
                }
            }
        }
    }
}

/// `LiquidBlock::solidify`
fn solidify(world: &mut GenWorld, id: u8, pos: (i32, i32, i32), nb: (i32, i32, i32)) -> bool {
    if nb.1 < pos.1 || is_water_liquid(id) || !material::is_water(get(world, nb.0, nb.1, nb.2)) {
        return false;
    }
    let d = data(world, pos.0, pos.1, pos.2);
    if d == 0 {
        set(world, pos.0, pos.1, pos.2, OBSIDIAN, 0);
    } else if d <= 4 {
        set(world, pos.0, pos.1, pos.2, COBBLESTONE, 0);
    } else {
        return false;
    }
    true
}

/// `BlockSource::updateNeighborsAt`
fn update_neighbors(
    world: &mut GenWorld,
    queue: &mut TickQueue,
    pos: (i32, i32, i32),
    r: &mut McpeRandom,
) {
    let (x, y, z) = pos;
    for n in [
        (x - 1, y, z),
        (x + 1, y, z),
        (x, y, z + 1),
        (x, y, z - 1),
        (x, y + 1, z),
        (x, y - 1, z),
    ] {
        neighbor_changed(world, queue, n, pos, r);
    }
}

fn neighbor_changed(
    world: &mut GenWorld,
    queue: &mut TickQueue,
    pos: (i32, i32, i32),
    nb: (i32, i32, i32),
    r: &mut McpeRandom,
) {
    let id = get(world, pos.0, pos.1, pos.2);
    if id == AIR {
        return;
    }
    let liquid = matches!(id, WATER | STILL_WATER | LAVA | STILL_LAVA);
    if queue.insta && !liquid {
        return;
    }
    if !liquid {
        return;
    }
    solidify(world, id, pos, nb);
    if (id == STILL_WATER || id == STILL_LAVA) && get(world, pos.0, pos.1, pos.2) == id {
        let d = data(world, pos.0, pos.1, pos.2);
        set(world, pos.0, pos.1, pos.2, id - 1, d);
        queue_add(world, queue, pos, id - 1, tick_delay(id), r);
    }
}

fn can_spread_to(world: &GenWorld, water: bool, x: i32, y: i32, z: i32) -> bool {
    if y < 0 || !has_block(world, x, z) {
        return false;
    }
    let id = get(world, x, y, z);
    let same = if water {
        material::is_water(id)
    } else {
        material::is_lava(id)
    };
    if same || material::is_lava(id) {
        return false;
    }
    !water_blocking(id)
}

fn slope_distance(
    world: &GenWorld,
    water: bool,
    pos: (i32, i32, i32),
    dist: i32,
    from: i32,
) -> i32 {
    let mut best = 1000;
    for l in 0..4 {
        if (l == 0 && from == 1) || (l == 1 && from == 0) || (l == 2 && from == 3) || (l == 3 && from == 2)
        {
            continue;
        }
        let (mut x, y, mut z) = pos;
        match l {
            0 => x -= 1,
            1 => x += 1,
            2 => z -= 1,
            _ => z += 1,
        }
        if water_blocking(get(world, x, y, z)) {
            continue;
        }
        let id = get(world, x, y, z);
        let same = if water {
            material::is_water(id)
        } else {
            material::is_lava(id)
        };
        if same && data(world, x, y, z) == 0 {
            continue;
        }
        if water_blocking(get(world, x, y - 1, z)) {
            if dist <= 3 {
                let d = slope_distance(world, water, (x, y, z), dist + 1, l);
                if best >= d {
                    best = d;
                }
            }
            continue;
        }
        return dist;
    }
    best
}

fn get_spread(world: &GenWorld, water: bool, pos: (i32, i32, i32)) -> [bool; 4] {
    let mut cost = [1000i32; 4];
    for (i, c) in cost.iter_mut().enumerate() {
        let (mut x, y, mut z) = pos;
        match i {
            0 => x -= 1,
            1 => x += 1,
            2 => z -= 1,
            _ => z += 1,
        }
        if water_blocking(get(world, x, y, z)) {
            continue;
        }
        let id = get(world, x, y, z);
        let same = if water {
            material::is_water(id)
        } else {
            material::is_lava(id)
        };
        if same && data(world, x, y, z) == 0 {
            continue;
        }
        let mut v = water_blocking(get(world, x, y - 1, z)) as i32;
        if v != 0 {
            v = slope_distance(world, water, (x, y, z), 1, i as i32);
        }
        *c = v;
    }
    let mut best = if cost[1] < cost[0] { cost[1] } else { cost[0] };
    if best >= cost[2] {
        best = cost[2];
    }
    if best >= cost[3] {
        best = cost[3];
    }
    [
        best == cost[0],
        best == cost[1],
        best == cost[2],
        best == cost[3],
    ]
}

#[allow(clippy::too_many_arguments)]
fn try_spread_to(
    world: &mut GenWorld,
    queue: &mut TickQueue,
    id: u8,
    x: i32,
    y: i32,
    z: i32,
    d: i32,
    r: &mut McpeRandom,
) {
    if !can_spread_to(world, is_water_liquid(id), x, y, z) {
        return;
    }
    set(world, x, y, z, id, d as u8);
    if queue.insta {
        update_neighbors(world, queue, (x, y, z), r);
    }
    queue_add(world, queue, (x, y, z), id, tick_delay(id), r);
}

/// `LiquidBlockDynamic::tick`（id 为 8 或 10）
fn dynamic_tick(
    world: &mut GenWorld,
    queue: &mut TickQueue,
    pos: (i32, i32, i32),
    id: u8,
    r: &mut McpeRandom,
) {
    let water = is_water_liquid(id);
    let (x, y, z) = pos;
    let mut d = depth(world, water, x, y, z);
    let drop_off = if water { 1 } else { 2 };
    if !water {
        try_spread_fire(world, queue, pos, r);
    }
    let mut delay = tick_delay(id);
    if d > 0 {
        let mut counter = 0;
        let mut highest = |world: &GenWorld, x: i32, y: i32, z: i32, limit: i32| -> i32 {
            let mut dd = depth(world, water, x, y, z);
            if dd < 0 {
                return limit;
            }
            if dd == 0 {
                counter += 1;
            }
            if dd > 7 {
                dd = 0;
            }
            if dd < limit || limit < 0 {
                dd
            } else {
                limit
            }
        };
        let mut h = highest(world, x - 1, y, z, -100);
        h = highest(world, x + 1, y, z, h);
        h = highest(world, x, y, z + 1, h);
        h = highest(world, x, y, z - 1, h);
        let mut nd = h + drop_off;
        if nd > 7 || h < 0 {
            nd = -1;
        }
        let above = depth(world, water, x, y + 1, z);
        if above >= 0 {
            nd = if above <= 7 { above + 8 } else { above };
        }
        if counter > 1 && water {
            let below = get(world, x, y - 1, z);
            if mat_solid(below)
                || (material::is_water(below) && data(world, x, y - 1, z) == 0)
            {
                nd = 0;
            }
        }
        if !water && d < 8 && nd < 8 && nd > d && r.next_int(4) != 0 {
            delay *= 4;
        }
        if nd != d {
            d = nd;
            if d < 0 {
                set(world, x, y, z, AIR, 0);
            } else {
                set(world, x, y, z, id, d as u8);
                update_neighbors(world, queue, pos, r);
                queue_add(world, queue, pos, id, delay, r);
            }
        } else {
            set_static(world, pos, id);
        }
    } else {
        set_static(world, pos, id);
    }
    if can_spread_to(world, water, x, y - 1, z) {
        if !water && material::is_water(get(world, x, y - 1, z)) {
            set(world, x, y - 1, z, STONE, 0);
            return;
        }
        if d >= 8 {
            try_spread_to(world, queue, id, x, y - 1, z, d, r);
        } else {
            try_spread_to(world, queue, id, x, y - 1, z, d + 8, r);
        }
    } else if d >= 0 && (d == 0 || water_blocking(get(world, x, y - 1, z))) {
        let spreads = get_spread(world, water, pos);
        let mut n = d + drop_off;
        if d > 7 {
            n = 1;
        }
        if n > 7 {
            return;
        }
        if spreads[0] {
            try_spread_to(world, queue, id, x - 1, y, z, n, r);
        }
        if spreads[1] {
            try_spread_to(world, queue, id, x + 1, y, z, n, r);
        }
        if spreads[2] {
            try_spread_to(world, queue, id, x, y, z - 1, n, r);
        }
        if spreads[3] {
            try_spread_to(world, queue, id, x, y, z + 1, n, r);
        }
    }
}

/// `LiquidBlockDynamic::_setStatic`
fn set_static(world: &mut GenWorld, pos: (i32, i32, i32), id: u8) {
    let d = data(world, pos.0, pos.1, pos.2);
    set(world, pos.0, pos.1, pos.2, id + 1, d);
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::level::format::chunk::Chunk;

    fn basin() -> HashMap<(i32, i32), Chunk> {
        let mut chunks = HashMap::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let mut chunk = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..64 {
                            chunk.set_block(x, y, z, STONE);
                        }
                    }
                }
                chunks.insert((cx, cz), chunk);
            }
        }
        chunks
    }

    fn water_count(chunks: &HashMap<(i32, i32), Chunk>) -> usize {
        let mut n = 0;
        for chunk in chunks.values() {
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        if matches!(chunk.block(x, y, z), WATER | STILL_WATER) {
                            n += 1;
                        }
                    }
                }
            }
        }
        n
    }

    #[test]
    fn heap_pops_in_tick_order() {
        let mut q = TickQueue::new();
        q.push(Entry {
            pos: (0, 0, 0),
            id: 8,
            tick: 3,
        });
        q.push(Entry {
            pos: (1, 0, 0),
            id: 8,
            tick: 1,
        });
        q.push(Entry {
            pos: (2, 0, 0),
            id: 8,
            tick: 2,
        });
        assert_eq!(q.pop().tick, 1);
        assert_eq!(q.pop().tick, 2);
        assert_eq!(q.pop().tick, 3);
    }

    #[test]
    fn water_spreads_and_settles() {
        let mut chunks = basin();
        let mut rng = McpeRandom::new(7);
        {
            let mut world = GenWorld::new(&mut chunks);
            let mut queue = TickQueue::new();
            set(&mut world, 8, 64, 8, WATER, 0);
            queue_add(&mut world, &mut queue, (8, 64, 8), WATER, 0, &mut rng);
            tick_all(&mut world, &mut queue);
        }
        assert!(water_count(&chunks) > 1, "水应当向四周流动");
    }
}
