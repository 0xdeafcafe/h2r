//! The viewport's camera controls, game-editor style, as plain maths over
//! [`scenario_edit::geometry::Camera`] (no UI toolkit, unit-tested here):
//!
//! - **Fly** while the right button is held: the mouse looks around from
//!   where the eye is, W/A/S/D move, Q/E go down and up, Shift is
//!   [`FAST`] times faster and the wheel changes the speed. Moving eases
//!   in and out over [`EASE`] seconds, the same at any frame rate.
//! - **Orbit** on Alt + left drag, about a pivot: the selection, or the
//!   surface under the cursor when nothing is selected.
//! - **Pan** on middle drag, **dolly** on the wheel (through the focus
//!   point when it gets close, rather than stopping at it).
//! - A **controller** flies and looks round with no button held; its
//!   bumpers change the speed.
//! - **Frame** ([`frame_sphere`]) and **focus** ([`focus_point`]) give a
//!   camera to go to; the controller glides there over [`GLIDE`] seconds.
use scenario_edit::geometry::{Camera, Vec3, add, cross, dot, normalize, scale, sub};

/// Fly speed when the editor starts, in world units a second.
pub const DEFAULT_SPEED: f32 = 12.0;
/// The slowest and fastest fly speeds the wheel reaches.
pub const MIN_SPEED: f32 = 0.5;
pub const MAX_SPEED: f32 = 1000.0;
/// One wheel notch multiplies the fly speed by this.
pub const SPEED_STEP: f32 = 1.25;
/// Shift multiplies the fly speed by this.
pub const FAST: f32 = 4.0;
/// How long flying takes to reach (or lose) most of its speed: the time
/// constant of the easing, in seconds.
pub const EASE: f32 = 0.08;
/// How long a glide to a framed or focused camera takes, in seconds.
pub const GLIDE: f32 = 0.25;
/// Radians per point of mouse movement, looking and orbiting.
pub const LOOK: f32 = 0.006;
/// The share of the distance to the focus one wheel notch dollies.
pub const DOLLY_STEP: f32 = 0.15;
/// The notches a second a controller's stick, full over, dollies a camera
/// that follows a player.
const PAD_DOLLY: f32 = 8.0;
/// Nearer than this, dollying pushes the focus point ahead instead.
pub const MIN_DISTANCE: f32 = 1.0;

/// The World camera's lens when the editor starts, in the game's own
/// measure: horizontal degrees across the guest's 4:3 view (`render.view`'s
/// `fov`, `game_core::spectator_view::vertical_fov`), so Edit and the
/// game's picture draw the same lens (docs/apps/studio/frame.md, "The
/// World camera's lens"). 70 is the game's own free-camera lens: 55.7
/// degrees vertical, kept at any picture shape (Hor+).
pub const DEFAULT_FOV: f32 = 70.0;
/// The narrowest and widest lens the setting takes, the same measure.
pub const MIN_FOV: f32 = 30.0;
pub const MAX_FOV: f32 = 110.0;

/// The vertical field, radians, of a lens of `fov` horizontal degrees
/// across 4:3, as the game turns `render.view`'s `fov` into its view
/// record's (`spectator_view::vertical_fov`).
pub fn vertical_of(fov: f32) -> f32 {
    2.0 * ((fov.to_radians() * 0.5).tan() * 0.75).atan()
}

/// The lens, horizontal degrees across 4:3, of a vertical field of
/// `fov_y` radians: [`vertical_of`]'s inverse.
pub fn lens_of(fov_y: f32) -> f32 {
    (2.0 * ((fov_y * 0.5).tan() / 0.75).atan()).to_degrees()
}

/// The vertical field the game draws, radians, for a lens whose 4:3 view
/// has the vertical field `lens_y`, in a picture of `aspect` (width over
/// height). The game's one widescreen rule (`canvas_fit::Lens::for_window`,
/// docs/engine/native-render/post/high-resolution.md, "Window shapes"): a
/// picture wider than 4:3 grows the horizontal lens and keeps `lens_y`; a
/// narrower one keeps the horizontal lens and grows the vertical one.
pub fn drawn_vertical(lens_y: f32, aspect: f32) -> f32 {
    let narrow = (4.0 / 3.0) / aspect;
    if aspect.is_finite() && aspect > 0.0 && narrow > 1.0 {
        2.0 * ((lens_y * 0.5).tan() * narrow).atan()
    } else {
        lens_y
    }
}

