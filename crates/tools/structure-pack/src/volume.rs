//! A recipe's volume as flat sides, and splitting a face where a side
//! crosses it.
//!
//! A split corner keeps where it lies between the face's own three, so
//! anything the face has a value of at each corner (texture coordinates,
//! normals, lightmap coordinates) reads there too. Two faces that share an
//! edge are split at the same point of it, to the last bit.

use mesh_edit::math::{Vec3, cross, dot, length, lerp, normalize, sub};

use crate::level::{EMPTY, grow};
use crate::recipe::{Keep, Volume};

/// How far off a side still counts as on it.
const ON: f32 = 1e-4;

/// Which side of a recipe's volume made an edge.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Side {
    /// Of [`crate::Recipe::cut`], or of what is left behind.
    pub leave: bool,
    /// Which volume of that list.
    pub volume: u16,
    /// Which side of the volume: a prism's outline edges in order, then its
    /// bottom and its top. A half has its line for an outline.
    pub plane: u16,
}

/// An upright convex volume.
#[derive(Clone, Debug, PartialEq)]
pub struct Convex {
    /// Unit normals out of it and how far along them the side is.
    pub sides: Vec<(Vec3, f32)>,
    pub bounds: [Vec3; 2],
    /// What lies in one of these sides, by number, is outside: it is in
    /// what is on the other side of it.
    pub open: Vec<u16>,
}

impl Convex {
    /// `None` for rooms, which are not a shape.
    pub fn new(volume: &Volume) -> Option<Convex> {
        match volume {
            Volume::Prism { prism, from, to } => Some(Convex::prism(prism, *from, *to)),
            Volume::Box { centre, size, turn } => {
                let (s, c) = turn.to_radians().sin_cos();
                let [w, d] = [0.5 * size[0], 0.5 * size[1]];
                let outline = [[-w, -d], [w, -d], [w, d], [-w, d]]
                    .map(|[x, y]| [centre[0] + c * x - s * y, centre[1] + s * x + c * y]);
                Some(Convex::prism(
                    &outline,
                    centre[2] - 0.5 * size[2],
                    centre[2] + 0.5 * size[2],
                ))
            }
            Volume::Half {
                line,
                keep,
                from,
                to,
                ..
            } => Some(Convex::half(*line, *keep, *from, *to)),
            Volume::Rooms { .. } | Volume::Flats { .. } => None,
        }
    }

    fn prism(outline: &[[f32; 2]], from: f32, to: f32) -> Convex {
        let mut bounds = EMPTY;
        let mut sides = Vec::with_capacity(outline.len() + 2);
        for (i, a) in outline.iter().enumerate() {
            let b = outline[(i + 1) % outline.len()];
            let out = normalize([b[1] - a[1], a[0] - b[0], 0.0]);
            sides.push((out, dot(out, [a[0], a[1], 0.0])));
            grow(&mut bounds, [a[0], a[1], from]);
            grow(&mut bounds, [a[0], a[1], to]);
        }
        sides.push(([0.0, 0.0, -1.0], -from));
        sides.push(([0.0, 0.0, 1.0], to));
        Convex {
            sides,
            bounds,
            open: Vec::new(),
        }
    }

