//! Water laid on the ground: where each body is wet, how high it stands
//! there, and how far the shore is.

use ground_edit::Ground;
use ground_edit::outline::Outline;
use ground_edit::sheet::CELL;
use ground_edit::stamp::turned;
use serde::Serialize;

use crate::doc::{Body, Level, Shape, Under, Waters, outline};
use crate::halo::Halo;
use crate::lake;
use crate::query::Wet;
use crate::river::{self, Course};
use crate::{Error, Result};

/// The name of the map's water level among its water.
pub const LEVEL: &str = "level";
/// Further than any shore, in world units.
pub(crate) const FAR: f32 = 1e5;
/// Samples looked at past a body's edge, so the shore just outside it counts.
const ROUND: usize = 4;

pub(crate) type Vec2 = [f64; 2];

/// Something the author should know about a body. It is laid all the same.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "note", rename_all = "snake_case")]
pub enum Note {
    /// It is wet nowhere: the ground is above it, or a river is wholly under
    /// other water.
    Dry,
    /// A lake reaches the edge of the ground, where nothing holds it.
    RunsOff { at: [f32; 2] },
    /// The ground beside a river is lower than its water, by up to `most`
    /// world units. [`river::dig`] gives it a bed.
    LowBank { places: Vec<[f32; 2]>, most: f32 },
    /// A river bends more sharply than it is wide.
    TightBend { at: [f32; 2] },
}

/// What a body covers, seen from above.
#[derive(Clone, Debug)]
pub(crate) enum Region {
    /// The whole ground and so far past it.
    All {
        lo: Vec2,
        hi: Vec2,
        past: f64,
    },
    Outline(Outline),
    /// The wet samples of the grid.
    Lake,
    River(Course),
}

/// A body on the ground.
#[derive(Clone, Debug)]
pub struct Laid {
    /// The body's id, or [`LEVEL`].
    pub id: String,
    pub look: String,
    pub of: Halo,
    pub floats: bool,
    /// The height it stands at; `None` for a river, which stands higher
    /// towards its source.
    pub z: Option<f32>,
    pub notes: Vec<Note>,
    pub under: Under,
    pub(crate) region: Region,
    pub(crate) grid: Grid,
    pub(crate) flow: Vec2,
    /// How deep it is where there is no ground.
    pub(crate) deep: f64,
}

/// All of a map's water on its ground.
#[derive(Clone, Debug, Default)]
pub struct Pools {
    /// The level first, when the ground has one, then the bodies in their
    /// order.
    pub all: Vec<Laid>,
}

impl Waters {
    /// Lays all of it. The ground is read, not changed.
    pub fn lay(&self, ground: &Ground) -> Result<Pools> {
        self.check()?;
        let mut all: Vec<Laid> = ground.water().map(|z| level(ground, &self.level, z)).into_iter().collect();
        // Rivers run into the others, so they come after.
        let mut later = Vec::new();
        for (i, body) in self.bodies.iter().enumerate() {
            match flat(ground, body)? {
                Some(laid) => all.push(laid),
                None => later.push((i, body)),
            }
        }
        let still = all.len();
        let mut rivers = Vec::new();
        for (_, body) in &later {
            rivers.push(river(ground, body, &all[..still])?);
        }
        // Back in the document's order; the level leads.
        let at = usize::from(ground.water().is_some());
        for ((i, _), laid) in later.into_iter().zip(rivers) {
            all.insert((at + i).min(all.len()), laid);
        }
        Ok(Pools { all })
    }
}

impl Pools {
    pub fn get(&self, id: &str) -> Option<&Laid> {
        self.all.iter().find(|l| l.id == id)
    }
}