/// The 4:3 view's vertical field (radians) the game must be given for it to
/// draw the vertical field `drawn_y` in a picture of `aspect`:
/// [`drawn_vertical`]'s inverse.
pub fn lens_vertical_for(drawn_y: f32, aspect: f32) -> f32 {
    let narrow = (4.0 / 3.0) / aspect;
    if aspect.is_finite() && aspect > 0.0 && narrow > 1.0 {
        2.0 * ((drawn_y * 0.5).tan() / narrow).atan()
    } else {
        drawn_y
    }
}

/// Puts the editor's lens of `fov` on `camera`: the World camera's
/// vertical field, unless the camera is the game's exact view (Game
/// camera keeps the game's own lens) or orthographic (no lens).
pub fn apply_lens(camera: &mut Camera, fov: f32) {
    if camera.exact.is_none() && camera.ortho.is_none() {
        camera.fov_y = vertical_of(fov);
    }
}

/// What steers the camera: the mouse and keys, or a view of the running
/// game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CameraMode {
    #[default]
    Free,
    Follow,
    Eyes,
    /// A game view's camera from the stream's `camera` layer, exactly.
    Game,
}

impl CameraMode {
    pub(crate) const ALL: [Self; 4] = [Self::Free, Self::Follow, Self::Eyes, Self::Game];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Follow => "follow",
            Self::Eyes => "eyes",
            Self::Game => "game",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Follow => "Follow player",
            Self::Eyes => "Player's eyes",
            Self::Game => "Game camera",
        }
    }
}

/// One frame of input for the camera.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    /// Seconds since the last frame.
    pub dt: f32,
    /// Mouse movement in points.
    pub mouse: [f32; 2],
    /// Wheel notches (positive away from the user).
    pub wheel: f32,
    /// The right button is held (it went down over the viewport).
    pub fly: bool,
    /// Alt + left drag is orbiting.
    pub orbit: bool,
    /// The middle button is held (it went down over the viewport).
    pub pan: bool,
    /// Held movement keys: right (D - A), up (E - Q), forward (W - S).
    pub keys: [f32; 3],
    /// Shift is held.
    pub fast: bool,
    /// A controller's sticks and triggers: right, up and ahead, -1 to 1
    /// each.
    pub pad_go: Vec3,
    /// Looked right and down with it, in radians.
    pub pad_look: [f32; 2],
    /// Steps faster its bumpers ask for; below none, slower.
    pub pad_faster: i32,
    /// The viewport's height in points (for panning).
    pub height: f32,
}

impl Input {
    /// The user moves the camera with it, whatever they do it with.
    pub(crate) fn moves(&self) -> bool {
        self.fly || self.orbit || self.pan || self.wheel != 0.0 || self.keys.iter().any(|&k| k != 0.0) || self.pad()
    }

    /// A controller's stick or trigger is over.
    fn pad(&self) -> bool {
        self.pad_go != [0.0; 3] || self.pad_look != [0.0; 2]
    }
}

/// The camera's state between frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Controller {
    /// Fly speed, world units a second (before Shift).
    pub speed: f32,
    /// Glide to cameras changed from outside ([`Self::update`]); off for
    /// headless screenshots, which want the camera where it was put.
    pub smooth: bool,
    /// Current fly velocity in camera space (right, up, forward).
    velocity: Vec3,
    /// The pivot of the orbit in progress.
    pivot: Option<Vec3>,
    /// The glide in progress.
    glide: Option<Glide>,
    /// The camera as this controller last left it.
    last: Option<Camera>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Glide {
    from: Camera,
    to: Camera,
    t: f32,
}

impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

impl Controller {
    pub fn new() -> Self {
        Self {
            speed: DEFAULT_SPEED,
            smooth: true,
            velocity: [0.0; 3],
            pivot: None,
            glide: None,
            last: None,
        }
    }

    /// The speed flying moves at now, with Shift.
    pub fn effective_speed(&self, fast: bool) -> f32 {
        if fast { self.speed * FAST } else { self.speed }
    }

    /// Whether the camera is still moving on its own (a glide, or flying
    /// easing out): the UI keeps drawing frames until it stops.
    pub fn moving(&self) -> bool {
        self.glide.is_some() || self.velocity.iter().any(|v| v.abs() > 1e-3)
    }

    /// Forget the camera's history (another map opened): the next change
    /// from outside is taken as it is, not glided to.
    pub fn reset(&mut self) {
        self.velocity = [0.0; 3];
        self.pivot = None;
        self.glide = None;
        self.last = None;
    }

    /// Glide to `to` (when smoothing; else jump there).
    pub fn go_to(&mut self, cam: &mut Camera, to: Camera) {
        if self.smooth {
            self.glide = Some(Glide {
                from: *cam,
                to,
                t: 0.0,
            });
        } else {
            *cam = to;
        }
        self.last = Some(*cam);
    }

