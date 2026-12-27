//! Ground copied: an area onto another place, or half the map onto the other
//! half.

use mesh_edit::Falloff;
use serde::{Deserialize, Serialize};

use crate::area::Area;
use crate::outline::sub;
use crate::paint::toward;
use crate::sheet::{Draft, Ground};
use crate::{Result, bad, within};

fn one() -> f32 {
    1.0
}

/// What height a copy lands at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// The copy's middle lands on the ground there; the rest keeps its shape
    /// about that.
    #[default]
    Follow,
    /// Every height as it was.
    Same,
}

/// Copies an area of ground, its holes and hand paint too, onto another place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stamp {
    /// What to copy: a circle or an outline.
    pub area: Area,
    /// Where the middle of the area goes.
    pub to: [f32; 2],
    /// How far in from the copy's edge it blends with what is there, in world
    /// units of the area copied.
    #[serde(default)]
    pub soft: f32,
    /// Degrees counter-clockwise, seen from above.
    #[serde(default)]
    pub turn: f32,
    /// Turned over, east for west, before it is turned round.
    #[serde(default)]
    pub flip: bool,
    /// How much larger the copy is.
    #[serde(default = "one")]
    pub scale: f32,
    /// How much taller the copy is; as much as it is larger when not given.
    #[serde(default)]
    pub rise: Option<f32>,
    #[serde(default)]
    pub level: Level,
}

impl Stamp {
    /// A copy as it stands.
    pub fn new(area: Area, to: [f32; 2], soft: f32) -> Stamp {
        Stamp { area, to, soft, turn: 0.0, flip: false, scale: 1.0, rise: None, level: Level::Follow }
    }

    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let shape = self.area.shape()?;
        let soft = within("copy edge", self.soft, 0.0, 1_024.0)?;
        let scale = within("copy scale", self.scale, 0.1, 10.0)?;
        let rise = within("copy height", self.rise.unwrap_or(self.scale), -10.0, 10.0)?;
        let (cos, sin) = turned(within("copy turn", self.turn, -3_600.0, 3_600.0)?);
        if self.area == Area::All {
            return Err(bad("copy", "it takes a circle or an outline"));
        }
        let (lo, hi) = shape.bounds(base);
        if base.onto(lo) != lo || base.onto(hi) != hi {
            return Err(bad("copy", "the area to copy leaves the ground"));
        }
        let to = self.to.map(f64::from);
        if base.onto(to) != to {
            return Err(bad("copy", "it has to land on the ground"));
        }
        let from = [0, 1].map(|a| (lo[a] + hi[a]) / 2.0);
        let half = sub(hi, from);
        let reach = (half[0] * half[0] + half[1] * half[1]).sqrt() * scale;
        // Where in the area a place under the copy comes from.
        let source = |p: [f64; 2]| {
            let v = sub(p, to).map(|d| d / scale);
            let east = cos * v[0] + sin * v[1];
            [from[0] + if self.flip { -east } else { east }, from[1] - sin * v[0] + cos * v[1]]
        };
        let height = |p: [f64; 2]| base.blend_at(base.onto(p)).unwrap_or(0.0);
        let (own, landing) = (height(from), height(to));
        let floor = match self.level {
            Level::Follow => landing,
            Level::Same => own,
        };
        let mut out = Draft::default();
        let (lo, hi) = (to.map(|v| v - reach), to.map(|v| v + reach));
        for [c, r] in base.samples_in(lo, hi) {
            out.visited += 1;
            let q = source(base.place(c, r));
            let w = shape.weight(q, soft);
            if w > 0.0 {
                let h = f64::from(base.height(c, r));
                let copy = floor + (height(q) - own) * rise;
                out.heights.push((base.sample_index(c, r) as u32, (h + (copy - h) * w).round() as i32));
            }
        }
        for [c, r] in base.cells_in(lo, hi) {
            out.visited += 1;
            let q = source(base.cell_middle([c, r]));
            let w = shape.weight(q, soft);
            if w > 0.0 {
                if let Some((_, [x, y])) = base.cell_and_part(base.onto(q)) {
                    let at = base.cell_index(c, r) as u32;
                    if w >= 0.5 {
                        out.holes.push((at, base.hole(x, y)));
                    }
                    out.hand.push((at, toward(base.hand_paint(c, r), base.hand_paint(x, y), w)));
                }
            }
        }
        Ok(out)
    }
}

/// How one half of a map becomes the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symmetry {
    /// As in a mirror stood on the line.
    #[default]
    Mirror,
    /// Turned half round about the middle of the line.
    HalfTurn,
}

/// Copies the half of the map on the left of a line onto the other half.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mirror {
    /// Two points of the line. What is on its left, going from the first to
    /// the second, is kept.
    pub line: [[f32; 2]; 2],
    #[serde(default)]
    pub symmetry: Symmetry,
    /// The width of the band about the line where the two halves blend. The
    /// kept half changes in it too, which is what makes the two halves still
    /// match there.
    #[serde(default)]
    pub seam: f32,
}