    /// One side of a line. The other side of it has the same line to the
    /// last bit, whichever way round either is written, so a face across it
    /// is split at the same points for both.
    fn half(line: [[f32; 2]; 2], keep: Keep, from: Option<f32>, to: Option<f32>) -> Convex {
        let [mut a, mut b] = line;
        let mut left = keep == Keep::Left;
        if a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).is_gt() {
            (a, b, left) = (b, a, !left);
        }
        let out = normalize([b[1] - a[1], a[0] - b[0], 0.0]);
        let far = dot(out, [a[0], a[1], 0.0]);
        let line = if left {
            (out, far)
        } else {
            (out.map(|x| -x), -far)
        };
        let low = from.unwrap_or(f32::NEG_INFINITY);
        let high = to.unwrap_or(f32::INFINITY);
        let wide = f32::INFINITY;
        // What lies in the line is the left one's, and what lies in a height
        // is what is above it's.
        let mut open = vec![2];
        if !left {
            open.push(0);
        }
        Convex {
            sides: vec![line, ([0.0, 0.0, -1.0], -low), ([0.0, 0.0, 1.0], high)],
            bounds: [[-wide, -wide, low], [wide, wide, high]],
            open,
        }
    }

    /// Whether `p` is this one's, where each place is one's only.
    pub fn owns(&self, p: Vec3) -> bool {
        self.sides.iter().enumerate().all(|(plane, (out, far))| {
            let off = dot(*out, p) - far;
            off < 0.0 || (off == 0.0 && !self.open.contains(&(plane as u16)))
        })
    }

    /// Whether `polygon` lies in a side that is open.
    fn is_beside(&self, polygon: &[Node]) -> bool {
        self.open.iter().any(|plane| {
            let (out, far) = self.sides[usize::from(*plane)];
            polygon.iter().all(|n| (dot(out, n.at) - far).abs() <= ON)
        })
    }

    pub fn holds(&self, p: Vec3) -> bool {
        self.nearly_holds(p, ON)
    }

    /// Whether `p` is inside or no more than `slack` past a side.
    pub fn nearly_holds(&self, p: Vec3, slack: f32) -> bool {
        self.sides
            .iter()
            .all(|(out, far)| dot(*out, p) <= far + slack)
    }

    fn may_meet(&self, polygon: &[Node]) -> bool {
        (0..3).all(|k| {
            polygon.iter().any(|n| n.at[k] >= self.bounds[0][k] - ON)
                && polygon.iter().any(|n| n.at[k] <= self.bounds[1][k] + ON)
        })
    }

    /// The part of `polygon` inside, and the parts outside.
    pub(crate) fn split(
        &self,
        polygon: Vec<Node>,
        side: impl Fn(u16) -> Side,
    ) -> (Option<Vec<Node>>, Vec<Vec<Node>>) {
        let mut outside = Vec::new();
        if !self.may_meet(&polygon) || self.is_beside(&polygon) {
            return (None, vec![polygon]);
        }
        let mut rest = polygon.clone();
        for (plane, &(out, far)) in self.sides.iter().enumerate() {
            let (within, beyond) = split(rest, out, far, side(plane as u16));
            outside.extend(beyond);
            match within {
                Some(within) => rest = within,
                // Sides crossed before this one cut nothing off after all.
                None => return (None, vec![polygon]),
            }
        }
        (Some(rest), outside)
    }
}

/// A corner of a face, or of what is left of one.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Node {
    /// How much of each of the face's own corners it is.
    pub of: Vec3,
    pub at: Vec3,
    /// The side that made the edge from here to the next corner.
    pub cut: Option<Side>,
}

/// A whole face.
pub(crate) fn whole(p: [Vec3; 3]) -> Vec<Node> {
    (0..3)
        .map(|i| Node {
            of: std::array::from_fn(|k| if k == i { 1.0 } else { 0.0 }),
            at: p[i],
            cut: None,
        })
        .collect()
}

/// A polygon that is no face of the level's picture: its corners are no
/// share of any face's.
pub(crate) fn ring(points: &[Vec3]) -> Vec<Node> {
    let node = |p: &Vec3| Node {
        of: [0.0; 3],
        at: *p,
        cut: None,
    };
    points.iter().map(node).collect()
}

/// A convex polygon on both sides of a plane. One that lies in the plane is
/// within.
fn split(
    polygon: Vec<Node>,
    out: Vec3,
    far: f32,
    side: Side,
) -> (Option<Vec<Node>>, Option<Vec<Node>>) {
    let off: Vec<f32> = polygon
        .iter()
        .map(|n| {
            let d = dot(out, n.at) - far;
            if d.abs() <= ON { 0.0 } else { d }
        })
        .collect();
    if off.iter().all(|d| *d <= 0.0) {
        return (Some(polygon), None);
    }
    if off.iter().all(|d| *d >= 0.0) {
        return (None, Some(polygon));
    }
    let n = polygon.len();
    // The side to keep has `sign * off <= 0`.
    let half = |sign: f32| {
        let mut kept = Vec::with_capacity(n + 1);
        for i in 0..n {
            let (a, b) = (polygon[i], polygon[(i + 1) % n]);
            let (da, db) = (sign * off[i], sign * off[(i + 1) % n]);
            if da <= 0.0 {
                // From a corner on the plane the next one kept is along it.
                let cut = if da == 0.0 && db > 0.0 {
                    Some(side)
                } else {
                    a.cut
                };
                kept.push(Node { cut, ..a });
            }
            if da * db < 0.0 {
                let cut = if da < 0.0 { Some(side) } else { a.cut };
                kept.push(Node {
                    cut,
                    ..crossing(a, off[i], b, off[(i + 1) % n])
                });
            }
        }
        kept
    };
    (Some(half(1.0)), Some(half(-1.0)))
}