fn level(ground: &Ground, level: &Level, z: f32) -> Laid {
    let lo = ground.place(0, 0);
    let hi = ground.place(ground.columns() - 1, ground.rows() - 1);
    let size = [ground.columns(), ground.rows()];
    let grid = Grid::new(ground, [0, 0], size, None, |_| Some((f64::from(z), Ours::Yes)));
    Laid {
        id: LEVEL.into(),
        look: level.look.clone(),
        of: level.of,
        floats: level.floats,
        z: Some(z),
        notes: dry(&grid, level.past > 0.0),
        under: level.under.clone(),
        region: Region::All { lo, hi, past: f64::from(level.past) },
        grid,
        flow: level.flow.map(f64::from),
        deep: f64::from(level.deep),
    }
}

fn dry(grid: &Grid, elsewhere: bool) -> Vec<Note> {
    if elsewhere || grid.wet.contains(&true) { vec![] } else { vec![Note::Dry] }
}

/// Lays a body that is level; `None` for a river.
fn flat(ground: &Ground, body: &Body) -> Result<Option<Laid>> {
    let deep = f64::from(body.deep);
    let (z, region, grid, notes) = match &body.shape {
        Shape::River { .. } => return Ok(None),
        Shape::Lake { at, z } => {
            let Some(lake) = lake::fill(ground, at.map(f64::from), *z) else {
                return Ok(Some(done(body, *z, Region::Lake, Grid::default(), vec![Note::Dry])));
            };
            let (first, size) = span(ground, lake.lo, lake.hi);
            let columns = ground.columns();
            let grid = Grid::new(ground, first, size, None, |[c, r]| {
                Some((f64::from(*z), if lake.wet[r * columns + c] { Ours::Yes } else { Ours::Other }))
            });
            let notes = lake.off.map(|p| Note::RunsOff { at: p.map(|v| v as f32) }).into_iter().collect();
            (*z, Region::Lake, grid, notes)
        }
        Shape::Rectangle { at, size, turn, z } => {
            let (cos, sin) = turned(f64::from(*turn));
            let (at, half) = (at.map(f64::from), size.map(|v| f64::from(v) / 2.0));
            let corner = |[x, y]: Vec2| {
                let (x, y) = (x * half[0], y * half[1]);
                [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos]
            };
            let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(corner);
            let outline = Outline::new("water", corners.to_vec())?;
            let (grid, notes) = shaped(ground, &outline, *z, deep);
            (*z, Region::Outline(outline), grid, notes)
        }
        Shape::Outline { points, z } => {
            let mut outline = outline(points)?;
            if outline.area() < 0.0 {
                outline.0.reverse();
            }
            let (grid, notes) = shaped(ground, &outline, *z, deep);
            (*z, Region::Outline(outline), grid, notes)
        }
    };
    Ok(Some(done(body, z, region, grid, notes)))
}

fn done(body: &Body, z: f32, region: Region, grid: Grid, notes: Vec<Note>) -> Laid {
    Laid {
        id: body.id.clone(),
        look: body.look.clone(),
        of: body.of,
        floats: body.floats,
        z: Some(z),
        notes,
        under: body.under.clone(),
        region,
        grid,
        flow: body.flow.map(f64::from),
        deep: f64::from(body.deep),
    }
}

fn shaped(ground: &Ground, outline: &Outline, z: f32, deep: f64) -> (Grid, Vec<Note>) {
    let (lo, hi) = outline.bounds();
    let (first, size) = around(ground, lo, hi);
    let grid = Grid::new(ground, first, size, Some(deep), |[c, r]| {
        let ours = if outline.inside(ground.place(c, r)) { Ours::Yes } else { Ours::Past };
        Some((f64::from(z), ours))
    });
    // One smaller than a cell, or off the ground, has no sample in it.
    let some = grid.wet.contains(&true) || !grid.inside;
    (grid, if some { vec![] } else { vec![Note::Dry] })
}

