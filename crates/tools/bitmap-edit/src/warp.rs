//! Moving, scaling, turning, skewing and distorting pixels: a map from
//! places in the picture to places in it, and the pixels read through it.

use serde::{Deserialize, Serialize};

use crate::canvas::Canvas;
use crate::error::Error;
use crate::mask::Mask;
use crate::rect::Rect;

/// What a transform does to the picture's plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warp {
    /// About `pivot`: skewed by the angles `skew` (along x, along y), scaled
    /// by `scale` (under 0 flips), turned by `rotate`, then moved by `by`.
    /// Angles are in degrees, clockwise.
    Free {
        #[serde(default)]
        pivot: [f32; 2],
        #[serde(default = "same")]
        scale: [f32; 2],
        #[serde(default)]
        rotate: f32,
        #[serde(default)]
        skew: [f32; 2],
        #[serde(default)]
        by: [f32; 2],
    },
    /// The corners of `from` (top left, top right, bottom right, bottom
    /// left) dragged to `to`, in perspective. The four places make a shape
    /// with no dent.
    Quad { from: Rect, to: [[f32; 2]; 4] },
}

fn same() -> [f32; 2] {
    [1.0, 1.0]
}

/// A projective map, row by row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Map([[f64; 3]; 3]);

impl Map {
    fn then(self, next: Map) -> Map {
        let (a, b) = (next.0, self.0);
        let cell = |r: usize, c: usize| a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        Map([0, 1, 2].map(|r| [0, 1, 2].map(|c| cell(r, c))))
    }

    fn moved(x: f64, y: f64) -> Map {
        Map([[1.0, 0.0, x], [0.0, 1.0, y], [0.0, 0.0, 1.0]])
    }

