//! `building.yaml` (docs/apps/studio/building-tool.md, "The plan"): what a
//! person draws. Rooms are polygons on a grid, a storey at a time, with the
//! doorways and stairs between them. The pieces placed are kept with it, by
//! name: nothing of the disc is.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::geom::{Transform, Vec2, Vec3};
use crate::modules::ModuleId;
use crate::{Error, Result};

/// The document's version.
const VERSION: u32 = 1;
/// The name a doorway gives the open air.
pub const OUTSIDE: &str = "outside";
/// How far off a wall's line a doorway may be drawn.
const ON_LINE: f32 = 0.3;

/// A building.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub version: u32,
    /// A [`Style::key`](crate::Style::key).
    pub style: String,
    /// The same seed gives the same building.
    pub seed: u64,
    /// Corners lie on multiples of this, in world units.
    #[serde(default = "half")]
    pub grid: f32,
    /// From a ceiling to the floor over it.
    #[serde(default = "half")]
    pub slab: f32,
    /// Where its own 0, 0 stands in the level. Everything else is
    /// measured from there.
    #[serde(default, skip_serializing_if = "is_here")]
    pub at: Vec3,
    /// Whether it is seen from outside. Off for rooms cut into rock.
    #[serde(default = "yes")]
    pub outside: bool,
    /// Storeys, the lowest first.
    pub floors: Vec<Floor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doorways: Vec<Doorway>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stairs: Vec<Stairs>,
    #[serde(default)]
    pub weathering: Weathering,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Placed>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub name: String,
    /// From this floor to the next.
    pub height: f32,
    pub rooms: Vec<Room>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub name: String,
    /// Its corners in order, either way round.
    pub outline: Vec<Vec2>,
    #[serde(default)]
    pub roof: Roof,
}

/// What is over a room.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Roof {
    #[default]
    Closed,
    /// The sky: a terrace or a yard.
    Open,
    /// Closed but for the middle, which lets light in.
    Gap,
}

/// A way between two rooms of a storey, or out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Doorway {
    /// Into [`Plan::floors`].
    pub floor: usize,
    /// Two rooms, or a room and [`OUTSIDE`].
    pub between: [String; 2],
    /// Its middle, on the wall between them.
    pub at: Vec2,
    /// The least it may be.
    pub width: f32,
    pub height: f32,
}

/// A way up to the next storey.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stairs {
    pub floor: usize,
    /// The room it starts in, and the one over it that it reaches.
    pub from: String,
    pub to: String,
    /// The middle of its foot.
    pub at: Vec2,
    /// The way it climbs.
    pub toward: Vec2,
}

/// Which pieces are liked, both from 0 to 1. Nothing is ever broken or
/// dirtied: the levels have pieces that are.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weathering {
    /// Moss and dirt.
    #[serde(default)]
    pub weathered: f32,
    /// Broken edges.
    #[serde(default)]
    pub collapsed: f32,
}

/// A module standing in a building.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placed {
    pub module: ModuleId,
    pub at: Transform,
    /// What it was put there to close.
    pub closes: String,
    /// Stays when the building is made again.
    #[serde(default, skip_serializing_if = "is_off")]
    pub locked: bool,
    /// Its glowing strips are on. They are built unlit otherwise.
    #[serde(default, skip_serializing_if = "is_off")]
    pub lit: bool,
}

fn half() -> f32 {
    0.5
}

fn yes() -> bool {
    true
}

fn is_here(at: &Vec3) -> bool {
    *at == [0.0; 3]
}

fn is_off(on: &bool) -> bool {
    !on
}

/// Twice the area of a polygon, above zero when it runs counter-clockwise.
fn twice_area(ring: &[Vec2]) -> f32 {
    let next = ring.iter().cycle().skip(1);
    ring.iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum()
}

