//! Vectors, turns and frames, in the game's axes: x forward, y left, z up.

use serde::{Deserialize, Serialize};

pub type Vec3 = [f32; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn scale(a: Vec3, by: f32) -> Vec3 {
    a.map(|v| v * by)
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn len(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

pub fn far(a: Vec3, b: Vec3) -> f32 {
    len(sub(a, b))
}

pub fn mix(a: Vec3, b: Vec3, part: f32) -> Vec3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part)
}

/// `a` one long, or none when it has no direction.
pub fn unit(a: Vec3) -> Option<Vec3> {
    let long = len(a);
    (long > 1e-6 && long.is_finite()).then(|| scale(a, 1.0 / long))
}

/// The angle between two directions, radians.
pub fn angle(a: Vec3, b: Vec3) -> f32 {
    len(cross(a, b)).atan2(dot(a, b))
}

/// Three axes (forward, left, up), each one long.
pub type Axes = [Vec3; 3];

pub const STRAIGHT: Axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// `v`, given along `axes`, in what the axes are given in.
pub fn along(axes: &Axes, v: Vec3) -> Vec3 {
    std::array::from_fn(|i| axes[0][i] * v[0] + axes[1][i] * v[1] + axes[2][i] * v[2])
}

/// The other way round: `v` as so much of each axis.
pub fn against(axes: &Axes, v: Vec3) -> Vec3 {
    axes.map(|a| dot(a, v))
}

/// The turn about `axis` (one long) by `by` radians.
pub fn about(axis: Vec3, by: f32) -> Axes {
    let (s, c) = by.sin_cos();
    STRAIGHT.map(|v| add(add(scale(v, c), scale(cross(axis, v), s)), scale(axis, dot(axis, v) * (1.0 - c))))
}

/// The shortest turn that takes `from` to `to`, `part` of the way and never
/// more than `most` radians.
pub fn turn_to(from: Vec3, to: Vec3, part: f32, most: f32) -> Axes {
    let (Some(from), Some(to)) = (unit(from), unit(to)) else { return STRAIGHT };
    let by = (angle(from, to) * part).clamp(-most, most);
    let axis = unit(cross(from, to)).or_else(|| (dot(from, to) < 0.0).then(|| square_to(from)));
    axis.map_or(STRAIGHT, |axis| about(axis, by))
}

/// Some direction at right angles to `v`.
pub fn square_to(v: Vec3) -> Vec3 {
    let other = if v[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    unit(cross(v, other)).unwrap_or([0.0, 1.0, 0.0])
}

/// Ahead, left and up for something level that looks along `ahead`.
pub fn facing(ahead: Vec3) -> Axes {
    let ahead = unit(ahead).unwrap_or(STRAIGHT[0]);
    let left = unit(cross([0.0, 0.0, 1.0], ahead)).unwrap_or(STRAIGHT[1]);
    [ahead, left, cross(ahead, left)]
}

/// `[x, y, z, w]` as axes.
pub fn quat(q: [f32; 4]) -> Axes {
    let long = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !(long > 1e-6 && long.is_finite()) {
        return STRAIGHT;
    }
    let [x, y, z, w] = q.map(|v| v / long);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y)],
        [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)],
        [2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

/// Where a thing is and which way it stands.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub axes: Axes,
    pub at: Vec3,
    pub scale: f32,
}

impl Default for Frame {
    fn default() -> Self {
        Self { axes: STRAIGHT, at: [0.0; 3], scale: 1.0 }
    }
}

impl Frame {
    /// Standing at `at`, facing `facing` degrees, tipped forward and over to
    /// the left.
    pub fn standing(at: Vec3, facing: f32, tip: [f32; 2], scale: f32) -> Self {
        let turned = about([0.0, 0.0, 1.0], facing.to_radians());
        let tipped = about([0.0, 1.0, 0.0], tip[0].to_radians());
        let over = about([1.0, 0.0, 0.0], -tip[1].to_radians());
        let axes = over.map(|v| along(&turned, along(&tipped, v)));
        Self { axes, at, scale }
    }

    pub fn point(&self, p: Vec3) -> Vec3 {
        add(self.at, scale(along(&self.axes, p), self.scale))
    }

    /// `inner`, given in this frame, in what this frame is given in.
    pub fn with(&self, inner: &Self) -> Self {
        Self { axes: inner.axes.map(|v| along(&self.axes, v)), at: self.point(inner.at), scale: self.scale * inner.scale }
    }

    /// `p` as this frame has it.
    pub fn within(&self, p: Vec3) -> Vec3 {
        scale(against(&self.axes, sub(p, self.at)), 1.0 / self.scale)
    }

    pub fn is_finite(&self) -> bool {
        self.axes.iter().flatten().chain(&self.at).chain([&self.scale]).all(|v| v.is_finite())
    }
}

#[cfg(test)]
pub(crate) fn near(a: Vec3, b: Vec3) -> bool {
    far(a, b) < 1e-3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facing_ninety_is_to_the_left() {
        let frame = Frame::standing([1.0, 0.0, 0.0], 90.0, [0.0; 2], 2.0);
        assert!(near(frame.point([1.0, 0.0, 0.0]), [1.0, 2.0, 0.0]));
        assert!(near(frame.within([1.0, 2.0, 0.0]), [1.0, 0.0, 0.0]));
        let bowed = Frame::standing([0.0; 3], 0.0, [90.0, 0.0], 1.0);
        assert!(near(bowed.point([0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]), "tipped forward, its top is in front");
        let leaning = Frame::standing([0.0; 3], 0.0, [0.0, 90.0], 1.0);
        assert!(near(leaning.point([0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]), "tipped to its left");
    }

    #[test]
    fn a_turn_goes_all_the_way_or_as_far_as_it_may() {
        let (x, y) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(near(along(&turn_to(x, y, 1.0, 9.0), x), y));
        let some = along(&turn_to(x, y, 1.0, 0.5), x);
        assert!((angle(x, some) - 0.5).abs() < 1e-4);
        assert!(near(along(&turn_to(x, scale(x, -1.0), 1.0, 9.0), x), scale(x, -1.0)), "right round");
        let q = [0.0, 0.0, (0.5f32).sin(), (0.5f32).cos()];
        assert!(near(along(&quat(q), x), along(&about([0.0, 0.0, 1.0], 1.0), x)));
    }
}
