//! Checking a building (docs/apps/studio/building-tool.md, "Checks"): what
//! stands is judged, not how it came to stand there, so a building a person
//! moved a piece of is checked the same way. Every finding has a place and
//! a sentence.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::Result;
use crate::crowd::{crowds, walls_of};
use crate::form::{Flight, flight, treads};
use crate::geom::{Vec2, Vec3, add, clipped, dot, length, scale, sub};
use crate::make::{Stand, agree, holes, way_at};
use crate::need::{Need, Stood, clear_stairs, needs, open_ways};
use crate::pieces::Library;
use crate::plan::{Doorway, OUTSIDE, Plan, Stairs, holds};
use crate::profile::Door;
use crate::role::Role;
use crate::walk::{Entry, Place, climbs, cuts, grounds, through};

/// How far in front of and behind a wall something still stands in its
/// doorway.
pub(crate) const DEEP: f32 = 1.0;
/// What is lower than this is stepped over.
pub(crate) const STEP: f32 = 0.3;
/// How much a doorway may be under the width the plan asks for.
const NARROWER: f32 = 0.05;
/// How far a flight's foot may be from where it should be: in the plan, and
/// from the head of the flight before it.
const FOOT: f32 = 1.0;
const NEXT: f32 = 0.5;
/// How far off a storey's height a foot or a head may be.
const LEVEL: f32 = 0.3;
/// The most flights between two storeys.
const FLIGHTS: usize = 8;

/// What a building is held to. The caller has better numbers when it can
/// read the player's own size.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Limits {
    /// The least a person walks through, in world units.
    pub width: f32,
    pub height: f32,
    /// The highest a person gets onto, jumping.
    pub climb: f32,
    /// The most triangles a building may have: a level's collision numbers
    /// its faces in 15 bits (`collision_build::Limits::STRUCTURE`).
    pub faces: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            width: 0.6,
            height: 0.95,
            climb: 0.6,
            faces: 0x7fff,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trouble {
    /// Nothing closes a place.
    Gap,
    /// A doorway is missing, blocked or too small.
    Doorway,
    /// Stairs are missing, end short or are blocked.
    Stairs,
    /// Something stands between the ways into a room, or a way in and the
    /// rest of it.
    Blocked,
    /// No way leads to a room.
    Unreachable,
    /// Two pieces stand in one place.
    Crowded,
    /// A piece is not of the building's style.
    OtherStyle,
    /// The building has too many faces.
    Faces,
}

/// Something wrong with a building.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    pub trouble: Trouble,
    pub at: Vec3,
    pub says: String,
}

/// A part of a room's floor; `None` is the open air.
type Spot = Option<(Place, usize)>;

struct Checker<'a> {
    plan: &'a Plan,
    library: &'a Library,
    limits: Limits,
    stands: Vec<Stand>,
    needs: Vec<Need>,
    /// The clear ways into the rooms, and which of them lead to each other,
    /// `None` for the open air.
    entries: Vec<Entry>,
    ways: Vec<[Option<usize>; 2]>,
    found: Vec<Finding>,
}

/// Everything wrong with `plan` as its pieces stand, sorted by what it is.
pub fn check(plan: &Plan, library: &Library, limits: &Limits) -> Result<Vec<Finding>> {
    let mut checker = opened(plan, library, limits)?;
    checker.gaps();
    checker.crowds();
    checker.rooms();
    checker.found.sort_by_key(|f| f.trouble);
    Ok(checker.found)
}

/// What `plan` needs closed and what of it stands, with its doorways and
/// stairs left open.
pub(crate) fn needs_left(plan: &Plan, library: &Library) -> Result<(Vec<Need>, Vec<Stand>)> {
    let checker = opened(plan, library, &Limits::default())?;
    Ok((checker.needs, checker.stands))
}

fn opened<'a>(plan: &'a Plan, library: &'a Library, limits: &Limits) -> Result<Checker<'a>> {
    agree(plan, library)?;
    let mut checker = Checker {
        plan,
        library,
        limits: *limits,
        stands: Vec::new(),
        needs: needs(plan),
        entries: Vec::new(),
        ways: Vec::new(),
        found: Vec::new(),
    };
    checker.pieces();
    for d in &plan.doorways {
        checker.doorway(d);
    }
    for s in &plan.stairs {
        checker.stairs(s);
    }
    Ok(checker)
}

