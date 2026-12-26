//! Placing a piece: quarter turns and a mirror, and the vector helpers.

use std::ops::Range;

use serde::{Deserialize, Serialize};

pub use mesh_edit::math::{Vec2, Vec3, add, cross, dot, length, normalize, scale, sub};

/// The four quarter turns about +z, counter-clockwise, as `[cos, sin]`.
pub const QUARTERS: [[f32; 2]; 4] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];

/// Where a piece stands: mirrored across its own x, turned about +z, then
/// moved. A piece always stands upright.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    #[serde(default)]
    pub mirror: bool,
    /// `[cos, sin]` of the turn.
    pub turn: [f32; 2],
    pub offset: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            mirror: false,
            turn: QUARTERS[0],
            offset: [0.0; 3],
        }
    }
}

impl Transform {
    /// A direction, mirrored and turned.
    pub fn vector(&self, v: Vec3) -> Vec3 {
        let [c, s] = self.turn;
        let x = if self.mirror { -v[0] } else { v[0] };
        [c * x - s * v[1], s * x + c * v[1], v[2]]
    }

    pub fn point(&self, p: Vec3) -> Vec3 {
        add(self.vector(p), self.offset)
    }

    /// Where something at `inner`, in this one's space, stands.
    pub fn of(&self, inner: &Transform) -> Transform {
        let [a, b] = self.turn;
        let [c, s] = inner.turn;
        // A mirror turns what it holds the other way.
        let s = if self.mirror { -s } else { s };
        Transform {
            mirror: self.mirror != inner.mirror,
            turn: [a * c - b * s, a * s + b * c],
            offset: self.point(inner.offset),
        }
    }

    /// `other` seen from this one's space, neither mirrored.
    pub(crate) fn seen(&self, other: &Transform) -> Transform {
        let [c, s] = other.turn;
        let turn = unturn(self.turn, [c, s, 0.0]);
        Transform {
            mirror: false,
            turn: [turn[0], turn[1]],
            offset: unturn(self.turn, sub(other.offset, self.offset)),
        }
    }

    /// Whether two places are the same, within `far` units.
    pub(crate) fn is_near(&self, other: &Transform, far: f32) -> bool {
        let turned = self.turn[0] * other.turn[0] + self.turn[1] * other.turn[1];
        self.mirror == other.mirror
            && turned > 0.999
            && length(sub(self.offset, other.offset)) <= far
    }
}

/// `v` turned back by `turn`.
pub(crate) fn unturn(turn: [f32; 2], v: Vec3) -> Vec3 {
    let [c, s] = turn;
    [c * v[0] + s * v[1], c * v[1] - s * v[0], v[2]]
}

/// A box that holds nothing yet.
pub(crate) const EMPTY: [Vec3; 2] = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];

pub(crate) fn grow(bounds: &mut [Vec3; 2], p: Vec3) {
    for a in 0..3 {
        bounds[0][a] = bounds[0][a].min(p[a]);
        bounds[1][a] = bounds[1][a].max(p[a]);
    }
}

/// A box's size; zero when it holds nothing.
pub(crate) fn extent(bounds: &[Vec3; 2]) -> Vec3 {
    std::array::from_fn(|a| (bounds[1][a] - bounds[0][a]).max(0.0))
}

/// The part of a triangle between a box's sides along `axes`; empty when
/// none of it is.
pub(crate) fn clipped(face: &[Vec3; 3], room: &[Vec3; 2], axes: Range<usize>) -> Vec<Vec3> {
    let mut points: Vec<Vec3> = face.to_vec();
    for k in axes {
        for (limit, sign) in [(room[0][k], 1.0), (room[1][k], -1.0)] {
            let inside = |p: Vec3| sign * (p[k] - limit);
            let mut kept = Vec::with_capacity(points.len() + 1);
            for (i, &a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                let (da, db) = (inside(a), inside(b));
                if da >= 0.0 {
                    kept.push(a);
                }
                if (da >= 0.0) != (db >= 0.0) {
                    kept.push(add(a, scale(sub(b, a), da / (da - db))));
                }
            }
            points = kept;
        }
    }
    points
}

/// How far `p` is from the segment `a` to `b`.
pub(crate) fn segment_distance(a: Vec3, b: Vec3, p: Vec3) -> f32 {
    let (d, r) = (sub(b, a), sub(p, a));
    let len2 = dot(d, d);
    let t = if len2 > 0.0 {
        (dot(r, d) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    length(sub(r, scale(d, t)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transform_mirrors_then_turns_then_moves() {
        let t = Transform {
            mirror: true,
            turn: QUARTERS[1],
            offset: [10.0, 0.0, 1.0],
        };
        // x 2 mirrors to -2, a quarter turn takes -x to -y.
        assert_eq!(t.point([2.0, 0.0, 0.0]), [10.0, -2.0, 1.0]);
        assert_eq!(t.vector([0.0, 1.0, 0.0]), [-1.0, 0.0, 0.0]);
        assert_eq!(unturn(QUARTERS[1], [0.0, 3.0, 5.0]), [3.0, 0.0, 5.0]);
    }

    #[test]
    fn places_nest_through_mirrors_and_turns() {
        let outer = Transform {
            mirror: true,
            turn: [0.6, 0.8],
            offset: [3.0, -1.0, 2.0],
        };
        let inner = Transform {
            mirror: false,
            turn: QUARTERS[1],
            offset: [1.0, 4.0, 0.0],
        };
        let p = [0.5, -2.0, 1.0];
        assert!(length(sub(outer.of(&inner).point(p), outer.point(inner.point(p)))) < 1e-5);
        let plain = Transform {
            mirror: false,
            ..outer
        };
        assert!(plain.of(&plain.seen(&inner)).is_near(&inner, 1e-5));
        assert!(!outer.is_near(&plain, 1.0));
    }

    #[test]
    fn segment_distance_stops_at_the_ends() {
        let (a, b) = ([0.0; 3], [2.0, 0.0, 0.0]);
        assert_eq!(segment_distance(a, b, [1.0, 3.0, 0.0]), 3.0);
        assert_eq!(segment_distance(a, b, [5.0, 4.0, 0.0]), 5.0);
        assert_eq!(segment_distance(a, a, [0.0, 0.0, 2.0]), 2.0);
    }
}
