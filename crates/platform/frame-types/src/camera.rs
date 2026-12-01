//! A view's camera and the view and projection the native pass draws
//! with. Pure: `scene_extract` reads it from the game's render camera
//! record; nothing here knows guest memory.
//!
//! The render camera record (`0x0002f800` fills it per view;
//! docs/rewrites/engine/occlusion-culling.md, "Camera and view"): position `+0`,
//! forward `+0xc`, up `+0x18`, vertical FOV `+0x28` (radians), viewport
//! `+0x30` (i16 top, left, bottom, right), near `+0x40`, far `+0x44`.
//! World space is z up. The projection follows the game's builder
//! `0x0002fb70`: `t = tan(fov / 2)`, y scale `1 / t`, x scale
//! `1 / (t · aspect)`, aspect `(right - left) / (bottom - top)`.

use serde::Serialize;

/// Matrices are column-major (`m[column][row]`), as WGSL's `mat4x4`.
pub type Mat4 = [[f32; 4]; 4];

/// A view's camera (`frame_scene::View::camera`).
pub type Camera = RenderCamera;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RenderCamera {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    /// Vertical field of view, radians.
    pub fov: f32,
    /// X and Y scales and off-centre terms from the rendered projection.
    /// Present for an extracted game view. Independently constructed cameras
    /// use their vertical FOV and viewport.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection_xy: Option<[f32; 4]>,
    /// Top, left, bottom, right in guest pixels.
    pub viewport: [i16; 4],
    pub near: f32,
    pub far: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalize(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

/// `a · b` for column-major matrices.
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

/// `m · v`.
pub fn transform(m: &Mat4, v: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0; 4];
    for r in 0..4 {
        out[r] = (0..4).map(|c| m[c][r] * v[c]).sum();
    }
    out
}

impl RenderCamera {
    /// Whether this is a usable camera: finite, non-zero axes, a
    /// non-empty viewport, `far > near > 0`. A record that is not is not
    /// a camera (`scene_extract::layout::camera::read`).
    pub fn is_usable(&self) -> bool {
        let finite = self
            .position
            .iter()
            .chain(&self.forward)
            .chain(&self.up)
            .chain([&self.fov, &self.near, &self.far])
            .all(|f| f.is_finite());
        let [top, left, bottom, right] = self.viewport;
        finite
            && self.fov > 0.0
            && self.fov < std::f32::consts::PI
            && self.near > 0.0
            && self.far > self.near
            && right > left
            && bottom > top
            && normalize(cross(self.forward, self.up)).is_some()
    }

    /// The viewport's width over its height.
    pub fn aspect(&self) -> f32 {
        let [top, left, bottom, right] = self.viewport;
        (f32::from(right) - f32::from(left)) / (f32::from(bottom) - f32::from(top))
    }

    /// World to view: x right, y up, z backwards (right-handed, looking
    /// down -z), so the view depth along `forward` is `-z`, the `w` the
    /// projection makes.
    pub fn view(&self) -> Mat4 {
        let f = normalize(self.forward).unwrap_or([1.0, 0.0, 0.0]);
        let r = normalize(cross(f, self.up)).unwrap_or([0.0, -1.0, 0.0]);
        let u = cross(r, f);
        let p = self.position;
        [
            [r[0], u[0], -f[0], 0.0],
            [r[1], u[1], -f[1], 0.0],
            [r[2], u[2], -f[2], 0.0],
            [-dot(r, p), -dot(u, p), dot(f, p), 1.0],
        ]
    }

    /// View to clip, wgpu depth range 0..1 between near and far. Clip `w`
    /// is the view depth; the fragment shader writes the W-buffer depth
    /// from it ([`w_depth`]), so clip z only clips.
    pub fn projection(&self) -> Mat4 {
        let t = (self.fov * 0.5).tan();
        let [xs, ys, dx, dy] = self.projection_xy
            .unwrap_or_else(|| [1.0 / (t * self.aspect()), 1.0 / t, 0.0, 0.0]);
        let (n, f) = (self.near, self.far);
        [
            [xs, 0.0, 0.0, 0.0],
            [0.0, ys, 0.0, 0.0],
            [dx, dy, f / (n - f), -1.0],
            [0.0, 0.0, n * f / (n - f), 0.0],
        ]
    }

    pub fn view_projection(&self) -> Mat4 {
        mul(&self.projection(), &self.view())
    }

    /// The world ray through a point of the view: `ndc` is `[x, y]` across
    /// the viewport in `-1..=1`, x right and y up (the projection's own
    /// clip space), so the centre `[0, 0]` is `forward`. The origin is the
    /// eye; the direction is a unit vector. The inverse of
    /// [`Self::projection`], off-centre terms included.
    pub fn ray(&self, ndc: [f32; 2]) -> ([f32; 3], [f32; 3]) {
        let [xs, ys, dx, dy] = self.projection_xy.unwrap_or_else(|| {
            let t = (self.fov * 0.5).tan();
            [1.0 / (t * self.aspect()), 1.0 / t, 0.0, 0.0]
        });
        // Clip x = xs * vx + dx * vz with w = -vz (the view depth d), so
        // NDC x = xs * vx / d - dx: at depth 1, vx = (ndc + dx) / xs.
        let (vx, vy) = ((ndc[0] + dx) / xs, (ndc[1] + dy) / ys);
        let f = normalize(self.forward).unwrap_or([1.0, 0.0, 0.0]);
        let r = normalize(cross(f, self.up)).unwrap_or([0.0, -1.0, 0.0]);
        let u = cross(r, f);
        let d = [
            f[0] + r[0] * vx + u[0] * vy,
            f[1] + r[1] * vx + u[1] * vy,
            f[2] + r[2] * vx + u[2] * vy,
        ];
        (self.position, normalize(d).unwrap_or(f))
    }

    /// The view depth of a world point (distance along `forward`).
    pub fn depth_of(&self, p: [f32; 3]) -> f32 {
        let f = normalize(self.forward).unwrap_or([1.0, 0.0, 0.0]);
        dot(sub(p, self.position), f)
    }

    /// The camera turned on the spot by a head-look offset
    /// (docs/extensions/game/vr-head-look.md): `yaw` about the world's +z,
    /// from +x towards +y, then `pitch` about the turned camera's right,
    /// up positive, both radians. The position, lens and viewport are the
    /// same camera's: the offset moves only where the camera looks, so
    /// nothing that reads the game's own camera record — the player's
    /// aim, the sim, the netcode — sees any of it. A zero, non-finite or
    /// unusable turn returns `self` unchanged: with no head, the drawn
    /// camera is the game's own, bit for bit.
    pub fn turned(&self, yaw: f32, pitch: f32) -> RenderCamera {
        if yaw == 0.0 && pitch == 0.0 || !(yaw.is_finite() && pitch.is_finite()) {
            return *self;
        }
        let Some(f) = normalize(self.forward) else { return *self };
        let Some(u) = normalize(self.up) else { return *self };
        if normalize(cross(f, u)).is_none() {
            return *self;
        }
        // Yaw about +z keeps z and turns the horizontal plane.
        let (s, c) = (yaw.sin(), yaw.cos());
        let about_z =
            |v: [f32; 3]| [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]];
        let (f, u) = (about_z(f), about_z(u));
        // Pitch about the turned camera's right (`view`'s right: cross of
        // forward and up), Rodrigues for both axes.
        let Some(r) = normalize(cross(f, u)) else { return *self };
        let (s, c) = (pitch.sin(), pitch.cos());
        let about_right = |v: [f32; 3]| {
            let rxc = cross(r, v);
            let k = dot(r, v) * (1.0 - c);
            [
                c * v[0] + s * rxc[0] + k * r[0],
                c * v[1] + s * rxc[1] + k * r[1],
                c * v[2] + s * rxc[2] + k * r[2],
            ]
        };
        RenderCamera { forward: about_right(f), up: about_right(u), ..*self }
    }
}

