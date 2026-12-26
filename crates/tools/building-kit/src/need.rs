//! A plan as what must be closed (docs/apps/studio/building-tool.md,
//! "Filling"): each wall from each side it is seen from, each floor and
//! each ceiling is a flat sheet of cells.

use crate::cells::{Block, CELL, Cells};
use crate::geom::{Vec2, Vec3, add, cross, dot, length, scale, sub};
use crate::plan::{Plan, Roof, Side, holds};

/// What a need is for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Wall,
    Floor,
    Ceiling,
}

/// How far behind and in front of its sheet a face still closes it, by
/// [`What`]: a niche lies behind a wall, a pier and a wall's own back stand
/// in front, and a floor has kerbs.
const REACH_WALL: [f32; 2] = [-1.0, 2.0];
const REACH_LEVEL: [f32; 2] = [-0.6, 0.6];
/// A face closes a sheet it looks out of at less than 60 degrees.
const FACES: f32 = 0.5;
/// As far as a piece likes.
const DEEP: f32 = 100.0;
/// The share of a room's width and depth a roof gap has.
const ROOF_GAP: f32 = 0.4;

/// One sheet. A point on it is `origin` and so far `along` and `up`; it is
/// seen from the side `out` points to.
#[derive(Clone, Debug)]
pub(crate) struct Need {
    /// "Ground floor, Great hall, wall 2".
    pub name: String,
    pub what: What,
    pub origin: Vec3,
    pub along: Vec3,
    pub up: Vec3,
    pub out: Vec3,
    pub size: Vec2,
    pub cells: Cells,
    /// How far past the sheet a piece may go: over the top of a wall,
    /// behind a floor or a ceiling.
    pub over: f32,
    /// The ways through it, each two corners in units along and up.
    pub ways: Vec<[Vec2; 2]>,
    /// Of a wall, its storey, room and side.
    pub wall: Option<[usize; 3]>,
    /// Seen from outside the building.
    pub outside: bool,
}

/// A triangle where it stands, counter-clockwise from the side it shows.
pub(crate) type Stood = [Vec3; 3];

impl Need {
    /// A point's place along, up and out.
    pub fn place(&self, p: Vec3) -> Vec3 {
        let d = sub(p, self.origin);
        [dot(d, self.along), dot(d, self.up), dot(d, self.out)]
    }

    /// The point so far along, up and out.
    pub fn point(&self, [u, v, d]: Vec3) -> Vec3 {
        let level = add(scale(self.along, u), scale(self.up, v));
        add(self.origin, add(level, scale(self.out, d)))
    }

    /// Turns on the cells of `on`, a sheet of this size, that `faces`
    /// close.
    pub fn draw(&self, faces: &[Stood], on: &mut Cells) {
        let reach = match self.what {
            What::Wall => REACH_WALL,
            What::Floor | What::Ceiling => REACH_LEVEL,
        };
        for face in faces {
            let n = cross(sub(face[1], face[0]), sub(face[2], face[0]));
            if dot(n, self.out) <= FACES * length(n) {
                continue;
            }
            let p = face.map(|p| self.place(p));
            let far = (p[0][2] + p[1][2] + p[2][2]) / 3.0;
            if far >= reach[0] && far <= reach[1] {
                on.draw(p.map(|p| [p[0], p[1]]));
            }
        }
    }

    /// An empty sheet of its size.
    pub fn sheet(&self) -> Cells {
        Cells::new(self.size)
    }

    /// Nothing need close `block`, in units along and up.
    pub fn leave_open(&mut self, low: Vec2, high: Vec2) {
        self.cells.set_where(false, |p| {
            (0..2).all(|k| p[k] > low[k] - 1e-3 && p[k] < high[k] + 1e-3)
        });
    }

    /// Leaves a doorway open.
    pub fn open_way(&mut self, low: Vec2, high: Vec2) {
        self.leave_open(low, high);
        self.ways.push([low, high]);
    }

    /// Whether a stretch of the sheet is over a doorway.
    pub fn is_in_way(&self, low: Vec2, high: Vec2) -> bool {
        self.ways
            .iter()
            .any(|[a, b]| (0..2).all(|k| low[k] < b[k] - 0.05 && high[k] > a[k] + 0.05))
    }

    /// A block's two corners in units, kept on the sheet.
    pub fn units(&self, b: &Block) -> [Vec2; 2] {
        let low = b.low.map(|i| i as f32 * CELL);
        let high = std::array::from_fn(|k| (b.high[k] as f32 * CELL).min(self.size[k]));
        [low, high]
    }
}

