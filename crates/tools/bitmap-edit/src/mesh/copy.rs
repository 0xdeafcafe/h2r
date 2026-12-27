//! Copying along a model ([`Ink::CloneOn`](crate::Ink::CloneOn)).
//!
//! A flat copy reads a way off in the picture, which is another way on each
//! island. Here the way off is on the model: a pixel's place is as far from
//! where the stroke began as the place it reads is from the source, turned
//! as the surface there is turned from the one the stroke is on. So a copy
//! goes on over a seam, on the side that is painted and on the side it
//! reads.

use std::collections::BTreeMap;

use super::{Face, MeshHit, MeshMap, MeshStamp, Spot, V3, along, cross, dot, pixel, sub, unit};
use crate::blend::fractions;
use crate::canvas::Canvas;
use crate::error::Error;

/// The cosine of how far a face may be turned from the way the source goes
/// on and still be read.
const LIKE: f64 = 0.5;
/// How far past a face's edge is still on it, in pixels.
const EDGE: f64 = 1.5;
/// How far the surface may leave the source's plane for each step along it.
const BEND: f64 = 0.5;
/// A place this near to a pixel's middle, in pixels, is on it.
const ON: f64 = 1.0 / 64.0;

/// From where a stroke began to where it reads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Carry {
    from: Spot,
    to: Spot,
    /// The rows of the turn between them.
    turn: [V3; 3],
}

/// A colour for each pixel a stroke has come to; `None` where there was
/// nothing to read.
pub(crate) type Taken = BTreeMap<(u32, u32), Option<[f32; 4]>>;

/// An axis across `a`: upright, or the first one for what lies flat.
fn across(a: V3) -> V3 {
    let part = |of: V3| along(of, a, -dot(of, a));
    let up = part([0.0, 0.0, 1.0]);
    let way = if dot(up, up) > 0.01 {
        up
    } else {
        part([1.0, 0.0, 0.0])
    };
    unit(way).unwrap_or([0.0, 0.0, 1.0])
}

/// The least turn that has what looks along `a` look along `b`, by rows.
/// Half a turn is about the upright, as from one flank to the other.
fn turned(a: V3, b: V3) -> [V3; 3] {
    let by = cross(a, b);
    let (sin, cos) = (dot(by, by).sqrt(), dot(a, b));
    let (axis, sin, cos) = match unit(by) {
        _ if cos < -0.9999 => (across(a), 0.0, -1.0),
        Some(axis) if sin > 1e-9 => (axis, sin, cos),
        _ => (a, 0.0, 1.0),
    };
    let [x, y, z] = axis;
    let skew = [[0.0, -z, y], [z, 0.0, -x], [-y, x, 0.0]];
    std::array::from_fn(|i| {
        std::array::from_fn(|k| {
            let same = if i == k { cos } else { 0.0 };
            same + sin * skew[i][k] + (1.0 - cos) * axis[i] * axis[k]
        })
    })
}

impl Carry {
    /// Where the copy of a place on the surface is read, and which way the
    /// surface looks there; neither is on it yet.
    fn put(&self, at: V3, facing: V3) -> Spot {
        let by = |v: V3| self.turn.map(|row| dot(row, v));
        Spot {
            at: along(self.to.at, by(sub(at, self.from.at)), 1.0),
            facing: by(facing),
        }
    }
}

impl Face {
    /// The place `at` in pixels of the picture.
    fn pixel(&self, at: V3) -> [f64; 2] {
        let by = sub(at, self.p[0]);
        [
            self.t[0][0] + dot(self.gx, by),
            self.t[0][1] + dot(self.gy, by),
        ]
    }

    /// How much of each corner the pixel `q` is.
    fn share(&self, q: [f64; 2]) -> [f64; 3] {
        let from = |a: [f64; 2]| [a[0] - self.t[0][0], a[1] - self.t[0][1]];
        let (d, e, r) = (from(self.t[1]), from(self.t[2]), from(q));
        let det = d[0] * e[1] - d[1] * e[0];
        let b = (r[0] * e[1] - r[1] * e[0]) / det;
        let c = (d[0] * r[1] - d[1] * r[0]) / det;
        [1.0 - b - c, b, c]
    }

