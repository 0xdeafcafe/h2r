//! The Pogo Stick's chase camera (docs/live/superbounce/pogo-stick.md, "The camera"):
//! while the first local player holds a stick, the world is drawn from
//! behind and above that player, along the player's aim, pulled in by
//! walls.
//!
//! It is the host camera Theater uses
//! ([`crate::spectator_view::draw_chase_view`]): the world renderer is
//! handed a private copy of the player's view with the camera moved. The
//! game's director stays in first person, so the aim, the bots and the
//! netcode read what they always do, and nothing in guest memory but the
//! private view changes.
//!
//! - **Each tick** ([`on_tick`]): the rider's body eye, an estimate of
//!   room for the boom and the time available for easing.
//! - **Each frame** ([`resolve`]): test the actual player's view, including
//!   the eased reach, orbit, landing dip, near plane and the path from
//!   the last drawn camera. Obstructions retract the boom immediately.
//!   Only the outward recovery uses elapsed rider ticks.
//!
//! The camera stands down while Forge edits, under another host's
//! playerless camera (Theater or the agent), and for split screen.
//! It also yields to a usable first-person view while the structure scan
//! is unavailable or the chase would place the lens inside the rider.
//!
//! - **The eye when the view is not a camera.** When the game's view does
//!   not read as a camera ([`retail_view`]: no finite position and aim,
//!   or no lens), the chase camera is placed from the body's eye and aim
//!   of the last tick instead ([`body_eye`]), and the frame is counted
//!   (`pogo.state`'s `fallback_frames`), so a degenerate first-person
//!   view never reaches the screen.
//! - **Framing and impact** ([`Feel`], from the followed rider). The
//!   camera drops back by up to [`PULL`] of the boom for a trick, more for
//!   one that turns the whole rider. Each trick makes one full orbit
//!   around the rider, testing the rotated boom against the level each
//!   frame. A landing knocks it down toward the eye's height, recovering at
//!   [`DIP_RECOVER`] ([`Kick`]).
//! - **No first-person draw.** While the chase camera draws, the
//!   first-person arms and weapon (`points::FIRST_PERSON_RENDER`) are not
//!   drawn over it, as the Blind skull leaves them out.

#[path = "pogo_camera_collision.rs"]
mod collision;

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use engine::render_loop::views::VIEW_STRIDE;
use frame_scene::Camera;
use guest_layout::{GuestMemory, points};
use hooks::Flow;
use superbounce::Vec3;

use self::collision::{Clearance, limit, placed, segment};
use crate::pogo::{Sample, TICK_RATE, Trick};
use crate::pogo_pose::trick_weight;
use crate::spectator_view::{CHASE_DRAWN as DRAWN, Pose, draw_chase_view, retail_view};

/// The boom's length behind the eye, along the aim (world units; 1 is
/// 3.048 m).
pub const BOOM: f32 = 1.85;
/// How far the camera is lifted above the boom's end.
pub const RISE: f32 = 0.13;
/// The eye above a standing biped's origin, for the tick's test.
pub const EYE: f32 = 0.62;
/// Below this share the lens would sit inside the rider. Yield to the
/// player's own camera instead of forcing a minimum through a wall.
pub const NEAREST: f32 = 0.06;
/// Halvings of the boom when a probe hits.
pub const SEARCH: u32 = 7;
/// The boom's share a second it grows back by once the wall is gone.
pub const EASE_OUT: f32 = 1.6;
/// The most the boom drops back for a trick, as a share of itself.
pub const PULL: f32 = 0.45;
/// The longest the boom gets.
pub const MAX_REACH: f32 = 1.0 + PULL;
/// The share of [`PULL`] a trick that turns no one over or round takes.
pub const SMALL_PULL: f32 = 0.4;
/// The boom's share a second the camera drops back and returns at.
pub const REACH_RATE: f32 = 1.2;
/// How far the hardest landing knocks the camera down, world units.
pub const DIP: f32 = 0.09;
/// World units a second the camera comes back up.
pub const DIP_RECOVER: f32 = 0.3;

/// What the followed rider asks of the camera, as of a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feel {
    /// The boom's length, 1 to [`MAX_REACH`].
    pub reach: f32,
    /// How far down the camera is knocked.
    pub dip: f32,
    /// Unwrapped yaw from the player's aim, zero to ±TAU over one trick.
    pub orbit: f32,
}

impl Feel {
    pub const STILL: Feel = Feel {
        reach: 1.0,
        dip: 0.0,
        orbit: 0.0,
    };

    pub fn of(s: &Sample) -> Feel {
        let mounted = s.mounted.clamp(0.0, 1.0);
        let (pull, orbit) = s.trick.map_or((0.0, 0.0), |(t, p)| {
            let big = t.flips() != 0.0 || t.spins() != 0.0 || t == Trick::Superman;
            let pull = trick_weight(p) * if big { PULL } else { PULL * SMALL_PULL };
            // Flight and pogo.test both supply progress with eased ends.
            // Counter-rotate a spin so the rider doesn't turn with the lens.
            // Mount weight and aim pitch must never scale a complete turn.
            let side = if t.flips() < 0.0 || t.spins() > 0.0 { -1.0 } else { 1.0 };
            let orbit = if mounted > 0.0 && p.is_finite() {
                side * TAU * p.clamp(0.0, 1.0)
            } else {
                0.0
            };
            (pull, orbit)
        });
        Feel {
            reach: 1.0 + pull * mounted,
            orbit,
            dip: s.squash.clamp(0.0, 1.0) * DIP * mounted,
        }
    }
}

/// [`Feel`] eased between frames: the reach both ways at [`REACH_RATE`],
/// the dip down at once and back at [`DIP_RECOVER`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Kick {
    pub now: Feel,
}

impl Kick {
    pub const fn new() -> Kick {
        Kick { now: Feel::STILL }
    }

    /// One frame, `dt` seconds after the last, toward `goal`.
    pub fn step(&mut self, goal: Feel, dt: f32) -> Feel {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        if goal.reach.is_finite() {
            let goal = goal.reach.clamp(1.0, MAX_REACH);
            let step = REACH_RATE * dt;
            self.now.reach += (goal - self.now.reach).clamp(-step, step);
        }
        // The renderer blends camera bases between samples. Filtering
        // this scalar would lag the pose and rewind from ±TAU to zero.
        if goal.orbit.is_finite() {
            self.now.orbit = goal.orbit;
        }
        if goal.dip.is_finite() {
            let goal = goal.dip.clamp(0.0, DIP);
            self.now.dip = goal.max(self.now.dip - DIP_RECOVER * dt);
        }
        self.now
    }
}

impl Default for Kick {
    fn default() -> Self {
        Kick::new()
    }
}

/// The camera's offset from the eye for an aim: back along it by
/// [`BOOM`], and up by [`RISE`].
pub fn offset(yaw: f32, pitch: f32) -> Vec3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [-cy * cp * BOOM, -sy * cp * BOOM, -sp * BOOM + RISE]
}