/// Where the edge between two corners crosses the plane. The same whichever
/// way the edge is walked.
fn crossing(a: Node, da: f32, b: Node, db: f32) -> Node {
    let order = (0..3)
        .map(|k| a.at[k].total_cmp(&b.at[k]))
        .find(|o| o.is_ne());
    let (a, da, b, db) = if order.is_some_and(|o| o.is_gt()) {
        (b, db, a, da)
    } else {
        (a, da, b, db)
    };
    let t = da / (da - db);
    Node {
        of: lerp(a.of, b.of, t),
        at: lerp(a.at, b.at, t),
        cut: None,
    }
}

/// A polygon's area.
pub(crate) fn area(polygon: &[Node]) -> f32 {
    let Some(first) = polygon.first() else {
        return 0.0;
    };
    polygon
        .windows(2)
        .skip(1)
        .map(|w| {
            let c = cross(sub(w[0].at, first.at), sub(w[1].at, first.at));
            0.5 * length(c)
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(plane: u16) -> Side {
        Side {
            leave: false,
            volume: 0,
            plane,
        }
    }

    fn unit() -> Convex {
        Convex::new(&Volume::Prism {
            prism: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            from: 0.0,
            to: 1.0,
        })
        .unwrap()
    }

    #[test]
    fn a_turned_box_holds_what_is_in_it() {
        let turned = Convex::new(&Volume::Box {
            centre: [10.0, 0.0, 2.0],
            size: [8.0, 2.0, 4.0],
            turn: 90.0,
        })
        .unwrap();
        assert!(turned.holds([10.0, 3.9, 0.1]) && turned.holds([10.9, -3.9, 3.9]));
        assert!(!turned.holds([13.0, 0.0, 2.0]) && !turned.holds([10.0, 0.0, 4.5]));
    }

    #[test]
    fn a_face_across_a_corner_is_split_and_nothing_is_lost() {
        // Level, over the corner at 1, 1.
        let face = whole([[0.5, 0.5, 0.5], [2.5, 0.5, 0.5], [0.5, 2.5, 0.5]]);
        let all = area(&face);
        let (inside, outside) = unit().split(face, side);
        let inside = inside.unwrap();
        assert!((area(&inside) - 0.25).abs() < 1e-5);
        let left: f32 = outside.iter().map(|p| area(p)).sum();
        assert!((area(&inside) + left - all).abs() < 1e-4);
        // Its two new edges say which sides made them.
        let mut made: Vec<u16> = inside
            .iter()
            .filter_map(|n| n.cut)
            .map(|s| s.plane)
            .collect();
        made.sort_unstable();
        assert_eq!(made, [1, 2]);
        // A corner knows where it lies in the face it came from.
        for n in &inside {
            assert!((n.of.iter().sum::<f32>() - 1.0).abs() < 1e-5);
            assert!((0.5 + 2.0 * n.of[1] - n.at[0]).abs() < 1e-5);
        }
    }

    #[test]
    fn a_face_beside_the_volume_is_left_whole() {
        let face = whole([[1.2, -3.0, 0.5], [4.0, 0.9, 0.5], [1.2, 0.9, 0.5]]);
        let (inside, outside) = unit().split(face.clone(), side);
        assert_eq!((inside, outside), (None, vec![face]));
        // Its bounds meet the volume's and it does not.
        let near = whole([[0.9, -1.0, 0.5], [3.0, 1.5, 0.5], [3.0, -1.0, 0.5]]);
        let (inside, outside) = unit().split(near.clone(), side);
        assert_eq!((inside, outside), (None, vec![near]));
    }

    #[test]
    fn neighbours_are_split_at_the_same_point() {
        let (a, b) = ([0.31, 0.2, 0.17], [1.73, 0.9, 0.61]);
        let split = |p: [Vec3; 3]| unit().split(whole(p), side).0.unwrap();
        let one = split([a, b, [0.4, 0.95, 0.2]]);
        let other = split([b, a, [0.4, 0.05, 0.2]]);
        let on = |polygon: &[Node]| -> Vec<Vec3> {
            polygon
                .iter()
                .map(|n| n.at)
                .filter(|p| p[0] > 0.99 && p[1] > 0.5 && p[1] < 0.6)
                .collect()
        };
        assert_eq!(on(&one).len(), 1);
        assert_eq!(on(&one), on(&other));
    }

    #[test]
    fn a_wall_in_the_volumes_own_side_is_inside() {
        let wall = whole([[1.0, 0.2, 0.2], [1.0, 0.8, 0.2], [1.0, 0.8, 0.8]]);
        let (inside, outside) = unit().split(wall.clone(), side);
        assert_eq!((inside, outside.len()), (Some(wall), 0));
    }
}
