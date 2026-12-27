//! A building in numbers, so that ours can be held against the game's: how
//! much of its walls has depth, how often its skyline breaks, how many ways
//! it faces, its openings, and what is wrong with it.
//!
//! It is seen from eight ways round, far off, in squares a quarter of a
//! unit wide, and measured on what shows.

use std::collections::{BTreeMap, VecDeque};

use building_kit::geom::{Vec3, dot, normalize, scale, sub};
use building_kit::{Material, MaterialKind};
use serde::Serialize;

use crate::body::bodies;
use crate::mass::{Axis, Mass, Side};
use crate::patch::Block;
use crate::source::HIDDEN;
use crate::stairs::{Stairs, stairs};
use crate::walk::inside;

/// A square's side.
const CELL: f32 = 0.25;
/// Units in ten metres.
const TEN: f32 = 3.281;
/// The ways it is seen from: along its walls first, then between.
const DIAGONAL: f32 = std::f32::consts::FRAC_1_SQRT_2;
const FROM: [[f32; 2]; 8] = [
    [1.0, 0.0],
    [0.0, 1.0],
    [-1.0, 0.0],
    [0.0, -1.0],
    [DIAGONAL, DIAGONAL],
    [-DIAGONAL, DIAGONAL],
    [-DIAGONAL, -DIAGONAL],
    [DIAGONAL, -DIAGONAL],
];
/// Wall that has something this far in front of or behind it, less than the
/// second number, within a unit has depth.
const DEPTH: [f32; 2] = [0.08, 4.0];
/// How many squares a unit is.
const NEAR: usize = 4;
/// A skyline is a line of points no more than this off it.
const SKYLINE: f32 = 0.3;
/// Ways it faces are told apart by about this much, as a share of one.
const WAYS: f32 = 0.2;
/// A way counts when this share of what shows faces it.
const SHOWN: f32 = 0.005;
/// An opening lies this much deeper than the wall on both sides of it and
/// over it, or is lit or glazed. It is between these widths, at least so
/// high, and no wall is looked for further off than the most of each.
const DEEPER: f32 = 0.4;
const WIDE: [f32; 2] = [0.5, 9.0];
const HIGH: [f32; 2] = [0.75, 7.0];
/// The least share of its box it fills, and of its two sides that is wall.
const FILLS: f32 = 0.4;
const FRAMED: f32 = 0.6;
/// How far from an opening its wall is looked for, in squares: past a trim
/// round it. And how deep one that is seen right through is taken to be.
const BESIDE: usize = 6;
const THROUGH: f32 = 2.0;
/// How far before a pane its frame may lie behind it.
const PANE: f32 = 0.3;
/// One this near the ground is a way in, the others are windows.
const SILL: f32 = 0.6;
/// Openings whose sills are this near in height are in one row.
const ROW: f32 = 0.5;
/// The highest flight where a style has none to go by: one storey.
const STOREY: f32 = 5.0;
/// How much further out of step than the style's own a flight may be.
const UNEVEN: f32 = 0.05;
/// The most squares across a picture.
const WIDEST: usize = 1200;

/// The most of a building's area that may lie in bodies that stand on
/// nothing.
const FLOATING: f32 = 0.01;
/// The most that may stand apart from the rest: of a building longer than
/// this, about 120 m, and beyond the style's own.
const LONG: f32 = 39.4;
pub(crate) const APART: f32 = 0.02;
/// With less of its walls having depth than this a building is flat.
const FLAT: f32 = 0.15;
/// A building has a front when a player can walk to this much floor well
/// under its roof, about 9 square metres, and this share of its outside has
/// depth.
const ROOM: f32 = 1.0;
const MOST: f32 = 0.5;
/// With no more than one triangle for so many square units of the box round
/// it, a structure is made to be seen from afar; the second is for one with
/// no door or window.
const COARSE: [f32; 2] = [20.0, 5.0];
/// So many times as high as it is long, it is a spire.
const TALL: f32 = 1.5;
/// A structure with more of its back showing is part of a room.
const SHELL: f32 = 0.15;

/// What a structure is good for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Building,
    /// Tall, with nowhere to go in or made to be seen from afar.
    Spire,
}

/// What a building measures.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize)]
pub struct Judged {
    /// Length, width and height above the ground, in units.
    pub size: Vec3,
    pub faces: usize,
    /// The share of its upright outside that has something standing out of
    /// it or set back in it within a unit.
    pub depth: f32,
    /// Corners of its skyline in ten metres, over all eight ways.
    pub breaks: f32,
    /// How many different ways its outside faces.
    pub ways: usize,
    /// The share of its walls that lean.
    pub leaning: f32,
    /// Openings on its four sides: doorways, windows and arches.
    pub openings: usize,
    /// Those of them on the ground.
    pub doors: usize,
    /// How evenly they are spaced, 1 for just as far apart, where a side
    /// has a row of three or more.
    pub rhythm: Option<f32>,
    /// The share of what shows that is the back of a face: a wall with no
    /// body.
    pub backs: f32,
    /// The length of the holes, and of the foot that hangs over the ground.
    pub holes: f32,
    pub hanging: f32,
    /// The share of its area that is under the ground.
    pub under: f32,
    /// The share of it that is not of its largest body, and that stands on
    /// nothing.
    pub apart: f32,
    pub floating: f32,
    pub stairs: Stairs,
    /// The square units of floor under its roof, a unit or more in from the
    /// open, that a player can walk to from the ground outside.
    pub inside: f32,
}

