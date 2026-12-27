//! How high the ground is at a place of a level, by the triangles it is made
//! of: what mist on the ground goes up and down with, and what a hollow is
//! looked for in.
use std::collections::HashMap;

use super::place::Shape;

/// A side of a cell of the triangles' index, in world units.
const CELL: f32 = 4.0;
/// A triangle over more cells than this is looked at for every place.
const MANY: i32 = 256;
/// How many places along each side of a shape's box [`Floors::lowest`] looks
/// at.
const LOOKS: usize = 24;

type Triangle = [[f32; 3]; 3];

/// The triangles of a level by where they are, seen from above.
#[derive(Clone, Debug, Default)]
pub struct Floors {
    triangles: Vec<Triangle>,
    cells: HashMap<[i32; 2], Vec<u32>>,
    wide: Vec<u32>,
}

fn cell(v: f32) -> i32 {
    (v / CELL).floor() as i32
}

/// How high a triangle is over a place; `None` beside it, and for a wall.
fn over([a, b, c]: &Triangle, [x, y]: [f32; 2]) -> Option<f32> {
    let whole = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if whole.abs() < 1e-6 {
        return None;
    }
    let u = ((b[0] - x) * (c[1] - y) - (c[0] - x) * (b[1] - y)) / whole;
    let v = ((c[0] - x) * (a[1] - y) - (a[0] - x) * (c[1] - y)) / whole;
    let w = 1.0 - u - v;
    // A place on the edge of two is in both.
    let inside = [u, v, w].iter().all(|s| *s >= -1e-4);
    inside.then_some(u * a[2] + v * b[2] + w * c[2])
}

/// The line in which a triangle goes through a height; `None` for one that is
/// all over it, all under it or level.
fn crossing(t: &Triangle, z: f32) -> Option<[[f32; 3]; 2]> {
    let mut at = (0..3).filter_map(|n| {
        let (a, b) = (t[n], t[(n + 1) % 3]);
        if (a[2] > z) == (b[2] > z) {
            return None;
        }
        let along = (z - a[2]) / (b[2] - a[2]);
        Some([
            a[0] + (b[0] - a[0]) * along,
            a[1] + (b[1] - a[1]) * along,
            z,
        ])
    });
    Some([at.next()?, at.next()?])
}