/// Whether a point lies in a polygon.
pub(crate) fn holds(ring: &[Vec2], p: Vec2) -> bool {
    let next = ring.iter().cycle().skip(1);
    let crossed = ring
        .iter()
        .zip(next)
        .filter(|(a, b)| {
            (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        })
        .count();
    crossed % 2 == 1
}

/// How far apart two points are.
fn apart(a: Vec2, b: Vec2) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

/// Whether two stretches cross or touch, but for ends they share.
fn cross(a: [Vec2; 2], b: [Vec2; 2]) -> bool {
    let side =
        |[p, q]: [Vec2; 2], r: Vec2| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    let (c, d) = (side(a, b[0]), side(a, b[1]));
    let (e, f) = (side(b, a[0]), side(b, a[1]));
    (c > 0.0) != (d > 0.0) && (e > 0.0) != (f > 0.0) && c * d != 0.0 && e * f != 0.0
}

/// One wall of a room: a side of its outline, the room on the left.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Side {
    pub from: Vec2,
    /// Level and one long.
    pub along: Vec2,
    pub length: f32,
}

impl Side {
    /// How far along a point is, and how far off to the left.
    pub fn place(&self, p: Vec2) -> [f32; 2] {
        let d = [p[0] - self.from[0], p[1] - self.from[1]];
        let [x, y] = self.along;
        [d[0] * x + d[1] * y, d[1] * x - d[0] * y]
    }

    pub fn holds(&self, p: Vec2) -> bool {
        let [along, off] = self.place(p);
        off.abs() <= ON_LINE && along > 0.0 && along < self.length
    }

    /// The stretch of it that `other`, the wall of a room on the other
    /// side, runs back along.
    pub fn shared(&self, other: &Side) -> Option<[f32; 2]> {
        let back = self.along[0] * other.along[0] + self.along[1] * other.along[1];
        let to = [0, 1].map(|k| other.from[k] + other.along[k] * other.length);
        let ([a, off], [b, far]) = (self.place(to), self.place(other.from));
        let (low, high) = (a.max(0.0), b.min(self.length));
        let line = back < -0.999 && off.abs() < 0.01 && far.abs() < 0.01;
        (line && high - low > 0.01).then_some([low, high])
    }
}

impl Room {
    /// Its corners counter-clockwise.
    pub(crate) fn ring(&self) -> Vec<Vec2> {
        let mut ring = self.outline.clone();
        if twice_area(&ring) < 0.0 {
            ring.reverse();
        }
        ring
    }

    pub(crate) fn sides(&self) -> Vec<Side> {
        let ring = self.ring();
        let next = ring.iter().cycle().skip(1);
        ring.iter()
            .zip(next)
            .map(|(&from, &to)| {
                let length = apart(from, to);
                Side {
                    from,
                    along: [(to[0] - from[0]) / length, (to[1] - from[1]) / length],
                    length,
                }
            })
            .collect()
    }
}

fn wrong<T>(what: String) -> Result<T> {
    Err(Error::Plan(what))
}

impl Plan {
    /// Reads and checks a document.
    pub fn parse(yaml: &str) -> Result<Plan> {
        let plan: Plan = serde_yaml_ng::from_str(yaml).map_err(|e| Error::Plan(e.to_string()))?;
        plan.check()?;
        Ok(plan)
    }

    /// The same plan gives the same text.
    pub fn to_yaml(&self) -> Result<String> {
        serde_yaml_ng::to_string(self).map_err(|e| Error::Plan(e.to_string()))
    }

    /// How high a storey's floor is; one past the last is the roof's.
    pub fn level(&self, floor: usize) -> f32 {
        self.floors.iter().take(floor).map(|f| f.height).sum()
    }

    pub fn room(&self, floor: usize, name: &str) -> Option<&Room> {
        self.floors
            .get(floor)?
            .rooms
            .iter()
            .find(|r| r.name == name)
    }

    /// Whether it can be built at all, in a sentence when it cannot.
    pub fn check(&self) -> Result<()> {
        if self.version != VERSION {
            return wrong(format!(
                "This plan is version {}, and this reads version {VERSION}.",
                self.version
            ));
        }
        if !(self.grid > 0.0 && self.grid <= 16.0) || !(0.0..=4.0).contains(&self.slab) {
            return wrong("The grid must be over 0 and the slab 0 to 4 units.".into());
        }
        if self.at.iter().any(|x| !x.is_finite()) {
            return wrong("The place it stands at must be three numbers.".into());
        }
        let share = 0.0..=1.0;
        let w = &self.weathering;
        if !share.contains(&w.weathered) || !share.contains(&w.collapsed) {
            return wrong("Weathered and collapsed go from 0 to 1.".into());
        }
        if self.floors.iter().all(|f| f.rooms.is_empty()) {
            return wrong("The plan has no room.".into());
        }
        for floor in &self.floors {
            self.check_floor(floor)?;
        }
        for d in &self.doorways {
            self.check_doorway(d)?;
        }
        for s in &self.stairs {
            self.check_stairs(s)?;
        }
        Ok(())
    }

