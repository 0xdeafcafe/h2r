//! The Halo 3 biped step (docs/games/h3/bipeds.md, "How it works").
//!
//! The ground mode ([`crate::ground`]) and the airborne mode with its
//! landing ([`crate::air`]) are ported; the dead mode's velocity is the
//! physics model's, so a dead biped is unported. A ground biped whose host
//! runs a move ([`step_contacts`]) takes its ground from the contacts
//! ([`crate::contact`]) and runs the ground mode's transitions: the jump
//! and the leaving of the ground. The `biped_stun` count runs down each
//! tick and damps the ground change ([`crate::stun`]).

use sim_objects::steps::{Contacts, Motion};
use sim_tags::generated::Bipd;

use crate::air::{self, AirNumbers, JumpHook, JumpInput, JumpPenalty, LeaveGround};
use crate::contact;
use crate::ground::{self, Numbers};
use crate::state::{H3Object, LandingKind, Mode};
use crate::stun;
use crate::Step;

/// What the step does not do yet, for the caller's gap.
pub const UNPORTED: &str = "the Halo 3 biped step is not ported (docs/games/h3/bipeds.md, slices 6 to 10)";
/// The host has no motion record or `bipd` for the object.
pub const NO_MOTION: &str = "the host gives the Halo 3 step no motion record or bipd (docs/games/h3/bipeds.md, slice 6)";
/// The mode is the dead one: its velocity is the physics model's.
pub const DEAD_VELOCITY: &str = "the Halo 3 dead mode's velocity is the physics model's, not the velocity solve's (docs/games/h3/bipeds.md, slices 7 and 8)";
/// A ground biped has no ground normal: the move reported no ground
/// contact and the host holds none from an earlier tick (`Motion::ground_normal`).
pub const NO_CONTACT: &str = "the Halo 3 ground step has no ground normal: the move found no ground contact and none is kept (docs/games/h3/bipeds.md, slice 8)";

/// The ground mode begins (`0x82382e48`): the motor's landing state is
/// cleared (the halfword `+0x20` to none, the bytes `+0x22`, `+0x23` to
/// 0), and the pills touch the ground. The counters it also clears
/// (`+0x1d`, `+0x25`, and the jump timer `+0x1e`, set to 127) are the
/// ground mode's: the ground-loss count and the jump timer here, which
/// [`air::jump_gate`] and [`air::leaves_ground`] read. The airborne tick
/// count (`+0xb`) is not touched by it.
pub fn enter_ground(object: &mut H3Object) {
    object.mode = Mode::Ground;
    object.grounded = true;
    object.landing_ticks = 0;
    object.landing_kind = LandingKind::None;
    object.since_jump = air::COUNT_MAX;
    object.no_ground_ticks = 0;
}

/// The airborne mode begins (`0x82385640`): the pills no longer touch the
/// ground. The motor's animation state it also sets (`+0x4`, `+0x8`,
/// `+0xc..+0x18`) is Halo 2's animation here.
pub fn enter_airborne(object: &mut H3Object) {
    object.mode = Mode::Airborne;
    object.grounded = false;
}

/// One tick of `object` with its motion and `bipd`, the host running no
/// move for it: the ground mode runs on the ground normal in the motion
/// and none of its transitions.
pub fn step_with(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd) -> Step {
    step_mode(object, motion, bipd, None)
}

/// One tick of `object` with the contacts of the host's move. A ground
/// biped's ground is the contact [`contact::ground_contact`] chooses (its
/// normal replaces the motion's; with none chosen the motion's is kept and
/// the ground mode counts a tick without ground), and the ground mode's
/// transitions run: the landing, the jump gate and launch, the leave test.
pub fn step_contacts(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd, contacts: &Contacts) -> Step {
    step_mode(object, motion, bipd, Some(contacts))
}