impl Judged {
    /// Whether there is a way into it that a player can walk to.
    pub fn is_entered(&self) -> bool {
        self.inside >= ROOM
    }

    /// Whether it has a front: a way in, and depth on most of its outside.
    pub fn has_front(&self) -> bool {
        self.is_entered() && self.depth >= MOST
    }

    /// The measures a building is held to its style by, with what a report
    /// calls each.
    pub fn measures(&self) -> [(&'static str, f32); 5] {
        [
            ("outside with depth", self.depth),
            ("skyline corners in 10 m", self.breaks),
            ("ways it faces", self.ways as f32),
            ("walls that lean", self.leaning),
            ("openings", self.openings as f32),
        ]
    }

    /// What it is good for, or why it is neither a building nor a spire.
    /// `doorways` are those that lead on into another structure, which no
    /// one sees from outside.
    pub fn class(&self, doorways: usize) -> Result<Class, &'static str> {
        let [x, y, z] = self.size;
        let round = 2.0 * (x + y) * z + x * y;
        let coarse = round / self.faces.max(1) as f32;
        let is_blind = self.openings + doorways == 0;
        if self.depth < FLAT {
            Err("its walls are flat")
        } else if (is_blind || coarse > COARSE[0]) && z >= TALL * x.max(y) {
            Ok(Class::Spire)
        } else if coarse > COARSE[0] {
            Err("made to be seen from afar")
        } else if is_blind && coarse > COARSE[1] {
            Err("few triangles, no door or window")
        } else {
            Ok(Class::Building)
        }
    }

    /// Whether it is whole: closed, on the ground, with its outside out.
    /// Only such a structure says how far a style goes.
    pub fn is_sound(&self) -> bool {
        self.holes == 0.0
            && self.hanging == 0.0
            && self.backs <= SHELL
            && self.parted(APART).is_none()
            && self.size[2] > 0.0
    }

    /// Why it is not one building, in a sentence. `most` is the share that
    /// may stand apart.
    pub fn parted(&self, most: f32) -> Option<String> {
        let share = |x: f32| format!("{:.0}%", 100.0 * x);
        if self.floating > FLOATING {
            Some(format!("{} of it stands on nothing", share(self.floating)))
        } else if self.under > HIDDEN {
            Some(format!("{} of it is under the ground", share(self.under)))
        } else if self.apart > most {
            Some(format!("{} of it stands apart", share(self.apart)))
        } else if self.size[0].max(self.size[1]) > LONG && self.apart > APART {
            Some("It is a stretch of a level in more than one body".into())
        } else {
            None
        }
    }

    /// What is wrong with its stairs, in a sentence.
    pub fn missteps(&self, band: &Band) -> Option<String> {
        let (own, most) = (&self.stairs, &band.stairs);
        if own.flights == 0 {
            None
        } else if own.broken > most.broken {
            let says = "of its flights of stairs lead nowhere";
            Some(format!("{} {says}", own.broken))
        } else if own.rise > 1.02 * most.rise {
            let says = "units in one go, over a storey";
            Some(format!("Its stairs climb {:.1} {says}", own.rise))
        } else if own.even < most.even - UNEVEN {
            Some("The steps of its stairs are not alike".into())
        } else {
            None
        }
    }

    /// What must never be, in a sentence.
    pub fn wrong(&self, band: &Band) -> Option<String> {
        if self.holes > 0.0 {
            return Some(format!("{:.1} units of edge are open", self.holes));
        }
        if self.hanging > 0.0 {
            let says = "units of its foot do not reach the ground";
            return Some(format!("{:.1} {says}", self.hanging));
        }
        if self.backs > band.backs + 0.01 {
            let share = 100.0 * self.backs;
            return Some(format!("{share:.0}% of what shows is the back of a wall"));
        }
        None
    }
}

/// The least a style's own differ by, in each measure, and what being poorer
/// than its middle counts.
const LEAST: [f32; 5] = [0.1, 0.5, 3.0, 0.1, 2.0];
const POORER: f32 = 0.25;

/// How far a style's own structures go, in each of [`Judged::measures`].
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Band {
    pub low: [f32; 5],
    pub middle: [f32; 5],
    pub high: [f32; 5],
    /// How far apart the middle four fifths of them lie.
    pub spread: [f32; 5],
    /// Each of them.
    pub own: Vec<[f32; 5]>,
    /// The most backs that show of any of them, and the most that stands
    /// apart.
    pub backs: f32,
    pub apart: f32,
    /// The most flights of one that lead nowhere, the highest climb and the
    /// flight furthest out of step.
    pub stairs: Stairs,
}