/// The depth the game's W-buffer stores for view depth `w`: `floor(w ·
/// zs / far) / zs`, clamped to 0..1, `zs` the depth format's full scale
/// (docs/rewrites/engine/occlusion-culling.md, "The W scale"; the translated
/// pixel programs' `xps_w_depth`).
pub fn w_depth(w: f32, far: f32, zs: f32) -> f32 {
    ((w * (zs / far)).floor() / zs).clamp(0.0, 1.0)
}

/// D24's full scale.
pub const D24_SCALE: f32 = 16_777_215.0;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A camera at (1, 2, 3) looking down +x, z up, 640x480, 70 degrees.
    pub fn camera() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 70f32.to_radians(),
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        }
    }

    #[test]
    fn bad_cameras_are_not_usable() {
        assert!(camera().is_usable());
        assert!((camera().aspect() - 4.0 / 3.0).abs() < 1e-6);
        assert!(!RenderCamera { far: 0.01, ..camera() }.is_usable(), "far below near");
        assert!(!RenderCamera { forward: [f32::NAN, 0.0, 0.0], ..camera() }.is_usable(), "NaN forward");
        assert!(!RenderCamera { up: [1.0, 0.0, 0.0], ..camera() }.is_usable(), "up along forward");
        assert!(!RenderCamera { viewport: [0, 0, 0, 640], ..camera() }.is_usable(), "empty viewport");
    }

    #[test]
    fn the_projection_puts_forward_at_the_centre_with_w_the_view_depth() {
        let c = camera();
        let vp = c.view_projection();
        // 10 units ahead: the centre of the screen, w = 10.
        let p = transform(&vp, [11.0, 2.0, 3.0, 1.0]);
        assert!((p[3] - 10.0).abs() < 1e-5, "{p:?}");
        assert!(p[0].abs() < 1e-5 && p[1].abs() < 1e-5);
        assert!(p[2] > 0.0 && p[2] < p[3]);
        assert!((c.depth_of([11.0, 2.0, 3.0]) - 10.0).abs() < 1e-6);
        // Up is +y on screen, the camera's left (+y in the world) is -x.
        let up = transform(&vp, [11.0, 2.0, 4.0, 1.0]);
        let left = transform(&vp, [11.0, 3.0, 3.0, 1.0]);
        assert!(up[1] > 0.0 && left[0] < 0.0);
        // The top edge of the frustum: tan(35 degrees) · 10 up is y = w.
        let edge = transform(&vp, [11.0, 2.0, 3.0 + 10.0 * 35f32.to_radians().tan(), 1.0]);
        assert!((edge[1] / edge[3] - 1.0).abs() < 1e-5);
        // The side edge is the aspect wider.
        let side = 10.0 * 35f32.to_radians().tan() * 4.0 / 3.0;
        let edge = transform(&vp, [11.0, 2.0 - side, 3.0, 1.0]);
        assert!((edge[0] / edge[3] - 1.0).abs() < 1e-5);
        // Near and far map to 0 and 1.
        let near = transform(&vp, [1.0625, 2.0, 3.0, 1.0]);
        let far = transform(&vp, [1025.0, 2.0, 3.0, 1.0]);
        assert!((near[2] / near[3]).abs() < 1e-4);
        assert!((far[2] / far[3] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_ray_through_the_centre_is_forward_and_through_a_corner_is_the_frustum_edge() {
        let c = camera();
        let (o, d) = c.ray([0.0, 0.0]);
        assert_eq!(o, c.position);
        assert!((d[0] - 1.0).abs() < 1e-6 && d[1].abs() < 1e-6 && d[2].abs() < 1e-6, "{d:?}");
        // Top edge: 35 degrees up from forward (z is up).
        let (_, up) = c.ray([0.0, 1.0]);
        assert!((up[2].atan2(up[0]) - 35f32.to_radians()).abs() < 1e-5, "{up:?}");
        // The left edge (+y in the world) is the aspect wider than the top.
        let (_, left) = c.ray([-1.0, 0.0]);
        let half_w = (35f32.to_radians().tan() * 4.0 / 3.0).atan();
        assert!((left[1].atan2(left[0]) - half_w).abs() < 1e-5, "{left:?}");
        // Unit length.
        let (_, corner) = c.ray([0.7, -0.4]);
        assert!((dot(corner, corner) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_ray_is_the_inverse_of_the_projection_off_centre_terms_included() {
        for projection_xy in [None, Some([0.8, 1.2, -0.12, 0.25])] {
            let c = RenderCamera { projection_xy, ..camera() };
            let vp = c.view_projection();
            for ndc in [[0.0, 0.0], [0.5, -0.25], [-0.9, 0.8], [1.0, 1.0]] {
                let (o, d) = c.ray(ndc);
                let p = [o[0] + d[0] * 25.0, o[1] + d[1] * 25.0, o[2] + d[2] * 25.0, 1.0];
                let clip = transform(&vp, p);
                assert!((clip[0] / clip[3] - ndc[0]).abs() < 1e-4, "{projection_xy:?} {ndc:?} {clip:?}");
                assert!((clip[1] / clip[3] - ndc[1]).abs() < 1e-4, "{projection_xy:?} {ndc:?} {clip:?}");
            }
        }
    }

    #[test]
    fn a_zero_or_nonsense_turn_is_the_camera_itself() {
        assert_eq!(camera().turned(0.0, 0.0), camera());
        assert_eq!(camera().turned(f32::NAN, 0.1), camera());
        assert_eq!(camera().turned(0.1, f32::INFINITY), camera());
        let degenerate = RenderCamera { up: [1.0, 0.0, 0.0], ..camera() };
        assert_eq!(degenerate.turned(0.1, 0.0), degenerate, "up along forward");
    }

    #[test]
    fn yaw_turns_the_horizontal_plane_about_z() {
        let turned = camera().turned(90f32.to_radians(), 0.0);
        assert!((turned.forward[0] - 0.0).abs() < 1e-6, "{turned:?}");
        assert!((turned.forward[1] - 1.0).abs() < 1e-6, "{turned:?}");
        assert!(turned.forward[2].abs() < 1e-6, "{turned:?}");
        assert!(
            (turned.up[0].abs() < 1e-6 && turned.up[1].abs() < 1e-6)
                && (turned.up[2] - 1.0).abs() < 1e-6,
            "{turned:?}"
        );
        // The lens, the viewport and the eye are the same camera's: only
        // the axes moved.
        assert_eq!(turned.position, camera().position);
        assert_eq!(turned.fov, camera().fov);
        assert_eq!(turned.projection_xy, camera().projection_xy);
        assert_eq!(turned.viewport, camera().viewport);
        assert!(turned.is_usable());
    }

    #[test]
    fn pitch_lifts_the_forward_about_the_right_and_keeps_a_basis() {
        let turned = camera().turned(0.0, 90f32.to_radians());
        // Looking along +x with z up: pitch up points the camera at the
        // sky and rolls up onto the old backwards.
        assert!((turned.forward[2] - 1.0).abs() < 1e-6, "{turned:?}");
        assert!(turned.forward[0].abs() < 1e-6 && turned.forward[1].abs() < 1e-6, "{turned:?}");
        assert!(turned.is_usable(), "{turned:?}");
        // Both at once keeps the axes a basis: forward and up stay at right
        // angles wherever the turn lands.
        let both = camera().turned(0.7, -0.4);
        assert!(both.is_usable(), "{both:?}");
        let f = normalize(both.forward).unwrap();
        let u = normalize(both.up).unwrap();
        assert!(dot(f, u).abs() < 1e-5, "not orthogonal: {both:?}");
        // A lone turn is readable back off the axes: yaw as the forward's
        // heading, pitch as its elevation.
        let yawed = camera().turned(0.7, 0.0);
        let f = normalize(yawed.forward).unwrap();
        assert!((f[1].atan2(f[0]) - 0.7).abs() < 1e-5, "{yawed:?}");
        let pitched = camera().turned(0.0, -0.4);
        let f = normalize(pitched.forward).unwrap();
        assert!((f[2].asin() + 0.4).abs() < 1e-5, "{pitched:?}");
    }

    #[test]
    fn w_depth_floors_to_the_format_step() {
        let step = 1024.0 / D24_SCALE;
        assert_eq!(w_depth(0.0, 1024.0, D24_SCALE), 0.0);
        assert_eq!(w_depth(1024.0, 1024.0, D24_SCALE), 1.0);
        assert_eq!(w_depth(5000.0, 1024.0, D24_SCALE), 1.0);
        let d = w_depth(10.0 + step * 0.5, 1024.0, D24_SCALE);
        assert_eq!(d, w_depth(10.0, 1024.0, D24_SCALE).max(d));
        assert!(((d * D24_SCALE).fract()).abs() < 1e-3);
    }
}
