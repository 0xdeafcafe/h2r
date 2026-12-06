//! The weather plate's pixel combiner: the 60-word `D3DPIXELSHADERDEF`
//! that [`crate::weather_place::kind3`] builds at `0x00484f68`, read back
//! into the values `fs_strip_plate` (`particle_draw.wgsl`) uses, with the
//! combiner run on the CPU ([`PlateCombiner::shade`]) for the tests
//! (docs/rewrites/native-render/objects/native-particles.md, "Weather").
//!
//! The plate binds target 3 (the depth buffer read as `LIN_A8R8G8B8`:
//! `a` depth bits 23..16, `r` 15..8, `g` 7..0) to stage 0 and its three
//! layers to stages 1 to 3 (`0x00037f0f`, `0x000380e1`). The definition is
//! zeroed (`rep stosd`, `0x0003a9f8`) before `kind3` writes it, so every
//! word it leaves is 0. Its eight stages, with `t0` the scene's depth
//! word and the near end `v = floor(near * 65536)` split into bytes
//! `nl = v & 0xff`, `nh = v >> 8`:
//!
//! | Stage | What it computes |
//! |---|---|
//! | 0 | `v0 = t0.r` (`c0 = 0xff0000`, dot) |
//! | 1 | `r0.rgb = t0.r - nl`; `r0.a = t0.r - nl + 0.5` (halfbias) |
//! | 2 | `r1.rgb = r0.a >= 0.5 ? 1 : 0` (mux: no borrow); `r1.a = t0.a - nh` |
//! | 3 | `r0.rgb += 1 - r1.b` (the low byte's difference, wrapped); `r1.a -= (1 - r1.b) / 255` (the borrow) |
//! | 4 | `v0 = t1.a * tint.r`, `v1 = t2.a * tint.g`; `r1.a *= m4` |
//! | 5 | `v0 = (1 - v0)(1 - v1)`, `v1 = t3.a * tint.b`; `r1.a *= m5` |
//! | 6 | `r1.rgb = v0 (1 - v1)`; `r1.a = (r1.a * hi + r0.b * lo) * m6` |
//! | 7 | `r1.a *= 1 - r1.b` |
//! | final | `rgb = r1.a * fill`, `a = r1.a` |
//!
//! Every stage's result is held in `[-1, 1]`; the final combiner reads
//! `r1.a` in `[0, 1]`. So the plate's alpha is the fade times the layers'
//! cover: the fade is about `(d16 - near16) * far / 65025`, with `d16` the
//! scene's depth word's top 16 bits, rising from 0 at the sheet's near
//! end to 1 a span `1 / far` of the depth further on.

/// The values the combiner reads, in its own units (a byte over 255).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlateCombiner {
    /// The near end's low and high bytes: `c0.a` of stages 1 and 2.
    pub near: [f32; 2],
    /// Stage 6's `c1.a` (`hi`) and `c1.b` (`lo`).
    pub slope: [f32; 2],
    /// The multipliers on `r1.a` of stages 4, 5 and 6: the input pair
    /// `r1.a + r1.a * (D = one)` and the output shift.
    pub scale: [f32; 3],
    /// Each layer's tint: the green bytes of stage 4's `c0`, `c1` and
    /// stage 5's `c0`.
    pub tint: [f32; 3],
    /// The final combiner's `c0`: the plate's colour.
    pub fill: [f32; 3],
}

/// Word indices of the definition.
const ALPHA_INPUTS: usize = 0;
const C0: usize = 10;
const C1: usize = 18;
const ALPHA_OUTPUTS: usize = 26;
const FINAL_C0: usize = 43;

fn byte(word: u32, shift: u32) -> f32 {
    ((word >> shift) & 0xff) as f32 / 255.0
}

fn rgb(word: u32) -> [f32; 3] {
    [byte(word, 16), byte(word, 8), byte(word, 0)]
}

/// An output word's shift: `0x10 << 12` doubles, `0x20 << 12` quadruples.
/// `None` for the bias or a shift right, which `kind3` never sets.
fn shift(output: u32) -> Option<f32> {
    match (output >> 12) & 0x38 {
        0 => Some(1.0),
        0x10 => Some(2.0),
        0x20 => Some(4.0),
        _ => None,
    }
}

/// `x` held in a combiner register's `[-1, 1]`.
fn held(x: f32) -> f32 {
    x.clamp(-1.0, 1.0)
}

