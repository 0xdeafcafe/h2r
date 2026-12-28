//! Places and ways.

use crate::V3;

pub(crate) fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

/// `at`, and so far along `way`.
pub(crate) fn out(at: V3, way: V3, by: f32) -> V3 {
    std::array::from_fn(|i| at[i] + way[i] * by)
}

pub(crate) fn long(v: V3) -> f32 {
    dot(v, v).sqrt()
}

/// `v` one unit long; none where it goes nowhere.
pub(crate) fn unit(v: V3) -> Option<V3> {
    let l = long(v);
    (l > 1e-6).then(|| v.map(|c| c / l))
}

/// Some way square to `v`.
pub(crate) fn aside(v: V3) -> V3 {
    let from = if v[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    unit(cross(v, from)).unwrap_or([0.0, 1.0, 0.0])
}

/// Where a shape hangs, and its forward, left and up there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub at: V3,
    pub axes: [V3; 3],
}

impl Frame {
    pub const ROOT: Self = Self { at: [0.0; 3], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };

    /// The same place and way round, standing level.
    #[must_use]
    pub fn level(self) -> Self {
        let flat = |v: V3| unit([v[0], v[1], 0.0]).filter(|_| v[0].hypot(v[1]) > 0.05);
        let ahead = flat(self.axes[0]).or_else(|| flat(self.axes[2]).map(|v| v.map(|c| -c))).unwrap_or([1.0, 0.0, 0.0]);
        let up = [0.0, 0.0, 1.0];
        Self { at: self.at, axes: [ahead, cross(up, ahead), up] }
    }

    /// So far ahead, left and up of it.
    pub fn point(&self, by: V3) -> V3 {
        (0..3).fold(self.at, |p, n| out(p, self.axes[n], by[n]))
    }
}

/// What the pointer points along. `way` is one unit long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub from: V3,
    pub way: V3,
}

impl Ray {
    /// How squarely it meets the plane that faces `face`: 1 is head on.
    pub(crate) fn squarely(&self, face: V3) -> f32 {
        dot(self.way, face).abs()
    }

    /// Where it meets the plane through `at` that faces `face`.
    pub(crate) fn plane(&self, at: V3, face: V3) -> Option<V3> {
        let down = dot(self.way, face);
        if down.abs() < 1e-5 {
            return None;
        }
        let far = dot(sub(at, self.from), face) / down;
        (far > 0.0).then(|| out(self.from, self.way, far))
    }

    /// How far along the line from `at` going `way` it passes nearest.
    pub(crate) fn along(&self, at: V3, way: V3) -> Option<f32> {
        let (b, d) = (dot(self.way, way), sub(at, self.from));
        let square = 1.0 - b * b;
        // Looked straight down the line, no place along it is nearer.
        (square > 1e-3).then(|| (b * dot(self.way, d) - dot(way, d)) / square)
    }

    /// How far along itself it comes nearest to `p`, and how near.
    pub(crate) fn near(&self, p: V3) -> (f32, f32) {
        let far = dot(sub(p, self.from), self.way).max(0.0);
        (far, long(sub(p, out(self.from, self.way, far))))
    }

    /// How far along itself it is inside `r` of the line from `a` to `b`.
    pub(crate) fn rod(&self, a: V3, b: V3, r: f32) -> Option<f32> {
        let whole = long(sub(b, a));
        let way = unit(sub(b, a))?;
        let at = self.along(a, way).unwrap_or(0.0).clamp(0.0, whole);
        let (far, off) = self.near(out(a, way, at));
        (off <= r && far > 0.0).then_some(far)
    }
}
