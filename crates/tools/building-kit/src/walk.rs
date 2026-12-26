//! Walking through a room (docs/apps/studio/building-tool.md, "Checks"): its
//! floor as small cells, less those a person cannot stand in for something
//! that is in the way, and the parts that hang together.

use std::collections::BTreeMap;

use crate::cells;
use crate::check::Limits;
use crate::geom::{EMPTY, Vec2, Vec3, clipped, grow, segment_distance};
use crate::make::Stand;
use crate::need::{Need, What};
use crate::plan::{Doorway, Plan, Stairs, holds};

/// A cell's side.
const CELL: f32 = 0.125;
/// How far from a doorway or a stair the room may start.
const NEAR: f32 = 1.0;
/// The least floor, in square units, that counts as a part of a room.
const PART: f32 = 1.0;

/// A storey and a room of it.
pub(crate) type Place = (usize, usize);

/// A way into a room.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub room: Place,
    pub at: Vec3,
    /// "the doorway to Gallery".
    pub name: String,
}

/// The room of a storey that a doorway or stairs name; none is the open air.
fn place(plan: &Plan, floor: usize, name: &str) -> Option<Place> {
    let rooms = &plan.floors.get(floor)?.rooms;
    Some((floor, rooms.iter().position(|r| r.name == name)?))
}

/// The ways into the two sides of a doorway with its sill's middle `at`;
/// none for the open air.
pub(crate) fn through(plan: &Plan, d: &Doorway, at: Vec3) -> [Option<Entry>; 2] {
    [0, 1].map(|k| {
        Some(Entry {
            room: place(plan, d.floor, &d.between[k])?,
            at,
            name: format!("the doorway to {}", d.between[1 - k]),
        })
    })
}

/// The ways into the rooms at the foot and the head of stairs.
pub(crate) fn climbs(plan: &Plan, s: &Stairs, foot: Vec3, head: Vec3) -> [Option<Entry>; 2] {
    let entry = |floor, name: &str, at, says| {
        Some(Entry {
            room: place(plan, floor, name)?,
            at,
            name: says,
        })
    };
    [
        entry(s.floor, &s.from, foot, format!("the stairs to {}", s.to)),
        entry(
            s.floor + 1,
            &s.to,
            head,
            format!("the stairs from {}", s.from),
        ),
    ]
}

/// A room's floor.
#[derive(Clone, Debug)]
pub(crate) struct Ground {
    low: Vec2,
    size: [usize; 2],
    /// What is in the room and not over a stairwell.
    floor: Vec<bool>,
    /// How many pieces stand in each cell.
    taken: Vec<u32>,
    /// The cells each piece takes, for those that take any.
    by: Vec<(usize, Vec<usize>)>,
    /// The part each free cell belongs to, from 1; 0 is not free.
    parts: Vec<usize>,
    /// How many cells each part has. The first is of no part.
    counts: Vec<usize>,
    /// The largest part, 0 when nothing is free.
    pub main: usize,
}

/// What keeps a person from part of a room.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cut {
    /// The way in that does not lead to the most of the room, by its place
    /// in the entries.
    pub entry: usize,
    /// The piece that would open it most if it went.
    pub by: Option<usize>,
}

