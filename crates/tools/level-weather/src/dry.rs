//! The places no rain or snow falls in, as the game's weather polyhedra:
//! what is under a level's roofs, and what the document says is dry.
//!
//! ```text
//!   covered points ─► squares with one of them at a corner ─► boxes
//!                                                              │ over MOST
//!   the document's dry places ─► convex shapes ───────────────►┤
//!                                                              ▼
//!                             the two that make the least more, joined
//! ```
//!
//! Everything is rounded outwards: a square with any covered corner is dry,
//! and what is left out for want of room is joined to its neighbour, never
//! dropped. So a place is dry that is not under a roof sooner than the other
//! way round.

use sky_edit::air::Volume;

use crate::outline::{convex, hull};
use crate::outside::Level;

/// The most weather polyhedra a structure may have. The game gathers those
/// near the eye on its stack, 32 pointers at `0x00038450`'s `esp+0x5c`, and
/// does not count them. The disc's levels have 16 at the most.
pub const MOST: usize = 32;
/// The most sides a shape seen from above keeps.
const SIDES: usize = 12;
/// How many boxes there may be before they are joined two by two.
const JOINABLE: usize = 384;
/// The air between two floors is a place when it is this wide; a smaller one
/// is the inside of a rock.
const ROOM: f32 = 1.5;
/// How much the tops, and the floors, of the squares of one box may differ.
const TOPS: f32 = 1.0;
const FLOORS: f32 = 4.0;
/// Rain is stopped so far under a floor, so none is seen at it.
const UNDER: f32 = 0.5;

/// One weather polyhedron.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// The ball round it.
    pub centre: [f32; 3],
    pub radius: f32,
    /// Normal and distance: a place is inside when `n·p <= d` for all.
    pub planes: Vec<[f32; 4]>,
}

impl Place {
    pub fn holds(&self, at: [f32; 3]) -> bool {
        self.planes.iter().all(|[x, y, z, d]| x * at[0] + y * at[1] + z * at[2] <= *d)
    }
}

/// A level's dry places.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dry {
    /// [`MOST`] at the most.
    pub places: Vec<Place>,
    /// How many there were before they were joined.
    pub found: usize,
}

/// A convex shape seen from above, from a floor to a top.
#[derive(Clone, Debug)]
struct Prism {
    corners: Vec<[f32; 2]>,
    floor: f32,
    top: f32,
    /// x and y, the least then the most of each.
    bounds: [f32; 4],
}

impl Prism {
    fn new(corners: Vec<[f32; 2]>, floor: f32, top: f32) -> Prism {
        let first = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
        let bounds = corners
            .iter()
            .fold(first, |b, p| [b[0].min(p[0]), b[1].max(p[0]), b[2].min(p[1]), b[3].max(p[1])]);
        Prism { corners, floor, top, bounds }
    }

    fn square([x0, x1, y0, y1]: [f32; 4], floor: f32, top: f32) -> Prism {
        Prism::new(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], floor, top)
    }

    fn volume(&self) -> f32 {
        let [x0, x1, y0, y1] = self.bounds;
        (x1 - x0) * (y1 - y0) * (self.top - self.floor)
    }

    /// The box round it and another.
    fn with(&self, other: &Prism) -> Prism {
        let (a, b) = (self.bounds, other.bounds);
        let bounds = [a[0].min(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].max(b[3])];
        Prism::square(bounds, self.floor.min(other.floor), self.top.max(other.top))
    }

    fn place(&self) -> Place {
        let [x0, x1, y0, y1] = self.bounds;
        let centre = [(x0 + x1) / 2.0, (y0 + y1) / 2.0, (self.floor + self.top) / 2.0];
        let half = [x1 - x0, y1 - y0, self.top - self.floor].map(|v| v / 2.0);
        let radius = half.iter().map(|v| v * v).sum::<f32>().sqrt();
        let ways: Vec<[f32; 2]> = if self.corners.len() > SIDES {
            let turn = |k: usize| std::f32::consts::TAU * k as f32 / SIDES as f32;
            (0..SIDES).map(|k| [turn(k).cos(), turn(k).sin()]).collect()
        } else {
            let next = self.corners.iter().cycle().skip(1);
            let edges = self.corners.iter().zip(next).map(|(a, b)| [b[1] - a[1], a[0] - b[0]]);
            edges.map(|[x, y]| (x, y, x.hypot(y))).filter(|e| e.2 > 1e-6).map(|(x, y, l)| [x / l, y / l]).collect()
        };
        let mut planes: Vec<[f32; 4]> = ways
            .into_iter()
            .map(|[x, y]| {
                let far = self.corners.iter().map(|p| x * p[0] + y * p[1]).fold(f32::MIN, f32::max);
                [x, y, 0.0, far]
            })
            .collect();
        planes.push([0.0, 0.0, 1.0, self.top]);
        planes.push([0.0, 0.0, -1.0, -self.floor]);
        Place { centre, radius, planes }
    }
}

