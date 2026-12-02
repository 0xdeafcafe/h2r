//! Immersive eye cameras (docs/extensions/game/vr-head-look.md,
//! "Immersive cameras"): with a headset pose latched, each eye is the
//! retail aim camera times the tracked eye, drawn through the headset's
//! own off-centre lens on a target of the headset's own size.
//!
//! - **The pose.** [`ImmersivePose`] is the headset's head and both eyes
//!   in LOCAL space, origin recentred, OpenXR axes (+Y up, -Z forward),
//!   metres. [`set_pose`] stores the newest; [`latch`] copies it once per
//!   present, so both eyes and the frame's visibility see one pose.
//! - **The eye.** [`eye_camera`]: the base camera's right/up/back axes
//!   take the XR x/y/z, the position is the base's plus the tracked
//!   position over [`WORLD_UNIT_M`], and the orientation is the tracked
//!   quaternion's axes in that basis, so roll and lean are kept. The lens
//!   is [`lens`]: `projection_xy` from the four field-of-view tangents,
//!   the retail near and far and W-depth untouched.
//! - **The base.** The retail aim camera, except while the director is a
//!   vehicle chase camera ([`set_chase`]): the eyes then stand at a
//!   world-anchored viewpoint ([`Anchor`]) that follows lazily and never
//!   takes the chase camera's yaw swings.
//! - **The size.** [`eye_scale`] makes the eye targets the headset's
//!   per-eye extent ([`set_eye_extent`], 1920x1920), not the window's.
//! - **The gather.** [`cover`] is one camera whose frustum holds both
//!   eyes' frusta, for the portal flood.

use std::sync::Mutex;
use std::time::Instant;

use frame_scene::RenderCamera;
use gfx::renderer::RenderScale;

/// Metres in a world unit (10 ft).
pub const WORLD_UNIT_M: f32 = 3.048;

/// The default per-eye extent in pixels.
pub const DEFAULT_EXTENT: (u32, u32) = (1920, 1920);

/// One tracked pose: an OpenXR quaternion `[x, y, z, w]` and metres.
pub type Placed = ([f32; 4], [f32; 3]);

/// One eye: orientation, position in metres, and the field of view as
/// the four OpenXR angles in radians `[left, right, up, down]` (left and
/// down are negative for a symmetric view).
pub type EyePose = ([f32; 4], [f32; 3], [f32; 4]);

/// A headset pose (the input lane's `ImmersivePose`), LOCAL space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImmersivePose {
    pub epoch: u32,
    pub id: u64,
    pub time: i64,
    pub head: Placed,
    pub eyes: [EyePose; 2],
}

struct State {
    pose: Option<ImmersivePose>,
    chase: bool,
    extent: (u32, u32),
    anchor: Option<Anchor>,
    last: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State { pose: None, chase: false, extent: DEFAULT_EXTENT, anchor: None, last: None });

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stores the newest pose; `None` ends the immersive draw.
pub fn set_pose(pose: Option<ImmersivePose>) {
    let mut s = lock();
    s.pose = pose;
    if pose.is_none() {
        s.anchor = None;
        s.last = None;
    }
}

/// The pose to draw this present with: copied once, so both eyes agree.
pub fn latch() -> Option<ImmersivePose> {
    lock().pose
}

/// Whether a pose is held.
pub fn present() -> bool {
    lock().pose.is_some()
}

/// The headset's per-eye extent (zero is ignored).
pub fn set_eye_extent(width: u32, height: u32) {
    if width > 0 && height > 0 {
        lock().extent = (width, height);
    }
}

/// The per-eye extent.
pub fn eye_extent() -> (u32, u32) {
    lock().extent
}

/// The scale that makes a 640x480 guest canvas the eye extent.
pub fn eye_scale() -> RenderScale {
    let (w, h) = eye_extent();
    RenderScale::between((640, 480), (w, h)).unwrap_or(RenderScale::ONE)
}

/// Records whether the player's view is a vehicle chase camera
/// (`render_bridge::scene_step::game_record`).
pub fn set_chase(chase: bool) {
    lock().chase = chase;
}

/// Whether the last view was a chase camera.
pub fn chase() -> bool {
    lock().chase
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(v, v).sqrt();
    (l.is_finite() && l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}
fn axpy(a: f32, x: [f32; 3], y: [f32; 3]) -> [f32; 3] {
    [y[0] + a * x[0], y[1] + a * x[1], y[2] + a * x[2]]
}

/// `v` rotated by the quaternion `[x, y, z, w]` (normalised first).
fn rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let q = if n > 1e-6 { [q[0] / n, q[1] / n, q[2] / n, q[3] / n] } else { [0.0, 0.0, 0.0, 1.0] };
    let u = [q[0], q[1], q[2]];
    let t = cross(u, v).map(|x| 2.0 * x);
    let c = cross(u, t);
    [v[0] + q[3] * t[0] + c[0], v[1] + q[3] * t[1] + c[1], v[2] + q[3] * t[2] + c[2]]
}

