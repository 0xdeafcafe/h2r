//! The 3D sky's bodies wear the painted parts as the retail sky draws them
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3b. The painted
//! art on the bodies"). Under the 3D sky the sky draw leaves the painted
//! ring, planet and moon parts out (`sky_bodies::hidden_parts`), and each
//! traced body shades its pixels from its part: once, at the sky's load, a
//! map from a place on the body to the part's triangle there ([`part`]);
//! every frame, the ray the authored view saw that place along, met with
//! that triangle for the part's own texture coordinate (exact,
//! perspective-correct, with the neighbouring pixels' for the gradients),
//! the part's own picture sampled there at full resolution, through the
//! part's own combiner terms ([`Look`]) and blend. Nothing is resampled:
//! the body is as sharp as the original, and its soft painted edges are
//! the picture's.
//!
//! | Body | Map coordinates | Map |
//! |---|---|---|
//! | Ring | round the ring (`u`, the far arch at 0.5, the seam under the eye) by across the band (`v`, [`RING_MARGIN`] half-widths either side) | [`RING_MAP`] |
//! | Planet, moon | the gnomonic plane about the painted disc's centre, out to its card's farthest corner ([`Part::margin`], at least [`SPHERE_MARGIN`] angular radii) either side | [`SPHERE_MAP`] square |
//!
//! The map is laid out in the frame of the painted part's own body
//! (`sky3d::part_body` of its triangles and picture), and read through the
//! drawn body's, so a body moved in Studio or turned by the moon's orbit
//! carries its paint.
//!
//! Every body wears art all over, so a body moved or turned shows no bare
//! side ([`Part::solid`], [`worn_at`]):
//!
//! | Body | Where the original painted it | Elsewhere |
//! |---|---|---|
//! | Ring | exactly as painted, across the solid run round the ring | the solid run repeated round the whole ring, mirrored at each end so the seams are continuous, across-profile kept; the painted band's own art (its faded ends too) over it |
//! | Planet, moon | the painted disc on the hemisphere facing the authored eye, exactly as painted | the back: the same disc mirrored through the limb (the authored view's gnomonic point of each point); turned off the authored view, the face also wears the solid disc stretched to the limb under the painted one, so the painted soft rim crossing the face leaves no gap |
//!
//! Parts are offered by the sky's load (`game-render`
//! `native_objects_glue/sky.rs`) by the part's shader name and found by a
//! body's `source` ([`worn`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use sky_light::sky3d::{self, BodyKind, MAX_BODIES, SurveyPart};

use crate::sky_bodies::{self, Placed};

/// A sphere's map: square, texels. It only names triangles: the picture is
/// read at its own resolution.
pub const SPHERE_MAP: u32 = 256;
/// The ring's map round the ring by across it, texels.
pub const RING_MAP: (u32, u32) = (2048, 32);
/// A sphere's map reaches at least this many angular radii from its
/// centre, so the painted card's soft edge past the traced limb is drawn
/// too; further where its card reaches further ([`Part::margin`]).
pub const SPHERE_MARGIN: f32 = 1.25;
/// The most a sphere's map reaches, angular radii: a card larger than this
/// about its disc is cut there.
pub const SPHERE_MARGIN_MAX: f32 = 4.0;
/// The ring's map reaches this many half-widths either side of the band's
/// middle, so the painted band's soft sides are drawn too.
pub const RING_MARGIN: f32 = 1.25;

/// A sky part's picture as the sky draws it: its triangles' corners, three
/// a triangle (position in the sky model, about the eye; base map
/// coordinate), and its base map, RGBA8, rows down from `v = 0`,
/// coordinates wrapping.
pub struct Picture<'a> {
    pub corners: &'a [([f32; 3], [f32; 2])],
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// The part's own combiner terms for its picture: what its pixel shader
/// does with the sampled picture `p` (`sky_one_alpha_env`'s stage 0 and
/// final combiner: `t3 = p * tint`, colour `t3.rgb * t3.a`, alpha `t3.a`,
/// drawn `one`, one minus source alpha). Its stage-2 environment term
/// adds nothing where its images are the additive defaults (every
/// Coagulation sky part); a part whose term would add is a named gap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The picture stage's combiner constant (`c1` of stage 0), rgba.
    pub tint: [f32; 4],
}

impl Default for Look {
    fn default() -> Self {
        Self { tint: [1.0; 4] }
    }
}

/// One painted part, ready for its body: the frame of its own body, its
/// triangles, the map from a place on the body to the triangle there, its
/// picture with its levels, and its combiner terms.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub frame: Placed,
    /// Each triangle's corners (sky model positions) and base map
    /// coordinates.
    pub triangles: Vec<([[f32; 3]; 3], [[f32; 2]; 3])>,
    /// By map texel, rows down: the triangle there plus one, 0 none.
    pub map: Vec<u32>,
    pub map_size: (u32, u32),
    /// The picture, RGBA8 as the bitmap stores it, level 0 first, each
    /// level half the last.
    pub levels: Vec<Vec<u8>>,
    pub size: (u32, u32),
    pub look: Look,
    /// Where the art is solid, for the body's sides the original never
    /// painted ([`worn_at`]): a ring's run round the map (`u` from, to) the
    /// band is drawn solid over; a sphere's radius on the gnomonic plane
    /// (in [`sphere_uv`]'s units about the centre, 0.5 at the plane's
    /// edge) within which the disc is solid, and 0.
    pub solid: [f32; 2],
    /// A sphere's reach, angular radii from its centre (the body read from
    /// the drawn texels, `sky3d::part_body`): its card's farthest corner,
    /// at least [`SPHERE_MARGIN`], at most [`SPHERE_MARGIN_MAX`]. The
    /// drawn texels of a half-lit moon are its lit side, so its body sits
    /// off the painted disc's middle and the faint dark side reaches past
    /// 1.25 radii; a fixed reach cut it. [`RING_MARGIN`] for a ring.
    pub margin: f32,
}

