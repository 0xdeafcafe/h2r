//! The 3D sky's ring as a band all the way round the arch
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3c. The ring's
//! band"). The painted ring part covers only an arc of the arch and ends in
//! a fade; the level's ring is a whole band, so the part's art is carried on
//! from its own solid run, never filled by mirroring:
//!
//! | Step | What | Where |
//! |---|---|---|
//! | Coordinates | A point of the band is `(phi, z)`: `phi` the angle about the ring's axis from the eye (0 at the eye, pi overhead, 2 pi back at the eye; the arch is `0 < phi < 2 pi`, `u = phi R` its arc length), `z` across, along the axis. A ray at in-plane elevation `e` meets the band at `phi = 2 e` | [`point`], [`coords`] |
//! | Unroll | The part's triangles, in draw order, are rasterised once at load into a strip: uniform `u` and `z` (the same km a texel everywhere), as the retail sky draws them, so the strip is the art with no stretch | [`unroll`] |
//! | Solid run | The longest run of columns whose band is at least [`SOLID`] covered | [`solid_run`] |
//! | Tile | The solid run cut to a period with a [`OVERLAP`] cross-faded overlap whose tail is luminance matched column by column to the head, and the step left at the wrap taken out by a gain along the tile, so it wraps with no seam | [`tile_of`] |
//! | Two offsets | The shader lays the tile at two offsets and mixes them by a large slow mask, so its period does not read (`sky_draw.wgsl` `ring_art`) | [`slow_mask`] |
//! | Join | Under the whole painted span, the solid run and the translucent fades at its ends, the band is the strip itself, so the triangles lie over identical art and nothing doubles under a fade; the strip hands over to the tile across [`HANDOFF`] of the solid run's length beyond each end, where the triangles' alpha has gone, its columns past the art holding the end column's colour ([`fill_columns`]) so there is no luminance step | [`table_of`] |
//! | Width | The band's half-width across is the law `atan(w / 4 sin e)` seen from the eye (a constant `w` over the radius) everywhere, blended over [`BLEND_ARC_DEGREES`] of arc into the width the art measures inside its solid run, held past it so no taper pinches it | [`ratio_at`], [`half_angle`] |
//!
//! The retail triangles still draw exactly over the band
//! (`sky_paint`, `sky_draw.wgsl` `ring_layer`), their alpha the blend weight.

use crate::sky_bodies::Placed;

/// Table bins round the arch, `phi` in `0..2 pi`: half a degree.
pub const BINS: usize = 720;
/// The strip and tile hold `v` over this many half-widths either side of
/// the band's middle: the art's soft edge is held.
pub const ACROSS: f32 = 1.5;
/// Rows of the strip and the tile.
pub const ROWS: usize = 192;
/// Most columns of the strip.
pub const MAX_COLUMNS: usize = 8192;
/// A column is solid at this much coverage of the band.
pub const SOLID: f32 = 0.95;
/// The tile's cross-faded overlap, of its period.
pub const OVERLAP: f32 = 0.25;
/// The law blends into the measured width over this much arc, degrees.
pub const BLEND_ARC_DEGREES: f32 = 10.0;
/// The strip hands over to the tile across this share of the solid run,
/// beyond each end of the painted span (never under the translucent fade
/// where the triangles still lie over the band).
pub const HANDOFF: f32 = 0.15;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { v }
}

/// The in-plane directions of ring `b` about the eye: from its centre to
/// the eye, and the way `phi` grows.
fn basis(b: &Placed) -> ([f32; 3], [f32; 3]) {
    let p0 = unit([-b.centre[0], -b.centre[1], -b.centre[2]]);
    (p0, cross(b.axis, p0))
}

/// Where band point `(phi, z)` of ring `b` is from the eye, megametres.
/// The shader's `ring_point`.
pub fn point(b: &Placed, phi: f32, z: f32) -> [f32; 3] {
    let (p0, p1) = basis(b);
    let (c, s) = (phi.cos() * b.radius, phi.sin() * b.radius);
    [0, 1, 2].map(|k| b.centre[k] + p0[k] * c + p1[k] * s + b.axis[k] * z)
}

/// The band coordinates `(phi, z)` of point `x` from the eye, `phi` in
/// `0..2 pi`.
pub fn coords(b: &Placed, x: [f32; 3]) -> (f32, f32) {
    let (p0, p1) = basis(b);
    let q = [x[0] - b.centre[0], x[1] - b.centre[1], x[2] - b.centre[2]];
    let mut phi = dot(q, p1).atan2(dot(q, p0));
    if phi < 0.0 {
        phi += std::f32::consts::TAU;
    }
    (phi, dot(q, b.axis))
}

/// The ratio the painted triangles' across axis is carried by when the
/// ring's width is not the one the part was measured at: the part's
/// half-width over the body's now (`rows`' row 4, y). The painted triangles
/// are laid out at the measured width and the band's edges are
/// `half_width * ratio`, so a point `z` across the live band is `z * k`
/// across the painted one: an edited width moves the art's edges with the
/// band's, and widening never reveals fill nor narrowing crops art. 1 for
/// either width unusable.
pub fn painted_across(part_half_width: f32, half_width: f32) -> f32 {
    if part_half_width > 1e-9 && half_width > 1e-9 { part_half_width / half_width } else { 1.0 }
}

/// Point `x` (from the eye) of ring `b` carried to where the painted
/// triangles hold the same art: its distance across the band's middle
/// scaled by `k` ([`painted_across`]), the angle about the axis kept.
/// The shader's `ring_across`, which takes the result's direction.
pub fn across_scaled(b: &Placed, x: [f32; 3], k: f32) -> [f32; 3] {
    let z = dot([x[0] - b.centre[0], x[1] - b.centre[1], x[2] - b.centre[2]], b.axis);
    let shift = z * (1.0 - k);
    [0, 1, 2].map(|c| x[c] - b.axis[c] * shift)
}