impl Band {
    pub fn new(own: &[Judged]) -> Band {
        let mut out = Band::default();
        for k in 0..5 {
            let mut all: Vec<f32> = own.iter().map(|j| j.measures()[k].1).collect();
            all.sort_by(f32::total_cmp);
            let at = |share: f32| {
                let last = all.len().saturating_sub(1);
                all.get((share * last as f32).round() as usize).copied()
            };
            out.low[k] = at(0.0).unwrap_or(0.0);
            out.middle[k] = at(0.5).unwrap_or(0.0);
            out.high[k] = at(1.0).unwrap_or(0.0);
            let spread = at(0.9).unwrap_or(0.0) - at(0.1).unwrap_or(0.0);
            out.spread[k] = spread.max(LEAST[k]);
        }
        out.own = own.iter().map(|j| j.measures().map(|m| m.1)).collect();
        out.apart = own.iter().map(|j| j.apart).fold(APART, f32::max);
        out.backs = own.iter().map(|j| j.backs).fold(0.0, f32::max);
        let has = own.iter().map(|j| j.stairs).filter(|s| s.flights > 0);
        let none = Stairs {
            even: 1.0,
            ..Stairs::default()
        };
        out.stairs = has.fold(none, |all, s| Stairs {
            flights: all.flights + s.flights,
            broken: all.broken.max(s.broken),
            rise: all.rise.max(s.rise),
            even: all.even.min(s.even),
            ramps: all.ramps + s.ramps,
        });
        if out.stairs.flights == 0 {
            out.stairs.rise = STOREY;
        }
        out
    }

    /// How far a building's numbers are from those of the structure of the
    /// game they are nearest to, in spreads of the style, and a little for
    /// being poorer than the middle of it. 0 is just like one.
    pub fn off(&self, judged: &Judged) -> f32 {
        let is = judged.measures().map(|m| m.1);
        let from = |own: &[f32; 5]| -> f32 {
            (0..5)
                .map(|k| (is[k] - own[k]).abs() / self.spread[k].max(LEAST[k]))
                .fold(0.0, |sum, x| sum + x)
        };
        let nearest = self.own.iter().map(from).fold(f32::INFINITY, f32::min);
        let poorer = |k: usize| {
            let middle = self.middle[k];
            ((middle - is[k]) / middle.abs().max(LEAST[k])).clamp(0.0, 1.0)
        };
        let poor: f32 = (0..5).map(poorer).sum();
        if self.own.is_empty() {
            0.0
        } else {
            nearest + POORER * poor
        }
    }
}

/// A building seen from far off.
struct Seen {
    wide: usize,
    high: usize,
    /// Where the first square begins, in units.
    left: f32,
    /// By square: how near, and into `faces`.
    cells: Vec<Option<(f32, u32)>>,
    /// By square: how near the nearest glass is.
    glass: Vec<f32>,
}

/// A face as one picture has it.
struct Shown {
    /// Its nearness is `flat[0]` + `flat[1]` across + `flat[2]` up.
    flat: Option<[f32; 3]>,
    normal: Vec3,
    back: bool,
    lit: bool,
}

impl Seen {
    fn at(&self, x: usize, y: usize) -> Option<(f32, u32)> {
        self.cells[y * self.wide + x]
    }

    /// The height of the skyline over each column, in units.
    fn skyline(&self) -> Vec<f32> {
        let top = |x: usize| (0..self.high).rev().find(|y| self.at(x, *y).is_some());
        (0..self.wide)
            .map(|x| top(x).map_or(0.0, |y| (y + 1) as f32 * CELL))
            .collect()
    }
}

/// Where a line keeps to fewer points without leaving any by more than
/// [`SKYLINE`]: how many corners it has between its ends.
fn corners(line: &[f32]) -> usize {
    let mut found = 0;
    let mut left = vec![[0, line.len().saturating_sub(1)]];
    while let Some([a, b]) = left.pop() {
        if b <= a + 1 {
            continue;
        }
        let straight = |i: usize| {
            let t = (i - a) as f32 / (b - a) as f32;
            line[a] + t * (line[b] - line[a])
        };
        let off = |i: usize| (line[i] - straight(i)).abs();
        let furthest = (a + 1..b).max_by(|i, k| off(*i).total_cmp(&off(*k)));
        if let Some(i) = furthest.filter(|i| off(*i) > SKYLINE) {
            found += 1;
            left.extend([[a, i], [i, b]]);
        }
    }
    found
}

/// What a material does to what is seen.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Looks {
    Solid,
    Lit,
    /// Seen through, and there.
    Glass,
    /// Not there at all.
    Nothing,
}

