//! Halo 3's machine rules: the door obstacle test and the pathfinding-mobile
//! class, behind `sim-objects`'s `MachineRules` seam
//! (docs/engine/sim-objects/devices.md, "Slice 6"; owner picks 3a and 2b).
//! They apply to a machine whose definition tag is in Halo 3's format
//! ([`crate::lookup::has_data`]) and to no other: a Halo 2 machine keeps
//! Halo 2's behaviour. Every address is the Halo 3 XEX, read from its
//! disassembly (docs/engine/sim-objects/notes/2026-12-06-device-system-research.md).
//!
//! | Routine | Address | Here |
//! |---|---|---|
//! | the door test inside the AI's obstacle pass | `0x82197140..0x82197208` of `0x82196b98` | [`door_obstacle`] |
//! | the sphere gate that follows it | `0x82197208..0x82197260` | [`in_reach`] |
//! | the surface filter the blocking flag drives | `0x821979d4..0x82197a14` | [`surface_considered`] |
//! | the crossing question | `0x82348ca0` | [`crossing`] |
//! | the pathfinding-mobile class | `0x8250c9fc..0x8250ca5c` | [`pathfinding_mobile`] |
//!
//! **Named gaps** (each logged once by the caller that meets it, never
//! guessed):
//! - [`GAP_BLOCKING_DEFAULT`]: the blocking flag (`r17`) is set by the door
//!   test only; its value when the test does not set it is the caller's, in
//!   a part of `0x82196b98` the traced bytes do not show.
//! - [`GAP_MOBILE_DEFAULT`]: the mobility test returns the caller's own
//!   value for a machine with bit 4 set and for every type but machine,
//!   crate and giant; the routine is a fragment and its caller is untraced.
//! - [`GAP_PLANE`]: the crossing question's plane is the door's marker
//!   (string id `0x2a2`) or, with no marker, the door's own basis
//!   (`0x820a1b48`); both are the host's.
//! - [`GAP_FLAGS`]: the machine's placement bits (`+0x228`, bits 0, 2, 3,
//!   7) have no traced mapping from Halo 2's machine word (`+0x1cc`);
//!   slice 5's placement converter decides it.
//! - [`GAP_GIANT`]: Halo 3's giant (type 12, always mobile) has no Halo 2
//!   object type and is dropped at conversion, so the class never sees one.
//!
//! The plane dot of [`crossing`] is written unfused: whether the XEX fuses
//! it was not traced (a difference is one ulp, at the sign boundary only).
#![allow(clippy::disallowed_methods, reason = "the sphere gate fuses (fmadds at 0x82197244, 0x82197248); decision 4a")]

use std::sync::Arc;

use sim_objects::machine_rules::{
    Crosser, DoorFacts, DoorObstacle, MachineRules, MobileObject, ObstacleDef, Plane,
};
use sim_objects::movement::MovementModel;
use sim_tags::device::machine_flags;
use sim_tags::formats::TagFormat;

pub const GAP_BLOCKING_DEFAULT: &str = "h3 machine: the blocking flag's value when the door test leaves it (0x82196b98, caller's)";
pub const GAP_MOBILE_DEFAULT: &str = "h3 machine: pathfinding-mobile answer for bit 4 and other types (0x8250c9fc fragment, caller untraced)";
pub const GAP_PLANE: &str = "h3 machine: the crossing question's door plane (marker 0x2a2 or basis 0x820a1b48) is the host's";
pub const GAP_FLAGS: &str = "h3 machine: placement bits +0x228 2, 3 and 7 have no Halo 2 meaning traced; never set";
pub const GAP_GIANT: &str = "h3 machine: giants (object type 12) are dropped at conversion";

/// The machine type that is a door (`mach +0x190 == 0`).
pub const DOOR: u16 = 0;

