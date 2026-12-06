//! Halo 3's melee dash, the lunge (docs/rewrites/h3-bipeds.md, "Stun,
//! impulse and the lunge"; the owner's pick 6a: Halo 3's own dash, not a
//! Halo 2 stand-in), read from the disassembly
//! (docs/rewrites/notes/2026-12-06-h3-bipeds-stun-impulse-dash.md).
//!
//! The dash is physics mode 6 of the character physics: the biped's
//! velocity is steered at a target biped for a budget of ticks. Ported
//! here, each from its routine:
//!
//! | Piece | Address |
//! |---|---|
//! | the start (guards, the mode data) | `0x82346220`, with the mode switch `0x822b1610` (case 6) |
//! | the speed cap on the start velocity | `0x820e83c0` |
//! | the dash speed | `0x822f4910` |
//! | the tick budget | `0x822f5278..0x822f5290`, `0x822f5498..0x822f54b0` |
//! | the end test and the delay countdown | `0x822f5940..0x822f59a0` |
//! | the end limit on the velocity | `0x822f4ac8` |
//!
//! **Not ported, a named gap** ([`UNPORTED_STEERING`]): the target tracker
//! (`0x822f4d98`, `0x822f5008`) and the steering of the velocity at the
//! target (`0x822f5500..0x822f5940`, 29 fused operations, the arrival
//! planner). A dash does not run until they do; the start and the pieces
//! above are exact and tested, and the biped step does not enter mode 6.
//!
//! Single precision, one rounding per operation; each `mul_add` is a site
//! the disassembly fuses (decision 4a).
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use crate::ground::{DT, Vec3, length, length_squared, normalise};

/// The named gap: the tracker and the steering.
pub const UNPORTED_STEERING: &str =
    "the Halo 3 melee dash's target tracker and steering (0x822f4d98, 0x822f5500..0x822f5940) are not ported (docs/rewrites/h3-bipeds.md, slice 10)";

/// The start velocity is capped to this speed (`0x82026484`).
pub const START_SPEED: f32 = 1.5;
/// The dash ends when the target is beyond this distance (`0x82024264`).
pub const END_DISTANCE: f32 = 5.0;
/// The ticks budget is at most this (`0x822f5290`, `0x822f54b0`).
pub const MAX_TICKS: i32 = 30;
/// The dash runs this many ticks past its budget (`0x822f5978`).
pub const END_GRACE: i32 = 6;
/// The end limit lets the velocity exceed the start speed by this
/// (`0x82022510`).
pub const LIMIT_SLACK: f32 = 0.8;
/// The end limit pulls a velocity further than this from the start
/// velocity back (`0x8202b128`).
pub const LIMIT_PULL: f32 = 1.2;
/// The end limit lets the vertical speed rise this far over the start's
/// (`0x82022518`).
pub const LIMIT_RISE: f32 = 0.3;
/// The dash speed's floor (`0x8203aa78`).
pub const SPEED_FLOOR: f32 = 0.001;

/// What starting a dash needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StartIn {
    /// The object's physics mode is already the dash (`+0x4c2 == 6`).
    pub dashing: bool,
    /// The target's handle, `None` for none (`-1`).
    pub target: Option<u32>,
    /// The dashing biped's own handle.
    pub me: u32,
    /// The target is a biped (its object kind is 0).
    pub target_is_biped: bool,
    /// The caller forces the dash.
    pub forced: bool,
    /// An unforced dash starts only when `0x8236f0d0` says so (unread).
    pub allowed: bool,
    /// The target has a player (`+0x17c` is set).
    pub target_has_player: bool,
    /// The dashing biped's crouch is held (`+0x174` bit 22).
    pub crouch_held: bool,
    /// The caller's third argument, kept as the mode data's `+0x4d4`: the
    /// delay in ticks the step counts down ([`count_delay`]).
    pub delay: i32,
    /// The object's `+0x1a8..` vector, kept as the dash's origin.
    pub origin: Vec3,
    /// The object's velocity (`0x82129c18`).
    pub velocity: Vec3,
}

/// The mode data a start leaves (`+0x4c8..`; the rest is the mode switch's
/// zeroes, `0x822b1610` case 6, and the steering's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dash {
    /// Flag bit 0.
    pub forced: bool,
    /// Flag bit 1.
    pub target_player: bool,
    /// Flag bit 4: the dashing biped was not crouching.
    pub not_crouched: bool,
    pub target: u32,
    pub delay: i32,
    pub origin: Vec3,
    /// The start velocity, capped to [`START_SPEED`].
    pub velocity: Vec3,
}

/// The speed cap `0x820e83c0`: a vector longer than `max` (its squared
/// length compared with `max²`) is scaled to `max`. `true` when it was.
pub fn cap_speed(v: &mut Vec3, max: f32) -> bool {
    let squared = length_squared(*v);
    if squared > max * max {
        let k = max / squared.sqrt();
        *v = v.map(|c| c * k);
        true
    } else {
        false
    }
}

