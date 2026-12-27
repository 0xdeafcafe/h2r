//! What the water does to what is on the map: how deep it is somewhere, what
//! is under it, who can ford it, and whether it cuts the map in parts.
//!
//! Who fords how much comes from measurements in the game. What is not known
//! gives no verdict, and says what is missing.

use ground_edit::pools::{Stretch, stretches};
use ground_edit::sheet::{CELL, Z_UNITS};
use ground_edit::{Climber, Ground};
use serde::Serialize;

use crate::lay::{LEVEL, Laid, Pools, Region};
use crate::{Result, within};

/// The water at a place.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Wet {
    /// The body it is of.
    pub id: String,
    /// The height of its surface.
    pub z: f32,
    pub depth: f32,
    /// World units a second, along x and y.
    pub flow: [f32; 2],
}

/// How large a body is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Extent {
    /// Its box along x and y, in world units.
    pub size: [f32; 2],
    /// Where it is deepest, and how deep.
    pub deepest: [f32; 2],
    pub depth: f32,
    /// Square world units of water.
    pub area: f32,
}

/// Something that stands on the map.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Thing {
    pub name: String,
    /// Its foot.
    pub at: [f32; 3],
    /// From its foot to its top, in world units.
    pub tall: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Dry,
    /// Its foot is under water and its top is not.
    Wades,
    Under,
}

/// How a thing stands in the water.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sunk {
    pub name: String,
    pub how: How,
    /// How far its foot is under water, in world units.
    pub depth: f32,
}

/// Someone who goes through water.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Wader {
    /// How it goes over dry ground.
    pub who: Climber,
    /// The deepest water it gets through, in world units.
    pub ford: Option<f32>,
}

/// Whether one place can be forded.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Ford {
    pub name: String,
    /// `None` when that cannot be told.
    pub ok: Option<bool>,
    /// The water there, 0 when it is dry.
    pub depth: f32,
    /// What is missing, when `ok` is `None`.
    pub needs: Option<String>,
}

/// Ground a wader gets about on without leaving it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Part {
    /// A place on it.
    pub at: [f32; 2],
    /// Square world units.
    pub area: f32,
}

/// The parts of the map for one wader, largest first.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Parts {
    pub name: String,
    pub parts: Vec<Part>,
    /// Whether the water keeps two of them apart that would be one without
    /// it. `None` when that cannot be told.
    pub cut: Option<bool>,
    /// What is missing, when `cut` is `None`.
    pub needs: Option<String>,
}

impl Laid {
    /// How large it is and how deep, by the samples it covers; for a level,
    /// on the map only.
    pub fn extent(&self, ground: &Ground) -> Extent {
        let (grid, mut out) = (&self.grid, Extent::default());
        if let Region::Outline(outline) = &self.region {
            // Over no ground it is what was drawn.
            if !grid.inside {
                let (lo, hi) = outline.bounds();
                let deepest = [0, 1].map(|a| ((lo[a] + hi[a]) / 2.0) as f32);
                let size = [0, 1].map(|a| (hi[a] - lo[a]) as f32);
                return Extent { size, deepest, depth: self.deep as f32, area: outline.area() as f32 };
            }
        }
        let place = |i: usize| ground.place(grid.first[0] + i % grid.size[0], grid.first[1] + i / grid.size[0]);
        let (mut lo, mut hi, mut count) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2], 0);
        for (i, &depth) in grid.depth.iter().enumerate().filter(|d| *d.1 > 0.0) {
            let p = place(i);
            for a in 0..2 {
                (lo[a], hi[a]) = (lo[a].min(p[a]), hi[a].max(p[a]));
            }
            if depth > out.depth {
                (out.depth, out.deepest) = (depth, p.map(|v| v as f32));
            }
            count += 1;
        }
        if count > 0 {
            out.size = [0, 1].map(|a| (hi[a] - lo[a]) as f32);
            out.area = (f64::from(count) * CELL * CELL) as f32;
        }
        out
    }
}