fn see(mass: &Mass, looks: &[Looks], from: [f32; 2], top: f32) -> (Seen, Vec<Shown>) {
    let eye: Vec3 = [from[0], from[1], 0.0];
    let right: Vec3 = [-from[1], from[0], 0.0];
    // From end to end of what stands above the ground, not of the box round
    // it: seen askew, that is wider.
    let mut across = [f32::INFINITY, f32::NEG_INFINITY];
    for p in mass.skins.iter().flat_map(|s| s.points()) {
        if p[2] > 0.0 {
            let x = dot(p, right);
            across = [across[0].min(x), across[1].max(x)];
        }
    }
    let wide = (((across[1] - across[0]) / CELL).round() as usize).clamp(1, WIDEST);
    let high = ((top / CELL).round().max(1.0) as usize).min(WIDEST);
    let mut seen = Seen {
        wide,
        high,
        left: across[0],
        cells: vec![None; wide * high],
        glass: vec![f32::NEG_INFINITY; wide * high],
    };
    let mut faces = Vec::with_capacity(mass.skins.len());
    for s in &mass.skins {
        let normal = normalize(s.normal());
        let to_eye = dot(normal, eye);
        // Across, up and near, the first two in squares.
        let p = s
            .points()
            .map(|p| [(dot(p, right) - across[0]) / CELL, p[2] / CELL, dot(p, eye)]);
        let number = faces.len() as u32;
        let looks = looks.get(usize::from(s.material)).copied();
        let looks = looks.unwrap_or(Looks::Solid);
        let flat = (to_eye.abs() > 0.1).then(|| {
            let across = -dot(normal, right) * CELL / to_eye;
            let up = -normal[2] * CELL / to_eye;
            [p[0][2] - across * p[0][0] - up * p[0][1], across, up]
        });
        faces.push(Shown {
            flat,
            normal,
            back: to_eye < 0.0,
            lit: looks == Looks::Lit,
        });
        if looks == Looks::Nothing || to_eye.abs() < 1e-4 {
            continue;
        }
        let area =
            (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
        if area.abs() < 1e-9 {
            continue;
        }
        let span = |k: usize, most: usize| {
            let low = p.iter().map(|p| p[k]).fold(f32::INFINITY, f32::min);
            let high = p.iter().map(|p| p[k]).fold(f32::NEG_INFINITY, f32::max);
            let from = (low - 0.5).ceil().max(0.0) as usize;
            let to = (high - 0.5).floor();
            from..if to < 0.0 {
                0
            } else {
                (to as usize + 1).min(most)
            }
        };
        for y in span(1, high) {
            for x in span(0, wide) {
                let at = [x as f32 + 0.5, y as f32 + 0.5];
                let share = |a: Vec3, b: Vec3| {
                    ((b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0])) / area
                };
                let w = [share(p[1], p[2]), share(p[2], p[0]), share(p[0], p[1])];
                if w.iter().any(|w| *w < 0.0) {
                    continue;
                }
                let near = w[0] * p[0][2] + w[1] * p[1][2] + w[2] * p[2][2];
                if looks == Looks::Glass {
                    let glass = &mut seen.glass[y * wide + x];
                    *glass = glass.max(near);
                    continue;
                }
                let cell = &mut seen.cells[y * wide + x];
                if cell.is_none_or(|(had, _)| near > had) {
                    *cell = Some((near, number));
                }
            }
        }
    }
    (seen, faces)
}

/// Whether something near a square stands before or behind the face in it.
fn has_depth(seen: &Seen, face: &[f32; 3], x: usize, y: usize) -> bool {
    let off = |x: usize, y: usize| {
        let Some((near, _)) = seen.at(x, y) else {
            return false;
        };
        let own = face[0] + face[1] * (x as f32 + 0.5) + face[2] * (y as f32 + 0.5);
        let off = (near - own).abs();
        off >= DEPTH[0] && off <= DEPTH[1]
    };
    let across = x.saturating_sub(NEAR)..(x + NEAR + 1).min(seen.wide);
    let up = y.saturating_sub(NEAR)..(y + NEAR + 1).min(seen.high);
    across.clone().any(|x| off(x, y)) || up.clone().any(|y| off(x, y))
}

/// The highest of the `reach` values before each, by a queue of those that
/// may still be it.
fn before(values: impl Iterator<Item = f32>, reach: usize) -> Vec<f32> {
    let mut queue: VecDeque<(usize, f32)> = VecDeque::new();
    let mut out = Vec::new();
    for (i, x) in values.enumerate() {
        while queue.front().is_some_and(|(at, _)| at + reach < i) {
            queue.pop_front();
        }
        out.push(queue.front().map_or(f32::NEG_INFINITY, |q| q.1));
        while queue.back().is_some_and(|(_, had)| *had <= x) {
            queue.pop_back();
        }
        queue.push_back((i, x));
    }
    out
}

/// An opening in one side, in units: its middle along the side, and the
/// height of its sill.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Opening {
    middle: f32,
    sill: f32,
    wide: f32,
    high: f32,
    /// How near the wall it is in is, and the back of it.
    wall: f32,
    back: f32,
}

/// A doorway, window or arch of a building.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Door {
    /// The side it is on.
    pub axis: Axis,
    pub side: Side,
    /// From its wall to its back.
    pub block: Block,
    /// Where its wall is, along the axis.
    pub wall: f32,
}

impl Door {
    /// How wide and how high it is.
    pub fn size(&self) -> [f32; 2] {
        let k = 1 - self.axis.index();
        [k, 2].map(|k| self.block.high[k] - self.block.low[k])
    }
}

