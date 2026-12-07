//! Out of the Spartan's head (docs/apps/studio/game-view.md, "Cameras"):
//! when the World stops showing the player's first-person view (Stop, the
//! Edit view, Free or Editor picked while playing), the editor camera
//! starts at the Spartan's eye with the player's lens and flies back and up
//! to a spot behind and above him, looking at him, blending the lens to the
//! editor's, over [`SECONDS`]. Any camera input ends the flight where it is.
//!
//! ```text
//!  eye (player lens) ──ease, 0.6 s──> 3 m back, 1.5 m up, looking at him (editor lens)
//! ```
//!
//! [`fly`] is the whole curve; [`third_person`] finds the spot clear of the
//! level; [`Flight`] steps it once a frame (`ViewportView::camera_input`).

use scenario_edit::geometry::{Camera, Ray, Vec3, add, dot, normalize, scale, sub};

use super::camera::Pose;

/// How long the flight takes.
pub const SECONDS: f32 = 0.6;
/// World units a metre (a unit is ten feet).
const METRE: f32 = 1.0 / 3.048;
/// How far behind and above the eye the flight ends.
pub const BACK: f32 = 3.0 * METRE;
pub const UP: f32 = 1.5 * METRE;
/// How far short of a wall the spot stays.
const CLEAR: f32 = 0.1;

/// The pose `t` (0..1) of the way from `from` (the Spartan's eye) to `to`
/// (the third-person spot), eased: the eye along the straight line, the
/// heading the short way round, the pitch and the lens straight.
pub fn fly(from: Pose, to: Pose, t: f32) -> Pose {
    let e = crate::camera::ease(t);
    if e >= 1.0 {
        return to;
    }
    let lerp = |a: f32, b: f32| a + (b - a) * e;
    Pose {
        eye: add(from.eye, scale(sub(to.eye, from.eye), e)),
        yaw: lerp(from.yaw, crate::camera::near_angle(from.yaw, to.yaw)),
        pitch: lerp(from.pitch, to.pitch),
        fov: lerp(from.fov, to.fov),
    }
}

/// The spot behind and above `head` (the Spartan's eye, heading `yaw`),
/// looking at him with the editor's lens `fov`: [`BACK`] behind and [`UP`]
/// above, brought in short of the first surface `hit` finds between.
pub fn third_person(head: Vec3, yaw: f32, fov: f32, hit: impl Fn(&Ray) -> Option<Vec3>) -> Pose {
    let (sy, cy) = yaw.sin_cos();
    let want = [-cy * BACK, -sy * BACK, UP];
    let reach = dot(want, want).sqrt();
    let dir = normalize(want);
    let along = hit(&Ray { origin: head, dir })
        .map(|p| dot(sub(p, head), dir))
        .filter(|d| *d < reach + CLEAR)
        .map_or(reach, |d| (d - CLEAR).max(CLEAR));
    let eye = add(head, scale(dir, along));
    let look = normalize(sub(head, eye));
    Pose {
        eye,
        yaw: look[1].atan2(look[0]),
        pitch: look[2].clamp(-1.0, 1.0).asin(),
        fov,
    }
}

/// The editor camera at `pose`, its focus `distance` ahead.
pub fn camera_at(pose: &Pose, distance: f32) -> Camera {
    let forward = [pose.yaw.cos() * pose.pitch.cos(), pose.yaw.sin() * pose.pitch.cos(), pose.pitch.sin()];
    Camera {
        target: add(pose.eye, scale(forward, distance)),
        // The orbit camera's yaw and pitch name the other way.
        yaw: pose.yaw + std::f32::consts::PI,
        pitch: -pose.pitch,
        distance,
        fov_y: crate::camera::vertical_of(pose.fov),
        exact: None,
        ortho: None,
    }
}

/// A flight in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub from: Pose,
    pub to: Pose,
    /// 0 at the eye, 1 at the spot.
    pub t: f32,
}

impl Flight {
    pub fn new(from: Pose, to: Pose) -> Self {
        Self { from, to, t: 0.0 }
    }

    /// The camera now: its focus is the Spartan's head, where the flight
    /// ends looking.
    pub fn camera(&self) -> Camera {
        let pose = fly(self.from, self.to, self.t);
        let d = sub(self.from.eye, pose.eye);
        camera_at(&pose, dot(d, d).sqrt().max(1.0))
    }

    /// `dt` seconds on. Whether it has arrived.
    pub fn step(&mut self, dt: f32) -> bool {
        self.t = (self.t + dt.max(0.0) / SECONDS).min(1.0);
        self.t >= 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eye() -> Pose {
        Pose { eye: [10.0, -4.0, 2.0], yaw: 0.5, pitch: -0.1, fov: 78.0 }
    }

    /// At 0 the Spartan's eye and lens, at 1 the third-person spot and the
    /// editor's 70; between, the eye only goes away from the head and the
    /// lens only goes one way.
    #[test]
    fn the_flight_starts_in_his_eye_and_ends_behind_him() {
        let from = eye();
        let to = third_person(from.eye, from.yaw, 70.0, |_| None);
        assert_eq!(fly(from, to, 0.0), from);
        let end = fly(from, to, 1.0);
        assert_eq!(end, to);
        assert_eq!(end.fov, 70.0);
        let back = sub(to.eye, from.eye);
        assert!((back[2] - UP).abs() < 1e-5);
        assert!((back[0].hypot(back[1]) - BACK).abs() < 1e-5);
        assert!(dot([from.yaw.cos(), from.yaw.sin(), 0.0], back) < 0.0, "behind him");
        // It looks at him.
        let look = [to.yaw.cos() * to.pitch.cos(), to.yaw.sin() * to.pitch.cos(), to.pitch.sin()];
        assert!(dot(look, normalize(sub(from.eye, to.eye))) > 0.9999);
        let (mut far, mut fov) = (0.0f32, from.fov);
        for i in 1..=60 {
            let p = fly(from, to, i as f32 / 60.0);
            let d = sub(p.eye, from.eye);
            let gone = dot(d, d).sqrt();
            assert!(gone >= far - 1e-6, "monotone away at {i}");
            assert!(p.fov <= fov + 1e-6, "the lens one way at {i}");
            (far, fov) = (gone, p.fov);
        }
    }

    /// A wall behind him brings the spot in short of it.
    #[test]
    fn a_wall_behind_brings_the_spot_in() {
        let from = eye();
        let wall = |r: &Ray| Some(add(r.origin, scale(r.dir, 0.4)));
        let to = third_person(from.eye, from.yaw, 70.0, wall);
        let d = sub(to.eye, from.eye);
        assert!((dot(d, d).sqrt() - (0.4 - CLEAR)).abs() < 1e-5);
    }

    /// The camera the flight puts on the World is the pose's eye and lens.
    #[test]
    fn the_flights_camera_is_its_pose() {
        let f = Flight::new(eye(), third_person(eye().eye, eye().yaw, 70.0, |_| None));
        let cam = f.camera();
        let e = cam.eye();
        assert!(e.iter().zip(eye().eye).all(|(a, b)| (a - b).abs() < 1e-4), "{e:?}");
        assert!((crate::camera::lens_of(cam.fov_y) - 78.0).abs() < 1e-3);
        let mut f = f;
        assert!(!f.step(0.3));
        assert!(f.step(0.3));
    }
}