impl PlateCombiner {
    /// The values of `define`, as [`crate::weather_place::kind3`] leaves
    /// it. `None` when a word the values come from is not the shape
    /// `kind3` writes.
    pub fn of(define: &[u32; 60]) -> Option<Self> {
        // Stages 4 and 5: `A = r1.a, B = one, C = r1.a, D = zero | one`.
        let pair = |stage: usize| -> Option<f32> {
            let input = define[ALPHA_INPUTS + stage];
            (input & !0x20 == 0x1d20_1d00).then_some(if input & 0x20 != 0 { 2.0 } else { 1.0 })
        };
        let out = |stage: usize| shift(define[ALPHA_OUTPUTS + stage]);
        Some(Self {
            near: [byte(define[C0 + 1], 24), byte(define[C0 + 2], 24)],
            slope: [byte(define[C1 + 6], 24), byte(define[C1 + 6], 0)],
            scale: [pair(4)? * out(4)?, pair(5)? * out(5)?, out(6)?],
            tint: [byte(define[C0 + 4], 8), byte(define[C1 + 4], 8), byte(define[C0 + 5], 8)],
            fill: rgb(define[FINAL_C0]),
        })
    }

    /// The fade at a scene depth word (`word`, 24 bits): stages 0 to 6's
    /// `r1.a` as the final combiner reads it, in `[0, 1]`.
    pub fn fade(&self, word: u32) -> f32 {
        let (a, r) = ((word >> 16 & 0xff) as f32 / 255.0, (word >> 8 & 0xff) as f32 / 255.0);
        let [nl, nh] = self.near;
        // Stage 1, then stage 2's mux, which tests the top bit of `r0.a`:
        // set when the middle byte is not below the near end's low byte.
        let low = held(r - nl);
        let carry = (word >> 8 & 0xff) >= (nl * 255.0).round() as u32;
        let borrow = if carry { 0.0 } else { 1.0 };
        let mut high = held(a - nh);
        // Stage 3.
        let low = held(low + borrow);
        high = held(high - borrow / 255.0);
        // Stages 4 to 6.
        high = held(high * self.scale[0]);
        high = held(high * self.scale[1]);
        let [hi, lo] = self.slope;
        held((high * hi + low * lo) * self.scale[2]).clamp(0.0, 1.0)
    }

    /// The layers' cover from their alphas `layers` (stages 1 to 3):
    /// `1 - (1 - t1.a tint.r)(1 - t2.a tint.g)(1 - t3.a tint.b)`.
    pub fn cover(&self, layers: [f32; 3]) -> f32 {
        let t = |i: usize| (layers[i].clamp(0.0, 1.0) * self.tint[i]).clamp(0.0, 1.0);
        1.0 - (1.0 - t(0)) * (1.0 - t(1)) * (1.0 - t(2))
    }