    fn hit(&self, face: u32, q: [f64; 2], pressure: f32) -> MeshHit {
        MeshHit {
            face,
            bary: self.share(q).map(|v| v as f32),
            pressure,
        }
    }
}

type Near<'a> = (f64, u32, &'a Face, V3);

/// The nearest place to `s` on the faces that look about its way, and the
/// square of how far off it is.
fn nearest<'a>(faces: impl Iterator<Item = (u32, &'a Face)>, s: &Spot) -> Option<Near<'a>> {
    let mut best: Option<Near<'a>> = None;
    for (n, f) in faces {
        if dot(f.normal, s.facing) < LIKE || best.is_some_and(|b| f.box_apart(s.at) >= b.0) {
            continue;
        }
        let at = f.nearest(s.at);
        let way = sub(at, s.at);
        let far = dot(way, way);
        if best.is_none_or(|b| far < b.0) {
            best = Some((far, n, f, at));
        }
    }
    best
}

/// Whether the place `near`, the nearest to `s`, stands for it: the surface
/// goes on there, `gone` from the source.
fn stands(near: &Near<'_>, s: &Spot, gone: f64) -> bool {
    let (_, _, f, at) = near;
    let way = sub(*at, s.at);
    let off = dot(way, f.normal);
    let beside = along(way, f.normal, -off);
    let edge = EDGE / f.scale;
    off.abs() <= BEND * gone + edge && dot(beside, beside).sqrt() <= edge + off.abs()
}

/// The colour of `c` at (`x`, `y`), between its pixels as the game reads
/// them; a picture goes round again past its edge.
fn between(c: &Canvas, [x, y]: [f64; 2]) -> [f32; 4] {
    let part = |v: f64| {
        let v = v - 0.5;
        let near = v.round();
        if (v - near).abs() < ON {
            (near as i64, 0.0)
        } else {
            (v.floor() as i64, (v - v.floor()) as f32)
        }
    };
    let ((i, s), (j, t)) = (part(x), part(y));
    let at = |i, j| {
        let n = pixel(c.width(), c.height(), i, j);
        fractions(c.pixel(n % c.width(), n / c.width()))
    };
    if s == 0.0 && t == 0.0 {
        return at(i, j);
    }
    let parts = [
        (at(i, j), (1.0 - s) * (1.0 - t)),
        (at(i + 1, j), s * (1.0 - t)),
        (at(i, j + 1), (1.0 - s) * t),
        (at(i + 1, j + 1), s * t),
    ];
    // What is clear has no colour to give.
    let alpha: f32 = parts.iter().map(|(p, k)| p[3] * k).sum();
    let mut out = [0.0, 0.0, 0.0, alpha];
    if alpha > 0.0 {
        for (n, v) in out.iter_mut().take(3).enumerate() {
            *v = parts.iter().map(|(p, k)| p[n] * p[3] * k).sum::<f32>() / alpha;
        }
    }
    out
}

impl MeshMap {
    pub(super) fn laid(&self) -> impl Iterator<Item = (u32, &Face)> {
        let all = self.faces.iter().enumerate();
        all.filter_map(|(n, f)| Some((n as u32, f.as_ref()?)))
    }

    /// The middle of the pixel at `hit`, so that a copy between two places
    /// that lie the same way goes by whole pixels.
    fn middle(&self, hit: &MeshHit) -> Result<Spot, Error> {
        let s = self.spot(hit)?;
        let near = match &self.faces[hit.face as usize] {
            Some(f) => Some((f, s.at)),
            None => nearest(self.laid(), &s).map(|(_, _, f, at)| (f, at)),
        };
        let (f, at) = near.ok_or_else(|| Error::Params("no pixel is there".to_owned()))?;
        let [x, y] = f.pixel(at).map(|v| v.floor() as i64);
        Ok(Spot {
            at: f.place(x, y),
            facing: f.normal,
        })
    }