    fn check_floor(&self, floor: &Floor) -> Result<()> {
        if !(floor.height > self.slab + 0.5 && floor.height <= 64.0) {
            return wrong(format!(
                "{} is {} units high: it must be over {} and up to 64.",
                floor.name,
                floor.height,
                self.slab + 0.5
            ));
        }
        let mut names = BTreeSet::new();
        for room in &floor.rooms {
            if room.name.is_empty() || room.name == OUTSIDE || !names.insert(&room.name) {
                return wrong(format!(
                    "{} needs a name for each room, no two the same and none \"{OUTSIDE}\".",
                    floor.name
                ));
            }
            self.check_outline(room)?;
        }
        for (i, a) in floor.rooms.iter().enumerate() {
            for b in &floor.rooms[i + 1..] {
                if overlap(&a.ring(), &b.ring(), self.grid) {
                    return wrong(format!("{} and {} overlap.", a.name, b.name));
                }
            }
        }
        Ok(())
    }

    fn check_outline(&self, room: &Room) -> Result<()> {
        let (name, ring) = (&room.name, room.ring());
        let on_grid = |x: f32| {
            let steps = x / self.grid;
            x.abs() <= 1000.0 && (steps - steps.round()).abs() < 1e-3
        };
        if ring.len() < 3 || !ring.iter().flatten().all(|&x| on_grid(x)) {
            return wrong(format!(
                "{name} needs three corners or more, on the grid of {}.",
                self.grid
            ));
        }
        let ends = |i: usize| [ring[i], ring[(i + 1) % ring.len()]];
        let crosses = (0..ring.len()).any(|i| (i + 1..ring.len()).any(|k| cross(ends(i), ends(k))));
        let flat = (0..ring.len()).any(|i| apart(ends(i)[0], ends(i)[1]) < 1e-3);
        if crosses || flat || twice_area(&ring) < 2.0 {
            return wrong(format!(
                "{name} must be one square unit or more, with walls that do not cross."
            ));
        }
        Ok(())
    }

    fn check_doorway(&self, d: &Doorway) -> Result<()> {
        let [a, b] = &d.between;
        let Some(floor) = self.floors.get(d.floor) else {
            return wrong(format!("The doorway between {a} and {b} is on no storey."));
        };
        for name in &d.between {
            if name != OUTSIDE && self.room(d.floor, name).is_none() {
                return wrong(format!(
                    "{} has no room {name} for its doorway.",
                    floor.name
                ));
            }
        }
        if a == b {
            return wrong(format!("A doorway joins {a} to itself."));
        }
        let room = floor.height - self.slab;
        if !(d.width >= 0.25 && d.width <= 64.0 && d.height >= 0.25 && d.height <= room) {
            return wrong(format!(
                "The doorway between {a} and {b} is {} wide and {} high: it must fit a storey of {room}.",
                d.width, d.height
            ));
        }
        if self.wall_of(d).is_none() {
            return wrong(format!(
                "The doorway at {}, {} is not on a wall between {a} and {b}.",
                d.at[0], d.at[1]
            ));
        }
        Ok(())
    }

