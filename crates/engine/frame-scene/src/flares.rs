//! Draw records shared by flare extraction and the GPU passes.

/// A query quad in the target's pixels: `[x0, x1) x [y0, y1)` at the
/// vertices' `z` and `w` (depth units, `[0, z scale]`), and its expected
/// count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    pub z: f32,
    pub w: f32,
    pub area: u32,
}

/// The composite's rings: sixteen fans.
pub const RINGS: usize = 16;

/// What `0x00046ea0` reads besides the view lens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowConstants {
    pub camera: [f32; 3],
    pub forward: [f32; 3],
    pub dim: f32,
    pub cos: f32,
    pub cos_scale: f32,
    pub half: f32,
    pub ring: [f32; 2],
    pub ring_start: f32,
    pub epsilon: f32,
    pub source: [f32; 2],
}

/// One glow `0x00046ea0` draws: its rectangle in the target's pixels and
/// its weights. The mask and the down-sample cover `rect`; ring `i` of
/// the composite covers it grown by [`Glow::ring`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// `(x0, y0, x1, y1)`: the projected point rounded, plus and minus the
    /// half size.
    pub rect: [f32; 4],
    /// The view-angle fade (`[esp+8]` at `0x00046f50`).
    pub fade: f32,
    /// The composite's weight: the fade times the dim factor
    /// (`0x0004772c`).
    pub weight: f32,
}

/// One composite fan: its rectangle and the weight register 9 carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub rect: [f32; 4],
    pub weight: f32,
}

impl Glow {
    /// Ring `i` (`0x00047740`..`0x0004785d`): the rectangle grown each
    /// side by `i * RING[0] * RING[1] - RING_START`, weight
    /// `weight / (i + 1)`. The sums keep the guest's order.
    pub fn ring(&self, k: &GlowConstants, i: u32) -> Ring {
        let off = i as i32 as f32 * k.ring[0] * k.ring[1] - k.ring_start;
        let [x0, y0, x1, y1] = self.rect;
        Ring {
            rect: [x0 - off, y0 - off, off + x1, off + y1],
            weight: self.weight / (i + 1) as i32 as f32,
        }
    }

    pub fn rings(&self, k: &GlowConstants) -> [Ring; RINGS] {
        std::array::from_fn(|i| self.ring(k, i as u32))
    }
}
