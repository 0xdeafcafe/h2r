//! Halo 3's airborne mode, jump, landing classes and dead mode
//! (docs/rewrites/h3-bipeds.md, "Modes"), read from the disassembly
//! (docs/rewrites/notes/2026-12-06-h3-bipeds-air-and-dead.md).
//!
//! | Piece | Address |
//! |---|---|
//! | airborne update (the tick counter, the build and the commit) | `0x82385fa0` |
//! | the airborne branch of the velocity solve | `0x820e7a38` (`0x820e7b58..0x820e7c3c`) |
//! | the jump gate, the launch | `0x82385110`, `0x82384e48` |
//! | the landing classes | `0x82385230` |
//! | leaving the ground | `0x82385420` |
//! | gravity scale | `0x823463c0`, the build `0x8236df68` (`0x8236e240..0x8236e254`) |
//! | dead update's counters, the falling test | `0x82388e48`, `0x82389ea0` |
//!
//! Single precision, one rounding per operation as Xenon's FPU does it: a
//! `mul_add` is a site the disassembly fuses (decision 4a), each with its
//! operands in the same order; a plain `*` or `-` next to one is its own
//! `fmuls` or `fsubs`.
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use sim_objects::steps::Motion;
use sim_tags::generated::Bipd;

use crate::ground::{self, DT, Limited, Numbers, Vec3};
use crate::state::LandingKind;

/// The tick rate the update reads from the game time (`*(r13 + 0xbc) + 4`,
/// a halfword), as a float.
pub const TICKS_PER_SECOND: f32 = 30.0;
/// Added before a seconds-to-ticks truncation (`0x82022dc0`).
pub const ROUNDING: f32 = 0.5;
/// A player's jump cooldown, seconds (`0x82022518`); 9 ticks.
pub const JUMP_COOLDOWN: f32 = 0.3;
/// The time since a jump after which the next may launch, seconds
/// (`0x8202908c`).
pub const JUMP_ARM: f32 = 0.16;
/// The ground contact lost for this long, seconds, makes a biped airborne
/// (`0x82035d3c`); `airborne_reaction_time_scale` scales it. The dead
/// body's contact and loose tests use it too.
pub const LEAVE_GROUND: f32 = 0.18;
/// A dead body in contact forgets its loose ticks after this long, seconds
/// (`0x82028f08`); [`JUMP_COOLDOWN`] when the motor's byte `+0x18` is 1.
pub const DEAD_CONTACT: f32 = 0.066;
/// The counters stop at this (`0x7f`).
pub const COUNT_MAX: u16 = 127;

/// `trunc(ticks_per_second × seconds + 0.5)`, one fused multiply-add then
/// `fctiwz` (`0x82385110`, `0x82385420`, `0x82389468`, `0x82389ea0`).
pub fn ticks_of(seconds: f32) -> i32 {
    TICKS_PER_SECOND.mul_add(seconds, ROUNDING) as i32
}

/// A counter one tick on: the byte counters of the motor add one while
/// below `0x7f`.
pub fn count(t: u16) -> u16 {
    if t < COUNT_MAX { t + 1 } else { t }
}

/// The numbers of one biped the airborne, jump and landing code reads: the
/// `bipd`'s Halo 3 fields ([`AirNumbers::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AirNumbers {
    /// `bipd +0x318`.
    pub jump_velocity: f32,
    /// `+0x31c`, `+0x320`.
    pub soft_landing_time: f32,
    pub hard_landing_time: f32,
    /// `+0x324`, `+0x328`, `+0x32c`: a speed under the first is no landing,
    /// from the second a hard one, and the third is the hard one's top.
    pub soft_landing_velocity: f32,
    pub hard_landing_velocity: f32,
    pub maximum_hard_landing_velocity: f32,
    /// `+0x404`: scales [`LEAVE_GROUND`] when above 0.
    pub airborne_reaction_time_scale: f32,
    /// `+0x40c`: the biped's gravity, 1 when not above 0.
    pub gravity_scale: f32,
}

impl AirNumbers {
    /// The numbers from the `bipd` record (the retail fields the converter
    /// fills, and the extension).
    pub fn of(b: &Bipd) -> Self {
        AirNumbers {
            jump_velocity: b.jump_velocity,
            soft_landing_time: b.maximum_soft_landing_time,
            hard_landing_time: b.maximum_hard_landing_time,
            soft_landing_velocity: b.minimum_soft_landing_velocity,
            hard_landing_velocity: b.minimum_hard_landing_velocity,
            maximum_hard_landing_velocity: b.maximum_hard_landing_velocity,
            airborne_reaction_time_scale: b.airborne_reaction_time_scale,
            gravity_scale: b.gravity_scale,
        }
    }
}

