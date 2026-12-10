//! Halo 3's ground mode (docs/games/h3/bipeds.md, "Modes"): the ground
//! solve `0x820e7a38` with its callees (the acceleration limit
//! `0x822b19f8`, the normaliser `0x8209b308`), the speed scale in the
//! input builder `0x8236df68` and the crouch step `0x8236e968`, read from
//! the disassembly (docs/games/h3/notes/2026-12-06-h3-bipeds-research.md,
//! "Ground step").
//!
//! Single precision, one rounding per operation as Xenon's FPU does it.
//! Every `mul_add` is a site the disassembly fuses (`fmadds`, `fmsubs`,
//! `fnmadds`, `fnmsubs`; decision 4a) with its operands in the same
//! order; every plain `*` and `-` next to one is a separate `fmuls` or
//! `fsubs`.
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use sim_objects::steps::{GroundCarry, Motion};
use sim_tags::generated::Bipd;

/// One tick, seconds (the sim runs at 30 Hz).
pub const DT: f32 = 1.0 / 30.0;
/// Root motion per frame to per second (`0x8202af7c`, read at `0x822faf30`
/// with the animation's playback rate `+0x14`: `rate × 30`; the blend weight
/// `w / 8192` is in `0x820e1da0`, `0x820e6368`, not here).
pub const ROOT_MOTION_TO_SECOND: f32 = 30.0;
/// The ground acceleration (`0x82000a1c`, the input's `+0x160`).
pub const ACCELERATION: f32 = 4.8;
/// A length below this is not a direction (`0x8202490c`, `0.0001`).
pub const MINIMUM_LENGTH: f32 = 0.0001;
/// The ground whose normal's vertical part is not above this is the
/// steep case (`0x8203aa78`, `0.001`), which the port does not do.
pub const STEEP_NORMAL: f32 = 0.001;
/// The adhesion push as a fraction of the speed (`0x82000a54`).
pub const PUSH_RATE: f32 = 0.4545;
/// The adhesion push's bounds, standing then crouched (`0x820328e8`,
/// `0x820328e4`; `0x820328e0`, `0x820328dc`).
pub const PUSH_STANDING: (f32, f32) = (0.24, 0.468);
pub const PUSH_CROUCHED: (f32, f32) = (0.12, 0.234);
/// The braking boost of the acceleration limit: it starts above this
/// change (`0x82022510`), grows by `REVERSE_RATE` per unit (`0x82058948`)
/// to a factor of 1, and adds `f² × REVERSE_BOOST × dt` (`0x82032900`)
/// to the cap.
pub const REVERSE_FLOOR: f32 = 0.8;
pub const REVERSE_RATE: f32 = 0.238;
pub const REVERSE_BOOST: f32 = 20.0;

pub type Vec3 = [f32; 3];

/// The numbers of one biped the ground mode reads: the `bipd`'s Halo 3
/// fields ([`Numbers::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    pub crouch_transition_velocity: f32,
    pub downhill_velocity_scale: f32,
    pub uphill_velocity_scale: f32,
    /// The slope scale's breakpoints as the vertical part of a unit
    /// direction (`bipd +0x3f0`, `+0x3f8`, `+0x3fc`): the downhill one is
    /// negative. The solve never reads the downhill cutoff (`+0x3f4`).
    pub downhill_falloff: f32,
    pub uphill_falloff: f32,
    pub uphill_cutoff: f32,
    /// `ground_adhesion_velocity_scale`; no scaling when 0.
    pub adhesion_scale: f32,
}

impl Numbers {
    /// The ground mode's numbers from the `bipd` record (the retail fields
    /// the converter fills, and the extension).
    pub fn of(b: &Bipd) -> Self {
        Numbers {
            crouch_transition_velocity: b.crouch_transition_velocity,
            downhill_velocity_scale: b.downhill_velocity_scale,
            uphill_velocity_scale: b.uphill_velocity_scale,
            downhill_falloff: b.negative_sine_downhill_falloff_angle,
            uphill_falloff: b.sine_uphill_falloff_angle,
            uphill_cutoff: b.sine_uphill_cutoff_angle,
            adhesion_scale: b.ground_adhesion_velocity_scale,
        }
    }
}