fn river(ground: &Ground, body: &Body, still: &[Laid]) -> Result<Laid> {
    let Shape::River { path, deep, speed } = &body.shape else {
        return Err(crate::bad(&body.id, "it is no river"));
    };
    let wet = |p: Vec2| still.iter().filter_map(|l| l.wet(ground, p)).map(|w| f64::from(w.z)).max_by(f64::total_cmp);
    let (course, mut notes) =
        river::course(ground, path, f64::from(*deep), f64::from(*speed), wet).map_err(|e| match e {
            Error::Bad { why, .. } => crate::bad(&body.id, why),
            other => other,
        })?;
    let (lo, hi) = course.bounds();
    let (first, size) = around(ground, lo, hi);
    let tops = course.tops(ground, first, size);
    let grid = Grid::new(ground, first, size, None, |[c, r]| {
        let (top, inside) = tops[(r - first[1]) * size[0] + c - first[0]]?;
        Some((top, if inside { Ours::Yes } else { Ours::Past }))
    });
    if course.stations.len() < 2 || !grid.wet.contains(&true) {
        notes = vec![Note::Dry];
    }
    let mut laid = done(body, 0.0, Region::River(course), grid, notes);
    laid.z = None;
    Ok(laid)
}

/// The box of samples from `lo` to `hi`, and a few round it.
fn span(ground: &Ground, lo: [usize; 2], hi: [usize; 2]) -> ([usize; 2], [usize; 2]) {
    let whole = [ground.columns(), ground.rows()];
    let first = lo.map(|v| v.saturating_sub(ROUND));
    (first, [0, 1].map(|a| (hi[a] + ROUND).min(whole[a] - 1) + 1 - first[a]))
}

/// The same for a box of the world; of no size when it is off the ground.
fn around(ground: &Ground, lo: Vec2, hi: Vec2) -> ([usize; 2], [usize; 2]) {
    let (o, whole) = (ground.place(0, 0), [ground.columns(), ground.rows()]);
    let cells = |v: f64, a: usize| (v - o[a]) / CELL;
    if (0..2).any(|a| cells(hi[a], a) < 0.0 || cells(lo[a], a) > (whole[a] - 1) as f64) {
        return ([0, 0], [0, 0]);
    }
    let on = |v: f64, a: usize| (v.max(0.0) as usize).min(whole[a] - 1);
    span(ground, [0, 1].map(|a| on(cells(lo[a], a).floor(), a)), [0, 1].map(|a| on(cells(hi[a], a).ceil(), a)))
}

/// Whose a sample is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ours {
    /// The body's own.
    Yes,
    /// Past the body's edge: water here would be the same water.
    Past,
    /// Of other low ground, which this water does not reach.
    Other,
}

/// What a body is on the samples round it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Grid {
    pub first: [usize; 2],
    pub size: [usize; 2],
    /// The body is there and the ground is under it.
    pub wet: Vec<bool>,
    /// How much water is over the ground, in world units; 0 where it is dry.
    pub depth: Vec<f32>,
    /// World units to the nearest shore, above 0 in the water. [`FAR`] when
    /// there is none.
    pub shore: Vec<f32>,
    /// Whether any sample is inside the body at all, wet or dry.
    pub inside: bool,
}