/// The part whose shader is `shader`, from its `picture` and `look`: `Err`
/// naming why when its name reads as no body (`sky3d::part_kind`), its
/// picture is empty or draws nothing, or no triangle lands on its body.
pub fn part(shader: &str, picture: &Picture<'_>, look: Look) -> Result<Part, String> {
    let kind = sky3d::part_kind(shader).ok_or_else(|| format!("{shader}: not named for a ring, planet or moon"))?;
    let (w, h) = (picture.width, picture.height);
    if w == 0 || h == 0 || picture.rgba.len() < (w * h * 4) as usize || picture.corners.len() < 3 {
        return Err(format!("{shader}: no picture or no triangles"));
    }
    let directions: Vec<([f32; 3], [f32; 2])> = picture.corners.iter().map(|&(p, uv)| (unit(p), uv)).collect();
    let drawn = sky3d::drawn_directions(&directions, picture.rgba, w, h);
    if drawn.is_empty() {
        return Err(format!("{shader}: its picture draws nothing"));
    }
    let (colour, coverage) = sky3d::picture_stats(picture.rgba);
    let survey = SurveyPart { shader: shader.to_owned(), directions: directions.iter().map(|c| c.0).collect(), colour, coverage, drawn };
    let body = Placed::of(&sky3d::part_body(&survey, kind));
    let margin = if body.ring { RING_MARGIN } else { card_reach(&body, &directions) };
    let frame = Frame::of(&body, margin);
    let triangles: Vec<([[f32; 3]; 3], [[f32; 2]; 3])> =
        picture.corners.chunks_exact(3).map(|t| ([t[0].0, t[1].0, t[2].0], [t[0].1, t[1].1, t[2].1])).collect();
    let (mw, mh) = if body.ring { RING_MAP } else { (SPHERE_MAP, SPHERE_MAP) };
    let mut map = vec![0u32; (mw * mh) as usize];
    for (index, (p, _)) in triangles.iter().enumerate() {
        // The triangle's reach in map coordinates, from a grid over it (the
        // mapping curves, so the corners alone can miss a bulge).
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        const N: usize = 6;
        for i in 0..=N {
            for j in 0..=N - i {
                let (a, b) = (i as f32 / N as f32, j as f32 / N as f32);
                let d = unit([0, 1, 2].map(|k| p[0][k] * (1.0 - a - b) + p[1][k] * a + p[2][k] * b));
                let Some(uv) = frame.uv(d) else { continue };
                for k in 0..2 {
                    lo[k] = lo[k].min(uv[k]);
                    hi[k] = hi[k].max(uv[k]);
                }
            }
        }
        // Nothing on the map, or (a ring's) across its seam under the eye.
        if lo[0] > hi[0] || (body.ring && hi[0] - lo[0] > 0.5) {
            continue;
        }
        let span = |lo: f32, hi: f32, n: u32| {
            let a = ((lo * n as f32).floor() as i64 - 1).clamp(0, i64::from(n) - 1) as u32;
            let b = ((hi * n as f32).ceil() as i64 + 1).clamp(0, i64::from(n) - 1) as u32;
            a..=b
        };
        for y in span(lo[1], hi[1], mh) {
            for x in span(lo[0], hi[0], mw) {
                let at = (y * mw + x) as usize;
                if map[at] != 0 {
                    continue;
                }
                let uv = [(x as f32 + 0.5) / mw as f32, (y as f32 + 0.5) / mh as f32];
                let Some(d) = frame.direction(uv) else { continue };
                if through(d, p[0], p[1], p[2]).is_some() {
                    map[at] = index as u32 + 1;
                }
            }
        }
    }
    if map.iter().all(|&t| t == 0) {
        return Err(format!("{shader}: none of its triangles lands on its body"));
    }
    let (big, bw, bh) = upscale(&picture.rgba[..(w * h * 4) as usize], w, h);
    let mut part = Part { frame: body, triangles, map, map_size: (mw, mh), levels: chain(big, bw, bh), size: (bw, bh), look, solid: [0.0; 2], margin };
    part.solid = solid_reach(&part);
    Ok(part)
}

/// How far sphere `body`'s card reaches ([`Part::margin`]): its farthest
/// corner on the gnomonic plane about the body's centre, in angular radii,
/// with a fiftieth to spare.
fn card_reach(body: &Placed, corners: &[([f32; 3], [f32; 2])]) -> f32 {
    let plane = Frame::of(body, 1.0);
    let mut far = 0.0f32;
    for &(d, _) in corners {
        // A corner behind the plane: the card is wider than any reach.
        let Some(uv) = plane.uv(d) else { return SPHERE_MARGIN_MAX };
        let (x, y) = (uv[0] * 2.0 - 1.0, uv[1] * 2.0 - 1.0);
        far = far.max((x * x + y * y).sqrt());
    }
    (far * 1.02).clamp(SPHERE_MARGIN, SPHERE_MARGIN_MAX)
}

