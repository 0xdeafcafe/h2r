//! The 3D sky's bodies wear the retail sky's own art
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3b. The painted
//! art on the bodies"). Under the 3D sky the sky draw leaves the painted
//! ring, planet and moon parts out (`sky_bodies::hidden_parts`), and each
//! traced body draws its part's picture in their place: the part's
//! triangles, seen from the eye, resampled once into the body's own
//! coordinates ([`bake`]), so the paint turns and moves with the body and
//! lies exactly where it was painted at the authored hour.
//!
//! | Body | Paint coordinates | Size |
//! |---|---|---|
//! | Ring | round the ring (`u`, the far arch at 0.5, the seam under the eye) by across the band (`v`, [`RING_MARGIN`] half-widths either side) | [`RING_ALONG`] by [`RING_ACROSS`] |
//! | Planet, moon | the gnomonic plane about the painted disc's centre, [`SPHERE_MARGIN`] angular radii either side | [`SPHERE_EDGE`] square |
//!
//! The frame a picture is resampled into is the painted part's own (its
//! body as the survey reads it, `sky3d::part_body`), so a body moved in
//! Studio carries its paint with it. The paint keeps the picture's alpha:
//! the body draws it premultiplied, as the sky draws the part, so a
//! cut-out strip or a soft limb shows the sky behind as it did; a texel
//! no triangle reaches is transparent. Paints are offered by the sky's load (`game-render`
//! `native_objects_glue/sky.rs`) by the part's shader name and found by a
//! body's `source` ([`chosen`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use sky_light::sky3d::{self, BodyKind, MAX_BODIES, SurveyPart};

use crate::sky_bodies::{self, Placed};

/// A sphere's paint: square, texels.
pub const SPHERE_EDGE: u32 = 512;
/// The ring's paint round the ring, texels (15 km a texel at 5,000 km).
pub const RING_ALONG: u32 = 2048;
/// The ring's paint across the band, texels.
pub const RING_ACROSS: u32 = 256;
/// A sphere's paint reaches this many angular radii from its centre, so a
/// traced limb a texel past the painted one still finds paint.
pub const SPHERE_MARGIN: f32 = 1.25;
/// The ring's paint reaches this many half-widths either side of the band's
/// middle.
pub const RING_MARGIN: f32 = 1.25;

/// One body's picture in its own coordinates: RGBA8 as the bitmap stores
/// it, alpha too (the sky draws it into the scene unconverted,
/// premultiplied by its alpha), level 0 first, each
/// level half the last.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    /// A ring's band ([`BodyKind::Ring`]) or a sphere's disc.
    pub ring: bool,
    pub width: u32,
    pub height: u32,
    pub levels: Vec<Vec<u8>>,
}

impl Paint {
    /// Level 0's texel at `(x, y)`.
    pub fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y.min(self.height - 1) * self.width + x.min(self.width - 1)) * 4) as usize;
        self.levels[0][i..i + 4].try_into().expect("four bytes")
    }

    /// Level 0's texel nearest paint coordinate `uv` (0..1 each way; `u`
    /// wraps).
    pub fn at(&self, uv: [f32; 2]) -> [u8; 4] {
        let x = (uv[0].rem_euclid(1.0) * self.width as f32) as u32;
        let y = (uv[1].clamp(0.0, 1.0) * self.height as f32) as u32;
        self.texel(x, y)
    }
}