/// The ground mode's tick, then its transitions in `0x82385508`'s order:
/// the landing (`0x82385230`), the jump gate (`0x82385110`) and launch
/// (`0x82384e48`), then the leave test (`0x82385420`) if no jump launched.
/// The transitions after the landing run only with contacts.
fn ground_mode(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd, contacts: Option<&Contacts>) -> Step {
    let n = Numbers::of(bipd);
    let an = AirNumbers::of(bipd);
    let mut next = *motion;
    let mut no_ground = false;
    if let Some(c) = contacts {
        match contact::ground_normal(bipd.radius, c) {
            Some(normal) => next.ground_normal = Some(normal),
            None => no_ground = true,
        }
    }
    let Some(normal) = next.ground_normal else {
        return Step::Unported(NO_CONTACT);
    };
    let mut o = *object;
    // A player's jump cooldown: the byte the object keeps (counted down in
    // [`timers`]) holds the gate shut with the host's.
    if let Some(c) = next.jump_cooldown.as_mut() {
        *c = (*c).max(o.jump_cooldown.min(i8::MAX as u8) as i8);
    }
    // The ground carry cap reads the animation velocity (the input's
    // `+0x154`) this tick and the one the motor kept on the previous tick;
    // the motor then keeps this tick's (`0x820e83c0`).
    let anchor = ground::animation_velocity(&next);
    let asked = next.ground_carry.is_some();
    if let Some(c) = next.ground_carry.as_mut() {
        if o.carry_kept && o.carry_tick == next.tick.wrapping_sub(1) {
            c.anchor = anchor;
            c.anchor_last = o.carry_anchor_bits.map(f32::from_bits);
        } else {
            next.ground_carry = None;
        }
    }
    if asked {
        o.carry_anchor_bits = anchor.map(f32::to_bits);
        o.carry_tick = next.tick;
        o.carry_kept = true;
    }
    if let Err(why) = ground::tick(&n, &mut next, normal) {
        return Step::Unported(why);
    }
    if let Some(speed) = motion.landing_speed {
        if let Some(landing) = air::land(&an, speed, motion.landing_forced) {
            if let Some(l) = landing.motor {
                o.landing_kind = landing.kind;
                o.landing_ticks = u16::from(l.ticks);
            }
        }
    }
    o.grounded = true;
    o.crouching = next.crouching;
    if contacts.is_some() {
        o.no_ground_ticks = if no_ground { air::count(o.no_ground_ticks) } else { 0 };
        let launched = air::jump_gate(&mut o.since_jump, next.jump_held, next.jump_cooldown)
            && o.landing_kind != LandingKind::Hard
            && next.physics_ground;
        if launched {
            let ground = next.ground_velocity;
            next.velocity = air::launch(
                &an,
                &JumpInput {
                    velocity: next.velocity,
                    up: next.up,
                    ground_velocity: (ground != [0.0; 3]).then_some(ground),
                    penalty: next.jump_penalty.map(|penalty| JumpPenalty { stun: next.stun, penalty }),
                    hook: next.jump_hook.then_some(JumpHook { assist: next.jump_assist }),
                },
            );
            o.since_jump = 0;
            if next.jump_cooldown.is_some() {
                next.jump_cooldown = Some(air::ticks_of(air::JUMP_COOLDOWN) as i8);
            }
        }
        let leave = LeaveGround {
            no_ground_ticks: o.no_ground_ticks as i8,
            no_ground,
            fixed_velocity: next.fixed_velocity,
            physics_ground: next.physics_ground,
        };
        // A launch branches straight to the airborne transition (0x823855e0
        // to 0x823855f8). Only walking off an edge gets the contact grace.
        if launched || air::leaves_ground(&an, &leave) {
            enter_airborne(&mut o);
            next.ground_normal = None;
        }
    }
    if let Some(c) = next.jump_cooldown {
        o.jump_cooldown = c.max(0) as u8;
    }
    *object = o;
    *motion = next;
    Step::Ran
}

/// The timers of the tick, before the motor builds its movement input.
///
/// The `biped_stun` count runs down once a tick in the object update
/// (`0x820e5950`), and the ground change is damped by its fraction of the
/// stun duration (`0x8236df68`). A player's hit stun counts down in the unit
/// update (`0x82323978`, from `0x820d7830`: the ticks `+0x394` lose one and
/// the term `+0x390` is cleared when they reach 0); its term is what the
/// speed scale reads. Both countdowns run before the motor's tick here;
/// their order against it is **S**: the dispatch that calls the two updates
/// and the motor is not traced.
fn timers(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd) {
    object.stun_ticks = stun::count_down(object.stun_ticks);
    object.jump_cooldown = object.jump_cooldown.saturating_sub(1);
    if let Some(damping) = stun::damping(object.stun_ticks, bipd.stun_duration) {
        motion.lateral_damping = Some(damping);
    }
    let held = stun::decay(stun::Hit { term: object.stun_term(), ticks: object.hit_stun_ticks });
    object.set_stun_term(held.term);
    object.hit_stun_ticks = held.ticks;
    // A hit's term and the penalty it read replace the host's neutral ones
    // (the host does not read the globals' player information yet).
    if motion.player && held.term > 0.0 {
        motion.stun = held.term;
        if motion.stun_penalty == 0.0 {
            motion.stun_penalty = f32::from_bits(object.stun_penalty_bits);
        }
    }
}

fn step_mode(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd, contacts: Option<&Contacts>) -> Step {
    timers(object, motion, bipd);
    match object.mode {
        Mode::Ground => match ground_mode(object, motion, bipd, contacts) {
            // The host ran a move and the biped has no ground under it and
            // none kept (a spawn in the air, a normal cleared by a fall): it
            // is airborne. Answering unported hands the tick to Halo 2's
            // character physics, which does not hold this biped's numbers,
            // and the biped bounces between the two.
            Step::Unported(NO_CONTACT) if contacts.is_some() => {
                let mut o = *object;
                enter_airborne(&mut o);
                let step = airborne_mode(&mut o, motion, bipd);
                if step == Step::Ran {
                    *object = o;
                }
                step
            }
            other => other,
        },
        Mode::Airborne => airborne_mode(object, motion, bipd),
        Mode::Dead => Step::Unported(DEAD_VELOCITY),
    }
}

/// The airborne mode's tick: gravity, the solve, and the landing that
/// returns the biped to the ground mode.
fn airborne_mode(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd) -> Step {
    let n = Numbers::of(bipd);
    let mut next = *motion;
    // The final gravity of the build (`0x8236e254`): the world's
    // gravity from the host times the biped's scale. The object's
    // own scale (`+0x6a8`) is not in the host's motion (neutral 1);
    // a player's is its traits' (`0x820f0748`), which the host
    // fills (docs/games/h3/bipeds.md, "The engine host").
    if next.gravity.is_none() {
        if let Some(world) = next.world_gravity {
            let scale = next.player_gravity.unwrap_or_else(|| air::gravity_scale(AirNumbers::of(bipd).gravity_scale, 0.0));
            next.gravity = Some(air::gravity(world, scale));
        }
    }
    if let Err(why) = air::tick(&n, &mut next) {
        return Step::Unported(why);
    }
    *motion = next;
    object.airborne_ticks = air::count(object.airborne_ticks);
    object.crouching = motion.crouching;
    if motion.landing_speed.is_some() {
        enter_ground(object);
    }
    Step::Ran
}

/// One tick of `object` when the host gave no motion: unported.
pub fn step(object: &mut H3Object) -> Step {
    let _ = object;
    Step::Unported(UNPORTED)
}