/// The angle off the ring's plane, either side of the band's middle, that
/// a band of width `w` over the radius (`2 W / R`) shows at in-plane
/// elevation `e`: `atan(w / 4 sin e)`.
pub fn half_angle(w: f32, e: f32) -> f32 {
    (w / (4.0 * e.sin())).atan()
}

/// 1 inside `lo..=hi`, falling to 0 over `arc` radians outside either end.
pub fn blend_weight(phi: f32, lo: f32, hi: f32, arc: f32) -> f32 {
    let off = if phi < lo { lo - phi } else if phi > hi { phi - hi } else { 0.0 };
    let t = (1.0 - off / arc.max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The band's half-width at `phi` in half-widths of the ring body (1 the
/// law's constant width): the law outside the art's solid run `lo..=hi`,
/// the width `art` measures (in the same unit, held at the run's ends past
/// them: the painted taper is not the band's) inside it, blended over
/// [`BLEND_ARC_DEGREES`].
pub fn ratio_at(phi: f32, lo: f32, hi: f32, art: &dyn Fn(f32) -> f32) -> f32 {
    let s = blend_weight(phi, lo, hi, BLEND_ARC_DEGREES.to_radians());
    1.0 + (art(phi.clamp(lo, hi)) - 1.0) * s
}

/// The large slow mask that mixes the tile's two offsets: `phi` over the
/// tile's period `period` (radians of arc a tile spans) to 0..1, two sines
/// whose periods are 7.3 and 12.1 tile periods. The shader's `ring_mask`.
pub fn slow_mask(phi: f32, period: f32) -> f32 {
    let x = phi / period.max(1e-6);
    let m = 0.5 + 0.25 * (std::f32::consts::TAU * x / 7.3 + 0.7).sin() + 0.25 * (std::f32::consts::TAU * x / 12.1 + 2.1).sin();
    let t = ((m - 0.1) / 0.8).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A picture, RGBA8, rows down.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The ring part's art unrolled (see the module): straight colour in
/// `0..1` with the band's soft edge filled inward (so the band under it is
/// opaque colour), and the art's own alpha beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Unrolled {
    pub columns: usize,
    pub rows: usize,
    /// `phi` at column 0's left edge, and a column's width.
    pub phi0: f32,
    pub dphi: f32,
    /// `rows` by `columns`, row 0 at `z = -ACROSS` half-widths.
    pub colour: Vec<[f32; 3]>,
    pub alpha: Vec<f32>,
}

impl Unrolled {
    fn at(&self, c: usize, r: usize) -> usize {
        r * self.columns + c
    }
}

/// What the unroll reads of the part: a picture's texel at a base map
/// coordinate, straight rgba `0..1`, combiner tint applied.
pub type Sample<'a> = &'a dyn Fn([f32; 2]) -> [f32; 4];

/// The part's triangles, in draw order: corners and base map coordinates.
pub type Triangles<'a> = &'a [([[f32; 3]; 3], [[f32; 2]; 3])];

/// The `phi` range the triangles of ring `b` cover on its band, padded a
/// degree, or `None` where none lands on it.
fn span_of(b: &Placed, triangles: Triangles<'_>) -> Option<(f32, f32)> {
    const N: usize = 8;
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for (p, _) in triangles {
        for i in 0..=N {
            for j in 0..=N - i {
                let (a, c) = (i as f32 / N as f32, j as f32 / N as f32);
                let d = unit([0, 1, 2].map(|k| p[0][k] * (1.0 - a - c) + p[1][k] * a + p[2][k] * c));
                let dp = [0, 1, 2].map(|k| d[k] - b.axis[k] * dot(d, b.axis));
                let dd = dot(dp, dp);
                if dd < 1e-9 {
                    continue;
                }
                let t = 2.0 * dot(dp, b.centre) / dd;
                if t <= 0.0 {
                    continue;
                }
                let (phi, _) = coords(b, [d[0] * t, d[1] * t, d[2] * t]);
                lo = lo.min(phi);
                hi = hi.max(phi);
            }
        }
    }
    let pad = 1.0f32.to_radians();
    (lo <= hi).then(|| ((lo - pad).max(0.01), (hi + pad).min(std::f32::consts::TAU - 0.01)))
}

/// Meets unit `d` against `triangles` (Moller-Trumbore, front and back) in
/// draw order, as the sky's `paint_layer` does, over sample `sample`:
/// premultiplied rgba.
fn paint_at(d: [f32; 3], triangles: Triangles<'_>, sample: Sample<'_>, near: &[usize]) -> [f32; 4] {
    let mut art = [0.0f32; 4];
    // The edge two triangles share is one edge, not two layers
    // ([`crate::sky_compose::edge_blends_with`], as the shader's `paint_art`).
    let mut last_edge: Option<usize> = None;
    for &k in near {
        let (p, st) = &triangles[k];
        let Some((a, c)) = crate::sky_paint::through(d, p[0], p[1], p[2]) else { continue };
        let edge = a.min(c).min(1.0 - a - c) < crate::sky_compose::EDGE_BAND;
        if edge && last_edge.is_some_and(|last| crate::sky_compose::shares_edge(&triangles[last].0, p)) {
            continue;
        }
        if edge {
            last_edge = Some(k);
        }
        let at = [0, 1].map(|m| st[0][m] * (1.0 - a - c) + st[1][m] * a + st[2][m] * c);
        let t = sample(at).map(|v| v.clamp(0.0, 1.0));
        for m in 0..3 {
            art[m] = t[m] * t[3] + (1.0 - t[3]) * art[m];
        }
        art[3] = t[3] + (1.0 - t[3]) * art[3];
    }
    art
}

/// Unrolls ring part `frame`'s `triangles` over `sample` into a strip:
/// `rows` rows across `ACROSS` half-widths either side (`frame`'s), and as
/// many columns as keep the texel square (at most [`MAX_COLUMNS`]). `None`
/// when no triangle lands on the band.
pub fn unroll(frame: &Placed, triangles: Triangles<'_>, sample: Sample<'_>, rows: usize) -> Option<Unrolled> {
    let (lo, hi) = span_of(frame, triangles)?;
    let hw = frame.half_width.max(1e-9);
    let km_per_texel = 2.0 * ACROSS * hw / rows as f32;
    let columns = (((hi - lo) * frame.radius / km_per_texel).ceil() as usize).clamp(8, MAX_COLUMNS);
    let dphi = (hi - lo) / columns as f32;
    // The triangles each column can meet: by the `phi` span of their rays.
    let spans: Vec<Option<(f32, f32)>> = triangles.iter().map(|t| span_of(frame, std::slice::from_ref(t))).collect();
    let mut colour = vec![[0.0f32; 3]; rows * columns];
    let mut alpha = vec![0.0f32; rows * columns];
    for c in 0..columns {
        let phi = lo + (c as f32 + 0.5) * dphi;
        let near: Vec<usize> = (0..triangles.len()).filter(|&k| spans[k].is_some_and(|(a, b)| phi >= a && phi <= b)).collect();
        for r in 0..rows {
            let z = ((r as f32 + 0.5) / rows as f32 * 2.0 - 1.0) * ACROSS * hw;
            let d = unit(point(frame, phi, z));
            let art = paint_at(d, triangles, sample, &near);
            let i = r * columns + c;
            alpha[i] = art[3];
            if art[3] > 1e-4 {
                colour[i] = [art[0] / art[3], art[1] / art[3], art[2] / art[3]];
            }
        }
    }
    let mut out = Unrolled { columns, rows, phi0: lo, dphi, colour, alpha };
    fill_edges(&mut out);
    Some(out)
}

/// The ring's pixel at the band's edge (the shader's `paint_layer`): the
/// painted `art` (premultiplied rgba) over the band's opaque `fill`, then
/// the edge's `cover` (0 to 1) applied once to the two. Applied to the art
/// and again to the fill's share (`art * cover`, then the fill over it times
/// `cover`) opaque art at half coverage came to three quarters.
pub fn edge_composite(art: [f32; 4], fill: [f32; 3], cover: f32) -> [f32; 4] {
    let k = (1.0 - art[3]).max(0.0);
    [
        (art[0] + k * fill[0]) * cover,
        (art[1] + k * fill[1]) * cover,
        (art[2] + k * fill[2]) * cover,
        (art[3] + k) * cover,
    ]
}

/// Fills each column's rows where the art is thin (alpha under a half) with
/// the colour of the nearest row inward, so the opaque band under the
/// painted edge has colour all the way to its edge.
fn fill_edges(u: &mut Unrolled) {
    let mid = u.rows / 2;
    for c in 0..u.columns {
        for dir in [-1i64, 1] {
            let mut last = u.colour[u.at(c, mid)];
            let mut r = mid as i64;
            while (0..u.rows as i64).contains(&r) {
                let i = u.at(c, r as usize);
                if u.alpha[i] >= 0.5 {
                    last = u.colour[i];
                } else {
                    u.colour[i] = last;
                }
                r += dir;
            }
        }
    }
}

/// Each column's coverage of the middle three fifths of the band (the mean
/// of the art's alpha there; its soft edge lies outside).
pub fn coverage(u: &Unrolled) -> Vec<f32> {
    let reach = (0.6 / ACROSS * u.rows as f32 / 2.0).round() as usize;
    let (a, b) = (u.rows / 2 - reach.min(u.rows / 2), u.rows / 2 + reach.min(u.rows / 2));
    (0..u.columns).map(|c| (a..b).map(|r| u.alpha[u.at(c, r)]).sum::<f32>() / (b - a).max(1) as f32).collect()
}

/// The half-width the art measures in each column, in half-widths of the
/// part's ring: the farthest row from the middle holding alpha of a half.
pub fn measured(u: &Unrolled) -> Vec<f32> {
    (0..u.columns)
        .map(|c| {
            let far = (0..u.rows)
                .filter(|&r| u.alpha[u.at(c, r)] >= 0.5)
                .map(|r| (((r as f32 + 0.5) / u.rows as f32 * 2.0 - 1.0) * ACROSS).abs())
                .fold(0.0f32, f32::max);
            far.max(0.05)
        })
        .collect()
}

/// The longest run of `coverage` at [`SOLID`] or more, as columns
/// `start..end`; `None` with none.
pub fn solid_run(coverage: &[f32]) -> Option<(usize, usize)> {
    let (mut best, mut start): (Option<(usize, usize)>, Option<usize>) = (None, None);
    for (i, c) in coverage.iter().copied().chain(std::iter::once(0.0)).enumerate() {
        match (c >= SOLID, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if best.is_none_or(|(a, b)| i - s > b - a) {
                    best = Some((s, i));
                }
                start = None;
            }
            _ => {}
        }
    }
    best
}

fn luma(c: [f32; 3]) -> f32 {
    0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2]
}