/// Bits of the door body's placement word (`+0x228`) the tests read.
pub mod door_flags {
    /// Set: the crossing question answers false at once (`0x82348ccc`).
    pub const CROSSING_OFF: u32 = 0x01;
    /// The door blocks any crosser, once closed (`0x82348d78`).
    pub const BLOCKS_ALL: u32 = 0x04;
    /// The door blocks a crosser with a set `+0x17c` (`0x82348d78`).
    pub const BLOCKS_HOLDERS: u32 = 0x08;
    /// A crosser with a set `+0x17c` never crosses (`0x82348dec`).
    pub const REFUSES_HOLDERS: u32 = 0x80;
}

/// The door body's placement word (`+0x228`) a Halo 2 machine word gives
/// ([`sim_objects::machine_slots::WORD`], `+0x1cc`). Only bit 0 maps: Halo 2's
/// bit 0 is "does not operate automatically" (placement flag 0), and the
/// crossing question's bit 0 refuses every crosser (`0x82348ccc`), the same
/// meaning. Bits 2, 3 and 7 are the crossing question's blocking rules; their
/// meaning as Halo 3 placement flags was not traced, and Halo 2's word has no
/// bit it can be shown to equal, so they are never set ([`GAP_FLAGS`]).
pub fn door_flags_of_word(word: u32) -> u32 {
    if word & 1 != 0 { door_flags::CROSSING_OFF } else { 0 }
}

/// Bits of a surface's flag halfword (`+2` of the structure's list, stride
/// 20) the blocking flag drives (`0x82197a04`).
pub const SURFACE_DOOR: u16 = 0x01;

/// The object types the crossing question accepts, as a mask over the body's
/// type byte (`0x1003`: 0, 1 and 12).
const CROSSING_TYPES: u32 = 0x1003;
/// The header type that is a vehicle (`1 << type & 2`).
const VEHICLE: u8 = 1;
/// A vehicle definition's bit (`+0x30c` bit 1) that lets it cross (`0x82348d78`).
const VEHICLE_CROSSES: u32 = 0x2;
/// An object body's word `+0x114` bit 2, and a definition's `+0xf8` bit 14:
/// either keeps the object from crossing.
const BODY_NO_CROSS: u32 = 0x4;
const DEF_NO_CROSS: u32 = 0x4000;

/// `1 << n` with the PowerPC `slw` rule: the shift count is six bits and a
/// count of 32 or more gives zero.
fn bit(n: u8) -> u32 {
    1u32.checked_shl(u32::from(n) & 0x3f).unwrap_or(0)
}

/// The door test (`0x82197140..0x82197208`): the AI's pass skips a machine
/// whose obstacle bit is clear; with "but not when open" set, a door
/// (type 0) is then decided by its position: closed (exactly 0.0) blocks,
/// and an open door asks the crossing question (`reach`) when its placement
/// word's bit 0 is clear, its power is above 0.0 and a mover is near. Every
/// other machine, and a door with the second bit clear, leaves the blocking
/// flag to the caller ([`GAP_BLOCKING_DEFAULT`]).
pub fn door_obstacle(def: &ObstacleDef, door: &DoorFacts, reach: &mut dyn FnMut() -> bool) -> DoorObstacle {
    if def.flags & machine_flags::PATHFINDING_OBSTACLE == 0 {
        return DoorObstacle::Skip;
    }
    if def.flags & machine_flags::BUT_NOT_WHEN_OPEN == 0 || def.machine_type != DOOR {
        return DoorObstacle::Unset;
    }
    if door.position == 0.0 {
        return DoorObstacle::Blocking(true);
    }
    if door.flags & door_flags::CROSSING_OFF == 0 && door.power > 0.0 && door.has_mover {
        return DoorObstacle::Blocking(reach());
    }
    DoorObstacle::Unset
}

/// The sphere gate after the door test (`0x82197208..0x82197260`): the
/// machine is looked at only when the agent's sphere (`center`, `radius`)
/// reaches the machine's (`door.origin`, `door.radius`): the squared
/// distance, fused as the XEX does it (the `x` and `y` terms fused onto the
/// product of `z`), is at most the squared sum of the radii.
pub fn in_reach(door: &DoorFacts, center: [f32; 3], radius: f32) -> bool {
    let dz = door.origin[2] - center[2];
    let sum = door.radius + radius;
    let dx = door.origin[0] - center[0];
    let dy = door.origin[1] - center[1];
    let zz = dz * dz;
    let d2 = dy.mul_add(dy, dx.mul_add(dx, zz));
    d2 <= sum * sum
}

