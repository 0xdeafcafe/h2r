//! `0x4c9cf` to `0x4ca52` (**E**): `0x4c980`'s branch for a biped with a
//! parent (`+0xcc`). The parent places the biped; the branch only reacts
//! to the seat, then `0x4c980` goes on to the unit animation update and the
//! jump (`0x4cced`) as for any biped.
//!
//! | Parent (`+0x64`) | Addresses | What |
//! |---|---|---|
//! | a vehicle (1) | `0x4c9e9` | an actor's call-out (`0x4b580`); the exit request (`+0x1b8` bit 6) leaves the seat (`0x428f0`); a flipped vehicle (up z below 0, its `+0x04` bit 1) ejects the rider (`0x425d0`) unless the byte `0x1f76f9` is 0 |
//! | a biped (0) | `0x4ca44` | the request 0x20, with the parent's limp bit (`+0xb6` bit 2) |
//! | anything else | | nothing |
//!
//! Leaving the seat and the ejection are the unit's seat system: the
//! host runs its own ([`Stages::exit_seat`], [`Stages::eject`]). The
//! call-out's probes and dialogue are the host's AI ([`Stages::vehicle_callout`]).

use super::{Biped, Globals, Requests, Stages};
use crate::physics::{cmp, ld};

/// The parent's object type (`+0x64`).
pub mod kind {
    pub const BIPED: u16 = 0;
    pub const VEHICLE: u16 = 1;
}

/// `+0x1b8` bit 6: the exit request (`0x4c9f0`).
pub const EXIT: u32 = 1 << 6;
/// The parent's `+0x04` bit 1: a flipped vehicle ejects (`0x4ca25`, **S**).
pub const PARENT_EJECTS: u32 = 1 << 1;
/// The parent's definition's unit flag bit 6 (`+0x17c`): its riders call
/// out (`0x4b5c1`, **S**).
pub const CALLS_OUT: u32 = 1 << 6;
/// `0x4ca4c`: the request a biped riding a biped makes.
pub const RIDING_BIPED: u8 = 0x20;
/// `0x4b5e8`: the biped's `+0x2d2` above which an actor calls out (**S**).
pub const CALLOUT_SEATED: i8 = 0x78;
/// `0x4b5f5`: the vehicle's `+0x428` above which an actor calls out (**S**).
pub const CALLOUT_VEHICLE: u8 = 0x1e;

/// `0x4b580` (**E**, the handle in `edi`): a seated actor calls out about
/// its vehicle, at most every [`super::after::PROBE_TICKS`] (`+0x450`,
/// shared with `0x49280`); the probes and the call-out are the host's from
/// `0x4b620`.
pub fn callout(b: &mut Biped, stages: &mut dyn Stages) {
    let actor = b.frame.actors[0];
    let p = &b.frame.parent;
    if p.unit_flags & CALLS_OUT == 0
        || actor == u32::MAX
        || b.frame.animation_turn == 0x1d
        || b.frame.seated_ticks <= CALLOUT_SEATED
        || p.ticks <= CALLOUT_VEHICLE
    {
        return;
    }
    let now = b.frame.game_time;
    if b.frame.probe_time != u32::MAX
        && (b.frame.probe_time.wrapping_add(super::after::PROBE_TICKS) as i32) >= now as i32
    {
        return;
    }
    b.frame.probe_time = now;
    stages.vehicle_callout(b, actor);
}

/// `0x4c9cf` to `0x4ca52`: the seat branch.
pub fn seated(b: &mut Biped, globals: &Globals, requests: &mut Requests, stages: &mut dyn Stages) {
    let p = b.frame.parent;
    match p.kind {
        kind::VEHICLE => {
            callout(b, stages);
            if b.frame.control_flags & EXIT != 0 {
                stages.exit_seat(b);
            }
            if !globals.no_flip_exit && cmp::lt(ld(p.up[2]), 0.0) && p.flags & PARENT_EJECTS != 0 {
                stages.eject(b);
            }
        }
        kind::BIPED => requests[0] = if p.limp { 4 | RIDING_BIPED } else { RIDING_BIPED },
        _ => {}
    }
}
