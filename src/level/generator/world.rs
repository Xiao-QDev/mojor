// 生成期的区块视图 对齐 Nukkit 的 ChunkManager 接口
// 生成器可以通过它跨区块读写 装饰物长在区块边界上也不会被截断
use std::collections::HashMap;

use crate::level::format::chunk::{CHUNK_HEIGHT, Chunk};
use crate::level::generator::vanilla::population::material;

/// MCPE `Biome::RAIN_TEMP_THRESHOLD`，结冰判定用
const RAIN_TEMP_THRESHOLD: f64 = 0.15;

pub struct GenWorld<'a> {
    chunks: &'a mut HashMap<(i32, i32), Chunk>,
    // 本 region 的区块范围 越界的读写直接丢掉
    bounds: Option<((i32, i32), (i32, i32))>,
    // 只读地形层：chunks 里没有的区块先克隆一份再写（区块级写时复制）。
    // 每个待装饰区块都用一份干净的视图，装饰结果与调用顺序、邻居装饰无关。
    base: Option<&'a HashMap<(i32, i32), Chunk>>,
}

impl<'a> GenWorld<'a> {
    pub fn new(chunks: &'a mut HashMap<(i32, i32), Chunk>) -> Self {
        Self {
            chunks,
            bounds: None,
            base: None,
        }
    }

    /// 写时复制视图：读取先看本层写入、再看只读地形；写入时把整个区块
    /// 从地形克隆过来。装饰一个区块前调用 [`Self::reset_overlay`] 丢掉
    /// 上一次的写入，就能保证每次都从纯地形开始。
    pub fn with_base(
        chunks: &'a mut HashMap<(i32, i32), Chunk>,
        base: &'a HashMap<(i32, i32), Chunk>,
    ) -> Self {
        Self {
            chunks,
            bounds: None,
            base: Some(base),
        }
    }

    /// 丢掉本视图所有写入，回到纯地形。
    pub fn reset_overlay(&mut self) {
        self.chunks.clear();
    }

    pub fn with_bounds(mut self, bounds: Option<((i32, i32), (i32, i32))>) -> Self {
        self.bounds = bounds;
        self
    }

    fn in_bounds(&self, chunk_x: i32, chunk_z: i32) -> bool {
        match self.bounds {
            Some(((min_x, min_z), (max_x, max_z))) => {
                (min_x..=max_x).contains(&chunk_x) && (min_z..=max_z).contains(&chunk_z)
            }
            None => true,
        }
    }

    fn find_chunk(&self, chunk_x: i32, chunk_z: i32) -> Option<&Chunk> {
        if !self.in_bounds(chunk_x, chunk_z) {
            return None;
        }
        self.chunks
            .get(&(chunk_x, chunk_z))
            .or_else(|| self.base.and_then(|base| base.get(&(chunk_x, chunk_z))))
    }

    fn materialize(&mut self, chunk_x: i32, chunk_z: i32) -> Option<&mut Chunk> {
        if !self.in_bounds(chunk_x, chunk_z) {
            return None;
        }
        if !self.chunks.contains_key(&(chunk_x, chunk_z)) {
            let source = self.base.and_then(|base| base.get(&(chunk_x, chunk_z)))?;
            self.chunks.insert((chunk_x, chunk_z), source.clone());
        }
        self.chunks.get_mut(&(chunk_x, chunk_z))
    }

    pub fn contains(&self, chunk_x: i32, chunk_z: i32) -> bool {
        self.find_chunk(chunk_x, chunk_z).is_some()
    }

    pub fn chunk(&self, chunk_x: i32, chunk_z: i32) -> Option<&Chunk> {
        self.find_chunk(chunk_x, chunk_z)
    }

    pub fn chunk_mut(&mut self, chunk_x: i32, chunk_z: i32) -> Option<&mut Chunk> {
        self.materialize(chunk_x, chunk_z)
    }

    pub fn block(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(0..CHUNK_HEIGHT as i32).contains(&y) {
            return 0;
        }
        self.find_chunk(x >> 4, z >> 4)
            .map(|chunk| chunk.block((x & 0xf) as usize, y as usize, (z & 0xf) as usize))
            .unwrap_or(0)
    }