impl Grid {
    /// `top` gives how high the body stands at a sample, and `none` how deep
    /// it is over a sample with no ground; it is not there when `None`.
    fn new(
        ground: &Ground,
        first: [usize; 2],
        size: [usize; 2],
        none: Option<f64>,
        top: impl Fn([usize; 2]) -> Option<(f64, Ours)>,
    ) -> Grid {
        let [w, h] = size;
        let n = w * h;
        let mut inside = false;
        let (mut wet, mut depth) = (vec![false; n], vec![f64::NAN; n]);
        for i in 0..n {
            let p = [first[0] + i % w, first[1] + i / w];
            let Some((top, ours)) = top(p) else { continue };
            let d = if no_ground(ground, p) { none.unwrap_or(-CELL) } else { top - f64::from(ground.z(p[0], p[1])) };
            inside |= ours == Ours::Yes;
            wet[i] = ours == Ours::Yes && d > 0.0;
            // Water this body does not reach has no shore of its.
            depth[i] = if ours == Ours::Other { -d.abs() } else { d };
        }

        // Next to the shore, by where the lines between samples cross it.
        let mut away = vec![f64::from(FAR); n];
        for i in 0..n {
            let (c, r, d) = (i % w, i / w, depth[i]);
            if d.is_nan() {
                continue;
            }
            let cross = |j: Option<usize>| match j.map(|j| depth[j]) {
                Some(e) if !e.is_nan() && (e > 0.0) != (d > 0.0) => CELL * d.abs() / (d.abs() + e.abs()).max(1e-9),
                _ => f64::INFINITY,
            };
            let x = cross((c > 0).then(|| i - 1)).min(cross((c + 1 < w).then_some(i + 1)));
            let y = cross((r > 0).then(|| i - w)).min(cross((r + 1 < h).then_some(i + w)));
            // Square to the line through the two.
            let near = match (x.is_finite(), y.is_finite()) {
                (true, true) if x > 0.0 && y > 0.0 => x * y / (x * x + y * y).sqrt(),
                _ => x.min(y),
            };
            away[i] = away[i].min(near);
        }
        // Further off, the nearest neighbour's and the way to it: once down
        // the rows, once back up.
        let slant = CELL * std::f64::consts::SQRT_2;
        for back in [false, true] {
            for k in 0..n {
                let i = if back { n - 1 - k } else { k };
                let (c, r) = (i % w, i / w);
                // Those already passed on this way over.
                let (row, side, last) = if back { (r + 1 < h, c + 1 < w, c > 0) } else { (r > 0, c > 0, c + 1 < w) };
                let step = |by: usize| if back { i + by } else { i - by };
                let mut least = away[i];
                if side {
                    least = least.min(away[step(1)] + CELL);
                }
                if row {
                    least = least.min(away[step(w)] + CELL);
                    if side {
                        least = least.min(away[step(w + 1)] + slant);
                    }
                    if last {
                        least = least.min(away[step(w - 1)] + slant);
                    }
                }
                away[i] = least;
            }
        }
        let shore = away.iter().zip(&depth).map(|(a, &d)| if d > 0.0 { *a as f32 } else { -*a as f32 }).collect();
        let depth = wet.iter().zip(&depth).map(|(&wet, &d)| if wet { d as f32 } else { 0.0 }).collect();
        Grid { first, size, wet, depth, shore, inside }
    }

    /// Whether the sheet's sample is wet.
    pub fn is_wet(&self, [c, r]: [usize; 2]) -> bool {
        let inside = c >= self.first[0]
            && r >= self.first[1]
            && c - self.first[0] < self.size[0]
            && r - self.first[1] < self.size[1];
        inside && self.wet[(r - self.first[1]) * self.size[0] + c - self.first[0]]
    }

    /// World units from a place to the nearest shore, above 0 in the water.
    pub fn shore_at(&self, ground: &Ground, p: Vec2) -> f64 {
        let [w, h] = self.size;
        if w < 2 || h < 2 {
            return f64::from(FAR);
        }
        let o = ground.place(self.first[0], self.first[1]);
        let (mut cell, mut part, mut past) = ([0; 2], [0.0; 2], 0.0);
        for a in 0..2 {
            let v = (p[a] - o[a]) / CELL;
            let on = v.max(0.0).min((self.size[a] - 1) as f64);
            past += ((v - on) * CELL).powi(2);
            cell[a] = (on as usize).min(self.size[a] - 2);
            part[a] = on - cell[a] as f64;
        }
        let at = |x: usize, y: usize| f64::from(self.shore[(cell[1] + y) * w + cell[0] + x]);
        let south = at(0, 0) + (at(1, 0) - at(0, 0)) * part[0];
        let north = at(0, 1) + (at(1, 1) - at(0, 1)) * part[0];
        let shore = south + (north - south) * part[1];
        // Out there only the way back to the box is known.
        shore + past.sqrt() * if shore < 0.0 { -1.0 } else { 1.0 }
    }
}