/// Where `part`'s art is solid ([`Part::solid`]): the longest run of map
/// columns whose band (a ring's middle, within its half-width) is at least
/// within a twentieth of as covered as the best; or the radius out to which every ring of
/// the disc is.
fn solid_reach(part: &Part) -> [f32; 2] {
    let alpha = |uv: [f32; 2]| part.read(uv).map_or(0.0, |p| p[3]);
    if part.frame.ring {
        let (mw, _) = part.map_size;
        let rows = 8;
        let band = 0.5 / RING_MARGIN;
        let cover: Vec<f32> = (0..mw)
            .map(|x| {
                let u = (x as f32 + 0.5) / mw as f32;
                (0..rows).map(|j| alpha([u, 0.5 + band * ((j as f32 + 0.5) / rows as f32 * 2.0 - 1.0)])).sum::<f32>() / rows as f32
            })
            .collect();
        let best = cover.iter().copied().fold(0.0, f32::max);
        let (mut run, mut longest) = (None::<usize>, (0usize, 0usize));
        for (x, &c) in cover.iter().chain([&0.0]).enumerate() {
            match (c >= 0.95 * best && best > 0.0, run) {
                (true, None) => run = Some(x),
                (false, Some(from)) => {
                    if x - from > longest.1 - longest.0 {
                        longest = (from, x);
                    }
                    run = None;
                }
                _ => {}
            }
        }
        return [longest.0 as f32 / mw as f32, longest.1 as f32 / mw as f32];
    }
    // Rings of the disc out to the limb (0.5 / margin of the plane).
    let limb = 0.5 / part.margin;
    let (bins, round) = (32, 48);
    let cover: Vec<f32> = (0..bins)
        .map(|b| {
            let r = (b as f32 + 0.5) / bins as f32 * limb;
            (0..round)
                .map(|k| {
                    let a = k as f32 / round as f32 * std::f32::consts::TAU;
                    alpha([0.5 + r * a.cos(), 0.5 + r * a.sin()])
                })
                .sum::<f32>()
                / round as f32
        })
        .collect();
    let best = cover.iter().copied().fold(0.0, f32::max);
    // Out to the last ring's middle that is solid all round.
    let first_thin = cover.iter().position(|&c| c < 0.95 * best).unwrap_or(bins);
    [((first_thin as f32 - 0.5).max(0.5) / bins as f32 * limb), 0.0]
}

impl Part {
    /// The base map coordinate where the original sky drew map coordinate
    /// `uv`: the triangle the map names there (or a neighbour's) met along
    /// the ray the authored view saw it by ([`Frame::direction`]). `None`
    /// where nothing was drawn. The shader's `paint_read`.
    pub fn st(&self, uv: [f32; 2]) -> Option<[f32; 2]> {
        let d = Frame::of(&self.frame, self.margin).direction(uv)?;
        let (w, h) = self.map_size;
        let (x, y) = ((uv[0] * w as f32).floor() as i64, (uv[1] * h as f32).floor() as i64);
        for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (mut x, y) = (x + dx, y + dy);
            if self.frame.ring {
                x = x.rem_euclid(i64::from(w));
            }
            if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
                continue;
            }
            let t = self.map[(y * i64::from(w) + x) as usize];
            if t == 0 {
                continue;
            }
            let (p, st) = self.triangles[t as usize - 1];
            if let Some((a, b)) = through(d, p[0], p[1], p[2]) {
                return Some([0, 1].map(|k| st[0][k] * (1.0 - a - b) + st[1][k] * a + st[2][k] * b));
            }
        }
        None
    }

    /// The picture (level 0, nearest, wrapping) through the part's
    /// combiner tint where the original sky drew map coordinate `uv`:
    /// straight rgba, 0 to 1. `None` where nothing was drawn.
    pub fn read(&self, uv: [f32; 2]) -> Option<[f32; 4]> {
        let st = self.st(uv)?;
        let (w, h) = self.size;
        let x = ((st[0] * w as f32).floor() as i64).rem_euclid(i64::from(w)) as usize;
        let y = ((st[1] * h as f32).floor() as i64).rem_euclid(i64::from(h)) as usize;
        let texel = &self.levels[0][(y * w as usize + x) * 4..][..4];
        Some(std::array::from_fn(|c| f32::from(texel[c]) / 255.0 * self.look.tint[c]))
    }
}

/// Where a ring reads its art round the map at `u` ([`Part::solid`] the
/// solid run): `u` itself within the run; elsewhere the run repeated round
/// the whole ring, mirrored at each end, so every place reads solid band
/// and every seam is continuous. The shader's `paint_around`.
pub fn ring_around(u: f32, solid: [f32; 2]) -> f32 {
    if (solid[0]..=solid[1]).contains(&u) {
        return u;
    }
    let l = (solid[1] - solid[0]).max(1e-6);
    let w = (u - solid[0]) / l;
    let m = 1.0 - (2.0 * (w * 0.5).rem_euclid(1.0) - 1.0).abs();
    solid[0] + l * m
}

/// Where a sphere turned off its authored view reads its solid art under
/// map coordinate `uv` ([`Part::solid`]'s radius, its map reaching
/// `margin` radii): the disc out to the limb taken onto the solid disc.
/// The shader's `paint_fill`.
pub fn sphere_fill(uv: [f32; 2], solid: f32, margin: f32) -> [f32; 2] {
    let k = solid * margin / 0.5;
    [0.5 + (uv[0] - 0.5) * k, 0.5 + (uv[1] - 0.5) * k]
}

/// `top` (straight rgba) over `under`, premultiplied.
fn over(top: [f32; 4], under: [f32; 4]) -> [f32; 4] {
    let a = top[3] + (1.0 - top[3]) * under[3];
    let mut out = [0.0, 0.0, 0.0, a];
    for c in 0..3 {
        out[c] = top[c] * top[3] + (1.0 - top[3]) * under[c] * under[3];
    }
    out
}

/// What `part` puts at map coordinate `uv` of its body, premultiplied
/// (the shader's `paint_layer` before the light): a ring's painted band
/// over the solid run round it ([`ring_around`]) away from the run; a
/// sphere's painted disc over, by `turned` (0 at the authored view, 1
/// turned off it), its solid disc ([`sphere_fill`]) where `on_body`.
pub fn worn_at(part: &Part, uv: [f32; 2], turned: f32, on_body: bool) -> [f32; 4] {
    let exact = part.read(uv).unwrap_or([0.0; 4]);
    let under = if part.frame.ring {
        if (part.solid[0]..=part.solid[1]).contains(&uv[0]) {
            [0.0; 4]
        } else {
            part.read([ring_around(uv[0], part.solid), uv[1]]).unwrap_or([0.0; 4])
        }
    } else if on_body && turned > 0.0 {
        let fill = part.read(sphere_fill(uv, part.solid[0], part.margin)).unwrap_or([0.0; 4]);
        [fill[0], fill[1], fill[2], fill[3] * turned]
    } else {
        [0.0; 4]
    };
    over(exact, under)
}