    // 区块不存在或高度越界时静默丢弃 与 Nukkit 的 setBlockIdAt 一致
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: u8) {
        if !(0..CHUNK_HEIGHT as i32).contains(&y) {
            return;
        }
        if let Some(chunk) = self.materialize(x >> 4, z >> 4) {
            chunk.set_block((x & 0xf) as usize, y as usize, (z & 0xf) as usize, id);
        }
    }

    pub fn meta(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(0..CHUNK_HEIGHT as i32).contains(&y) {
            return 0;
        }
        self.find_chunk(x >> 4, z >> 4)
            .map(|chunk| chunk.meta((x & 0xf) as usize, y as usize, (z & 0xf) as usize))
            .unwrap_or(0)
    }

    pub fn set_meta(&mut self, x: i32, y: i32, z: i32, data: u8) {
        if !(0..CHUNK_HEIGHT as i32).contains(&y) {
            return;
        }
        if let Some(chunk) = self.materialize(x >> 4, z >> 4) {
            chunk.set_meta((x & 0xf) as usize, y as usize, (z & 0xf) as usize, data);
        }
    }

    pub fn set_block_with_meta(&mut self, x: i32, y: i32, z: i32, id: u8, data: u8) {
        self.set_block(x, y, z, id);
        if data != 0 {
            self.set_meta(x, y, z, data);
        }
    }

    // RTG 内部统一用 state = id << 4 | meta 记法，population 阶段直接用它读写
    pub fn block_state(&self, x: i32, y: i32, z: i32) -> i32 {
        (self.block(x, y, z) as i32) << 4 | self.meta(x, y, z) as i32
    }

    pub fn set_block_state(&mut self, x: i32, y: i32, z: i32, state: i32) -> bool {
        if !(0..CHUNK_HEIGHT as i32).contains(&y) {
            return false;
        }
        if self.block_state(x, y, z) == state {
            return false;
        }
        let Some(chunk) = self.materialize(x >> 4, z >> 4) else {
            return false;
        };
        let (lx, ly, lz) = ((x & 0xf) as usize, y as usize, (z & 0xf) as usize);
        chunk.set_block(lx, ly, lz, (state >> 4) as u8);
        chunk.set_meta(lx, ly, lz, (state & 0xf) as u8);
        true
    }

    pub fn is_air(&self, x: i32, y: i32, z: i32) -> bool {
        self.block(x, y, z) == 0
    }

    // 对应 RTG 的 `isBlockLoaded`：只看区块在不在，不看 y
    pub fn is_block_loaded(&self, x: i32, z: i32) -> bool {
        self.contains(x >> 4, z >> 4)
    }

    // 生成期没有真实光照，按"露天"处理（与 RTG 在明亮地表的行为一致）
    pub fn light(&self, _x: i32, _y: i32, _z: i32) -> u8 {
        15
    }

    pub fn biome(&self, x: i32, z: i32) -> u8 {
        self.chunk(x >> 4, z >> 4)
            .map(|chunk| chunk.biome_id((x & 0xf) as usize, (z & 0xf) as usize))
            .unwrap_or(0)
    }

    pub fn set_biome(&mut self, x: i32, z: i32, id: u8, color: i32) {
        if let Some(chunk) = self.chunk_mut(x >> 4, z >> 4) {
            chunk.set_biome((x & 0xf) as usize, (z & 0xf) as usize, id, color);
        }
    }

    // 对齐 FullChunk.getHighestBlockAt：自上而下第一个非空气
    pub fn highest_block(&self, x: i32, z: i32) -> i32 {
        for y in (0..CHUNK_HEIGHT as i32).rev() {
            if self.block(x, y, z) != 0 {
                return y;
            }
        }
        0
    }

    // ---- MCPE 语义的列查询（人口阶段专用，与上面 Nukkit 风格的助手不混用）----

    /// `BlockSource::getHeightmap`：读区块里存的高度图。
    ///
    /// 这份高度图在 `loadChunk` 结束时由
    /// [`recalc_heightmap`](crate::level::generator::vanilla::population::recalc_heightmap)
    /// 写入，`postProcess` 期间装饰写方块不会更新它，所以对同一列多次查询得到的是
    /// 生成阶段的快照——装饰器的选择依赖这一点。
    pub fn heightmap(&self, x: i32, z: i32) -> u8 {
        self.find_chunk(x >> 4, z >> 4)
            .map(|chunk| chunk.height((x & 0xf) as usize, (z & 0xf) as usize))
            .unwrap_or(0)
    }

    /// `LevelChunk::getTopSolidBlock`：从 `y_start` 往下找第一个非“可穿过”方块，
    /// 返回它上面一格。树叶无论 `include_water` 都视为可穿过。
    pub fn top_solid_block(&self, x: i32, y_start: i32, z: i32, include_water: bool) -> u8 {
        let mut height = y_start;
        loop {
            let id = self.block(x, height, z);
            let passable = material::is_leaves(id)
                || (!material::blocks_motion(id)
                    && (!include_water || !material::is_water(id)));
            height -= 1;
            if !(passable && height != 0) {
                return if height != 0 { (height + 2) as u8 } else { 0 };
            }
        }
    }

    /// `LevelChunk::getTopRainBlockPos` 的 y：从 127 往下第一个“挡雨”方块
    /// （材质 `getBlocksMotion()` 或 `isLiquid()`）的上面一格，整列可穿时为 -1。
    pub fn top_rain_block_y(&self, x: i32, z: i32) -> i32 {
        let mut y = CHUNK_HEIGHT as i32 - 1;
        let mut height = -1;
        while y > 0 && height == -1 {
            let id = self.block(x, y, z);
            if !material::blocks_motion(id) && !material::is_liquid(id) {
                y -= 1;
            } else {
                height = y + 1;
            }
        }
        height.min(CHUNK_HEIGHT as i32 - 1)
    }

    /// `BlockSource::isEmptyBlock`
    pub fn is_empty_block(&self, x: i32, y: i32, z: i32) -> bool {
        self.block(x, y, z) == material::AIR
    }

    /// 生成期的天空光：复现 `recalcHeightmap` 里那段自顶向下衰减的循环。
    /// 生成阶段还没有光照引擎，这是唯一的天空光来源。
    pub fn sky_light(&self, x: i32, y: i32, z: i32) -> u8 {
        if y <= 0 || y >= CHUNK_HEIGHT as i32 {
            return 0;
        }
        let mut light = 15i32;
        for hi in (y..CHUNK_HEIGHT as i32).rev() {
            light -= material::light_block(self.block(x, hi, z)) as i32;
            if light <= 0 {
                return 0;
            }
        }
        light as u8
    }

    /// `BlockSource::shouldFreezeIgnoreNeighbors`：温度够低、方块光是 0、
    /// 且是静止/流动水（meta 为 0）时结冰。
    pub fn should_freeze_ignore_neighbors(&self, x: i32, y: i32, z: i32) -> bool {
        let temperature = crate::level::generator::biome::biome(self.biome(x, z)).temperature;
        if temperature > RAIN_TEMP_THRESHOLD {
            return false;
        }
        if !(0..CHUNK_HEIGHT as i32).contains(&y) {
            return false;
        }
        // 生成期没有方块光源，getBrightness(BLOCK) 恒为 0 < 10
        let id = self.block(x, y, z);
        (id == crate::level::generator::blocks::WATER
            || id == crate::level::generator::blocks::STILL_WATER)
            && self.meta(x, y, z) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::generator::blocks::{BEDROCK, GRASS};

    #[test]
    fn reads_and_writes_across_chunks() {
        let mut chunks = HashMap::new();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        chunks.insert((-1, 0), Chunk::empty(-1, 0));
        let mut world = GenWorld::new(&mut chunks);

        world.set_block(-1, 0, 5, BEDROCK);
        world.set_block(0, 4, 5, GRASS);
        assert_eq!(world.block(-1, 0, 5), BEDROCK);
        assert_eq!(world.block(0, 4, 5), GRASS);
        assert_eq!(world.highest_block(0, 5), 4);
    }

    #[test]
    fn missing_chunk_is_silently_ignored() {
        let mut chunks = HashMap::new();
        let mut world = GenWorld::new(&mut chunks);
        world.set_block(100, 10, 100, BEDROCK);
        assert_eq!(world.block(100, 10, 100), 0);
    }

    // 写时复制：没写过的区块读地形，写过之后读自己的副本，地形层不被污染。
    #[test]
    fn copy_on_write_view_starts_from_terrain() {
        let mut terrain = HashMap::new();
        let mut origin = Chunk::empty(0, 0);
        origin.set_block(1, 10, 1, 2);
        terrain.insert((0, 0), origin);

        let mut working = HashMap::new();
        let mut world = GenWorld::with_base(&mut working, &terrain);
        assert_eq!(world.block(1, 10, 1), 2, "没写过时读到地形");
        world.set_block(1, 11, 1, 17);
        assert_eq!(world.block(1, 11, 1), 17, "写过之后读到自己的副本");
        assert_eq!(terrain[&(0, 0)].block(1, 11, 1), 0, "地形层不能被污染");

        world.reset_overlay();
        assert_eq!(world.block(1, 11, 1), 0, "下一次装饰从纯地形开始");
        assert_eq!(world.block(1, 10, 1), 2);
    }

    // heightmap 是“最高遮光方块 y + 1”：植物不算，树叶算
    #[test]
    fn heightmap_uses_light_block_not_air() {
        use crate::level::generator::blocks::{LEAVES, STONE, TALL_GRASS};
        let mut chunk = Chunk::empty(0, 0);
        chunk.set_block(2, 63, 2, STONE);
        crate::level::generator::vanilla::population::recalc_heightmap(&mut chunk);
        assert_eq!(chunk.height(2, 2), 64, "石头顶上一格");

        chunk.set_block(2, 64, 2, TALL_GRASS);
        crate::level::generator::vanilla::population::recalc_heightmap(&mut chunk);
        assert_eq!(chunk.height(2, 2), 64, "高草透光，不影响高度");

        chunk.set_block(2, 70, 2, LEAVES);
        crate::level::generator::vanilla::population::recalc_heightmap(&mut chunk);
        assert_eq!(chunk.height(2, 2), 71, "树叶挡 1 格光，算进高度");

        let mut chunks = HashMap::new();
        chunks.insert((0, 0), chunk);
        let world = GenWorld::new(&mut chunks);

        assert_eq!(world.heightmap(2, 2), 71, "population 读存下来的高度图");
        assert_eq!(world.heightmap(5, 5), 0, "整列透光时为 0");
    }

    #[test]
    fn top_solid_block_skips_leaves_and_water() {
        use crate::level::generator::blocks::{LEAVES, SAND, STILL_WATER};
        let mut chunks = HashMap::new();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        let mut world = GenWorld::new(&mut chunks);

        world.set_block(3, 60, 3, SAND);
        world.set_block(3, 61, 3, STILL_WATER);
        world.set_block(3, 62, 3, STILL_WATER);
        world.set_block(3, 63, 3, LEAVES);

        // 水不算实心，树叶永远跳过：第一个挡路的是 y=60 的沙子，返回 61
        assert_eq!(world.top_solid_block(3, 127, 3, false), 61);
        // include_water 时水面即顶面，返回 62 + 1
        assert_eq!(world.top_solid_block(3, 127, 3, true), 63);
    }

    #[test]
    fn top_rain_block_stops_at_water_and_solid() {
        use crate::level::generator::blocks::{SAND, STILL_WATER, TALL_GRASS};
        let mut chunks = HashMap::new();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        let mut world = GenWorld::new(&mut chunks);

        world.set_block(4, 60, 4, SAND);
        world.set_block(4, 61, 4, STILL_WATER);
        world.set_block(4, 62, 4, TALL_GRASS);
        assert_eq!(world.top_rain_block_y(4, 4), 62, "水面上一格");
    }

    #[test]
    fn sky_light_is_cut_off_below_surface() {
        use crate::level::generator::blocks::{STONE, TALL_GRASS};
        let mut chunks = HashMap::new();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        let mut world = GenWorld::new(&mut chunks);

        world.set_block(5, 64, 5, STONE);
        world.set_block(5, 65, 5, TALL_GRASS);
        assert_eq!(world.sky_light(5, 70, 5), 15, "地表以上全亮");
        assert_eq!(world.sky_light(5, 65, 5), 15, "透光植物不衰减");
        assert_eq!(world.sky_light(5, 64, 5), 0, "石头以下全黑");
        assert_eq!(world.sky_light(5, 20, 5), 0);
    }

    #[test]
    fn freezing_needs_cold_biome_and_still_water() {
        use crate::level::generator::blocks::{STILL_WATER, WATER};
        let mut chunks = HashMap::new();
        chunks.insert((0, 0), Chunk::empty(0, 0));
        let mut world = GenWorld::new(&mut chunks);

        world.set_block(6, 62, 6, STILL_WATER);
        // 默认 biome 0 是海洋（温度 0.5），不结冰
        assert!(!world.should_freeze_ignore_neighbors(6, 62, 6));

        world.set_biome(6, 6, crate::level::generator::biome::ICE_PLAINS, 0);
        assert!(world.should_freeze_ignore_neighbors(6, 62, 6));

        world.set_meta(6, 62, 6, 1);
        assert!(!world.should_freeze_ignore_neighbors(6, 62, 6), "流水中 meta != 0 不结冰");

        world.set_block(6, 62, 6, WATER);
        world.set_meta(6, 62, 6, 0);
        assert!(world.should_freeze_ignore_neighbors(6, 62, 6), "流动水也结冰");
    }
}
