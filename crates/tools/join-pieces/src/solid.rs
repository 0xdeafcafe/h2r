//! A closed, convex piece and what is cut off it.

use mesh_edit::math::{Vec3, add, cross, dot, length, newell, normalize, scale, sub};

/// A corner this near a plane is on it.
const ON: f32 = 1e-5;
/// A side smaller than this is none.
const LEAST: f32 = 1e-7;

/// A convex piece: its sides, each counter-clockwise from outside. Sides that
/// meet have the same corners there, to the bit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Solid {
    pub sides: Vec<Vec<Vec3>>,
}

/// Where the plane cuts from `p` to `q`, the same from either end.
fn cut_at(p: Vec3, dp: f32, q: Vec3, dq: f32) -> Vec3 {
    let is_first = p.iter().zip(&q).find_map(|(a, b)| (a != b).then_some(a < b)).unwrap_or(true);
    let ((p, dp), (q, dq)) = if is_first { ((p, dp), (q, dq)) } else { ((q, dq), (p, dp)) };
    let share = dp / (dp - dq);
    std::array::from_fn(|k| p[k] + (q[k] - p[k]) * share)
}

impl Solid {
    /// Between two four-cornered ends: each goes round the same way, and the
    /// second is where `along` leads.
    pub fn between(from: [Vec3; 4], to: [Vec3; 4]) -> Option<Solid> {
        let mut sides = vec![from.to_vec(), to.iter().rev().copied().collect()];
        for i in 0..4 {
            let j = (i + 1) % 4;
            sides.push(vec![from[i], to[i], to[j], from[j]]);
        }
        let mut solid = Solid { sides };
        let volume = solid.volume();
        if volume.abs() < LEAST {
            return None;
        }
        if volume < 0.0 {
            solid.sides.iter_mut().for_each(|s| s.reverse());
        }
        Some(solid)
    }

    pub fn volume(&self) -> f32 {
        let middle = self.middle();
        let of = |s: &Vec<Vec3>| dot(newell(s), sub(s[0], middle)) / 6.0;
        self.sides.iter().map(of).sum()
    }

    pub fn corners(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.sides.iter().flatten().copied()
    }

    fn middle(&self) -> Vec3 {
        let (n, sum) = self.corners().fold((0, [0.0; 3]), |(n, sum), p| (n + 1, add(sum, p)));
        scale(sum, 1.0 / n.max(1) as f32)
    }

    /// What of it is where `way` reaches `from` or more; None for nothing.
    pub fn cut(self, way: Vec3, from: f32) -> Option<Solid> {
        let depth = |p: Vec3| dot(p, way) - from;
        if self.corners().all(|p| depth(p) >= -ON) {
            return Some(self);
        }
        if self.corners().all(|p| depth(p) <= ON) {
            return None;
        }
        let mut sides = Vec::with_capacity(self.sides.len() + 1);
        let mut on: Vec<Vec3> = Vec::new();
        let mut meet = |p: Vec3| {
            if !on.contains(&p) {
                on.push(p);
            }
        };
        for side in &self.sides {
            let mut kept: Vec<Vec3> = Vec::with_capacity(side.len() + 1);
            for (i, p) in side.iter().enumerate() {
                let q = side[(i + 1) % side.len()];
                let (dp, dq) = (depth(*p), depth(q));
                if dp >= -ON {
                    kept.push(*p);
                    if dp <= ON {
                        meet(*p);
                    }
                }
                if (dp > ON && dq < -ON) || (dp < -ON && dq > ON) {
                    let at = cut_at(*p, dp, q, dq);
                    kept.push(at);
                    meet(at);
                }
            }
            if kept.len() >= 3 && length(newell(&kept)) > LEAST {
                sides.push(kept);
            }
        }
        // Round the cut, seen from the side that is gone.
        let out = scale(way, -1.0);
        let middle = scale(on.iter().fold([0.0; 3], |sum, p| add(sum, *p)), 1.0 / on.len().max(1) as f32);
        let one = normalize(cross(if way[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }, out));
        let two = cross(out, one);
        let turn = |p: &Vec3| dot(sub(*p, middle), two).atan2(dot(sub(*p, middle), one));
        on.sort_by(|p, q| turn(p).total_cmp(&turn(q)));
        if on.len() < 3 {
            return None;
        }
        sides.push(on);
        Some(Solid { sides })
    }