/// Tick estimate for a body eye. A blocked boom can retract all the way.
pub fn pull_in(pivot: Vec3, offset: Vec3, clear: &dyn Fn(Vec3, Vec3) -> bool) -> f32 {
    if !pivot.iter().chain(&offset).all(|v| v.is_finite()) {
        return 0.0;
    }
    limit(1.0, |t| {
        segment(pivot, std::array::from_fn(|i| pivot[i] + offset[i] * t), clear)
    })
}

/// Rotate the private eye and its boom together. Ease steep aim toward
/// level so the camera circles the rider even when looking straight down.
/// Test the drawn direction since the rear ray cannot protect a side view.
fn orbit_view(mut eye: Pose, angle: f32, room_for: impl Fn(Pose) -> f32) -> (Pose, f32) {
    eye.yaw += angle;
    let weight = trick_weight(angle.abs() / TAU);
    eye.pitch *= 1.0 - weight;
    let room = room_for(eye);

    // Below this distance a level 50° lens can crop the tip or helmet.
    // Trade horizontal radius for height along a wall, keeping the same
    // azimuth. A low ceiling can rule out the raised boom too.
    const FIT: f32 = 0.62;
    if room < FIT && weight > 0.0 {
        let lift = (FIT - room).atan2(room) * weight;
        let raised = Pose {
            pitch: (eye.pitch - lift).max(-crate::spectator_view::PITCH_LIMIT),
            ..eye
        };
        let raised_room = room_for(raised);
        if raised_room > room {
            return (raised, raised_room);
        }
    }
    (eye, room)
}

/// The eye's pose moved back by `share` of its boom. The camera looks
/// the way the eye does.
pub fn chase(eye: Pose, share: f32) -> Pose {
    let share = if share.is_finite() {
        share.min(1.0)
    } else {
        0.0
    };
    back(eye, share, 0.0)
}

/// The eye's pose moved back by `booms` of the boom (up to [`MAX_REACH`])
/// and knocked down by `dip`, which takes from the camera's height over
/// the eye and never more. Collision tests use this dipped position.
pub fn back(eye: Pose, booms: f32, dip: f32) -> Pose {
    let o = offset(eye.yaw, eye.pitch);
    let booms = if booms.is_finite() {
        booms.clamp(0.0, MAX_REACH)
    } else {
        0.0
    };
    let dip = if dip.is_finite() { dip.max(0.0) } else { 0.0 };
    let rise = o[2] * booms;
    Pose {
        position: [
            eye.position[0] + o[0] * booms,
            eye.position[1] + o[1] * booms,
            eye.position[2] + rise - dip.min(rise.max(0.0)),
        ],
        ..eye
    }
}

/// Aim at the middle of the rider, including the boom's rise and the
/// landing dip. This also centres the stick when a wall cuts the radius.
/// Fade the correction at the eye as the chase camera first pulls out.
fn frame_rider(mut view: Pose, eye: Pose, booms: f32) -> Pose {
    const BELOW: f32 = 0.24;
    let horizontal = BOOM * booms * eye.pitch.cos();
    let pitch = (eye.position[2] - BELOW - view.position[2]).atan2(horizontal);
    view.pitch += (pitch - view.pitch) * (booms * 2.0).clamp(0.0, 1.0);
    let limit = crate::spectator_view::PITCH_LIMIT;
    view.pitch = view.pitch.clamp(-limit, limit);
    view
}

/// The boom's share, eased between frames: toward a wall at once, away
/// from it at [`EASE_OUT`] a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boom {
    share: f32,
}

impl Boom {
    /// Starts at the eye, so the camera pulls back out of first person.
    pub const fn new() -> Boom {
        Boom { share: 0.0 }
    }

    pub fn share(&self) -> f32 {
        self.share
    }

    /// One frame, `dt` seconds after the last, toward `goal`.
    pub fn step(&mut self, goal: f32, dt: f32) -> f32 {
        let goal = if goal.is_finite() {
            goal.clamp(0.0, 1.0)
        } else {
            self.share
        };
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.share = if goal < self.share {
            goal
        } else {
            (self.share + EASE_OUT * dt).min(goal)
        };
        self.share
    }
}

impl Default for Boom {
    fn default() -> Self {
        Boom::new()
    }
}

/// The last private view and its recovery. A paused frame can still
/// retract for a changed aim, but never earns another step out.
#[derive(Default)]
struct Motion {
    boom: Boom,
    ticks: u32,
    last: Option<Camera>,
}

impl Motion {
    const fn new() -> Self {
        Self { boom: Boom::new(), ticks: 0, last: None }
    }

    fn frame(
        &mut self,
        space: &Clearance<'_>,
        eye: Pose,
        feel: Feel,
        dt: f32,
    ) -> (Option<Pose>, f32) {
        let dip = if feel.orbit == 0.0 { feel.dip } else { 0.0 };
        let pose = |pivot, n| frame_rider(back(pivot, n, dip), pivot, n);
        let room_for = |pivot| limit(feel.reach, |n| space.fits(pose(pivot, n)));
        // A lift is a trick framing choice only. Chase always follows
        // the player's current pitch, even tight against a wall.
        let (pivot, room) = if feel.orbit == 0.0 {
            (eye, room_for(eye))
        } else {
            orbit_view(eye, feel.orbit, room_for)
        };
        let wanted = (self.boom.step(room / feel.reach, dt) * feel.reach).min(room);
        // A shorter boom changes the dip and framing pitch. Test that
        // exact pose, and shorten along the chosen heading if the path
        // from the previous frame would cut a corner.
        let booms = if wanted < NEAREST {
            wanted
        } else {
            limit(wanted, |n| {
                let view = pose(pivot, n);
                (n == room || space.fits(view))
                    && self.last.is_none_or(|last| space.travel(last, view))
            })
        };
        let available = if booms < wanted { booms } else { room };
        self.boom.share = booms / feel.reach;
        if booms < NEAREST {
            self.last = None;
            return (None, available);
        }
        let view = pose(pivot, booms);
        self.last = Some(placed(space.lens, view));
        (Some(view), available)
    }
}

// ---- the game ----

/// A local player holds a stick, as of the last tick.
static ON: AtomicBool = AtomicBool::new(false);
/// Available boom length (f32 bits), from the frame when drawn or the
/// tick's body estimate when headless.
static ROOM: AtomicU32 = AtomicU32::new(0x3f80_0000);
static MOTION: Mutex<Motion> = Mutex::new(Motion::new());
/// The body's eye and aim, as of the last tick: the camera's eye when the
/// game's view does not read as one.
static BODY: Mutex<Option<Pose>> = Mutex::new(None);
/// Frames whose eye was the body's ([`BODY`]).
static FALLBACK: AtomicU64 = AtomicU64::new(0);
/// What the followed rider asks, as of the last tick, and the frames' ease
/// toward it.
static FEEL: Mutex<(Feel, Kick)> = Mutex::new((Feel::STILL, Kick::new()));