/// The tile cut from columns `run` of `u`: columns `0..period`, wrapping
/// with no seam. The run is cut to a period of `run / (1 + OVERLAP)`
/// columns and its last [`OVERLAP`] of a period is cross-faded into the
/// first, each tail column first scaled to the mean luminance of the head
/// column it fades into, so the fade runs between equals and does not dip.
/// What step is left between the tile's last column and its first (the run's
/// own trend over a period) is taken out, row by row, by a gain that grows
/// exponentially along the tile to meet it, so the wrap is continuous in
/// luminance. `None` when the run is too short to cut.
pub fn tile_of(u: &Unrolled, run: (usize, usize)) -> Option<Vec<[f32; 3]>> {
    let len = run.1 - run.0;
    let period = (len as f32 / (1.0 + OVERLAP)).floor() as usize;
    let overlap = len - period;
    if period < 16 || overlap < 4 {
        return None;
    }
    let rows = u.rows;
    let at = |c: usize, r: usize| u.colour[u.at(run.0 + c, r)];
    let mean = |c: usize| (0..rows).map(|r| luma(at(c, r))).sum::<f32>() / rows as f32;
    // Each tail column to its head column's level.
    let gain: Vec<f32> = (0..overlap).map(|i| (mean(i) / mean(period + i).max(1e-4)).clamp(0.5, 2.0)).collect();
    let mut out = vec![[0.0f32; 3]; rows * period];
    for r in 0..rows {
        for c in 0..period {
            out[r * period + c] = if c >= overlap {
                at(c, r)
            } else {
                let t = c as f32 / overlap as f32;
                let (head, tail) = (at(c, r), at(period + c, r).map(|v| v * gain[c]));
                [0, 1, 2].map(|k| tail[k] * (1.0 - t) + head[k] * t)
            };
        }
    }
    // The wrap: the step from the last columns to the first, per row.
    let edge = (period / 16).clamp(1, 8);
    for r in 0..rows {
        let level = |a: usize, b: usize| (a..b).map(|c| luma(out[r * period + c])).sum::<f32>() / (b - a) as f32;
        let k = (level(0, edge) / level(period - edge, period).max(1e-4)).clamp(0.5, 2.0);
        for c in 0..period {
            let g = k.powf((c as f32 + 0.5) / period as f32);
            out[r * period + c] = out[r * period + c].map(|v| v * g);
        }
    }
    Some(out)
}