    /// The way side `i` faces.
    pub fn normal(&self, i: usize) -> Vec3 {
        normalize(newell(&self.sides[i]))
    }

    /// The plane of each side: the way it faces, and how far along that it is.
    pub fn planes(&self) -> Vec<(Vec3, f32)> {
        let plane = |i: usize| {
            let n = self.normal(i);
            (n, dot(n, self.sides[i][0]))
        };
        (0..self.sides.len()).map(plane).collect()
    }
}

/// From where to where the piece with these [`Solid::planes`] is at `x`, `y`,
/// and the way its top faces there.
pub(crate) fn over(planes: &[(Vec3, f32)], x: f32, y: f32) -> Option<([f32; 2], Vec3)> {
    let (mut low, mut high, mut top) = (f32::MIN, f32::MAX, [0.0, 0.0, 1.0]);
    for (n, at) in planes {
        let left = at - n[0] * x - n[1] * y;
        if n[2].abs() < 1e-4 {
            if left < 0.0 {
                return None;
            }
            continue;
        }
        let z = left / n[2];
        if n[2] < 0.0 {
            low = low.max(z);
        } else if z < high {
            (high, top) = (z, *n);
        }
    }
    (high > low).then_some(([low, high], top))
}

#[cfg(test)]
pub(crate) fn is_closed(sides: &[Vec<Vec3>]) -> bool {
    let bits = |p: Vec3| p.map(|v| (v + 0.0).to_bits());
    let mut open = std::collections::BTreeMap::new();
    for side in sides {
        for (i, p) in side.iter().enumerate() {
            let (p, q) = (bits(*p), bits(side[(i + 1) % side.len()]));
            *open.entry((p, q)).or_insert(0) += 1;
        }
    }
    open.iter().all(|((p, q), n)| *n == 1 && open.get(&(*q, *p)) == Some(&1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Solid {
        let at = |x: f32| [[x, 0.0, 0.0], [x, 1.0, 0.0], [x, 1.0, 1.0], [x, 0.0, 1.0]];
        Solid::between(at(0.0), at(1.0)).unwrap()
    }

    #[test]
    fn a_piece_is_closed_and_faces_out_whichever_way_it_was_given() {
        let at = |x: f32| [[x, 0.0, 0.0], [x, 0.0, 1.0], [x, 1.0, 1.0], [x, 1.0, 0.0]];
        for solid in [cube(), Solid::between(at(0.0), at(1.0)).unwrap(), Solid::between(at(1.0), at(0.0)).unwrap()] {
            assert!((solid.volume() - 1.0).abs() < 1e-5);
            assert!(is_closed(&solid.sides));
        }
        assert!(Solid::between(at(0.0), at(0.0)).is_none());
    }

    #[test]
    fn a_cut_leaves_a_closed_piece() {
        let way = normalize([1.0, 0.4, 0.0]);
        let left = cube().cut(way, 0.5).unwrap();
        assert!(is_closed(&left.sides), "{left:?}");
        let gone = cube().cut(scale(way, -1.0), -0.5).unwrap();
        assert!((left.volume() + gone.volume() - 1.0).abs() < 1e-4);
        assert_eq!(cube().cut([1.0, 0.0, 0.0], -1.0), Some(cube()));
        assert_eq!(cube().cut([1.0, 0.0, 0.0], 1.0), None, "a side that only touches is nothing");
        // Through two of its edges.
        let half = cube().cut(normalize([1.0, -1.0, 0.0]), 0.0).unwrap();
        assert!(is_closed(&half.sides) && (half.volume() - 0.5).abs() < 1e-4, "{half:?}");
    }

    #[test]
    fn it_says_how_high_it_is_anywhere() {
        let ([low, high], top) = over(&cube().planes(), 0.5, 0.5).unwrap();
        assert!(low.abs() < 1e-5 && (high - 1.0).abs() < 1e-5 && top[2] > 0.99);
        assert!(over(&cube().planes(), 1.5, 0.5).is_none());
    }
}