    /// The plan with one wall of a room moved out by `by` units, inwards
    /// when that is less than zero. Everything on the same line that touches
    /// it goes with it: the walls of the rooms behind it, and the doorways.
    /// Refused, in a sentence, when that is no plan.
    pub fn move_wall(&self, floor: usize, room: usize, wall: usize, by: f32) -> Result<Plan> {
        let walls: Vec<Vec<Side>> = match self.floors.get(floor) {
            Some(f) => f.rooms.iter().map(Room::sides).collect(),
            None => return wrong("There is no such storey.".into()),
        };
        let Some(first) = walls.get(room).and_then(|w| w.get(wall)) else {
            return wrong("There is no such wall.".into());
        };
        // Each wall that goes, as its room and side, and its reach along the
        // first one.
        let mut goes: Vec<([usize; 2], [f32; 2])> = vec![([room, wall], [0.0, first.length])];
        let mut next = 0;
        while next < goes.len() {
            let (_, [low, high]) = goes[next];
            next += 1;
            for (r, sides) in walls.iter().enumerate() {
                for (s, side) in sides.iter().enumerate() {
                    let end = [0, 1].map(|k| side.from[k] + side.along[k] * side.length);
                    let ([a, off], [b, far]) = (first.place(side.from), first.place(end));
                    let reach = [a.min(b), a.max(b)];
                    let on_line = off.abs() < 0.01 && far.abs() < 0.01;
                    let touches = reach[0] < high - 0.01 && reach[1] > low + 0.01;
                    if on_line && touches && goes.iter().all(|g| g.0 != [r, s]) {
                        goes.push(([r, s], reach));
                    }
                }
            }
        }
        // A room lies on the left of its walls.
        let out = [first.along[1] * by, -first.along[0] * by];
        let mut plan = self.clone();
        for ([r, s], _) in &goes {
            let ring = plan.floors[floor].rooms[*r].ring();
            let count = ring.len();
            let mut moved = ring;
            for corner in [*s, (*s + 1) % count] {
                for k in 0..2 {
                    moved[corner][k] += out[k];
                }
            }
            plan.floors[floor].rooms[*r].outline = moved;
        }
        for d in plan.doorways.iter_mut().filter(|d| d.floor == floor) {
            let [along, off] = first.place(d.at);
            let on = |g: &([usize; 2], [f32; 2])| along > g.1[0] && along < g.1[1];
            if off.abs() <= ON_LINE && goes.iter().any(on) {
                for k in 0..2 {
                    d.at[k] += out[k];
                }
            }
        }
        plan.check()?;
        Ok(plan)
    }

    /// The room and the wall of it a doorway is in. The wall is the other
    /// room's too, or no room's when the doorway leads out.
    pub(crate) fn wall_of(&self, d: &Doorway) -> Option<(usize, usize)> {
        let rooms = &self.floors.get(d.floor)?.rooms;
        let on = |name: &String| {
            let room = rooms.iter().position(|r| r.name == *name)?;
            let side = rooms[room].sides().iter().position(|s| s.holds(d.at))?;
            Some((room, side))
        };
        let others: Vec<&String> = rooms
            .iter()
            .filter(|r| r.sides().iter().any(|s| s.holds(d.at)))
            .map(|r| &r.name)
            .collect();
        let real = d.between.iter().filter(|n| *n != OUTSIDE).count();
        let asked = d.between.iter().filter(|n| others.contains(n)).count();
        if asked != real || others.len() != real {
            return None;
        }
        d.between.iter().find_map(on)
    }

    fn check_stairs(&self, s: &Stairs) -> Result<()> {
        let from = self.room(s.floor, &s.from);
        if from.is_none() || self.room(s.floor + 1, &s.to).is_none() {
            return wrong(format!(
                "The stairs from {} to {} need both rooms, one storey apart.",
                s.from, s.to
            ));
        }
        if !from.is_some_and(|r| holds(&r.ring(), s.at)) {
            return wrong(format!("The stairs' foot is not in {}.", s.from));
        }
        if !(apart([0.0; 2], s.toward) > 1e-3) {
            return wrong("The stairs need a way to climb.".into());
        }
        Ok(())
    }
}

/// Whether two rooms have any of the grid's squares in common, each looked
/// at in a few places so a slanted wall counts.
fn overlap(a: &[Vec2], b: &[Vec2], grid: f32) -> bool {
    let step = 0.5 * grid;
    let low = |k: usize| a.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
    let high = |k: usize| a.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
    let count = |k: usize| ((high(k) - low(k)) / step).ceil() as usize;
    let at = |k: usize, i: usize| low(k) + (i as f32 + 0.5) * step;
    (0..count(0)).any(|i| {
        (0..count(1)).any(|j| {
            let p = [at(0, i), at(1, j)];
            holds(a, p) && holds(b, p) && !on_rim(a, p) && !on_rim(b, p)
        })
    })
}

fn on_rim(ring: &[Vec2], p: Vec2) -> bool {
    let next = ring.iter().cycle().skip(1);
    let at = |q: &Vec2| -> Vec3 { [q[0], q[1], 0.0] };
    ring.iter()
        .zip(next)
        .any(|(a, b)| crate::geom::segment_distance(at(a), at(b), at(&p)) < 0.02)
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
