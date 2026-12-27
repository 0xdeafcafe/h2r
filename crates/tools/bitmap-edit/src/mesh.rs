//! Painting on a model: a brush that is a ball where the pointer hits the
//! surface, worked back through the UVs into the picture.
//!
//! The crate reads no model format and casts no ray. Its caller says what
//! the faces are ([`MeshFace`]) and where the pointer met them
//! ([`MeshHit`]: a face and how much of each corner). A [`MeshMap`] is the
//! faces laid on a picture of one size, kept for as long as neither changes.
//!
//! # Seams
//!
//! A pixel is painted by how far its place on the *model* is from the
//! brush, never by how far it is in the picture. So where two islands of
//! the picture meet on the model, both sides are painted by the same
//! distances, however the islands lie and whatever their sizes.
//!
//! The game reads between pixels, so the pixels just outside an island show
//! at its edge. Each of those (up to the map's padding) is painted as if
//! the face went on flat past its edge, which is where the other side of
//! the seam is. [`Document::pad_islands`] fills the same pixels from the
//! nearest one inside, for a picture that came without them.
//!
//! # What a stamp reaches
//!
//! Every face the ball touches that looks the same way as the surface under
//! it, within [`WRAP_DEGREES`]: round a corner, not through to the other
//! side of a thin wall. Faces that share pixels (a mirrored model's halves)
//! are painted together, as the picture has one place for both.

mod copy;
mod over;
mod stripe;
mod worn;

use serde::{Deserialize, Serialize};

use crate::blend::fractions;
use crate::brush::{Walker, round_cover};
use crate::document::{Document, NodeId};
use crate::engine::{Build, PaintBrush};
use crate::error::Error;
use crate::mask::Mask;
use crate::pad::{MAX_PAD, NONE, apart, homes};
use crate::painting::Paint;
use crate::rect::Rect;
use crate::tiles::check_size;

pub(crate) use copy::{Carry, Taken};
pub use stripe::{Around, BandLine, Banded, Stripe};

/// How far a face may be turned from the surface under the brush and still
/// be painted.
pub const WRAP_DEGREES: f64 = 100.0;
/// The cosine of [`WRAP_DEGREES`].
const WRAP: f64 = -0.173_648_177_666_930_33;

/// A face that lies over more than this many pictures of a tiled texture is
/// left out: a pixel of it is in too many places to paint one.
const MOST_TILES: f64 = 16.0;

/// Furthest a corner's UV may be from 0.
const MOST_UV: f32 = 1024.0;

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `a` and `k` of `b`.
fn along(a: V3, b: V3, k: f64) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn unit(a: V3) -> Option<V3> {
    let long = dot(a, a).sqrt();
    (long > 1e-12).then(|| a.map(|v| v / long))
}

/// A face of the model that shows the picture.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshFace {
    /// Its corners on the model, anticlockwise from outside.
    pub corners: [[f32; 3]; 3],
    /// Where each corner is on the picture: 0 to 1 across and down it, and
    /// round again past that.
    pub uv: [[f32; 2]; 3],
}

/// Where the pointer met the model.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshHit {
    /// Which of the faces the map was made of.
    pub face: u32,
    /// How much of each corner the place is; they add up to 1.
    pub bary: [f32; 3],
    /// How hard it pressed, 0 to 1; a mouse is 1.
    #[serde(default = "full")]
    pub pressure: f32,
}

fn full() -> f32 {
    1.0
}

/// A face laid on the picture.
#[derive(Clone, Debug)]
struct Face {
    p: [V3; 3],
    /// The corners in pixels.
    t: [[f64; 2]; 3],
    normal: V3,
    lo: V3,
    hi: V3,
    /// How the place on the model moves for a pixel across and one down.
    across: V3,
    down: V3,
    /// How the pixel moves for a step on the model: its x and its y.
    gx: V3,
    gy: V3,
    /// Pixels to a unit of the model.
    scale: f64,
}