/// The followed rider's [`Feel`], from [`crate::pogo_ride::on_tick`].
pub fn feel(goal: Feel) {
    lock(&FEEL).0 = goal;
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `pogo.state` shows of the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// A local player holds a stick: the camera is asked for.
    pub on: bool,
    /// The last frame was drawn from it (false headless, in split screen
    /// and under another host camera).
    pub drawn: bool,
    /// The boom's share the level leaves room for.
    pub room: f32,
    /// The boom's length for the rider's trick, 1 without one, and the
    /// landing's knock, eased.
    pub feel: Feel,
    /// The fraction of the requested reach currently drawn, eased.
    pub share: f32,
    /// Frames placed from the body's eye because the game's view did not
    /// read as a camera.
    pub fallback_frames: u64,
}

pub fn view() -> View {
    let share = {
        let motion = lock(&MOTION);
        motion.last.map_or(0.0, |_| motion.boom.share())
    };
    View {
        on: ON.load(Ordering::Relaxed),
        drawn: DRAWN.load(Ordering::Relaxed),
        room: f32::from_bits(ROOM.load(Ordering::Relaxed)).min(1.0),
        share,
        feel: lock(&FEEL).1.now,
        fallback_frames: FALLBACK.load(Ordering::Relaxed),
    }
}

/// Stands the camera down: a new game, the game's end, the mode off.
pub fn reset() {
    ON.store(false, Ordering::Relaxed);
    DRAWN.store(false, Ordering::Relaxed);
    ROOM.store(1.0f32.to_bits(), Ordering::Relaxed);
    *lock(&MOTION) = Motion::new();
    *lock(&FEEL) = (Feel::STILL, Kick::new());
    *lock(&BODY) = None;
    FALLBACK.store(0, Ordering::Relaxed);
}

/// The body's eye: `EYE` above its origin, looking along its aim. `None`
/// for a body or aim that is not finite, or no aim at all.
pub fn body_eye(position: Vec3, aim: Vec3) -> Option<Pose> {
    Pose::looking([position[0], position[1], position[2] + EYE], aim)
}

/// One tick, from the superbounce mode: `held` is whether the first
/// local player holds a stick, `position` and `aim` that player's body
/// origin and aim, `clear` the level's line of sight.
pub fn on_tick(
    held: bool,
    position: Option<Vec3>,
    aim: Option<Vec3>,
    clear: &dyn Fn(Vec3, Vec3) -> bool,
) {
    if !held {
        if ON.swap(false, Ordering::Relaxed) {
            DRAWN.store(false, Ordering::Relaxed);
            ROOM.store(1.0f32.to_bits(), Ordering::Relaxed);
            *lock(&MOTION) = Motion::new();
            *lock(&FEEL) = (Feel::STILL, Kick::new());
            *lock(&BODY) = None;
        }
        return;
    }
    let body = position.zip(aim).and_then(|(p, a)| body_eye(p, a));
    *lock(&BODY) = body;
    // A tick estimate is useful headless. Never apply a stale body ray
    // to a different origin or a new aim in the frame hook.
    if !DRAWN.load(Ordering::Relaxed) {
        let room = body.map_or(1.0, |e| pull_in(e.position, offset(e.yaw, e.pitch), clear));
        ROOM.store(room.to_bits(), Ordering::Relaxed);
    }
    let mut motion = lock(&MOTION);
    motion.ticks = motion.ticks.saturating_add(1);
    ON.store(true, Ordering::Relaxed);
}

/// Where the frame's eye came from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Eye {
    /// The game's own first-person camera.
    View(Pose),
    /// The body's eye and aim: the game's view did not read as a camera.
    Body(Pose),
}

impl Eye {
    fn pose(self) -> Pose {
        match self {
            Eye::View(p) | Eye::Body(p) => p,
        }
    }
}

/// The player's own camera among the views the game built: `None` (the
/// game's own view is drawn) unless there is exactly one view, and it is
/// a player's. A player's view that does not read as a camera gives
/// `body`, the body's eye, instead.
fn eye(guest: &dyn GuestMemory, views: &[u32], body: Option<Pose>) -> Option<Eye> {
    let [view] = views else {
        return None;
    };
    // Another host camera has already made the view playerless.
    if guest.u32(view.checked_add(8)?).ok()? == u32::MAX {
        return None;
    }
    match retail_view(guest, *view) {
        Some((eye, _)) => Some(Eye::View(eye)),
        None => body.map(Eye::Body),
    }
}

/// Use the same structure and placed-instance collision as the mode.
/// Empty during a scan is unknown, not permission to extend the boom.
fn resolve(guest: &dyn GuestMemory, views: &[u32]) -> Option<Pose> {
    use superbounce::view::LineOfSight;
    let level = crate::superbounce_mode::current_room();
    let sight = level.view();
    resolve_with(guest, views, &|from, to| !sight.is_empty() && sight.clear(from, to))
}

fn resolve_with(
    guest: &dyn GuestMemory,
    views: &[u32],
    clear: &dyn Fn(Vec3, Vec3) -> bool,
) -> Option<Pose> {
    let source = eye(guest, views, *lock(&BODY))?;
    let eye = source.pose();
    let space = Clearance { lens: collision::camera(guest, views[0], eye), clear };
    let dt = std::mem::take(&mut lock(&MOTION).ticks) as f32 / TICK_RATE;
    let feel = {
        let mut feel = lock(&FEEL);
        let goal = feel.0;
        feel.1.step(goal, dt)
    };
    let (view, room) = lock(&MOTION).frame(&space, eye, feel, dt);
    ROOM.store(room.to_bits(), Ordering::Relaxed);
    match source {
        Eye::View(_) => view,
        Eye::Body(body) => {
            FALLBACK.fetch_add(1, Ordering::Relaxed);
            // There is no usable retail eye to hand control back to.
            Some(view.unwrap_or(body))
        }
    }
}

/// The hook that draws the world from the chase camera.
pub fn install_hooks(b: &mut hooks::Builder) -> Result<(), hooks::BuildError> {
    let scratch = b.guest_alloc(2 * VIEW_STRIDE, runtime::guest::Permissions::RW)?;
    b.render_row(
        hooks::render_rows::At::Start,
        hooks::Kind::Before,
        "pogo: the chase camera",
        move |rt, records| {
            let on = ON.load(Ordering::Relaxed);
            let drawn = on
                && !crate::forge_view::monitor()
                && draw_chase_view(&mut *rt.memory(), records, scratch, |guest, views| {
                    resolve(guest, views)
                });
            if on && !drawn {
                let mut motion = lock(&MOTION);
                // Discard a stale or unwritten pose. When the solver
                // itself yielded at the eye, keep its recovery clock.
                if motion.last.is_some() || motion.ticks != 0 {
                    *motion = Motion::new();
                }
            }
            DRAWN.store(drawn, Ordering::Relaxed);
        },
    )
    // After Theater's and the agent spawn view's, which this one yields to.
    .after_feature("theater-camera")
    .after_feature("agent-frames")
    .context_only();
    // The frame drawn from the chase camera has no first-person arms and
    // weapon over it: the call returns as the Blind skull's does.
    b.raw()
        .before(
            &points::FIRST_PERSON_RENDER,
            "pogo: no first person under the chase camera",
            |call| {
                if !hides_first_person() {
                    return Ok(Flow::Continue);
                }
                call.cpu.eax = 0;
                call.ret(16).map(Flow::Return)
            },
        )
        // Blind's hook returns the same way; either leaves the draw out.
        .after_feature(crate::skulls_mp::FEATURE)
        .context_only();
    Ok(())
}

