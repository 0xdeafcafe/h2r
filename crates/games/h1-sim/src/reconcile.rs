//! The hand-off between the Halo 1 step and the host's rigid body
//! (docs/games/h1/physics.md, "Havok interplay").
//!
//! Halo 1 keeps its own pose (the centre of mass, per-tick velocities,
//! [`Pose`]); the host keeps the model's origin and velocities a second.
//! Each tick:
//!
//! | Step | Here |
//! |---|---|
//! | reconcile | [`reconcile`]: the host's body against the target the step handed it last tick; within [`POSITION`] and [`FACING`] the Halo 1 pose stays exact, otherwise the host's is adopted (a collision moved it) and the rest bit cleared |
//! | step | `crate::vehicle::step` on the Halo 1 pose |
//! | hand-off | [`hand_off`]: the new pose as the host's origin, and the velocities that carry the host's body from where it is to it in one tick |
//!
//! The origin is the centre of mass moved by the centre of mass negated
//! through the body's frame, as `0x81900` places the model
//! ([`Frame::new`]).

use h1_contract::physics::phys::Phys;
use sim_objects::steps::Body;

use crate::physics::frame::Frame;
use crate::physics::integrate::object_flag;
use crate::physics::matrix::Matrix;
use crate::physics::{Pose, ld, st};

/// Halo 1's ticks a second: its velocities are per tick, the host's per
/// second.
pub const TICKS: f32 = 30.0;

/// How far (each axis, world units) the host's origin may be from the
/// target and the Halo 1 pose still stand: a tick of the host's gravity
/// (about 0.005) is inside it, a contact's push is not.
pub const POSITION: f32 = 1.0 / 64.0;

/// The least dot of the host's forward and up with the target's for the
/// Halo 1 pose to stand (about 1.1 degrees).
pub const FACING: f32 = 0.9998;

/// What [`reconcile`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reconciled {
    /// The object had no Halo 1 pose: it took the host's.
    First,
    /// The host's body is where the step left it: the Halo 1 pose stands.
    Kept,
    /// The host moved the body: its pose was adopted and the rest bit
    /// cleared.
    Adopted,
}

/// `up x forward`, as `0x81900` builds the left vector.
fn left(forward: [f32; 3], up: [f32; 3]) -> [f32; 3] {
    let (f, u) = (forward.map(ld), up.map(ld));
    [st(u[1] * f[2] - u[2] * f[1]), st(f[0] * u[2] - f[2] * u[0]), st(f[1] * u[0] - f[0] * u[1])]
}

/// The model's origin of a Halo 1 pose: its position for an object with
/// no `phys`.
pub fn origin(pose: &Pose, phys: Option<&Phys>) -> [f32; 3] {
    match phys {
        Some(p) => Frame::new(0, pose, p).matrix.position,
        None => pose.position,
    }
}

/// The Halo 1 pose of the host's body: the centre of mass through the
/// body's frame, the velocities a tick.
pub fn pose_of(body: &Body, phys: Option<&Phys>) -> Pose {
    let l = left(body.forward, body.up);
    let m = Matrix {
        scale: 1.0,
        rotation: [
            body.forward[0],
            body.forward[1],
            body.forward[2],
            l[0],
            l[1],
            l[2],
            body.up[0],
            body.up[1],
            body.up[2],
        ],
        position: body.position,
    };
    let position = match phys {
        Some(p) => m.transform(p.center_of_mass),
        None => body.position,
    };
    Pose {
        position,
        velocity: body.velocity.map(|v| v / TICKS),
        forward: body.forward,
        up: body.up,
        angular: body.angular.map(|v| v / TICKS),
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Whether the host's body is where `target` put it.
pub fn holds(target: &Pose, body: &Body, phys: Option<&Phys>) -> bool {
    let o = origin(target, phys);
    let near = (0..3).all(|i| (o[i] - body.position[i]).abs() <= POSITION);
    near && dot(target.forward, body.forward) >= FACING && dot(target.up, body.up) >= FACING
}

/// What the reconcile found at the head of a vehicle's last ticks: how many
/// ticks the Halo 1 pose stood and how many the host's was adopted, and the
/// gap of the last tick (the host's origin less the target's, `None` for a
/// first tick). A diagnostic read by handle ([`noted`]; the `h1` report of
/// the agent API) to tell a host body that fights the step from one that
/// follows it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Noted {
    pub kept: u32,
    pub adopted: u32,
    pub last: Option<Reconciled>,
    pub gap: [f32; 3],
    /// What the physics entry's rest test (`0x821b6`) saw on the last
    /// tick the entry ran.
    pub rest: Rest,
    /// The driver's throttle (forward, left) the last tick's step read.
    pub throttle: [f32; 2],
    /// The vehicle's speed ramp words the step read: `vehi +0x2f8`,
    /// `+0x2fc`, `+0x300`, `+0x304` (forward and reverse maximum, the
    /// acceleration, the deceleration). A ramp whose deceleration is 0
    /// never leaves 0 (`0x80c10`).
    pub speed_words: [f32; 4],
}

/// The inputs of the rest test of `0x81b90` (`object_flags`): the vehicle
/// is at rest only when every point is slow, three or more are on the
/// ground, none is on a foreign surface, and the velocity, angular
/// velocity and their tick's changes are small. A diagnostic: the squares
/// are the test's own (`REST_VELOCITY` and `REST_ANGULAR` bound `v2` and
/// `w2`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rest {
    pub points: u32,
    pub slow: u32,
    pub ground: u32,
    pub foreign: u32,
    pub hover: u32,
    pub v2: f32,
    pub w2: f32,
}