    /// Where (`x`, `y`) goes; `None` for a place behind the eye.
    pub fn at(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let m = &self.0;
        let w = m[2][0] * x + m[2][1] * y + m[2][2];
        if !(w > 1e-9) {
            return None;
        }
        Some((
            (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
            (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
        ))
    }

    fn inverse(&self) -> Option<Map> {
        let m = &self.0;
        // The cofactors, turned over.
        let co = |r: usize, c: usize| {
            let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
            let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det = m[0][0] * co(0, 0) + m[0][1] * co(0, 1) + m[0][2] * co(0, 2);
        if !(det.abs() > 1e-12) {
            return None;
        }
        Some(Map([0, 1, 2].map(|r| [0, 1, 2].map(|c| co(c, r) / det))))
    }
}

impl Warp {
    /// The map from where a pixel is to where it goes, and back.
    pub(crate) fn maps(&self) -> Result<(Map, Map), Error> {
        let there = match self {
            Warp::Free {
                pivot,
                scale,
                rotate,
                skew,
                by,
            } => {
                let numbers = [pivot, scale, skew, by].into_iter().flatten();
                if numbers.chain([rotate]).any(|v| !(v.abs() <= 1e6)) {
                    return Err(Error::Params("a transform is of numbers".to_owned()));
                }
                let of = |v: &[f32; 2]| (f64::from(v[0]), f64::from(v[1]));
                let ((px, py), (sx, sy), (bx, by)) = (of(pivot), of(scale), of(by));
                let (kx, ky) = of(skew);
                let (kx, ky) = (kx.to_radians().tan(), ky.to_radians().tan());
                let (sin, cos) = f64::from(*rotate).to_radians().sin_cos();
                let slant = Map([[1.0, kx, 0.0], [ky, 1.0, 0.0], [0.0, 0.0, 1.0]]);
                let size = Map([[sx, 0.0, 0.0], [0.0, sy, 0.0], [0.0, 0.0, 1.0]]);
                let turn = Map([[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]]);
                Map::moved(-px, -py)
                    .then(slant)
                    .then(size)
                    .then(turn)
                    .then(Map::moved(px + bx, py + by))
            }
            Warp::Quad { from, to } => {
                if from.is_empty() {
                    return Err(Error::Rect("a transform of no pixels".to_owned()));
                }
                let unit = Map([
                    [1.0 / f64::from(from.w), 0.0, 0.0],
                    [0.0, 1.0 / f64::from(from.h), 0.0],
                    [0.0, 0.0, 1.0],
                ]);
                Map::moved(-f64::from(from.x), -f64::from(from.y))
                    .then(unit)
                    .then(square_to(to)?)
            }
        };
        let back = there
            .inverse()
            .ok_or_else(|| Error::Params("a transform to no size".to_owned()))?;
        Ok((there, back))
    }
}

/// The map of the unit square's corners to `to`.
fn square_to(to: &[[f32; 2]; 4]) -> Result<Map, Error> {
    let p = to.map(|p| (f64::from(p[0]), f64::from(p[1])));
    let turns = [0, 1, 2, 3].map(|i| {
        let (a, b, c) = (p[i], p[(i + 1) % 4], p[(i + 2) % 4]);
        (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)
    });
    // Every corner turns the same way, or the shape has a dent or a cross.
    if !(turns.iter().all(|t| *t > 1e-6) || turns.iter().all(|t| *t < -1e-6)) {
        return Err(Error::Params(
            "the four corners do not make a shape with no dent".to_owned(),
        ));
    }
    let (d1, d2) = (
        (p[1].0 - p[2].0, p[1].1 - p[2].1),
        (p[3].0 - p[2].0, p[3].1 - p[2].1),
    );
    let s = (
        p[0].0 - p[1].0 + p[2].0 - p[3].0,
        p[0].1 - p[1].1 + p[2].1 - p[3].1,
    );
    let det = d1.0 * d2.1 - d2.0 * d1.1;
    let g = (s.0 * d2.1 - d2.0 * s.1) / det;
    let h = (d1.0 * s.1 - s.0 * d1.1) / det;
    Ok(Map([
        [
            p[1].0 - p[0].0 + g * p[1].0,
            p[3].0 - p[0].0 + h * p[3].0,
            p[0].0,
        ],
        [
            p[1].1 - p[0].1 + g * p[1].1,
            p[3].1 - p[0].1 + h * p[3].1,
            p[0].1,
        ],
        [g, h, 1.0],
    ]))
}

/// Most samples along each side of a pixel, when a transform shrinks.
const MOST: f64 = 8.0;

/// The pixels of `r` read back through `back` from `read`, which answers
/// for a place between pixels: one sample where the picture keeps its size
/// or grows, an average over the pixel where it shrinks.
fn through<const N: usize>(
    back: &Map,
    r: Rect,
    read: &dyn Fn(f64, f64) -> [f32; N],
) -> Vec<[f32; N]> {
    let mut out = Vec::with_capacity(r.w as usize * r.h as usize);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let Some(here) = back.at(cx, cy) else {
                out.push([0.0; N]);
                continue;
            };
            let span =
                |p: Option<(f64, f64)>| p.map_or(1.0, |p| (p.0 - here.0).hypot(p.1 - here.1));
            let far = span(back.at(cx + 1.0, cy)).max(span(back.at(cx, cy + 1.0)));
            // A whisker of rounding is no reason for a second sample.
            let n = (far - 1e-6).ceil().clamp(1.0, MOST) as u32;
            if n == 1 {
                out.push(read(here.0, here.1));
                continue;
            }
            let mut sum = [0.0f32; N];
            for j in 0..n {
                for i in 0..n {
                    let at = |k: u32| (f64::from(k) + 0.5) / f64::from(n) - 0.5;
                    if let Some((sx, sy)) = back.at(cx + at(i), cy + at(j)) {
                        for (s, v) in sum.iter_mut().zip(read(sx, sy)) {
                            *s += v;
                        }
                    }
                }
            }
            out.push(sum.map(|v| v / (n * n) as f32));
        }
    }
    out
}

/// The four pixels round a place and how much of each: (x, y, share).
fn corners(x: f64, y: f64) -> [(i64, i64, f32); 4] {
    let (x, y) = (x - 0.5, y - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (s, t) = ((x - x0) as f32, (y - y0) as f32);
    let (i, j) = (x0 as i64, y0 as i64);
    [
        (i, j, (1.0 - s) * (1.0 - t)),
        (i + 1, j, s * (1.0 - t)),
        (i, j + 1, (1.0 - s) * t),
        (i + 1, j + 1, s * t),
    ]
}

/// The pixels of `r` after the transform, of what was on `c`: straight
/// alpha, fractions.
pub(crate) fn warped(c: &Canvas, back: &Map, r: Rect) -> Vec<[f32; 4]> {
    let read = |x: f64, y: f64| {
        let mut sum = [0.0f32; 4];
        for (i, j, share) in corners(x, y) {
            let p = c.pixel_at(i, j);
            let a = share * f32::from(p[3]) / 255.0;
            for k in 0..3 {
                sum[k] += a * f32::from(p[k]) / 255.0;
            }
            sum[3] += a;
        }
        sum
    };
    through(back, r, &read)
        .into_iter()
        .map(|[r, g, b, a]| {
            if a > 0.0 {
                [r / a, g / a, b / a, a]
            } else {
                [0.0; 4]
            }
        })
        .collect()
}

/// A mask after the transform. What comes from past its edge is 0, or the
/// value at the edge (`carry_on`).
pub(crate) fn warped_mask(m: &Mask, back: &Map, carry_on: bool) -> Result<Mask, Error> {
    let (w, h) = (i64::from(m.width()), i64::from(m.height()));
    let read = |x: f64, y: f64| {
        let mut sum = 0.0;
        for (i, j, share) in corners(x, y) {
            let inside = (0..w).contains(&i) && (0..h).contains(&j);
            if inside || carry_on {
                let v = m.value(i.clamp(0, w - 1) as u32, j.clamp(0, h - 1) as u32);
                sum += share * f32::from(v);
            }
        }
        [sum]
    };
    let mut out = Mask::new(m.width(), m.height(), 0)?;
    for part in out.parts(out.bounds()) {
        let v: Vec<u8> = through(back, part, &read)
            .into_iter()
            .map(|[v]| (v + 0.5).clamp(0.0, 255.0) as u8)
            .collect();
        out.write_changed(part, &v)?;
    }
    Ok(out)
}