impl Pools {
    /// Where the bodies stand over the ground and how high, for the ground to
    /// have their shores ([`Ground::set_pools`]). Its own level is left out:
    /// it knows that. A height is good to a sixteenth of a unit, so that a
    /// river has few of them.
    pub fn stands(&self, ground: &Ground) -> Vec<Stretch> {
        const STEP: f64 = Z_UNITS / 16.0;
        let [w, h] = [ground.columns() - 1, ground.rows() - 1];
        let mut cells: Vec<Option<i32>> = vec![None; w * h];
        for laid in self.all.iter().filter(|l| l.id != LEVEL) {
            let (first, size) = (laid.grid.first, laid.grid.size);
            for r in first[1]..(first[1] + size[1]).min(h) {
                for c in first[0]..(first[0] + size[0]).min(w) {
                    let middle = ground.place(c, r).map(|v| v + CELL / 2.0);
                    let stands = laid.top(ground, middle).map(|z| ((z * Z_UNITS / STEP).round() * STEP) as i32);
                    cells[r * w + c] = cells[r * w + c].max(stands);
                }
            }
        }
        stretches(cells)
    }

    /// The water an eye is under; the one whose surface is highest over it.
    pub fn over(&self, ground: &Ground, eye: [f32; 3]) -> Option<&Laid> {
        let p = [f64::from(eye[0]), f64::from(eye[1])];
        let over = self.all.iter().filter_map(|l| Some((l.wet(ground, p)?.z, l)));
        over.filter(|(z, _)| *z > eye[2]).max_by(|a, b| a.0.total_cmp(&b.0)).map(|w| w.1)
    }

    /// The water at a place; the highest, where there is more than one.
    pub fn at(&self, ground: &Ground, p: [f32; 2]) -> Option<Wet> {
        let p = p.map(f64::from);
        self.all.iter().filter_map(|l| l.wet(ground, p)).max_by(|a, b| a.z.total_cmp(&b.z))
    }

    /// How each thing stands in the water, in the order given.
    pub fn sunk(&self, ground: &Ground, things: &[Thing]) -> Vec<Sunk> {
        let one = |thing: &Thing| {
            let depth = self.at(ground, [thing.at[0], thing.at[1]]).map_or(0.0, |w| (w.z - thing.at[2]).max(0.0));
            let how = match depth {
                d if d <= 0.0 => How::Dry,
                d if d < thing.tall => How::Wades,
                _ => How::Under,
            };
            Sunk { name: thing.name.clone(), how, depth }
        };
        things.iter().map(one).collect()
    }

    /// Whether `who` can ford the water at a place.
    pub fn ford(&self, ground: &Ground, p: [f32; 2], who: &Wader) -> Ford {
        let depth = self.at(ground, p).map_or(0.0, |w| w.depth);
        let ok = if depth > 0.0 { who.ford.map(|most| depth <= most) } else { Some(true) };
        Ford { name: who.who.name.clone(), ok, depth, needs: ok.is_none().then(|| who.fords()) }
    }

    /// Water over each sample of the ground, in world units.
    fn depths(&self, ground: &Ground) -> Vec<f32> {
        let columns = ground.columns();
        let mut out = vec![0.0f32; columns * ground.rows()];
        for grid in self.all.iter().map(|l| &l.grid) {
            for (i, &d) in grid.depth.iter().enumerate() {
                let (c, r) = (grid.first[0] + i % grid.size[0], grid.first[1] + i / grid.size[0]);
                out[r * columns + c] = out[r * columns + c].max(d);
            }
        }
        out
    }

