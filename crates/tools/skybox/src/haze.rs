//! The air before a piece: how much of it is lost in the colour the sky has
//! at the horizon behind it, and how much more at its foot. The game has
//! nothing of the kind for a sky, so a build puts it in the piece's picture.

use sky_edit::{Now, Number, Piece, day};

use crate::picture::Picture;
use crate::shape::{Shape, long};

/// Cells a side of the picture's height map. Heights change little from one
/// to the next.
const SIDE: usize = 64;
/// Two places on a piece that share a cell of its picture and are this much
/// of its height apart are two repeats of the picture.
const APART: f32 = 0.3;
/// The share of cells that may, where a picture folds over a ridge.
const FEW: f32 = 0.12;
/// The fewest texels a side a picture has that a foot is painted in.
pub(crate) const FINE: u32 = 64;

/// The air before one piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Haze {
    /// Its colour as a picture has it, 0 to 1.
    pub air: [f32; 3],
    /// How much of the piece is lost in it all over, 0 to 1.
    pub whole: f32,
    /// How much more at the foot; 0 where the picture cannot say which place
    /// is the foot.
    pub foot: f32,
    heights: Option<Heights>,
}

/// How high up a piece each place of its picture is.
#[derive(Clone, Debug, PartialEq)]
struct Heights(Vec<f32>);