/// Whether no cell round a sample has ground.
fn no_ground(ground: &Ground, [c, r]: [usize; 2]) -> bool {
    let (columns, rows) = (ground.columns() - 1, ground.rows() - 1);
    let bare = |c: usize, r: usize| c >= columns || r >= rows || ground.bare(c, r);
    let (w, s) = (c.checked_sub(1), r.checked_sub(1));
    bare(c, r)
        && w.is_none_or(|w| bare(w, r))
        && s.is_none_or(|s| bare(c, s))
        && w.zip(s).is_none_or(|(w, s)| bare(w, s))
}

/// How far a place is off the sheet, in world units; 0 on it, hole or not.
pub(crate) fn off_sheet(ground: &Ground, p: Vec2) -> f64 {
    let (lo, hi) = (ground.place(0, 0), ground.place(ground.columns() - 1, ground.rows() - 1));
    let [x, y] = [0, 1].map(|a| (lo[a] - p[a]).max(p[a] - hi[a]).max(0.0));
    (x * x + y * y).sqrt()
}

/// The samples of the ground's triangle a place is on.
pub(crate) fn triangle(ground: &Ground, p: Vec2) -> Option<[[usize; 2]; 3]> {
    if off_sheet(ground, p) > 0.0 {
        return None;
    }
    let (o, last) = (ground.place(0, 0), [ground.columns() - 2, ground.rows() - 2]);
    let v = [0, 1].map(|a| (p[a] - o[a]) / CELL);
    let [c, r] = [0, 1].map(|a| (v[a] as usize).min(last[a]));
    let third = if v[0] - c as f64 >= v[1] - r as f64 { [c + 1, r] } else { [c, r + 1] };
    (!ground.bare(c, r)).then_some([[c, r], third, [c + 1, r + 1]])
}

impl Laid {
    /// World units from a place to its nearest shore, above 0 in the water.
    pub(crate) fn shore(&self, ground: &Ground, p: Vec2) -> f64 {
        let (shore, off) = (self.grid.shore_at(ground, p), off_sheet(ground, p));
        // Past the map all of it is water, whatever is at the map's edge.
        if off > 0.0 && matches!(self.region, Region::All { .. }) { shore.max(off) } else { shore }
    }

    /// How high it stands at a place, whether or not the ground is above it.
    pub(crate) fn top(&self, ground: &Ground, p: Vec2) -> Option<f64> {
        let there = match &self.region {
            Region::All { lo, hi, past } => (0..2).all(|a| p[a] >= lo[a] - past && p[a] <= hi[a] + past),
            Region::Outline(outline) => outline.inside(p),
            Region::Lake => triangle(ground, p)?.into_iter().any(|s| self.grid.is_wet(s)),
            Region::River(course) => return course.near(p).map(|n| n.z),
        };
        self.z.filter(|_| there).map(f64::from)
    }

    /// The water at a place; `None` where the ground is above it or it is
    /// not there.
    pub(crate) fn wet(&self, ground: &Ground, p: Vec2) -> Option<Wet> {
        let z = self.top(ground, p)?;
        let depth = match ground.at_place(p.map(|v| v as f32)) {
            Some(point) => z - f64::from(point.z),
            None => match self.region {
                Region::Outline(_) => self.deep,
                Region::All { .. } if off_sheet(ground, p) > 0.0 => self.deep,
                _ => return None,
            },
        };
        let flow = match &self.region {
            Region::River(course) => course.near(p)?.flow,
            _ => self.flow,
        };
        (depth > 0.0).then(|| Wet {
            id: self.id.clone(),
            z: z as f32,
            depth: depth as f32,
            flow: flow.map(|v| v as f32),
        })
    }
}