/// The lens of four OpenXR angles `[left, right, up, down]`:
/// `projection_xy = [2/(r-l), 2/(u-d), (r+l)/(r-l), (u+d)/(u-d)]` over
/// the tangents. `None` for a degenerate or non-finite field.
pub fn lens(fov: [f32; 4]) -> Option<[f32; 4]> {
    let [l, r, u, d] = fov.map(f32::tan);
    let ok = [l, r, u, d].iter().all(|t| t.is_finite()) && r > l && u > d;
    ok.then(|| [2.0 / (r - l), 2.0 / (u - d), (r + l) / (r - l), (u + d) / (u - d)])
}

/// The camera's axes `(right, up, forward)`, orthonormal, as `view` reads
/// them (right is forward x up).
fn basis(camera: &RenderCamera) -> Option<([f32; 3], [f32; 3], [f32; 3])> {
    let f = norm(camera.forward)?;
    let r = norm(cross(f, norm(camera.up)?))?;
    Some((r, cross(r, f), f))
}

/// The eye of `base` (the retail aim camera, or the anchor's) at the
/// tracked `eye`: XR x, y, -z are the base's right, up, forward; the
/// position is the base's plus the metres over [`WORLD_UNIT_M`]; the
/// lens is [`lens`], the retail near, far and guest viewport kept. A base
/// or field that does not read keeps `base`.
pub fn eye_camera(base: &RenderCamera, eye: EyePose) -> RenderCamera {
    let (Some((r, u, f)), Some(xy)) = (basis(base), lens(eye.2)) else { return *base };
    let map = |v: [f32; 3]| axpy(-v[2], f, axpy(v[1], u, [r[0] * v[0], r[1] * v[0], r[2] * v[0]]));
    let (q, p, fov) = (eye.0, eye.1, eye.2);
    RenderCamera {
        position: axpy(1.0 / WORLD_UNIT_M, map(p), base.position),
        forward: map(rotate(q, [0.0, 0.0, -1.0])),
        up: map(rotate(q, [0.0, 1.0, 0.0])),
        fov: fov[2] - fov[3],
        projection_xy: Some(xy),
        ..*base
    }
}

/// Both eyes of `pose` on `base`.
pub fn eyes(base: &RenderCamera, pose: &ImmersivePose) -> [RenderCamera; 2] {
    pose.eyes.map(|e| eye_camera(base, e))
}

/// One camera whose frustum holds both eyes' frusta: looking along the
/// eyes' mean forward, symmetric, with the tangents that bound every
/// corner ray of both eyes, set back until both origins sit inside. The
/// gather's flood and cull read it in place of the single camera.
pub fn cover(eyes: &[RenderCamera; 2]) -> RenderCamera {
    let (Some(b0), Some(b1)) = (basis(&eyes[0]), basis(&eyes[1])) else { return eyes[0] };
    let sum = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let (Some(f), Some(up)) = (norm(sum(b0.2, b1.2)), norm(sum(b0.1, b1.1))) else { return eyes[0] };
    let Some(r) = norm(cross(f, up)) else { return eyes[0] };
    let u = cross(r, f);
    let mid = [0, 1, 2].map(|i| 0.5 * (eyes[0].position[i] + eyes[1].position[i]));
    let (mut tx, mut ty) = (1e-3f32, 1e-3f32);
    for e in eyes {
        let Some((er, eu, ef)) = basis(e) else { return eyes[0] };
        let [xs, ys, dx, dy] = e.projection_xy.unwrap_or([1.0, 1.0, 0.0, 0.0]);
        // Edge rays at the clip corners: view x = (ndc + dx) / xs per unit depth.
        for (nx, ny) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let (vx, vy) = ((nx + dx) / xs, (ny + dy) / ys);
            let d = axpy(vy, eu, axpy(vx, er, ef));
            let dz = dot(d, f);
            if dz <= 1e-4 {
                return eyes[0];
            }
            tx = tx.max((dot(d, r) / dz).abs());
            ty = ty.max((dot(d, u) / dz).abs());
        }
    }
    let mut back = 0.0f32;
    for e in eyes {
        let o = [0, 1, 2].map(|i| e.position[i] - mid[i]);
        back = back.max((dot(o, r).abs() / tx).max(dot(o, u).abs() / ty) - dot(o, f));
    }
    RenderCamera {
        position: axpy(-back, f, mid),
        forward: f,
        up: u,
        fov: 2.0 * ty.atan(),
        projection_xy: Some([1.0 / tx, 1.0 / ty, 0.0, 0.0]),
        ..eyes[0]
    }
}