/// A sky part's picture as the sky draws it: its triangles' corners, three
/// a triangle (unit direction from the eye, base map coordinate), and its
/// base map, RGBA8, rows down from `v = 0`, coordinates wrapping.
pub struct Picture<'a> {
    pub corners: &'a [([f32; 3], [f32; 2])],
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// The paint of the sky part whose shader is `shader`, from its `picture`:
/// `Err` naming why when its name reads as no body (`sky3d::part_kind`),
/// its picture is empty, or no texel of it is drawn.
pub fn bake(shader: &str, picture: &Picture<'_>) -> Result<Paint, String> {
    let kind = sky3d::part_kind(shader).ok_or_else(|| format!("{shader}: not named for a ring, planet or moon"))?;
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w == 0 || h == 0 || picture.rgba.len() < w * h * 4 || picture.corners.len() < 3 {
        return Err(format!("{shader}: no picture or no triangles"));
    }
    let drawn = sky3d::drawn_directions(picture.corners, picture.rgba, picture.width, picture.height);
    if drawn.is_empty() {
        return Err(format!("{shader}: its picture draws nothing"));
    }
    let (colour, coverage) = sky3d::picture_stats(picture.rgba);
    let part = SurveyPart {
        shader: shader.to_owned(),
        directions: picture.corners.iter().map(|c| c.0).collect(),
        colour,
        coverage,
        drawn,
    };
    let body = Placed::of(&sky3d::part_body(&part, kind));
    let (pw, ph) = if body.ring { (RING_ALONG, RING_ACROSS) } else { (SPHERE_EDGE, SPHERE_EDGE) };
    let frame = Frame::of(&body);
    let mut rgba = vec![0u8; (pw * ph * 4) as usize];
    let mut painted = vec![false; (pw * ph) as usize];
    let sample = |uv: [f32; 2]| -> [u8; 4] {
        let x = ((uv[0].rem_euclid(1.0) * w as f32) as usize).min(w - 1);
        let y = ((uv[1].rem_euclid(1.0) * h as f32) as usize).min(h - 1);
        picture.rgba[(y * w + x) * 4..][..4].try_into().expect("four bytes")
    };
    for t in picture.corners.chunks_exact(3) {
        // The triangle's reach in paint coordinates, from a grid over it
        // (the mapping curves, so the corners alone can miss a bulge).
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        const N: usize = 6;
        for i in 0..=N {
            for j in 0..=N - i {
                let (a, b) = (i as f32 / N as f32, j as f32 / N as f32);
                let d = [0, 1, 2].map(|k| t[0].0[k] * (1.0 - a - b) + t[1].0[k] * a + t[2].0[k] * b);
                let Some(uv) = frame.uv(d) else { continue };
                for k in 0..2 {
                    lo[k] = lo[k].min(uv[k]);
                    hi[k] = hi[k].max(uv[k]);
                }
            }
        }
        // Nothing on the paint, or (a ring's) across its seam under the
        // eye. A sphere's card spans its whole paint: no seam.
        if lo[0] > hi[0] || (body.ring && hi[0] - lo[0] > 0.5) {
            continue;
        }
        let x0 = ((lo[0] * pw as f32).floor() as i64 - 1).clamp(0, i64::from(pw) - 1) as u32;
        let x1 = ((hi[0] * pw as f32).ceil() as i64 + 1).clamp(0, i64::from(pw) - 1) as u32;
        let y0 = ((lo[1] * ph as f32).floor() as i64 - 1).clamp(0, i64::from(ph) - 1) as u32;
        let y1 = ((hi[1] * ph as f32).ceil() as i64 + 1).clamp(0, i64::from(ph) - 1) as u32;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let at = (y * pw + x) as usize;
                if painted[at] && rgba[at * 4 + 3] == 255 {
                    continue;
                }
                let uv = [(x as f32 + 0.5) / pw as f32, (y as f32 + 0.5) / ph as f32];
                let Some(d) = frame.direction(uv) else { continue };
                let Some((a, b)) = through(d, t[0].0, t[1].0, t[2].0) else { continue };
                let src = [0, 1].map(|k| t[0].1[k] * (1.0 - a - b) + t[1].1[k] * a + t[2].1[k] * b);
                // The texel as the picture holds it, alpha too: the sky draws
                // a body's part premultiplied by its alpha (the cut-out
                // strips, a disc's soft limb), and so does the body. Where
                // cards overlap the more opaque one wins.
                let p = sample(src);
                if !painted[at] || p[3] > rgba[at * 4 + 3] {
                    rgba[at * 4..at * 4 + 4].copy_from_slice(&p);
                    painted[at] = true;
                }
            }
        }
    }
    if !painted.iter().enumerate().any(|(i, p)| *p && rgba[i * 4 + 3] > 127) {
        return Err(format!("{shader}: its picture lands on none of the body"));
    }
    fill(&mut rgba, &mut painted, pw, ph, body.ring);
    let levels = chain(rgba, pw, ph);
    Ok(Paint { ring: body.ring, width: pw, height: ph, levels })
}

