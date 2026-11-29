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
//! | `114c60` | [`dialogue`] | [`dialogue`] |
//! | `c50a0` | [`light`] | [`light`] |
//! | `c5eb0`, `ce0c0` | [`seats`], [`refresh`] | [`seats`] |
//! | `111650` (K2) | [`animation_state`] | [`anim`] |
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
//! `c60c0`) are the host's [`Untyped`] callees,
//! K1's open part; the host answers each by the guest function until
//! its slice types it, and a callee a host does not know panics by name.

use guest_layout::Datum;

use crate::table::ObjectTable;
use crate::ObjectRecord;

pub mod anim;
pub mod camo;
pub mod dialogue;
pub mod idle;
pub mod light;
pub mod seats;
pub mod team;
pub mod timers;

#[cfg(test)]
mod anim_tests;
#[cfg(test)]
mod tests;

pub use anim::{AnimHost, SeatFrame, animation_state};
pub use camo::camo;
pub use dialogue::dialogue;
pub use idle::idle;
pub use light::light;
pub use seats::{ControlFrame, refresh, seats};
pub use team::{SeatWalk, team};
pub use timers::timers;

/// The unit update's callees that are not typed yet, each `(unit)` and
/// answering `al`: `c49b0` the control update, `c58f0` the state update,
/// and `c60c0` the movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untyped {
    Control,
    State,
    Movement,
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
    /// The game time's tick rate (the word at `[[0x510c54] + 2]`).
    fn tick_rate(&self) -> i16;
    /// The game is the campaign (the options mode at `[0x4f5740]+8` is 1).
    fn campaign(&self) -> bool;
    /// The player record's byte at `+0x88` is 1.
    fn player_flag(&self, player: Datum) -> bool;
    /// The Envy skull's byte is on.
    fn envy(&self) -> bool;
    /// The game is paused (the byte `[0x5107e8]` points at).
    fn paused(&self) -> bool;
    /// The image's constants of the light and dialogue: the light's timer
    /// (`[0x45dc10]`), the tick-rate scales of its rise (`[0x45dc5c]`) and
    /// fall (`[0x44ae88]`), the dialogue's refill scale (`[0x43ff08]`) and
    /// its drift step's bounds (`[0x445630]`, `[0x45dc68]`).
    fn light_timer(&self) -> f32;
    fn light_on_scale(&self) -> f32;
    fn light_off_scale(&self) -> f32;
    fn dialogue_scale(&self) -> f32;
    fn dialogue_step(&self) -> (f32, f32);
    /// The definition `def` of a unit has its unpowered bit (`+0xbc`,
    /// bit 11).
    fn unit_unpowered(&self, def: Datum) -> bool;
    /// The seconds of each of the definition's powered seats (the first
    /// float of the 8-byte entries at `+0x1bc`, `+0x1b8` of them).
    fn powered_seats(&self, def: Datum) -> Vec<f32>;
    /// The game's options mode (`[0x4f5740] + 8`).
    fn game_mode(&self) -> u32;
    /// The game's phase byte (`[0x4f5740] + 0xc`).
    fn game_phase(&self) -> u8;
    /// The control refresh's blend weights, the second pair after a reset
    /// (`[0x45dd1c]`, `[0x44ae90]`; `[0x45ddac]`, `[0x45dc1c]`).
    fn blend_weights(&self, reset: bool) -> (f32, f32);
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
    /// `c5890(state)` with `edi` the unit's body: a unit state change (the
    /// light off or on, the camouflage's end).
    async fn light_state(&mut self, unit: Datum, state: u16);
    /// `c5740(unit, on)`: the camouflage switches.
    async fn camo_set(&mut self, unit: Datum, on: bool);
    /// `20b140(speaker, record, 0)`: makes the line's sound; `record` is
    /// the block's record at body offset `at`.
    async fn dialogue_voice(&mut self, unit: Datum, speaker: Datum, at: usize);
    /// `1891d0(imm, unit, {flags, speaker, 1.0})`: starts the line; the
    /// handle.
    async fn dialogue_start(&mut self, unit: Datum, flags: u32, speaker: Datum) -> u32;
    /// `20d220(sound, unit, line, record)`: begins the sound; `record` is
    /// at body offset `at`.
    async fn dialogue_sound_begin(&mut self, unit: Datum, sound: u32, line: u16, at: usize);
    /// `20d570(sound, unit, record)` with `dx` the line.
    async fn dialogue_sound_step(&mut self, unit: Datum, sound: u32, line: u16, at: usize);
    /// `20fd50(unit, sound)`: ends the sound.
    async fn dialogue_sound_end(&mut self, unit: Datum, sound: u32);
    /// `d0c10(unit)`: the powered seats' first step.
    async fn control_begin(&mut self, unit: Datum);
    /// `e68c0(n, unit)`: sets one unit state.
    async fn state_set(&mut self, unit: Datum, n: u32);
    /// `e4050(unit) -> al`.
    async fn unit_alive_test(&mut self, unit: Datum) -> bool;
    /// `d1080(unit, frame, gains) -> al`: the unit's control frame, none
    /// when it has none.
    async fn control_frame(&mut self, unit: Datum) -> Option<ControlFrame>;
    /// `138880() -> al`.
    async fn view_test(&mut self, unit: Datum) -> bool;
    /// A callee not typed yet.
    async fn untyped(&mut self, callee: Untyped, unit: Datum) -> bool;
}

/// `fld dword; fistp dword` under the guest's rounding (to nearest, ties
/// to even): the integer, or the integer indefinite `i32::MIN` when the
/// value is not finite or does not fit.
pub(crate) fn fistp(x: f32) -> i32 {
    let r = x.round_ties_even();
    if r.is_nan() || r >= 2_147_483_648.0 || r < -2_147_483_648.0 { i32::MIN } else { r as i32 }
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
    did |= seats(h, unit).await;
    did |= timers(h, unit).await;
    dialogue(h, unit).await;
    team(h, unit);
    camo(h, unit).await;
    light(h, unit).await;
    did
}
