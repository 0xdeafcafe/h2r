//! The analytic world the collision routines are answered from.
//!
//! One infinite plane. The oracle answers Halo 1's feature gather (`0x171f10`)
//! and feature test (`0x86720`) from it, and the port is given the same
//! plane, so both see the same surface.

/// A plane `n . x = d` with a unit normal.
#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub n: [f32; 3],
    pub d: f32,
}

impl Plane {
    /// The ground at height `z`.
    pub fn ground(z: f32) -> Self {
        Plane { n: [0.0, 0.0, 1.0], d: z }
    }

    /// Signed distance of `p` above the plane.
    pub fn height(&self, p: [f32; 3]) -> f32 {
        self.n[0] * p[0] + self.n[1] * p[1] + self.n[2] * p[2] - self.d
    }

    /// Where along `origin + t * delta`, `t` in `[0, 1]`, the segment passes
    /// from the front of the plane to the back: its first hit.
    pub fn ray(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<f32> {
        let h0 = self.height(origin);
        let far = [origin[0] + delta[0], origin[1] + delta[1], origin[2] + delta[2]];
        let h1 = self.height(far);
        (h0 >= 0.0 && h1 < 0.0).then(|| h0 / (h0 - h1))
    }

    /// How far a sphere of radius `r` at `p` sinks into the plane; positive
    /// when it overlaps.
    pub fn depth(&self, p: [f32; 3], r: f32) -> f32 {
        r - self.height(p)
    }
}
