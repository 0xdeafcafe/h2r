//! Glyph coverage resampled to the display's density
//! (docs/graphics/high-resolution.md, "Text"). The game's fonts are
//! bitmap glyphs rasterised once at their face size with 4-bit alpha;
//! drawn at a window several times the guest's 480p they magnify soft
//! (bilinear) or stair-stepped (point). A glyph page filled at the
//! display's scale draws each texel near 1:1 instead, and the upscale is
//! computed once per glyph from the coverage the font already carries —
//! no glyph data is stored or shipped.
//!
//! The upscale reads the coverage as alpha, which across an edge rises
//! about linearly with the distance to it (the premise of the translated
//! glyph filter, `shaders::psh::GLYPH_WGSL`, which runs per fragment; this
//! runs once per glyph on the CPU):
//!
//! - `a`, a Catmull-Rom surface through the 4x4 texels around the sample:
//!   it passes through every texel, so a one-texel stem keeps its alpha
//!   on its centre line, and it smooths the 4-bit steps of the coverage
//!   instead of following them;
//! - `m`, the same spline through each texel's brightest neighbour (3x3):
//!   the full alpha of the stroke the sample is near, 1 for solid text,
//!   lower for a stroke that never covered a whole texel;
//! - the edge is put back where `a` crosses [`EDGE`] of `m`, with a ramp
//!   one output texel wide (`k` = the scale), drawn at alpha `m`. Faint
//!   strokes keep their alpha instead of vanishing under a fixed
//!   threshold.
//!
//! The edge is where the stroke reads half as bright on a display, not
//! where the alpha is half ([`EDGE`]). A 480p frame reaches the eye
//! spread (a tube's spot, a scaler's filter) and blended in gamma space,
//! where a light texel at alpha `a` over a dark ground gives `a^2.2` of
//! its light: a two-texel stem reads about 1.6 wide and a soft edge texel
//! adds little. A hard edge on the half-alpha contour turns every lit
//! texel into a full block instead, and the text comes out a weight
//! heavier than the game's, with its shadow as heavy again beside it.
//!
//! Past the glyph's bitmap there is nothing: a stroke that runs to the
//! bitmap's edge gets the same edge as one inside it, so a glyph's weight
//! does not depend on how tightly its bitmap is cut.

/// Where the rebuilt edge sits, as a fraction of the local stroke's
/// alpha: between half the alpha (a weight too heavy) and
/// `0.5^(1 / 2.2)` = 0.73, half the stroke's light under the display's
/// gamma (a weight too thin beside the game on screen). A hard edge
/// between flat texels moves about a tenth of a source texel into the
/// stroke.
pub const EDGE: f32 = 0.62;

/// One glyph's coverage (`width * height` bytes, 0 to 255, row-major) at
/// a whole `scale` times its size: `width * scale` by `height * scale`
/// bytes. `scale` 0 or 1 (or an empty glyph) returns the input unchanged:
/// the reconstruction only pays where the glyph is magnified.
pub fn upsample(alpha: &[u8], width: u16, height: u16, scale: u32) -> Vec<u8> {
    if scale <= 1 {
        return alpha.to_vec();
    }
    let (ow, oh) = (u32::from(width) * scale, u32::from(height) * scale);
    resample(alpha, width, height, ow as usize, oh as usize)
}

/// The size in texels a glyph `width` by `height` takes at the display's
/// fractional `scale` (device pixels per glyph texel): each side rounded
/// to whole device pixels, so a glyph drawn with its origin on a whole
/// pixel covers whole pixels and maps texel to pixel 1:1. At least one
/// texel a side for a glyph with any.
pub fn scaled_size(width: u16, height: u16, scale: f32) -> (u16, u16) {
    let side = |v: u16| {
        if v == 0 {
            0
        } else {
            ((f32::from(v) * scale.max(1.0)).round().max(1.0)).min(f32::from(u16::MAX)) as u16
        }
    };
    (side(width), side(height))
}

/// [`upsample`] at the display's exact fractional `scale`: the output is
/// [`scaled_size`] texels, one per device pixel when the glyph is drawn at
/// that scale. The same reconstruction, with the edge ramp one output
/// texel wide at the mean of the two axes' scales.
pub fn upsample_to_scale(alpha: &[u8], width: u16, height: u16, scale: f32) -> Vec<u8> {
    let (ow, oh) = scaled_size(width, height, scale);
    resample(alpha, width, height, usize::from(ow), usize::from(oh))
}

