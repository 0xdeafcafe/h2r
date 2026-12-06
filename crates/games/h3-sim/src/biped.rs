//! The Halo 3 biped step (docs/rewrites/h3-bipeds.md, "How it works").
//!
//! The ground mode ([`crate::ground`]) and the airborne mode with its
//! landing ([`crate::air`]) are ported; the dead mode's velocity is the
//! physics model's, collision is slice 8, so a dead biped, or a ground
//! biped with no contact from the move yet, is unported.

use sim_objects::steps::Motion;
use sim_tags::generated::Bipd;

use crate::air::{self, AirNumbers};
use crate::ground::{self, Numbers};
use crate::state::{H3Object, LandingKind, Mode};
use crate::Step;

/// What the step does not do yet, for the caller's gap.
pub const UNPORTED: &str = "the Halo 3 biped step is not ported (docs/rewrites/h3-bipeds.md, slices 6 to 10)";
/// The host has no motion record or `bipd` for the object.
pub const NO_MOTION: &str = "the host gives the Halo 3 step no motion record or bipd (docs/rewrites/h3-bipeds.md, slice 6)";
/// The mode is the dead one: its velocity is the physics model's.
pub const DEAD_VELOCITY: &str = "the Halo 3 dead mode's velocity is the physics model's, not the velocity solve's (docs/rewrites/h3-bipeds.md, slices 7 and 8)";
/// The move reported no ground under a ground biped.
pub const NO_CONTACT: &str = "the Halo 3 ground step has no ground contact from the move (docs/rewrites/h3-bipeds.md, slice 8)";

/// The ground mode begins (`0x82382e48`): the motor's landing state is
/// cleared (the halfword `+0x20` to none, the bytes `+0x22`, `+0x23` to
/// 0), and the pills touch the ground. The counters it also clears
/// (`+0x1d`, `+0x25`, and the jump timer `+0x1e`, set to 127) belong to
/// the ground mode's transitions, which pass them to [`air::jump_gate`]
/// and [`air::leaves_ground`]. The airborne tick count (`+0xb`) is
/// not touched by it.
pub fn enter_ground(object: &mut H3Object) {
    object.mode = Mode::Ground;
    object.grounded = true;
    object.landing_ticks = 0;
    object.landing_kind = LandingKind::None;
}

/// The airborne mode begins (`0x82385640`): the pills no longer touch the
/// ground. The motor's animation state it also sets (`+0x4`, `+0x8`,
/// `+0xc..+0x18`) is Halo 2's animation here.
pub fn enter_airborne(object: &mut H3Object) {
    object.mode = Mode::Airborne;
    object.grounded = false;
}

/// One tick of `object` with its motion and `bipd`.
pub fn step_with(object: &mut H3Object, motion: &mut Motion, bipd: &Bipd) -> Step {
    let n = Numbers::of(bipd);
    match object.mode {
        Mode::Ground => {
            let Some(normal) = motion.ground_normal else {
                return Step::Unported(NO_CONTACT);
            };
            let mut next = *motion;
            if let Err(why) = ground::tick(&n, &mut next, normal) {
                return Step::Unported(why);
            }
            if let Some(speed) = motion.landing_speed {
                if let Some(landing) = air::land(&AirNumbers::of(bipd), speed, motion.landing_forced) {
                    if let Some(l) = landing.motor {
                        object.landing_kind = landing.kind;
                        object.landing_ticks = u16::from(l.ticks);
                    }
                }
            }
            *motion = next;
            object.grounded = true;
            object.crouching = motion.crouching;
            Step::Ran
        }
        Mode::Airborne => {
            let mut next = *motion;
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
        Mode::Dead => Step::Unported(DEAD_VELOCITY),
    }
}

/// One tick of `object` when the host gave no motion: unported.
pub fn step(object: &mut H3Object) -> Step {
    let _ = object;
    Step::Unported(UNPORTED)
}