impl Level {
    /// Where nothing falls: under the level's roofs, and in `also`, the
    /// document's own dry places.
    pub fn dry(&self, also: &[Volume]) -> Dry {
        let mut all: Vec<Prism> = also
            .iter()
            .flat_map(|v| {
                let round = matches!(v.shape, sky_edit::air::Shape::Outline { .. });
                let corners = v.shape.corners();
                let shapes = if round { convex(&corners) } else { vec![hull(&corners)] };
                shapes.into_iter().map(|s| Prism::new(s, v.floor, v.ceiling))
            })
            .collect();
        all.extend(self.roofs());
        let found = all.len();
        join(&mut all, MOST);
        Dry { places: all.iter().map(Prism::place).collect(), found }
    }

    /// The air under the level's roofs as boxes, never more than
    /// [`JOINABLE`].
    fn roofs(&self) -> Vec<Prism> {
        let [w, h] = self.size;
        if w < 2 || h < 2 {
            return Vec::new();
        }
        let mut loose = 1.0;
        loop {
            let out = self.boxes([w - 1, h - 1], loose);
            // With no limit left the widest runs are as few as they get.
            if out.len() <= JOINABLE || loose > 64.0 {
                return out;
            }
            loose *= 2.0;
        }
    }

    /// What of the square between four points is covered: all that is over
    /// any of them.
    fn square(&self, i: usize, j: usize) -> Option<crate::outside::Covered> {
        let w = self.size[0];
        let corners = [j * w + i, j * w + i + 1, (j + 1) * w + i, (j + 1) * w + i + 1];
        corners.into_iter().filter_map(|n| self.covered[n]).reduce(|a, b| crate::outside::Covered {
            floor: a.floor.min(b.floor),
            top: a.top.max(b.top),
            ceiling: a.ceiling || b.ceiling,
        })
    }

    fn boxes(&self, [w, h]: [usize; 2], loose: f32) -> Vec<Prism> {
        let squares: Vec<_> = (0..w * h).map(|n| self.square(n % w, n / w)).collect();
        let mut taken = vec![false; w * h];
        let mut out = Vec::new();
        for n in 0..w * h {
            let (Some(first), false) = (squares[n], taken[n]) else { continue };
            let (i, j) = (n % w, n / w);
            let fits = |n: usize| {
                squares[n].is_some_and(|c| {
                    !taken[n]
                        && c.ceiling == first.ceiling
                        && (c.top - first.top).abs() <= TOPS * loose
                        && (c.floor - first.floor).abs() <= FLOORS * loose
                })
            };
            let wide = (i..w).take_while(|x| fits(j * w + x)).count();
            let high = (j..h).take_while(|y| (i..i + wide).all(|x| fits(y * w + x))).count();
            let (mut floor, mut top) = (first.floor, first.top);
            for y in j..j + high {
                for x in i..i + wide {
                    let c = squares[y * w + x].expect("it fits");
                    (floor, top) = (floor.min(c.floor), top.max(c.top));
                    taken[y * w + x] = true;
                }
            }
            let side = |n: usize, axis: usize| self.from[axis] + n as f32 * self.step;
            let bounds = [side(i, 0), side(i + wide, 0), side(j, 1), side(j + high, 1)];
            // A square more on each side than what is over it.
            let across = |n: usize| (n as f32 - 1.0) * self.step;
            if !first.ceiling && (across(wide) < ROOM || across(high) < ROOM) {
                continue;
            }
            out.push(Prism::square(bounds, floor - UNDER, top));
        }
        out
    }
}

/// Joins the two that make the least more until there are `most`.
fn join(all: &mut Vec<Prism>, most: usize) {
    // Those there are far too many of first, each with its neighbours in the
    // list, so what follows has an end in sight.
    while all.len() > 2 * JOINABLE {
        *all = all.chunks(2).map(|two| two.iter().skip(1).fold(two[0].clone(), |a, b| a.with(b))).collect();
    }
    while all.len() > most {
        let mut best = (f32::MAX, 0, 1);
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                let more = all[i].with(&all[j]).volume() - all[i].volume() - all[j].volume();
                if more < best.0 {
                    best = (more, i, j);
                }
            }
        }
        let (_, i, j) = best;
        let other = all.swap_remove(j);
        all[i] = all[i].with(&other);
    }
}

#[cfg(test)]
#[path = "dry_tests.rs"]
mod tests;