impl Face {
    /// The face on a picture of `w` by `h`; `None` when it has no size on
    /// the model or on the picture, or tiles too often.
    fn new(f: &MeshFace, w: f64, h: f64) -> Option<Face> {
        let p = f.corners.map(|c| c.map(f64::from));
        let t = f.uv.map(|c| [f64::from(c[0]) * w, f64::from(c[1]) * h]);
        let (e1, e2) = (sub(p[1], p[0]), sub(p[2], p[0]));
        let n = cross(e1, e2);
        let nn = dot(n, n);
        let normal = unit(n)?;
        let (d1, d2) = (
            [t[1][0] - t[0][0], t[1][1] - t[0][1]],
            [t[2][0] - t[0][0], t[2][1] - t[0][1]],
        );
        let det = d1[0] * d2[1] - d1[1] * d2[0];
        let (wide, high) = spans(&t);
        if !(det.abs() > 1e-9) || wide * high > MOST_TILES * w * h {
            return None;
        }
        // Along the surface, what adds 1 at the first edge's end and 0 at
        // the second's, and the other way round.
        let (one, two) = (cross(e2, n), cross(n, e1));
        let grade = |c: usize| [0, 1, 2].map(|k| (one[k] * d1[c] + two[k] * d2[c]) / nn);
        Some(Face {
            p,
            t,
            normal,
            lo: [0, 1, 2].map(|k| p[0][k].min(p[1][k]).min(p[2][k])),
            hi: [0, 1, 2].map(|k| p[0][k].max(p[1][k]).max(p[2][k])),
            across: [0, 1, 2].map(|k| (e1[k] * d2[1] - e2[k] * d1[1]) / det),
            down: [0, 1, 2].map(|k| (e2[k] * d1[0] - e1[k] * d2[0]) / det),
            gx: grade(0),
            gy: grade(1),
            scale: (det.abs() / nn.sqrt()).sqrt(),
        })
    }

    /// The place on the model of a pixel's middle, on the face's plane.
    fn place(&self, x: i64, y: i64) -> V3 {
        let (qx, qy) = (x as f64 + 0.5 - self.t[0][0], y as f64 + 0.5 - self.t[0][1]);
        along(along(self.p[0], self.across, qx), self.down, qy)
    }

    /// Whether a pixel's middle is on the face.
    fn holds(&self, x: i64, y: i64) -> bool {
        let q = [x as f64 + 0.5, y as f64 + 0.5];
        let side = |a: [f64; 2], b: [f64; 2]| {
            (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0])
        };
        let t = &self.t;
        let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
        // A middle just on an edge is on both faces that share it.
        s.iter().all(|v| *v >= -1e-6) || s.iter().all(|v| *v <= 1e-6)
    }

    /// The pixels whose middles may be on it: first and one past the last.
    fn pixels(&self) -> ([i64; 2], [i64; 2]) {
        let end = |c: usize| {
            let v = self.t.map(|t| t[c]);
            let lo = v[0].min(v[1]).min(v[2]).floor() as i64;
            (lo, v[0].max(v[1]).max(v[2]).ceil() as i64)
        };
        let ((x0, x1), (y0, y1)) = (end(0), end(1));
        ([x0, y0], [x1, y1])
    }

    /// The place of the face nearest to `at`.
    fn nearest(&self, at: V3) -> V3 {
        let [a, b, c] = self.p;
        let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(at, a));
        let (d1, d2) = (dot(ab, ap), dot(ac, ap));
        if d1 <= 0.0 && d2 <= 0.0 {
            return a;
        }
        let bp = sub(at, b);
        let (d3, d4) = (dot(ab, bp), dot(ac, bp));
        if d3 >= 0.0 && d4 <= d3 {
            return b;
        }
        let vc = d1 * d4 - d3 * d2;
        if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
            return along(a, ab, d1 / (d1 - d3));
        }
        let cp = sub(at, c);
        let (d5, d6) = (dot(ab, cp), dot(ac, cp));
        if d6 >= 0.0 && d5 <= d6 {
            return c;
        }
        let vb = d5 * d2 - d1 * d6;
        if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
            return along(a, ac, d2 / (d2 - d6));
        }
        let va = d3 * d6 - d5 * d4;
        if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
            return along(b, sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6)));
        }
        let all = va + vb + vc;
        along(along(a, ab, vb / all), ac, vc / all)
    }

    /// The square of how far `at` is from the box round the face.
    fn box_apart(&self, at: V3) -> f64 {
        (0..3)
            .map(|k| {
                let d = (self.lo[k] - at[k]).max(at[k] - self.hi[k]).max(0.0);
                d * d
            })
            .sum()
    }
}

