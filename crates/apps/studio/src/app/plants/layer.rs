//! The plants on one layer of the ground (docs/apps/studio/ground.md, "In
//! the editor"): which set of small plants grows where the layer lies, and
//! how thick. They are the level's own laid plants, so the brush adds to
//! them and the eraser takes them off; no list of its own is kept.
//!
//! ```text
//!  the ground's cells the layer covers ──► one plant at most to each
//!  what stands on them                 ──► none under a floor
//!  the set and the cell                ──► the same place every time
//! ```
//!
//! Thicker keeps every plant there is and adds more between.

use std::collections::HashSet;
use std::sync::Arc;

use ::content::plants_doc::Plants;
use ground_edit::Ground;
use scenario_edit::edit::{Command, Op};
use scenario_edit::geometry::Tri;

use super::{plant, words};
use crate::app::App;
use crate::viewport::scatter::{Point, reroll};

/// The plants on a square unit of a layer as thick as it goes. The brush's
/// usual is half of it.
pub const FULL: f32 = 3.0;
/// A cell's side, world units.
const CELL: f32 = ground_edit::sheet::CELL as f32;
/// A floor this far over the ground, world units, leaves no room for a plant;
/// one closer is the ground itself.
const FLOOR: [f32; 2] = [0.12, 0.7];

/// What grows on a layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grown {
    /// The set, `DECR:<tag path>`.
    pub set: Option<String>,
    /// 0 for none, 1 for [`FULL`].
    pub thick: f32,
}

/// The cells of `ground` the layer `at` covers, each with its middle.
fn covered(ground: &Ground, at: usize) -> impl Iterator<Item = ([usize; 2], [f32; 2])> + '_ {
    let (wide, deep) = (ground.columns() - 1, ground.rows() - 1);
    (0..deep).flat_map(move |r| (0..wide).map(move |c| [c, r])).filter_map(move |[c, r]| {
        let middle = ground.place(c, r).map(|v| v as f32 + CELL / 2.0);
        (!ground.bare(c, r) && ground.material_at(middle) == Some(at)).then_some(([c, r], middle))
    })
}

/// The cells with a floor of `world` right over the ground.
fn floored(ground: &Ground, world: &[Tri]) -> HashSet<[usize; 2]> {
    let from = ground.place(0, 0).map(|v| v as f32);
    let ends = [ground.columns() - 1, ground.rows() - 1];
    let mut out = HashSet::new();
    for t in world {
        let [a, b, c] = t.p;
        let double = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if double.abs() < 1e-6 {
            continue;
        }
        let span = |k: usize| {
            let (lo, hi) = (a[k].min(b[k]).min(c[k]), a[k].max(b[k]).max(c[k]));
            let cell = |v: f32| ((v - from[k]) / CELL).floor().clamp(0.0, ends[k] as f32) as usize;
            cell(lo)..(cell(hi) + 1).min(ends[k])
        };
        for r in span(1) {
            for col in span(0) {
                let p = ground.place(col, r).map(|v| v as f32 + CELL / 2.0);
                let u = ((p[0] - a[0]) * (c[1] - a[1]) - (p[1] - a[1]) * (c[0] - a[0])) / double;
                let v = ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / double;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let z = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]);
                if ground.at_place(p).is_some_and(|g| (FLOOR[0]..FLOOR[1]).contains(&(z - g.z))) {
                    out.insert([col, r]);
                }
            }
        }
    }
    out
}