/// The gravity scale of a non-player biped (`0x823463c0`): 1, the `bipd`'s
/// `gravity_scale` when above 0, times the object's own scale (`+0x6a8`)
/// when above 0.
pub fn gravity_scale(biped: f32, object: f32) -> f32 {
    let mut s = 1.0;
    if biped > 0.0 {
        s = biped;
    }
    if object > 0.0 {
        s *= object;
    }
    s
}

/// The gravity the build hands the velocity solve (`0x8236e254`,
/// `fmuls`): the world's gravity times the scale. A player's scale is its
/// traits' gravity (`0x820f0748`, the host's); any other biped's is
/// [`gravity_scale`] when the build asks for it (the airborne update
/// does, `0x82385fa0`), and 1 when it does not.
pub fn gravity(world: f32, scale: f32) -> f32 {
    scale * world
}

/// The airborne branch of the velocity solve (`0x820e7b58..0x820e7c3c`):
/// the animation's forward and left motion `a` (per second) turned by the
/// forward vector and scaled by `speed`, less the velocity, is the wanted
/// change of the horizontal velocity; with the brake flag the wanted change
/// also takes away any upward speed. The change is cut to `air_acceleration`
/// (the acceleration limit `0x822b19f8`), added to the velocity, and gravity
/// falls off the vertical part by `dt × gravity` (one fused operation).
/// There is no moving-ground cap in the air (`0x820e81e4` skips it).
pub fn solve(m: &Motion, a: Vec3, speed: f32, gravity: f32) -> Vec3 {
    let v = m.velocity;
    let (fx, fy) = (m.forward[0], m.forward[1]);
    let bx = fx.mul_add(a[0], -(fy * a[1]));
    let by = a[1].mul_add(fx, fy * a[0]);
    let up = -v[2];
    let want = [speed * bx - v[0], speed * by - v[1], if m.brake && up < 0.0 { up } else { 0.0 }];
    let Limited { change, .. } = ground::limit(want, v, m.air_acceleration, m.brake);
    let z = v[2] + change[2];
    [v[0] + change[0], v[1] + change[1], (-DT).mul_add(gravity, z)]
}

/// The animation's wanted motion in the air, per second: zero while the
/// unit's airborne bit is set (`0x820e1a74` skips the animation velocity),
/// the root motion's otherwise.
pub fn animation_velocity(m: &Motion) -> Vec3 {
    if m.unit_airborne { [0.0; 3] } else { ground::animation_velocity(m) }
}

/// Why an airborne tick is not ported.
pub const NO_GRAVITY: &str = "the host gives the Halo 3 airborne step no gravity (docs/rewrites/h3-bipeds.md, slice 7)";

/// One tick of the airborne mode on `m`: the solve, then the crouch step
/// the move's evaluation `0x8210b210` takes (`0x8236e968`, the same one the
/// ground mode takes). `gravity` is the final gravity of the build
/// ([`gravity`]), which the host fills in `m.gravity`.
pub fn tick(n: &Numbers, m: &mut Motion) -> Result<(), &'static str> {
    let g = m.gravity.ok_or(NO_GRAVITY)?;
    // The build stores the animation velocity already times the speed
    // scale (`0x820e1aa0..0x820e1ac8`), and the solve times it again
    // (`0x820e7b98`).
    let speed = ground::speed_scale(m);
    let a = animation_velocity(m).map(|c| c * speed);
    let v = solve(m, a, speed, g);
    m.crouch += ground::crouch_step(n, m.crouch, m.crouch_held);
    m.velocity = v;
    Ok(())
}

/// Whether a jump may launch (`0x82385110`): the ticks since the last
/// jump (the motor's byte `+0x1e`) count one up to `0x7f`; with the jump
/// held, a player not under its cooldown (the object's byte `+0x491`
/// below [`ticks_of`]`(`[`JUMP_COOLDOWN`]`)`, 9) and more than [`JUMP_ARM`]
/// seconds since the last launch may launch. On a launch the caller sets
/// the cooldown to that tick count and `since_jump` to 0 ([`launch`]).
pub fn jump_gate(since_jump: &mut u16, held: bool, player_cooldown: Option<i8>) -> bool {
    *since_jump = count(*since_jump);
    if !held {
        return false;
    }
    if let Some(c) = player_cooldown {
        if i32::from(c) >= ticks_of(JUMP_COOLDOWN) {
            return false;
        }
    }
    DT * f32::from(*since_jump as u8) > JUMP_ARM
}