    /// Take the camera along with what it looks at, which moved by `by`.
    pub(crate) fn carry(&mut self, cam: &mut Camera, by: Vec3) {
        let moved = |cam: &mut Camera| {
            cam.target = add(cam.target, by);
            if let Some(exact) = &mut cam.exact {
                exact.eye = add(exact.eye, by);
            }
        };
        moved(cam);
        if let Some(glide) = &mut self.glide {
            moved(&mut glide.from);
            moved(&mut glide.to);
        }
        self.last = Some(*cam);
    }

    /// Start orbiting about `pivot` (Alt + left button went down).
    pub fn begin_orbit(&mut self, pivot: Vec3) {
        self.pivot = Some(pivot);
    }

    /// A tracked camera takes its pose from the displayed game sample. Orbit
    /// and zoom in Follow adjust the offset the next sample will keep.
    pub(crate) fn update_shared(&mut self, cam: &mut Camera, input: &Input, mode: CameraMode) {
        if mode == CameraMode::Free {
            self.update(cam, input);
            return;
        }
        self.reset();
        if mode == CameraMode::Follow {
            if input.orbit {
                cam.orbit(-input.mouse[0] * LOOK, input.mouse[1] * LOOK);
            }
            if input.pad_look != [0.0; 2] {
                cam.orbit(-input.pad_look[0], input.pad_look[1]);
            }
            let nearer = input.wheel + input.pad_go[2] * input.dt.clamp(0.0, 0.25) * PAD_DOLLY;
            if nearer != 0.0 {
                cam.zoom((1.0 - DOLLY_STEP).powf(nearer));
            }
        }
    }

    /// Apply one frame of input to `cam`. A camera changed since the last
    /// call by someone else (Focus, Frame, a script) is glided to.
    pub fn update(&mut self, cam: &mut Camera, input: &Input) {
        let dt = input.dt.clamp(0.0, 0.25);
        if let Some(last) = self.last
            && last != *cam
            && self.glide.is_none_or(|g| g.to != *cam)
        {
            let to = *cam;
            *cam = last;
            self.go_to(cam, to);
        }
        // Any input of the user's own ends a glide where it is.
        if input.moves() {
            self.glide = None;
            // Free controls take over from an authored opening pose.
            cam.exact = None;
        }
        if let Some(g) = &mut self.glide {
            g.t = (g.t + dt / GLIDE).min(1.0);
            *cam = blend(&g.from, &g.to, ease(g.t));
            if g.t >= 1.0 {
                self.glide = None;
            }
        }

        if input.fly {
            look(cam, -input.mouse[0] * LOOK, input.mouse[1] * LOOK);
            if input.wheel != 0.0 {
                self.speed =
                    (self.speed * SPEED_STEP.powf(input.wheel)).clamp(MIN_SPEED, MAX_SPEED);
            }
        } else if input.wheel != 0.0 {
            dolly(cam, input.wheel);
        }
        if input.pad_look != [0.0; 2] {
            look(cam, -input.pad_look[0], input.pad_look[1]);
        }
        if input.pad_faster != 0 {
            self.speed = (self.speed * SPEED_STEP.powi(input.pad_faster)).clamp(MIN_SPEED, MAX_SPEED);
        }
        if input.orbit {
            if let Some(p) = self.pivot {
                orbit_about(cam, p, -input.mouse[0] * LOOK, input.mouse[1] * LOOK);
            }
        } else {
            self.pivot = None;
        }
        if input.pan {
            cam.pan(input.mouse[0], input.mouse[1], input.height);
        }

        // Fly velocity eases toward the keys' target, or the sticks',
        // frame-rate free.
        let keys = if input.fly { input.keys } else { [0.0; 3] };
        let goal = scale(add(keys, input.pad_go), self.effective_speed(input.fast));
        let k = 1.0 - (-dt / EASE).exp();
        self.velocity = add(self.velocity, scale(sub(goal, self.velocity), k));
        if self.velocity.iter().all(|v| v.abs() < 1e-3) && goal == [0.0; 3] {
            self.velocity = [0.0; 3];
        }
        let step = scale(self.velocity, dt);
        if step != [0.0; 3] {
            fly(cam, step);
        }
        self.last = Some(*cam);
    }
}

