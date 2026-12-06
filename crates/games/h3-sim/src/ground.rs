//! Halo 3's ground mode (docs/rewrites/h3-bipeds.md, "Modes"): the maths of
//! the ground update `0x82384920` and its callees, from the research note
//! (docs/rewrites/notes/2026-12-06-h3-bipeds-research.md, "Ground step",
//! "Crouch", "Fused operations").
//!
//! Single precision, one rounding per operation as Xenon's FPU does it.
//! Where the XEX fuses a multiply and an add (`fmadds`, `fnmsubs`;
//! decision 4a) the port calls `f32::mul_add` with the operands in the
//! same order; each such site is marked **fused**. The note counts the
//! fused operations of each function but not which operations they are:
//! where a site is placed by the count and the shape of the formula, not
//! read from the disassembly, it says **S** (docs/rewrites/h3-bipeds.md,
//! "Not verified").
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use sim_objects::steps::Motion;
use sim_tags::generated::Bipd;

/// One tick, seconds (the sim runs at 30 Hz).
pub const DT: f32 = 1.0 / 30.0;
/// Root motion per frame to per second (`0x8202af7c`).
pub const ROOT_MOTION_TO_SECOND: f32 = 30.0;
/// The ground acceleration (`0x82000a1c`).
pub const ACCELERATION: f32 = 4.8;
/// The adhesion push as a fraction of the speed.
pub const PUSH_RATE: f32 = 0.4545;
/// The adhesion push's bounds, standing then crouched.
pub const PUSH_STANDING: (f32, f32) = (0.24, 0.468);
pub const PUSH_CROUCHED: (f32, f32) = (0.12, 0.234);
/// The braking boost of the acceleration limit: it starts above this
/// wanted change, grows by `REVERSE_RATE` per unit to a factor of 1, and
/// adds `dt × factor² × REVERSE_BOOST` to the cap.
pub const REVERSE_FLOOR: f32 = 0.8;
pub const REVERSE_RATE: f32 = 0.238;
pub const REVERSE_BOOST: f32 = 20.0;

pub type Vec3 = [f32; 3];

/// The numbers of one biped the ground mode reads: the `bipd`'s Halo 3
/// fields ([`Numbers::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    pub moving_turning_speed: f32,
    pub stationary_turning_threshold: f32,
    pub crouch_transition_velocity: f32,
    pub downhill_velocity_scale: f32,
    pub uphill_velocity_scale: f32,
    /// The slope scale's four breakpoints as the vertical component of a
    /// unit direction: the downhill cutoff and falloff are negative.
    pub downhill_cutoff: f32,
    pub downhill_falloff: f32,
    pub uphill_falloff: f32,
    pub uphill_cutoff: f32,
    /// `ground_adhesion_velocity_scale`; no scaling when 0.
    pub adhesion_scale: f32,
    /// `climb_inflection_angle`; the ground step bends the direction on steep
    /// ground by it, which is not ported, so a biped that sets it is a gap.
    pub climb_inflection_angle: f32,
}

impl Numbers {
    /// The ground mode's numbers from the `bipd` record (the retail fields
    /// the converter fills, and the extension).
    pub fn of(b: &Bipd) -> Self {
        Numbers {
            moving_turning_speed: b.moving_turning_speed,
            stationary_turning_threshold: b.stationary_turning_threshold,
            crouch_transition_velocity: b.crouch_transition_velocity,
            downhill_velocity_scale: b.downhill_velocity_scale,
            uphill_velocity_scale: b.uphill_velocity_scale,
            downhill_cutoff: b.negative_sine_downhill_cutoff_angle,
            downhill_falloff: b.negative_sine_downhill_falloff_angle,
            uphill_falloff: b.sine_uphill_falloff_angle,
            uphill_cutoff: b.sine_uphill_cutoff_angle,
            adhesion_scale: b.ground_adhesion_velocity_scale,
            climb_inflection_angle: b.climb_inflection_angle,
        }
    }
}