    /// The parts of the map `who` gets about on, leaving out those smaller
    /// than `least` square world units.
    pub fn parts(&self, ground: &Ground, who: &Wader, least: f32) -> Result<Parts> {
        let half = within("width", who.who.width, 0.01, 16.0)? / 2.0;
        let not_known =
            |needs: String| Parts { name: who.who.name.clone(), parts: vec![], cut: None, needs: Some(needs) };
        let [w, h] = [ground.columns() - 1, ground.rows() - 1];
        let dry: Option<Vec<bool>> = (0..w * h).map(|i| ground.passable(i % w, i / w, &who.who)).collect();
        let Some(dry) = dry else {
            return Ok(not_known(format!("the steepest slope the {} climbs", who.who.name)));
        };
        let depth = self.depths(ground);
        let deep = |i: usize| {
            let s = i / w * (w + 1) + i % w;
            [s, s + 1, s + w + 1, s + w + 2].into_iter().map(|s| depth[s]).fold(0.0, f32::max)
        };
        let ford = match who.ford {
            Some(ford) => ford,
            None if (0..w * h).any(|i| dry[i] && deep(i) > 0.0) => return Ok(not_known(who.fords())),
            None => 0.0,
        };
        let wet: Vec<bool> = (0..w * h).map(|i| dry[i] && deep(i) <= ford).collect();
        // Which part each cell is of, without the water and with it.
        let (without, _) = label(&room(&dry, [w, h], half), w);
        let (with, count) = label(&room(&wet, [w, h], half), w);
        let mut cells = vec![(0usize, 0usize); count];
        for (i, part) in with.iter().enumerate() {
            if let Some(k) = part {
                if cells[*k].0 == 0 {
                    cells[*k].1 = i;
                }
                cells[*k].0 += 1;
            }
        }
        let area = |n: usize| (n as f64 * CELL * CELL) as f32;
        cells.retain(|c| area(c.0) >= least);
        cells.sort_by(|a, b| b.cmp(a));
        let cut = cells.iter().enumerate().any(|(k, a)| cells[..k].iter().any(|b| without[a.1] == without[b.1]));
        let place = |i: usize| ground.place(i % w, i / w).map(|v| (v + CELL / 2.0) as f32);
        let parts = cells.iter().map(|&(n, i)| Part { at: place(i), area: area(n) }).collect();
        Ok(Parts { name: who.who.name.clone(), parts, cut: Some(cut), needs: None })
    }
}

impl Wader {
    fn fords(&self) -> String {
        format!("how deep the {} fords", self.who.name)
    }
}

/// The cells with room for something this wide about them.
fn room(open: &[bool], [w, h]: [usize; 2], half: f64) -> Vec<bool> {
    let k = (half / CELL).floor() as usize;
    let mut out = open.to_vec();
    for i in (0..open.len()).filter(|&i| !open[i]) {
        let (c, r) = (i % w, i / w);
        for y in r.saturating_sub(k)..=(r + k).min(h - 1) {
            for x in c.saturating_sub(k)..=(c + k).min(w - 1) {
                let d2 = (x.abs_diff(c).pow(2) + y.abs_diff(r).pow(2)) as f64;
                if d2.sqrt() * CELL <= half {
                    out[y * w + x] = false;
                }
            }
        }
    }
    out
}

/// Numbers the parts of open cells that meet along a side, and counts them.
fn label(open: &[bool], w: usize) -> (Vec<Option<usize>>, usize) {
    let mut out = vec![None; open.len()];
    let mut count = 0;
    for first in 0..open.len() {
        if !open[first] || out[first].is_some() {
            continue;
        }
        out[first] = Some(count);
        let mut todo = vec![first];
        while let Some(i) = todo.pop() {
            let x = i % w;
            let next = [(x > 0).then(|| i - 1), (x + 1 < w).then_some(i + 1), i.checked_sub(w), Some(i + w)];
            for j in next.into_iter().flatten().filter(|&j| j < open.len()) {
                if open[j] && out[j].is_none() {
                    out[j] = Some(count);
                    todo.push(j);
                }
            }
        }
        count += 1;
    }
    (out, count)
}