/// The start (`0x82346220`): none unless the physics mode is not the dash,
/// the target is another biped, and the dash is forced or allowed.
pub fn start(i: &StartIn) -> Option<Dash> {
    let target = i.target?;
    if i.dashing || target == i.me || !i.target_is_biped || !(i.forced || i.allowed) {
        return None;
    }
    let mut velocity = i.velocity;
    cap_speed(&mut velocity, START_SPEED);
    Some(Dash {
        forced: i.forced,
        target_player: i.target_has_player,
        not_crouched: !i.crouch_held,
        target,
        delay: i.delay,
        origin: i.origin,
        velocity,
    })
}

/// The dash speed (`0x822f4910`): `distance` to the target, the delay `n`
/// and whether the dash is forced. Unforced it starts counting a distance
/// beyond 0.1, forced beyond 0.15; a delay above 1 spreads twice that
/// excess over it. The result is `max(that, 1.5 × distance)`, floored at
/// [`SPEED_FLOOR`] and at most `12 × dt`.
pub fn speed(distance: f32, n: i32, forced: bool) -> f32 {
    let threshold = if forced { 0.15 } else { 0.1 };
    let ceiling = DT * 12.0;
    let direct = distance * 1.5;
    let mut spread = 0.0;
    if n > 1 && distance > threshold {
        spread = ((distance - threshold) * 2.0) / ((n - 1) as f32);
    }
    if direct > spread {
        spread = direct;
    }
    let floored = if spread > SPEED_FLOOR { spread } else { SPEED_FLOOR };
    if floored < ceiling { floored } else { ceiling }
}

/// The tick budget from `extra` ticks of travel: `trunc(base + extra +
/// 0.5)`, the base 2 (6 when forced), at most [`MAX_TICKS`]. The start
/// passes the tracker's second output; the refresh in the target's
/// approach passes its distance (`0x822f5498`).
pub fn tick_budget(extra: f32, forced: bool) -> i32 {
    let base = if forced { 6.0 } else { 2.0 };
    let ticks = ((base + extra) + 0.5) as i32;
    ticks.min(MAX_TICKS)
}

/// The delay's countdown (`0x822f5940`): a positive delay loses one, and
/// reaching 0 becomes -1; any other is kept.
pub fn count_delay(delay: i32) -> i32 {
    if delay > 0 {
        let left = delay - 1;
        if left == 0 { -1 } else { left }
    } else {
        delay
    }
}

/// What the end test reads (`0x822f5978..0x822f59a0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    /// The distance to the target the tracker last gave (`+0x50`).
    pub distance: f32,
    /// The steering flag (bit 2) is set.
    pub steering: bool,
    /// The arrival flag (bit 7) is set.
    pub arrived: bool,
    /// The ticks the steering still plans (`+0x58`).
    pub planned: i32,
    /// The tick budget (`+0x60`).
    pub budget: i32,
    /// The tick counter (`+0x5c`) after this tick's increment.
    pub counter: i32,
}

/// The dash ends this tick: the target is beyond [`END_DISTANCE`], the
/// steering is off, the dash arrived, nothing is planned, or the counter
/// has reached the budget plus [`END_GRACE`].
pub fn ended(p: &Progress) -> bool {
    END_DISTANCE < p.distance || !p.steering || p.arrived || p.planned < 1 || p.budget + END_GRACE <= p.counter
}

/// The end limit on the velocity (`0x822f4ac8`): `v` is cut to the start
/// velocity's length plus [`LIMIT_SLACK`]; a `v` further than
/// [`LIMIT_PULL`] from the start velocity is pulled toward it by the excess,
/// at most the part of `v` pointing away from it; the vertical speed may
/// not rise more than [`LIMIT_RISE`] over the start's. `true` when it
/// changed `v`.
pub fn limit(start: Vec3, v: &mut Vec3) -> bool {
    let mut changed = false;
    let speed = length(*v);
    let cap = length(start) + LIMIT_SLACK;
    if speed > cap {
        let k = cap / speed;
        *v = v.map(|c| c * k);
        changed = true;
    }
    let held = *v;
    let mut d = [start[0] - held[0], start[1] - held[1], start[2] - held[2]];
    let distance = normalise(&mut d);
    if distance > LIMIT_PULL {
        let excess = distance - LIMIT_PULL;
        // `-(v.y d.y + (v.x d.x + v.z d.z))`: the vertical product, a fused
        // x and a negated fused y.
        let along = -held[1].mul_add(d[1], held[0].mul_add(d[0], held[2] * d[2]));
        let pull = if along > excess { excess } else { along };
        if pull > 0.0 {
            v[0] = d[0].mul_add(pull, held[0]);
            v[1] = d[1].mul_add(pull, held[1]);
            v[2] = d[2].mul_add(pull, held[2]);
            changed = true;
        }
    }
    if v[2] - start[2] > LIMIT_RISE {
        v[2] = start[2] + LIMIT_RISE;
        return true;
    }
    changed
}