impl Ground {
    fn new(
        plan: &Plan,
        (f, r): Place,
        needs: &[Need],
        stands: &[Stand],
        limits: &Limits,
    ) -> Ground {
        let ring = plan.floors[f].rooms[r].ring();
        let level = plan.level(f);
        let mut bounds = EMPTY;
        for p in &ring {
            grow(&mut bounds, [p[0], p[1], level]);
        }
        let low = [bounds[0][0], bounds[0][1]];
        let size = [0, 1].map(|k| ((bounds[1][k] - low[k]) / CELL - 1e-3).ceil().max(0.0) as usize);
        let sheet = needs
            .iter()
            .find(|n| n.what == What::Floor && n.room == Some([f, r]));
        let count = size[0] * size[1];
        let mut ground = Ground {
            low,
            size,
            floor: vec![false; count],
            taken: vec![0; count],
            by: Vec::new(),
            parts: Vec::new(),
            counts: Vec::new(),
            main: 0,
        };
        for c in 0..count {
            let p = ground.middle(c);
            // The floor's own sheet starts at the same corner.
            let [i, j] = [0, 1].map(|k| ((p[k] - low[k]) / cells::CELL) as usize);
            let over_stairs = sheet.is_some_and(|n| n.keep.get(i, j));
            ground.floor[c] = holds(&ring, p) && !over_stairs;
        }
        // Half a cell less than a person, so a way just wide enough has a
        // cell's middle in it.
        let half = 0.5 * limits.width - 0.5 * CELL;
        let up = [level + limits.climb + 0.01, level + limits.height];
        for (k, s) in stands.iter().enumerate() {
            let takes = ground.under(s, half, up);
            for &c in &takes {
                ground.taken[c] += 1;
            }
            if !takes.is_empty() {
                ground.by.push((k, takes));
            }
        }
        ground.flood();
        ground
    }

    fn middle(&self, c: usize) -> Vec2 {
        let at = [c % self.size[0], c / self.size[0]];
        [0, 1].map(|k| self.low[k] + (at[k] as f32 + 0.5) * CELL)
    }

    /// The cells round `p`, up to `far` along x and y from the box `p`.
    fn round(&self, low: Vec2, high: Vec2, far: f32) -> impl Iterator<Item = usize> + use<> {
        let cell =
            |k: usize, x: f32| ((x - self.low[k]) / CELL).clamp(0.0, self.size[k] as f32) as usize;
        let [a, b] = [0, 1].map(|k| [cell(k, low[k] - far), cell(k, high[k] + far + CELL)]);
        let wide = self.size[0];
        (b[0]..b[1]).flat_map(move |j| (a[0]..a[1]).map(move |i| j * wide + i))
    }