/// How fast the anchor catches the chase camera's position: the time
/// constant in seconds.
pub const ANCHOR_POSITION_TAU: f32 = 0.8;
/// How fast the anchor's heading follows the chase camera's: the time
/// constant in seconds.
pub const ANCHOR_YAW_TAU: f32 = 4.0;
/// The most the anchor's heading may turn, radians per second, so a swing
/// of the camera behind a turning vehicle does not reach it.
pub const ANCHOR_YAW_RATE: f32 = 0.1;

/// The world-anchored viewpoint the eyes stand at while the retail camera
/// is a vehicle chase camera: a position that eases toward the chase
/// camera's and a heading that all but ignores its swings, upright
/// (+z up), so the head is the only rotation, as when watching a remote
/// control car.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub position: [f32; 3],
    /// Heading about +z from +x towards +y, radians.
    pub yaw: f32,
}

impl Anchor {
    /// An anchor at `chase`'s position and heading (the cut on entering
    /// the chase camera).
    pub fn at(chase: &RenderCamera) -> Self {
        let f = chase.forward;
        Self { position: chase.position, yaw: f[1].atan2(f[0]) }
    }

    /// Follows `chase` over `dt` seconds.
    pub fn follow(&mut self, chase: &RenderCamera, dt: f32) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let k = 1.0 - (-dt / ANCHOR_POSITION_TAU).exp();
        for i in 0..3 {
            self.position[i] += (chase.position[i] - self.position[i]) * k;
        }
        let target = chase.forward[1].atan2(chase.forward[0]);
        let tau = std::f32::consts::TAU;
        let mut diff = (target - self.yaw).rem_euclid(tau);
        if diff > tau / 2.0 {
            diff -= tau;
        }
        let cap = ANCHOR_YAW_RATE * dt;
        self.yaw += (diff * (1.0 - (-dt / ANCHOR_YAW_TAU).exp())).clamp(-cap, cap);
    }

    /// The upright, level camera at the anchor, with `chase`'s lens.
    pub fn camera(&self, chase: &RenderCamera) -> RenderCamera {
        RenderCamera {
            position: self.position,
            forward: [self.yaw.cos(), self.yaw.sin(), 0.0],
            up: [0.0, 0.0, 1.0],
            ..*chase
        }
    }
}

/// The base camera for this present: `retail`, or while the director is a
/// chase camera the anchor's, advanced to now. Call once per draw.
pub fn base_camera(retail: &RenderCamera) -> RenderCamera {
    let mut s = lock();
    let now = Instant::now();
    let dt = s.last.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(0.1));
    if !s.chase {
        s.anchor = None;
        return *retail;
    }
    let anchor = s.anchor.get_or_insert_with(|| Anchor::at(retail));
    anchor.follow(retail, dt);
    anchor.camera(retail)
}

