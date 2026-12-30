//! The shore of a body of water (docs/engine/native-render/water.md, "The
//! shore"), measured from the ground under it.
//!
//! ```text
//!  the level's faces ─> Ground ─┐
//!  the water's triangles ───────┴─> Field: depth and the way to the shore ─> Map: waves, foam, clear
//! ```
//!
//! Halo 3's levels carry a painted map over their water that says where its
//! waves are calm, where foam lies and where it fades to clear. [`paint`]
//! makes the same map for water that has none. [`calm`], [`lies`] and
//! [`clear`] are the rules it is made by. Studio's own picture of the water
//! somebody pours has no map: its shader works out the last two at each pixel
//! (`level_picture::dress`, held to the numbers here by its tests).
//!
//! The same faces give the same bytes on every run.

mod field;
pub mod sea;

pub use field::{Field, Frame};

use serde::{Deserialize, Serialize};

/// Where a water's shore comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShoreKind {
    /// Measured from the ground under it, where it is drawn as Halo 3's. Water
    /// that came with a painted shore keeps that one.
    #[default]
    Measured,
    /// As the water was made: the painted one, or none.
    Made,
    /// No shore at all, even where one was painted.
    None,
}

impl ShoreKind {
    pub const ALL: [Self; 3] = [Self::Measured, Self::Made, Self::None];

    /// As Studio says it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Measured => "From the ground",
            Self::Made => "As made",
            Self::None => "None",
        }
    }

    /// Whether it is the one water has until somebody picks.
    pub fn is_usual(&self) -> bool {
        *self == Self::Measured
    }
}

pub type Point = [f32; 3];
pub type Triangle = [Point; 3];

/// The smallest texel, world units.
pub const FINEST: f32 = 0.125;
/// The longest side of a map: what every GPU a browser may have takes.
pub const SIDE: usize = 2_048;
/// The texels all of a level's maps have together, near enough.
pub const TEXELS: usize = 1 << 21;
/// Both sides are whole numbers of these, so that a map's levels are exact
/// halves.
const BLOCK: usize = 8;
/// Water shallower than this beside dry ground lies on a beach.
const BEACH: f32 = 0.35;
/// Water comes in from nothing at its bank over the first of these depths, to
/// the share [`THIN`], and to all of it at the second. Bungie's painted map of
/// Last Resort's sea, against the depth its corners say: 0.73 of it shows 0.35
/// deep, 0.83 at 0.45 and 0.94 at 0.55.
pub const BANK: f32 = 0.15;
pub const FADE: f32 = 0.7;
pub const THIN: f64 = 0.55;
/// How deep water is that has nothing under it.
pub const DEEP: f32 = 4.0;
/// The depth foam lies in as wide as it is asked to. Where the bank is steeper
/// than that it is a line.
pub const SHALLOW: f32 = 0.8;
/// How wide that line is, and how much of the foam it has.
pub const LINE: f32 = 0.35;
pub const LINE_SHARE: f32 = 0.75;
/// How much of its foam is gone right where it runs out on sand.
pub const RUNS_OUT: f32 = 0.7;
/// A face this near the surface all over is the water again, not its bed.
const SAME: f32 = 0.03;

/// 0 at 0 and below, 1 at 1 and above, and level at both.
pub fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of its waves water has, 0 at the bank and in shallows and 1 in the
/// open. `height` is theirs from trough to crest. Last Resort's are 0.263 high
/// and whole at 0.6 deep, in step with the depth until then.
pub fn calm(depth: f64, shore: f64, height: f64) -> f64 {
    (depth / whole_at(height)).clamp(0.0, 1.0) * smooth(shore / (4.0 * height + 0.6))
}

/// The depth from which waves `height` high are whole.
fn whole_at(height: f64) -> f64 {
    2.0 * height + 0.075
}