/// How wide and high the corners' box is.
fn spans(t: &[[f64; 2]; 3]) -> (f64, f64) {
    let span = |c: usize| t[0][c].max(t[1][c]).max(t[2][c]) - t[0][c].min(t[1][c]).min(t[2][c]);
    (span(0), span(1))
}

/// A place on the surface and the way it looks.
#[derive(Clone, Copy, Debug)]
struct Spot {
    at: V3,
    facing: V3,
}

/// A model's faces laid on a picture.
#[derive(Clone, Debug)]
pub struct MeshMap {
    width: u32,
    height: u32,
    /// By the caller's numbers; `None` for one that is left out.
    faces: Vec<Option<Face>>,
    /// The way each face looks, the ones left out too.
    facing: Vec<Option<V3>>,
    /// Each face's corners, for a hit on one that is left out.
    corners: Vec<[V3; 3]>,
    /// For each pixel the one inside an island it stands for.
    home: Vec<u32>,
    pad: u32,
    /// Pixels to a unit over the whole model.
    scale: f64,
}

impl MeshMap {
    /// Lays `faces` on a picture of `width` by `height`, with `pad` rings of
    /// pixels round every island painted along with it. A face with no size
    /// on the model or on the picture has no pixels and is left out
    /// ([`MeshMap::left_out`]).
    pub fn new(faces: &[MeshFace], width: u32, height: u32, pad: u32) -> Result<MeshMap, Error> {
        check_size(width, height)?;
        if pad > MAX_PAD {
            return Err(Error::Params(format!("{pad} rings is more than {MAX_PAD}")));
        }
        for (i, f) in faces.iter().enumerate() {
            let sound = f.corners.iter().flatten().all(|v| v.is_finite())
                && f.uv.iter().flatten().all(|v| v.abs() <= MOST_UV);
            if !sound {
                return Err(Error::Params(format!(
                    "face {i} has a corner that is nowhere"
                )));
            }
        }
        let (w, h) = (f64::from(width), f64::from(height));
        let corners: Vec<[V3; 3]> = faces
            .iter()
            .map(|f| f.corners.map(|c| c.map(f64::from)))
            .collect();
        let facing = corners
            .iter()
            .map(|p| unit(cross(sub(p[1], p[0]), sub(p[2], p[0]))))
            .collect();
        let laid: Vec<Option<Face>> = faces.iter().map(|f| Face::new(f, w, h)).collect();

        let mut known = vec![false; width as usize * height as usize];
        let mut left = known.len();
        let (mut flat, mut solid) = (0.0f64, 0.0f64);
        for f in laid.iter().flatten() {
            let area = dot(cross(sub(f.p[1], f.p[0]), sub(f.p[2], f.p[0])), f.normal);
            solid += area;
            flat += area * f.scale * f.scale;
            // Ground a picture repeats over is thousands of faces with every
            // pixel on each: once all are known the rest say nothing new.
            if left == 0 {
                continue;
            }
            let ([x0, y0], [x1, y1]) = f.pixels();
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = pixel(width, height, x, y) as usize;
                    if !known[at] && f.holds(x, y) {
                        known[at] = true;
                        left -= 1;
                    }
                }
            }
        }
        Ok(MeshMap {
            width,
            height,
            home: homes(width, height, &known, pad, true),
            faces: laid,
            facing,
            corners,
            pad,
            scale: if solid > 0.0 {
                (flat / solid).sqrt()
            } else {
                1.0
            },
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// How many faces have no place on the picture.
    pub fn left_out(&self) -> usize {
        self.faces.iter().filter(|f| f.is_none()).count()
    }

    /// Pixels to a unit of the model, over the whole of it: what turns a
    /// brush's size on the picture into one on the model.
    pub fn pixels_per_unit(&self) -> f32 {
        self.scale as f32
    }

    /// Whether a face lies on the pixel's middle.
    pub fn is_inside(&self, x: u32, y: u32) -> bool {
        self.home_of(x, y) == Some((x, y))
    }

    /// The pixel inside an island that (`x`, `y`) stands for: itself, the
    /// nearest for one of the padding, `None` for one no face is near.
    pub fn home_of(&self, x: u32, y: u32) -> Option<(u32, u32)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let home = self.home[(y * self.width + x) as usize];
        (home != NONE).then(|| (home % self.width, home / self.width))
    }

    /// The pixels `faces` lie on and the padding that stands for them:
    /// where paint on those faces can go. One that is left out has none.
    pub fn cover_of(&self, faces: impl IntoIterator<Item = u32>) -> Result<Mask, Error> {
        let (w, h) = (self.width, self.height);
        let mut on = vec![0u8; self.home.len()];
        for n in faces {
            let Some(Some(f)) = self.faces.get(n as usize) else {
                continue;
            };
            let ([x0, y0], [x1, y1]) = f.pixels();
            for y in y0..y1 {
                for x in x0..x1 {
                    if f.holds(x, y) {
                        on[pixel(w, h, x, y) as usize] = 255;
                    }
                }
            }
        }
        // A pixel on a face stands for itself.
        for (i, home) in self.home.iter().enumerate() {
            if *home != NONE {
                on[i] = on[*home as usize];
            }
        }
        Mask::from_bytes(w, h, &on)
    }

    fn spot(&self, hit: &MeshHit) -> Result<Spot, Error> {
        let i = hit.face as usize;
        let Some(p) = self.corners.get(i) else {
            return Err(Error::Params(format!(
                "face {} is not one of the {}",
                hit.face,
                self.corners.len()
            )));
        };
        let sum: f32 = hit.bary.iter().sum();
        if !((sum - 1.0).abs() <= 0.01 && hit.bary.iter().all(|v| *v >= -0.01)) {
            return Err(Error::Params(format!(
                "{:?} is not a place on a face",
                hit.bary
            )));
        }
        if !(0.0..=1.0).contains(&hit.pressure) {
            return Err(Error::Params(format!(
                "a pressure of {} is not in 0 to 1",
                hit.pressure
            )));
        }
        let mut at = [0.0; 3];
        for (corner, share) in p.iter().zip(hit.bary) {
            at = along(at, *corner, f64::from(share / sum));
        }
        // A face with no size looks no way: all of them are as good.
        let facing = self.facing[i].unwrap_or([0.0; 3]);
        Ok(Spot { at, facing })
    }

    /// The nearest place that has pixels to `s`, and its face.
    fn settle(&self, s: Spot) -> Option<(Spot, f64)> {
        let mut best: Option<(f64, Spot, f64)> = None;
        for f in self.faces.iter().flatten() {
            if dot(f.normal, s.facing) < WRAP {
                continue;
            }
            if best.is_some_and(|b| f.box_apart(s.at) >= b.0) {
                continue;
            }
            let at = f.nearest(s.at);
            let way = sub(at, s.at);
            let far = dot(way, way);
            if best.is_none_or(|b| far < b.0) {
                let facing = f.normal;
                best = Some((far, Spot { at, facing }, f.scale));
            }
        }
        best.map(|(_, spot, scale)| (spot, scale))
    }

    /// The pixels a stamp of the brush covers, `size` across on the model
    /// with its middle at the surface's nearest place to `s`: each pixel
    /// once, in order, how much of it and where it is on the model.
    fn stamp(&self, brush: &PaintBrush, size: f64, s: Spot) -> (Vec<(u32, u32, f32)>, Vec<On>) {
        let Some((s, scale)) = self.settle(s) else {
            return Default::default();
        };
        // Distances in pixels of the face under the brush, for the whole
        // stamp: its soft edge is as wide on both sides of a seam.
        let radius = size * 0.5 * scale;
        let reach = size * 0.5 + 1.0 / scale;
        let pad = f64::from(self.pad);
        let mut out: Vec<(u32, f32, On)> = Vec::new();
        for (n, f) in self.faces.iter().enumerate() {
            let Some(f) = f else { continue };
            // The padding of a face is as far from it as its pixels are
            // large.
            let more = reach + pad / f.scale;
            if dot(f.normal, s.facing) < WRAP || f.box_apart(s.at) > more * more {
                continue;
            }
            let ([x0, y0], [x1, y1]) = f.pixels();
            let pad = i64::from(self.pad);
            let from = sub(s.at, f.p[0]);
            // The ball on the face's plane, in pixels: where its middle is
            // and how far it goes.
            let near = |c: usize, g: V3, lo: i64, hi: i64| {
                let mid = f.t[0][c] + dot(g, from);
                let far = dot(g, g).sqrt() * reach;
                let first = ((mid - far).floor() as i64).max(lo - pad);
                (first, ((mid + far).ceil() as i64).min(hi + pad))
            };
            let (left, right) = near(0, f.gx, x0, x1);
            let (top, bottom) = near(1, f.gy, y0, y1);
            for y in top..bottom {
                for x in left..right {
                    let i = pixel(self.width, self.height, x, y);
                    let home = self.home[i as usize];
                    if home == NONE {
                        continue;
                    }
                    let (dx, dy) = apart(self.width, self.height, i, home, true);
                    if !f.holds(x + dx, y + dy) {
                        continue;
                    }
                    let way = sub(f.place(x, y), s.at);
                    let far = dot(way, way).sqrt() * scale;
                    let c = round_cover(brush.falloff, radius as f32, brush.hardness, far as f32);
                    if c > 0.0 {
                        let face = n as u32;
                        out.push((i, c, On { face, x, y }));
                    }
                }
            }
        }
        // The most of any face a pixel is on.
        out.sort_unstable_by(|a, b| {
            let first = a.0.cmp(&b.0).then(b.1.total_cmp(&a.1));
            first.then(a.2.face.cmp(&b.2.face))
        });
        out.dedup_by_key(|p| p.0);
        out.into_iter()
            .map(|(i, c, on)| ((i % self.width, i / self.width, c), on))
            .unzip()
    }
}