/// A column of the strip holds painted art at this much alpha at its most
/// opaque row ([`fill_columns`]).
pub const PAINTED_ALPHA: f32 = 0.02;

/// Gives each column of `u` with no painted art (its alpha under
/// [`PAINTED_ALPHA`] in every row, so no straight colour to read) the colour
/// of the nearest column with some, row by row, so the band under the
/// painted ends has colour all the way out. Returns the first and last
/// painted columns; `None` when the strip holds no art at all.
pub fn fill_columns(u: &mut Unrolled) -> Option<(usize, usize)> {
    let valid: Vec<bool> = (0..u.columns).map(|c| (0..u.rows).any(|r| u.alpha[u.at(c, r)] >= PAINTED_ALPHA)).collect();
    let first = valid.iter().position(|&v| v)?;
    let last = valid.iter().rposition(|&v| v)?;
    for c in 0..u.columns {
        if valid[c] {
            continue;
        }
        let src = (1..u.columns).find_map(|d| [c.checked_sub(d), Some(c + d)].into_iter().flatten().find(|&k| k < u.columns && valid[k])).unwrap_or(first);
        for r in 0..u.rows {
            let from = u.at(src, r);
            let to = u.at(c, r);
            u.colour[to] = u.colour[from];
        }
    }
    Some((first, last))
}

/// The per-bin table the shader reads: for each of [`BINS`] bins of `phi`
/// its band half-width ratio ([`ratio_at`]) and the strip's weight over the
/// tile: 1 under the whole painted span `painted` (the solid run and the
/// fades at its ends, where the retail triangles are translucent and lie over
/// the band, so the band there is the very art they show and nothing doubles
/// under them), ramping to 0 across [`HANDOFF`] of the run beyond either end
/// of it, where the triangles' alpha has gone and the tile continues the
/// band, 0 elsewhere. `lo` and `hi` are the solid run's `phi`; `art` the
/// width the art measures at a `phi`.
pub fn table_of(lo: f32, hi: f32, painted: (f32, f32), art: &dyn Fn(f32) -> f32) -> Vec<[f32; 2]> {
    let ramp = (HANDOFF * (hi - lo)).max(1.0f32.to_radians());
    let (from, to) = (painted.0.min(lo), painted.1.max(hi));
    (0..BINS)
        .map(|i| {
            let phi = (i as f32 + 0.5) / BINS as f32 * std::f32::consts::TAU;
            let off = if phi < from { from - phi } else if phi > to { phi - to } else { 0.0 };
            let t = (1.0 - off / ramp).clamp(0.0, 1.0);
            [ratio_at(phi, lo, hi, art), t * t * (3.0 - 2.0 * t)]
        })
        .collect()
}

/// What a body's rows carry of its band (`sky_bodies::rows`, rows 3 and 4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandRows {
    /// `phi` at the strip's left edge and the arc it spans.
    pub strip_phi0: f32,
    pub strip_arc: f32,
    /// The arc one period of the tile spans, and the `phi` of its column 0.
    pub tile_arc: f32,
    pub tile_phi0: f32,
}

/// Everything the band needs of its ring part, built once at load.
#[derive(Clone, Debug, PartialEq)]
pub struct RingBand {
    /// The strip, RGBA8 (colour opaque-filled, alpha the art's), and the
    /// `phi` its left edge is at and the arc it spans.
    pub strip: Image,
    pub strip_phi: (f32, f32),
    /// The tile, RGBA8, and the arc one period of it spans, and the `phi`
    /// its column 0 is laid at (the solid run's start, so the join keeps the
    /// run's phase).
    pub tile: Image,
    pub tile_arc: f32,
    pub tile_phi0: f32,
    /// [`BINS`] of (width ratio, strip weight).
    pub table: Vec<[f32; 2]>,
    /// The solid run's `phi` range.
    pub solid: (f32, f32),
}

impl RingBand {
    /// The rows' view of this band.
    pub fn rows(&self) -> BandRows {
        BandRows { strip_phi0: self.strip_phi.0, strip_arc: self.strip_phi.1 - self.strip_phi.0, tile_arc: self.tile_arc, tile_phi0: self.tile_phi0 }
    }
}

fn bytes(colour: &[[f32; 3]], alpha: Option<&[f32]>) -> Vec<u8> {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    colour.iter().enumerate().flat_map(|(i, c)| [q(c[0]), q(c[1]), q(c[2]), alpha.map_or(255, |a| q(a[i]))]).collect()
}

