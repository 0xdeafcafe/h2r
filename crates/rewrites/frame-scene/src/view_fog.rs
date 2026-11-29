//! The view's fog ramps: the six vertex constants `c[12..17]` the view
//! setup uploads before a view's draws (docs/graphics/native-world.md,
//! "What a world pass reads").
//!
//! **Code** (`h2 disasm 0x13436 6`, `0x25a10 160`): the view setup
//! `0x000132d0` copies the view's fog block to `0x0048574c` (the render
//! context's `+0x14c`) and, when the view's byte `+0x26c` is set (every
//! game view's, `one_frame::game::environment`), calls `0x00025a10` with
//! ECX the camera's position (`0x004b9da0`), EAX its forward (`+0xc`) and
//! EDX the block. That function builds 24 floats on its stack and uploads
//! them at `0x00025c75` (`0x003f7330`, ECX 12, six registers). With `p`
//! the position, `f` the forward, `d = (p.z f.z + p.y f.y) + p.x f.x` and
//! `r(x) = 1 / max(1e-4, x)` (`[0x0045dbdc]`, `comiss; ja`):
//!
//! | Register | x, y, z | w |
//! |---|---|---|
//! | `c[12]` | `f · r(+0x30 - +0x2c)` | `0 - (+0x2c + d) · r(+0x30 - +0x2c)` |
//! | `c[13]` | `0 - (+0xf4, +0xf8, +0xfc) · r(+0xb4)` | `+0x100 · r(+0xb4)` |
//! | `c[14]` | `f · r(+0xb0)` | `0 - (+0x110 + d) · r(+0xb0)` |
//! | `c[15]` | x `clamp(0 - +0x108 · r(+0xb4), 0, 1)`, y 0, z `+0x28` | `+0xac` |
//! | `c[16]` | `f · r(+0x48 - +0x44)` | `0 - (+0x44 + d) · r(+0x48 - +0x44)` |
//! | `c[17]` | x `+0x40`, y and z 0 | 0 |
//!
//! `c[12]` and `c[16]` are the near and far ramps of the view depth along
//! `f`: 0 at the range's start, 1 at its end (`+0x2c`/`+0x30` and
//! `+0x44`/`+0x48`, the words `engine::planar_fog::other` names
//! `NEAR_START`..`FAR_END`). The arithmetic is single precision under the
//! game's MXCSR (round to nearest, nothing flushed, S); every `0 - x` is
//! the original's `subss` from zero, so a zero stays `+0`.

use serde::Serialize;

/// The first register of the block.
pub const FIRST: usize = 12;
/// The block's registers.
pub const REGISTERS: usize = 6;

/// The words of a view's fog block (`0x0048574c`) that `0x00025a10`
/// reads, by their offset in the block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ViewFog {
    /// `+0x2c`, `+0x30`: the near ramp's start and end.
    pub near: [f32; 2],
    /// `+0x44`, `+0x48`: the far ramp's start and end.
    pub far: [f32; 2],
    /// `+0x110`, `+0xb0`: the third ramp's start and length.
    pub third: [f32; 2],
    /// `+0xf4..+0x100`: the plane `c[13]` scales.
    pub plane: [f32; 4],
    /// `+0xb4`: the plane's divisor.
    pub plane_scale: f32,
    /// `+0x108`: `c[15].x` before its scale and clamp.
    pub plane_offset: f32,
    /// `+0x28` (`c[15].z`), `+0xac` (`c[15].w`), `+0x40` (`c[17].x`),
    /// copied as they are.
    pub copied: [f32; 3],
}

/// `[0x0045dbdc]`, the least range a divisor takes.
const TINY: f32 = 1.0e-4;

/// `1 / x`, `x` no less than [`TINY`] (`comiss tiny, x; ja`: a NaN `x`
/// stays NaN).
fn reciprocal(x: f32) -> f32 {
    1.0 / if TINY > x { TINY } else { x }
}

impl ViewFog {
    /// The block's byte offsets of the words, in the field order above.
    pub const OFFSETS: [u32; 15] = [
        0x2c, 0x30, 0x44, 0x48, 0x110, 0xb0, 0xf4, 0xf8, 0xfc, 0x100, 0xb4, 0x108, 0x28, 0xac, 0x40,
    ];