/// [`base_camera`] without advancing the anchor: the gather's read.
pub fn peek_base(retail: &RenderCamera) -> RenderCamera {
    let s = lock();
    match s.anchor.filter(|_| s.chase) {
        Some(anchor) => anchor.camera(retail),
        None => *retail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retail() -> RenderCamera {
        RenderCamera {
            position: [1.0, 2.0, 3.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: Some([0.8, 1.2, 0.0, 0.0]),
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1000.0,
        }
    }

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    // Asymmetric: left 40, right 50, up 45, down 35 degrees.
    fn fov() -> [f32; 4] {
        [-40f32, 50.0, 45.0, -35.0].map(f32::to_radians)
    }

    fn pose() -> ImmersivePose {
        ImmersivePose {
            epoch: 0,
            id: 1,
            time: 0,
            head: (ID, [0.0; 3]),
            eyes: [(ID, [-0.032, 0.0, 0.0], fov()), (ID, [0.032, 0.0, 0.0], fov())],
        }
    }

    fn project(cam: &RenderCamera, p: [f32; 3]) -> [f32; 2] {
        let vp = cam.view_projection();
        let h = [p[0], p[1], p[2], 1.0];
        let c = |row: usize| (0..4).map(|k| vp[k][row] * h[k]).sum::<f32>();
        [c(0) / c(3), c(1) / c(3)]
    }

    #[test]
    fn the_four_asymmetric_edge_rays_map_to_the_clip_edges() {
        let cam = eye_camera(&retail(), (ID, [0.0; 3], fov()));
        let [l, r, u, d] = fov().map(f32::tan);
        // Looking along +x with z up: right is -y, up is +z.
        let at = |x: f32, y: f32| axpy(1.0, [1.0, -x, y], cam.position);
        assert!((project(&cam, at(r, 0.0))[0] - 1.0).abs() < 1e-4);
        assert!((project(&cam, at(l, 0.0))[0] + 1.0).abs() < 1e-4);
        assert!((project(&cam, at(0.0, u))[1] - 1.0).abs() < 1e-4);
        assert!((project(&cam, at(0.0, d))[1] + 1.0).abs() < 1e-4);
        assert_eq!((cam.near, cam.far, cam.viewport), (0.0625, 1000.0, [0, 0, 480, 640]));
    }

    #[test]
    fn the_eyes_stand_the_tracked_separation_apart() {
        let [l, r] = eyes(&retail(), &pose());
        // Right is -y: the right eye is 64 mm toward -y.
        assert!(((l.position[1] - r.position[1]) * WORLD_UNIT_M - 0.064).abs() < 1e-5);
        assert_eq!(l.forward, r.forward);
    }

    #[test]
    fn roll_turns_the_up_and_keeps_the_forward() {
        // 90 degrees about the eye's forward axis.
        let h = std::f32::consts::FRAC_1_SQRT_2;
        let cam = eye_camera(&retail(), ([0.0, 0.0, h, h], [0.0; 3], fov()));
        assert!((cam.forward[0] - 1.0).abs() < 1e-5);
        // The up leaves +z and lies along the retail right axis.
        assert!(cam.up[2].abs() < 1e-5);
        assert!((cam.up[1].abs() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn lean_moves_the_eye_in_the_aim_basis() {
        // 0.3048 m right, 0.6096 m up, 0.3048 m forward: 0.1, 0.2, 0.1 units.
        let cam = eye_camera(&retail(), (ID, [0.3048, 0.6096, -0.3048], fov()));
        assert!((cam.position[0] - 1.1).abs() < 1e-5);
        assert!((cam.position[1] - 1.9).abs() < 1e-5);
        assert!((cam.position[2] - 3.2).abs() < 1e-5);
    }

    #[test]
    fn the_cover_holds_both_eyes_and_their_frusta() {
        let pair = eyes(&retail(), &pose());
        let c = cover(&pair);
        let inside = |p: [f32; 3]| {
            let vp = c.view_projection();
            let h = [p[0], p[1], p[2], 1.0];
            let k = |row: usize| (0..4).map(|i| vp[i][row] * h[i]).sum::<f32>();
            let w = k(3);
            w > 0.0 && (k(0) / w).abs() <= 1.0001 && (k(1) / w).abs() <= 1.0001
        };
        for e in &pair {
            assert!(inside(e.position), "origin");
            for (nx, ny) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let (o, d) = e.ray([nx, ny]);
                for t in [0.0, 1.0, 50.0] {
                    assert!(inside(axpy(t, d, o)), "ray {nx},{ny} at {t}");
                }
            }
        }
    }

    fn chase_at(yaw: f32) -> RenderCamera {
        RenderCamera { forward: [yaw.cos(), yaw.sin(), 0.0], ..retail() }
    }

    #[test]
    fn the_anchor_does_not_turn_with_chase_camera_swings() {
        let mut a = Anchor::at(&chase_at(0.0));
        // The chase camera swings 90 degrees and back in a second.
        for i in 0..60 {
            let t = i as f32 / 60.0;
            a.follow(&chase_at(std::f32::consts::FRAC_PI_2 * (std::f32::consts::PI * t).sin()), 1.0 / 60.0);
        }
        assert!(a.yaw.abs() < 0.1, "{}", a.yaw);
        // Held for long enough, the heading does come round.
        for _ in 0..60 * 60 {
            a.follow(&chase_at(1.0), 1.0 / 60.0);
        }
        assert!((a.yaw - 1.0).abs() < 0.05, "{}", a.yaw);
        // Upright and level whatever the chase camera's pitch.
        let cam = a.camera(&RenderCamera { forward: [0.0, 0.6, 0.8], ..retail() });
        assert_eq!((cam.up, cam.forward[2]), ([0.0, 0.0, 1.0], 0.0));
    }

    #[test]
    fn the_anchor_follows_the_position_lazily() {
        let mut a = Anchor::at(&retail());
        let moved = RenderCamera { position: [11.0, 2.0, 3.0], ..retail() };
        a.follow(&moved, 0.1);
        assert!(a.position[0] > 1.0 && a.position[0] < 4.0, "{:?}", a.position);
        for _ in 0..600 {
            a.follow(&moved, 0.1);
        }
        assert!((a.position[0] - 11.0).abs() < 0.01);
    }

    #[test]
    fn the_eye_extent_is_its_own_size() {
        set_eye_extent(0, 5);
        assert_eq!(eye_extent(), DEFAULT_EXTENT);
        assert_eq!(eye_scale(), RenderScale::between((640, 480), (1920, 1920)).unwrap());
    }
}