/// The places of the plants of `set` on the layer `at`, `thick` of [`FULL`].
fn grow(ground: &Ground, at: usize, set: &str, thick: f32, world: &[Tri]) -> Vec<Point> {
    let chance = thick.clamp(0.0, 1.0) * FULL * CELL * CELL;
    if chance <= 0.0 {
        return Vec::new();
    }
    let floors = floored(ground, world);
    let first = set.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b.to_ascii_lowercase())).wrapping_mul(0x100_0000_01b3));
    covered(ground, at)
        .filter(|(cell, _)| !floors.contains(cell))
        .filter_map(|(_, middle)| {
            // By the place in the world, so a sheet made larger keeps its plants.
            let [x, y] = middle.map(|v| u64::from(v.to_bits()));
            let mut seed = reroll(first ^ x.rotate_left(32) ^ y);
            let mut part = || {
                seed = reroll(seed);
                (seed >> 40) as f32 / (1u64 << 24) as f32
            };
            if part() >= chance {
                return None;
            }
            // Clear of the cell's edge, so its row in the document is still in it.
            let place = middle.map(|v| v + (part() - 0.5) * 0.98 * CELL);
            let g = ground.at_place(place)?;
            Some(Point { at: [place[0], place[1], g.z], ypr: [part() * std::f32::consts::TAU, 0.0, 0.0], scale: 1.0, normal: g.normal })
        })
        .collect()
}

/// Which plants of `set` are on the layer `at`.
fn on(ground: &Ground, at: usize, set: Option<&str>) -> impl Fn(&str, [f32; 3]) -> bool {
    move |of, p| set.is_none_or(|s| s.eq_ignore_ascii_case(of)) && ground.material_at([p[0], p[1]]) == Some(at)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What grows on the layer `at`: `want` if it is given, else the set
    /// most of the plants there are of.
    pub fn layer_plants(&self, at: usize, want: Option<&str>) -> Grown {
        let (Some(sheet), Some(plants)) = (self.terrain.sheet(), self.session.plants()) else { return Grown::default() };
        let ground = sheet.ground();
        let counts = plants.0.iter().filter(|s| want.is_none_or(|w| w.eq_ignore_ascii_case(&s.set))).map(|s| {
            let here = on(ground, at, None);
            (s.plants.iter().filter(|p| here(&s.set, p.at)).count(), &s.set)
        });
        let most = counts.max_by_key(|(n, _)| *n).filter(|(n, _)| *n > 0);
        let area = covered(ground, at).count() as f32 * CELL * CELL;
        Grown {
            set: want.map(str::to_owned).or_else(|| most.map(|(_, set)| set.clone())),
            thick: most.map_or(0.0, |(n, _)| (n as f32 / (area * FULL).max(1.0)).min(1.0)),
        }
    }

    /// What [`Self::layer_plants`] was worked out from: the ground and the
    /// plants as they stand.
    pub(crate) fn layer_plants_key(&self) -> (u64, u64, Vec<(usize, usize)>) {
        let plants = self.session.plants().map(|p| p.0.iter().map(|s| (Arc::as_ptr(&s.plants) as usize, s.plants.len())).collect());
        (self.session.world_rev(), self.terrain.sheet().map_or(0, |s| s.rev()), plants.unwrap_or_default())
    }

    /// Grows the set `to` on the layer `at`, `thick` of [`FULL`], in place of
    /// the plants of `was` there, as one step of Undo. With no `to` they only
    /// go. Answers how many grow there.
    pub fn layer_grow(&mut self, at: usize, was: Option<&str>, to: Option<&str>, thick: f32) -> Result<usize, String> {
        if let Some(why) = self.plants_refusal() {
            return Err(why);
        }
        let ground = self.terrain.sheet().ok_or("the level has no ground sheet")?.ground();
        let have = self.session.plants().ok_or("no level is open")?;
        let mut next: Plants = have.clone();
        for set in [was, to].into_iter().flatten() {
            next = next.without(on(ground, at, Some(set)));
        }
        let points = to.map(|set| grow(ground, at, set, thick, self.session.world().0)).unwrap_or_default();
        if let Some(set) = to.filter(|_| !points.is_empty()) {
            next = next.with(set, &points.iter().map(plant).collect::<Vec<_>>());
        }
        if let Some(why) = next.problem() {
            return Err(why);
        }
        if next == *have {
            return Ok(points.len());
        }
        let label = if points.is_empty() { "Take a layer's plants off".to_owned() } else { format!("Grow {}", words(points.len())) };
        self.session.apply(Command { label, ops: vec![Op::Plants(next)], merge: None }).map_err(|e| e.to_string())?;
        Ok(points.len())
    }
}