impl Mirror {
    /// Where `p` is on the other half.
    pub(crate) fn partner(&self, line: &Line, p: [f64; 2]) -> [f64; 2] {
        match self.symmetry {
            Symmetry::Mirror => {
                let left = line.left(p);
                [p[0] - 2.0 * left * line.normal[0], p[1] - 2.0 * left * line.normal[1]]
            }
            Symmetry::HalfTurn => [0, 1].map(|a| line.from[a] + line.to[a] - p[a]),
        }
    }

    pub(crate) fn draft(&self, base: &Ground) -> Result<Draft> {
        let half = within("seam", self.seam, 0.0, 1_024.0)? / 2.0;
        let line = Line::new("mirror", self.line)?;
        let partner = |p: [f64; 2]| self.partner(&line, p);
        // On the sheet, give or take what turning by a slanting line rounds.
        let on_sheet = |p: [f64; 2]| {
            let q = base.onto(p);
            ((q[0] - p[0]).abs() < 1e-6 && (q[1] - p[1]).abs() < 1e-6).then_some(q)
        };
        // Past the band, the kept half stays.
        let stays = |left: f64| left >= half && left > ON_LINE;
        // The kept half's share: half on the line, all of it at the band's
        // edge. Partners share the same two values and the same share, so
        // they come out the same to the bit.
        let share = |left: f64| {
            if left.abs() <= ON_LINE {
                0.5
            } else if half > 0.0 {
                1.0 - 0.5 * f64::from(Falloff::Smooth.weight((left.abs() / half) as f32))
            } else {
                1.0
            }
        };
        let mut out = Draft::default();
        for r in 0..base.rows() {
            for c in 0..base.columns() {
                out.visited += 1;
                let p = base.place(c, r);
                let left = line.left(p);
                if stays(left) {
                    continue;
                }
                let Some(other) = on_sheet(partner(p)).and_then(|q| base.blend_at(q)) else { continue };
                let own = f64::from(base.height(c, r));
                let (kept, gone) = if left >= 0.0 { (own, other) } else { (other, own) };
                let h = gone + (kept - gone) * share(left);
                out.heights.push((base.sample_index(c, r) as u32, h.round() as i32));
            }
        }
        let [w, h] = base.cells();
        for cell in (0..h).flat_map(|r| (0..w).map(move |c| [c, r])) {
            out.visited += 1;
            let p = base.cell_middle(cell);
            let left = line.left(p);
            if stays(left) {
                continue;
            }
            let Some((_, [x, y])) = on_sheet(partner(p)).and_then(|q| base.cell_and_part(q)) else { continue };
            let at = base.cell_index(cell[0], cell[1]) as u32;
            if left < -ON_LINE {
                out.holes.push((at, base.hole(x, y)));
            }
            let (own, other) = (base.hand_paint(cell[0], cell[1]), base.hand_paint(x, y));
            let (kept, gone) = if left >= 0.0 { (own, other) } else { (other, own) };
            out.hand.push((at, toward(gone, kept, share(left))));
        }
        Ok(out)
    }
}

/// Closer to a line than this is on it.
const ON_LINE: f64 = 1e-9;

/// A line through two points.
pub(crate) struct Line {
    pub from: [f64; 2],
    pub to: [f64; 2],
    /// Unit length, to the left of the way from the one to the other.
    normal: [f64; 2],
}

impl Line {
    pub fn new(what: &'static str, line: [[f32; 2]; 2]) -> Result<Line> {
        let [from, to] = line.map(|p| p.map(f64::from));
        let d = sub(to, from);
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if !(len > 1e-3 && len < 1e6 && from.iter().all(|v| v.abs() < 1e6)) {
            return Err(bad(what, "it needs a line between two places"));
        }
        Ok(Line { from, to, normal: [-d[1] / len, d[0] / len] })
    }

    /// Distance from the line, above 0 on its left.
    pub fn left(&self, p: [f64; 2]) -> f64 {
        let v = sub(p, self.from);
        v[0] * self.normal[0] + v[1] * self.normal[1]
    }
}

/// The cosine and sine of an angle in degrees, from sums and products alone,
/// so they are the same on every machine; exact at every quarter turn.
pub fn turned(degrees: f64) -> (f64, f64) {
    let around = degrees.rem_euclid(360.0);
    let quarter = (around / 90.0).floor();
    let rest = around - quarter * 90.0;
    // Both series take 45 degrees at most, where these terms leave under
    // 1e-12.
    let series = |degrees: f64| {
        let x = degrees * std::f64::consts::PI / 180.0;
        let x2 = x * x;
        let term = |start: f64, steps: &[f64]| steps.iter().rev().fold(1.0, |sum, k| 1.0 - x2 / k * sum) * start;
        (term(1.0, &[2.0, 12.0, 30.0, 56.0, 90.0, 132.0, 182.0]), term(x, &[6.0, 20.0, 42.0, 72.0, 110.0, 156.0]))
    };
    let (cos, sin) = if rest <= 45.0 {
        series(rest)
    } else {
        let (sin, cos) = series(90.0 - rest);
        (cos, sin)
    };
    match quarter as u8 % 4 {
        0 => (cos, sin),
        1 => (-sin, cos),
        2 => (-cos, -sin),
        _ => (sin, -cos),
    }
}