/// A colour in linear light as a painted sky has it in bytes, 0 to 1.
fn coded(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Whether `piece` has any at `hour`.
pub(crate) fn has(piece: &Piece, hour: f32) -> bool {
    day::at(&piece.haze, hour) > 0.0 || day::at(&piece.foot, hour) > 0.0
}

impl Haze {
    /// The air before `piece`, whose `shape` is where it is seen from the
    /// eye. `place` takes a place on the piece to one on its first picture.
    /// Beside it, why it has none of its own at its foot, when it was asked.
    pub(crate) fn of(
        piece: &Piece,
        hour: f32,
        now: &Now<'_>,
        shape: &Shape,
        place: impl Fn([f32; 2]) -> [f32; 2],
    ) -> (Haze, Option<&'static str>) {
        let share = |n: &Number| day::at(n, hour).clamp(0.0, 1.0);
        let (whole, foot) = (share(&piece.haze), share(&piece.foot));
        let made = if foot > 0.0 { Heights::of(shape, place).map(Some) } else { Ok(None) };
        let (heights, why) = match made {
            Ok(heights) => (heights, None),
            Err(why) => (None, Some(why)),
        };
        let foot = if heights.is_some() { foot } else { 0.0 };
        (Haze { air: behind(now, shape), whole, foot, heights }, why)
    }

    /// How much is lost at a place on the first picture.
    pub fn at(&self, place: [f32; 2]) -> f32 {
        let low = self.heights.as_ref().map_or(0.0, |h| 1.0 - h.at(place));
        1.0 - (1.0 - self.whole) * (1.0 - self.foot * low * low)
    }

    /// `colour`, as it is drawn, with the air of a place before it. Light
    /// that is added has the air behind it already, and is only dimmed.
    pub(crate) fn before(&self, colour: [f32; 3], place: [f32; 2], adds: bool) -> [f32; 3] {
        let lost = self.at(place);
        if adds {
            return colour.map(|v| v * dimmed(lost));
        }
        std::array::from_fn(|i| colour[i] + (self.air[i] - colour[i]) * lost)
    }

    /// Whether every place has as much.
    pub(crate) fn is_even(&self) -> bool {
        self.heights.is_none()
    }

    /// Two that are the same have the same. One with a foot is its piece's
    /// own, so its picture serves no other.
    pub(crate) fn key(&self, id: &str) -> String {
        let of = if self.is_even() { "" } else { id };
        format!("air {:?} {} {} {of}", self.air.map(f32::to_bits), self.whole.to_bits(), self.foot.to_bits())
    }

    /// The first picture of a piece, dyed, with the air in it. `rest` is the
    /// mean colour of the others it is multiplied by, and `times` how often
    /// it is laid itself.
    pub(crate) fn painted(&self, mut picture: Picture, adds: bool, rest: [f32; 3], times: usize) -> Picture {
        let share = 1.0 / times.max(1) as f32;
        let air: [f32; 3] = std::array::from_fn(|i| (self.air[i] / rest[i].max(1e-3)).clamp(0.0, 1.0).powf(share));
        let (w, h) = (picture.width as usize, picture.height as usize);
        for (k, texel) in picture.rgba.chunks_exact_mut(4).enumerate() {
            let lost = self.at([((k % w) as f32 + 0.5) / w as f32, ((k / w) as f32 + 0.5) / h as f32]);
            for (v, air) in texel.iter_mut().zip(air) {
                let was = f32::from(*v);
                let is = if adds { was * dimmed(lost).powf(share) } else { was + (air * 255.0 - was) * lost };
                *v = is.round().clamp(0.0, 255.0) as u8;
            }
        }
        picture
    }

    /// Another picture of the piece, nearer its own mean `mean` by as much as
    /// is lost all over, so that its pattern goes too.
    pub(crate) fn calmed(&self, mut picture: Picture, mean: [f32; 3]) -> Picture {
        for texel in picture.rgba.chunks_exact_mut(4) {
            for (v, mean) in texel.iter_mut().zip(mean) {
                let was = f32::from(*v);
                *v = (was + (mean * 255.0 - was) * self.whole).round().clamp(0.0, 255.0) as u8;
            }
        }
        picture
    }
}

/// What light in bytes is multiplied by when so much of it is lost.
fn dimmed(lost: f32) -> f32 {
    (1.0 - lost).max(0.0).powf(1.0 / 2.2)
}

/// The colour of the low air behind `shape`, the mean of it where the shape
/// goes round.
fn behind(now: &Now<'_>, shape: &Shape) -> [f32; 3] {
    const MOST: usize = 64;
    let step = shape.triangles.len().div_ceil(MOST).max(1);
    let (mut sum, mut some) = ([0.0f32; 3], 0.0f32);
    for &t in shape.triangles.iter().step_by(step) {
        let [a, b, c] = shape.corners(t).map(|p| p.at);
        let to: [f32; 3] = std::array::from_fn(|i| a[i] + b[i] + c[i]);
        if long(to) > 0.0 {
            let air = now.haze(to);
            sum = std::array::from_fn(|i| sum[i] + air[i]);
            some += 1.0;
        }
    }
    sum.map(|v| coded(v / some.max(1.0)))
}

impl Heights {
    fn of(shape: &Shape, place: impl Fn([f32; 2]) -> [f32; 2]) -> Result<Heights, &'static str> {
        let Some([lo, hi]) = shape.bounds() else { return Err("there is nothing of it") };
        let tall = hi[2] - lo[2];
        if tall <= 0.0 || tall < 0.02 * (hi[0] - lo[0]).hypot(hi[1] - lo[1]) {
            return Err("it lies flat, and has no foot");
        }
        let mut cells = vec![(f32::MAX, f32::MIN, 0.0f32, 0u32); SIDE * SIDE];
        let cell = |v: f32| ((v.rem_euclid(1.0) * SIDE as f32) as usize).min(SIDE - 1);
        for &t in &shape.triangles {
            let corners = shape.corners(t);
            let up = corners.map(|p| (p.at[2] - lo[2]) / tall);
            let on = corners.map(|p| place(p.uv));
            if !on.iter().flatten().all(|v| v.is_finite()) {
                continue;
            }
            let edge = |a: usize, b: usize| (on[a][0] - on[b][0]).hypot(on[a][1] - on[b][1]);
            let most = edge(0, 1).max(edge(1, 2)).max(edge(2, 0)) * SIDE as f32;
            // Two places a cell, none of them on an edge, which another
            // repeat of the picture may share.
            let n = ((most * 1.5).ceil() as usize).clamp(1, 192);
            for (i, j) in (0..n).flat_map(|i| (0..n - i).map(move |j| (i, j))) {
                let [a, b] = [i, j].map(|k| (k as f32 + 1.0 / 3.0) / n as f32);
                let by = [1.0 - a - b, a, b];
                let mix = |of: [f32; 3]| (0..3).map(|k| of[k] * by[k]).sum::<f32>();
                let [u, v] = [0, 1].map(|axis| mix(on.map(|p| p[axis])));
                let high = mix(up);
                let c = &mut cells[cell(v) * SIDE + cell(u)];
                *c = (c.0.min(high), c.1.max(high), c.2 + high, c.3 + 1);
            }
        }
        let seen = cells.iter().filter(|c| c.3 > 0).count();
        let twice = cells.iter().filter(|c| c.3 > 0 && c.1 - c.0 > APART).count();
        if seen == 0 || twice as f32 > seen as f32 * FEW {
            return Err("its picture is laid on it more than once from its foot to its top");
        }
        let made: Vec<Option<f32>> = cells.iter().map(|c| (c.3 > 0).then(|| c.2 / c.3 as f32)).collect();
        Ok(Heights(filled(made)))
    }

    fn at(&self, place: [f32; 2]) -> f32 {
        let of = |v: f32| {
            let v = if v.is_finite() { v.rem_euclid(1.0) } else { 0.0 };
            let v = (v * SIDE as f32 - 0.5).clamp(0.0, (SIDE - 1) as f32);
            (v as usize, (v as usize + 1).min(SIDE - 1), v.fract())
        };
        let ((x0, x1, tx), (y0, y1, ty)) = (of(place[0]), of(place[1]));
        let row = |y: usize| {
            let (a, b) = (self.0[y * SIDE + x0], self.0[y * SIDE + x1]);
            a + (b - a) * tx
        };
        let (top, bottom) = (row(y0), row(y1));
        top + (bottom - top) * ty
    }
}

/// `cells` with those that are nowhere on the piece as the ones beside them.
fn filled(mut cells: Vec<Option<f32>>) -> Vec<f32> {
    while cells.iter().any(Option::is_none) && cells.iter().any(Option::is_some) {
        let was = cells.clone();
        for (at, cell) in cells.iter_mut().enumerate().filter(|(_, c)| c.is_none()) {
            let (x, y) = (at % SIDE, at / SIDE);
            let mut near = Vec::with_capacity(9);
            for y in y.saturating_sub(1)..=(y + 1).min(SIDE - 1) {
                near.extend((x.saturating_sub(1)..=(x + 1).min(SIDE - 1)).filter_map(|x| was[y * SIDE + x]));
            }
            if !near.is_empty() {
                *cell = Some(near.iter().sum::<f32>() / near.len() as f32);
            }
        }
    }
    cells.into_iter().map(|c| c.unwrap_or(1.0)).collect()
}