/// How much foam lies `shore` world units from the bank in water `depth` deep,
/// 0 to 1, for foam that reaches `reach` out: all of it on a beach, and a thin
/// line where a wall goes straight down.
pub fn foam(depth: f64, shore: f64, reach: f64) -> f64 {
    if reach <= 0.0 {
        return 0.0;
    }
    let beach = (1.0 - smooth(shore / reach)) * (1.0 - smooth(depth / f64::from(SHALLOW)));
    let line = (1.0 - smooth(shore / f64::from(LINE).min(reach))) * f64::from(LINE_SHARE);
    beach.max(line)
}

/// How much of the water shows in `depth` of it: none at its bank.
pub fn clear(depth: f64) -> f64 {
    THIN * smooth(depth / f64::from(BANK)) + (1.0 - THIN) * smooth(depth / f64::from(FADE))
}

/// How much foam is drawn there: [`foam`], thin where it runs out on sand, so
/// that it has no edge of its own there, and whole against a wall. The foam's
/// own picture is times this, so most of what is under it still shows.
pub fn lies(depth: f64, away: f64, shore: &Shore) -> f64 {
    let reach = f64::from(shore.reach);
    let on_sand = (1.0 - smooth(4.0 * away / reach.max(1e-3))) * (1.0 - clear(depth));
    foam(depth, away, reach) * (1.0 - on_sand * f64::from(RUNS_OUT)) * f64::from(shore.foam)
}

/// What a shore is made with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shore {
    /// How far out foam lies, world units, and how much of it, 0 to 1.
    pub reach: f32,
    pub foam: f32,
    /// From trough to crest of the water's waves, world units.
    pub waves: f32,
}

/// One face of the ground.
#[derive(Clone, Copy, Debug)]
struct Face {
    p: Triangle,
    /// It is seen from above: a floor and no ceiling.
    up: bool,
}

/// The faces water may lie on or against: all that is solid in a level.
#[derive(Clone, Debug, Default)]
pub struct Ground {
    faces: Vec<Face>,
}

impl Ground {
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    pub fn len(&self) -> usize {
        self.faces.len()
    }

    /// Adds a face. `facing` is about the way it faces, as the normals of its
    /// corners have it; with none its corners go counter-clockwise seen from
    /// the side it faces. One with no area, or a number that is not finite, is
    /// left out.
    pub fn face(&mut self, p: Triangle, facing: Point) {
        if !p.iter().flatten().all(|v| v.is_finite()) {
            return;
        }
        let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        if n == [0.0; 3] {
            return;
        }
        let along = n[0] * facing[0] + n[1] * facing[1] + n[2] * facing[2];
        self.faces.push(Face { p, up: if along < 0.0 { n[2] < 0.0 } else { n[2] > 0.0 } });
    }

    /// The height of the first floor under each of `points`; none where there
    /// is no floor under it.
    pub fn beds(&self, points: &[Point]) -> Vec<Option<f32>> {
        let mut out = vec![None; points.len()];
        let Some((lo, hi)) = bounds(points.iter().copied()) else { return out };
        for face in self.faces.iter().filter(|face| face.up) {
            let Some((a, b)) = bounds(face.p.into_iter()) else { continue };
            if (0..2).any(|k| b[k] < lo[k] || a[k] > hi[k]) || a[2] > hi[2] {
                continue;
            }
            for (point, bed) in points.iter().zip(&mut out) {
                if (0..2).any(|k| point[k] < a[k] || point[k] > b[k]) {
                    continue;
                }
                let Some(z) = height(&face.p, [point[0], point[1]]) else { continue };
                if z <= point[2] && bed.is_none_or(|bed| z > bed) {
                    *bed = Some(z);
                }
            }
        }
        out
    }
}

/// The height of a face over `at`; none where it is not over it, and where the
/// face stands on its edge.
pub fn height(p: &Triangle, at: [f32; 2]) -> Option<f32> {
    let [a, b, c] = *p;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area == 0.0 {
        return None;
    }
    let side = |p: Point, q: Point| ((q[0] - p[0]) * (at[1] - p[1]) - (q[1] - p[1]) * (at[0] - p[0])) / area;
    let (of_c, of_a, of_b) = (side(a, b), side(b, c), side(c, a));
    let over = of_a >= 0.0 && of_b >= 0.0 && of_c >= 0.0;
    over.then(|| of_a * a[2] + of_b * b[2] + of_c * c[2])
}