/// The paint coordinates of a body: where a direction from the eye lands
/// on it ([`Frame::uv`]) and back ([`Frame::direction`]); the shader's
/// `body_paint_uv` is the same for a point on the traced body.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    body: Placed,
    /// A sphere's gnomonic plane: right, up, centre (unit); the plane's
    /// half-extent, `tan(size) * SPHERE_MARGIN`.
    u: [f32; 3],
    v: [f32; 3],
    c: [f32; 3],
    extent: f32,
}

impl Frame {
    pub fn of(body: &Placed) -> Self {
        let c = unit(body.centre);
        let [u, v] = sky_bodies::sphere_frame(c);
        let dist = len(body.centre);
        let tan = body.radius / (dist * dist - body.radius * body.radius).max(1e-12).sqrt();
        Self { body: *body, u, v, c, extent: tan * SPHERE_MARGIN }
    }

    /// Where unit `d` from the eye lands on the paint, `None` off it (behind
    /// the sphere's plane; a ray that meets no point of the ring's
    /// cylinder).
    pub fn uv(&self, d: [f32; 3]) -> Option<[f32; 2]> {
        if !self.body.ring {
            let z = dot(d, self.c);
            if z <= 1e-4 {
                return None;
            }
            let (x, y) = (dot(d, self.u) / z, dot(d, self.v) / z);
            return Some([0.5 + 0.5 * x / self.extent, 0.5 + 0.5 * y / self.extent]);
        }
        // The eye is on the cylinder: the far root of |(t d - C)_perp| = R.
        let (cn, a) = (self.body.centre, self.body.axis);
        let dp = sub(d, scale(a, dot(d, a)));
        let dd = dot(dp, dp);
        if dd < 1e-9 {
            return None;
        }
        let t = 2.0 * dot(dp, cn) / dd;
        if t <= 0.0 {
            return None;
        }
        Some(ring_uv(&self.body, sub(scale(d, t), cn)))
    }

    /// The unit direction from the eye to paint coordinate `uv`; `None` at
    /// the ring's seam under the eye.
    pub fn direction(&self, uv: [f32; 2]) -> Option<[f32; 3]> {
        if !self.body.ring {
            let (x, y) = ((uv[0] * 2.0 - 1.0) * self.extent, (uv[1] * 2.0 - 1.0) * self.extent);
            return Some(unit(add(self.c, add(scale(self.u, x), scale(self.v, y)))));
        }
        let b = &self.body;
        let (e1, e2) = ring_axes(b);
        let theta = (uv[0] - 0.5) * std::f32::consts::TAU;
        let across = (uv[1] * 2.0 - 1.0) * RING_MARGIN * b.half_width;
        let p = add(add(b.centre, scale(add(scale(e1, theta.cos()), scale(e2, theta.sin())), b.radius)), scale(b.axis, across));
        (dot(p, p) > 1e-6 * b.radius * b.radius).then(|| unit(p))
    }
}

/// The ring's in-plane axes: towards its centre from the eye, and round.
fn ring_axes(b: &Placed) -> ([f32; 3], [f32; 3]) {
    let e1 = unit(b.centre);
    (e1, cross(b.axis, e1))
}