/// Whether the first-person draw is left out: the frame is drawn from the
/// chase camera.
fn hides_first_person() -> bool {
    ON.load(Ordering::Relaxed) && DRAWN.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pogo::Phase;
    use crate::spectator_view::blank_view;
    use guest_layout::testing::FakeGuest;
    use superbounce::Poly;
    use superbounce::view::{Geometry, LineOfSight};

    fn length(v: Vec3) -> f32 {
        (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
    }

    fn test_lens(eye: Pose) -> Camera {
        let (forward, up) = eye.axes();
        Camera {
            position: eye.position,
            forward,
            up,
            fov: 50.0_f32.to_radians(),
            viewport: [0, 0, 900, 1600],
            projection_xy: None,
            near: 0.06,
            far: 1024.0,
        }
    }

    #[test]
    fn the_camera_sits_behind_and_above_along_the_aim() {
        // Looking along +X, level: behind is -X, above is +Z.
        let o = offset(0.0, 0.0);
        assert!((o[0] + BOOM).abs() < 1e-6 && o[1].abs() < 1e-6);
        assert!((o[2] - RISE).abs() < 1e-6);
        // Looking along +Y.
        let o = offset(std::f32::consts::FRAC_PI_2, 0.0);
        assert!(o[0].abs() < 1e-6 && (o[1] + BOOM).abs() < 1e-6);
        // Looking down, the camera rises over the player; looking up it
        // drops behind.
        assert!(offset(0.0, -1.0)[2] > offset(0.0, 0.0)[2]);
        assert!(offset(0.0, 1.0)[2] < 0.0);
        // The boom's own length, whatever the aim.
        for (yaw, pitch) in [(0.3, 0.2), (2.0, -1.2), (-1.0, 1.5)] {
            let o = offset(yaw, pitch);
            assert!((length([o[0], o[1], o[2] - RISE]) - BOOM).abs() < 1e-5);
        }
    }

    #[test]
    fn the_chase_pose_keeps_the_aim_and_moves_by_the_share() {
        let eye = Pose {
            position: [4.0, -2.0, 1.0],
            yaw: 0.7,
            pitch: -0.3,
        };
        let full = chase(eye, 1.0);
        assert_eq!((full.yaw, full.pitch), (eye.yaw, eye.pitch));
        let o = offset(eye.yaw, eye.pitch);
        for i in 0..3 {
            assert!((full.position[i] - eye.position[i] - o[i]).abs() < 1e-6);
        }
        assert_eq!(chase(eye, 0.0).position, eye.position);
        let half = chase(eye, 0.5);
        for i in 0..3 {
            assert!((half.position[i] - eye.position[i] - o[i] * 0.5).abs() < 1e-6);
        }
        // Out of range and not a number: clamped, never past the boom.
        assert_eq!(chase(eye, 7.0).position, full.position);
        assert_eq!(chase(eye, f32::NAN).position, eye.position);
    }

    #[test]
    fn level_aim_leaves_room_for_the_pegs_in_a_fifty_degree_vertical_view() {
        let eye = body_eye([0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        let view = chase(eye, 1.0);
        let bottom = view.position[2] + view.position[0] * 25.0_f32.to_radians().tan();
        assert!(bottom < -0.05, "floor clipped at {bottom}");
    }

    #[test]
    fn a_shortened_boom_frames_the_pegs_without_moving_through_the_wall() {
        let eye = body_eye([0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        assert_eq!(frame_rider(eye, eye, 0.0), eye);
        // The wall beside the Ascension return shortens the boom to 53%.
        for booms in [0.53, 0.8, 1.0, MAX_REACH] {
            let pose = back(eye, booms, 0.0);
            let view = frame_rider(pose, eye, booms);
            assert_eq!(view.position, pose.position);
            assert_eq!(view.yaw, eye.yaw);
            let bottom = view.position[2]
                - (-view.position[0]) * (25.0_f32.to_radians() - view.pitch).tan();
            assert!(bottom < -0.05, "{booms} clipped the tip at {bottom}");
        }
    }

    #[test]
    fn open_ground_gives_the_whole_boom() {
        assert_eq!(pull_in([0.0; 3], offset(0.0, 0.0), &|_, _| true), 1.0);
    }

    #[test]
    fn a_wall_behind_pulls_the_camera_in_short_of_it() {
        // A wall across x = -0.5, the player at the origin looking +X:
        // the boom runs back along -X.
        let wall = -0.5f32;
        let clear = |_: Vec3, to: Vec3| to[0] > wall;
        let o = offset(0.0, 0.0);
        let share = pull_in([0.0; 3], o, &clear);
        let x = o[0] * share;
        assert!(x > wall, "the camera is on the player's side: {x}");
        assert!(x < -0.4, "the usable boom was lost: {x}");
    }

    #[test]
    fn a_wall_at_the_players_back_can_take_the_entire_boom() {
        assert_eq!(pull_in([0.0; 3], offset(0.0, 0.0), &|_, _| false), 0.0);
        // Not a number in: no extension and no test made.
        let asked = std::cell::Cell::new(false);
        let clear = |_: Vec3, _: Vec3| {
            asked.set(true);
            true
        };
        assert_eq!(pull_in([f32::NAN, 0.0, 0.0], [1.0; 3], &clear), 0.0);
        assert!(!asked.get());
    }

    fn wall(x: f32, y: [f32; 2], z: [f32; 2]) -> Geometry {
        let [a, b] = y;
        let [c, d] = z;
        Geometry::new(&[Poly {
            verts: vec![[x, a, c], [x, b, c], [x, b, d], [x, a, d]],
            normal: [1.0, 0.0, 0.0],
        }])
    }

    fn extended() -> Motion {
        Motion { boom: Boom { share: 1.0 }, ..Motion::new() }
    }

    #[test]
    fn real_sight_excludes_both_ends_but_camera_checks_both() {
        let from = [0.0; 3];
        let to = [-BOOM, 0.0, 0.0];
        for x in [-0.02, -BOOM + 0.02, -BOOM] {
            let level = wall(x, [-2.0, 2.0], [-2.0, 2.0]);
            assert!(level.clear(from, to));
            let share = pull_in(from, to, &|a, b| level.clear(a, b));
            assert!(-BOOM * share > x, "wall at {x} gave {share}");
        }
        let level = wall(-0.01, [-1.0, 1.0], [-1.0, 1.0]);
        let eye = body_eye(from, [1.0, 0.0, 0.0]).unwrap();
        let space = Clearance { lens: test_lens(eye), clear: &|a, b| level.clear(a, b) };
        let mut motion = extended();
        assert_eq!(motion.frame(&space, eye, Feel::STILL, 0.0).0, None);
        assert_eq!(motion.boom.share(), 0.0);
        assert!(motion.last.is_none());
    }

    #[test]
    fn ceiling_catches_the_near_plane_even_when_the_centre_ray_fits() {
        let eye = body_eye([0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        let z = EYE + RISE + 0.01;
        let level = Geometry::new(&[Poly {
            verts: vec![[-3.0, -2.0, z], [-3.0, 2.0, z], [1.0, 2.0, z], [1.0, -2.0, z]],
            normal: [0.0, 0.0, -1.0],
        }]);
        let space = Clearance { lens: test_lens(eye), clear: &|a, b| level.clear(a, b) };
        assert!(level.clear(eye.position, chase(eye, 1.0).position));
        let (pose, room) = extended().frame(&space, eye, Feel::STILL, 0.0);
        let pose = pose.unwrap();
        assert!(room > 0.5 && room < 1.0, "{room}");
        assert_eq!(pose.yaw, eye.yaw);
        let (forward, up) = pose.axes();
        let top = pose.position[2] + space.lens.near * (forward[2] + up[2] * (space.lens.fov / 2.0).tan());
        assert!(top < z);
    }

    #[test]
    fn a_side_lip_catches_the_wide_lens_and_a_low_ledge_catches_the_dip() {
        let eye = body_eye([0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        // Only the right-hand edge of the wide lens meets this lip.
        let lip = wall(-BOOM + 0.03, [-0.15, -0.055], [0.0, 1.0]);
        let mut space = Clearance { lens: test_lens(eye), clear: &|a, b| lip.clear(a, b) };
        let pose = frame_rider(back(eye, 1.0, 0.0), eye, 1.0);
        assert!(space.fits(pose));
        space.lens.viewport = [0, 0, 900, 3600];
        assert!(!space.fits(pose));
        assert!(extended().frame(&space, eye, Feel::STILL, 0.0).1 < 1.0);

        let ledge = wall(-1.0, [-1.0, 1.0], [0.0, EYE + 0.04]);
        let space = Clearance { lens: test_lens(eye), clear: &|a, b| ledge.clear(a, b) };
        assert!(ledge.clear(eye.position, chase(eye, 1.0).position));
        let landed = Feel { dip: DIP, ..Feel::STILL };
        let (view, _) = extended().frame(&space, eye, landed, 0.0);
        assert!(view.unwrap().position[0] > -1.0);
        // A fully extended boom would clear this ledge. The shorter one
        // the player actually sees during recovery must be tested too.
        let eye = Pose { pitch: -0.1, ..eye };
        let ledge = wall(-0.7, [-1.0, 1.0], [0.0, EYE + 0.059]);
        let space = Clearance { lens: test_lens(eye), clear: &|a, b| ledge.clear(a, b) };
        assert!(space.fits(frame_rider(back(eye, 1.0, DIP), eye, 1.0)));
        let mut recovering = Motion { boom: Boom { share: 0.5 }, ..Motion::new() };
        let (view, _) = recovering.frame(&space, eye, landed, 0.0);
        assert!(view.unwrap().position[0] > -0.7);
    }

    #[test]
    fn orbit_retracts_for_the_display_chord_then_recovers_without_steering_the_player() {
        let eye = body_eye([0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        let pillar = wall(-BOOM * 0.5, [-1.05, -0.8], [0.0, 2.0]);
        let space = Clearance { lens: test_lens(eye), clear: &|a, b| pillar.clear(a, b) };
        let mut motion = extended();
        let first = motion.frame(&space, eye, Feel::STILL, 0.0).0.unwrap();
        let side = Feel { orbit: TAU * 0.25, ..Feel::STILL };
        let full = extended().frame(&space, eye, side, 0.0).0.unwrap();
        assert!(!pillar.clear(first.position, full.position));
        let drawn = motion.frame(&space, eye, side, 1.0 / TICK_RATE).0.unwrap();
        assert!(pillar.clear(first.position, drawn.position));
        assert_eq!(drawn.yaw, side.orbit);
        assert!(drawn.position[1] > full.position[1] && drawn.position[1] < -0.5);
        let share = motion.boom.share();
        assert_eq!(motion.frame(&space, eye, side, 0.0).0, Some(drawn));
        motion.frame(&space, eye, side, 1.0 / TICK_RATE);
        assert!(motion.boom.share() > share && motion.boom.share() < 1.0);
        assert_eq!(eye.yaw, 0.0);
    }

    #[test]
    fn a_strafe_sweeps_the_lens_corners_and_a_teleport_cuts() {
        // The camera centre slides past the outer edge. The near plane
        // crosses the fin between the two otherwise clear frames.
        let fin = Geometry::new(&[Poly {
            verts: vec![
                [-1.82, 0.2, 0.6], [-1.76, 0.2, 0.6],
                [-1.76, 0.2, 0.9], [-1.82, 0.2, 0.9],
            ],
            normal: [0.0, -1.0, 0.0],
        }]);
        let eye = body_eye([0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        let mut space = Clearance { lens: test_lens(eye), clear: &|a, b| fin.clear(a, b) };
        let first = frame_rider(chase(eye, 1.0), eye, 1.0);
        assert!(space.fits(first));
        let last = placed(space.lens, first);
        let mut next = first;
        next.position[1] = 0.4;
        space.lens.position[1] = 0.4;
        assert!(space.fits(next));
        assert!(segment(first.position, next.position, space.clear));
        assert!(!space.travel(last, next));
        next.position[1] = frame_scene::blend::MAX_MOVE + 1.0;
        assert!(space.travel(last, next));
    }

    #[test]
    fn the_boom_comes_in_at_once_and_eases_back_out() {
        let mut b = Boom::new();
        assert_eq!(b.share(), 0.0);
        // Out of first person, at EASE_OUT a second.
        let a = b.step(1.0, 0.1);
        assert!((a - EASE_OUT * 0.1).abs() < 1e-6);
        for _ in 0..100 {
            b.step(1.0, 1.0 / 60.0);
        }
        assert_eq!(b.share(), 1.0);
        // A wall: in on the frame.
        assert_eq!(b.step(0.3, 1.0 / 60.0), 0.3);
        // Gone: out slowly, never past the goal.
        let next = b.step(1.0, 1.0 / 60.0);
        assert!(next > 0.3 && next < 0.4);
        // A long frame is a quarter of a second at most.
        let mut b = Boom::new();
        assert!((b.step(1.0, 60.0) - EASE_OUT * 0.25).abs() < 1e-6);
        // Not numbers: where it was.
        let was = b.share();
        assert_eq!(b.step(f32::NAN, 0.1), was);
        assert_eq!(b.step(1.0, f32::NAN), was);
    }

    #[test]
    fn a_trick_drops_the_camera_back_and_a_landing_knocks_it_down() {
        let mut s = Sample {
            style: pogo::Style::Unsc,
            phase: crate::pogo::Phase::Ride,
            mounted: 1.0,
            compress: 0.0,
            flare: 0.0,
            tuck: 1.0,
            squash: -1.0,
            lean: 0.0,
            trick: None,
        };
        // A stretch knocks nothing.
        assert_eq!(Feel::of(&s), Feel::STILL);
        s.squash = 1.0;
        assert_eq!(Feel::of(&s).dip, DIP);
        s.trick = Some((Trick::Backflip, 0.5));
        assert_eq!(Feel::of(&s).reach, MAX_REACH);
        s.trick = Some((Trick::NoHander, 0.5));
        let small = Feel::of(&s).reach;
        assert!(1.0 < small && small < MAX_REACH);
        s.mounted = 0.0;
        assert_eq!(Feel::of(&s), Feel::STILL);

        let mut k = Kick::new();
        let goal = Feel {
            reach: MAX_REACH,
            dip: DIP,
            ..Feel::STILL
        };
        let a = k.step(goal, 0.1);
        assert_eq!(a.dip, DIP);
        assert!((a.reach - 1.0 - REACH_RATE * 0.1).abs() < 1e-6);
        for _ in 0..60 {
            k.step(goal, 1.0 / 60.0);
        }
        assert!((k.now.reach - MAX_REACH).abs() < 1e-6);
        // Back up and in at their own rates.
        let b = k.step(Feel::STILL, 0.1);
        assert!((b.dip - (DIP - DIP_RECOVER * 0.1)).abs() < 1e-6);
        assert!((b.reach - (MAX_REACH - REACH_RATE * 0.1)).abs() < 1e-6);
        // Not numbers: where it was.
        let bad = Feel {
            reach: f32::NAN,
            dip: f32::NAN,
            orbit: f32::NAN,
        };
        assert_eq!(k.step(bad, 0.1), b);
    }

    /// Measure the signed travel of the rendered boom. Summing short
    /// arcs catches both a rewind on exit and a sweep that stops short.
    fn check_turn(samples: impl Iterator<Item = Sample>, side: f32) {
        let eye = Pose {
            position: [0.0, 0.0, EYE],
            yaw: 3.1,
            pitch: 0.47,
        };
        let mut kick = Kick::new();
        let mut previous = eye.yaw;
        let mut total = 0.0;
        for sample in samples {
            let goal = Feel::of(&sample);
            let mut slow = kick;
            let feel = kick.step(goal, 1.0 / TICK_RATE);
            assert_eq!(kick.step(goal, 0.0), feel, "paused draw");
            assert_eq!(slow.step(goal, 0.25).orbit, feel.orbit, "slow capture");
            let (turned, room) = orbit_view(eye, feel.orbit, |_| MAX_REACH);
            let booms = feel.reach.min(room);
            let view = frame_rider(back(turned, booms, 0.0), turned, booms);
            let heading = (-view.position[1]).atan2(-view.position[0]);
            let delta = heading - previous;
            let step = side * delta.sin().atan2(delta.cos());
            assert!((-1e-5..0.4).contains(&step), "{step} at {sample:?}");
            previous = heading;
            total += step;

            // Project the tip, feet and helmet into a 50° vertical lens.
            let (forward, up) = view.axes();
            for z in [-0.06, 0.1, 0.83] {
                let v = [-view.position[0], -view.position[1], z - view.position[2]];
                let dot = |a: Vec3| a[0] * v[0] + a[1] * v[1] + a[2] * v[2];
                assert!(dot(up).abs() < dot(forward) * 25.0_f32.to_radians().tan());
            }
        }
        assert_eq!(kick.now.orbit, 0.0);
        assert!((total - TAU).abs() < 1e-4, "travelled {total}");
    }

    #[test]
    fn a_live_bounce_completes_one_turn_even_on_a_short_flight() {
        use crate::pogo::{Bounce, Rider, RiderTick};
        use crate::superbounce_assist::GRAVITY;

        for (charge, side, apex) in [(1, 1.0, 0.46), (5, 1.0, 1.0), (8, -1.0, 1.0)] {
            let mut rider = Rider::new();
            let launch = RiderTick {
                style: pogo::Style::Unsc,
                airborne: true,
                vz: GRAVITY * apex,
                bounce: Some(Bounce { chain: 1, monster: false }),
            };
            // Each verdict adds one cell. The measured launch earns the last one.
            for _ in 1..charge {
                rider.step(Some(&launch));
            }
            let samples = (0..60).map(|tick| {
                let input = RiderTick {
                    vz: GRAVITY * (apex - tick as f32 / TICK_RATE),
                    bounce: if tick == 0 { launch.bounce } else { None },
                    ..launch
                };
                rider.step(Some(&input)).sample.unwrap()
            });
            check_turn(samples, side);
        }
    }

    #[test]
    fn pogo_test_on_the_ground_runs_the_same_full_orbit_for_every_trick() {
        use crate::pogo::{Rider, RiderTick};

        let input = RiderTick {
            style: pogo::Style::Unsc,
            airborne: false,
            vz: 0.0,
            bounce: None,
        };
        for trick in Trick::ALL {
            let mut rider = Rider::new();
            rider.force(trick);
            let samples = (0..=60).map(|_| {
                let sample = rider.step(Some(&input)).sample.unwrap();
                assert_eq!(sample.phase, Phase::Carried);
                sample
            });
            let side = match trick {
                Trick::FrontFlip | Trick::ThreeSixty | Trick::Flair => -1.0,
                _ => 1.0,
            };
            check_turn(samples, side);
        }
    }

    #[test]
    fn the_orbit_faces_the_rider_and_checks_the_side_wall_at_the_drawn_angle() {
        let eye = body_eye([0.0; 3], [1.0, 0.0, 0.0]).unwrap();
        let angle = TAU * 0.25;
        let side = Geometry::new(&[Poly {
            verts: vec![[-2.0, -0.5, -1.0], [2.0, -0.5, -1.0],
                        [2.0, -0.5, 4.0], [-2.0, -0.5, 4.0]],
            normal: [0.0, 1.0, 0.0],
        }]);
        let wall = |a, b| side.clear(a, b);
        assert_eq!(pull_in(eye.position, offset(0.0, 0.0), &wall), 1.0);
        let orbit = |clear: &dyn Fn(Vec3, Vec3) -> bool| {
            let space = Clearance { lens: test_lens(eye), clear };
            orbit_view(eye, angle, |pivot| {
                limit(MAX_REACH, |n| space.fits(frame_rider(back(pivot, n, 0.0), pivot, n)))
            })
        };
        let (turned, room) = orbit(&wall);
        assert!(room > 0.0 && room < 1.0);
        assert!(turned.pitch < 0.0, "lift beside the wall");
        let view = frame_rider(back(turned, room, 0.0), turned, room);
        for z in [-0.06, 0.1, 0.83] {
            let pitch = (z - view.position[2]).atan2(-view.position[1]);
            assert!((pitch - view.pitch).abs() < 25.0_f32.to_radians());
        }
        let z = EYE + 0.1;
        let lid = Geometry::new(&[Poly {
            verts: vec![[-2.0, -2.0, z], [-2.0, 2.0, z], [2.0, 2.0, z], [2.0, -2.0, z]],
            normal: [0.0, 0.0, -1.0],
        }]);
        let ceiling = |from, to| wall(from, to) && lid.clear(from, to);
        let (low, short) = orbit(&ceiling);
        assert_eq!(low.pitch, 0.0);
        assert!(short < room && ceiling(eye.position, back(low, short, 0.0).position));
        assert!((-0.5..-0.3).contains(&view.position[1]));
        let (sy, cy) = view.yaw.sin_cos();
        assert!((view.position[0] * sy - view.position[1] * cy).abs() < 1e-6);
        assert_eq!(eye.yaw, 0.0);
        assert_eq!(orbit_view(eye, angle, |_| 0.0).1, 0.0);
        let up = Pose { pitch: crate::spectator_view::PITCH_LIMIT, ..eye };
        let (turned, _) = orbit_view(up, angle, |_| MAX_REACH);
        assert_eq!(turned.yaw, angle);
        assert!(turned.pitch.abs() < 0.02);
    }

    #[test]
    fn the_knock_takes_only_the_height_over_the_eye() {
        let eye = Pose {
            position: [0.0, 0.0, 1.0],
            yaw: 0.0,
            pitch: 0.0,
        };
        let z = |dip| back(eye, 1.0, dip).position[2];
        assert!((z(0.0) - z(DIP) - DIP).abs() < 1e-6);
        assert_eq!(z(100.0), 1.0);
        // Looking up, the camera is under the eye already: left there.
        let up = Pose { pitch: 1.0, ..eye };
        assert_eq!(back(up, 1.0, DIP), back(up, 1.0, 0.0));
        // Past the longest boom: the longest.
        assert_eq!(back(eye, 9.0, 0.0), back(eye, MAX_REACH, 0.0));
    }

    /// A player's view at `at`, looking along +X from (1, 2, 3).
    fn player_view(guest: &mut FakeGuest, at: u32, player: u32) {
        let mut record = blank_view();
        record[8..12].copy_from_slice(&player.to_le_bytes());
        let camera = 0x0c;
        for (i, v) in [1.0f32, 2.0, 3.0, 1.0, 0.0, 0.0].into_iter().enumerate() {
            record[camera + 4 * i..camera + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        guest.put(at, &record);
    }

    #[test]
    fn the_eye_is_the_one_players_view() {
        let mut guest = FakeGuest::new();
        player_view(&mut guest, 0x2000, 0);
        player_view(&mut guest, 0x3000, 1);
        player_view(&mut guest, 0x4000, u32::MAX);
        let Some(Eye::View(e)) = eye(&guest, &[0x2000], None) else {
            panic!("one player's view");
        };
        assert_eq!(e.position, [1.0, 2.0, 3.0]);
        assert_eq!((e.yaw, e.pitch), (0.0, 0.0));
        // The view wins over the body when it reads.
        let body = body_eye([9.0, 9.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(matches!(eye(&guest, &[0x2000], body), Some(Eye::View(_))));
        // Split screen, and no view at all.
        assert!(eye(&guest, &[0x2000, 0x3000], body).is_none());
        assert!(eye(&guest, &[], body).is_none());
        // A view another host camera made playerless.
        assert!(eye(&guest, &[0x4000], body).is_none());
        // Addresses the guest does not hold.
        assert!(eye(&guest, &[0x9000], None).is_none());
        assert!(eye(&guest, &[u32::MAX - 4], None).is_none());
    }

    /// A player's view at `at` whose camera does not read: `forward` as
    /// given, `fov` the vertical lens.
    fn broken_view(guest: &mut FakeGuest, at: u32, forward: [f32; 3], fov: f32) {
        let mut record = blank_view();
        record[8..12].copy_from_slice(&0u32.to_le_bytes());
        let camera = 0x0c;
        for (i, v) in [1.0f32, 2.0, 3.0].into_iter().chain(forward).enumerate() {
            record[camera + 4 * i..camera + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        record[camera + 0x28..camera + 0x2c].copy_from_slice(&fov.to_le_bytes());
        guest.put(at, &record);
    }

    #[test]
    fn a_view_that_is_not_a_camera_gives_the_bodys_eye() {
        let body = body_eye([4.0, 5.0, 1.0], [0.0, 1.0, 0.0]).expect("a body");
        assert_eq!(body.position, [4.0, 5.0, 1.0 + EYE]);
        assert!((body.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        for (forward, fov) in [
            // No aim, an aim not a number, no lens, a lens not a number.
            ([0.0; 3], 1.0),
            ([f32::NAN, 0.0, 0.0], 1.0),
            ([1.0, 0.0, 0.0], 0.0),
            ([1.0, 0.0, 0.0], f32::NAN),
        ] {
            let mut guest = FakeGuest::new();
            broken_view(&mut guest, 0x2000, forward, fov);
            assert_eq!(
                eye(&guest, &[0x2000], Some(body)),
                Some(Eye::Body(body)),
                "{forward:?} {fov}"
            );
            // With no body either: the game's own view, as it is.
            assert_eq!(eye(&guest, &[0x2000], None), None);
        }
        // A body with no aim, or not a number, gives none.
        assert!(body_eye([0.0; 3], [0.0; 3]).is_none());
        assert!(body_eye([f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn the_chase_record_is_the_host_cameras_record_for_its_pose() {
        // The pogo hook and a host camera (Theater's, the agent's spawn
        // view) hand the same pose to the one writer: the records match
        // apart from the chase view keeping its HUD owner, with the player's lens and viewport
        // kept and the camera behind and above the eye.
        const STACK: u32 = 0x1000;
        const VIEW: u32 = 0x2000;
        const POGO: u32 = 0x5000;
        const HOST: u32 = 0x6000;
        let mut guest = FakeGuest::new();
        player_view(&mut guest, VIEW, 0);
        guest.map(POGO, 2 * VIEW_STRIDE).map(HOST, VIEW_STRIDE);
        guest.map(VIEW + VIEW_STRIDE, VIEW_STRIDE).put_u32(VIEW + VIEW_STRIDE, 1);
        let pose = chase(eye(&guest, &[VIEW], None).unwrap().pose(), 1.0);
        let record = |guest: &mut FakeGuest, scratch: u32, give: Pose| {
            guest
                .put_u32(STACK, crate::spectator_view::WORLD_VIEW_RETURN)
                .put_u32(STACK + 12, VIEW);
            assert!(crate::spectator_view::replace_world_view(
                guest,
                STACK,
                1,
                scratch,
                |_, _| Some((give, None)),
            ));
            let mut out = [0u8; VIEW_STRIDE as usize];
            GuestMemory::read(&*guest, scratch, &mut out).unwrap();
            out
        };
        let mut views = hooks::render_rows::Records { base: VIEW, count: 2 };
        assert!(draw_chase_view(&mut guest, &mut views, POGO, |_, _| Some(pose)));
        assert_eq!(views.base, POGO);
        assert_eq!(views.count, 2);
        assert_eq!(GuestMemory::u32(&guest, POGO + VIEW_STRIDE).unwrap(), 1);
        let mut pogo = [0u8; VIEW_STRIDE as usize];
        GuestMemory::read(&guest, POGO, &mut pogo).unwrap();
        let host = record(&mut guest, HOST, pose);
        assert_eq!(&pogo[12..], &host[12..]);
        assert_eq!(&host[8..12], &u32::MAX.to_le_bytes());
        let mut retail = [0u8; VIEW_STRIDE as usize];
        GuestMemory::read(&guest, VIEW, &mut retail).unwrap();
        let f = |r: &[u8], at: usize| f32::from_le_bytes(r[at..at + 4].try_into().unwrap());
        assert_eq!(&pogo[8..12], &0u32.to_le_bytes(), "keeps the player HUD");
        for camera in [0x0c, 0x80] {
            // Behind (the eye looks along +X) and above.
            assert!(f(&pogo, camera) < f(&retail, 0x0c), "behind");
            assert!(f(&pogo, camera + 8) > f(&retail, 0x0c + 8), "above");
            // The aim: forward +X, up +Z, both unit.
            assert_eq!(
                [f(&pogo, camera + 0x0c), f(&pogo, camera + 0x10), f(&pogo, camera + 0x14)],
                [1.0, 0.0, 0.0]
            );
            assert_eq!(
                [f(&pogo, camera + 0x18), f(&pogo, camera + 0x1c), f(&pogo, camera + 0x20)],
                [0.0, 0.0, 1.0]
            );
            // The lens and the viewport are the player's.
            assert_eq!(&pogo[camera + 0x28..camera + 0x40], &retail[camera + 0x28..camera + 0x40]);
            // A clip range in front of the camera.
            let (near, far) = (f(&pogo, camera + 0x40), f(&pogo, camera + 0x44));
            assert!(near > 0.0 && far > near, "{near} {far}");
        }
        assert!(
            (0..VIEW_STRIDE as usize / 4)
                .filter(|i| !(3..3 + 0x74 / 4).contains(i) && !(0x80 / 4..0x80 / 4 + 0x74 / 4).contains(i))
                .all(|i| pogo[4 * i..4 * i + 4] == retail[4 * i..4 * i + 4]),
            "outside the cameras, the record is the player's"
        );
    }

    #[test]
    fn the_first_person_draw_is_left_out_only_under_the_chase_camera() {
        // `hides_first_person` reads the statics the tick test drives;
        // its truth table is checked here by setting them directly.
        let _guard = STATICS.lock().unwrap_or_else(|e| e.into_inner());
        for (on, drawn, hidden) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, true, true),
        ] {
            ON.store(on, Ordering::Relaxed);
            if !drawn && DRAWN.load(Ordering::Relaxed) {
                // The next chase starts at the eye after another host,
                // split screen or a failed private record write.
                *lock(&MOTION) = Motion::new();
            }
            DRAWN.store(drawn, Ordering::Relaxed);
            assert_eq!(hides_first_person(), hidden, "on {on} drawn {drawn}");
        }
        reset();
        assert!(!hides_first_person());
    }

    /// Held by every test of the statics, so none interleave.
    static STATICS: Mutex<()> = Mutex::new(());

    #[test]
    fn the_draw_uses_the_live_eye_and_lens_even_when_the_tick_looked_elsewhere() {
        use engine::view_records::{FAR, NEAR};

        let _guard = STATICS.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        let mut guest = FakeGuest::new();
        player_view(&mut guest, 0x2000, 0);
        guest.put_f32(NEAR, 0.08).put_f32(FAR, 200.0);
        let level = wall(0.5, [1.0, 3.0], [2.0, 4.0]);
        let clear = |a, b| level.clear(a, b);
        on_tick(true, Some([1.0, 2.0, 0.0]), Some([0.0, 1.0, 0.0]), &clear);
        assert_eq!(view().room, 1.0);
        *lock(&MOTION) = extended();
        let pose = resolve_with(&guest, &[0x2000], &clear).unwrap();
        assert!(pose.position[0] > 0.5 && pose.position[0] < 0.55);
        assert_eq!(pose.yaw, 0.0);
        assert_eq!(lock(&MOTION).last.unwrap().near, 0.08);
        assert_eq!(view().room, view().share);

        // No new tick. Turning toward clear space must be immediate,
        // but recovery has no time budget yet.
        let share = view().share;
        broken_view(&mut guest, 0x3000, [0.0, 1.0, 0.0], 1.0);
        let side = resolve_with(&guest, &[0x3000], &clear).unwrap();
        assert!((side.yaw - TAU * 0.25).abs() < 1e-6);
        assert_eq!(view().share, share);

        // With no safe boom leave a usable player view alone, including
        // its controls. Only an unreadable view needs the body fallback.
        assert_eq!(resolve_with(&guest, &[0x3000], &|_, _| false), None);
        assert_eq!(view().share, 0.0);
        assert_eq!(view().fallback_frames, 0);
        broken_view(&mut guest, 0x3000, [0.0; 3], 1.0);
        let body = resolve_with(&guest, &[0x3000], &|_, _| false).unwrap();
        assert_eq!(body.position, [1.0, 2.0, EYE]);
        assert_eq!(view().fallback_frames, 1);
        assert!(lock(&MOTION).last.is_none());
        reset();
    }

    #[test]
    fn the_tick_turns_the_camera_on_and_the_frame_pulls_it_back() {
        let _guard = STATICS.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        assert!(!view().on);
        on_tick(true, Some([0.0; 3]), Some([1.0, 0.0, 0.0]), &|_, to| {
            to[0] > -0.5
        });
        let v = view();
        assert!(v.on);
        assert!(v.room < 1.0 && v.room >= NEAREST);
        // No body to test from: the whole boom.
        on_tick(true, None, None, &|_, _| false);
        assert_eq!(view().room, 1.0);

        // Repeated draws without another rider tick hold the same pose.
        let mut guest = FakeGuest::new();
        player_view(&mut guest, 0x2000, 0);
        let resolve_open = |guest: &FakeGuest, views: &[u32]| resolve_with(guest, views, &|_, _| true);
        let first = resolve_open(&guest, &[0x2000]).expect("one player's view");
        assert_eq!(resolve_open(&guest, &[0x2000]), Some(first));
        on_tick(true, None, None, &|_, _| true);
        let next = resolve_open(&guest, &[0x2000]).unwrap();
        assert!(next.position[0] < first.position[0], "behind: {:?}", next.position);
        assert!(next.position[2] > 3.0, "and above");
        assert_eq!(next.position[1], 2.0);
        assert!(view().share > 0.0);

        // A view that does not read: the body's eye of the last tick,
        // counted.
        on_tick(true, Some([10.0, 0.0, 0.0]), Some([1.0, 0.0, 0.0]), &|_, _| true);
        broken_view(&mut guest, 0x3000, [0.0; 3], 1.0);
        let fell_back = resolve_open(&guest, &[0x3000]).expect("the body's eye");
        assert!(fell_back.position[0] < 10.0 && fell_back.position[2] > EYE);
        assert_eq!(view().fallback_frames, 1);
        // A view that reads is not counted.
        resolve_open(&guest, &[0x2000]).unwrap();
        assert_eq!(view().fallback_frames, 1);

        // The stick put away: back to the eye for the next time.
        on_tick(false, None, None, &|_, _| true);
        // No body any more: a view that does not read is the game's.
        assert!(resolve_open(&guest, &[0x3000]).is_none());
        assert!(!view().on);
        assert_eq!(view().share, 0.0);
        reset();
    }
}