/// The coverage at `ow` by `oh` texels, whatever the ratio to the source.
fn resample(alpha: &[u8], width: u16, height: u16, ow: usize, oh: usize) -> Vec<u8> {
    let (w, h) = (usize::from(width), usize::from(height));
    if w == 0 || h == 0 || alpha.len() != w * h || (ow == w && oh == h) {
        return alpha.to_vec();
    }
    if ow == 0 || oh == 0 {
        return Vec::new();
    }
    let (sx, sy) = (ow as f32 / w as f32, oh as f32 / h as f32);
    let s = (sx + sy) * 0.5;
    let (w1, h1) = (w as isize, h as isize);
    let at = |x: isize, y: isize| -> f32 {
        if x < 0 || y < 0 || x >= w1 || y >= h1 {
            return 0.0;
        }
        alpha[y as usize * w + x as usize] as f32 / 255.0
    };
    let mut out = vec![0u8; ow * oh];
    for oy in 0..oh {
        // The output texel's centre in source texel space; the spline
        // runs through the source texels' centres (offset by half a texel).
        let py = (oy as f32 + 0.5) / sy - 0.5;
        let base_y = py.floor();
        let fy = py - base_y;
        let wy = catmull_rom(fy);
        for ox in 0..ow {
            let px = (ox as f32 + 0.5) / sx - 0.5;
            let base_x = px.floor();
            let fx = px - base_x;
            let wx = catmull_rom(fx);
            let (bx, by) = (base_x as isize, base_y as isize);
            let mut t = [0.0f32; 36];
            for y in 0..6 {
                for x in 0..6 {
                    t[y * 6 + x] = at(bx + x as isize - 2, by + y as isize - 2);
                }
            }
            let mut a = 0.0;
            let mut m = 0.0;
            for y in 0..4 {
                for x in 0..4 {
                    let weight = wx[x] * wy[y];
                    let i = (y + 1) * 6 + x + 1;
                    a += weight * t[i];
                    let top = t[i - 7].max(t[i - 6]).max(t[i - 5]);
                    let mid = t[i - 1].max(t[i]).max(t[i + 1]);
                    let bottom = t[i + 5].max(t[i + 6]).max(t[i + 7]);
                    m += weight * top.max(mid).max(bottom);
                }
            }
            let m = m.clamp(0.0, 1.0);
            let n = (a / m.max(1e-4)).clamp(0.0, 1.0);
            let alpha_out = m * (((n - EDGE) * s + 0.5).clamp(0.0, 1.0));
            out[oy * ow + ox] = (alpha_out * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// The Catmull-Rom spline's four weights at `t` in 0..1: a cubic through
/// the texel centres, so a stroke one texel wide keeps its full alpha at
/// its centre (a B-spline would smooth it to two thirds) and a straight
/// edge between two flat texels crosses half on the boundary.
fn catmull_rom(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        (-t3 + 2.0 * t2 - t) / 2.0,
        (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
        (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
        (t3 - t2) / 2.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `row` as every row of a glyph `height` tall, upsampled: the output
    /// row through the glyph's middle, clear of its top and bottom edges.
    fn band(row: &[u8], height: u16, scale: u32) -> Vec<u8> {
        let alpha: Vec<u8> = (0..height).flat_map(|_| row.iter().copied()).collect();
        let out = upsample(&alpha, row.len() as u16, height, scale);
        let wide = row.len() * scale as usize;
        assert_eq!(out.len(), wide * usize::from(height) * scale as usize);
        let middle = usize::from(height) * scale as usize / 2;
        out[middle * wide..(middle + 1) * wide].to_vec()
    }

    /// Where `row` first rises through half, in output texels from its
    /// left edge (texel `i` spans `i` to `i + 1`).
    fn rise(row: &[u8]) -> f32 {
        let at = (0..row.len() - 1).find(|&i| row[i] < 128 && row[i + 1] >= 128).expect("the row rises through half");
        let (a, b) = (f32::from(row[at]), f32::from(row[at + 1]));
        at as f32 + 0.5 + (127.5 - a) / (b - a)
    }

    /// The drawn width of `row`, in source texels: its coverage summed.
    fn width(row: &[u8], scale: u32) -> f32 {
        row.iter().map(|v| f32::from(*v)).sum::<f32>() / 255.0 / scale as f32
    }

    #[test]
    fn scale_zero_and_one_return_the_input() {
        let alpha = [0, 128, 255, 64];
        assert_eq!(upsample(&alpha, 2, 2, 0), alpha);
        assert_eq!(upsample(&alpha, 2, 2, 1), alpha);
        assert!(upsample(&[], 0, 5, 4).is_empty());
        assert_eq!(upsample(&[1, 2, 3], 2, 2, 2), [1, 2, 3], "the wrong length changes nothing");
    }

    /// A straight edge sits on the half-brightness contour: 0.19 of a
    /// source texel inside the stroke's own texel boundary, to half an
    /// output texel, at every scale, and its ramp is about one output
    /// texel wide.
    #[test]
    fn an_edge_sits_a_tenth_of_a_texel_inside_its_boundary() {
        for scale in [2, 3, 4, 8] {
            let out = band(&[0, 0, 255, 255, 255, 255], 6, scale);
            // The texel boundary is between source texels 1 and 2.
            let edge = (2.0 + 0.1) * scale as f32;
            let mid = rise(&out);
            assert!((mid - edge).abs() <= 0.5, "scale {scale}: edge at {mid}, want {edge}");
            // The row's far end is the bitmap's edge, an edge of its own:
            // read the near four texels.
            let side = scale as usize;
            let ramp = out[..4 * side].iter().filter(|v| **v != 0 && **v != 255).count();
            assert!(ramp <= 2, "scale {scale}: a ramp {ramp} texels wide: {out:?}");
            assert!(out[..side].iter().all(|v| *v == 0), "clear before the edge");
            assert!(out[3 * side..5 * side].iter().all(|v| *v == 255), "solid past it");
        }
    }

    /// A stem is drawn at the weight it shows on a display, not as its
    /// texels' full blocks: two texels come out about 1.8 wide, one a
    /// little under a texel, and the one-texel stem is still solid on its centre
    /// line where a sample lands there.
    #[test]
    fn a_stem_is_drawn_at_its_displayed_weight() {
        for scale in [2, 4, 8] {
            let two = width(&band(&[0, 255, 255, 0], 6, scale), scale);
            assert!((1.65..=1.95).contains(&two), "scale {scale}: two texels drawn {two} wide");
            let one = band(&[0, 255, 0], 6, scale);
            let wide = width(&one, scale);
            assert!((0.75..=1.0).contains(&wide), "scale {scale}: one texel drawn {wide} wide");
            if scale > 2 {
                assert_eq!(one.iter().max(), Some(&255), "scale {scale}: the stem's centre is solid");
            }
        }
    }

    /// A stroke that never covered a whole texel keeps its alpha: the
    /// upsampled maximum stays the stroke's own, not a fraction of it.
    #[test]
    fn a_faint_stroke_keeps_its_alpha() {
        for scale in [4, 8] {
            let out = band(&[0, 128, 0], 5, scale);
            let peak = *out.iter().max().unwrap();
            assert!((120..=136).contains(&peak), "scale {scale}: peak {peak}, want about 128");
        }
    }

    /// A glyph's ink stays near the bitmap's: a ring on 8x8 (the shape the
    /// glyph filter is measured with) loses its outline's fifth of a texel
    /// and no more.
    #[test]
    fn a_glyph_keeps_its_ink_but_for_the_edge() {
        let mut alpha = vec![0u8; 64];
        for y in 0..8usize {
            for x in 0..8usize {
                let d = ((x as f32 - 3.5).hypot(y as f32 - 3.5) - 2.5).abs();
                alpha[y * 8 + x] = ((3.0 - d).clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
        let before: f64 = alpha.iter().map(|v| f64::from(*v)).sum();
        for scale in [2, 4] {
            let out = upsample(&alpha, 8, 8, scale);
            assert_eq!(out.len(), 64 * scale as usize * scale as usize);
            let after = out.iter().map(|v| f64::from(*v)).sum::<f64>() / f64::from(scale * scale);
            assert!(
                after < before && after > before * 0.8,
                "scale {scale}: {before} became {after}"
            );
        }
    }

    /// Two parallel strokes a texel apart stay two strokes: the valley
    /// between them does not fill in.
    #[test]
    fn neighbouring_strokes_do_not_merge() {
        let out = band(&[255, 0, 0, 0, 255], 6, 4);
        // The strokes sit on source texels 0 and 4: the valley's output
        // texels 4 to 16 are past both.
        assert!(out[4..16].iter().all(|v| *v == 0), "valley {:?} filled in", &out[4..16]);
        assert_eq!((out[1], out[18]), (255, 255), "both strokes drawn");
    }

    /// A stroke on the bitmap's edge gets the edge a stroke inside it
    /// gets: the bitmap's cut does not thicken it.
    #[test]
    fn a_stroke_on_the_bitmaps_edge_is_drawn_like_one_inside() {
        for scale in [2, 4] {
            let inside = width(&band(&[0, 255, 255, 0], 6, scale), scale);
            let cut = width(&band(&[255, 255], 6, scale), scale);
            assert!((inside - cut).abs() < 0.01, "scale {scale}: {inside} inside, {cut} on the edge");
        }
    }

    /// The upsampled glyph is the same on both axes: a glyph and its
    /// transpose upsample to each other's transpose.
    #[test]
    fn rows_and_columns_agree() {
        let scale = 4usize;
        let glyph = [0, 0, 255, 255, 0, 128, 255, 255, 0, 0, 0, 255, 255, 0, 0, 0];
        let turned: Vec<u8> = (0..16).map(|at| glyph[at % 4 * 4 + at / 4]).collect();
        let (a, b) = (upsample(&glyph, 4, 4, scale as u32), upsample(&turned, 4, 4, scale as u32));
        let side = 4 * scale;
        assert_eq!((a.len(), b.len()), (side * side, side * side));
        for y in 0..side {
            for x in 0..side {
                assert!(a[y * side + x].abs_diff(b[x * side + y]) <= 1, "at {x},{y}");
            }
        }
        assert!(a.iter().any(|v| *v == 255) && a.iter().any(|v| *v == 0));
    }

    /// At the display's own fractional scale each texel of a glyph maps to
    /// one device pixel: the output is `round(side * scale)` texels, and a
    /// stem two texels wide, columns 2 to 4 of 8, sits where those columns
    /// land on the device grid (its half-coverage edges within the edge
    /// offset and a pixel of `2 * scale` and `4 * scale`, its centroid on
    /// `3 * scale`), at scales 1, 2, 4.5 and 6.
    #[test]
    fn coverage_maps_one_to_one_at_fractional_scales() {
        for scale in [1.0f32, 2.0, 4.5, 6.0] {
            let mut alpha = vec![0u8; 8 * 8];
            for y in 0..8 {
                for x in 2..4 {
                    alpha[y * 8 + x] = 255;
                }
            }
            let (ow, oh) = scaled_size(8, 8, scale);
            assert_eq!((usize::from(ow), usize::from(oh)), ((8.0 * scale).round() as usize, (8.0 * scale).round() as usize));
            let out = upsample_to_scale(&alpha, 8, 8, scale);
            assert_eq!(out.len(), usize::from(ow) * usize::from(oh), "one byte per device pixel at {scale}");
            let (ow, oh) = (usize::from(ow), usize::from(oh));
            let row = &out[(oh / 2) * ow..(oh / 2 + 1) * ow];
            let mass: f32 = row.iter().map(|&v| f32::from(v) / 255.0).sum();
            let centroid = row.iter().enumerate().map(|(i, &v)| (i as f32 + 0.5) * f32::from(v) / 255.0).sum::<f32>() / mass;
            assert!((centroid - 3.0 * scale).abs() < 0.5, "centroid {centroid} at scale {scale}");
            let slack = 0.25 * scale + 1.0;
            let first = row.iter().position(|&v| v >= 128).unwrap() as f32;
            let last = row.iter().rposition(|&v| v >= 128).unwrap() as f32 + 1.0;
            assert!((first - 2.0 * scale).abs() <= slack, "left edge {first} at scale {scale}");
            assert!((last - 4.0 * scale).abs() <= slack, "right edge {last} at scale {scale}");
            // Nothing leaks outside the stem's own columns, give or take one pixel.
            assert!(row[..(2.0 * scale - 1.0).max(0.0) as usize].iter().all(|&v| v == 0), "clear left of the stem at {scale}");
            assert!(row[(4.0 * scale + 1.0).ceil() as usize..].iter().all(|&v| v == 0), "clear right of the stem at {scale}");
        }
    }

    /// The whole-scale and fractional paths agree where the scale is whole.
    #[test]
    fn a_whole_fractional_scale_is_the_whole_upsample() {
        let alpha: Vec<u8> = (0..16).map(|i| (i * 17) as u8).collect();
        for scale in [2u32, 6] {
            assert_eq!(upsample_to_scale(&alpha, 4, 4, scale as f32), upsample(&alpha, 4, 4, scale));
        }
    }
}