/// A player's jump penalty (`0x82384f1c..0x82384f30`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JumpPenalty {
    /// The object's stun term (`+0x390`) and the globals' penalty
    /// (`matg player_information +0x38`).
    pub stun: f32,
    pub penalty: f32,
}

/// A player's jump hook (`0x82516748`, taken when the object's player
/// handle `+0x16c` is set): it returns true whatever it did, so a jump is
/// never refused; when the player's state asks for an assisted jump it
/// replaces the velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JumpHook {
    pub assist: Option<Vec3>,
}

/// What the launch reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JumpInput {
    pub velocity: Vec3,
    /// The object's up vector (`+0x6c`).
    pub up: Vec3,
    /// The velocity of the ground object under the feet at the object's
    /// position (`0x8209ff18`); `None` when no ground object holds it up.
    pub ground_velocity: Option<Vec3>,
    /// Set for an object with a player (`+0x17c`).
    pub penalty: Option<JumpPenalty>,
    /// Set for an object with a player handle (`+0x16c`).
    pub hook: Option<JumpHook>,
}

/// The jump launch (`0x82384e48`): the velocity the object takes. The
/// caller has checked the launch runs (the motor's halfword `+0x20` is not
/// 1 and the physics mode byte `+0x4c2` is not 6: `0x82384e9c..0x82384eb0`)
/// and then sets `since_jump` to 0 and calls the jump events.
///
/// With a ground velocity the upward speed is measured against it. The
/// upward speed `d = up . (v - ground)` below the jump velocity `jv`
/// (a penalised `jv` is `(1 - penalty * stun) * jump_velocity`, fused) is
/// lifted to `jv`: `v + up * (jv - d)`, each component a fused
/// multiply-add on the object's own velocity. A hooked jump may be
/// replaced by the hook's velocity and then carries the ground's velocity;
/// an object without a hook does neither.
pub fn launch(n: &AirNumbers, j: &JumpInput) -> Vec3 {
    let mut jv = n.jump_velocity;
    if let Some(p) = j.penalty {
        jv *= (-p.penalty).mul_add(p.stun, 1.0);
    }
    let (velocity, up) = (j.velocity, j.up);
    let rel = match j.ground_velocity {
        Some(g) => [velocity[0] - g[0], velocity[1] - g[1], velocity[2] - g[2]],
        None => velocity,
    };
    let d = up[0].mul_add(rel[0], up[2].mul_add(rel[2], up[1] * rel[1]));
    let mut v = velocity;
    if !(d >= jv) {
        let k = jv - d;
        v = [up[0].mul_add(k, v[0]), up[1].mul_add(k, v[1]), up[2].mul_add(k, v[2])];
    }
    if let Some(h) = j.hook {
        if let Some(a) = h.assist {
            v = a;
        }
        if let Some(g) = j.ground_velocity {
            v = [v[0] + g[0], v[1] + g[1], v[2] + g[2]];
        }
    }
    v
}

/// What the landing does with the biped's motor (`motor +0x20`, `+0x22`,
/// `+0x23`, `+0x34`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandingMotor {
    /// The landing's length in ticks, at most 127.
    pub ticks: u8,
    /// `dt × speed`.
    pub impact: f32,
}

/// A landing (`0x82385230`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub kind: LandingKind,
    /// The motor takes it; `None` when the class has no range (the
    /// velocity bounds equal), when only the damage response runs.
    pub motor: Option<LandingMotor>,
    /// The landing was forced: the object's flag `+0x448` bit 1 is cleared.
    pub clears_forced: bool,
}

