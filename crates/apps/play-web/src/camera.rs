//! The scene's camera (docs/apps/play-web/web-scene.md, "How it works"): a slow
//! orbit inside the scene's box, looking at its centre, with a gentle rise
//! and fall. Halo's world is Z up; matrices are column-major (`m[column]`),
//! right-handed, with WebGPU's 0 to 1 clip depth.

pub type Mat4 = [[f32; 4]; 4];

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 { [a[0] / l, a[1] / l, a[2] / l] } else { a }
}

/// A right-handed perspective projection to WebGPU's clip space: depth 0 at
/// `near`, 1 at `far`.
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y / 2.0).tan();
    let r = far / (near - far);
    [[f / aspect, 0.0, 0.0, 0.0], [0.0, f, 0.0, 0.0], [0.0, 0.0, r, -1.0], [0.0, 0.0, r * near, 0.0]]
}

/// A right-handed view from `eye` toward `target`, `up` the world's up.
pub fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> Mat4 {
    let f = normalize(sub(target, eye));
    let s = normalize(cross(f, up));
    let u = cross(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0],
    ]
}

/// `a * b`.
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

/// `m * (p, 1)`.
pub fn transform(m: &Mat4, p: [f32; 3]) -> [f32; 4] {
    let mut out = [0.0; 4];
    for r in 0..4 {
        out[r] = m[0][r] * p[0] + m[1][r] * p[1] + m[2][r] * p[2] + m[3][r];
    }
    out
}

/// Seconds for one turn of the orbit.
pub const PERIOD: f32 = 120.0;
/// Vertical field of view, radians (about 70 degrees).
pub const FOV_Y: f32 = 1.22;

/// An orbit about `centre` at `radius`, `height` above it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub centre: [f32; 3],
    pub radius: f32,
    pub height: f32,
    pub near: f32,
    pub far: f32,
}

impl Orbit {
    /// An orbit for a scene's box: inside it, a third of the way out
    /// across its widest side, a little above the middle.
    pub fn around(min: [f32; 3], max: [f32; 3]) -> Self {
        let centre = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, (min[2] + max[2]) / 2.0];
        let extent = sub(max, min);
        let diagonal = dot(extent, extent).sqrt().max(1.0);
        let wide = extent[0].max(extent[1]).max(1.0);
        Self {
            centre,
            radius: wide / 3.0,
            height: (extent[2] * 0.15).max(diagonal * 0.02),
            near: (diagonal * 0.0005).max(0.01),
            far: diagonal * 3.0,
        }
    }

    /// Where the camera is `t` seconds in.
    pub fn eye(&self, t: f32) -> [f32; 3] {
        let a = std::f32::consts::TAU * (t / PERIOD).fract();
        let rise = 1.0 + 0.3 * (2.0 * a).sin();
        [
            self.centre[0] + self.radius * a.cos(),
            self.centre[1] + self.radius * a.sin(),
            self.centre[2] + self.height * rise,
        ]
    }

    /// The view and projection `t` seconds in, for a target `aspect` wide.
    pub fn view_proj(&self, t: f32, aspect: f32) -> Mat4 {
        let view = look_at(self.eye(t), self.centre, [0.0, 0.0, 1.0]);
        mul(&perspective(FOV_Y, aspect.max(1e-3), self.near, self.far), &view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// The point looked at lands in the middle of the picture; points at
    /// the near and far distances land at depth 0 and 1.
    #[test]
    fn the_target_is_centred_and_depth_runs_near_to_far() {
        let (eye, target) = ([10.0, 0.0, 2.0], [0.0, 0.0, 2.0]);
        let m = mul(&perspective(FOV_Y, 1.5, 0.5, 100.0), &look_at(eye, target, [0.0, 0.0, 1.0]));
        let c = transform(&m, target);
        assert!(close(c[0] / c[3], 0.0) && close(c[1] / c[3], 0.0), "{c:?}");
        let near = transform(&m, [9.5, 0.0, 2.0]);
        let far = transform(&m, [-90.0, 0.0, 2.0]);
        assert!(close(near[2] / near[3], 0.0), "{near:?}");
        assert!(close(far[2] / far[3], 1.0), "{far:?}");
        // Up is up: a point above the target is in the top half.
        let above = transform(&m, [0.0, 0.0, 3.0]);
        assert!(above[1] / above[3] > 0.0);
    }

    /// The orbit keeps its radius and comes back round after a period.
    #[test]
    fn the_orbit_circles_the_centre() {
        let o = Orbit::around([-30.0, -10.0, 0.0], [30.0, 10.0, 12.0]);
        assert_eq!(o.centre, [0.0, 0.0, 6.0]);
        assert!(close(o.radius, 20.0));
        for t in [0.0, 13.0, 61.0] {
            let e = o.eye(t);
            assert!(close((e[0] * e[0] + e[1] * e[1]).sqrt(), o.radius), "{t}: {e:?}");
            assert!(e[2] > o.centre[2], "above the middle");
        }
        let (a, b) = (o.eye(5.0), o.eye(5.0 + PERIOD));
        assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-2), "{a:?} {b:?}");
        assert!(o.near > 0.0 && o.far > o.near);
    }
}