/// `a · b`: a product, then two fused multiply-adds (**fused**, **S** in
/// the order).
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[2].mul_add(b[2], a[1].mul_add(b[1], a[0] * b[0]))
}

/// `|a|`.
pub fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

/// `up × forward`: the object's left.
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The root motion of the object's frame (forward, left, up) in the world:
/// `forward·x + (up × forward)·y + up·z` (note, "Ground step"; **fused**,
/// **S** in the order).
pub fn root_motion_world(root: Vec3, forward: Vec3, up: Vec3) -> Vec3 {
    let left = cross(up, forward);
    let c = |i: usize| up[i].mul_add(root[2], left[i].mul_add(root[1], forward[i] * root[0]));
    [c(0), c(1), c(2)]
}

/// The full-speed factor the input record's speed scale multiplies in
/// (`0x8236dda0`, **fused**, **S** in the site): `(multiplier − 1) × ramp +
/// traits`. The retail multiplier is 1, so the ramp adds nothing.
pub fn full_speed(multiplier: f32, ramp: f32, traits: f32) -> f32 {
    (multiplier - 1.0).mul_add(ramp, traits)
}

/// The input record's speed scale: a player's biped takes
/// `(1 − penalty × stun) × full_speed` (`fnmsubs`, **fused**, as the jump's
/// is; **S** that this site shares it), any other 1.
pub fn speed_scale(m: &Motion) -> f32 {
    if m.player { (-m.stun_penalty).mul_add(m.stun, 1.0) * m.full_speed } else { 1.0 }
}

/// The animation's wanted velocity: its root motion, in the world, × 30 ×
/// the speed scale (note, "Input record": `+0x154..+0x15c`).
pub fn animation_velocity(m: &Motion) -> Vec3 {
    let w = root_motion_world(m.root_motion, m.forward, m.up);
    let k = speed_scale(m);
    w.map(|c| c * ROOT_MOTION_TO_SECOND * k)
}

/// `x` bent from `a` to `b` by `t`: `a + t (b − a)` (**fused**, **S**).
fn blend(a: f32, b: f32, t: f32) -> f32 {
    t.mul_add(b - a, a)
}

/// The slope scale of a direction whose vertical component is `z` (note,
/// "Ground step"; **S** in the compare order, `0x820e7f60..0x820e7ff0`):
/// the downhill scale beyond the downhill cutoff, a blend to 1 at the
/// downhill falloff, 1 between the falloffs, a blend to the uphill scale
/// from the uphill falloff to its cutoff, the uphill scale beyond.
pub fn slope_scale(n: &Numbers, z: f32) -> f32 {
    if z <= n.downhill_cutoff {
        n.downhill_velocity_scale
    } else if z < n.downhill_falloff {
        let t = (z - n.downhill_cutoff) / (n.downhill_falloff - n.downhill_cutoff);
        blend(n.downhill_velocity_scale, 1.0, t)
    } else if z <= n.uphill_falloff {
        1.0
    } else if z < n.uphill_cutoff {
        let t = (z - n.uphill_falloff) / (n.uphill_cutoff - n.uphill_falloff);
        blend(1.0, n.uphill_velocity_scale, t)
    } else {
        n.uphill_velocity_scale
    }
}

/// `limit(want, accel)` (`0x822b19f8`, 3 fused: the length's two and the
/// boost): the change `want` cut to `dt × accel`, with a braking boost when
/// it reverses the velocity `v` and is larger than [`REVERSE_FLOOR`].
pub fn limit(want: Vec3, v: Vec3, accel: f32) -> Vec3 {
    let m = length(want);
    let mut cap = DT * accel;
    let reversing = dot(want, v) < 0.0;
    if reversing && m > REVERSE_FLOOR {
        let f = ((m - REVERSE_FLOOR) * REVERSE_RATE).min(1.0);
        cap = (DT * f * f).mul_add(REVERSE_BOOST, cap);
    }
    if m <= cap { want } else { want.map(|c| c * cap / m) }
}