impl Checker<'_> {
    fn says(&mut self, trouble: Trouble, at: Vec3, says: String) {
        self.found.push(Finding { trouble, at, says });
    }

    /// Stands every piece of the style, and counts faces.
    fn pieces(&mut self) {
        let library = self.library;
        let places: BTreeMap<_, _> = library.modules.iter().map(|m| &m.id).zip(0..).collect();
        let mut faces: BTreeMap<usize, usize> = BTreeMap::new();
        for p in &self.plan.pieces {
            let Some(&index) = places.get(&p.module) else {
                let says = format!(
                    "{} is not in {}, and a building has one style.",
                    p.module, library.style.name
                );
                self.says(Trouble::OtherStyle, p.at.offset, says);
                continue;
            };
            *faces.entry(index).or_insert(0) += library.modules[index].faces.len();
            let mut stand = Stand::new(library, index, p.clone());
            stand.on = walls_of(&self.needs, &stand);
            self.stands.push(stand);
        }
        let whole: usize = faces.values().sum();
        let most = faces
            .into_iter()
            .reduce(|a, b| if b.1 > a.1 { b } else { a });
        if let Some((module, count)) = most.filter(|_| whole > self.limits.faces) {
            let first = self.stands.iter().find(|s| s.module == module);
            let at = first.map_or([0.0; 3], |s| s.placed.at.offset);
            let says = format!(
                "The building has {whole} faces, and may have {}. {} has the most of them, {count}.",
                self.limits.faces, library.modules[module].id
            );
            self.says(Trouble::Faces, at, says);
        }
    }

    /// A clear way between two places.
    fn way(&mut self, ends: [Option<Entry>; 2]) {
        let ends = ends.map(|end| {
            self.entries.push(end?);
            Some(self.entries.len() - 1)
        });
        self.ways.push(ends);
    }

    fn doorway(&mut self, d: &Doorway) {
        let Some((room, side)) = self.plan.wall_of(d) else {
            return;
        };
        let wall = Some([d.floor, room, side]);
        let Some(need) = self.needs.iter().find(|n| n.wall == wall) else {
            return;
        };
        let sill = need.place([d.at[0], d.at[1], need.origin[2]])[0];
        let here = need.point([sill, 0.0, 0.0]);
        let faces = self.stands.iter().flat_map(|s| &s.faces);
        let clear = clear(need, faces, sill, d.width, self.limits.height);
        let name = format!("The doorway between {} and {}", d.between[0], d.between[1]);

        let asked = Door {
            width: d.width,
            height: d.height,
        };
        let stands = way_at(self.library, &self.stands, here);
        let (at, size) = stands.unwrap_or((here, asked));
        open_ways(&mut self.needs, here, at, size);

        let Limits { width, height, .. } = self.limits;
        let passes = clear >= width - 1e-3;
        if passes {
            self.way(through(self.plan, d, at));
        }
        let says = if stands.is_none() {
            format!("{name} is missing: no piece with a way through stands there.")
        } else if clear < 0.05 {
            format!("{name} is blocked, or lower than the {height:.2} a person needs.")
        } else if !passes {
            format!("{name} is {clear:.2} wide, and a person needs {width:.2}.")
        } else if clear < d.width - NARROWER {
            format!(
                "{name} is {clear:.2} wide, and the plan asks for {:.2}.",
                d.width
            )
        } else {
            return;
        };
        self.says(Trouble::Doorway, here, says);
    }

    fn stairs(&mut self, s: &Stairs) {
        let name = format!("The stairs from {} to {}", s.from, s.to);
        let foot = self.plan.level(s.floor);
        let top = self.plan.level(s.floor + 1);
        let start = [s.at[0], s.at[1], foot];
        let flights: Vec<(usize, Climb)> = self
            .stands
            .iter()
            .enumerate()
            .filter(|(_, s)| s.role == Role::Stairs)
            .filter_map(|(i, s)| Some((i, Climb::of(self.library, s)?)))
            .collect();

        let mut chain: Vec<(usize, Climb)> = Vec::new();
        let mut from = start;
        for _ in 0..FLIGHTS {
            let near = if chain.is_empty() { FOOT } else { NEXT };
            let next = flights
                .iter()
                .filter(|(i, _)| chain.iter().all(|c| c.0 != *i))
                .map(|f| (length(sub(f.1.foot, from)), f))
                .filter(|(far, _)| *far <= near)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, &(i, climb))) = next else { break };
            from = climb.head;
            chain.push((i, climb));
            if from[2] >= top - LEVEL {
                break;
            }
        }
        let Some(&(_, last)) = chain.last() else {
            let says = format!("{name} are missing: none start there.");
            return self.says(Trouble::Stairs, start, says);
        };
        let faces: Vec<Stood> = chain
            .iter()
            .flat_map(|(i, _)| treads(&self.stands[*i].faces))
            .copied()
            .collect();
        clear_stairs(&mut self.needs, &faces, [foot, top - foot], self.plan.slab);

        let past = add(last.head, scale(last.toward, 0.25));
        let to = self.plan.room(s.floor + 1, &s.to);
        let lands = to.is_some_and(|r| holds(&r.ring(), [past[0], past[1]]));
        if (last.head[2] - top).abs() > LEVEL || !lands {
            let says = format!(
                "{name} do not reach it: they end {:.1} up, and the floor is {:.1} up.",
                last.head[2] - foot,
                top - foot
            );
            return self.says(Trouble::Stairs, last.head, says);
        }
        if let Some(at) = self.bump(&chain) {
            let says = format!(
                "{name} are blocked: there is less than {:.2} over a step.",
                self.limits.height
            );
            return self.says(Trouble::Stairs, at, says);
        }
        let first = chain
            .first()
            .map_or(start, |(_, c)| sub(c.foot, scale(c.toward, 0.25)));
        self.way(climbs(self.plan, s, first, past));
    }

    /// The first place up a row of flights where something else is lower
    /// than a head.
    fn bump(&self, chain: &[(usize, Climb)]) -> Option<Vec3> {
        let others: Vec<&Stood> = self
            .stands
            .iter()
            .enumerate()
            .filter(|(i, _)| chain.iter().all(|c| c.0 != *i))
            .flat_map(|(_, s)| &s.faces)
            .collect();
        chain.iter().find_map(|(_, climb)| {
            let d = sub(climb.head, climb.foot);
            let count = ((length(d) / 0.25).ceil() as usize).max(1);
            (0..=count)
                .map(|k| add(climb.foot, scale(d, k as f32 / count as f32)))
                .find(|&p| {
                    let up = [p[2] + STEP, p[2] + self.limits.height];
                    others.iter().any(|f| crosses(f, [p[0], p[1]], up))
                })
        })
    }

    fn gaps(&mut self) {
        for n in 0..self.needs.len() {
            let need = &self.needs[n];
            let name = need.name.clone();
            for hole in holes(need, &self.stands) {
                let [w, h] = hole.size;
                let says = format!("{name}, has a gap {w:.1} by {h:.1}.");
                self.says(Trouble::Gap, hole.at, says);
            }
        }
    }

    fn crowds(&mut self) {
        for c in crowds(&self.needs, &self.stands) {
            let [a, b] = c.stands.map(|k| &self.stands[k].placed.module);
            let [w, d] = c.size;
            let says = format!("{a} and {b} run into each other: they share {w:.1} by {d:.1}.");
            self.says(Trouble::Crowded, c.at, says);
        }
    }

    /// Whether a person can walk to every room: from outside when a doorway
    /// leads there, else from the first room. A room something cuts up is
    /// named for that alone when some way leads into it.
    fn rooms(&mut self) {
        let plan = self.plan;
        let grounds = grounds(plan, &self.needs, &self.stands, &self.entries, &self.limits);
        for cut in cuts(&grounds, &self.entries) {
            let entry = &self.entries[cut.entry];
            let (f, r) = entry.room;
            let room = &plan.floors[f].rooms[r].name;
            let (at, says) = match cut.by.map(|k| &self.stands[k]) {
                Some(s) => {
                    let middle = scale(add(s.bounds[0], s.bounds[1]), 0.5);
                    let says = format!(
                        "{} stands between {} and the rest of {room}.",
                        s.placed.module, entry.name
                    );
                    ([middle[0], middle[1], plan.level(f)], says)
                }
                None => (
                    entry.at,
                    format!("Most of {room} cannot be reached from {}.", entry.name),
                ),
            };
            self.says(Trouble::Blocked, at, says);
        }

        let rooms: Vec<Place> = plan
            .floors
            .iter()
            .enumerate()
            .flat_map(|(f, floor)| (0..floor.rooms.len()).map(move |r| (f, r)))
            .collect();
        let leads_out = plan
            .doorways
            .iter()
            .any(|d| d.between.iter().any(|b| b == OUTSIDE));
        let start: Spot = if leads_out {
            None
        } else {
            rooms
                .first()
                .map(|&r| (r, grounds.get(&r).map_or(0, |g| g.main)))
        };
        let spots: Vec<(Place, usize)> = self
            .entries
            .iter()
            .enumerate()
            .map(
                |(i, e)| match grounds.get(&e.room).map(|g| g.part_at(e.at)) {
                    Some(part) if part != 0 => (e.room, part),
                    // Nowhere to go from here, nor from another like it.
                    _ => (e.room, usize::MAX - i),
                },
            )
            .collect();
        let mut known = vec![start];
        let mut next = 0;
        while let Some(&here) = known.get(next) {
            next += 1;
            for &[a, b] in &self.ways {
                let [a, b] = [a, b].map(|end| end.map(|e| spots[e]));
                for (from, to) in [(a, b), (b, a)] {
                    if from == here && !known.contains(&to) {
                        known.push(to);
                    }
                }
            }
        }
        let name = |(f, r): Place| &plan.floors[f].rooms[r].name;
        let whence = start.map_or(OUTSIDE.to_string(), |(r, _)| name(r).clone());
        let is_known = |room: Place| known.iter().flatten().any(|(r, _)| *r == room);
        for room in rooms.into_iter().filter(|&r| !is_known(r)) {
            let outline = &plan.floors[room.0].rooms[room.1].outline;
            let middle = |k: usize| {
                let sum: f32 = outline.iter().map(|p| p[k]).sum();
                sum / outline.len() as f32
            };
            let says = format!("{} cannot be reached from {whence}.", name(room));
            self.says(
                Trouble::Unreachable,
                [middle(0), middle(1), plan.level(room.0)],
                says,
            );
        }
    }
}