/// Notes the speed words the step read for `handle`.
pub fn note_words(handle: u32, words: [f32; 4]) {
    with_notes(|t| t.entry(handle).or_default().speed_words = words);
}

/// Notes the throttle the step read for `handle`.
pub fn note_throttle(handle: u32, throttle: [f32; 2]) {
    with_notes(|t| t.entry(handle).or_default().throttle = throttle);
}

/// Notes the rest test's inputs for `handle` (`Pieces`' records and the
/// pose the entry left).
pub fn note_rest(handle: u32, rest: Rest) {
    with_notes(|t| t.entry(handle).or_default().rest = rest);
}

/// The map epoch the table holds, and the notes by handle.
static NOTES: std::sync::Mutex<(u64, std::collections::BTreeMap<u32, Noted>)> =
    std::sync::Mutex::new((0, std::collections::BTreeMap::new()));

fn with_notes<R>(f: impl FnOnce(&mut std::collections::BTreeMap<u32, Noted>) -> R) -> R {
    let mut t = NOTES.lock().unwrap_or_else(|e| e.into_inner());
    let epoch = sim_world::map_epoch();
    if t.0 != epoch {
        t.1.clear();
        t.0 = epoch;
    }
    f(&mut t.1)
}

/// Notes what [`reconcile`] did for `handle`, with the gap it found.
pub fn note(handle: u32, did: Reconciled, gap: Option<[f32; 3]>) {
    with_notes(|t| {
        let n = t.entry(handle).or_default();
        match did {
            Reconciled::Kept => n.kept += 1,
            Reconciled::Adopted => n.adopted += 1,
            Reconciled::First => {}
        }
        n.last = Some(did);
        n.gap = gap.unwrap_or([0.0; 3]);
    });
}

pub(crate) fn remove(handle: u32) {
    with_notes(|t| t.remove(&handle));
}

/// `handle`'s notes this map, if it has run a tick.
pub fn noted(handle: u32) -> Option<Noted> {
    with_notes(|t| t.get(&handle).copied())
}

/// The host's origin less the target's origin: how far the host's body is
/// from where the last step left it.
pub fn gap(target: &Pose, body: &Body, phys: Option<&Phys>) -> [f32; 3] {
    let o = origin(target, phys);
    std::array::from_fn(|i| body.position[i] - o[i])
}

/// Squares the Halo 1 pose with the host's body at the head of a tick.
pub fn reconcile(pose: &mut Option<Pose>, flags: &mut u32, body: &Body, phys: Option<&Phys>) -> Reconciled {
    match pose {
        None => {
            *pose = Some(pose_of(body, phys));
            Reconciled::First
        }
        Some(p) if holds(p, body, phys) => Reconciled::Kept,
        Some(_) => {
            *pose = Some(pose_of(body, phys));
            *flags &= !object_flag::REST;
            Reconciled::Adopted
        }
    }
}