    /// The combiner's output at a scene depth word with the layers'
    /// alphas: premultiplied colour and alpha, for `ONE / INVSRCALPHA`.
    /// Alpha 0 fails the plate's alpha test (`GREATER` 0).
    pub fn shade(&self, word: u32, layers: [f32; 3]) -> [f32; 4] {
        let alpha = (self.fade(word) * self.cover(layers)).clamp(0.0, 1.0);
        let [r, g, b] = self.fill.map(|f| f * alpha);
        [r, g, b, alpha]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather_place::{Colours, Globals, Range, kind3};

    fn combiner(near: f32, far: f32) -> PlateCombiner {
        let range = Range { near, far, cap: 128.0, fade: 0.0, rescaled: false };
        let colours = Colours { flag: true, rgb: [[0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.5, 0.25, 1.0]] };
        let g = Globals { scale: 1024.0, limit: 0.0, target: 0 };
        PlateCombiner::of(&kind3(&range, &colours, true, true, g).define).unwrap()
    }

    /// The depth word of the top 16 bits `d16`.
    fn word(d16: u32) -> u32 {
        d16 << 8
    }

    /// The retail fade with no register in the way: the 16-bit depth past
    /// the near end, times `far`, over 255 squared.
    fn linear(near: f32, far: f32, d16: u32) -> f32 {
        let n16 = (f64::from(near) * 65536.0).floor() as i64;
        ((d16 as i64 - n16) as f32 * far / 65025.0).clamp(0.0, 1.0)
    }

    #[test]
    fn the_values_are_kind3s_words() {
        // near 0.5 + 0x34 / 65536: bytes 0x80 and 0x34; far 3 is mip 2.
        let c = combiner(0.5 + 52.0 / 65536.0, 3.0);
        assert_eq!(c.near, [52.0 / 255.0, 128.0 / 255.0]);
        // hi = floor(3 * 256 / 4) = 192, lo = floor(1.5) = 1.
        assert_eq!(c.slope, [192.0 / 255.0, 1.0 / 255.0]);
        // n = 2: stage 4 doubles, stage 5 keeps, stage 6 doubles.
        assert_eq!(c.scale, [2.0, 1.0, 2.0]);
        assert_eq!(c.tint, [1.0; 3]);
        assert_eq!(c.fill, [128.0 / 255.0, 64.0 / 255.0, 1.0]);
        let mut bad = kind3(
            &Range { near: 0.5, far: 3.0, cap: 128.0, fade: 0.0, rescaled: false },
            &Colours { flag: true, rgb: [[0.0; 3]; 4] },
            true,
            false,
            Globals { scale: 1.0, limit: 0.0, target: 0 },
        )
        .define;
        bad[ALPHA_OUTPUTS + 6] |= 0x8000;
        assert_eq!(PlateCombiner::of(&bad), None, "a bias is not kind3's");
    }

    #[test]
    fn the_scene_at_the_sheet_is_not_faded_in() {
        for (near, far) in [(0.25, 3.0), (0.01171875, 37.0), (0.5, 0.75), (0.1, 128.0)] {
            let c = combiner(near, far);
            let n16 = (near * 65536.0).floor() as u32;
            assert_eq!(c.fade(word(n16)), 0.0, "near {near} far {far}");
            assert_eq!(c.fade(word(n16 - 1)), 0.0, "nearer than the sheet");
            assert_eq!(c.fade(word(n16.saturating_sub(300))), 0.0);
        }
    }

    /// The combiner's fade is the linear ramp up to its bytes: each far
    /// end's mip (the 1 to 7 doublings) and the borrow across bytes.
    #[test]
    fn the_fade_follows_the_retail_ramp() {
        for (near, far) in [(0.25, 3.0), (0.01171875, 37.0), (0.3, 1.5), (0.1, 128.0), (0.6, 7.9), (0.05, 64.5)] {
            let c = combiner(near, far);
            let n16 = (near * 65536.0).floor() as u32;
            let mut last = 0.0;
            for d16 in n16..(n16 + (65536.0 / far) as u32 * 2).min(0xffff) {
                let f = c.fade(word(d16));
                assert!(f >= last - 1e-6, "near {near} far {far} d16 {d16}: {f} < {last}");
                last = f;
                let want = linear(near, far, d16);
                assert!((f - want).abs() <= 0.02, "near {near} far {far} d16 {d16}: {f} vs {want}");
            }
            assert_eq!(last, 1.0, "near {near} far {far}: full past 1 / far");
        }
    }

    /// Below a far end of 1 there is no mip: the low byte's term is 0 and
    /// the ramp moves in steps of the high byte.
    #[test]
    fn a_far_end_under_one_ramps_by_the_high_byte() {
        let c = combiner(0.25, 0.75);
        assert_eq!(c.scale, [1.0, 1.0, 1.0]);
        assert_eq!(c.slope, [192.0 / 255.0, 0.0]);
        let at = |d16: u32| c.fade(word(d16));
        assert_eq!(at(0x4100), at(0x41ff));
        assert!((at(0x4100) - 192.0 / 65025.0).abs() < 1e-6);
    }

    #[test]
    fn the_plate_is_its_fill_times_fade_and_cover() {
        let c = combiner(0.25, 3.0);
        let n16 = 0x4000;
        assert_eq!(c.shade(word(n16), [1.0; 3]), [0.0; 4], "at the sheet: nothing, the alpha test drops it");
        let far = word(n16 + 0x8000);
        assert_eq!(c.fade(far), 1.0);
        assert_eq!(c.shade(far, [0.0; 3]), [0.0; 4]);
        let [r, g, b, a] = c.shade(far, [0.5, 0.0, 0.0]);
        assert!((a - 0.5).abs() < 1e-6);
        assert_eq!([r, g, b], c.fill.map(|f| f * a));
        assert!((c.cover([0.5, 0.5, 0.5]) - 0.875).abs() < 1e-6);
    }

    /// A placed plate's fade in world units: misty rain at extent 12 to 40
    /// on a 1024-unit view starts at 12 and is full by 40.
    #[test]
    fn a_plate_thickens_from_its_near_extent_to_its_far_extent() {
        use frame_scene::effect::WeatherPlate;
        let plate = WeatherPlate {
            element: 0,
            player: 0,
            window: [0, 0, 640, 480],
            bitmaps: [1, 2, 3],
            layer_scale: [1.0; 3],
            scroll: [[0.0; 2]; 3],
            extent: [12.0, 40.0],
            size: [1.0; 3],
            tint: [1.0; 3],
            fill: [1.0; 3],
            scale: 1024.0,
            limit: 0.0,
        };
        let placed = crate::weather_scene::placed(&plate, 0.0625, 1024.0).unwrap();
        assert_eq!(placed.depth, 12.0);
        let at = |depth: f32| placed.combiner.fade((depth / 1024.0 * crate::weather_quad::DEPTH_SCALE).round() as u32);
        assert_eq!(at(11.0), 0.0);
        assert_eq!(at(12.0), 0.0);
        assert!((at(26.0) - 0.5).abs() < 0.02, "{}", at(26.0));
        assert_eq!(at(40.5), 1.0);
        let mut last = 0.0;
        for i in 0..400 {
            let f = at(11.0 + i as f32 * 0.1);
            assert!(f >= last);
            last = f;
        }
    }
}