/// The openings of one side: squares with wall nearer than them on both
/// sides and above, that hang together and are the size of one.
fn openings(seen: &Seen, faces: &[Shown]) -> Vec<Opening> {
    let (wide, high) = (seen.wide, seen.high);
    let near: Vec<f32> = seen
        .cells
        .iter()
        .map(|c| c.map_or(f32::NEG_INFINITY, |c| c.0))
        .collect();
    let squares = |x: f32| (x / CELL) as usize;
    // The nearest wall to the left, to the right and above each.
    let mut frame = vec![f32::INFINITY; wide * high];
    let mut hold = |i: usize, x: f32| frame[i] = frame[i].min(x);
    for y in 0..high {
        let row = &near[y * wide..(y + 1) * wide];
        let left = before(row.iter().copied(), squares(WIDE[1]));
        let right = before(row.iter().rev().copied(), squares(WIDE[1]));
        for x in 0..wide {
            hold(y * wide + x, left[x].min(right[wide - 1 - x]));
        }
    }
    for x in 0..wide {
        let down = (0..high).rev().map(|y| near[y * wide + x]);
        let above = before(down, squares(HIGH[1]));
        for y in 0..high {
            hold(y * wide + x, above[high - 1 - y]);
        }
    }
    let is_open = |i: usize| {
        let deep = near[i] + DEEPER;
        let is_lit = seen.cells[i].is_some_and(|(_, n)| faces[n as usize].lit);
        let glass = seen.glass[i];
        frame[i].is_finite()
            && (frame[i] >= deep
                || (is_lit && frame[i] >= near[i] - PANE)
                || (glass > near[i] - PANE && frame[i] >= glass - PANE))
    };
    let mut left: Vec<bool> = (0..wide * high).map(is_open).collect();
    let mut out = Vec::new();
    for first in 0..wide * high {
        if !left[first] {
            continue;
        }
        left[first] = false;
        let mut cells = vec![first];
        let mut next = 0;
        while next < cells.len() {
            let i = cells[next];
            next += 1;
            let (x, y) = (i % wide, i / wide);
            let beside = [
                (x > 0).then(|| i - 1),
                (x + 1 < wide).then_some(i + 1),
                (y > 0).then(|| i - wide),
                (y + 1 < high).then_some(i + wide),
            ];
            for j in beside.into_iter().flatten() {
                if left[j] {
                    left[j] = false;
                    cells.push(j);
                }
            }
        }
        // The ends of each row of it, and whether the wall begins there.
        let mut rows: BTreeMap<usize, [usize; 2]> = BTreeMap::new();
        for i in &cells {
            let row = rows.entry(i / wide).or_insert([wide, 0]);
            *row = [row[0].min(i % wide), row[1].max(i % wide)];
        }
        let (Some((&foot, _)), Some((&head, _))) = (rows.first_key_value(), rows.last_key_value())
        else {
            continue;
        };
        let from = rows.values().map(|r| r[0]).min().unwrap_or(0);
        let to = rows.values().map(|r| r[1]).max().unwrap_or(0) + 1;
        let size = [to - from, head + 1 - foot].map(|n| n as f32 * CELL);
        let fits = |x: f32, [least, most]: [f32; 2]| x >= least && x <= most;
        let is_wall = |of: usize, x: Option<usize>, y: usize| {
            let own = near[y * wide + of].max(seen.glass[y * wide + of]);
            x.filter(|x| *x < wide)
                .is_some_and(|x| near[y * wide + x] >= own - PANE && near[y * wide + x].is_finite())
        };
        let sides = rows.iter().map(|(y, [a, b])| {
            usize::from(is_wall(*a, a.checked_sub(1), *y))
                + usize::from(is_wall(*b, Some(b + 1), *y))
        });
        let framed = sides.sum::<usize>() as f32 / (2 * rows.len()) as f32;
        let fills = cells.len() as f32 * CELL * CELL / (size[0] * size[1]);
        if fits(size[0], WIDE) && fits(size[1], HIGH) && fills >= FILLS && framed >= FRAMED {
            let row = (foot + head) / 2;
            let beside = (1..=BESIDE).flat_map(|n| [from.checked_sub(n), Some(to - 1 + n)]);
            let beside = beside.flatten().filter(|x| *x < wide);
            let beside: Vec<f32> = beside
                .map(|x| near[row * wide + x])
                .filter(|x| x.is_finite())
                .collect();
            // What most of them say, and the nearest to it of those.
            let like = |x: f32| beside.iter().filter(|y| (*y - x).abs() < 0.02).count();
            let mut wall = near[row * wide + from];
            let mut most = 0;
            for x in &beside {
                if like(*x) > most {
                    (wall, most) = (*x, like(*x));
                }
            }
            let back = cells.iter().map(|i| near[*i]).filter(|x| x.is_finite());
            let back = back.fold(f32::INFINITY, f32::min);
            out.push(Opening {
                middle: 0.5 * (from + to) as f32 * CELL,
                sill: foot as f32 * CELL,
                wide: size[0],
                high: size[1],
                wall,
                back: if back < wall { back } else { wall - THROUGH },
            });
        }
    }
    out
}

/// The middles of the longest row of openings, in order.
fn row(openings: &[Opening]) -> Vec<f32> {
    let of = |first: &Opening| {
        let in_it = |o: &&Opening| (0.0..=ROW).contains(&(o.sill - first.sill));
        let mut middles: Vec<f32> = openings.iter().filter(in_it).map(|o| o.middle).collect();
        middles.sort_by(f32::total_cmp);
        middles
    };
    let rows = openings.iter().map(of);
    rows.reduce(|a, b| if b.len() > a.len() { b } else { a })
        .unwrap_or_default()
}