/// The paint coordinate of `q`, a point on ring `b` less its centre: round
/// the ring from the far arch (0.5), and across the band.
pub fn ring_uv(b: &Placed, q: [f32; 3]) -> [f32; 2] {
    let (e1, e2) = ring_axes(b);
    let theta = dot(q, e2).atan2(dot(q, e1));
    let across = dot(q, b.axis) / (b.half_width * RING_MARGIN).max(1e-9);
    [theta / std::f32::consts::TAU + 0.5, 0.5 + 0.5 * across]
}

/// The paint coordinate of the point on sphere `b` with unit normal `n` (as
/// the body stands now): the normal taken back to the authored hour
/// (`Placed::frame`, turned with the body), then the gnomonic point of the
/// authored view of it. The shader's `body_paint_uv`.
pub fn sphere_uv(b: &Placed, n: [f32; 3]) -> [f32; 2] {
    let [u, v] = b.frame_now();
    let c = cross(u, v);
    let (r, dist) = (b.radius, b.reach);
    let z = dist + r * dot(n, c);
    let (x, y) = (r * dot(n, u) / z, r * dot(n, v) / z);
    let extent = r / (dist * dist - r * r).max(1e-12).sqrt() * SPHERE_MARGIN;
    [0.5 + 0.5 * x / extent, 0.5 + 0.5 * y / extent]
}

/// Whether unit `d` from the origin passes through triangle `a b c`, and
/// where: the barycentric weights of `b` and `c` (Moller-Trumbore, front
/// and back faces both).
fn through(d: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<(f32, f32)> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = scale(a, -1.0);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    let t = dot(e2, q) / det;
    let eps = 1e-4;
    (u >= -eps && v >= -eps && u + v <= 1.0 + eps && t > 0.0).then_some((u, v))
}

/// Fills the colour of the texels no triangle of the picture reached with
/// their painted neighbours' mean, ring by ring outwards (any left: the
/// painted texels' mean), at alpha 0: nothing is drawn there, and a
/// filtered sample at the picture's edge takes no black fringe.
fn fill(rgba: &mut [u8], painted: &mut [bool], w: u32, h: u32, wraps: bool) {
    let (w, h) = (w as i64, h as i64);
    let mut mean = [0u64; 3];
    let n = painted.iter().filter(|p| **p).count().max(1) as u64;
    for (i, _) in painted.iter().enumerate().filter(|(_, p)| **p) {
        for k in 0..3 {
            mean[k] += u64::from(rgba[i * 4 + k]);
        }
    }
    let mean = mean.map(|s| (s / n) as u8);
    for _ in 0..24 {
        let mut next = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if painted[i] {
                    continue;
                }
                let (mut sum, mut k) = ([0u32; 3], 0u32);
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let (mut nx, ny) = (x + dx, y + dy);
                    if wraps {
                        nx = nx.rem_euclid(w);
                    }
                    if nx < 0 || nx >= w || ny < 0 || ny >= h {
                        continue;
                    }
                    let j = (ny * w + nx) as usize;
                    if painted[j] {
                        for c in 0..3 {
                            sum[c] += u32::from(rgba[j * 4 + c]);
                        }
                        k += 1;
                    }
                }
                if k > 0 {
                    next.push((i, sum.map(|s| (s / k) as u8)));
                }
            }
        }
        if next.is_empty() {
            break;
        }
        for (i, c) in next {
            rgba[i * 4..i * 4 + 4].copy_from_slice(&[c[0], c[1], c[2], 0]);
            painted[i] = true;
        }
    }
    for (i, p) in painted.iter().enumerate() {
        if !p {
            rgba[i * 4..i * 4 + 4].copy_from_slice(&[mean[0], mean[1], mean[2], 0]);
        }
    }
}