/// The ring band of the part `frame` `triangles` over `sample`: `None`
/// when no triangle lands on the band or the art holds no solid run long
/// enough to tile (the part then draws as its triangles alone).
pub fn build(frame: &Placed, triangles: Triangles<'_>, sample: Sample<'_>) -> Option<RingBand> {
    let mut u = unroll(frame, triangles, sample, ROWS)?;
    let (first, last) = fill_columns(&mut u)?;
    let painted = (u.phi0 + first as f32 * u.dphi, u.phi0 + (last + 1) as f32 * u.dphi);
    let run = solid_run(&coverage(&u))?;
    let cells = tile_of(&u, run)?;
    let period = cells.len() / u.rows;
    let width = measured(&u);
    let art = |phi: f32| {
        let c = (((phi - u.phi0) / u.dphi) as usize).min(u.columns - 1);
        // Smoothed over a degree so a ragged edge does not shape the band.
        let half = ((1.0f32.to_radians() / u.dphi) as usize).max(1);
        let (a, b) = (c.saturating_sub(half), (c + half + 1).min(u.columns));
        width[a..b].iter().sum::<f32>() / (b - a) as f32
    };
    let lo = u.phi0 + run.0 as f32 * u.dphi;
    let hi = u.phi0 + run.1 as f32 * u.dphi;
    Some(RingBand {
        strip: Image { width: u.columns as u32, height: u.rows as u32, rgba: bytes(&u.colour, Some(&u.alpha)) },
        strip_phi: (u.phi0, u.phi0 + u.columns as f32 * u.dphi),
        tile: Image { width: period as u32, height: u.rows as u32, rgba: bytes(&cells, None) },
        tile_arc: period as f32 * u.dphi,
        tile_phi0: lo,
        table: table_of(lo, hi, painted, &art),
        solid: (lo, hi),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring about the eye: radius 5 Mm, half-width 0.16, its axis `y`,
    /// the centre straight up.
    fn ring() -> Placed {
        Placed {
            ring: true,
            centre: [0.0, 0.0, 5.0],
            radius: 5.0,
            axis: [0.0, 1.0, 0.0],
            half_width: 0.16,
            colour: [1.0; 3],
            frame: [[0.0; 3]; 2],
            reach: 0.0,
            turn: [0.0; 4],
            moon: false,
        }
    }

    fn near(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    /// The band's coordinates are the arc from the eye and the distance
    /// across: a point goes to its coordinates and back, the eye is
    /// `phi = 0`, overhead `phi = pi`, and a ray at in-plane elevation `e`
    /// meets it at `phi = 2 e`.
    /// An edited width carries the painted triangles with the band: a point
    /// at the live band's edge lands on the painted art's edge, the angle
    /// about the axis and the middle are kept, and an unedited width is the
    /// identity.
    #[test]
    fn the_painted_art_is_carried_across_with_an_edited_width() {
        let b = ring();
        // The part was measured at 0.16; the body is widened to 0.32.
        let k = painted_across(0.16, 0.32);
        assert_eq!(k, 0.5);
        let edge = point(&b, 1.0, 0.32);
        let painted = across_scaled(&b, edge, k);
        let (phi, z) = coords(&b, painted);
        assert!(near(z, 0.16, 1e-5), "the live edge is the painted edge: {z}");
        assert!(near(phi, 1.0, 1e-5), "the angle about the axis is kept: {phi}");
        let middle = point(&b, 2.0, 0.0);
        let kept = across_scaled(&b, middle, k);
        assert!((0..3).all(|c| near(kept[c], middle[c], 1e-6)), "the band's middle stays");
        assert_eq!(painted_across(0.16, 0.16), 1.0);
        assert_eq!(across_scaled(&b, edge, 1.0), edge, "unedited: the identity");
        assert_eq!(painted_across(0.0, 0.3), 1.0, "no measured width: left alone");
        assert_eq!(painted_across(0.3, 0.0), 1.0);
    }

    /// The ring's edge coverage applies once: opaque art at half coverage is
    /// half, and the fill shows through a thin art by the same law.
    #[test]
    fn the_edges_coverage_is_applied_once_to_the_art_over_its_fill() {
        let opaque = edge_composite([0.2, 0.3, 0.4, 1.0], [0.9; 3], 0.5);
        assert_eq!(opaque, [0.1, 0.15, 0.2, 0.5]);
        let thin = edge_composite([0.0; 4], [0.6; 3], 0.5);
        assert_eq!(thin, [0.3, 0.3, 0.3, 0.5], "no art: the fill alone at the coverage");
        assert_eq!(edge_composite([0.1, 0.1, 0.1, 0.25], [0.8; 3], 1.0)[3], 1.0, "the band's fill is opaque inside the edge");
    }

    /// The strip blends a quad's shared diagonal once, as the shader does,
    /// and two layers that overlap there both blend.
    #[test]
    fn the_strip_blends_a_shared_diagonal_once() {
        let st = [[0.0, 0.0]; 3];
        let tris: Vec<([[f32; 3]; 3], [[f32; 2]; 3])> = vec![
            ([[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]], st),
            ([[1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]], st),
        ];
        let half = |_: [f32; 2]| [1.0, 1.0, 1.0, 0.5];
        let d = unit([0.5, 0.5, 1.0]);
        let art = paint_at(d, &tris, &half, &[0, 1]);
        assert!((art[3] - 0.5).abs() < 1e-6, "{art:?}");
        // Inside one triangle, away from the edge: an ordinary single hit.
        let inside = paint_at(unit([0.2, 0.2, 1.0]), &tris, &half, &[0, 1]);
        assert!((inside[3] - 0.5).abs() < 1e-6);
        // Two unrelated layers over one edge both blend.
        let layers = vec![tris[0], ([[0.0, 0.0, 1.0], [2.0, 0.0, 1.0], [0.0, 2.0, 1.0]], st)];
        let both = paint_at(d, &layers, &half, &[0, 1]);
        assert!((both[3] - 0.75).abs() < 1e-6, "{both:?}");
    }

    #[test]
    fn the_band_is_unrolled_by_arc_and_across() {
        let b = ring();
        for (phi, z) in [(0.3f32, 0.0f32), (1.5, 0.1), (3.0, -0.12), (5.5, 0.05)] {
            let x = point(&b, phi, z);
            let (p, zz) = coords(&b, x);
            assert!(near(p, phi, 1e-4) && near(zz, z, 1e-4), "{phi} {z}: {p} {zz}");
        }
        let eye = point(&b, 0.0, 0.0);
        assert!(eye.iter().all(|c| c.abs() < 1e-5), "the eye is on the band: {eye:?}");
        let over = point(&b, std::f32::consts::PI, 0.0);
        assert!(near(over[2], 10.0, 1e-4), "overhead is two radii up: {over:?}");
        for e in [0.2f32, 0.7, 1.2] {
            let x = point(&b, 2.0 * e, 0.0);
            let elevation = (x[2] / (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt()).asin();
            assert!(near(elevation, e, 1e-4), "{e}: {elevation}");
        }
        // Uniform scale: equal steps of arc are equal lengths along the
        // band at any `phi`.
        let step = |phi: f32| {
            let (a, c) = (point(&b, phi, 0.0), point(&b, phi + 0.01, 0.0));
            ((a[0] - c[0]).powi(2) + (a[1] - c[1]).powi(2) + (a[2] - c[2]).powi(2)).sqrt()
        };
        assert!(near(step(0.4), step(3.0), 1e-4) && near(step(0.4), 0.05, 1e-3));
    }

    /// A texel of the strip is the art the retail triangles show on the ray
    /// to that band point, and the strip's scale is the same everywhere:
    /// a square km a texel across and along.
    #[test]
    fn the_unroll_reads_the_art_on_the_ray_to_each_band_point() {
        let b = ring();
        // One big quad of triangles on the arch's far side, its picture a
        // gradient along `x` of the base map and solid across.
        let corner = |phi: f32, z: f32| unit(point(&b, phi, z));
        let (p0, p1) = (0.8f32, 2.4f32);
        let quad = [
            ([corner(p0, -0.4), corner(p1, -0.4), corner(p0, 0.4)], [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
            ([corner(p1, -0.4), corner(p1, 0.4), corner(p0, 0.4)], [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        ];
        let sample = |st: [f32; 2]| [st[0].clamp(0.0, 1.0), 0.5, 0.25, 1.0];
        let u = unroll(&b, &quad, &sample, 96).expect("the quad is on the band");
        assert!(u.phi0 <= p0 && u.phi0 + u.columns as f32 * u.dphi >= p1);
        // The texel at the middle row of a column holds the art the ray
        // there meets.
        for c in [u.columns / 5, u.columns / 2, u.columns * 4 / 5] {
            let phi = u.phi0 + (c as f32 + 0.5) * u.dphi;
            let r = u.rows / 2;
            let z = ((r as f32 + 0.5) / u.rows as f32 * 2.0 - 1.0) * ACROSS * b.half_width;
            let d = unit(point(&b, phi, z));
            let hit = quad.iter().find_map(|(p, st)| {
                let (a, cc) = crate::sky_paint::through(d, p[0], p[1], p[2])?;
                Some([0, 1].map(|m| st[0][m] * (1.0 - a - cc) + st[1][m] * a + st[2][m] * cc))
            });
            let want = sample(hit.expect("the ray meets the quad"));
            let got = u.colour[u.at(c, r)];
            assert!(near(got[0], want[0], 1e-3) && near(got[1], 0.5, 1e-3), "{c}: {got:?} {want:?}");
            assert!(near(u.alpha[u.at(c, r)], 1.0, 1e-3));
        }
        // Square texels in the ring's own kilometres: `dphi * R` along and
        // `2 ACROSS hw / rows` across.
        let along = u.dphi * b.radius;
        let across = 2.0 * ACROSS * b.half_width / u.rows as f32;
        assert!(near(along / across, 1.0, 0.15), "{along} {across}");
    }

    /// The solid run is the longest run of columns at 0.95 coverage.
    #[test]
    fn the_solid_run_is_the_longest_covered_run() {
        let mut c = vec![0.0f32; 40];
        for v in &mut c[5..12] {
            *v = 1.0;
        }
        for v in &mut c[20..36] {
            *v = 0.96;
        }
        c[28] = 0.94;
        assert_eq!(solid_run(&c), Some((20, 28)));
        assert_eq!(solid_run(&[0.5; 8]), None);
        assert_eq!(solid_run(&[1.0; 8]), Some((0, 8)));
    }

    fn strip_of(colour: impl Fn(usize, usize) -> [f32; 3], columns: usize) -> Unrolled {
        let rows = 8;
        let mut cells = Vec::new();
        for r in 0..rows {
            for c in 0..columns {
                cells.push(colour(c, r));
            }
        }
        Unrolled { columns, rows, phi0: 0.5, dphi: 0.001, colour: cells, alpha: vec![1.0; rows * columns] }
    }

    fn mean_luma(cells: &[[f32; 3]], rows: usize, a: usize, b: usize) -> f32 {
        let width = cells.len() / rows;
        let mut sum = 0.0;
        for r in 0..rows {
            for c in a..b {
                sum += luma(cells[r * width + c]);
            }
        }
        sum / (rows * (b - a)) as f32
    }

    /// The tile wraps with no luminance step even when the run it was cut
    /// from rises along its length, and its period is the run over 1.25
    /// (the overlap is a quarter of a period).
    #[test]
    fn the_tile_wraps_with_no_luminance_step() {
        let len = 500;
        // A ramp in luminance along the run, with a texture across.
        let u = strip_of(
            |c, r| {
                let ramp = 0.35 + 0.3 * c as f32 / len as f32;
                let grain = 0.03 * (((c * 7 + r * 13) % 11) as f32 / 11.0 - 0.5);
                [ramp + grain; 3]
            },
            len,
        );
        let tile = tile_of(&u, (0, len)).expect("a tile");
        let period = tile.len() / u.rows;
        assert_eq!(period, (len as f32 / 1.25).floor() as usize);
        // The step between the last and first eight columns (a seam is a
        // region's step, not one column's grain), and the tile's head and tail
        // eighths.
        let step = (mean_luma(&tile, u.rows, 0, 8) - mean_luma(&tile, u.rows, period - 8, period)).abs();
        assert!(step <= 2.0 / 255.0, "the wrap steps by {step}");
        let eighth = period / 8;
        let (head, tail) = (mean_luma(&tile, u.rows, 0, eighth), mean_luma(&tile, u.rows, period - eighth, period));
        assert!(near(head, tail, 2.0 / 255.0), "{head} {tail}");
        // The same run with no ramp keeps its own mean (the tile adds no
        // luminance of its own).
        let flat = strip_of(|_, _| [0.5; 3], len);
        let t = tile_of(&flat, (0, len)).unwrap();
        assert!(near(mean_luma(&t, flat.rows, 0, period), 0.5, 1e-3));
        // Too short a run makes none.
        assert!(tile_of(&flat, (0, 12)).is_none());
    }

    /// The tile's cross-fade has no dip or step: a run whose tail is brighter
    /// than its head has each tail column matched to the head column it
    /// fades into, so the overlap holds the head's level throughout and the
    /// wrap is continuous.
    #[test]
    fn the_tile_overlap_is_luminance_matched() {
        let len = 400;
        let u = strip_of(|c, _| if c >= 320 { [0.7; 3] } else { [0.5; 3] }, len);
        let tile = tile_of(&u, (0, len)).unwrap();
        let period = tile.len() / u.rows;
        let overlap = len - period;
        for c in 0..overlap {
            let l = luma(tile[c]);
            assert!(near(l, 0.5, 0.01), "column {c}: {l}");
        }
        let step = (luma(tile[0]) - luma(tile[period - 1])).abs();
        assert!(step <= 2.0 / 255.0, "the wrap steps by {step}");
    }

    /// The law is what a band of constant width shows from the eye, and
    /// it meets the measured width without a step or a pinch.
    #[test]
    fn the_width_follows_the_law_and_blends_into_the_art_without_a_pinch() {
        let b = ring();
        let w = 2.0 * b.half_width / b.radius;
        // The band's edge seen from the eye at elevation e is the law.
        for e in [0.15f32, 0.5, 1.0, 1.5] {
            let x = point(&b, 2.0 * e, b.half_width);
            let centre = point(&b, 2.0 * e, 0.0);
            let angle = |v: [f32; 3]| (v[1] / (v[0] * v[0] + v[2] * v[2]).sqrt()).atan();
            assert!(near(angle(x) - angle(centre), half_angle(w, e), 1e-4), "{e}");
        }
        // Inside the solid run `lo..hi` the art's width (here 0.9, tapering to
        // 0.2 at its ends, past which it is held) is the band's; outside it
        // the law (1); between, a smooth blend that never falls under the
        // narrower of the two.
        let (lo, hi) = (2.0f32, 4.0f32);
        let art = |phi: f32| if phi < 2.5 { 0.2 + 0.7 * (phi - lo).max(0.0) / 0.5 } else if phi > 3.5 { 0.9 - 0.7 * (phi - 3.5) / 0.5 } else { 0.9 };
        let at = |phi: f32| ratio_at(phi, lo, hi, &art);
        assert!(near(at(1.0), 1.0, 1e-6) && near(at(5.5), 1.0, 1e-6), "the law outside");
        assert!(near(at(3.0), 0.9, 1e-6), "the art's width inside");
        let arc = BLEND_ARC_DEGREES.to_radians();
        assert!(near(at(lo - arc * 1.01), 1.0, 1e-6), "the blend is ten degrees of arc");
        let mut last = at(0.5);
        let mut worst = 0.0f32;
        let mut phi = 0.5f32;
        while phi < 5.8 {
            let v = at(phi);
            // No pinch: never under the art's held width at the run's ends,
            // nor over the law.
            assert!((0.2 - 1e-6..=1.0 + 1e-6).contains(&v), "{phi}: {v}");
            worst = worst.max((v - last).abs());
            last = v;
            phi += 0.002;
        }
        // No step: its largest change over 0.002 rad is small.
        assert!(worst < 0.02, "{worst}");
    }

    /// The table: the width ratio per bin and the strip's weight, 1 under
    /// the whole painted span (the solid run and the fades past it), 0
    /// beyond the handoff outside it, continuous between.
    #[test]
    fn the_join_hands_the_strip_over_to_the_tile_beyond_the_painted_span() {
        // The art is solid over 2..4 and fades out to 1.7 and 4.4.
        let table = table_of(2.0, 4.0, (1.7, 4.4), &|_| 1.0);
        assert_eq!(table.len(), BINS);
        let at = |phi: f32| table[((phi / std::f32::consts::TAU * BINS as f32) as usize).min(BINS - 1)];
        assert_eq!(at(1.0)[1], 0.0);
        assert_eq!(at(5.5)[1], 0.0);
        assert!(near(at(3.0)[1], 1.0, 1e-6));
        // Through both fades the band is the strip: nothing of the tile is
        // under a translucent end of the art, so the old and the continued
        // detail never double there.
        for phi in [1.75, 1.9, 2.05, 4.1, 4.3, 4.39] {
            assert!(near(at(phi)[1], 1.0, 1e-6), "{phi}: {}", at(phi)[1]);
        }
        // The handoff is 15% of 2 rad beyond each end of the painted span: 0.3.
        assert!(at(4.5)[1] > 0.0 && at(4.5)[1] < 1.0 && at(4.6)[1] < at(4.5)[1]);
        assert!(at(1.6)[1] > 0.0 && at(1.6)[1] < 1.0 && at(1.5)[1] < at(1.6)[1]);
        assert_eq!(at(4.8)[1], 0.0, "the tile alone past the handoff");
        let mut last = 0.0f32;
        for pair in table.windows(2) {
            last = last.max((pair[1][1] - pair[0][1]).abs());
        }
        assert!(last < 0.1, "no step in the weight: {last}");
        // A painted span that is only the solid run hands over past it.
        let run_only = table_of(2.0, 4.0, (2.0, 4.0), &|_| 1.0);
        let at = |phi: f32| run_only[((phi / std::f32::consts::TAU * BINS as f32) as usize).min(BINS - 1)];
        assert!(near(at(2.05)[1], 1.0, 1e-6) && near(at(3.95)[1], 1.0, 1e-6) && at(4.1)[1] > 0.0 && at(4.1)[1] < 1.0, "{} {} {}", at(2.05)[1], at(3.95)[1], at(4.1)[1]);
    }

    /// Columns with no art take the nearest painted column's colour, and the
    /// strip reports where the art is.
    #[test]
    fn the_columns_past_the_art_hold_the_end_colour() {
        let mut u = strip_of(|c, _| [c as f32 / 100.0, 0.5, 0.25], 100);
        for c in (0..10).chain(90..100) {
            for r in 0..u.rows {
                let i = u.at(c, r);
                u.alpha[i] = 0.0;
                u.colour[i] = [0.0; 3];
            }
        }
        let (first, last) = fill_columns(&mut u).expect("some art");
        assert_eq!((first, last), (10, 89));
        assert!(near(u.colour[u.at(0, 3)][0], 0.10, 1e-6) && near(u.colour[u.at(99, 3)][0], 0.89, 1e-6));
        assert!(near(u.colour[u.at(50, 3)][0], 0.50, 1e-6), "painted columns are as they were");
        let mut none = strip_of(|_, _| [0.5; 3], 20);
        none.alpha.iter_mut().for_each(|a| *a = 0.0);
        assert_eq!(fill_columns(&mut none), None);
    }

    /// The slow mask is 0..1, varies slowly (its fastest change over a tile
    /// period is a fraction of its range), and is not the same at the two
    /// offsets of one place often enough to matter.
    #[test]
    fn the_mask_that_mixes_the_two_offsets_is_large_and_slow() {
        let period = 0.1f32;
        let (mut lo, mut hi, mut fastest) = (1.0f32, 0.0f32, 0.0f32);
        let mut last = slow_mask(0.0, period);
        for i in 1..20000 {
            let m = slow_mask(i as f32 * 0.01 * period, period);
            assert!((0.0..=1.0).contains(&m));
            lo = lo.min(m);
            hi = hi.max(m);
            fastest = fastest.max((m - last).abs() / 0.01);
            last = m;
        }
        assert!(lo < 0.05 && hi > 0.95, "it uses its range: {lo} {hi}");
        assert!(fastest < 0.9, "it changes by less than the range over a tile period: {fastest}");
    }

    /// The shader's copies of the bins, the mask and the table's stride are
    /// these.
    #[test]
    fn the_shader_reads_the_band_as_laid_out() {
        let wgsl = include_str!("sky_draw.wgsl");
        for line in [
            format!("let f = phi / TAU * {BINS}.0 - 0.5;"),
            format!("let i0 = u32(i32(b) + {BINS}) % {BINS}u;"),
            "let m = 0.5 + 0.25 * sin(TAU * x / 7.3 + 0.7) + 0.25 * sin(TAU * x / 12.1 + 2.1);".to_owned(),
            "let t = clamp((m - 0.1) / 0.8, 0.0, 1.0);".to_owned(),
        ] {
            assert!(wgsl.contains(&line), "sky_draw.wgsl lacks {line}");
        }
    }

    /// A built band: its solid run, tile and table are consistent, and the
    /// band is built from a part drawn over a long arc.
    #[test]
    fn a_band_is_built_from_a_painted_arc() {
        let b = ring();
        let corner = |phi: f32, z: f32| unit(point(&b, phi, z));
        let mut tris = Vec::new();
        // A long solid arc with a fading end: alpha falls over the last
        // quarter of its base map.
        let (p0, p1) = (0.6f32, 3.0f32);
        tris.push(([corner(p0, -0.3), corner(p1, -0.3), corner(p0, 0.3)], [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]));
        tris.push(([corner(p1, -0.3), corner(p1, 0.3), corner(p0, 0.3)], [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]));
        let sample = |st: [f32; 2]| {
            let across = (st[1] - 0.5).abs() * 2.0;
            let edge = ((1.0 - across) / 0.1).clamp(0.0, 1.0);
            let fade = ((1.0 - st[0]) / 0.25).clamp(0.0, 1.0);
            [0.4 + 0.1 * (st[0] * 40.0).sin(), 0.45, 0.5, edge.min(1.0) * fade.max(0.0)]
        };
        let band = build(&b, &tris, &sample).expect("a band");
        assert!(band.solid.0 >= p0 - 0.01 && band.solid.1 <= p1);
        assert_eq!(band.table.len(), BINS);
        assert_eq!(band.tile.rgba.len(), (band.tile.width * band.tile.height * 4) as usize);
        assert_eq!(band.strip.rgba.len(), (band.strip.width * band.strip.height * 4) as usize);
        // Inside the solid run's middle the strip is the band under the art,
        // and under the fading end too (the triangles are translucent over
        // it); well past the art's end the tile.
        let mid = (band.solid.0 + band.solid.1) / 2.0;
        let bin = |phi: f32| ((phi / std::f32::consts::TAU * BINS as f32) as usize).min(BINS - 1);
        assert_eq!(band.table[bin(mid)][1], 1.0);
        assert_eq!(band.table[bin(band.solid.1 + 0.2)][1], 1.0, "under the fade");
        assert_eq!(band.table[bin(p1 + 0.6)][1], 0.0, "past the art");
        // The strip's columns past the art hold its end colour, not black.
        let last = band.strip.width as usize - 1;
        let end = &band.strip.rgba[(band.strip.height as usize / 2 * band.strip.width as usize + last) * 4..][..3];
        assert!(end.iter().any(|&v| v > 40), "the strip's far edge is the art's end colour: {end:?}");
        assert!(band.tile_arc > 0.0 && band.tile_arc < band.solid.1 - band.solid.0);
    }
}