/// How evenly three or more places are spaced.
fn evenly(places: &[f32]) -> Option<f32> {
    let gaps: Vec<f32> = places.windows(2).map(|w| w[1] - w[0]).collect();
    if gaps.len() < 2 {
        return None;
    }
    let mean = gaps.iter().sum::<f32>() / gaps.len() as f32;
    let off = gaps.iter().map(|g| (g - mean) * (g - mean)).sum::<f32>() / gaps.len() as f32;
    Some((1.0 - off.sqrt() / mean.max(1e-6)).max(0.0))
}

/// What each of a palette's materials does to what is seen.
fn looks(materials: &[Material]) -> Vec<Looks> {
    materials
        .iter()
        .map(|m| match m.kind {
            MaterialKind::Dressing => Looks::Nothing,
            MaterialKind::Clear if m.name.to_ascii_lowercase().contains("glass") => Looks::Glass,
            MaterialKind::Clear => Looks::Nothing,
            MaterialKind::Light => Looks::Lit,
            _ => Looks::Solid,
        })
        .collect()
}

/// Which of a palette's materials stop a player.
pub(crate) fn stops(materials: &[Material]) -> impl Fn(u16) -> bool + use<> {
    let looks = looks(materials);
    move |m| looks.get(usize::from(m)) != Some(&Looks::Nothing)
}

/// The doorways, windows and arches on a building's four sides, side by side
/// and from the lowest up.
pub fn doors(mass: &Mass, materials: &[Material]) -> Vec<Door> {
    let Some(([_, high], _)) = mass.standing() else {
        return Vec::new();
    };
    let looks = looks(materials);
    let mut out = Vec::new();
    for (i, from) in FROM.into_iter().take(4).enumerate() {
        let (seen, faces) = see(mass, &looks, from, high[2]);
        let (axis, side) = [
            (Axis::X, Side::High),
            (Axis::Y, Side::High),
            (Axis::X, Side::Low),
            (Axis::Y, Side::Low),
        ][i];
        // Nearer is further out along the axis, and right as `see` has it.
        let out_of = if side == Side::High { 1.0 } else { -1.0 };
        let right = if axis == Axis::X { from[0] } else { -from[1] };
        for o in openings(&seen, &faces) {
            let corner = |along: f32, near: f32, z: f32| -> Vec3 {
                let (deep, along) = (out_of * near, right * (seen.left + along));
                match axis {
                    Axis::X => [deep, along, z],
                    _ => [along, deep, z],
                }
            };
            let half = 0.5 * o.wide;
            out.push(Door {
                axis,
                side,
                block: Block::between(
                    corner(o.middle - half, o.back, o.sill),
                    corner(o.middle + half, o.wall, o.sill + o.high),
                ),
                wall: out_of * o.wall,
            });
        }
    }
    out
}