    /// The constants `c[12..17]` for a camera at `position` looking along
    /// `forward`, in `0x00025a10`'s order of operations.
    pub fn constants(&self, position: [f32; 3], forward: [f32; 3]) -> [[f32; 4]; REGISTERS] {
        let (p, f) = (position, forward);
        let d = (p[2] * f[2] + p[1] * f[1]) + p[0] * f[0];
        let ramp = |start: f32, scale: f32| {
            [
                f[0] * scale,
                f[1] * scale,
                f[2] * scale,
                0.0 - (start + d) * scale,
            ]
        };
        let near = reciprocal(self.near[1] - self.near[0]);
        let far = reciprocal(self.far[1] - self.far[0]);
        let third = reciprocal(self.third[1]);
        let plane = reciprocal(self.plane_scale);
        let offset = 0.0 - self.plane_offset * plane;
        let offset = if 0.0 > offset {
            0.0
        } else if offset > 1.0 {
            1.0
        } else {
            offset
        };
        let [a, b, c, w] = self.plane;
        let [z, ac, x] = self.copied;
        [
            ramp(self.near[0], near),
            [0.0 - a * plane, 0.0 - b * plane, 0.0 - c * plane, w * plane],
            ramp(self.third[0], third),
            [offset, 0.0, z, ac],
            ramp(self.far[0], far),
            [x, 0.0, 0.0, 0.0],
        ]
    }

    /// The words from the block's bytes at [`Self::OFFSETS`]; `word`
    /// reads one (`None`: unread).
    pub fn read(word: impl Fn(u32) -> Option<f32>) -> Option<Self> {
        let w = |n: usize| word(Self::OFFSETS[n]);
        Some(Self {
            near: [w(0)?, w(1)?],
            far: [w(2)?, w(3)?],
            third: [w(4)?, w(5)?],
            plane: [w(6)?, w(7)?, w(8)?, w(9)?],
            plane_scale: w(10)?,
            plane_offset: w(11)?,
            copied: [w(12)?, w(13)?, w(14)?],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_near_and_far_ramps_run_from_0_at_the_start_to_1_at_the_end() {
        let fog = ViewFog {
            near: [10.0, 42.0],
            far: [100.0, 164.0],
            ..Default::default()
        };
        let (p, f) = ([5.0, 0.0, 2.0], [1.0, 0.0, 0.0]);
        let c = fog.constants(p, f);
        let at = |r: [f32; 4], x: f32| r[0] * x + r[1] * 0.0 + r[2] * 2.0 + r[3];
        assert_eq!(at(c[0], 15.0), 0.0, "near start, 10 past the camera");
        assert_eq!(at(c[0], 47.0), 1.0, "near end");
        assert_eq!(at(c[4], 105.0), 0.0);
        assert_eq!(at(c[4], 169.0), 1.0);
    }

    #[test]
    fn each_register_is_the_original_s_arithmetic() {
        let fog = ViewFog {
            near: [1.0, 3.0],
            far: [4.0, 8.0],
            third: [2.0, 0.5],
            plane: [0.0, 0.0, 1.0, -6.0],
            plane_scale: 4.0,
            plane_offset: -2.0,
            copied: [0.25, 0.75, 9.0],
        };
        let c = fog.constants([1.0, 2.0, 3.0], [0.0, 0.0, 1.0]);
        // d = 3: the near ramp over 2, the third over 0.5, the far over 4.
        assert_eq!(c[0], [0.0, 0.0, 0.5, -2.0]);
        assert_eq!(c[1], [0.0, 0.0, -0.25, -1.5]);
        assert_eq!(c[2], [0.0, 0.0, 2.0, -10.0]);
        assert_eq!(c[3], [0.5, 0.0, 0.25, 0.75]);
        assert_eq!(c[4], [0.0, 0.0, 0.25, -1.75]);
        assert_eq!(c[5], [9.0, 0.0, 0.0, 0.0]);
        // A zero lane is `0 - 0`, +0, not -0.
        assert!(c[0][0].is_sign_positive() && c[1][0].is_sign_positive());
    }

    #[test]
    fn a_range_below_the_least_takes_the_least_and_the_offset_clamps() {
        let fog = ViewFog {
            plane_scale: 0.0,
            plane_offset: -1.0,
            ..Default::default()
        };
        let c = fog.constants([0.0; 3], [1.0, 0.0, 0.0]);
        assert_eq!(c[0][0], 1.0 / TINY);
        assert_eq!(c[3][0], 1.0, "0 - (-1 / 1e-4) clamps to 1");
        let fog = ViewFog {
            plane_scale: 1.0,
            plane_offset: 1.0,
            ..Default::default()
        };
        assert_eq!(fog.constants([0.0; 3], [1.0, 0.0, 0.0])[3][0], 0.0);
    }

    #[test]
    fn the_words_read_at_their_offsets() {
        let fog = ViewFog::read(|o| Some(o as f32)).unwrap();
        assert_eq!(fog.near, [44.0, 48.0]);
        assert_eq!(fog.third, [272.0, 176.0]);
        assert_eq!(fog.plane, [244.0, 248.0, 252.0, 256.0]);
        assert_eq!((fog.plane_scale, fog.plane_offset), (180.0, 264.0));
        assert_eq!(fog.copied, [40.0, 172.0, 64.0]);
        assert_eq!(ViewFog::read(|o| (o != 0x108).then_some(1.0)), None);
    }
}
