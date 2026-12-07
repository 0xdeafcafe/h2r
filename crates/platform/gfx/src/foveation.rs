//! Foveated encoding for the eye stream (docs/extensions/game/vr-head-look.md,
//! "Foveated encoding"): each eye is drawn larger than the picture the
//! encoder takes, and squeezed into it with a separable per-axis warp
//! that keeps the centre one encoded pixel per drawn pixel and compresses
//! the edges. The headset un-warps it as it draws each eye, with the
//! parameters the frame's render record carries.
//!
//! One axis, in coordinates from -1 to 1 across the eye (drawn `x`,
//! encoded `y`), is an odd function `y = F(x)` made of three parts:
//!
//! | `abs(x)` | slope `dy/dx` |
//! |---|---|
//! | 0 to `centre` | `scale` (one encoded pixel per drawn pixel) |
//! | `centre` to `centre + ramp` | falls linearly from `scale` to `scale / edge_ratio` |
//! | `centre + ramp` to 1 | `scale / edge_ratio` |
//!
//! `scale` is drawn pixels over encoded pixels on that axis, `ramp` is
//! whatever makes `F(1) = 1`. The slope is continuous, so the picture has
//! no visible seam; the ramp's square root inverts in closed form.
//! [`Warp`] is the whole frame (two eyes side by side) and the CPU
//! sampler the GPU pass (`nv12.wgsl`) is tested against.

/// The reference foveated scale: drawn pixels per encoded pixel on each
/// axis, the eye targets' growth over the stream's eye. The centre's
/// pixel density grows by the same. The scale a stream draws at is the VR
/// tuning's `stream.render_scale` (`render_extent_at`); this is the value
/// the sizes in the tests and the docs' tables are worked at.
pub const RENDER_SCALE: f32 = 1.4;

/// The GPU's time for a frame at the reference scale in the player's
/// session (`vr.stream.status` timing, p50, the pose's latch to the
/// frame's `gpu_done`: 35 ms minus the 4 ms to latch), over the two eyes'
/// drawn pixels (3600x3750 each at VR Resolution 125, 27 million).
pub const MEASURED_GPU_MS: f32 = 31.0;
/// The drawn pixels, both eyes, in millions, `MEASURED_GPU_MS` was
/// measured at.
pub const MEASURED_MEGAPIXELS: f32 = 27.0;
/// The part of a frame that does not scale with the drawn size (the
/// compose, the NV12 pass and the copy, all at the encoded size), taken
/// as 2 ms until a live run splits it out.
pub const FIXED_GPU_MS: f32 = 2.0;
/// One 72 Hz frame, in milliseconds.
pub const FRAME_72_MS: f32 = 1000.0 / 72.0;

/// The largest drawn-over-encoded scale whose GPU time fits `budget_ms`
/// for a stream eye of `encoded` pixels, from the measured cost per drawn
/// megapixel ([`MEASURED_GPU_MS`], [`FIXED_GPU_MS`]): the GPU time is
/// `FIXED_GPU_MS` plus that cost times both eyes' drawn pixels, which grow
/// with the square of the scale. Clamped to `1..=max`: below 1 the eye
/// would be drawn smaller than it is encoded.
pub fn scale_for_budget(encoded: [u32; 2], budget_ms: f32, max: f32) -> f32 {
    let per_megapixel = (MEASURED_GPU_MS - FIXED_GPU_MS) / MEASURED_MEGAPIXELS;
    let encoded_megapixels = 2.0 * encoded[0] as f32 * encoded[1] as f32 / 1.0e6;
    if encoded_megapixels <= 0.0 {
        return 1.0;
    }
    let drawable = ((budget_ms - FIXED_GPU_MS) / per_megapixel).max(0.0);
    (drawable / encoded_megapixels).sqrt().clamp(1.0, max.max(1.0))
}