/// The map coordinates of a body: where a direction from the eye lands on
/// it ([`Frame::uv`]) and back ([`Frame::direction`]); the shader's
/// `paint_place` is the same for a point on the traced body.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    body: Placed,
    /// A sphere's gnomonic plane: right, up, centre (unit); the plane's
    /// half-extent, [`sphere_extent`] of its margin.
    u: [f32; 3],
    v: [f32; 3],
    c: [f32; 3],
    extent: f32,
}

impl Frame {
    /// `body`'s map, a sphere's reaching `margin` angular radii from its
    /// centre ([`Part::margin`]; a ring's reach is [`RING_MARGIN`]).
    pub fn of(body: &Placed, margin: f32) -> Self {
        let c = unit(body.centre);
        let [u, v] = sky_bodies::sphere_frame(c);
        let dist = len(body.centre);
        let tan = body.radius / (dist * dist - body.radius * body.radius).max(1e-12).sqrt();
        Self { body: *body, u, v, c, extent: tan * margin }
    }

    /// Where unit `d` from the eye lands on the map, `None` off it (behind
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

    /// The unit direction from the eye to map coordinate `uv`; `None` at the
    /// ring's seam under the eye.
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

/// A sphere's gnomonic half-extent: `tan` of its angular radius at the
/// authored hour, times its map's reach `margin` ([`Part::margin`]).
pub fn sphere_extent(b: &Placed, margin: f32) -> f32 {
    b.radius / (b.reach * b.reach - b.radius * b.radius).max(1e-12).sqrt() * margin
}

/// The ring's in-plane axes: towards its centre from the eye, and round.
fn ring_axes(b: &Placed) -> ([f32; 3], [f32; 3]) {
    let e1 = unit(b.centre);
    (e1, cross(b.axis, e1))
}

/// The map coordinate of `q`, a point on ring `b` less its centre: round
/// the ring from the far arch (0.5), and across the band.
pub fn ring_uv(b: &Placed, q: [f32; 3]) -> [f32; 2] {
    let (e1, e2) = ring_axes(b);
    let theta = dot(q, e2).atan2(dot(q, e1));
    let across = dot(q, b.axis) / (b.half_width * RING_MARGIN).max(1e-9);
    [theta / std::f32::consts::TAU + 0.5, 0.5 + 0.5 * across]
}

/// The map coordinate of the point on sphere `b` with normal `n` (as the
/// body stands now; past the limb, the closest approach's offset from the
/// centre in radii): the normal taken back to the authored hour
/// (`Placed::frame`, turned with the body), then the gnomonic point of the
/// authored view of it, on a map reaching `margin` radii. The shader's
/// `paint_place`.
pub fn sphere_uv(b: &Placed, n: [f32; 3], margin: f32) -> [f32; 2] {
    let [u, v] = b.frame_now();
    let c = cross(u, v);
    let (r, dist) = (b.radius, b.reach);
    let z = dist + r * dot(n, c);
    let (x, y) = (r * dot(n, u) / z, r * dot(n, v) / z);
    let extent = sphere_extent(b, margin);
    [0.5 + 0.5 * x / extent, 0.5 + 0.5 * y / extent]
}

/// The direction from the eye the part's picture of `q` (a point on ring
/// `b` less its centre) was drawn along: the point at the same place round
/// and across the painted ring `part`. The shader's `paint_seen`.
pub fn ring_direction(b: &Placed, part: &Placed, q: [f32; 3]) -> [f32; 3] {
    let (e1, e2) = ring_axes(b);
    let theta = dot(q, e2).atan2(dot(q, e1));
    let across = dot(q, b.axis) / b.half_width.max(1e-9);
    let (p1, p2) = ring_axes(part);
    let round = add(scale(p1, theta.cos()), scale(p2, theta.sin()));
    unit(add(add(part.centre, scale(round, part.radius)), scale(part.axis, across * part.half_width)))
}

/// Whether unit `d` from the origin passes through triangle `a b c`, and
/// where: the barycentric weights of `b` and `c` (Moller-Trumbore, front
/// and back faces both). The shader's `tri_bary`.
pub fn through(d: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<(f32, f32)> {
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

/// The upscale's factor: at most this many times each way.
pub const UPSCALE: u32 = 4;
/// The upscale's cap on the long side, texels.
pub const UPSCALE_EDGE: u32 = 2048;
/// How strongly the picture's own finer detail is laid over the upscale,
/// of its local contrast.
const DETAIL: f32 = 0.12;

/// The part's picture `rgba` (`w` by `h`, wrapping) upscaled for the 3D
/// body: [`UPSCALE`] times each way, the long side at most
/// [`UPSCALE_EDGE`] (and never less than the picture). Classical and
/// deterministic, nothing learned or generated: Lanczos-3 on the
/// premultiplied picture, clamped to the four nearest source texels so an
/// edge stays sharp without ringing (as AMD's EASU does), then the
/// picture's own detail (its luminance less its 3x3 blur) an octave finer,
/// [`DETAIL`] strong, where the picture is drawn. The original sky never
/// reads it: it draws the retail bitmap.
pub fn upscale(rgba: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let f = UPSCALE.min(UPSCALE_EDGE / w.max(h).max(1)).max(1);
    if f == 1 {
        return (rgba.to_vec(), w, h);
    }
    let (wi, hi) = (w as i64, h as i64);
    let at = |x: i64, y: i64| ((y.rem_euclid(hi) * wi + x.rem_euclid(wi)) * 4) as usize;
    // Premultiplied, 0..1.
    let src: Vec<[f32; 4]> = (0..(w * h) as usize)
        .map(|i| {
            let a = f32::from(rgba[i * 4 + 3]) / 255.0;
            let c = |k: usize| f32::from(rgba[i * 4 + k]) / 255.0 * a;
            [c(0), c(1), c(2), a]
        })
        .collect();
    let px = |x: i64, y: i64| src[at(x, y) / 4];
    let lanczos = |x: f32| {
        if x.abs() < 1e-6 {
            1.0
        } else if x.abs() >= 3.0 {
            0.0
        } else {
            let p = std::f32::consts::PI * x;
            3.0 * p.sin() * (p / 3.0).sin() / (p * p)
        }
    };
    let weights = |t: f32| {
        // Taps at floor(t) - 2 ..= floor(t) + 3 about source position t.
        let base = t.floor();
        let w: [f32; 6] = std::array::from_fn(|k| lanczos(t - (base + k as f32 - 2.0)));
        let sum: f32 = w.iter().sum();
        (base as i64 - 2, w.map(|v| v / sum))
    };
    let (ow, oh) = (w * f, h * f);
    // Across, then down; the source texel centres at (i + 0.5).
    let mut rows = vec![[0f32; 4]; (ow * h) as usize];
    for y in 0..hi {
        for x in 0..ow {
            let (x0, k) = weights((x as f32 + 0.5) / f as f32 - 0.5);
            let mut sum = [0f32; 4];
            for (j, wk) in k.iter().enumerate() {
                let p = px(x0 + j as i64, y);
                (0..4).for_each(|c| sum[c] += wk * p[c]);
            }
            rows[(y as u32 * ow + x) as usize] = sum;
        }
    }
    // The picture's own detail: luminance less its 3x3 blur.
    let lum = |p: [f32; 4]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let detail: Vec<f32> = (0..hi)
        .flat_map(|y| (0..wi).map(move |x| (x, y)))
        .map(|(x, y)| {
            let blur: f32 = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))).map(|(dx, dy)| lum(px(x + dx, y + dy))).sum::<f32>() / 9.0;
            lum(px(x, y)) - blur
        })
        .collect();
    let detail_at = |u: f32, v: f32| {
        // Bilinear, wrapping, in source texels.
        let (x, y) = (u - 0.5, v - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let d = |dx: i64, dy: i64| detail[at(x0 as i64 + dx, y0 as i64 + dy) / 4];
        (d(0, 0) * (1.0 - fx) + d(1, 0) * fx) * (1.0 - fy) + (d(0, 1) * (1.0 - fx) + d(1, 1) * fx) * fy
    };
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh {
        let (y0, k) = weights((y as f32 + 0.5) / f as f32 - 0.5);
        for x in 0..ow {
            let mut sum = [0f32; 4];
            for (j, wk) in k.iter().enumerate() {
                let p = rows[((y0 + j as i64).rem_euclid(hi) as u32 * ow + x) as usize];
                (0..4).for_each(|c| sum[c] += wk * p[c]);
            }
            // Clamped to the four nearest source texels: no ringing.
            let (sx, sy) = ((x as f32 + 0.5) / f as f32 - 0.5, (y as f32 + 0.5) / f as f32 - 0.5);
            let (nx, ny) = (sx.floor() as i64, sy.floor() as i64);
            let near = [px(nx, ny), px(nx + 1, ny), px(nx, ny + 1), px(nx + 1, ny + 1)];
            for c in 0..4 {
                let lo = near.iter().map(|p| p[c]).fold(f32::MAX, f32::min);
                let hi = near.iter().map(|p| p[c]).fold(f32::MIN, f32::max);
                sum[c] = sum[c].clamp(lo, hi);
            }
            // The finer octave: the picture's detail at twice its frequency.
            let (u, v) = ((x as f32 + 0.5) / f as f32 * 2.0, (y as f32 + 0.5) / f as f32 * 2.0);
            let fine = DETAIL * detail_at(u, v);
            let a = sum[3];
            let o = ((y * ow + x) * 4) as usize;
            for c in 0..3 {
                let straight = if a > 1e-5 { (sum[c] / a + fine).clamp(0.0, 1.0) } else { 0.0 };
                out[o + c] = (straight * 255.0).round() as u8;
            }
            out[o + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    (out, ow, oh)
}

/// Level 0 and its box-filtered levels down to 1 texel each way.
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

/// The parts offered, by their shader's name (last path segment, lower
/// case), newest last; at most [`KEPT`].
static PARTS: Mutex<Vec<(String, Arc<Part>)>> = Mutex::new(Vec::new());
static GENERATION: AtomicU64 = AtomicU64::new(1);
/// The parts kept: a few maps' bodies.
const KEPT: usize = 9;

fn leaf(shader: &str) -> String {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase()
}

/// Offers the part whose shader is `shader` (the sky's load reads it,
/// [`part`]); a body whose `source` names it wears it.
pub fn offer(shader: &str, part: Part) {
    let key = leaf(shader);
    let mut all = PARTS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(k, _)| *k != key);
    all.push((key, Arc::new(part)));
    let over = all.len().saturating_sub(KEPT);
    all.drain(..over);
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// The part offered for `shader`, by its last path segment.
pub fn part_of(shader: &str) -> Option<Arc<Part>> {
    let key = leaf(shader);
    PARTS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key).map(|(_, p)| Arc::clone(p))
}

/// What one body's rows carry of its part (`sky_bodies::rows`): the part's
/// own body, its combiner terms and where its map starts among the bodies'
/// maps on the GPU (`volumes_gpu`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wear {
    pub part: Placed,
    pub look: Look,
    pub map: u32,
    /// [`Part::solid`].
    pub solid: [f32; 2],
    /// [`Part::margin`].
    pub margin: f32,
}

/// The parts the bodies in force wear, keyed by what they were chosen from.
#[derive(Clone, Debug, Default)]
pub struct Worn {
    /// Changes whenever a part is offered or the bodies' sources change.
    pub key: u64,
    /// By body (`sky_bodies::sources` order): `None` drawn plain.
    pub parts: [Option<Arc<Part>>; MAX_BODIES],
    /// The bodies whose source part has none, by source: each is a named
    /// gap, drawn as a plain lit body.
    pub missing: Vec<String>,
}

/// What the bodies in force wear ([`worn_of`] of `sky_bodies::sources`).
pub fn worn() -> Worn {
    worn_of(&sky_bodies::sources())
}

/// The parts bodies of `sources` (kind and source part, body order) wear:
/// each its source's, of its own kind.
pub fn worn_of(sources: &[(BodyKind, Option<String>)]) -> Worn {
    let mut key = GENERATION.load(Ordering::Acquire);
    let mut out = Worn::default();
    for (i, (kind, source)) in sources.iter().enumerate().take(MAX_BODIES) {
        let Some(source) = source else { continue };
        for b in source.bytes() {
            key = key.wrapping_mul(0x100_0000_01b3).wrapping_add(u64::from(b));
        }
        key = key.wrapping_mul(31).wrapping_add(i as u64);
        match part_of(source).filter(|p| p.frame.ring == (*kind == BodyKind::Ring)) {
            Some(p) => out.parts[i] = Some(p),
            None => out.missing.push(source.clone()),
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

    /// The base map coordinate the shader reads for a ray: the map's
    /// triangle (or a neighbour's, as `paint_triangle` looks) met along `d`.
    fn read(part: &Part, uv: [f32; 2], d: [f32; 3]) -> Option<[f32; 2]> {
        let (w, h) = part.map_size;
        let (x, y) = ((uv[0] * w as f32).floor() as i64, (uv[1] * h as f32).floor() as i64);
        for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (x, y) = (x + dx, y + dy);
            if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
                continue;
            }
            let t = part.map[(y * i64::from(w) + x) as usize];
            if t == 0 {
                continue;
            }
            let (p, st) = part.triangles[t as usize - 1];
            if let Some((a, b)) = through(d, p[0], p[1], p[2]) {
                return Some([0, 1].map(|k| st[0][k] * (1.0 - a - b) + st[1][k] * a + st[2][k] * b));
            }
        }
        None
    }

    /// A painted planet (a card at three times the dome's radius holding a
    /// disc, cut out by alpha) is read exactly: wherever the traced sphere
    /// and its margin are seen, the base map coordinate read is the card's
    /// along the same ray.
    #[test]
    fn a_planets_rays_read_the_cards_own_coordinates() {
        let c = dir(200.0, 15.0);
        let [u, v] = sky_bodies::sphere_frame(c);
        let half = 10f32.to_radians().tan();
        let at = |s: f32, t: f32| scale(add(c, add(scale(u, s * half), scale(v, t * half))), 3.0);
        let quad = [(at(-1.0, -1.0), [0.0, 0.0]), (at(1.0, -1.0), [1.0, 0.0]), (at(1.0, 1.0), [1.0, 1.0]), (at(-1.0, 1.0), [0.0, 1.0])];
        let corners = vec![quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]];
        let (w, h) = (64u32, 64u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (s, t) = ((x as f32 + 0.5) / w as f32 - 0.5, (y as f32 + 0.5) / h as f32 - 0.5);
                if s * s + t * t <= 0.4 * 0.4 {
                    rgba[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[200, 200, 200, 255]);
                }
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: w, height: h };
        let part = part(r"scenarios\skies\test\shaders\test_planet", &picture, Look::default()).expect("a planet's part");
        assert!(!part.frame.ring && part.size == (256, 256) && part.levels.len() == 9 && part.triangles.len() == 2);
        // The card's corners are 1.25 times the disc's radius off its
        // middle along each side, so the map reaches past 1.25 radii.
        assert!((part.margin - 1.25 * 2f32.sqrt() * 1.02).abs() < 0.06, "the card's corner: {}", part.margin);
        let frame = Frame::of(&part.frame, part.margin);
        let (mut seen, mut off) = (0, 0);
        for i in -50i32..=50 {
            for j in -50i32..=50 {
                let d = unit(add(c, add(scale(u, i as f32 / 40.0 * half), scale(v, j as f32 / 40.0 * half))));
                let Some(uv) = frame.uv(d) else { continue };
                if !(0.0..1.0).contains(&uv[0]) || !(0.0..1.0).contains(&uv[1]) {
                    continue;
                }
                let on_card = i.abs() < 40 && j.abs() < 40;
                match read(&part, uv, d) {
                    Some(st) => {
                        let want = [0.5 + 0.5 * i as f32 / 40.0, 0.5 + 0.5 * j as f32 / 40.0];
                        assert!((st[0] - want[0]).abs() < 1e-3 && (st[1] - want[1]).abs() < 1e-3, "{st:?} vs {want:?}");
                        seen += 1;
                    }
                    None => {
                        assert!(!on_card || i.abs() == 40 || j.abs() == 40, "a ray on the card reads nothing: {i} {j}");
                        off += 1;
                    }
                }
            }
        }
        // The map reaches the card's corners: a ray on the map off the card
        // reads nothing, and one that read the wrong place would have
        // failed the coordinate check.
        assert!(seen > 2000, "{seen} read, {off} on the map read nothing");
    }

    /// The sphere's map coordinate of a ray past the limb carries on from
    /// the limb's: the painted card's soft edge past the traced disc is read
    /// where it was drawn.
    #[test]
    fn past_the_limb_the_map_carries_on_from_the_limb() {
        let b = Placed::of(&Body { yaw: 40.0, pitch: 20.0, ..Body::of(BodyKind::Planet) });
        let frame = Frame::of(&b, SPHERE_MARGIN);
        let c = unit(b.centre);
        let [u, _] = sky_bodies::sphere_frame(c);
        for k in [0.5f32, 0.99, 1.1, 1.2] {
            // The closest approach `k` radii off the centre, towards `u`.
            let off = scale(u, k * b.radius);
            let d = unit(add(b.centre, off));
            let s = scale(sub(scale(d, dot(d, b.centre)), b.centre), 1.0 / b.radius);
            let n = if k < 1.0 {
                let t = b.hit([0.0; 3], d).expect("on the disc");
                scale(sub(scale(d, t), b.centre), 1.0 / b.radius)
            } else {
                s
            };
            let got = sphere_uv(&b, n, SPHERE_MARGIN);
            let want = frame.uv(d).unwrap();
            assert!((got[0] - want[0]).abs() < 1e-3 && (got[1] - want[1]).abs() < 1e-3, "{k}: {got:?} vs {want:?}");
        }
    }

    /// An unmoved ring reads its part along the ray it is seen by; a ring
    /// moved in Studio reads the painted ring at the same place round and
    /// across it.
    #[test]
    fn a_ring_reads_the_painted_ring_at_the_same_place_round_and_across() {
        let b = Placed::of(&Body { yaw: 30.0, tilt: 5.0, ..Body::of(BodyKind::Ring) });
        let (e1, e2) = ring_axes(&b);
        for k in -10..=10 {
            for across in [-1.2f32, 0.0, 0.6] {
                let theta = (k as f32 * 12.0).to_radians();
                let q = add(scale(add(scale(e1, theta.cos()), scale(e2, theta.sin())), b.radius), scale(b.axis, across * b.half_width));
                let d = ring_direction(&b, &b, q);
                let want = unit(add(b.centre, q));
                assert!((0..3).all(|i| (d[i] - want[i]).abs() < 1e-4), "{d:?} vs {want:?}");
            }
        }
        // Moved: a place 150 degrees round from the far arch, half a
        // half-width across (the near arch at 180 degrees is the eye).
        let moved = Placed::of(&Body { yaw: 70.0, tilt: 5.0, ..Body::of(BodyKind::Ring) });
        let theta = 150f32.to_radians();
        let q = add(scale(add(scale(e1, theta.cos()), scale(e2, theta.sin())), b.radius), scale(b.axis, 0.5 * b.half_width));
        let (p1, p2) = ring_axes(&moved);
        let round = add(scale(p1, theta.cos()), scale(p2, theta.sin()));
        let want = unit(add(add(moved.centre, scale(round, moved.radius)), scale(moved.axis, 0.5 * moved.half_width)));
        let d = ring_direction(&b, &moved, q);
        assert!((0..3).all(|i| (d[i] - want[i]).abs() < 1e-4), "the moved ring's same place: {d:?} vs {want:?}");
    }

    /// A ring part painted over a third of the round only (a band opaque
    /// in its middle, fading at its ends): at the authored pose it reads
    /// exactly as painted across its solid run, and everywhere round the
    /// whole ring and across the band it reads solid art, the seams
    /// continuous.
    #[test]
    fn a_ring_wears_art_all_round() {
        let b = Placed::of(&Body { yaw: 30.0, tilt: 5.0, ..Body::of(BodyKind::Ring) });
        let (e1, e2) = ring_axes(&b);
        // A strip of quads round 120 degrees of the ring, either side of
        // the far arch, half-width across; picture u round, v across.
        let point = |theta: f32, across: f32| add(add(b.centre, scale(add(scale(e1, theta.cos()), scale(e2, theta.sin())), b.radius)), scale(b.axis, across * b.half_width));
        let mut corners = Vec::new();
        let n = 24;
        for k in 0..n {
            let (t0, t1) = ((-60.0 + 120.0 * k as f32 / n as f32).to_radians(), (-60.0 + 120.0 * (k + 1) as f32 / n as f32).to_radians());
            let (s0, s1) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
            let q = [(point(t0, -1.0), [s0, 0.0]), (point(t1, -1.0), [s1, 0.0]), (point(t1, 1.0), [s1, 1.0]), (point(t0, 1.0), [s0, 1.0])];
            corners.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        }
        let (w, h) = (64u32, 16u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                // Fading over the last eighth at either end; a stripe a
                // quarter of the way round, so a mirror shows.
                let u = (x as f32 + 0.5) / w as f32;
                let a = (u.min(1.0 - u) * 8.0).min(1.0);
                let red = if (0.2..0.3).contains(&u) { 250 } else { 120 };
                rgba[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[red, 140, 160, (a * 255.0) as u8]);
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: w, height: h };
        let part = part(r"scenarios\skies\test\shaders\test_ring", &picture, Look::default()).expect("a ring's part");
        assert!(part.frame.ring);
        let [u0, u1] = part.solid;
        assert!(u0 > 0.3 && u1 < 0.7 && u1 - u0 > 0.2, "the solid run within the painted third: {:?}", part.solid);
        let band = 0.5 / RING_MARGIN;
        for i in 0..400 {
            let u = (i as f32 + 0.5) / 400.0;
            for j in [-0.7f32, 0.0, 0.7] {
                let uv = [u, 0.5 + band * j];
                let got = worn_at(&part, uv, 0.0, true);
                assert!(got[3] > 0.9, "art at {uv:?}: {got:?}");
                if (u0..=u1).contains(&u) {
                    let want = part.read(uv).expect("painted");
                    let want = [want[0] * want[3], want[1] * want[3], want[2] * want[3], want[3]];
                    assert_eq!(got, want, "as painted in the run at {uv:?}");
                }
            }
        }
        // The seams: either side of each end of the run reads alike.
        for end in [u0, u1] {
            let (a, c) = (ring_around(end - 1e-4, part.solid), ring_around(end + 1e-4, part.solid));
            assert!((a - c).abs() < 1e-3, "continuous at {end}: {a} {c}");
        }
    }

    /// A sphere turned off its authored view wears art over all of it:
    /// every point of the body, front and back, reads solid art (the back
    /// the disc mirrored through the limb); at the authored view the face
    /// reads exactly as painted, soft rim and all.
    #[test]
    fn a_turned_sphere_wears_art_all_over() {
        let c = dir(200.0, 15.0);
        let [u, v] = sky_bodies::sphere_frame(c);
        let half = 6f32.to_radians().tan();
        let at = |s: f32, t: f32| scale(add(c, add(scale(u, s * half), scale(v, t * half))), 3.0);
        let quad = [(at(-1.0, -1.0), [0.0, 0.0]), (at(1.0, -1.0), [1.0, 0.0]), (at(1.0, 1.0), [1.0, 1.0]), (at(-1.0, 1.0), [0.0, 1.0])];
        let corners = vec![quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]];
        // A disc, solid to 0.3 of the card, its rim fading to 0.4.
        let (w, h) = (64u32, 64u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (s, t) = ((x as f32 + 0.5) / w as f32 - 0.5, (y as f32 + 0.5) / h as f32 - 0.5);
                let r = (s * s + t * t).sqrt();
                let a = ((0.4 - r) / 0.1).clamp(0.0, 1.0);
                rgba[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[180, (100.0 + 300.0 * s.abs()) as u8, 90, (a * 255.0) as u8]);
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: w, height: h };
        let part = part(r"scenarios\skies\test\shaders\test_planet", &picture, Look::default()).expect("a planet's part");
        assert!(part.solid[0] > 0.1 && part.solid[0] < 0.5 / part.margin, "solid within the limb: {:?}", part.solid);
        let b = part.frame;
        // Turned half round: every point of the sphere, front and back.
        let mut seen = 0;
        for i in 0..36 {
            for j in 1..18 {
                let (yaw, pitch) = ((i * 10) as f32, (j * 10) as f32 - 90.0);
                let n = dir(yaw, pitch);
                let got = worn_at(&part, sphere_uv(&b, n, part.margin), 1.0, true);
                assert!(got[3] > 0.9, "art at {n:?}: {got:?}");
                seen += 1;
            }
        }
        assert!(seen > 500);
        // The authored view: the face as painted, its soft rim soft.
        let mut soft = 0;
        for i in 0..50 {
            let uv = [0.5 + 0.4 * i as f32 / 50.0, 0.5];
            let exact = part.read(uv).unwrap_or([0.0; 4]);
            let got = worn_at(&part, uv, 0.0, true);
            assert_eq!(got, [exact[0] * exact[3], exact[1] * exact[3], exact[2] * exact[3], exact[3]]);
            soft += usize::from(got[3] > 0.05 && got[3] < 0.95);
        }
        assert!(soft > 0, "the painted rim is soft at the authored view");
    }

