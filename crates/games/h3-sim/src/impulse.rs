//! The impulse a hit gives (docs/rewrites/h3-bipeds.md, "Stun, impulse and
//! the lunge"): the damage definition's `instantaneous_acceleration`
//! (`jpt!` `+0x40`) scaled by the victim's acceleration scale, gated, and
//! queued for the physics, read from the disassembly
//! (docs/rewrites/notes/2026-12-06-h3-bipeds-stun-impulse-dash.md).
//!
//! | Piece | Address |
//! |---|---|
//! | the acceleration scale up the parent chain | `0x82339f48` |
//! | the gates, the scale and the queued vector | `0x82339fb0` |
//! | the queue (64 records at the globals' `+0x158`) and its flush | `0x8233d9d8`, `0x8233d7f8` |
//! | a biped's body of the impulse (the `biped_accelerate` task) | `0x82396160` → `0x82395d50` |
//!
//! What the queue's record does to the body (the rigid bodies' velocity,
//! the ragdoll spin) is the physics model's: [`plan`] answers the vector
//! and the record's flags, and the host applies them. The `biped_accelerate`
//! body is a named gap.
//!
//! Single precision, one rounding per operation; the code has no fused
//! operation.

use crate::ground::Vec3;

/// The smallest scale or impulse that counts (`0x8203aa78`).
pub const MINIMUM: f32 = 0.001;
/// What a campaign game scales an impulse on an object with no player by
/// (`0x820242d8`).
pub const CAMPAIGN_SCALE: f32 = 2.0;
/// The explosive flag needs an amount above this (`0x82022dc0`).
pub const EXPLOSIVE_AMOUNT: f32 = 0.5;
/// The impulse must exceed this on a biped (`0x8273d40c`).
pub const BIPED_THRESHOLD: f32 = 0.3;
/// The impulse must exceed this on the other kinds of the set
/// ([`THRESHOLD_KINDS`]) (`0x8273d314`).
pub const OTHER_THRESHOLD: f32 = 0.05;
/// The object kinds (bit by kind) that take the player and controller
/// checks: a biped, a vehicle and kind 12.
pub const PLAYER_CHECK_KINDS: u32 = 0x1003;
/// The object kinds that take a threshold.
pub const THRESHOLD_KINDS: u32 = 0x1cdf;
/// `jpt!` `damage_flags` bit 5 (`0x20`): with an amount above
/// [`EXPLOSIVE_AMOUNT`], the record's second flag.
pub const JPT_EXPLOSIVE: u32 = 1 << 5;
/// `jpt!` `damage_flags` bit 22: the record's third flag.
pub const JPT_BIT_22: u32 = 1 << 22;

/// The queue record's flag halfword (`0x8233d9d8`).
pub mod record {
    /// The caller's byte (the stack's `+0x5f`).
    pub const CALLER: u16 = 1;
    /// An explosive hit above [`super::EXPLOSIVE_AMOUNT`].
    pub const EXPLOSIVE: u16 = 2;
    /// The `jpt!`'s bit 22.
    pub const BIT_22: u16 = 4;
}

/// One object on the victim's parent chain, as the acceleration scale
/// reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    /// The definition's `acceleration_scale` (`+0x14`).
    pub acceleration_scale: f32,
    /// The object's flag word `+0xac`, bits 7 and 4: either one ends the
    /// walk at this object.
    pub stops: bool,
}

/// The acceleration scale of the victim (`0x82339f48`): the first object
/// from the victim up its parents whose flags stop the walk, or the last
/// of the chain. `chain` starts at the victim and is never empty in the
/// game; an empty one answers 0.
pub fn acceleration_scale(chain: &[Link]) -> f32 {
    for link in chain {
        if link.stops {
            return link.acceleration_scale;
        }
    }
    chain.last().map_or(0.0, |l| l.acceleration_scale)
}

/// What one hit gives and what the gates read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    /// [`acceleration_scale`] of the victim.
    pub scale: f32,
    /// The `jpt!`'s `instantaneous_acceleration` (`+0x40`).
    pub acceleration: f32,
    /// The routine's float argument (the hit's amount fraction).
    pub amount: f32,
    /// The `jpt!`'s `damage_flags` (`+0x14`).
    pub damage_flags: u32,
    /// The hit's direction (the record's vector).
    pub direction: Vec3,
    /// The victim's object kind (the byte `+0x9a`; 0 is a biped).
    pub kind: i8,
    /// The caller's byte: no impulse without it.
    pub applies: bool,
    /// The caller's stack byte `+0x57`: set, the routine does nothing.
    pub suppressed: bool,
    /// The caller's stack byte `+0x5f`.
    pub caller: bool,
    /// The victim's flag word `+0x174` bit 18: a biped, vehicle or kind 12
    /// with it set takes none.
    pub flag_18: bool,
    /// The game options' campaign scale: the game mode (`+0x10`) is 1 and
    /// the options word `+0x158` has bit 2.
    pub campaign: bool,
    /// The victim has a player (`+0x17c` is set).
    pub has_player: bool,
    /// `0x8233bfa8(object, 1, 1, -1, 0, 0)` answers true (unnamed).
    pub controlled: bool,
}

/// The vector and record the routine queues for the physics
/// (`0x8233d9d8`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impulse {
    /// The hit's direction times the scaled acceleration.
    pub vector: Vec3,
    /// The queue record's flags ([`record`]).
    pub flags: u16,
}

/// What the routine did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// It stopped before the victim's position was marked.
    Nothing,
    /// It stored the hit position on the victim (`0x820f53b0`, `object
    /// +0xc0`) and a later gate stopped it.
    Marked,
    /// It queued an impulse.
    Queued(Impulse),
}

fn above(a: f32, b: f32) -> bool {
    a > b
}

/// The routine `0x82339fb0`: see the module's table. `kind` outside 0 to 31
/// has no bit.
pub fn plan(i: &Input) -> Outcome {
    if !above(i.scale, MINIMUM) || !i.applies {
        return Outcome::Nothing;
    }
    let mut accel = i.acceleration * i.scale;
    if i.suppressed || !above(accel, MINIMUM) {
        return Outcome::Nothing;
    }
    let bit = match i.kind & 0x3f {
        k @ 0..=31 => 1u32 << k,
        _ => 0,
    };
    let in_player_set = bit & PLAYER_CHECK_KINDS != 0;
    if in_player_set && i.flag_18 {
        return Outcome::Marked;
    }
    let explosive = above(i.amount, EXPLOSIVE_AMOUNT) && i.damage_flags & JPT_EXPLOSIVE != 0;
    if i.campaign {
        let doubled = !in_player_set || !(i.has_player || i.controlled);
        if doubled {
            accel *= CAMPAIGN_SCALE;
        }
    }
    let vector = i.direction.map(|c| c * accel);
    if bit & THRESHOLD_KINDS != 0 {
        let threshold = if bit & 1 != 0 { BIPED_THRESHOLD } else { OTHER_THRESHOLD };
        if !above(accel, threshold) {
            return Outcome::Marked;
        }
    }
    let mut flags = 0;
    if i.caller {
        flags |= record::CALLER;
    }
    if explosive {
        flags |= record::EXPLOSIVE;
    }
    if i.damage_flags & JPT_BIT_22 != 0 {
        flags |= record::BIT_22;
    }
    Outcome::Queued(Impulse { vector, flags })
}