/// The GPU's time for a frame drawn at `scale` over a stream eye of
/// `encoded` pixels, by the same model as [`scale_for_budget`].
pub fn gpu_ms_at(encoded: [u32; 2], scale: f32) -> f32 {
    let per_megapixel = (MEASURED_GPU_MS - FIXED_GPU_MS) / MEASURED_MEGAPIXELS;
    let drawn = 2.0 * encoded[0] as f32 * encoded[1] as f32 * scale * scale / 1.0e6;
    FIXED_GPU_MS + per_megapixel * drawn
}
/// The linear centre's half-width, a fraction of the eye's half-span in
/// the drawn picture's (tangent) coordinates: `abs(x) <= CENTRE` keeps
/// every drawn pixel.
pub const CENTRE: f32 = 0.4;
/// Drawn pixels per encoded pixel at the outer edge over the centre's
/// (which is one): the edge keeps a quarter of its drawn pixels.
pub const EDGE_RATIO: f32 = 4.0;

/// The eye targets' size for a stream eye of `encoded` pixels: each side
/// times [`RENDER_SCALE`], rounded to even so the centre's drawn and
/// encoded pixels line up (their difference splits evenly). Zero stays
/// zero.
pub fn render_extent(encoded: [u32; 2]) -> [u32; 2] {
    render_extent_at(encoded, RENDER_SCALE)
}

/// [`render_extent`] at `scale` (the VR tuning's `stream.render_scale`); a
/// scale of 1 or less is the encoded size, which is sent unwarped.
pub fn render_extent_at(encoded: [u32; 2], scale: f32) -> [u32; 2] {
    if !scale.is_finite() || scale <= 1.0 {
        return encoded;
    }
    encoded.map(|v| if v == 0 { 0 } else { (((v as f32 * scale) / 2.0).round() as u32 * 2).max(v) })
}

/// The warp parameters one frame carries (its render record): each axis's
/// drawn-over-encoded scale, and the shared centre and edge ratio.
/// [`Self::NONE`] (any `scale` of 1 or less) is no warp: the picture is the
/// eye as drawn, scaled uniformly if the sizes differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foveation {
    pub scale: [f32; 2],
    pub centre: f32,
    pub edge_ratio: f32,
}

impl Default for Foveation {
    fn default() -> Self {
        Self::NONE
    }
}

impl Foveation {
    pub const NONE: Self = Self { scale: [1.0, 1.0], centre: 1.0, edge_ratio: 1.0 };

    /// The stock warp ([`CENTRE`], [`EDGE_RATIO`]) from an eye drawn at
    /// `render` to one encoded at `encoded` pixels; [`Self::NONE`] when
    /// they are the same size or either is empty.
    pub fn between(render: [u32; 2], encoded: [u32; 2]) -> Self {
        if render == encoded || render.contains(&0) || encoded.contains(&0) {
            return Self::NONE;
        }
        Self {
            scale: [render[0] as f32 / encoded[0] as f32, render[1] as f32 / encoded[1] as f32],
            centre: CENTRE,
            edge_ratio: EDGE_RATIO,
        }
    }

    /// Whether this warps at all (both axes the identity otherwise).
    pub fn is_none(&self) -> bool {
        self.axes() == [Axis::IDENTITY; 2]
    }

    /// The x and y axes. A scale of 1 or less, or parameters that cannot
    /// close the curve, are the identity on that axis.
    pub fn axes(&self) -> [Axis; 2] {
        self.scale.map(|s| Axis::new(s, self.centre, self.edge_ratio).unwrap_or(Axis::IDENTITY))
    }
}

/// One axis's curve (module docs): the centre's slope `scale`, the edge's
/// slope `edge`, the linear centre's half-width `centre` and the ramp's
/// width `ramp`, all in the -1..1 coordinates. [`Self::IDENTITY`] is
/// `y = x`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub scale: f32,
    pub centre: f32,
    pub edge: f32,
    pub ramp: f32,
}

impl Axis {
    pub const IDENTITY: Self = Self { scale: 1.0, centre: 1.0, edge: 1.0, ramp: 0.0 };