/// The landing a downward speed `v` makes (`0x82385230`), or `None` for no
/// landing (an unforced speed under the soft velocity, or not above 0).
/// Forced, the landing is hard with the top hard speed; otherwise hard from
/// the hard velocity (`x = v`) and soft below (`x = v - soft`). The class's
/// range is the span of its velocities; the fraction of the range
/// `x / range`, held to 0..1, times the class's longest time, in ticks (one
/// multiply, one fused multiply-add with 0.5, truncated, at most 127), is
/// the landing's length. The class also names the damage response the
/// caller applies (`matg falling_damage`: `hard_landing_damage` or
/// `soft_landing_damage`, `0x8223e4b8`), and that runs before the range
/// test.
pub fn land(n: &AirNumbers, v: f32, forced: bool) -> Option<Landing> {
    let (kind, time, x, range) = if forced {
        (LandingKind::Hard, n.hard_landing_time, n.maximum_hard_landing_velocity, n.maximum_hard_landing_velocity - n.hard_landing_velocity)
    } else {
        if v < n.soft_landing_velocity || v <= 0.0 {
            return None;
        }
        if v < n.hard_landing_velocity {
            (LandingKind::Soft, n.soft_landing_time, v - n.soft_landing_velocity, n.hard_landing_velocity - n.soft_landing_velocity)
        } else {
            (LandingKind::Hard, n.hard_landing_time, v, n.maximum_hard_landing_velocity - n.hard_landing_velocity)
        }
    };
    if range <= 0.0 {
        return Some(Landing { kind, motor: None, clears_forced: forced });
    }
    let f = x / range;
    let f = if f > 0.0 { if f < 1.0 { f } else { 1.0 } } else { 0.0 };
    let ticks = (TICKS_PER_SECOND * time).mul_add(f, ROUNDING) as i32;
    let ticks = ticks.min(i32::from(COUNT_MAX)) as u8;
    Some(Landing { kind, motor: Some(LandingMotor { ticks, impact: DT * v }), clears_forced: forced })
}

/// What the ground mode's leave-the-ground test reads (`0x82385420`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaveGround {
    /// The ticks the biped has been without ground contact (the motor's
    /// byte `+0x1d`, counted by the ground update while the contact flag
    /// `+0x4c0` bit 1 is set).
    pub no_ground_ticks: i8,
    /// That flag this tick: the move found no ground.
    pub no_ground: bool,
    /// The object's flag `+0xac` bit 9, for which the object's velocity is
    /// a fixed one (`0x8209cb80`).
    pub fixed_velocity: bool,
    /// The physics mode byte `+0x4c2` is 1.
    pub physics_ground: bool,
}

/// Whether the ground mode makes the biped airborne (`0x82385420`): the
/// ground has been missing for [`LEAVE_GROUND`] seconds, times
/// `airborne_reaction_time_scale` when that is above 0 (one multiply), in
/// ticks ([`ticks_of`]).
pub fn leaves_ground(n: &AirNumbers, l: &LeaveGround) -> bool {
    let mut seconds = LEAVE_GROUND;
    if n.airborne_reaction_time_scale > 0.0 {
        seconds = n.airborne_reaction_time_scale * seconds;
    }
    if l.fixed_velocity || !l.no_ground {
        return false;
    }
    i32::from(l.no_ground_ticks) >= ticks_of(seconds) && l.physics_ground
}

/// A dead biped's two counters (the motor's bytes `+0xc`, `+0xd`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeadTimers {
    /// The ticks the body has been without contact.
    pub no_contact: u16,
    /// The ticks the body has been in contact.
    pub contact: u16,
}

impl DeadTimers {
    /// The dead update's counters one tick on (`0x82388e48..0x82388f28`):
    /// in contact the contact counter counts and, from [`DEAD_CONTACT`]
    /// seconds ([`JUMP_COOLDOWN`] in the motor's state 1), forgets the
    /// no-contact ticks; without contact the no-contact counter counts and,
    /// from [`LEAVE_GROUND`] seconds, forgets the contact ticks.
    pub fn tick(&mut self, in_contact: bool, state_one: bool) {
        if in_contact {
            let seconds = if state_one { JUMP_COOLDOWN } else { DEAD_CONTACT };
            self.contact = count(self.contact);
            if ticks_of(seconds) <= i32::from(self.contact) {
                self.no_contact = 0;
            }
        } else {
            self.no_contact = count(self.no_contact);
            if ticks_of(LEAVE_GROUND) <= i32::from(self.no_contact) {
                self.contact = 0;
            }
        }
    }

    /// Whether the body is falling (`0x82389ea0`, the build's gravity-scale
    /// flag): its velocity is not a fixed one, it has been without contact
    /// for [`LEAVE_GROUND`] seconds and it has no parent.
    pub fn falling(&self, fixed_velocity: bool, has_parent: bool) -> bool {
        !fixed_velocity && i32::from(self.no_contact) >= ticks_of(LEAVE_GROUND) && !has_parent
    }
}