/// Everything `plan` needs closed, storey by storey: walls, then floors,
/// then ceilings.
pub(crate) fn needs(plan: &Plan) -> Vec<Need> {
    let mut out = Vec::new();
    for (f, floor) in plan.floors.iter().enumerate() {
        let level = plan.level(f);
        let high = floor.height - plan.slab;
        let sides: Vec<Vec<Side>> = floor.rooms.iter().map(|r| r.sides()).collect();
        for (r, room) in floor.rooms.iter().enumerate() {
            // Over a yard a wall may end as it likes, under a slab only
            // inside it.
            let over = if room.roof == Roof::Open || f + 1 == plan.floors.len() {
                2.0
            } else {
                plan.slab
            };
            for (i, side) in sides[r].iter().enumerate() {
                let shared: Vec<[f32; 2]> = sides
                    .iter()
                    .enumerate()
                    .filter(|&(o, _)| o != r)
                    .flat_map(|(_, sides)| sides.iter().filter_map(|o| side.shared(o)))
                    .collect();
                let name = format!("{}, {}, wall {}", floor.name, room.name, i + 1);
                let mut need = wall(side, level, high, over, name.clone());
                need.wall = Some([f, r, i]);
                out.push(need);
                if !plan.outside {
                    continue;
                }
                let mut need = wall(side, level, floor.height, over, name + " from outside");
                // The same line walked the other way, the open air on the
                // left.
                need.origin = need.point([side.length, 0.0, 0.0]);
                need.along = scale(need.along, -1.0);
                need.out = scale(need.out, -1.0);
                need.outside = true;
                for [low, high] in shared {
                    let ends = [side.length - high, side.length - low];
                    need.leave_open([ends[0], 0.0], [ends[1], floor.height]);
                }
                if need.cells.count() > 0 {
                    out.push(need);
                }
            }
        }
        for room in &floor.rooms {
            let ring = room.ring();
            let name = format!("{}, {}", floor.name, room.name);
            let mut need = level_need(&ring, level, What::Floor, name + ", floor");
            // Over a room it must stay within the slab.
            need.over = if f == 0 { DEEP } else { plan.slab + 0.1 };
            out.push(need);
        }
        for room in floor.rooms.iter().filter(|r| r.roof != Roof::Open) {
            let ring = room.ring();
            let name = format!("{}, {}, ceiling", floor.name, room.name);
            let mut need = level_need(&ring, level + high, What::Ceiling, name.clone());
            let gap = |need: &mut Need| {
                if room.roof == Roof::Gap {
                    let [low, high] = [0.5 - 0.5 * ROOF_GAP, 0.5 + 0.5 * ROOF_GAP]
                        .map(|share| need.size.map(|side| share * side));
                    need.leave_open(low, high);
                }
            };
            gap(&mut need);
            if f + 1 < plan.floors.len() {
                need.over = plan.slab + 0.1;
            }
            out.push(need);
            // Seen from above where no room stands on it.
            let above = plan
                .floors
                .get(f + 1)
                .map_or(&[][..], |f| f.rooms.as_slice());
            if plan.outside {
                let mut top = level_need(
                    &ring,
                    level + floor.height,
                    What::Floor,
                    name + " from outside",
                );
                top.outside = true;
                top.over = plan.slab + 0.1;
                let origin = top.origin;
                for room in above {
                    let ring = room.ring();
                    top.cells.set_where(false, |p| {
                        holds(&ring, [origin[0] + p[0], origin[1] + p[1]])
                    });
                }
                gap(&mut top);
                if top.cells.count() > 0 {
                    out.push(top);
                }
            }
        }
    }
    out
}

/// The wall on `side`, seen from its room.
fn wall(side: &Side, level: f32, high: f32, over: f32, name: String) -> Need {
    let [x, y] = side.along;
    let size = [side.length, high];
    let mut cells = Cells::new(size);
    cells.set_where(true, |p| p[0] < size[0] && p[1] < size[1]);
    Need {
        name,
        what: What::Wall,
        origin: [side.from[0], side.from[1], level],
        along: [x, y, 0.0],
        up: [0.0, 0.0, 1.0],
        out: [-y, x, 0.0],
        size,
        cells,
        over,
        ways: Vec::new(),
        wall: None,
        outside: false,
    }
}

/// A room's floor or ceiling. Both have x along and y up.
fn level_need(ring: &[Vec2], level: f32, what: What, name: String) -> Need {
    let edge = |k: usize, start: f32, pick: fn(f32, f32) -> f32| {
        ring.iter().map(|p| p[k]).fold(start, pick)
    };
    let low = [0, 1].map(|k| edge(k, f32::INFINITY, f32::min));
    let high = [0, 1].map(|k| edge(k, f32::NEG_INFINITY, f32::max));
    let size = [high[0] - low[0], high[1] - low[1]];
    let mut cells = Cells::new(size);
    cells.set_where(true, |p| holds(ring, [low[0] + p[0], low[1] + p[1]]));
    let up = if what == What::Ceiling { -1.0 } else { 1.0 };
    Need {
        name,
        what,
        origin: [low[0], low[1], level],
        along: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        out: [0.0, 0.0, up],
        size,
        cells,
        over: DEEP,
        ways: Vec::new(),
        wall: None,
        outside: false,
    }
}

#[cfg(test)]
#[path = "need_tests.rs"]
mod tests;
