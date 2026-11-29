//! One cubic bezier segment.

use crate::vec::Vec3;

/// A cubic bezier: end point, two handle points, end point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cubic {
    pub p: [Vec3; 4],
}

impl Cubic {
    /// The point at parameter `t` (0 to 1).
    pub fn point(&self, t: f64) -> Vec3 {
        let u = 1.0 - t;
        let b = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let mut out = [0.0; 3];
        for axis in 0..3 {
            out[axis] = b[0] * self.p[0][axis]
                + b[1] * self.p[1][axis]
                + b[2] * self.p[2][axis]
                + b[3] * self.p[3][axis];
        }
        out
    }

    /// The first derivative with respect to `t`. It is zero where a handle
    /// sits on its end point and the parameter is at that end.
    pub fn derivative(&self, t: f64) -> Vec3 {
        let u = 1.0 - t;
        let b = [3.0 * u * u, 6.0 * u * t, 3.0 * t * t];
        let mut out = [0.0; 3];
        for axis in 0..3 {
            out[axis] = b[0] * (self.p[1][axis] - self.p[0][axis])
                + b[1] * (self.p[2][axis] - self.p[1][axis])
                + b[2] * (self.p[3][axis] - self.p[2][axis]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_and_midpoint() {
        let c = Cubic {
            p: [
                [0.0, 0.0, 0.0],
                [0.0, 3.0, 0.0],
                [6.0, 3.0, 0.0],
                [6.0, 0.0, 0.0],
            ],
        };
        assert_eq!(c.point(0.0), [0.0, 0.0, 0.0]);
        assert_eq!(c.point(1.0), [6.0, 0.0, 0.0]);
        let m = c.point(0.5);
        assert!((m[0] - 3.0).abs() < 1e-12 && (m[1] - 2.25).abs() < 1e-12);
    }

    #[test]
    fn derivative_matches_difference() {
        let c = Cubic {
            p: [
                [0.0, 0.0, 0.0],
                [1.0, 2.0, 0.5],
                [3.0, 2.0, 1.0],
                [4.0, 0.0, 2.0],
            ],
        };
        let h = 1e-6;
        let a = c.point(0.3 - h);
        let b = c.point(0.3 + h);
        let d = c.derivative(0.3);
        for axis in 0..3 {
            assert!(((b[axis] - a[axis]) / (2.0 * h) - d[axis]).abs() < 1e-5);
        }
    }
}