/// The body the host is handed for `target`: its origin and axes, and the
/// velocities a second that move the host's body from `head` (where it is
/// now) to it in one tick. The small-angle
/// approximation would give sin(angle) per tick. Havok normalises
/// q + dt/2 * omega * q (motion_solve::integrate_velocity), so the
/// inverse is 2 tan(angle/2) about the relative rotation axis.
pub fn hand_off(head: &Body, target: &Pose, phys: Option<&Phys>) -> Body {
    let position = origin(target, phys);
    // Havok advances the centre, then subtracts the rotated local centre
    // to recover the origin (sim_havok::motion_solve). The converted
    // rigid body carries the same local centre as the source phys.
    // Feeding it the change in origin would count a bank twice.
    let centre = pose_of(head, phys).position;
    let velocity = std::array::from_fn(|i| (target.position[i] - centre[i]) * TICKS);
    let h = [head.forward, left(head.forward, head.up), head.up];
    let t = [target.forward, left(target.forward, target.up), target.up];
    // trace = 1 + 2 cos(angle), sum of crosses = 2 sin(angle) * axis.
    // The inverse is singular at a half turn. A discontinuous host turn
    // is adopted by reconcile before this hand-off.
    let trace = dot(h[0], t[0]) + dot(h[1], t[1]) + dot(h[2], t[2]);
    let scale = 2.0 * TICKS / (1.0 + trace).max(f32::EPSILON);
    let mut angular = [0f32; 3];
    for (a, b) in h.iter().zip(&t) {
        let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        for i in 0..3 {
            angular[i] += c[i] * scale;
        }
    }
    Body { position, forward: target.forward, up: target.up, velocity, angular, attached: head.attached }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(position: [f32; 3]) -> Body {
        Body { position, forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], velocity: [3.0, 0.0, -6.0], angular: [0.0, 0.0, 1.5], attached: false }
    }

    /// A `phys` whose centre of mass is `com`; the frame reads nothing else.
    fn phys(com: [f32; 3]) -> Phys {
        Phys {
            radius: -1.0,
            moment_scale: 1.0,
            mass: 20.0,
            center_of_mass: com,
            density: 1.0,
            gravity_scale: 1.0,
            ground_friction: 0.2,
            ground_depth: 0.02,
            ground_damp_fraction: 0.05,
            ground_normal_k1: 0.7,
            ground_normal_k0: 0.5,
            water_friction: 0.05,
            water_depth: 0.25,
            water_density: 1.0,
            air_friction: 0.005,
            moments: [1.0; 3],
            inertial_matrices: Vec::new(),
            powered: Vec::new(),
            points: Vec::new(),
        }
    }

    #[test]
    fn the_notes_count_what_the_reconcile_did_and_keep_the_last_gap() {
        let h = 0xe9_0001;
        assert_eq!(noted(h), None);
        note(h, Reconciled::First, None);
        note(h, Reconciled::Kept, Some([0.0, 0.0, -0.004]));
        note(h, Reconciled::Adopted, Some([0.0, 0.0, 0.2]));
        assert_eq!(
            noted(h),
            Some(Noted { kept: 1, adopted: 1, last: Some(Reconciled::Adopted), gap: [0.0, 0.0, 0.2], rest: Rest::default(), throttle: [0.0; 2], speed_words: [0.0; 4] })
        );
        let rest = Rest { points: 4, slow: 4, ground: 3, foreign: 0, hover: 0, v2: 1e-6, w2: 0.0 };
        note_rest(h, rest);
        assert_eq!(noted(h).unwrap().rest, rest);
        note(h, Reconciled::Kept, None);
        assert_eq!(noted(h).unwrap().rest, rest, "the reconcile's note keeps the rest test's");
        let b = body([1.0, 2.0, 3.0]);
        let mut target = pose_of(&b, None);
        target.position[2] += 0.25;
        assert_eq!(gap(&target, &b, None), [0.0, 0.0, -0.25]);
    }

    #[test]
    fn the_first_tick_takes_the_hosts_body_at_the_centre_of_mass() {
        let p = phys([0.5, 0.0, 0.25]);
        let mut pose = None;
        let mut flags = object_flag::REST;
        let b = body([1.0, 2.0, 3.0]);
        assert_eq!(reconcile(&mut pose, &mut flags, &b, Some(&p)), Reconciled::First);
        let pose = pose.unwrap();
        assert_eq!(pose.position, [1.5, 2.0, 3.25]);
        assert_eq!(pose.velocity, [0.1, 0.0, -0.2]);
        assert_eq!(pose.angular, [0.0, 0.0, 0.05]);
        assert_eq!(origin(&pose, Some(&p)), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_body_within_the_tolerance_keeps_the_halo_1_pose() {
        let p = phys([0.5, 0.0, 0.25]);
        let mut b = body([1.0, 2.0, 3.0]);
        let target = pose_of(&b, Some(&p));
        let mut kept = Some(Pose { velocity: [0.25, 0.0, 0.0], ..target });
        b.position[2] -= 0.005;
        let mut flags = object_flag::REST;
        assert_eq!(reconcile(&mut kept, &mut flags, &b, Some(&p)), Reconciled::Kept);
        assert_eq!(kept.unwrap().velocity, [0.25, 0.0, 0.0]);
        assert_eq!(flags, object_flag::REST);
    }

    #[test]
    fn a_body_the_host_moved_is_adopted_and_woken() {
        let mut b = body([1.0, 2.0, 3.0]);
        let target = pose_of(&b, None);
        let mut pose = Some(target);
        b.position[0] += 0.5;
        let mut flags = object_flag::REST | object_flag::GROUND;
        assert_eq!(reconcile(&mut pose, &mut flags, &b, None), Reconciled::Adopted);
        assert_eq!(pose.unwrap().position, [1.5, 2.0, 3.0]);
        assert_eq!(flags, object_flag::GROUND);

        // A turn past the facing tolerance is adopted too.
        let mut b = body([1.0, 2.0, 3.0]);
        let mut pose = Some(pose_of(&b, None));
        b.forward = [0.99, 0.141, 0.0];
        assert_eq!(reconcile(&mut pose, &mut flags, &b, None), Reconciled::Adopted);
    }

    #[test]
    fn the_hand_off_moves_the_body_to_the_target_in_a_tick() {
        let head = body([1.0, 2.0, 3.0]);
        let mut target = pose_of(&head, None);
        target.position = [1.1, 2.0, 2.9];
        // A small turn about z: forward leans toward +y.
        let a: f32 = 0.01;
        target.forward = [a.cos(), a.sin(), 0.0];
        let out = hand_off(&head, &target, None);
        assert_eq!(out.position, [1.1, 2.0, 2.9]);
        assert!((out.velocity[0] - 3.0).abs() < 1e-4 && (out.velocity[2] + 3.0).abs() < 1e-4);
        // About z at 0.01 a tick: 0.3 a second.
        assert!(out.angular[0].abs() < 1e-5 && out.angular[1].abs() < 1e-5);
        assert!((out.angular[2] - a * TICKS).abs() < 1e-3, "{:?}", out.angular);
        assert_eq!(out.forward, target.forward);
    }

    #[test]
    fn righting_rate_reaches_the_target_after_havok_normalises_the_quaternion() {
        let head = body([0.0; 3]);
        for angle in [-0.6_f32, 0.3, 0.6] {
            let target = Pose { up: [0.0, -angle.sin(), angle.cos()], ..pose_of(&head, None) };
            let out = hand_off(&head, &target, None);
            let half = out.angular[0] / (2.0 * TICKS);
            let up = [0.0, -2.0 * half / (1.0 + half * half), (1.0 - half * half) / (1.0 + half * half)];
            assert!((up[1] - target.up[1]).abs() < 1e-6);
            assert!((up[2] - target.up[2]).abs() < 1e-6);
            assert!(holds(&target, &Body { up, ..out }, None));
        }
    }

    #[test]
    fn banking_about_an_offset_centre_does_not_add_linear_velocity() {
        let head = body([1.0, 2.0, 3.0]);
        let p = phys([0.0, 0.0, 2.0]);
        let mut target = pose_of(&head, Some(&p));
        let angle = 0.01f32;
        target.up = [0.0, -angle.sin(), angle.cos()];
        let out = hand_off(&head, &target, Some(&p));
        // At this offset even a small turn moves the origin farther
        // than the threshold for adopting a collision response.
        assert!((out.position[1] - head.position[1]).abs() > POSITION);
        assert_eq!(out.velocity, [0.0; 3]);
        assert!((out.angular[0] - angle * TICKS).abs() < 1e-4);
        target.position[0] += 0.25;
        assert_eq!(hand_off(&head, &target, Some(&p)).velocity, [7.5, 0.0, 0.0]);
    }

    #[test]
    fn a_still_target_hands_off_no_motion() {
        let head = body([1.0, 2.0, 3.0]);
        let p = phys([0.5, 0.0, 0.25]);
        let target = pose_of(&head, Some(&p));
        let out = hand_off(&head, &target, Some(&p));
        assert_eq!(out.position, head.position);
        assert_eq!(out.velocity, [0.0; 3]);
        assert_eq!(out.angular, [0.0; 3]);
    }
}