/// `a · b` as the limit computes it: the vertical product, then two fused
/// multiply-adds, y then x (`0x822b1a78..0x822b1a8c`).
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0].mul_add(b[0], a[1].mul_add(b[1], a[2] * b[2]))
}

/// The squared length as the normaliser and the ground solve compute it:
/// `y²`, then fused x and z (`0x8209b310..0x8209b324`).
pub fn length_squared(a: Vec3) -> f32 {
    a[2].mul_add(a[2], a[0].mul_add(a[0], a[1] * a[1]))
}

/// `|a|`.
pub fn length(a: Vec3) -> f32 {
    length_squared(a).sqrt()
}

/// The normaliser `0x8209b308`: `a` becomes the unit vector, by the
/// reciprocal of its length, and the length is returned; a vector shorter
/// than [`MINIMUM_LENGTH`] is left as it is and 0 is returned.
pub fn normalise(a: &mut Vec3) -> f32 {
    let len = length(*a);
    if len.abs() < MINIMUM_LENGTH {
        return 0.0;
    }
    let r = 1.0 / len;
    *a = a.map(|c| c * r);
    len
}

/// The full-speed factor the input record's speed scale multiplies in
/// (`0x8236dda0`: `fmadds`): `(multiplier − 1) × ramp + traits`. The retail
/// multiplier is 1, so the ramp adds nothing.
pub fn full_speed(multiplier: f32, ramp: f32, traits: f32) -> f32 {
    (multiplier - 1.0).mul_add(ramp, traits)
}

/// The input record's speed scale (`0x8236e12c`, `fnmsubs`, then a
/// multiply): a player's biped takes `(1 − stun × penalty) × full_speed`,
/// any other 1.
pub fn speed_scale(m: &Motion) -> f32 {
    if m.player {
        (-m.stun).mul_add(m.stun_penalty, 1.0) * full_speed(m.full_speed_multiplier, m.full_speed_ramp, m.full_speed)
    } else {
        1.0
    }
}

/// The slope scale of a direction whose vertical part is `z`
/// (`0x820e7f74..0x820e7fec`): the downhill scale at or below the
/// downhill falloff; above it 1 up to the uphill falloff, a blend
/// `(scale − 1) (z − falloff) / (cutoff − falloff) + 1` (no fused
/// operation) to the uphill cutoff, the uphill scale from there.
pub fn slope_scale(n: &Numbers, z: f32) -> f32 {
    if !(z > n.downhill_falloff) {
        n.downhill_velocity_scale
    } else if z >= n.uphill_cutoff {
        n.uphill_velocity_scale
    } else if z <= n.uphill_falloff {
        1.0
    } else {
        ((n.uphill_velocity_scale - 1.0) * (z - n.uphill_falloff)) / (n.uphill_cutoff - n.uphill_falloff) + 1.0
    }
}

/// What [`limit`] did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limited {
    pub change: Vec3,
    /// The change was cut to the cap.
    pub clipped: bool,
}

/// `limit(want, v, accel, brake)` (`0x822b19f8`, 3 fused: the two of the
/// dot, the boost): `want` cut to a length of `dt × accel`, with a braking
/// boost when `brake` is set, the change opposes the velocity `v` and it is
/// longer than [`REVERSE_FLOOR`]. The cut change is the unit direction
/// times the cap.
pub fn limit(want: Vec3, v: Vec3, accel: f32, brake: bool) -> Limited {
    let mut unit = want;
    let m = normalise(&mut unit);
    let mut cap = DT * accel;
    if brake && dot(v, unit) < 0.0 && m > REVERSE_FLOOR {
        let f = ((m - REVERSE_FLOOR) * REVERSE_RATE).min(1.0);
        cap = (f * f * REVERSE_BOOST).mul_add(DT, cap);
    }
    if m <= cap { Limited { change: want, clipped: false } } else { Limited { change: unit.map(|c| c * cap), clipped: true } }
}

