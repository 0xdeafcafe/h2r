//! The Halo 1 biped step on a live host (docs/games/h1/physics.md, "Biped
//! step", "Control input"): the [`Frame`] filled from the host's
//! [`Motion`], [`H1Store::step_walk`] run on it, and what the step left
//! written back. The registered step ([`crate::seam`]) calls
//! [`step_biped`] once its host holds the `H1` store and a structure
//! [`World`].
//!
//! | Frame | From the motion |
//! |---|---|
//! | position, forward, up | as they are |
//! | velocity | times a tick: the host's is a second's, Halo 1's a tick's |
//! | throttle, desired facing, aim | the control record's throttle, desired facing and desired aim |
//! | crouch, stun | as they are |
//! | player | 0 for a player's biped, -1 for none (the jump and the move test only that) |
//! | the rest | [`Frame::default`]: the unit's Halo 1 flag words, animation bytes and root motion are the host intake of slice 15 |
//!
//! Written back when the step ran: the velocity (a second's again), forward,
//! up and the crouch.

use sim_objects::steps::{Motion, Step, StepHost};

use crate::biped::{Frame, Globals, Stages};
use crate::store::{H1Store, KIND};
use crate::world::World;

/// The host's tick: its velocity is per second, Halo 1's per tick.
pub const TICK: f32 = 1.0 / 30.0;

/// The step's answer for an object the store does not hold as a Halo 1
/// biped.
pub const NOT_HELD: &str = "the H1 store holds no Halo 1 biped for the object (docs/games/h1/physics.md, slice 8 creates it)";

/// The [`Frame`] of a biped whose host motion is `m`.
pub fn frame(m: &Motion) -> Frame {
    Frame {
        position: m.position,
        velocity: m.velocity.map(|v| v * TICK),
        forward: m.forward,
        up: m.up,
        desired_facing: m.desired_facing,
        throttle: m.throttle,
        aim: m.desired_aim,
        crouch: m.crouch,
        stun: m.stun,
        player: if m.player { 0 } else { u32::MAX },
        ..Frame::default()
    }
}

/// The motion `m` with what the step left in `f`.
pub fn motion(f: &Frame, m: &Motion) -> Motion {
    Motion { velocity: f.velocity.map(|v| v / TICK), forward: f.forward, up: f.up, crouch: f.crouch, ..*m }
}

/// One tick of the Halo 1 biped `object` on `host`: the store's step
/// with the ported physics ([`crate::biped::Walk`]) in front of `stages`.
pub fn step_biped(object: u32, host: &mut dyn StepHost, globals: &Globals, stages: &mut dyn Stages, world: &mut dyn World) -> Step {
    let Some(m) = host.motion(object) else {
        return Step::Unported(crate::seam::NO_STORE);
    };
    let mut f = frame(&m);
    let step = {
        let Some(store) = host.store(KIND).and_then(|s| s.as_any_mut()).and_then(|a| a.downcast_mut::<H1Store>()) else {
            return Step::Unported(crate::seam::NO_STORE);
        };
        match store.step_walk(object, &mut f, globals, stages, world) {
            Some(step) => step,
            None => return Step::Unported(NOT_HELD),
        }
    };
    if step == Step::Ran {
        host.set_motion(object, &motion(&f, &m));
    }
    step
}

#[cfg(test)]
mod tests {
    use sim_objects::steps::NoHost;

    use super::*;
    use crate::biped::Gaps;
    use crate::world::Plane;

    #[test]
    fn the_frame_takes_a_ticks_velocity_and_gives_back_a_seconds() {
        let m = Motion {
            position: [1.0, 2.0, 3.0],
            velocity: [3.0, 0.0, -1.5],
            throttle: [1.0, 0.0, 0.0],
            desired_facing: [0.0, 1.0, 0.0],
            crouch: 0.5,
            player: true,
            ..Motion::default()
        };
        let mut f = frame(&m);
        assert_eq!(f.position, [1.0, 2.0, 3.0]);
        assert_eq!(f.velocity, [3.0 * TICK, 0.0, -1.5 * TICK]);
        assert_eq!((f.throttle, f.desired_facing, f.crouch, f.player), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.5, 0));
        f.forward = [0.0, 1.0, 0.0];
        f.velocity = [0.1, 0.0, 0.0];
        let back = motion(&f, &m);
        assert_eq!(back.forward, [0.0, 1.0, 0.0]);
        assert!((back.velocity[0] - 3.0).abs() < 1e-6);
        assert_eq!(back.position, m.position);
    }

    #[test]
    fn a_host_with_no_store_is_the_named_gap() {
        let step = step_biped(1, &mut NoHost, &Globals::default(), &mut Gaps, &mut Plane::ground(0.0));
        assert_eq!(step, Step::Unported(crate::seam::NO_STORE));
    }
}