/// The adhesion push: `clamp(|v| × 0.4545 × hi, lo, hi)`, scaled by
/// `ground_adhesion_velocity_scale` when that is above 0 (note, "Ground
/// step"). Crouched uses the halved bounds.
pub fn push(speed: f32, crouched: bool, adhesion_scale: f32) -> f32 {
    let (lo, hi) = if crouched { PUSH_CROUCHED } else { PUSH_STANDING };
    let p = (speed * PUSH_RATE * hi).clamp(lo, hi);
    if adhesion_scale > 0.0 { p * adhesion_scale } else { p }
}

/// The ground solve (`0x820e7a38`, on the ground branch): the animation's
/// wanted velocity `a`, projected on the ground plane of the unit
/// `normal`, scaled by the slope, reached from the velocity `v` (relative
/// to the ground) within the acceleration, then pressed into the ground by
/// the adhesion push unless the biped just jumped. Returns the new
/// relative velocity.
pub fn solve(n: &Numbers, a: Vec3, v: Vec3, normal: Vec3, crouched: bool, jumped: bool) -> Vec3 {
    let along = dot(a, normal);
    // a − normal (a · normal): fused.
    let p = [0, 1, 2].map(|i| (-along).mul_add(normal[i], a[i]));
    let pl = length(p);
    let al = length(a);
    // The wanted direction and speed; nothing is wanted without animation.
    let (d, s) = if pl > 0.0 && al > 0.0 {
        let d = p.map(|c| c / pl);
        (d, al * slope_scale(n, d[2]))
    } else {
        ([0.0; 3], 0.0)
    };
    // `d · s − v` (**fused**, **S** that the site is this one).
    let delta = [0, 1, 2].map(|i| d[i].mul_add(s, -v[i]));
    let mut dv = limit(delta, v, ACCELERATION);
    if !jumped {
        let k = push(length(v), crouched, n.adhesion_scale);
        dv = [0, 1, 2].map(|i| (-k).mul_add(normal[i], dv[i]));
    }
    [v[0] + dv[0], v[1] + dv[1], v[2] + dv[2]]
}

/// `crouch_step` (`0x8236e968`): the change of the crouch fraction `c` in
/// one tick, `dt × crouch_transition_velocity` at most, to full when
/// crouch is held and to none when not.
pub fn crouch_step(n: &Numbers, c: f32, held: bool) -> f32 {
    let step = DT * n.crouch_transition_velocity;
    if held { step.min(1.0 - c) } else { -step.min(c) }
}

/// `x` wrapped to `[-pi, pi]`.
pub fn wrap(x: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    x - tau * (x / tau).round()
}

/// Turning (`0x82383248`; **S**: the note gives the bound, not the
/// function's fused steps): the facing turns toward the wanted facing by
/// at most `dt × moving_turning_speed`; a biped that is not moving turns in
/// place only when the wanted facing is further than the stationary
/// threshold.
pub fn turn(n: &Numbers, facing: f32, wanted: f32, moving: bool) -> f32 {
    let delta = wrap(wanted - facing);
    if !moving && delta.abs() <= n.stationary_turning_threshold {
        return facing;
    }
    let most = (DT * n.moving_turning_speed).max(0.0);
    wrap(facing + delta.clamp(-most, most))
}

/// One tick of the ground mode on `m`: crouch, turning, then the velocity.
/// The motion has a ground contact (the caller checked).
pub fn tick(n: &Numbers, m: &mut Motion, normal: Vec3) {
    m.crouch += crouch_step(n, m.crouch, m.crouch_held);
    m.facing = turn(n, m.facing, m.wanted_facing, m.moving);
    let a = animation_velocity(m);
    let rel = [0, 1, 2].map(|i| m.velocity[i] - m.ground_velocity[i]);
    let v = solve(n, a, rel, normal, m.crouch_held, m.jumped);
    m.velocity = [0, 1, 2].map(|i| v[i] + m.ground_velocity[i]);
}