/// Whether the way from one place to another goes through a triangle.
fn through([a, b, c]: &Triangle, from: [f32; 3], to: [f32; 3]) -> bool {
    let less = |p: [f32; 3], q: [f32; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let dot = |p: [f32; 3], q: [f32; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let cross = |p: [f32; 3], q: [f32; 3]| {
        [
            p[1] * q[2] - p[2] * q[1],
            p[2] * q[0] - p[0] * q[2],
            p[0] * q[1] - p[1] * q[0],
        ]
    };
    let (way, ab, ac) = (less(to, from), less(*b, *a), less(*c, *a));
    let across = cross(way, ac);
    let whole = dot(ab, across);
    if whole.abs() < 1e-9 {
        return false;
    }
    let off = less(from, *a);
    let u = dot(off, across) / whole;
    let round = cross(off, ab);
    let v = dot(way, round) / whole;
    let along = dot(ac, round) / whole;
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&along)
}

impl Floors {
    pub fn of(triangles: impl IntoIterator<Item = Triangle>) -> Self {
        let mut out = Self::default();
        for t in triangles {
            if !t.iter().flatten().all(|v| v.is_finite()) {
                continue;
            }
            let i = out.triangles.len() as u32;
            let ends = |a: usize| {
                let along = t.map(|p| p[a]);
                let lo = along.into_iter().fold(f32::INFINITY, f32::min);
                let hi = along.into_iter().fold(f32::NEG_INFINITY, f32::max);
                [cell(lo), cell(hi)]
            };
            let ([x0, x1], [y0, y1]) = (ends(0), ends(1));
            out.triangles.push(t);
            let wide = x1.saturating_sub(x0).saturating_add(1);
            let deep = y1.saturating_sub(y0).saturating_add(1);
            if wide.saturating_mul(deep) > MANY {
                out.wide.push(i);
                continue;
            }
            for x in x0..=x1 {
                for y in y0..=y1 {
                    out.cells.entry([x, y]).or_default().push(i);
                }
            }
        }
        out
    }

    /// The height at a place of the map nearest to `near`. A floor under a
    /// roof or a bridge is told from it so.
    pub fn at(&self, place: [f32; 2], near: f32) -> Option<f32> {
        let here = self.cells.get(&place.map(cell)).into_iter().flatten();
        here.chain(&self.wide)
            .filter_map(|i| over(&self.triangles[*i as usize], place))
            .min_by(|a, b| (a - near).abs().total_cmp(&(b - near).abs()))
    }

    /// The lines in which the level goes through a height: where mist that
    /// lies up to it ends, on the ground and on walls.
    pub fn crossings(&self, z: f32) -> Vec<[[f32; 3]; 2]> {
        let all = self.triangles.iter();
        all.filter_map(|t| crossing(t, z)).collect()
    }

    /// Whether some of the level is on the way from one place to another.
    pub fn between(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        let met = |i: &u32| through(&self.triangles[*i as usize], from, to);
        if self.wide.iter().any(met) {
            return true;
        }
        let [mut x, mut y] = [cell(from[0]), cell(from[1])];
        let end = [cell(to[0]), cell(to[1])];
        // How far along the way the next column of cells is, and the next row.
        let next = |axis: usize, at: i32| {
            let way = to[axis] - from[axis];
            let side = (at + i32::from(way > 0.0)) as f32 * CELL;
            if way == 0.0 {
                f32::INFINITY
            } else {
                (side - from[axis]) / way
            }
        };
        let most = x.abs_diff(end[0]) + y.abs_diff(end[1]);
        for _ in 0..=most {
            if self.cells.get(&[x, y]).is_some_and(|c| c.iter().any(met)) {
                return true;
            }
            if next(0, x) < next(1, y) {
                x += if to[0] > from[0] { 1 } else { -1 };
            } else {
                y += if to[1] > from[1] { 1 } else { -1 };
            }
        }
        false
    }

    /// The lowest ground in a shape, of what is nearest to `near` at each
    /// place of it.
    pub fn lowest(&self, shape: &Shape, near: f32) -> Option<f32> {
        lowest(shape, |p| self.at(p, near))
    }
}

/// The lowest ground in a shape, whose height at a place `ground` gives.
pub fn lowest(shape: &Shape, ground: impl Fn([f32; 2]) -> Option<f32>) -> Option<f32> {
    let frame = shape.frame();
    let share = |k: usize| (k as f32 + 0.5) / LOOKS as f32;
    (0..LOOKS * LOOKS)
        .map(|i| frame.place([share(i % LOOKS), share(i / LOOKS)]))
        .filter(|p| shape.depth(*p) >= 0.0)
        .filter_map(ground)
        .min_by(f32::total_cmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slab(at: [f32; 2], half: f32, z: f32) -> [Triangle; 2] {
        let p = |x: f32, y: f32| [at[0] + x * half, at[1] + y * half, z];
        [
            [p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0)],
            [p(-1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)],
        ]
    }

    #[test]
    fn a_floor_is_told_from_the_roof_over_it() {
        let ground = slab([0.0; 2], 200.0, 1.0);
        let roof = slab([10.0, 10.0], 3.0, 5.0);
        let floors = Floors::of(ground.into_iter().chain(roof));
        assert_eq!(floors.at([10.0, 10.0], 0.0), Some(1.0));
        assert_eq!(floors.at([10.0, 10.0], 6.0), Some(5.0));
        assert_eq!(floors.at([20.0, 10.0], 6.0), Some(1.0));
        assert_eq!(floors.at([500.0, 0.0], 0.0), None);
    }

    #[test]
    fn mist_ends_in_a_line_on_a_wall_and_on_a_slope() {
        let wall = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 9.0]];
        let floors = Floors::of(slab([0.0; 2], 20.0, 1.0).into_iter().chain([wall]));
        let lines = floors.crossings(4.5);
        assert_eq!(lines.len(), 1, "the level ground goes through no height");
        assert!(lines[0].iter().all(|p| p[1] == 0.0 && p[2] == 4.5));
        assert!(lines[0].iter().any(|p| p[0] == 2.0) && lines[0].iter().any(|p| p[0] == 4.0));
        assert!(
            floors.crossings(1.0).len() <= 1,
            "nor does ground at the height itself"
        );
    }

    #[test]
    fn a_wall_hides_what_is_behind_it() {
        let side = |x: f32, z: f32| [x, 10.0, z];
        let wall = [side(-3.0, 0.0), side(3.0, 0.0), side(0.0, 9.0)];
        for floors in [
            Floors::of([wall]),
            Floors::of([wall].into_iter().chain(slab([0.0; 2], 200.0, -1.0))),
        ] {
            for (from, to, hidden) in [
                ([0.0, 0.0, 2.0], [0.0, 30.0, 2.0], true),
                ([0.0, 30.0, 2.0], [0.0, 0.0, 2.0], true),
                ([1.0, -9.0, 1.0], [-1.5, 25.0, 1.0], true),
                ([0.0, 0.0, 2.0], [0.0, 9.0, 2.0], false),
                ([20.0, 0.0, 2.0], [20.0, 30.0, 2.0], false),
                ([0.0, 0.0, 2.0], [0.0, 30.0, 30.0], false),
            ] {
                assert_eq!(floors.between(from, to), hidden, "{from:?} to {to:?}");
            }
        }
    }

    #[test]
    fn a_wall_is_no_floor_and_a_slope_is_as_high_as_it_is_there() {
        let wall = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 9.0]];
        let slope = [[0.0, -8.0, 0.0], [8.0, -8.0, 8.0], [0.0, 8.0, 0.0]];
        let floors = Floors::of([wall, slope]);
        let z = floors.at([2.0, 0.0], 9.0).unwrap();
        assert!((z - 2.0).abs() < 1e-4, "{z}");
        let shape = Shape::drawn([1.0, -6.0], [3.0, -2.0], false, false).unwrap();
        let low = floors.lowest(&shape, 0.0).unwrap();
        assert!((low - 1.0).abs() < 0.1, "{low}");
    }
}
