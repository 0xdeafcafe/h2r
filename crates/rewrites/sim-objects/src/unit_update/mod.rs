//! The unit update as typed systems (docs/engine/sim-world-design.md, slice
//! K1): `c6b30` (the unit descriptor's slot `+40`) and the bodies it calls
//! that are typed here, each over the object table through
//! [`ObjectCore`](crate::ObjectCore) and [`UnitPart`](crate::UnitPart)
//! accessors, with no guest register, stack slot or address. They are
//! retail's code block by block, written as the values it computes rather
//! than the registers it computes them in:
//!
//! | Retail | System | Module |
//! |---|---|---|
//! | `c6b30` | [`update`] | this one |
//! | `c6740` | [`timers`] | [`timers`] |
//! | `c6810` | [`camo`] | [`camo`] |
//! | `c6990`, `d0620`, `d0690` | [`team`], [`SeatWalk`] | [`team`] |
//! | `c85c0` | [`idle`] | [`idle`] |
//!
//! A system reaches everything outside the object table through a
//! [`UnitHost`]: the stores the table does not hold (the players' team, the
//! actors' team, the vehicle definition's seat flags, the tick, the skull
//! gate) are reads, and every guest function a system calls is an `async`
//! method of the host, the one place a system waits. The engine's host is a
//! `World` row's `Callouts` (docs/engine/sim-world.md, "World rows and
//! callouts"): a callout scatters the table's dirty slots, calls the guest,
//! and imports what it wrote, so a system re-reads a record after each
//! callout and never holds one across it.
//!
//! The bodies of `c6b30` that are still register-level (`c49b0`, `c58f0`,
//! `c60c0`, `c5eb0`, `114c60`, `c50a0`) are the host's [`Untyped`] callees,
//! K1's open part; the host answers each by the guest function until
//! its slice types it, and a callee a host does not know panics by name.

use guest_layout::Datum;

use crate::table::ObjectTable;
use crate::ObjectRecord;

pub mod camo;
pub mod idle;
pub mod team;
pub mod timers;

#[cfg(test)]
mod tests;

pub use camo::camo;
pub use idle::idle;
pub use team::{SeatWalk, team};
pub use timers::timers;

/// The unit update's callees that are not typed yet, each `(unit)` and
/// answering `al`: `c49b0` the control update, `c58f0` the state update,
/// `c60c0` the movement, `c5eb0` the powered seats, `114c60` the dialogue
/// update and `c50a0` the integrated light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untyped {
    Control,
    State,
    Movement,
    Seats,
    Dialogue,
    Light,
}

/// What the unit systems need beyond the object table: reads of stores the
/// table does not hold, and the guest functions they call.
#[allow(async_fn_in_trait)]
pub trait UnitHost {
    fn table(&self) -> &ObjectTable;
    fn table_mut(&mut self) -> &mut ObjectTable;

    // Reads.
    /// The game time's tick length in seconds (`[[0x510c54] + 4]`).
    fn tick_seconds(&self) -> f32;
    /// Whether the Assassins skull applies: the campaign, or the gate a
    /// Firefight host answers, and the skull's byte on.
    fn assassins(&self) -> bool;
    /// The team of the player `player` names (a signed byte at the player's
    /// `+0xc0`).
    fn player_team(&self, player: Datum) -> i16;
    /// The team of the actor `actor` names (the word at the actor's `+0x24`).
    fn actor_team(&self, actor: Datum) -> i16;
    /// Whether seat `seat` of the vehicle definition `vehicle` has bit 11
    /// of its record flags (the definition's seat block at `+0x1cc`, `0xb0`
    /// bytes a seat) set.
    fn seat_is_primary(&self, vehicle: Datum, seat: i16) -> bool;
    /// The second camouflage blend's change a second (`[0x45dc64]`).
    fn camo_blend_rate(&self) -> f32;
    /// The flags word the camouflage's event is called with (the image's
    /// immediate at `c6919`).
    fn camo_event_flags(&self) -> u32;

    // Callouts: guest functions.
    /// `1c9c80(victim: unit, word, amount, 0, 1)`, with `edx` the source:
    /// the deferred injury notice.
    async fn injury(&mut self, unit: Datum, word: u16, amount: u32, source: Datum);
    /// `cffc0(unit)`: the delayed effect runs.
    async fn delay_ended(&mut self, unit: Datum);
    /// `e6fe0(unit, state)`: one unit state test.
    async fn state_test(&mut self, unit: Datum, state: u32) -> bool;
    /// `100880(weapon, none)`: the held weapon's idle test.
    async fn weapon_test(&mut self, weapon: Datum) -> bool;
    /// `bfe60(team + 0x10, the local player's team record)`: whether the
    /// team is friendly to the player.
    async fn friendly_to_player(&mut self, team: i16) -> bool;
    /// `b58c0(entity, flags)`.
    async fn entity_event(&mut self, entity: u32, flags: u32);
    /// A callee not typed yet.
    async fn untyped(&mut self, callee: Untyped, unit: Datum) -> bool;
}

/// The live unit `unit` names. Retail indexes the headers by the handle's
/// low half and does not compare the salt; a slot with no object is a
/// named panic, as the table disagrees with the walk that named it.
pub(crate) fn rec<'a>(t: &'a ObjectTable, who: &str, unit: u32) -> &'a ObjectRecord {
    t.at_slot_of(unit)
        .unwrap_or_else(|| panic!("unit_update::{who}: handle {unit:08x} names no live object"))
        .1
}

/// [`rec`], mutable.
pub(crate) fn rec_mut<'a>(t: &'a mut ObjectTable, who: &str, unit: u32) -> &'a mut ObjectRecord {
    let h = t
        .handle_at(unit as u16)
        .unwrap_or_else(|| panic!("unit_update::{who}: handle {unit:08x} names no live object"));
    t.get_mut(h)
        .unwrap_or_else(|| panic!("unit_update::{who}: slot of {unit:08x} has no record"))
}

/// `c6b30 (unit) -> al`: the unit's update. Every callee runs, whatever an
/// earlier one answered; the answer is the OR of the first five (control,
/// state, movement, powered seats, timers): whether the unit did something
/// the post walk must see. The dialogue, the team, the camouflage and the
/// light answer nothing.
pub async fn update<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let mut did = h.untyped(Untyped::Control, unit).await;
    did |= h.untyped(Untyped::State, unit).await;
    did |= h.untyped(Untyped::Movement, unit).await;
    did |= h.untyped(Untyped::Seats, unit).await;
    did |= timers(h, unit).await;
    h.untyped(Untyped::Dialogue, unit).await;
    team(h, unit);
    camo(h, unit).await;
    h.untyped(Untyped::Light, unit).await;
    did
}
