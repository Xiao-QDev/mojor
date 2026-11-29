//! `BoundingBox`（MCPE 0.14.1 `world/level/levelgen/structure/BoundingBox.h`）。
//!
//! 坐标含端点；空盒用“最小值 > 最大值”表示，`valid()` 为 false。
//! 结构生成里它既描述片段占位，也描述“当前区块的写权限列框”。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundingBox {
    pub x0: i32,
    pub y0: i32,
    pub z0: i32,
    pub x1: i32,
    pub y1: i32,
    pub z1: i32,
}

impl BoundingBox {
    /// 源码里的空盒：`0x7FFFFFFF` / `-2147483647`
    pub const EMPTY: Self = Self {
        x0: i32::MAX,
        y0: i32::MAX,
        z0: i32::MAX,
        x1: i32::MIN + 1,
        y1: i32::MIN + 1,
        z1: i32::MIN + 1,
    };

    pub fn new(x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32) -> Self {
        Self { x0, y0, z0, x1, y1, z1 }
    }

    pub fn x_span(&self) -> i32 {
        self.x1 - self.x0 + 1
    }

    pub fn y_span(&self) -> i32 {
        self.y1 - self.y0 + 1
    }

    pub fn z_span(&self) -> i32 {
        self.z1 - self.z0 + 1
    }

    pub fn is_inside(&self, x: i32, y: i32, z: i32) -> bool {
        x >= self.x0 && x <= self.x1 && z >= self.z0 && z <= self.z1 && y >= self.y0 && y <= self.y1
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.x1 >= other.x0
            && self.x0 <= other.x1
            && self.z1 >= other.z0
            && self.z0 <= other.z1
            && self.y1 >= other.y0
            && self.y0 <= other.y1
    }

    /// `x1 >= x0 && y1 >= y0 && z1 >= z0`：结构片段“有效”的判据
    pub fn valid(&self) -> bool {
        self.x1 >= self.x0 && self.y1 >= self.y0 && self.z1 >= self.z0
    }

    /// 把所有端点平移 `dy`（结构整体下沉/上移时用）
    pub fn shift_y(&mut self, dy: i32) {
        self.y0 += dy;
        self.y1 += dy;
    }

    /// `BoundingBox::orientBox`：按片段朝向把局部尺寸换成世界范围
    ///
    /// 朝向 1/3 的 x 用 depth/offZ、z 用 width/offX，与源码逐行一致。
    #[allow(clippy::too_many_arguments)]
    pub fn orient_box(
        x: i32,
        y: i32,
        z: i32,
        off_x: i32,
        off_y: i32,
        off_z: i32,
        width: i32,
        height: i32,
        depth: i32,
        orientation: i32,
    ) -> Self {
        match orientation {
            2 => Self::new(
                x + off_x,
                y + off_y,
                z - depth + 1 + off_z,
                x + width - 1 + off_x,
                y + height - 1 + off_y,
                z + off_z,
            ),
            1 => Self::new(
                x - depth + 1 + off_z,
                y + off_y,
                z + off_x,
                x + off_z,
                y + height - 1 + off_y,
                z + width - 1 + off_x,
            ),
            3 => Self::new(
                x + off_z,
                y + off_y,
                z + off_x,
                x + depth - 1 + off_z,
                y + height - 1 + off_y,
                z + width - 1 + off_x,
            ),
            _ => Self::new(
                x + off_x,
                y + off_y,
                z + off_z,
                x + width - 1 + off_x,
                y + height - 1 + off_y,
                z + depth - 1 + off_z,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intersects_and_contains() {
        let a = BoundingBox::new(0, 0, 0, 15, 63, 15);
        let b = BoundingBox::new(15, 50, 15, 30, 80, 30);
        let c = BoundingBox::new(16, 50, 16, 30, 80, 30);
        assert!(a.intersects(&b));
        assert!(!a.intersects(&c));
        assert!(a.is_inside(0, 0, 0));
        assert!(a.is_inside(15, 63, 15));
        assert!(!a.is_inside(16, 63, 15));
    }

    #[test]
    fn empty_box_is_invalid_and_matches_nothing() {
        let empty = BoundingBox::EMPTY;
        assert!(!empty.valid());
        let a = BoundingBox::new(0, 0, 0, 1, 1, 1);
        assert!(!empty.intersects(&a));
        assert!(!a.intersects(&empty));
    }
}