/// The surface filter the blocking flag drives (`0x821979d4..0x82197a14`): with the
/// flag set, a surface is looked at only when its door bit is set. With it
/// clear, every surface passes this filter (the later tests are the AI's).
pub fn surface_considered(blocking: bool, surface_flags: u16) -> bool {
    !blocking || surface_flags & SURFACE_DOOR != 0
}

/// The crossing question (`0x82348ca0`): whether any of `crossers` is held
/// back or let through by the door, as the XEX answers 1. A door whose
/// placement word has bit 0 set answers false. Each crosser counts when its
/// body type is 0, 1 or 12, unless it is a vehicle whose definition lacks the
/// crossing bit, or its body or definition has the no-crossing bit. When the
/// door blocks (bit 2, or bit 3 with a set `+0x17c`) and is closed, a crosser
/// in front of the plane (the dot of the normal with its offset from the
/// plane's point above 0.0) is dropped; a crosser with a set `+0x17c` is also
/// dropped by bit 7. Any crosser left makes the answer true.
pub fn crossing(door: &DoorFacts, plane: &Plane, crossers: &[Crosser]) -> bool {
    if door.flags & door_flags::CROSSING_OFF != 0 {
        return false;
    }
    let mut any = false;
    for c in crossers {
        if bit(c.body_type) & CROSSING_TYPES == 0 {
            continue;
        }
        let excluded = bit(c.header_type) & bit(VEHICLE) != 0 && c.def_vehicle_flags & VEHICLE_CROSSES == 0;
        let mut allow = !excluded && c.word_114 & BODY_NO_CROSS == 0 && c.def_flags & DEF_NO_CROSS == 0;
        let holds = c.word_17c != u32::MAX;
        let blocks = door.flags & door_flags::BLOCKS_ALL != 0 || (door.flags & door_flags::BLOCKS_HOLDERS != 0 && holds);
        if allow && blocks && door.position == 0.0 {
            let n = plane.normal;
            let p = plane.point;
            let side = n[1] * (c.position[1] - p[1]) + n[2] * (c.position[2] - p[2]) + n[0] * (c.position[0] - p[0]);
            if side > 0.0 {
                allow = false;
            }
        }
        if door.flags & door_flags::REFUSES_HOLDERS != 0 && holds {
            allow = false;
        }
        if allow {
            any = true;
        }
    }
    any
}

/// The pathfinding-mobile class (`0x8250c9fc..0x8250ca5c`). A crate is
/// mobile. A machine is mobile when it is not a door and its bit 4
/// ([`machine_flags::H3_NOT_PATHFINDING_MOBILE`]) is clear; a door is not
/// mobile with the bit clear. A machine with the bit set and any other type
/// have no answer here ([`GAP_MOBILE_DEFAULT`]): the caller's value stands.
pub fn pathfinding_mobile(object: MobileObject) -> Option<bool> {
    match object {
        MobileObject::Crate => Some(true),
        MobileObject::Machine(def) => {
            if def.flags & machine_flags::H3_NOT_PATHFINDING_MOBILE != 0 {
                None
            } else {
                Some(def.machine_type != DOOR)
            }
        }
        MobileObject::Other => None,
    }
}

/// Halo 3's machine rules, registered under the `halo3` key.
pub struct Halo3Machines;

impl MachineRules for Halo3Machines {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn door_obstacle(&self, def: &ObstacleDef, door: &DoorFacts, reach: &mut dyn FnMut() -> bool) -> DoorObstacle {
        door_obstacle(def, door, reach)
    }

    fn crossing(&self, door: &DoorFacts, plane: &Plane, crossers: &[Crosser]) -> bool {
        crossing(door, plane, crossers)
    }

    fn pathfinding_mobile(&self, object: MobileObject) -> Option<bool> {
        pathfinding_mobile(object)
    }
}

/// The rules as the registry takes them.
pub fn rules() -> Arc<dyn MachineRules> {
    Arc::new(Halo3Machines)
}