/// A flight where it stands.
#[derive(Copy, Clone, Debug)]
struct Climb {
    foot: Vec3,
    head: Vec3,
    /// Level and one long.
    toward: Vec3,
}

impl Climb {
    fn of(library: &Library, stand: &Stand) -> Option<Climb> {
        let f: Flight = flight(stand.module, &library.modules[stand.module])?;
        let at = &stand.placed.at;
        let foot = at.point([f.foot[0], f.foot[1], 0.0]);
        let toward = at.vector([f.toward[0], f.toward[1], 0.0]);
        let head = add(foot, add(scale(toward, f.run), [0.0, 0.0, f.rise]));
        Some(Climb { foot, head, toward })
    }
}

/// How wide the way through a wall is round `sill`, from a step up to
/// `high`: the widest stretch no face reaches into, of those that lie over
/// the `wide` asked for.
fn clear<'a>(
    need: &Need,
    faces: impl Iterator<Item = &'a Stood>,
    sill: f32,
    wide: f32,
    high: f32,
) -> f32 {
    let room = [
        [f32::NEG_INFINITY, STEP, -DEEP],
        [f32::INFINITY, high - 0.01, DEEP],
    ];
    let mut taken: Vec<[f32; 2]> = faces
        .filter_map(|f| within(&f.map(|p| need.place(p)), &room))
        .collect();
    taken.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let (from, to) = (sill - 0.5 * wide, sill + 0.5 * wide);
    let mut best = 0.0f32;
    let mut reach = 0.0f32;
    // The end of the wall closes the last stretch.
    for [low, high] in taken.into_iter().chain([[need.size[0]; 2]]) {
        if low > reach && low.min(to) - reach.max(from) > 1e-3 {
            best = best.max(low - reach);
        }
        reach = reach.max(high);
    }
    best
}

/// The least and most x of the part of a triangle that is in a box.
fn within(face: &Stood, room: &[Vec3; 2]) -> Option<[f32; 2]> {
    let points = clipped(face, room, 1..3);
    let first = points.first()?[0];
    Some(
        points
            .iter()
            .fold([first; 2], |[low, high], p| [low.min(p[0]), high.max(p[0])]),
    )
}

/// Whether a face passes over the point `p` between two heights.
fn crosses(face: &Stood, p: Vec2, up: [f32; 2]) -> bool {
    let [a, b, c] = *face;
    let turn = |a: Vec3, b: Vec3| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let parts = [turn(b, c), turn(c, a), turn(a, b)];
    let whole: f32 = parts.iter().sum();
    if whole.abs() < 1e-6 || parts.iter().any(|x| x / whole < 0.0) {
        return false;
    }
    let height = dot(parts, [a[2], b[2], c[2]]) / whole;
    height > up[0] && height < up[1]
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