    /// The curve for `scale` (drawn over encoded pixels), `centre` and
    /// `edge_ratio`; [`Self::IDENTITY`] for a scale of 1 or less, `None`
    /// when the parameters cannot close the curve at `F(1) = 1` (a centre
    /// too wide for the scale, or an edge ratio that leaves too many or
    /// too few pixels).
    pub fn new(scale: f32, centre: f32, edge_ratio: f32) -> Option<Self> {
        if !scale.is_finite() || !centre.is_finite() || !edge_ratio.is_finite() {
            return None;
        }
        if scale <= 1.0 {
            return Some(Self::IDENTITY);
        }
        if centre <= 0.0 || centre >= 1.0 || scale * centre >= 1.0 || edge_ratio <= 1.0 {
            return None;
        }
        let edge = scale / edge_ratio;
        // F(1) = scale*centre + ramp*(scale+edge)/2 + (1-centre-ramp)*edge = 1
        let ramp = 2.0 * (1.0 - scale * centre - (1.0 - centre) * edge) / (scale - edge);
        if !(0.0..=1.0 - centre).contains(&ramp) {
            return None;
        }
        Some(Self { scale, centre, edge, ramp })
    }

    /// `F(centre)` and `F(centre + ramp)`, the knots in encoded coordinates.
    fn knots(&self) -> (f32, f32) {
        let y0 = self.scale * self.centre;
        (y0, y0 + self.ramp * (self.scale + self.edge) * 0.5)
    }

    /// The slope `dy/dx` at drawn coordinate `x`.
    pub fn slope(&self, x: f32) -> f32 {
        let ax = x.abs();
        if ax <= self.centre {
            self.scale
        } else if ax <= self.centre + self.ramp {
            self.scale - (self.scale - self.edge) * (ax - self.centre) / self.ramp
        } else {
            self.edge
        }
    }

    /// Drawn to encoded: `y = F(x)` (what the headset samples at a drawn
    /// coordinate).
    pub fn forward(&self, x: f32) -> f32 {
        let ax = x.abs();
        let (y0, y1) = self.knots();
        let y = if ax <= self.centre {
            self.scale * ax
        } else if ax <= self.centre + self.ramp {
            let d = ax - self.centre;
            let k = (self.scale - self.edge) / self.ramp;
            y0 + self.scale * d - 0.5 * k * d * d
        } else {
            y1 + self.edge * (ax - self.centre - self.ramp)
        };
        y.copysign(x)
    }

    /// Encoded to drawn: `x = F⁻¹(y)` (what the encode samples for an
    /// encoded pixel). Mirrors `nv12.wgsl`'s `inverse`, operation for
    /// operation.
    pub fn inverse(&self, y: f32) -> f32 {
        let ay = y.abs();
        let (y0, y1) = self.knots();
        let x = if ay <= y0 {
            ay / self.scale
        } else if ay <= y1 {
            let k = (self.scale - self.edge) / self.ramp;
            let dy = ay - y0;
            // The ramp's quadratic, in the form that keeps precision as
            // k shrinks.
            self.centre + 2.0 * dy / (self.scale + (self.scale * self.scale - 2.0 * k * dy).max(0.0).sqrt())
        } else {
            self.centre + self.ramp + (ay - y1) / self.edge
        };
        x.copysign(y)
    }

    /// The drawn picture's continuous texel position (texel `i` covers
    /// `i..i+1`, its centre at `i + 0.5`, minus the half so `i` is the
    /// centre) that encoded texel `o` of `encoded` samples, on an axis
    /// drawn `render` texels long.
    pub fn source(&self, o: u32, encoded: u32, render: u32) -> f32 {
        let y = 2.0 * (o as f32 + 0.5) / encoded as f32 - 1.0;
        (self.inverse(y) + 1.0) * 0.5 * render as f32 - 0.5
    }
}

/// The two-eye frame's warp: each eye drawn at `render` pixels, side by
/// side (`2 * render.0` wide), into an encoded frame of two `encoded`
/// eyes side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Warp {
    pub render: (u32, u32),
    pub encoded: (u32, u32),
    pub foveation: Foveation,
}

impl Warp {
    /// No warp: a side-by-side frame of `size` pixels read as it is (its
    /// height cropped to even).
    pub fn none(size: (u32, u32)) -> Self {
        let eye = (size.0 / 2, size.1 & !1);
        Self { render: eye, encoded: eye, foveation: Foveation::NONE }
    }

    /// The stock warp ([`Foveation::between`]) from eyes drawn at `render`
    /// to eyes of `encoded`.
    pub fn new(render: (u32, u32), encoded: (u32, u32)) -> Self {
        Self { render, encoded, foveation: Foveation::between([render.0, render.1], [encoded.0, encoded.1]) }
    }