/// A map over a body of water: red and green how much of its waves it has,
/// blue its foam, alpha how much of it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub frame: Frame,
    /// RGBA8, the largest first, each half the one before it.
    pub levels: Vec<Vec<u8>>,
}

/// The texel a level's maps have when its waters cover `areas` square world
/// units: [`FINEST`] until together they would have more than [`TEXELS`].
pub fn texel_for(areas: impl IntoIterator<Item = f32>) -> f32 {
    let whole: f32 = areas.into_iter().sum();
    (whole / TEXELS as f32).sqrt().max(FINEST)
}

/// How far from its shore water is as it is in the open.
fn past(shore: &Shore) -> f32 {
    shore.reach.max(4.0 * shore.waves + 0.6)
}

/// The box of `water` that a map is needed for: where the ground meets the
/// surface or is near it. None where nothing does, as in open sea.
pub fn reaches(ground: &Ground, water: &[Triangle], shore: &Shore) -> Option<[[f32; 2]; 2]> {
    let (lo, hi) = bounds(water.iter().flatten().copied())?;
    let near = (whole_at(f64::from(shore.waves)) as f32).max(SHALLOW);
    let past = past(shore) + 0.5;
    let faces = ground.faces.iter().filter_map(|face| {
        let (a, b) = bounds(face.p.into_iter())?;
        let there = (0..2).all(|k| b[k] >= lo[k] && a[k] <= hi[k]) && b[2] >= lo[2] - near && a[2] <= hi[2];
        let same = a[2] >= lo[2] - SAME && b[2] <= hi[2] + SAME;
        (there && !same).then_some([a, b])
    });
    let (a, b) = bounds(faces.flatten())?;
    Some([[0, 1].map(|k| (a[k] - past).max(lo[k])), [0, 1].map(|k| (b[k] + past).min(hi[k]))])
}

/// The map of `water` over the box `on`, with texels of `texel` or as small as
/// [`SIDE`] of them allow.
pub fn paint(ground: &Ground, water: &[Triangle], on: [[f32; 2]; 2], texel: f32, shore: &Shore) -> Map {
    let field = Field::of(ground, water, Frame::over(on, texel), past(shore));
    let (width, height) = (field.frame.width, field.frame.height);
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut first = Vec::with_capacity(width * height * 4);
    for (depth, away) in field.depth.iter().zip(&field.shore) {
        let (depth, away) = (f64::from(*depth), f64::from(*away));
        let waves = byte(calm(depth, away, f64::from(shore.waves)));
        first.extend([waves, waves, byte(lies(depth, away, shore)), byte(clear(depth))]);
    }
    let mut levels = vec![first];
    let (mut w, mut h) = (width, height);
    while w % 2 == 0 && h % 2 == 0 && levels.len() <= BLOCK.ilog2() as usize {
        let next = halved(&levels[levels.len() - 1], w, h);
        (w, h) = (w / 2, h / 2);
        levels.push(next);
    }
    Map { frame: field.frame, levels }
}

fn halved(from: &[u8], w: usize, h: usize) -> Vec<u8> {
    let at = |x: usize, y: usize, c: usize| u32::from(from[(y * w + x) * 4 + c]);
    let mut out = Vec::with_capacity(w * h);
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            out.extend((0..4).map(|c| ((at(x, y, c) + at(x + 1, y, c) + at(x, y + 1, c) + at(x + 1, y + 1, c) + 2) / 4) as u8));
        }
    }
    out
}

fn bounds(points: impl Iterator<Item = Point>) -> Option<(Point, Point)> {
    points.map(|p| (p, p)).reduce(|(lo, hi), (p, _)| (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k]))))
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|k| a[k] - b[k])
}

fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
mod tests;