    /// The shader's copies of the maps' sizes and margins and the rows'
    /// stride are these.
    #[test]
    fn the_shader_reads_the_maps_as_laid_out() {
        let wgsl = include_str!("volumes.wgsl");
        for line in [
            format!("const PAINT_RING_MARGIN: f32 = {RING_MARGIN:?};"),
            format!("const PAINT_SPHERE_MAP: u32 = {SPHERE_MAP}u;"),
            format!("const PAINT_RING_MAP: vec2u = vec2u({}u, {}u);", RING_MAP.0, RING_MAP.1),
            format!("return apply.bodies[{}u + {}u * i + k];", sky_bodies::HEADER_ROWS, sky_bodies::BODY_ROWS),
            format!("bodies: array<vec4f, {}>,", sky_bodies::ROWS),
        ] {
            assert!(wgsl.contains(&line), "volumes.wgsl lacks {line}");
        }
    }

    /// The upscale is four times each way up to its cap, keeps a flat
    /// picture flat, and keeps a hard edge inside the values either side
    /// of it (no ringing) and hard (the step lands within a source texel).
    #[test]
    fn the_upscale_keeps_flat_flat_and_edges_hard() {
        let flat = [90u8, 120, 200, 255].repeat(16 * 8);
        let (out, w, h) = upscale(&flat, 16, 8);
        assert_eq!((w, h), (64, 32));
        assert!(out.chunks_exact(4).all(|p| p.iter().zip([90u8, 120, 200, 255]).all(|(a, b)| a.abs_diff(b) <= 1)), "a flat picture stays flat");
        assert_eq!(upscale(&[0u8; 4 * 1024 * 2], 1024, 2).1, 2048, "capped on the long side");
        assert_eq!(upscale(&[0u8; 4 * 4096], 4096, 1).1, 4096, "never smaller");
        // Left half dark, right half light, alpha one: across a row the
        // values stay between, and the step takes at most one source texel.
        let mut edge = vec![0u8; 16 * 16 * 4];
        for (i, p) in edge.chunks_exact_mut(4).enumerate() {
            let v = if (i % 16) < 8 { 40 } else { 220 };
            p.copy_from_slice(&[v, v, v, 255]);
        }
        let (out, w, _) = upscale(&edge, 16, 16);
        let row: Vec<u8> = (0..w as usize).map(|x| out[(8 * w as usize + x) * 4]).collect();
        assert!(row.iter().all(|&v| (30..=230).contains(&v)), "no ringing: {row:?}");
        let between = row[16..48].iter().filter(|&&v| v > 60 && v < 200).count();
        assert!(between <= 4, "the step stays hard: {row:?}");
    }