    /// The encoded frame, both eyes.
    pub fn out_size(&self) -> (u32, u32) {
        (2 * self.encoded.0, self.encoded.1)
    }

    /// The drawn frame, both eyes.
    pub fn src_size(&self) -> (u32, u32) {
        (2 * self.render.0, self.render.1)
    }

    /// Encoded pixel `(ox, oy)`'s source: the drawn frame's left edge of
    /// its eye, and the continuous texel position within that eye,
    /// clamped to the eye (no bleed across the middle).
    pub fn source(&self, ox: u32, oy: u32) -> (u32, f32, f32) {
        let [ax, ay] = self.foveation.axes();
        let eye = ox / self.encoded.0;
        let lx = ox - eye * self.encoded.0;
        let fx = ax.source(lx, self.encoded.0, self.render.0).clamp(0.0, (self.render.0 - 1) as f32);
        let fy = ay.source(oy, self.encoded.1, self.render.1).clamp(0.0, (self.render.1 - 1) as f32);
        (eye * self.render.0, fx, fy)
    }

    /// Encoded pixel `(ox, oy)` sampled bilinearly from `rgba` (the drawn
    /// frame, tightly packed rows of [`Self::src_size`]), 0..1 per
    /// channel. Mirrors `nv12.wgsl`'s `fetch`.
    pub fn sample(&self, rgba: &[u8], ox: u32, oy: u32) -> [f32; 3] {
        let (base, fx, fy) = self.source(ox, oy);
        let stride = self.src_size().0 as usize;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (wx, wy) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as u32, y0 as u32);
        let x1 = (x0 + 1).min(self.render.0 - 1);
        let y1 = (y0 + 1).min(self.render.1 - 1);
        let px = |x: u32, y: u32| {
            let at = (y as usize * stride + (base + x) as usize) * 4;
            [rgba[at] as f32 / 255.0, rgba[at + 1] as f32 / 255.0, rgba[at + 2] as f32 / 255.0]
        };
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| std::array::from_fn(|c| a[c] * (1.0 - t) + b[c] * t);
        mix(mix(px(x0, y0), px(x1, y0), wx), mix(px(x0, y1), px(x1, y1), wx), wy)
    }

    /// The GPU pass's uniform (`nv12.wgsl`'s `Params`): the encoded frame,
    /// the encoded eye, the drawn eye (u32 each, two padding words), then
    /// each axis as `scale, centre, edge, ramp` (f32).
    pub fn uniform(&self) -> [u8; 64] {
        let (w, h) = self.out_size();
        let words: [u32; 8] = [w, h, self.encoded.0, self.encoded.1, self.render.0, self.render.1, 0, 0];
        let [ax, ay] = self.foveation.axes();
        let mut out = [0u8; 64];
        for (i, v) in words.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in [ax.scale, ax.centre, ax.edge, ax.ramp, ay.scale, ay.centre, ay.edge, ay.ramp].iter().enumerate() {
            out[32 + i * 4..36 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Quest 3 stream eye under the cap, and the stock warp's axes.
    const ENCODED: [u32; 2] = [2064, 2142];

    fn stock() -> (Foveation, [u32; 2]) {
        let render = render_extent(ENCODED);
        (Foveation::between(render, ENCODED), render)
    }

    /// The eye the player's session encodes at VR Resolution 125 and 100.
    const AT_125: [u32; 2] = [2580, 2688];
    const AT_100: [u32; 2] = [2064, 2142];

    #[test]
    fn a_scale_of_one_draws_the_encoded_size_and_sends_it_unwarped() {
        assert_eq!(render_extent_at(AT_125, 1.0), AT_125);
        assert_eq!(render_extent_at([2063, 2141], 1.0), [2063, 2141], "odd sizes stay");
        assert_eq!(render_extent_at(AT_125, 0.5), AT_125);
        assert_eq!(render_extent_at(AT_125, f32::NAN), AT_125);
        assert_eq!(render_extent_at(AT_125, RENDER_SCALE), render_extent(AT_125));
        assert_eq!(render_extent_at(AT_125, RENDER_SCALE), [3612, 3764]);
        assert!(Foveation::between(AT_125, AT_125).is_none());
        assert_eq!(render_extent_at([0, 2142], 1.4), [0, 2998]);
    }

    #[test]
    fn the_cost_model_gives_the_measured_frame_at_the_measured_size() {
        let at_1_4 = gpu_ms_at(AT_125, RENDER_SCALE);
        assert!((at_1_4 - MEASURED_GPU_MS).abs() < 1.0, "{at_1_4} ms against the session's 31");
        assert!(gpu_ms_at(AT_125, 1.0) < at_1_4 / 1.8);
    }

    #[test]
    fn the_budget_picks_the_largest_scale_that_fits() {
        // 72 Hz at VR Resolution 125: even the encoded size is over, so the
        // pick is the floor, 1.
        let fits = scale_for_budget(AT_125, FRAME_72_MS, 2.0);
        assert_eq!(fits, 1.0);
        assert!(gpu_ms_at(AT_125, 1.0) > FRAME_72_MS, "and it still misses by {} ms", gpu_ms_at(AT_125, 1.0) - FRAME_72_MS);
        // At VR Resolution 100 there is room for a little foveation, and
        // what is picked fits.
        let s = scale_for_budget(AT_100, FRAME_72_MS, 2.0);
        assert!(s > 1.05 && s < 1.2, "{s}");
        assert!(gpu_ms_at(AT_100, s) <= FRAME_72_MS + 0.01);
        assert!(gpu_ms_at(AT_100, s + 0.02) > FRAME_72_MS);
        // A looser budget allows more, up to the cap; none is a floor.
        assert_eq!(scale_for_budget(AT_100, 1000.0, 2.0), 2.0);
        assert_eq!(scale_for_budget(AT_100, 0.0, 2.0), 1.0);
        assert_eq!(scale_for_budget([0, 0], FRAME_72_MS, 2.0), 1.0);
    }

    #[test]
    fn the_shipped_tuning_default_and_largest_scale_close_the_stock_warp() {
        let d = vr_tuning::Stream::default().render_scale;
        assert!(Axis::new(d, CENTRE, EDGE_RATIO).is_some_and(|a| a.ramp > 0.0));
        assert!(Axis::new(vr_tuning::Stream::MAX_RENDER_SCALE, CENTRE, EDGE_RATIO).is_some());
        assert!(Axis::new(2.2, CENTRE, EDGE_RATIO).is_none());
    }

    #[test]
    fn the_stock_warp_is_valid_and_the_centre_gains_the_render_scale() {
        let (fov, render) = stock();
        assert_eq!(render, [2890, 2998]);
        assert!(render.iter().all(|v| v % 2 == 0));
        assert!(!fov.is_none());
        for (axis, (r, e)) in fov.axes().iter().zip(render.iter().zip(ENCODED)) {
            assert!(Axis::new(axis.scale, CENTRE, EDGE_RATIO).is_some());
            assert!(axis.ramp > 0.0 && axis.ramp <= 1.0 - CENTRE, "{axis:?}");
            // Centre density over today's (the encoded eye drawn 1:1): the scale.
            assert!(axis.scale >= 1.4 - 1e-3, "{axis:?}");
            assert_eq!(axis.scale, *r as f32 / e as f32);
        }
    }

    #[test]
    fn forward_and_inverse_round_trip_within_half_a_pixel() {
        let (fov, render) = stock();
        for (axis, (r, e)) in fov.axes().iter().zip(render.iter().zip(ENCODED)) {
            // Every drawn texel centre and every encoded texel centre.
            for i in 0..*r {
                let x = 2.0 * (i as f32 + 0.5) / *r as f32 - 1.0;
                let err = (axis.inverse(axis.forward(x)) - x).abs() * *r as f32 / 2.0;
                assert!(err < 0.5, "drawn {i}: {err} px");
            }
            for o in 0..e {
                let y = 2.0 * (o as f32 + 0.5) / e as f32 - 1.0;
                let err = (axis.forward(axis.inverse(y)) - y).abs() * e as f32 / 2.0;
                assert!(err < 0.5, "encoded {o}: {err} px");
            }
            assert!((axis.forward(1.0) - 1.0).abs() < 1e-5 && (axis.forward(-1.0) + 1.0).abs() < 1e-5);
            assert_eq!(axis.forward(0.0), 0.0);
        }
    }

    #[test]
    fn the_curve_is_monotonic_and_continuous_with_a_continuous_slope() {
        let (fov, _) = stock();
        for axis in fov.axes() {
            let n = 20_000;
            let dx = 2.0 / n as f32;
            let mut last = axis.forward(-1.0);
            for i in 1..=n {
                let x = -1.0 + i as f32 * dx;
                let y = axis.forward(x);
                assert!(y > last, "not increasing at {x}");
                // No jump: a step is the slope's worth, within rounding.
                assert!(y - last <= axis.scale * dx * 1.01 + 1e-6, "jump at {x}");
                last = y;
            }
            for knot in [axis.centre, axis.centre + axis.ramp] {
                let (a, b) = (axis.slope(knot - 1e-4), axis.slope(knot + 1e-4));
                assert!((a - b).abs() < 1e-2, "slope steps at {knot}: {a} {b}");
            }
            // The inverse is monotonic too.
            let mut last = axis.inverse(-1.0);
            for i in 1..=n {
                let x = axis.inverse(-1.0 + i as f32 * dx);
                assert!(x > last);
                last = x;
            }
        }
    }

    #[test]
    fn the_centre_is_one_to_one_with_the_drawn_eye() {
        let (fov, render) = stock();
        let warp = Warp { render: (render[0], render[1]), encoded: (ENCODED[0], ENCODED[1]), foveation: fov };
        let [ax, _] = fov.axes();
        let offset = (render[0] - ENCODED[0]) / 2;
        // Encoded texels whose centres fall in the linear centre.
        let half = (ax.scale * ax.centre * ENCODED[0] as f32 / 2.0) as u32 - 1;
        let mid = ENCODED[0] / 2;
        for o in mid - half..mid + half {
            let (_, fx, _) = warp.source(o, ENCODED[1] / 2);
            assert!((fx - (o + offset) as f32).abs() < 2e-3, "encoded {o} samples {fx}");
        }
        // Past the centre the drawn texels per encoded one grow to the edge ratio.
        let (_, a, _) = warp.source(ENCODED[0] - 2, 0);
        let (_, b, _) = warp.source(ENCODED[0] - 1, 0);
        assert!(((b - a) - EDGE_RATIO).abs() < 0.05, "edge step {}", b - a);
    }

    #[test]
    fn bad_parameters_are_the_identity() {
        assert_eq!(Axis::new(1.0, 0.4, 4.0), Some(Axis::IDENTITY));
        assert_eq!(Axis::new(1.4, 0.8, 4.0), None, "centre wider than the picture");
        assert_eq!(Axis::new(1.4, 0.4, 1.2), None, "too gentle an edge to close");
        assert_eq!(Axis::new(f32::NAN, 0.4, 4.0), None);
        let bad = Foveation { scale: [1.4, 1.4], centre: 0.9, edge_ratio: 4.0 };
        assert!(bad.is_none());
        assert!(Foveation::NONE.is_none());
        assert_eq!(Foveation::between([100, 100], [100, 100]), Foveation::NONE);
        for v in [-1.0f32, -0.3, 0.0, 0.7, 1.0] {
            assert_eq!(Axis::IDENTITY.forward(v), v);
            assert_eq!(Axis::IDENTITY.inverse(v), v);
        }
        assert_eq!(render_extent([0, 0]), [0, 0]);
    }

    #[test]
    fn no_warp_samples_each_texel_where_it_is() {
        let size = (8u32, 4u32);
        let rgba: Vec<u8> = (0..size.0 * size.1).flat_map(|i| [i as u8 * 7, 3, 9, 255]).collect();
        let warp = Warp::none(size);
        assert_eq!(warp.out_size(), size);
        for y in 0..size.1 {
            for x in 0..size.0 {
                let got = warp.sample(&rgba, x, y);
                let at = ((y * size.0 + x) * 4) as usize;
                assert!((got[0] * 255.0 - rgba[at] as f32).abs() < 0.01, "({x},{y})");
            }
        }
    }
}