/// The adhesion push (`0x820e80e4..0x820e814c`): `|v| × 0.4545 × hi`
/// clamped to `lo..hi`, scaled by `ground_adhesion_velocity_scale` when
/// that is above 0. `|v|` is the sum of `vz²`, then fused `vy²` and `vx²`.
pub fn push(v: Vec3, crouching: bool, adhesion_scale: f32) -> f32 {
    let (lo, hi) = if crouching { PUSH_CROUCHED } else { PUSH_STANDING };
    let speed = v[0].mul_add(v[0], v[1].mul_add(v[1], v[2] * v[2])).sqrt();
    let p = speed * PUSH_RATE * hi;
    let p = if p > lo { p } else { lo };
    let p = if p < hi { p } else { hi };
    if adhesion_scale > 0.0 { adhesion_scale * p } else { p }
}

/// Why the ground solve is not ported for an input.
pub const STEEP: &str = "the ground normal is at or past the steep case (climb_inflection_angle); the Halo 3 ground step does not port it";

/// The unit direction the ground solve wants to move in and the speed it
/// wants along it: the animation motion `a` turned by the forward vector
/// with its vertical part set so it lies in the ground plane, and `speed`
/// times the slope scale times the length of `a`. The wanted velocity is
/// the direction times that speed.
fn heading(n: &Numbers, m: &Motion, a: Vec3, speed: f32, normal: Vec3) -> (Vec3, f32) {
    // `0x820e7dd4..`: forward × a.x − left × a.y (fused), the vertical part
    // chosen so the direction is perpendicular to the normal.
    let (fx, fy) = (m.forward[0], m.forward[1]);
    let bx = fx.mul_add(a[0], -(fy * a[1]));
    let by = a[1].mul_add(fx, fy * a[0]);
    let bz = a[2] - normal[1].mul_add(by, bx * normal[0]) / normal[2];
    let mut d = [bx, by, bz];
    normalise(&mut d);
    let mag = length_squared(a).sqrt();
    let scaled = slope_scale(n, d[2]) * mag;
    (d, speed * scaled)
}

/// The velocity the ground solve wants on flat or sloped ground with the
/// unit `normal`: [`heading`]'s direction times its speed, from the
/// motion's own animation velocity and speed scale. `None` when the ground
/// is the steep case.
pub fn desired(n: &Numbers, m: &Motion, normal: Vec3) -> Option<Vec3> {
    if !(normal[2] > STEEP_NORMAL) {
        return None;
    }
    let (d, k) = heading(n, m, animation_velocity(m), speed_scale(m), normal);
    Some(d.map(|c| c * k))
}

/// The ground solve `0x820e7a38` on the flat-ground path (the input's flag
/// bits 0 set, 2 and 6 clear; the ground normal's vertical part above
/// [`STEEP_NORMAL`]): the animation's forward and left motion `a`
/// (per second) turned by the forward vector, its vertical part set so the
/// direction lies in the ground plane, scaled by the slope and `speed`,
/// reached from the velocity within the acceleration, pressed into the
/// ground by the adhesion push, and added to the velocity.
pub fn solve(n: &Numbers, m: &Motion, a: Vec3, speed: f32, normal: Vec3) -> Result<Vec3, &'static str> {
    if !(normal[2] > STEEP_NORMAL) {
        return Err(STEEP);
    }
    let v = m.velocity;
    let (d, k) = heading(n, m, a, speed, normal);
    let want = [0, 1, 2].map(|i| d[i] * k - v[i]);
    let Limited { change: mut dv, clipped } = limit(want, v, ACCELERATION, m.brake);
    if !m.jumped {
        let p = -push(v, m.crouching, n.adhesion_scale);
        dv = [0, 1, 2].map(|i| normal[i].mul_add(p, dv[i]));
    }
    if let Some(damping) = m.lateral_damping {
        let k = 1.0 - damping;
        dv[0] *= k;
        dv[1] *= k;
    }
    if let (Some(g), true) = (m.gravity, clipped) {
        dv[2] = (-DT).mul_add(g, dv[2]);
    }
    Ok([v[0] + dv[0], v[1] + dv[1], v[2] + dv[2]])
}