    /// A stroke that begins at `was` and reads at `from`.
    pub(crate) fn carry(&self, was: &MeshHit, from: &MeshHit) -> Result<Carry, Error> {
        let (was, from) = (self.middle(was)?, self.middle(from)?);
        Ok(Carry {
            from: was,
            to: from,
            turn: turned(was.facing, from.facing),
        })
    }

    /// The place that lies from `from` as `now` lies from `was`: where a
    /// copy that began at `was` and read at `from` reads for `now`. `None`
    /// where the surface does not go on that far.
    pub fn beside(&self, was: &MeshHit, from: &MeshHit, now: &MeshHit) -> Option<MeshHit> {
        let carry = self.carry(was, from).ok()?;
        let now_at = self.spot(now).ok()?;
        let s = carry.put(now_at.at, now_at.facing);
        let way = sub(now_at.at, carry.from.at);
        let near = nearest(self.laid(), &s).filter(|n| stands(n, &s, dot(way, way).sqrt()))?;
        let (_, n, f, at) = near;
        Some(f.hit(n, f.pixel(at), now.pressure))
    }

    /// The first face that lies on the place `at` of the picture, in
    /// pixels, and where on it that is.
    pub fn hit_at(&self, at: [f32; 2]) -> Option<MeshHit> {
        let size = [self.width, self.height].map(f64::from);
        let at = at.map(f64::from);
        self.laid().find_map(|(n, f)| {
            let (lo, hi) = f.pixels();
            // Each time round of the picture that the face reaches.
            let round = |c: usize| {
                let first = ((lo[c] as f64 - at[c]) / size[c]).ceil() as i64;
                let last = ((hi[c] as f64 - at[c]) / size[c]).floor() as i64;
                (first..=last).map(move |k| at[c] + k as f64 * size[c])
            };
            let mut places = round(1).flat_map(|y| round(0).map(move |x| [x, y]));
            let q = places.find(|q| f.share(*q).iter().all(|v| *v >= -1e-9))?;
            Some(f.hit(n, q, 1.0))
        })
    }

    /// Adds to `taken` the colours the pixels of `stamp` take from `source`.
    pub(crate) fn copy(
        &self,
        carry: &Carry,
        source: &Canvas,
        stamp: &MeshStamp,
        taken: &mut Taken,
    ) {
        let mut want = Vec::new();
        for (&(x, y, _), on) in stamp.pixels.iter().zip(&stamp.on) {
            let Some(f) = &self.faces[on.face as usize] else {
                continue;
            };
            if taken.contains_key(&(x, y)) {
                continue;
            }
            let at = f.place(on.x, on.y);
            let way = sub(at, carry.from.at);
            let gone = dot(way, way).sqrt();
            want.push(((x, y), carry.put(at, f.normal), gone));
        }
        let Some((_, first, _)) = want.first() else {
            return;
        };
        // Only the faces that can be the nearest to one of them.
        let mid = *first;
        let wide = want
            .iter()
            .map(|(_, s, _)| {
                let way = sub(s.at, mid.at);
                dot(way, way)
            })
            .fold(0.0, f64::max)
            .sqrt();
        let near = nearest(self.laid(), &mid).map_or(f64::MAX, |n| n.0.sqrt());
        let most = (near + 2.0 * wide).powi(2);
        let faces: Vec<_> = self
            .laid()
            .filter(|(_, f)| f.box_apart(mid.at) <= most)
            .collect();
        for (at, s, gone) in want {
            let near = nearest(faces.iter().copied(), &s).filter(|n| stands(n, &s, gone));
            taken.insert(at, near.map(|(_, _, f, p)| between(source, f.pixel(p))));
        }
    }
}