/// Level 0 and its box-filtered mips down to 1 texel each way.
fn chain(level0: Vec<u8>, w: u32, h: u32) -> Vec<Vec<u8>> {
    let mut levels = vec![level0];
    let (mut w, mut h) = (w, h);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let last = levels.last().expect("a level");
        let mut out = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1));
                    let i = ((sy * w + sx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += u32::from(last[i + c]);
                    }
                }
                let o = ((y * nw + x) * 4) as usize;
                for c in 0..4 {
                    out[o + c] = (sum[c] / 4) as u8;
                }
            }
        }
        levels.push(out);
        (w, h) = (nw, nh);
    }
    levels
}

/// The paints offered, by their shader's name (last path segment, lower
/// case), newest last; at most [`KEPT`].
static PAINTS: Mutex<Vec<(String, Arc<Paint>)>> = Mutex::new(Vec::new());
static GENERATION: AtomicU64 = AtomicU64::new(1);
/// The paints kept: a few maps' bodies.
const KEPT: usize = 9;

fn leaf(shader: &str) -> String {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase()
}

/// Offers the paint of the sky part whose shader is `shader` (the sky's
/// load bakes it, [`bake`]); a body whose `source` names it wears it.
pub fn offer(shader: &str, paint: Paint) {
    let key = leaf(shader);
    let mut all = PAINTS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(k, _)| *k != key);
    all.push((key, Arc::new(paint)));
    let over = all.len().saturating_sub(KEPT);
    all.drain(..over);
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// The paint offered for `shader`, by its last path segment.
pub fn paint_of(shader: &str) -> Option<Arc<Paint>> {
    let key = leaf(shader);
    PAINTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key).map(|(_, p)| Arc::clone(p))
}

/// The paints the bodies in force wear: the ring's, the spheres' (in body
/// order, a layer each) and each body's layer (-1 none: drawn as a plain
/// lit body), keyed by what they were chosen from.
#[derive(Clone, Debug, Default)]
pub struct Chosen {
    /// Changes whenever a paint is offered or the bodies' sources change.
    pub key: u64,
    pub ring: Option<Arc<Paint>>,
    pub spheres: Vec<Arc<Paint>>,
    /// Per body (`sky_bodies::rows`): the ring's 0 when it is painted, a
    /// sphere's its layer in [`Chosen::spheres`], -1 unpainted.
    pub layers: [i32; MAX_BODIES],
    /// The bodies whose source part has no paint, by source: each is a
    /// named gap, drawn as a plain lit body.
    pub missing: Vec<String>,
}