/// The animation's wanted motion this tick, per second, in the object's
/// frame: the per-frame root motion × 30 (`0x822faf30`), then × the speed
/// scale, as the input builder stores it (`0x820e1aa0..0x820e1ac8`). The
/// solve multiplies by the speed scale again (`0x820e7ff4`), so a speed
/// other than 1 applies twice.
pub fn animation_velocity(m: &Motion) -> Vec3 {
    let speed = speed_scale(m);
    m.root_motion.map(|c| c * ROOT_MOTION_TO_SECOND * speed)
}

/// `crouch_step` (`0x8236e968`, no fused operation): the change of the
/// crouch fraction `c` in one tick, `dt × crouch_transition_velocity` at
/// most, to full when crouch is held and to none when not.
pub fn crouch_step(n: &Numbers, c: f32, held: bool) -> f32 {
    let step = DT * n.crouch_transition_velocity;
    if held { step.min(1.0 - c) } else { -step.min(c) }
}

/// The slack the cap's limit carries (`0x82022dc0`, `0.5`).
pub const CARRY_SLACK: f32 = 0.5;

/// The ground carry cap (`0x820e81e4`..`0x820e8340`, with `0x820e83c0`):
/// the velocity less the move's offset (`moved_to - origin`) is capped to
/// `|origin + (anchor - anchor_last)| + 0.5`, and the offset added back.
/// The length is `y²`, then fused z, then fused x (`0x820e82b0..0x820e82d4`),
/// not the normaliser's order; the cap itself is [`crate::dash::cap_speed`].
pub fn carry_cap(v: Vec3, c: &GroundCarry) -> Vec3 {
    let moved = [0, 1, 2].map(|i| c.moved_to[i] - c.origin[i]);
    let reach = [0, 1, 2].map(|i| c.origin[i] + (c.anchor[i] - c.anchor_last[i]));
    let squared = reach[0].mul_add(reach[0], reach[2].mul_add(reach[2], reach[1] * reach[1]));
    let mut rel = [0, 1, 2].map(|i| v[i] - moved[i]);
    crate::dash::cap_speed(&mut rel, squared.sqrt() + CARRY_SLACK);
    [0, 1, 2].map(|i| rel[i] + moved[i])
}

/// One tick of the ground mode on `m`: the crouch step, then the solve.
/// The motion has a ground contact with the unit `normal` (the caller
/// checked). Turning is not here: Halo 3's turning (`0x82383248`) picks the
/// pivot animations and turns a biped that turns without animating, and
/// the facing is Halo 2's (docs/games/h3/bipeds.md, "What stays Halo
/// 2's").
///
/// On moving ground the solve runs on the velocity relative to the ground
/// (the acceleration limit and the adhesion push act against what the biped
/// does on it) and the ground's velocity is added back, so a biped stood
/// still on a vehicle's roof is carried with it; the carry cap ([`carry_cap`])
/// follows when the host filled `ground_carry`.
pub fn tick(n: &Numbers, m: &mut Motion, normal: Vec3) -> Result<(), &'static str> {
    let g = m.ground_velocity;
    let mut relative = [0, 1, 2].map(|i| m.velocity[i] - g[i]);
    // Havok's contact stops what presses into the ground, so the solve starts
    // from a velocity with no part into it. The port's move cuts a pressed
    // velocity only where it meets the ground; without this the push of one
    // tick is the next tick's start and the press grows by the push each
    // tick the move does not stop it.
    let into = relative[0].mul_add(normal[0], relative[1].mul_add(normal[1], relative[2] * normal[2]));
    if into < 0.0 {
        relative = [0, 1, 2].map(|i| relative[i] - normal[i] * into);
    }
    let on_ground = Motion { velocity: relative, ..*m };
    let v = solve(n, &on_ground, animation_velocity(m), speed_scale(m), normal)?;
    let v = [0, 1, 2].map(|i| v[i] + g[i]);
    m.crouch += crouch_step(n, m.crouch, m.crouch_held);
    m.velocity = match &m.ground_carry {
        Some(c) => carry_cap(v, c),
        None => v,
    };
    Ok(())
}
