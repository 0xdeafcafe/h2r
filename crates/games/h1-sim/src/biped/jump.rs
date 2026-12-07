//! `0x4b170` (**E**, stack: the handle; `ret 4`): the jump. `0x4c980`
//! calls it when the unit animation update `0x41b40` answers 1. The only
//! reader of the super jump cheat byte `0x2fab54`.
//!
//! | Step | What |
//! |---|---|
//! | refuse | airborne (`+0x424` bit 0), or the word `+0x460` is 1 |
//! | speed | `bipd +0x3b4`; a player's (`+0x1c8`) times `1 - penalty x stun` (the game globals' player information `+0x84`, the stun `+0x3d4`), times 4 under the cheat |
//! | launch | when the velocity along up is under the speed, up times the difference is added |
//! | aim | a biped with an actor (`+0x1a8`, else `+0x1a4`) has it aimed by `0x157fb0` |
//! | after | the velocity written, airborne set, `+0x45c` cleared, `+0x430` -1, the jump effect (4) at contact points 0 and 1 (`0x4af60`) |

use super::{Biped, Definition, Globals, Stages, flag};
use crate::physics::{cmp, ld, st};

/// `0x1f0b50`: the super jump cheat's factor.
pub const SUPER_JUMP: f32 = 4.0;
/// The `0x4af60` effect a jump plays at a contact point.
pub const EFFECT: u16 = 4;

/// The launch speed of `b`'s jump (`0x4b1b4` to `0x4b220`).
pub fn speed(b: &Biped, def: &Definition, globals: &Globals) -> f32 {
    let mut speed = def.jump_velocity;
    let player = b.frame.player != u32::MAX;
    if player {
        speed = st((1.0 - ld(globals.jump_penalty) * ld(b.frame.stun)) * ld(speed));
    }
    if globals.super_jump && player {
        speed = st(ld(speed) * ld(SUPER_JUMP));
    }
    speed
}

/// `0x4b170` on `b`: whether it launched.
pub fn jump(b: &mut Biped, def: &Definition, globals: &Globals, stages: &mut dyn Stages) -> bool {
    if b.state.flags & flag::AIRBORNE != 0 || b.state.action == 1 {
        return false;
    }
    let speed = speed(b, def, globals);
    let mut v = b.frame.velocity;
    let (vv, u) = (v.map(ld), b.frame.up.map(ld));
    let along = (vv[1] * u[1] + vv[2] * u[2]) + vv[0] * u[0];
    if cmp::lt(along, ld(speed)) {
        let k = ld(speed) - along;
        for i in 0..3 {
            v[i] = st(k * u[i] + vv[i]);
        }
    }
    // `0x4b28e`: an actor aims it.
    let actor = if b.frame.actors[1] != u32::MAX { b.frame.actors[1] } else { b.frame.actors[0] };
    if actor != u32::MAX {
        let special = matches!(b.frame.animation_turn as u8, 0x27 | 0x28);
        stages.actor_jump(actor, speed, special, &mut v);
    }
    b.frame.velocity = v;
    b.state.flags |= flag::AIRBORNE;
    b.state.landing = 0;
    b.state.ground = u32::MAX;
    stages.jump_effect(0);
    stages.jump_effect(1);
    true
}