    /// A part named for no body is none; a body wears only the part of its
    /// own source, of its own kind.
    #[test]
    fn a_body_wears_only_its_own_parts() {
        let corners = [([1.0, 0.0, 0.0], [0.0, 0.0]), ([1.0, 0.1, 0.0], [1.0, 0.0]), ([1.0, 0.0, 0.1], [0.0, 1.0])];
        let rgba = [255u8; 16];
        let picture = Picture { corners: &corners, rgba: &rgba, width: 2, height: 2 };
        assert!(part(r"skies\shaders\fog_band", &picture, Look::default()).is_err(), "not a body's part");
        let planet = Part {
            frame: Placed::of(&Body::of(BodyKind::Planet)),
            triangles: Vec::new(),
            map: vec![1],
            map_size: (1, 1),
            levels: vec![vec![1, 2, 3, 255]],
            size: (1, 1),
            look: Look::default(),
            solid: [0.0; 2],
            margin: SPHERE_MARGIN,
        };
        offer(r"skies\x\shaders\Wear_Test_Planet", planet.clone());
        assert_eq!(part_of("skies/other/wear_test_planet").as_deref(), Some(&planet), "by the name's last segment, case aside");
        let worn = worn_of(&[(BodyKind::Planet, Some("wear_test_planet".into())), (BodyKind::Ring, Some("wear_test_planet".into()))]);
        assert!(worn.parts[0].is_some() && worn.parts[1].is_none(), "a planet's part is no ring's");
        assert_eq!(worn.missing, ["wear_test_planet"]);
    }
}