/// The pixel (`x`, `y`) is on a picture that tiles.
fn pixel(w: u32, h: u32, x: i64, y: i64) -> u32 {
    let (x, y) = (x.rem_euclid(i64::from(w)), y.rem_euclid(i64::from(h)));
    y as u32 * w + x as u32
}

/// A pixel as it lies on a face; one that comes round the picture's edge is
/// past it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct On {
    face: u32,
    x: i64,
    y: i64,
}

/// One stamp on the picture: its pixels, where each is on the model and how
/// hard the pointer pressed.
pub(crate) struct MeshStamp {
    pub pixels: Vec<(u32, u32, f32)>,
    on: Vec<On>,
    pub pressure: f32,
}

/// Where a stroke on a model has got to.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trail {
    last: Option<Spot>,
    /// How far it has come, on the model.
    gone: f32,
}

impl Trail {
    /// Goes on to `hit` and answers the stamps on the way, each on the
    /// surface: `walker` spaces them along the way there.
    pub fn go(
        &mut self,
        walker: &mut Walker,
        brush: &PaintBrush,
        map: &MeshMap,
        hit: &MeshHit,
    ) -> Result<Vec<MeshStamp>, Error> {
        if brush.tip.is_some() || brush.roundness != 1.0 {
            return Err(Error::Params("a brush on a model is round".to_owned()));
        }
        let to = map.spot(hit)?;
        let from = self.last.unwrap_or(to);
        let way = sub(to.at, from.at);
        let long = dot(way, way).sqrt();
        let start = self.gone;
        let end = start + long as f32;
        let least = 0.5 / map.scale as f32;
        let step = |p: f32| (brush.size_at(p) * brush.spacing).max(least);
        let mut on = Vec::new();
        walker.to([end, 0.0, hit.pressure], &step, &mut |[s, _, p]| {
            on.push((s, p));
        });
        if brush.build == Build::Greatest {
            on.push((end, hit.pressure));
        }
        self.gone = end;
        self.last = Some(to);
        let turn = sub(to.facing, from.facing);
        Ok(on
            .into_iter()
            .map(|(s, pressure)| {
                let k = if end > start {
                    f64::from(((s - start) / (end - start)).clamp(0.0, 1.0))
                } else {
                    1.0
                };
                let spot = Spot {
                    at: along(from.at, way, k),
                    facing: unit(along(from.facing, turn, k)).unwrap_or(to.facing),
                };
                let size = f64::from(brush.size_at(pressure));
                let (pixels, on) = if size > 0.0 {
                    map.stamp(brush, size, spot)
                } else {
                    Default::default()
                };
                MeshStamp {
                    pixels,
                    on,
                    pressure,
                }
            })
            .collect())
    }