    /// The cells whose middles are within `half` of a part of a piece that
    /// is between two heights.
    fn under(&self, s: &Stand, half: f32, up: [f32; 2]) -> Vec<usize> {
        let mut out = Vec::new();
        if s.bounds[1][2] < up[0] || s.bounds[0][2] > up[1] {
            return out;
        }
        let between = [
            [f32::NEG_INFINITY, f32::NEG_INFINITY, up[0]],
            [f32::INFINITY, f32::INFINITY, up[1]],
        ];
        for face in &s.faces {
            let flat: Vec<Vec3> = clipped(face, &between, 2..3)
                .into_iter()
                .map(|p| [p[0], p[1], 0.0])
                .collect();
            if flat.is_empty() {
                continue;
            }
            let mut bounds = EMPTY;
            for &p in &flat {
                grow(&mut bounds, p);
            }
            let [low, high] = bounds.map(|p| [p[0], p[1]]);
            let near = |&c: &usize| is_near(&flat, self.middle(c), half);
            out.extend(self.round(low, high, half).filter(near));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn is_free(&self, c: usize) -> bool {
        self.floor[c] && self.taken[c] == 0
    }

    /// Finds the parts.
    fn flood(&mut self) {
        self.parts = vec![0; self.floor.len()];
        self.counts = vec![0];
        let [wide, deep] = self.size;
        for start in 0..self.floor.len() {
            if !self.is_free(start) || self.parts[start] != 0 {
                continue;
            }
            let part = self.counts.len();
            self.parts[start] = part;
            let mut next = vec![start];
            let mut count = 0;
            while let Some(c) = next.pop() {
                count += 1;
                let (i, j) = (c % wide, c / wide);
                for y in j.saturating_sub(1)..(j + 2).min(deep) {
                    for x in i.saturating_sub(1)..(i + 2).min(wide) {
                        let c = y * wide + x;
                        if self.is_free(c) && self.parts[c] == 0 {
                            self.parts[c] = part;
                            next.push(c);
                        }
                    }
                }
            }
            self.counts.push(count);
        }
        // The first of the largest.
        self.main = 0;
        for part in 1..self.counts.len() {
            if self.counts[part] > self.counts[self.main] {
                self.main = part;
            }
        }
    }

    /// The part a way in leads to: the main one when that starts near it,
    /// else the nearest; 0 when it leads nowhere.
    pub fn part_at(&self, p: Vec3) -> usize {
        let p = [p[0], p[1]];
        let far = |c: usize| {
            let m = self.middle(c);
            (m[0] - p[0]).powi(2) + (m[1] - p[1]).powi(2)
        };
        self.round(p, p, NEAR)
            .filter(|&c| self.parts[c] != 0)
            .map(|c| (self.parts[c] != self.main, far(c), self.parts[c]))
            .filter(|(_, far, _)| *far <= NEAR * NEAR)
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map_or(0, |(_, _, part)| part)
    }

    /// The floor with one piece gone, and how many cells that frees.
    fn without(&self, takes: &[usize]) -> (Ground, usize) {
        let mut out = self.clone();
        let mut freed = 0;
        for &c in takes {
            out.taken[c] -= 1;
            freed += usize::from(out.is_free(c));
        }
        out.flood();
        (out, freed)
    }

    fn leads_on(&self, entry: &Entry) -> bool {
        let part = self.part_at(entry.at);
        part != 0 && part == self.main
    }

    /// What cuts the room up: a way in that does not lead to its largest
    /// part, or a largest part that is less than half of it.
    fn cut(&self, room: Place, entries: &[Entry]) -> Option<Cut> {
        let ways = || entries.iter().enumerate().filter(|(_, e)| e.room == room);
        let shut = ways().find(|(_, e)| !self.leads_on(e));
        let free: usize = self.counts.iter().sum();
        let most = self.counts[self.main];
        let (entry, way) = match shut {
            Some(found) => found,
            None if 2 * most < free => ways().next()?,
            None => return None,
        };
        let part = (PART / (CELL * CELL)) as usize;
        let mut best: Option<((bool, usize), usize)> = None;
        for (stand, takes) in &self.by {
            let (open, freed) = self.without(takes);
            let now = open.counts[open.main];
            let leads = shut.is_some() && open.leads_on(way);
            let gains = leads || now > most + freed + part;
            if gains && best.is_none_or(|b| (leads, now) > b.0) {
                best = Some(((leads, now), *stand));
            }
        }
        Some(Cut {
            entry,
            by: best.map(|b| b.1),
        })
    }
}

/// The floors of the rooms that have a way in.
pub(crate) fn grounds(
    plan: &Plan,
    needs: &[Need],
    stands: &[Stand],
    entries: &[Entry],
    limits: &Limits,
) -> BTreeMap<Place, Ground> {
    let mut out = BTreeMap::new();
    for e in entries {
        out.entry(e.room)
            .or_insert_with(|| Ground::new(plan, e.room, needs, stands, limits));
    }
    out
}

/// What cuts rooms up, a room at a time.
pub(crate) fn cuts(grounds: &BTreeMap<Place, Ground>, entries: &[Entry]) -> Vec<Cut> {
    grounds
        .iter()
        .filter_map(|(&room, ground)| ground.cut(room, entries))
        .collect()
}

/// Whether `p` is within `far` of a flat convex shape, which may be a line.
fn is_near(shape: &[Vec3], p: Vec2, far: f32) -> bool {
    let p = [p[0], p[1], 0.0];
    let edges = || (0..shape.len()).map(|i| (shape[i], shape[(i + 1) % shape.len()]));
    if edges().any(|(a, b)| segment_distance(a, b, p) <= far) {
        return true;
    }
    let turn = |a: Vec3, b: Vec3| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let turns = || edges().map(|(a, b)| turn(a, b));
    let area: f32 = turns().sum();
    area.abs() > 1e-6 && turns().all(|t| t * area >= 0.0)
}

#[cfg(test)]
#[path = "walk_tests.rs"]
mod tests;