/// Smoothstep.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The angle `b` taken the short way round from `a`.
pub(crate) fn near_angle(a: f32, b: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    a + (b - a + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

/// A camera part way (`t`, 0..1) from `a` to `b`: the focus point and
/// distance straight, yaw the short way round.
pub fn blend(a: &Camera, b: &Camera, t: f32) -> Camera {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    let yaw_b = near_angle(a.yaw, b.yaw);
    let yaw = if t >= 1.0 { b.yaw } else { lerp(a.yaw, yaw_b) };
    Camera {
        target: add(a.target, scale(sub(b.target, a.target), t)),
        yaw,
        pitch: lerp(a.pitch, b.pitch),
        // Distance in log space, so a long zoom feels even.
        distance: if t >= 1.0 {
            b.distance
        } else {
            (a.distance.max(1e-3).ln() * (1.0 - t) + b.distance.max(1e-3).ln() * t).exp()
        },
        fov_y: lerp(a.fov_y, b.fov_y),
        // An exact pose is never blended: the glide ends on it.
        exact: if t >= 1.0 { b.exact } else { None },
        ortho: if t >= 1.0 { b.ortho } else { None },
    }
}

/// The way a view along `axis` faces, as the camera's yaw and pitch
/// (radians): the direction the camera looks along. `top` looks down with
/// image up toward +y and right toward +x; the side axes keep +z up.
pub fn axis_pose(axis: &str) -> Option<(f32, f32)> {
    use std::f32::consts::{FRAC_PI_2, PI};
    Some(match axis {
        "+x" => (PI, 0.0),
        "-x" => (0.0, 0.0),
        "+y" => (-FRAC_PI_2, 0.0),
        "-y" => (FRAC_PI_2, 0.0),
        // Not 90 degrees: the camera's right is from the world's up.
        "top" => (-FRAC_PI_2, 1.57),
        _ => return None,
    })
}

/// Turn the view from where the eye is (yaw `dx`, pitch `dy` radians):
/// the eye stays, the focus point swings round it.
pub fn look(cam: &mut Camera, dx: f32, dy: f32) {
    let eye = cam.eye();
    cam.orbit(dx, dy);
    cam.target = add(eye, scale(cam.forward(), cam.distance));
}

/// Aim the camera at `p` without moving the eye.
pub fn retarget(cam: &mut Camera, p: Vec3) {
    let eye = cam.eye();
    let d = sub(p, eye);
    let len = dot(d, d).sqrt();
    if len < 1e-4 {
        return;
    }
    let f = scale(d, 1.0 / len);
    // forward = [-cos yaw cos pitch, -sin yaw cos pitch, -sin pitch]
    cam.pitch = (-f[2]).clamp(-1.0, 1.0).asin().clamp(-1.5, 1.5);
    cam.yaw = (-f[1]).atan2(-f[0]);
    cam.distance = len;
    cam.target = p;
    cam.exact = None;
}

/// Orbit the eye about `pivot` by yaw `dx` and pitch `dy` radians.
pub fn orbit_about(cam: &mut Camera, pivot: Vec3, dx: f32, dy: f32) {
    if dot(sub(cam.target, pivot), sub(cam.target, pivot)) > 1e-8 {
        retarget(cam, pivot);
    }
    cam.orbit(dx, dy);
}

/// Dolly by wheel notches: toward the focus point by a share of the
/// distance; once close, the focus point is pushed ahead so the wheel
/// keeps moving the eye.
pub fn dolly(cam: &mut Camera, notches: f32) {
    let step = cam.distance.max(MIN_DISTANCE) * DOLLY_STEP * notches;
    let want = cam.distance - step;
    if want >= MIN_DISTANCE {
        cam.distance = want.min(5000.0);
    } else {
        let over = MIN_DISTANCE - want;
        cam.distance = MIN_DISTANCE;
        cam.target = add(cam.target, scale(cam.forward(), over));
    }
}

/// Move the eye and focus point together in camera space: right, up
/// (world z, so flying level stays level), forward (where the camera
/// looks).
pub fn fly(cam: &mut Camera, step: Vec3) {
    let f = cam.forward();
    let r = normalize(cross(f, [0.0, 0.0, 1.0]));
    cam.target = add(
        cam.target,
        add(
            scale(r, step[0]),
            add(scale(f, step[2]), [0.0, 0.0, step[1]]),
        ),
    );
}

/// A camera looking at a sphere (`center`, `radius`) the way `cam` looks,
/// near enough that it fills most of the view. An exact pose is let go of: it
/// would keep the eye where it was.
pub fn frame_sphere(cam: &Camera, center: Vec3, radius: f32) -> Camera {
    let half = (cam.fov_y * 0.5).max(0.1);
    let distance = (radius.max(0.25) / half.sin() * 1.15).max(2.0);
    Camera {
        target: center,
        distance,
        exact: None,
        ..*cam
    }
}

/// `cam` where it sees the front of a surface that faces along `normal`: as it
/// looks when it does, else turned round to it, and never straight up or down.
pub fn facing(cam: &Camera, normal: Vec3) -> Camera {
    /// The least of the front that is seen, as a cosine.
    const SEEN: f32 = 0.5;
    const STEEPEST: f32 = 0.96;
    let to = Camera { exact: None, ..*cam };
    if dot(to.forward(), normal) <= -SEEN {
        return to;
    }
    let level = normal[0].hypot(normal[1]);
    let yaw = if level > 0.1 { normal[1].atan2(normal[0]) } else { to.yaw };
    Camera { yaw, pitch: normal[2].atan2(level).clamp(-STEEPEST, STEEPEST), ..to }
}

/// [`frame_sphere`] with nothing solid between the eye and the sphere's
/// middle: from the way `cam` looks, else from the nearest way round that is
/// clear, else as far back as there is room for. `room` is how far it is from
/// the middle to the first surface in a direction. A middle that is shut in
/// all round is framed as if nothing were there.
pub fn frame_sphere_clear(cam: &Camera, center: Vec3, radius: f32, room: impl Fn(Vec3) -> Option<f32>) -> Camera {
    const TURN: f32 = std::f32::consts::FRAC_PI_4;
    /// How far the eye stays from the surface behind it.
    const OFF: f32 = 0.2;
    const LEAST: f32 = 0.5;
    let straight = frame_sphere(cam, center, radius);
    let mut best = (0.0, straight);
    for turn in [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0] {
        let to = Camera { yaw: straight.yaw + turn * TURN, ..straight };
        let back = scale(to.forward(), -1.0);
        let free = room(back).map_or(f32::INFINITY, |far| far - OFF);
        if free >= to.distance {
            return to;
        }
        if free > best.0 {
            best = (free, Camera { distance: free, ..to });
        }
    }
    if best.0 < LEAST { straight } else { best.1 }
}

/// A camera over `bounds`, from yaw 45 degrees and 35 degrees down, drawn
/// back or in until the box's corners reach `fill` (0..1) of the picture's
/// half-width or half-height at `aspect`, whichever comes first.
pub fn fit_bounds(bounds: &scenario_edit::geometry::Bounds, aspect: f32, fill: f32) -> Camera {
    Camera::fit_view(bounds, aspect, std::f32::consts::FRAC_PI_4, 35f32.to_radians(), [fill, fill])
}

/// A camera looking at `p` from where `cam` is, brought in to no further
/// than `max_distance` (double-clicking a surface).
pub fn focus_point(cam: &Camera, p: Vec3, max_distance: f32) -> Camera {
    let mut c = *cam;
    retarget(&mut c, p);
    c.distance = c.distance.min(max_distance).max(MIN_DISTANCE);
    c
}

/// The viewport's camera exactly at `position`, looking along `orientation`
/// (yaw, pitch, roll), with the editor's default lens.
pub(crate) fn camera_at(position: Vec3, orientation: Vec3) -> Option<Camera> {
    Camera::at(position, orientation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_bounds_fills_the_picture_at_the_set_angle() {
        let mut b = scenario_edit::geometry::Bounds::EMPTY;
        b.add([0.0, 0.0, 0.0]);
        b.add([200.0, 100.0, 20.0]);
        let c = fit_bounds(&b, 1.6, 0.8);
        assert!((c.yaw - std::f32::consts::FRAC_PI_4).abs() < 1e-6);
        let mut reach = 0.0f32;
        for x in [0.0, 200.0] {
            for y in [0.0, 100.0] {
                let [u, _] = c.project([x, y, 0.0], 1.6).unwrap();
                reach = reach.max((2.0 * u - 1.0).abs());
            }
        }
        assert!(reach > 0.4 && reach <= 0.81, "{reach}");
    }

    #[test]
    fn a_camera_put_at_a_place_looks_the_way_it_is_told() {
        let at = [3.0, -4.0, 5.0];
        let (yaw, pitch) = (0.7f32, 0.3f32);
        let camera = camera_at(at, [yaw, pitch, 0.0]).unwrap();
        let exact = camera.exact.as_ref().unwrap();
        assert!(close(exact.eye, at, 1e-6));
        let to = [pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin()];
        assert!(close(exact.forward, to, 1e-5), "{:?}", exact.forward);
        assert!(camera_at([f32::NAN, 0.0, 0.0], [0.0; 3]).is_none());
    }

    fn close(a: Vec3, b: Vec3, eps: f32) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() <= eps)
    }

    fn cam() -> Camera {
        Camera {
            target: [10.0, 5.0, 2.0],
            yaw: 0.3,
            pitch: 0.4,
            distance: 20.0,
            ..Camera::default()
        }
    }

    #[test]
    fn looking_turns_the_view_about_the_eye() {
        let mut c = cam();
        let eye = c.eye();
        look(&mut c, 0.5, -0.2);
        assert!(close(c.eye(), eye, 1e-4));
        assert!((c.yaw - 0.8).abs() < 1e-6);
        assert!((c.pitch - 0.2).abs() < 1e-6);
        // Pitch stops short of straight up and down.
        look(&mut c, 0.0, 10.0);
        assert!(c.pitch <= 1.5);
        assert!(close(c.eye(), eye, 1e-3));
    }

    #[test]
    fn retargeting_keeps_the_eye_and_looks_at_the_point() {
        let mut c = cam();
        let eye = c.eye();
        let p = [-3.0, 8.0, -1.0];
        retarget(&mut c, p);
        assert!(close(c.eye(), eye, 1e-3));
        assert!(close(c.target, p, 1e-6));
        let d = sub(p, eye);
        assert!((c.distance - dot(d, d).sqrt()).abs() < 1e-4);
    }

    #[test]
    fn orbiting_keeps_the_pivot_and_its_distance() {
        let mut c = cam();
        let pivot = [0.0, 0.0, 0.0];
        let eye = c.eye();
        let r = dot(sub(eye, pivot), sub(eye, pivot)).sqrt();
        // The first step re-aims at the pivot without jumping the eye.
        orbit_about(&mut c, pivot, 0.0, 0.0);
        assert!(close(c.eye(), eye, 1e-3));
        orbit_about(&mut c, pivot, 1.0, 0.3);
        let after = c.eye();
        assert!((dot(sub(after, pivot), sub(after, pivot)).sqrt() - r).abs() < 1e-3);
        assert!(close(c.target, pivot, 1e-6));
        assert!(!close(after, eye, 0.1));
    }

    #[test]
    fn dollying_moves_in_and_through_the_focus_point() {
        let mut c = cam();
        dolly(&mut c, 1.0);
        assert!((c.distance - 17.0).abs() < 1e-4);
        dolly(&mut c, -1.0);
        assert!(c.distance > 17.0);
        // Close in, the eye keeps going forward and the focus point moves.
        let mut c = Camera {
            distance: 1.2,
            ..cam()
        };
        let eye = c.eye();
        let f = c.forward();
        dolly(&mut c, 3.0);
        assert_eq!(c.distance, MIN_DISTANCE);
        assert!(dot(sub(c.eye(), eye), f) > 0.0);
        assert!(dot(sub(c.target, cam().target), f) > 0.0);
    }

    #[test]
    fn flying_moves_the_eye_level_and_forward() {
        let mut c = cam();
        let eye = c.eye();
        fly(&mut c, [0.0, 0.0, 2.0]);
        let moved = sub(c.eye(), eye);
        assert!((dot(moved, c.forward()) - 2.0).abs() < 1e-4);
        let mut c = cam();
        fly(&mut c, [3.0, 1.0, 0.0]);
        let moved = sub(c.eye(), eye);
        assert!((moved[2] - 1.0).abs() < 1e-4, "up is world z");
        assert!(((moved[0] * moved[0] + moved[1] * moved[1]).sqrt() - 3.0).abs() < 1e-4);
    }

    /// Flying with W held for a second covers the same ground at 30 and
    /// 240 frames a second, and eases in rather than jumping.
    #[test]
    fn flying_is_the_same_at_any_frame_rate() {
        let run = |fps: u32| {
            let mut c = cam();
            let mut ctl = Controller::new();
            let eye = c.eye();
            let input = Input {
                dt: 1.0 / fps as f32,
                fly: true,
                keys: [0.0, 0.0, 1.0],
                ..Input::default()
            };
            let mut first = None;
            for i in 0..fps {
                ctl.update(&mut c, &input);
                if i == 0 {
                    first = Some(dot(sub(c.eye(), eye), c.forward()));
                }
            }
            (dot(sub(c.eye(), eye), c.forward()), first.unwrap())
        };
        let (slow, slow_first) = run(30);
        let (fast, _) = run(240);
        assert!((slow - fast).abs() / fast < 0.03, "{slow} vs {fast}");
        // Nearly the full speed for the second, less the easing in.
        assert!(
            fast > DEFAULT_SPEED * 0.85 && fast < DEFAULT_SPEED,
            "{fast}"
        );
        // The first frame does not jump to full speed.
        assert!(slow_first < DEFAULT_SPEED / 30.0 * 0.9, "{slow_first}");
    }

    #[test]
    fn a_controller_flies_with_no_button_held() {
        let mut c = cam();
        let mut ctl = Controller::new();
        let still = Input { dt: 1.0 / 60.0, ..Input::default() };
        ctl.update(&mut c, &still);
        let far = Camera { distance: c.distance * 4.0, ..c };
        ctl.go_to(&mut c, far);
        // Half over is half as fast, and it takes the camera from a glide.
        let (eye, ahead) = (c.eye(), c.forward());
        let half = Input { pad_go: [0.0, 0.0, 0.5], ..still };
        for _ in 0..60 {
            ctl.update(&mut c, &half);
        }
        let went = dot(sub(c.eye(), eye), ahead);
        assert!(went > DEFAULT_SPEED * 0.4 && went < DEFAULT_SPEED * 0.5, "{went}");

        // Looking turns from where the eye is, to the right and down.
        let (eye, ahead) = (c.eye(), c.forward());
        let mut ctl = Controller::new();
        ctl.update(&mut c, &Input { pad_look: [0.2, 0.1], ..still });
        assert!(close(c.eye(), eye, 1e-3));
        assert!(dot(c.forward(), cross(ahead, [0.0, 0.0, 1.0])) > 0.1 && c.forward()[2] < ahead[2]);

        ctl.update(&mut c, &Input { pad_faster: 2, ..still });
        assert!((ctl.speed - DEFAULT_SPEED * SPEED_STEP * SPEED_STEP).abs() < 1e-3);
        ctl.update(&mut c, &Input { pad_faster: -100, ..still });
        assert_eq!(ctl.speed, MIN_SPEED);
    }

    #[test]
    fn letting_go_eases_out_and_stops() {
        let mut c = cam();
        let mut ctl = Controller::new();
        let held = Input {
            dt: 1.0 / 60.0,
            fly: true,
            keys: [1.0, 0.0, 0.0],
            ..Input::default()
        };
        for _ in 0..60 {
            ctl.update(&mut c, &held);
        }
        let released = Input {
            dt: 1.0 / 60.0,
            ..Input::default()
        };
        let before = c.eye();
        ctl.update(&mut c, &released);
        assert!(ctl.moving());
        assert!(!close(c.eye(), before, 1e-4), "it coasts a little");
        for _ in 0..120 {
            ctl.update(&mut c, &released);
        }
        assert!(!ctl.moving());
    }

    #[test]
    fn shift_flies_faster_and_the_wheel_sets_the_speed_while_flying() {
        let mut ctl = Controller::new();
        assert_eq!(ctl.effective_speed(true), DEFAULT_SPEED * FAST);
        let mut c = cam();
        let d = c.distance;
        ctl.update(
            &mut c,
            &Input {
                dt: 0.016,
                fly: true,
                wheel: 2.0,
                ..Input::default()
            },
        );
        assert!((ctl.speed - DEFAULT_SPEED * SPEED_STEP * SPEED_STEP).abs() < 1e-4);
        assert_eq!(c.distance, d, "the wheel does not dolly while flying");
        for _ in 0..100 {
            ctl.update(
                &mut c,
                &Input {
                    dt: 0.016,
                    fly: true,
                    wheel: 5.0,
                    ..Input::default()
                },
            );
        }
        assert_eq!(ctl.speed, MAX_SPEED);
        // Without the right button the wheel dollies.
        ctl.update(
            &mut c,
            &Input {
                dt: 0.016,
                wheel: 1.0,
                ..Input::default()
            },
        );
        assert!(c.distance < d);
    }

    #[test]
    fn an_orbit_holds_its_pivot_until_released() {
        let mut c = cam();
        let mut ctl = Controller::new();
        ctl.begin_orbit([0.0; 3]);
        let drag = Input {
            dt: 0.016,
            orbit: true,
            mouse: [40.0, 10.0],
            ..Input::default()
        };
        ctl.update(&mut c, &drag);
        assert!(close(c.target, [0.0; 3], 1e-6));
        let eye = c.eye();
        ctl.update(&mut c, &drag);
        assert!(!close(c.eye(), eye, 1e-3), "still orbiting");
        // Released: a new drag has no pivot until one is given.
        ctl.update(&mut c, &Input::default());
        let before = c;
        ctl.update(&mut c, &drag);
        assert_eq!(c, before);
    }

    #[test]
    fn tracked_cameras_cancel_free_motion_and_only_follow_orbits() {
        let mut ctl = Controller::new();
        let mut cam = cam();
        let drag = Input {
            fly: true,
            orbit: true,
            pan: true,
            keys: [1.0; 3],
            mouse: [20.0, 30.0],
            wheel: 1.0,
            dt: 1.0 / 60.0,
            ..Input::default()
        };
        ctl.update(&mut cam, &drag);
        let eyes = cam;
        ctl.update_shared(&mut cam, &drag, CameraMode::Eyes);
        assert_eq!(cam, eyes);
        assert!(!ctl.moving());

        ctl.update_shared(&mut cam, &drag, CameraMode::Follow);
        assert_eq!(cam.target, eyes.target);
        assert_ne!(cam.yaw, eyes.yaw);
        assert!(cam.distance < eyes.distance);

        let released = cam;
        ctl.update_shared(&mut cam, &Input::default(), CameraMode::Free);
        assert_eq!(cam, released);
    }

    #[test]
    fn a_camera_set_from_outside_is_glided_to_in_a_quarter_second() {
        let mut c = cam();
        let mut ctl = Controller::new();
        let idle = Input {
            dt: 1.0 / 60.0,
            ..Input::default()
        };
        ctl.update(&mut c, &idle);
        // Focus: someone else sets the camera.
        let to = Camera {
            target: [100.0, 0.0, 0.0],
            distance: 5.0,
            ..c
        };
        c = to;
        ctl.update(&mut c, &idle);
        assert!(c.target[0] > 10.0 && c.target[0] < 100.0, "{:?}", c.target);
        assert!(ctl.moving());
        for _ in 0..20 {
            ctl.update(&mut c, &idle);
        }
        assert_eq!(c, to);
        assert!(!ctl.moving());
        // Not smoothing (headless): it jumps.
        let mut ctl = Controller {
            smooth: false,
            ..Controller::new()
        };
        let mut c = cam();
        ctl.update(&mut c, &idle);
        c = to;
        ctl.update(&mut c, &idle);
        assert_eq!(c, to);
    }

    #[test]
    fn glides_take_the_short_way_round() {
        let a = Camera { yaw: 3.0, ..cam() };
        let b = Camera { yaw: -3.0, ..cam() };
        let mid = blend(&a, &b, 0.5);
        // 3 to -3 the short way passes through pi, not 0.
        assert!(mid.yaw.cos() < -0.9, "{}", mid.yaw);
        assert_eq!(blend(&a, &b, 1.0), b);
        assert_eq!(blend(&a, &b, 0.0).target, a.target);
    }

    #[test]
    fn a_framed_sphere_is_seen_past_the_wall_behind_the_eye() {
        let c = cam();
        let plain = frame_sphere(&c, [0.0; 3], 0.5);
        assert_eq!(frame_sphere_clear(&c, [0.0; 3], 0.5, |_| None), plain, "open ground");
        // A wall behind the eye alone: the view comes round it.
        let behind = scale(plain.forward(), -1.0);
        let turned = frame_sphere_clear(&c, [0.0; 3], 0.5, |way| (dot(way, behind) > 0.99).then_some(0.6));
        assert!(turned.yaw != plain.yaw && turned.distance == plain.distance);
        // A small room: as far back as it goes.
        let near = frame_sphere_clear(&c, [0.0; 3], 0.5, |_| Some(1.2));
        assert!((near.distance - 1.0).abs() < 1e-5 && near.yaw == plain.yaw);
        assert_eq!(frame_sphere_clear(&c, [0.0; 3], 0.5, |_| Some(0.1)), plain, "shut in all round");
    }

    #[test]
    fn a_camera_turns_to_the_front_of_a_surface_it_sees_from_behind() {
        let c = cam();
        for n in [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, -0.6, 0.8], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            let to = facing(&c, n);
            assert!(dot(to.forward(), n) <= -0.5, "{n:?}: {:?}", to.forward());
            assert_eq!(facing(&to, n), to, "one that sees it stays");
        }
    }

    #[test]
    fn framing_fits_the_sphere_and_focus_brings_the_eye_in() {
        let c = cam();
        let f = frame_sphere(&c, [1.0, 2.0, 3.0], 4.0);
        assert_eq!(f.target, [1.0, 2.0, 3.0]);
        assert_eq!((f.yaw, f.pitch), (c.yaw, c.pitch));
        // The sphere's silhouette fits in the vertical field of view.
        assert!((4.0 / f.distance).asin() < c.fov_y * 0.5);
        assert!(f.distance < 4.0 / (c.fov_y * 0.5).sin() * 1.3);
        // The exact pose a level opens at does not hold the eye back.
        let opened = camera_at([100.0, 0.0, 40.0], [0.0; 3]).unwrap();
        let to = frame_sphere(&opened, [1.0, 2.0, 3.0], 4.0);
        assert!((dot(sub(to.eye(), to.target), sub(to.eye(), to.target)).sqrt() - to.distance).abs() < 1e-3);
        // A tiny glyph still gets some room.
        assert!(frame_sphere(&c, [0.0; 3], 0.0).distance >= 2.0);
        let p = [50.0, 50.0, 0.0];
        let g = focus_point(&c, p, 10.0);
        assert_eq!(g.target, p);
        assert_eq!(g.distance, 10.0);
    }
}