/// Measures a building. `materials` are its palette's.
pub fn judge(mass: &Mass, materials: &[Material]) -> Judged {
    let looks = looks(materials);
    let [holes, hanging] = mass.gaping();
    let found = bodies(mass);
    let mut out = Judged {
        faces: mass.skins.len(),
        holes,
        hanging,
        apart: found.apart,
        floating: found.floating,
        under: 1.0,
        stairs: stairs(mass),
        inside: inside(mass, &stops(materials)),
        ..Judged::default()
    };
    let Some((bounds, area)) = mass.standing() else {
        return out;
    };
    out.under = (1.0 - area / mass.area()).clamp(0.0, 1.0);
    out.size = sub(bounds[1], bounds[0]);
    out.size[2] = bounds[1][2];
    let (mut shown, mut backs) = (0usize, 0usize);
    let (mut upright, mut deep, mut lean) = (0usize, 0usize, 0usize);
    let (mut bends, mut width) = (0usize, 0.0);
    let mut ways: BTreeMap<[i8; 3], usize> = BTreeMap::new();
    let mut even: Vec<f32> = Vec::new();
    for (i, from) in FROM.into_iter().enumerate() {
        let (seen, faces) = see(mass, &looks, from, bounds[1][2]);
        bends += corners(&seen.skyline());
        width += seen.wide as f32 * CELL;
        for y in 0..seen.high {
            for x in 0..seen.wide {
                let Some((_, number)) = seen.at(x, y) else {
                    continue;
                };
                let face = &faces[number as usize];
                shown += 1;
                backs += usize::from(face.back);
                let way = scale(face.normal, 1.0 / WAYS).map(|x| x.round() as i8);
                *ways.entry(way).or_default() += 1;
                let up = face.normal[2].abs();
                // Along the walls only: seen askew, all of a wall has depth.
                if i < 4 && up < 0.7 {
                    upright += 1;
                    lean += usize::from(up > 0.05);
                    let flat = face.flat.as_ref();
                    deep += usize::from(flat.is_some_and(|f| has_depth(&seen, f, x, y)));
                }
            }
        }
        if i < 4 {
            let found = openings(&seen, &faces);
            out.openings += found.len();
            out.doors += found.iter().filter(|o| o.sill <= SILL).count();
            even.extend(evenly(&row(&found)));
        }
    }
    let share = |part: usize, all: usize| part as f32 / all.max(1) as f32;
    out.depth = share(deep, upright);
    out.leaning = share(lean, upright);
    out.backs = share(backs, shown);
    out.breaks = bends as f32 / (width / TEN).max(1e-6);
    out.ways = ways.values().filter(|n| share(**n, shown) >= SHOWN).count();
    out.rhythm = (!even.is_empty()).then(|| even.iter().sum::<f32>() / even.len() as f32);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{hall, quad};

    fn stone() -> Vec<Material> {
        vec![Material::new("stone_wall", false)]
    }

    #[test]
    fn a_building_a_spire_and_what_is_neither() {
        let of = |size: Vec3, faces: usize, depth: f32, openings: usize| Judged {
            size,
            faces,
            depth,
            openings,
            ..Judged::default()
        };
        let hall = of([14.0, 12.0, 4.0], 2000, 0.8, 8);
        assert_eq!(hall.class(0), Ok(Class::Building));
        // A tower one can go in, and the same one with nowhere to.
        let tower = of([9.0, 7.0, 20.0], 1900, 0.8, 2);
        assert_eq!(tower.class(0), Ok(Class::Building));
        let shut = Judged {
            openings: 0,
            ..tower
        };
        assert_eq!(shut.class(0), Ok(Class::Spire));
        assert_eq!(shut.class(1), Ok(Class::Building), "it leads on inside");
        assert_eq!(
            of([33.0, 18.0, 74.0], 170, 0.3, 0).class(0),
            Ok(Class::Spire)
        );
        for plain in [
            // A post, an arm and a wall, all of a backdrop.
            of([23.0, 23.0, 36.0], 28, 0.04, 0),
            of([62.0, 18.0, 42.0], 140, 0.2, 0),
            of([62.0, 51.0, 35.0], 375, 0.25, 9),
            // A slab.
            of([11.5, 7.0, 5.2], 46, 0.3, 0),
        ] {
            assert!(plain.class(0).is_err(), "{plain:?}");
        }
    }

    #[test]
    fn a_front_is_a_way_in_and_depth_on_most_of_it() {
        let of = |inside: f32, depth: f32| Judged {
            inside,
            depth,
            ..Judged::default()
        };
        assert!(of(12.0, 0.6).has_front());
        // A blank drum, and a box with a door.
        assert!(!of(0.0, 0.9).has_front() && !of(12.0, 0.3).has_front());
        assert!(!of(0.0, 0.9).is_entered() && of(12.0, 0.3).is_entered());
        // Openings of themselves lead nowhere: a niche in a closed hall.
        let niche = judge(&crate::fixtures::doored(3, 1), &stone());
        assert_eq!((niche.doors, niche.inside), (1, 0.0));
    }

    #[test]
    fn a_hall_with_pilasters_has_more_depth_than_a_box() {
        let hall = judge(&hall(4), &stone());
        assert_eq!(hall.size[2], 3.0);
        assert!(hall.depth > 0.2 && hall.depth < 0.7, "{hall:?}");
        assert_eq!((hall.backs, hall.leaning, hall.openings), (0.0, 0.0, 0));
        assert_eq!(hall.ways, 4);
        assert_eq!(hall.breaks, 0.0);

        let mut plain = Mass::default();
        let (l, d, h) = (10.0, 6.0, 3.0);
        quad(
            &mut plain,
            [[0.0, 0.0, 0.0], [l, 0.0, 0.0], [l, 0.0, h], [0.0, 0.0, h]],
        );
        quad(
            &mut plain,
            [[l, d, 0.0], [0.0, d, 0.0], [0.0, d, h], [l, d, h]],
        );
        quad(
            &mut plain,
            [[0.0, d, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, h], [0.0, d, h]],
        );
        quad(
            &mut plain,
            [[l, 0.0, 0.0], [l, d, 0.0], [l, d, h], [l, 0.0, h]],
        );
        assert_eq!(judge(&plain, &stone()).depth, 0.0);
    }

    #[test]
    fn a_wall_with_no_body_shows_its_back() {
        let mut wall = Mass::default();
        quad(
            &mut wall,
            [
                [0.0, 0.0, 0.0],
                [8.0, 0.0, 0.0],
                [8.0, 0.0, 3.0],
                [0.0, 0.0, 3.0],
            ],
        );
        let judged = judge(&wall, &stone());
        assert!((judged.backs - 0.5).abs() < 0.05, "{judged:?}");
        let why = judged.wrong(&Band::default()).unwrap();
        assert!(why.ends_with("is the back of a wall"), "{why}");
    }

    #[test]
    fn openings_are_counted_with_how_evenly_they_stand() {
        // A wall with four openings a unit wide and two high, a room behind.
        let mut m = Mass::default();
        let front = |m: &mut Mass, x: [f32; 2], z: [f32; 2], y: f32| {
            let ([a, b], [c, d]) = (x, z);
            quad(m, [[a, y, c], [b, y, c], [b, y, d], [a, y, d]]);
        };
        for i in 0..5 {
            let x = 3.0 * i as f32;
            front(&mut m, [x, x + 2.0], [0.0, 3.0], 0.0);
            if i < 4 {
                front(&mut m, [x + 2.0, x + 3.0], [2.0, 3.0], 0.0);
            }
        }
        front(&mut m, [0.0, 14.0], [0.0, 3.0], 3.0);
        let judged = judge(&m, &stone());
        assert_eq!((judged.openings, judged.doors), (4, 4), "{judged:?}");
        assert!(judged.rhythm.unwrap() > 0.95);
    }

    #[test]
    fn a_door_is_told_with_where_its_wall_is() {
        let found = doors(&crate::fixtures::doored(3, 1), &stone());
        assert_eq!(found.len(), 1, "{found:?}");
        let door = found[0];
        assert_eq!((door.axis, door.side), (Axis::Y, Side::Low));
        assert!(door.wall.abs() < 1e-4, "{door:?}");
        let ([wide, high], block) = (door.size(), door.block);
        assert!((wide - 1.0).abs() <= 0.25 && (high - 2.0).abs() <= 0.25);
        assert!(
            (block.low[0] - 3.0).abs() <= 0.25 && block.low[2] == 0.0,
            "{block:?}"
        );
    }

    #[test]
    fn windows_are_counted_whether_set_back_lit_or_glazed() {
        let materials = ["stone_wall", "window_light", "glass_window"];
        let materials: Vec<Material> = materials.map(|n| Material::new(n, false)).to_vec();
        for (material, back) in [(0, 0.5), (1, 0.0), (2, 0.1)] {
            // A closed box with two windows 2 wide and 1 high in its front.
            let mut m = Mass::default();
            let front = |m: &mut Mass, [a, b]: [f32; 2], [c, d]: [f32; 2], y: f32| {
                quad(m, [[a, y, c], [b, y, c], [b, y, d], [a, y, d]]);
            };
            for x in [[0.0, 2.0], [4.0, 6.0], [8.0, 10.0]] {
                front(&mut m, x, [0.0, 4.0], 0.0);
            }
            for x in [[2.0, 4.0], [6.0, 8.0]] {
                front(&mut m, x, [0.0, 1.5], 0.0);
                front(&mut m, x, [2.5, 4.0], 0.0);
                front(&mut m, x, [1.5, 2.5], back);
                for s in m.skins.iter_mut().rev().take(2) {
                    s.material = material;
                }
            }
            // A wall behind the glass.
            front(&mut m, [0.0, 10.0], [0.0, 4.0], 0.6);
            let judged = judge(&m, &materials);
            assert_eq!((judged.openings, judged.doors), (2, 0), "{material}");
        }
    }

    #[test]
    fn a_wall_between_two_wings_is_no_opening() {
        let judged = judge(&crate::fixtures::comb(), &stone());
        assert_eq!(judged.openings, 0, "{judged:?}");
    }

    #[test]
    fn what_is_in_more_than_one_body_is_told() {
        let mut m = hall(4);
        m.add(hall(4).along(crate::mass::Axis::X, 40.0));
        let judged = judge(&m, &stone());
        assert!(!judged.is_sound() && judge(&hall(4), &stone()).is_sound());
        let why = |most: f32| judged.parted(most).unwrap();
        assert!(why(0.02).ends_with("stands apart"));
        assert!(why(0.6).ends_with("in more than one body"));

        let mut m = hall(4);
        m.add(hall(1).along(crate::mass::Axis::Z, 6.0));
        let why = judge(&m, &stone()).parted(1.0).unwrap();
        assert!(why.ends_with("stands on nothing"), "{why}");
        let sunk = hall(4).along(crate::mass::Axis::Z, -2.5);
        let why = judge(&sunk, &stone()).parted(1.0).unwrap();
        assert!(why.ends_with("under the ground"), "{why}");
    }

    #[test]
    fn a_skylines_corners_are_counted() {
        let step = |x: usize| if (10..20).contains(&x) { 3.0 } else { 1.0 };
        let line: Vec<f32> = (0..30).map(step).collect();
        assert_eq!(corners(&line), 4);
        assert_eq!(corners(&[2.0; 30]), 0);
        assert_eq!(corners(&[]), 0);
    }

    #[test]
    fn stairs_are_held_to_the_styles_own() {
        let of = |rises: &[f32], landing| judge(&crate::fixtures::flight(rises, landing), &stone());
        let band = Band::new(&[of(&[0.2; 8], true)]);
        assert_eq!(of(&[0.2; 6], true).missteps(&band), None);
        let why = |j: Judged| j.missteps(&band).unwrap();
        assert!(why(of(&[0.2; 6], false)).ends_with("lead nowhere"));
        assert!(why(of(&[0.2; 16], true)).ends_with("over a storey"));
        assert!(why(of(&[0.2, 0.2, 0.1, 0.2, 0.2], true)).ends_with("not alike"));
    }

    #[test]
    fn a_style_is_a_range_and_being_outside_it_counts() {
        let of = |depth: f32| Judged {
            depth,
            ways: 10,
            ..Judged::default()
        };
        let band = Band::new(&[of(0.4), of(0.6), of(0.5)]);
        assert_eq!((band.low[0], band.middle[0], band.high[0]), (0.4, 0.5, 0.6));
        assert_eq!(band.off(&of(0.5)), 0.0);
        // Just like one of the game's, but a poor one.
        assert!(band.off(&of(0.4)) > 0.0 && band.off(&of(0.4)) < band.off(&of(0.45)));
        assert!(band.off(&of(0.1)) > band.off(&of(0.45)));
    }
}
