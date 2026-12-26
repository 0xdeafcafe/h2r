//! Out of the Spartan's head (docs/apps/studio/game-view.md, "Cameras"):
//! when the World stops showing the player's first-person view (Stop, the
//! Draft, Free or Editor picked while playing), the editor camera
//! starts at the Spartan's eye with the player's lens and flies back and up
//! to a spot behind and above him, looking at him, blending the lens to the
//! editor's, over [`SECONDS`]. Any camera input ends the flight, never nearer
//! him than [`OUT`]: he stays in the game's world with his gun, and a camera in
//! his head has it across the whole picture.
//!
//! ```text
//!  eye (player lens) ──ease, 0.6 s──> 3 m back, 1.5 m up, looking at him (editor lens)
//! ```
//!
//! [`fly`] is the whole curve; [`third_person`] finds the spot clear of the
//! level; [`Flight`] is stepped once an update (`Play::drive_fly_out`), so it
//! lands with no window too (`h2studio --serve`).

use std::time::Instant;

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
/// How far from his eye the camera is out of him and the gun he holds.
pub const OUT: f32 = 1.1 * METRE;

/// The pose `t` (0..1) of the way from `from` (the Spartan's eye) to `to`
/// (the third-person spot), eased: the eye along the straight line, the
/// heading the short way round, the pitch and the lens straight.
pub fn fly(from: Pose, to: Pose, t: f32) -> Pose {
    between(from, to, crate::camera::ease(t))
}

/// The pose `e` (0..1) of the straight way, with no easing.
fn between(from: Pose, to: Pose, e: f32) -> Pose {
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
/// above, brought in short of the first surface `hit` finds between. With a
/// wall at his back it is beside him or before him instead: the first side
/// with [`OUT`] of room, else the one with the most.
pub fn third_person(head: Vec3, yaw: f32, fov: f32, hit: impl Fn(&Ray) -> Option<Vec3>) -> Pose {
    use std::f32::consts::{FRAC_PI_2, PI};
    let room = |turn: f32| {
        let (sy, cy) = (yaw + turn).sin_cos();
        let want = [-cy * BACK, -sy * BACK, UP];
        let reach = dot(want, want).sqrt();
        let dir = normalize(want);
        let along = hit(&Ray { origin: head, dir })
            .map(|p| dot(sub(p, head), dir))
            .filter(|d| *d < reach + CLEAR)
            .map_or(reach, |d| (d - CLEAR).max(CLEAR));
        (dir, along)
    };
    let mut best = room(0.0);
    for turn in [FRAC_PI_2, -FRAC_PI_2, PI] {
        if best.1 >= OUT {
            break;
        }
        let next = room(turn);
        if next.1 > best.1 {
            best = next;
        }
    }
    let eye = add(head, scale(best.0, best.1));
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
    /// When it was last stepped.
    at: Instant,
}

impl Flight {
    pub fn new(from: Pose, to: Pose, now: Instant) -> Self {
        Self { from, to, t: 0.0, at: now }
    }

    /// The camera now: its focus is the Spartan's head, where the flight
    /// ends looking.
    pub fn camera(&self) -> Camera {
        self.looking(fly(self.from, self.to, self.t))
    }

    fn looking(&self, pose: Pose) -> Camera {
        let d = sub(self.from.eye, pose.eye);
        camera_at(&pose, dot(d, d).sqrt().max(1.0))
    }

    /// On to `now`.
    pub fn step(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.at).as_secs_f32();
        self.t = (self.t + dt / SECONDS).min(1.0);
        self.at = now;
    }

    pub fn arrived(&self) -> bool {
        self.t >= 1.0
    }

    /// Whether `camera` is where the flight put it. Something else moved it
    /// when not (`view.camera`, a framing), and the flight is over.
    pub fn holds(&self, camera: &Camera) -> bool {
        let mine = self.camera();
        let d = sub(mine.eye(), camera.eye());
        dot(d, d) < 1e-5 && dot(mine.forward(), camera.forward()) > 0.9999
    }

    /// The camera the user's own input takes over: where the flight is, or
    /// [`OUT`] along it while it is still in him.
    pub fn leave(&self) -> Camera {
        let d = sub(self.to.eye, self.from.eye);
        let e = crate::camera::ease(self.t).max(OUT / dot(d, d).sqrt().max(OUT));
        self.looking(between(self.from, self.to, e))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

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
        let now = Instant::now();
        let mut f = Flight::new(eye(), third_person(eye().eye, eye().yaw, 70.0, |_| None), now);
        let cam = f.camera();
        let e = cam.eye();
        assert!(e.iter().zip(eye().eye).all(|(a, b)| (a - b).abs() < 1e-4), "{e:?}");
        assert!((crate::camera::lens_of(cam.fov_y) - 78.0).abs() < 1e-3);
        f.step(now + Duration::from_millis(300));
        assert!(!f.arrived());
        f.step(now + Duration::from_millis(601));
        assert!(f.arrived());
    }

    /// A wall at his back, as at many spawns, would leave the camera in his
    /// helmet: the spot is at his side.
    #[test]
    fn a_wall_at_his_back_sends_the_spot_to_his_side() {
        let from = eye();
        let ahead = [from.yaw.cos(), from.yaw.sin(), 0.0];
        let wall = |r: &Ray| (dot(r.dir, ahead) < -0.5).then(|| add(r.origin, scale(r.dir, 0.15)));
        let to = third_person(from.eye, from.yaw, 70.0, wall);
        let d = sub(to.eye, from.eye);
        assert!(dot(d, d).sqrt() > OUT);
        assert!(dot(d, ahead).abs() < 1e-4, "beside him: {d:?}");
    }

    /// Input on the first frame does not leave the camera in his head, and
    /// later input takes over where the flight is.
    #[test]
    fn leaving_the_flight_early_is_out_of_him() {
        let now = Instant::now();
        let mut f = Flight::new(eye(), third_person(eye().eye, eye().yaw, 70.0, |_| None), now);
        let far = |cam: Camera| {
            let d = sub(cam.eye(), eye().eye);
            dot(d, d).sqrt()
        };
        assert!((far(f.leave()) - OUT).abs() < 1e-3);
        f.step(now + Duration::from_millis(450));
        assert!(far(f.leave()) > OUT + 0.1);
        assert!(f.holds(&f.leave()));
    }

    /// A camera something else moved is not the flight's.
    #[test]
    fn a_flight_holds_only_its_own_camera() {
        let f = Flight::new(eye(), third_person(eye().eye, eye().yaw, 70.0, |_| None), Instant::now());
        let mut cam = f.camera();
        assert!(f.holds(&cam));
        cam.yaw += 0.1;
        assert!(!f.holds(&cam));
        let mut cam = f.camera();
        cam.target = add(cam.target, [1.0, 0.0, 0.0]);
        assert!(!f.holds(&cam));
    }
}