    /// Has the next place begin anew: nothing is painted on the way to it.
    pub fn lift(&mut self) {
        self.last = None;
    }
}

impl Document {
    /// Goes on with the stroke to a place on a model; [`Document::stroke_to`]
    /// for painting straight on it. The brush's size is in units of the
    /// model, and it is round. Returns where the layer changed.
    pub fn stroke_on(&mut self, map: &MeshMap, hit: &MeshHit) -> Result<Rect, Error> {
        self.stroke_by(|a, state| a.go_on(state, map, hit))
    }

    /// Takes the brush off the model: the stroke goes on where it next
    /// meets it, and nothing between is painted.
    pub fn stroke_lift(&mut self) {
        if let Some(a) = &mut self.active {
            a.lift();
        }
    }

    /// A whole stroke on a model through `hits`: one undo step, all or
    /// nothing. Answers how many pixels changed.
    pub fn stroke_model(
        &mut self,
        paint: &Paint,
        map: &MeshMap,
        hits: &[MeshHit],
    ) -> Result<usize, Error> {
        if hits.is_empty() {
            return Err(Error::Params(
                "a stroke needs at least one point".to_owned(),
            ));
        }
        self.begin_stroke(paint)?;
        for hit in hits {
            if let Err(e) = self.stroke_on(map, hit) {
                self.cancel_stroke();
                return Err(e);
            }
        }
        self.end_stroke()
    }

    /// Fills the padding round a model's islands on a layer, each pixel from
    /// the nearest one inside. One step; answers how many changed.
    pub fn pad_islands(&mut self, id: NodeId, map: &MeshMap) -> Result<usize, Error> {
        if (map.width, map.height) != (self.width(), self.height()) {
            return Err(Error::Params(
                "the model is laid on a picture of another size".to_owned(),
            ));
        }
        let was = self.canvas(id)?.clone();
        self.repaint(id, |(x, y), old| match map.home_of(x, y) {
            Some((hx, hy)) if (hx, hy) != (x, y) => fractions(was.pixel(hx, hy)),
            _ => old,
        })
    }
}

#[cfg(test)]
#[path = "mesh_tests.rs"]
mod tests;