/// What the bodies in force wear ([`Chosen`]).
pub fn chosen() -> Chosen {
    let sources = sky_bodies::sources();
    let mut key = GENERATION.load(Ordering::Acquire);
    let mut out = Chosen { layers: [-1; MAX_BODIES], ..Default::default() };
    for (i, (kind, source)) in sources.iter().enumerate().take(MAX_BODIES) {
        let Some(source) = source else { continue };
        for b in source.bytes() {
            key = key.wrapping_mul(0x100_0000_01b3).wrapping_add(u64::from(b));
        }
        key = key.wrapping_mul(31).wrapping_add(i as u64);
        let Some(paint) = paint_of(source).filter(|p| p.ring == (*kind == BodyKind::Ring)) else {
            out.missing.push(source.clone());
            continue;
        };
        if paint.ring {
            out.ring = Some(paint);
            out.layers[i] = 0;
        } else {
            out.layers[i] = out.spheres.len() as i32;
            out.spheres.push(paint);
        }
    }
    out.key = key;
    out
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|c| c * k)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = len(v);
    if l > 1e-9 { scale(v, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::sky3d::Body;

    fn dir(yaw: f32, pitch: f32) -> [f32; 3] {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    /// The bodies the survey reads from `parts` (as Studio's `env.sky`
    /// does), placed.
    fn surveyed(shader: &str, picture: &Picture<'_>) -> Placed {
        let part = SurveyPart {
            shader: shader.to_owned(),
            directions: picture.corners.iter().map(|c| c.0).collect(),
            colour: sky3d::picture_stats(picture.rgba).0,
            coverage: sky3d::picture_stats(picture.rgba).1,
            drawn: sky3d::drawn_directions(picture.corners, picture.rgba, picture.width, picture.height),
        };
        let (bodies, said) = sky3d::bodies_from_survey(&[part]);
        assert_eq!(bodies.len(), 1, "{said:?}");
        Placed::of(&bodies[0])
    }

    /// Where unit `d` crosses the painted triangles, as a base map
    /// coordinate.
    fn painted_at(corners: &[([f32; 3], [f32; 2])], d: [f32; 3]) -> Option<[f32; 2]> {
        corners.chunks_exact(3).find_map(|t| {
            let (a, b) = through(d, t[0].0, t[1].0, t[2].0)?;
            Some([0, 1].map(|k| t[0].1[k] * (1.0 - a - b) + t[1].1[k] * a + t[2].1[k] * b))
        })
    }

    fn texel(rgba: &[u8], w: u32, h: u32, uv: [f32; 2]) -> [u8; 4] {
        let x = ((uv[0].rem_euclid(1.0) * w as f32) as u32).min(w - 1);
        let y = ((uv[1].rem_euclid(1.0) * h as f32) as u32).min(h - 1);
        rgba[((y * w + x) * 4) as usize..][..4].try_into().unwrap()
    }

    /// A painted planet (a card holding a disc in four colours, cut out by
    /// alpha) keeps its art on the 3D body: wherever the traced sphere is
    /// seen, its paint is the colour the retail card draws along the same
    /// ray, the authored hour's picture laid on the body.
    #[test]
    fn a_planets_paint_is_the_painted_card_seen_along_each_ray() {
        let c = dir(200.0, 15.0);
        let [u, v] = sky_bodies::sphere_frame(c);
        let half = 10f32.to_radians().tan();
        let at = |s: f32, t: f32| unit(add(c, add(scale(u, s * half), scale(v, t * half))));
        let quad = [(at(-1.0, -1.0), [0.0, 0.0]), (at(1.0, -1.0), [1.0, 0.0]), (at(1.0, 1.0), [1.0, 1.0]), (at(-1.0, 1.0), [0.0, 1.0])];
        let corners = vec![quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]];
        let (w, h) = (64u32, 64u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (s, t) = ((x as f32 + 0.5) / w as f32 - 0.5, (y as f32 + 0.5) / h as f32 - 0.5);
                if s * s + t * t > 0.4 * 0.4 {
                    continue;
                }
                let colour = match (s < 0.0, t < 0.0) {
                    (true, true) => [200, 30, 30],
                    (false, true) => [30, 200, 30],
                    (true, false) => [30, 30, 200],
                    (false, false) => [220, 220, 220],
                };
                rgba[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: w, height: h };
        let shader = r"scenarios\skies\test\shaders\test_planet";
        let paint = bake(shader, &picture).expect("a planet's paint");
        assert!(!paint.ring && paint.width == SPHERE_EDGE && paint.levels.len() > 1);
        let body = surveyed(shader, &picture);
        let (mut same, mut seen) = (0, 0);
        for i in -40..=40 {
            for j in -40..=40 {
                let d = at(i as f32 / 40.0, j as f32 / 40.0);
                let Some(t) = body.hit([0.0; 3], d) else { continue };
                let src = painted_at(&corners, d).expect("on the card");
                let (s, tt) = (src[0] - 0.5, src[1] - 0.5);
                // Away from the quadrants' seams and the cut-out edge.
                if s.abs() < 0.03 || tt.abs() < 0.03 || s * s + tt * tt > 0.36 * 0.36 {
                    continue;
                }
                seen += 1;
                let n = unit(sub(scale(d, t), body.centre));
                let got = paint.at(sphere_uv(&body, n));
                if got[..3] == texel(&rgba, w, h, src)[..3] {
                    same += 1;
                }
            }
        }
        assert!(seen > 500, "{seen}");
        assert!(same * 100 >= seen * 99, "{same} of {seen} as painted");
    }

    /// A painted ring (a band of strips round the arch, striped along it)
    /// keeps its art on the 3D band: where the traced band is seen, its
    /// paint is the stripe the painted strips draw along the same ray.
    #[test]
    fn a_rings_paint_is_the_painted_band_seen_along_each_ray() {
        let truth = Placed::of(&Body { yaw: 30.0, tilt: 5.0, ..Body::of(BodyKind::Ring) });
        let (e1, e2) = ring_axes(&truth);
        let point = |theta: f32, across: f32| -> [f32; 3] {
            let r = add(scale(e1, theta.cos()), scale(e2, theta.sin()));
            unit(add(add(truth.centre, scale(r, truth.radius)), scale(truth.axis, across * truth.half_width)))
        };
        let mut corners = Vec::new();
        let span = 140.0f32;
        let steps = 140;
        for k in 0..steps {
            let (a, b) = ((-span + 2.0 * span * k as f32 / steps as f32).to_radians(), (-span + 2.0 * span * (k + 1) as f32 / steps as f32).to_radians());
            let (ua, ub) = (k as f32 / steps as f32, (k + 1) as f32 / steps as f32);
            let q = [(point(a, -1.0), [ua, 0.0]), (point(b, -1.0), [ub, 0.0]), (point(b, 1.0), [ub, 1.0]), (point(a, 1.0), [ua, 1.0])];
            corners.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        }
        let (w, h) = (256u32, 16u32);
        let colours = [[220u8, 90, 40], [40, 160, 220], [120, 220, 60]];
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let c = colours[(x * 16 / w) as usize % 3];
                rgba[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: w, height: h };
        let shader = r"scenarios\skies\test\shaders\test_ring";
        let paint = bake(shader, &picture).expect("a ring's paint");
        assert!(paint.ring && (paint.width, paint.height) == (RING_ALONG, RING_ACROSS));
        let body = surveyed(shader, &picture);
        let (mut same, mut seen) = (0, 0);
        for k in -110..=110 {
            for a in [-0.4f32, 0.0, 0.4] {
                let d = point((k as f32).to_radians(), a);
                if d[2] < 0.1 {
                    continue;
                }
                let Some(t) = body.hit([0.0; 3], d) else { continue };
                let src = painted_at(&corners, d).expect("on the strips");
                // Away from the stripes' seams.
                let f = (src[0] * 16.0).fract();
                if !(0.1..0.9).contains(&f) {
                    continue;
                }
                seen += 1;
                let got = paint.at(ring_uv(&body, sub(scale(d, t), body.centre)));
                if got[..3] == texel(&rgba, w, h, src)[..3] {
                    same += 1;
                }
            }
        }
        assert!(seen > 300, "{seen}");
        assert!(same * 100 >= seen * 97, "{same} of {seen} as painted");
    }

    /// A part named for no body has no paint, and a body wears only the
    /// paint of its own part, of its own kind.
    #[test]
    fn a_body_wears_only_its_own_parts_paint() {
        let corners = [([1.0, 0.0, 0.0], [0.0, 0.0]), ([1.0, 0.1, 0.0], [1.0, 0.0]), ([1.0, 0.0, 0.1], [0.0, 1.0])];
        let rgba = [255u8; 16];
        let picture = Picture { corners: &corners, rgba: &rgba, width: 2, height: 2 };
        assert!(bake(r"skies\shaders\fog_band", &picture).is_err(), "not a body's part");
        let paint = Paint { ring: false, width: 1, height: 1, levels: vec![vec![1, 2, 3, 255]] };
        offer(r"skies\x\shaders\Paint_Test_Moon", paint.clone());
        assert_eq!(paint_of("skies/other/paint_test_moon").as_deref(), Some(&paint), "by the name's last segment, case aside");
        assert!(paint_of("paint_test_planet").is_none());
    }
}
