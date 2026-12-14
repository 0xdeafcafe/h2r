//! `c50a0 (unit)`: the integrated light (the flashlight) and, for a unit
//! with the player's flag or the Envy skull, the camouflage toggle.

use guest_layout::Datum;

use super::{UnitHost, fistp, rec, rec_mut};
use crate::ObjectCore;
use crate::unit_part::UnitPart;

/// Unit flags bit 29: the light is on.
const LIGHT_ON: u32 = 1 << 29;
/// Unit flags bit 15: the camouflage toggle.
const CAMO_TOGGLE: u32 = 1 << 15;
/// The control flags' bit 2: a toggle was requested.
pub(super) const TOGGLE: u32 = 4;
/// The object damage flags' bit 2: the unit's light is cut.
const LIGHT_CUT: u16 = 1 << 2;

/// `c5890`'s states: the light goes off, the light goes on, the camouflage
/// expires.
pub const STATE_LIGHT_OFF: u16 = 4;
pub const STATE_LIGHT_ON: u16 = 5;
pub const STATE_CAMO_END: u16 = 3;

/// Only a player's unit. In the campaign a player with the player's flag
/// (the player record's byte at `+0x88` is 1) or the Envy skull has the
/// camouflage toggle in the light's place; every other player's unit runs
/// the light, in multiplayer too (retail's `c50a0` returns at once outside
/// the campaign, so a multiplayer unit never had one; the toggle bit and the
/// unit's flags travel as every other unit's do:
/// docs/engine/sim-objects/object-update-bodies-units.md, "Light").
///
/// The light: a requested toggle switches flag bit 29 through `c5890`
/// ([`STATE_LIGHT_OFF`], or [`STATE_LIGHT_ON`] which also sets the timer to
/// the host's `light_timer`); while the flag is on the timer falls by the
/// tick (kept above 0), and the flag clears when the unit has a parent, its
/// light is cut, or (the game not paused) the timer is 0. The level then
/// moves by one tick's share (`1 / n`, `n` the tick rate times the host's
/// scale, rounded) toward 1 with the flag on or 0 with it off.
///
/// The toggle: a requested toggle runs `c5740(unit, 1)` first unless the
/// camouflage mode byte is 1, then flips flag bit 15. The mode's ticks then
/// fall; at 0 mode 1 runs `c5740(unit, 0)` and mode 2 runs `c5890`
/// ([`STATE_CAMO_END`]) and clears the mode.
pub async fn light<H: UnitHost>(h: &mut H, unit: Datum) {
    let player = rec(h.table(), "light", unit.raw()).unit_field(UnitPart::PLAYER);
    if player.is_none() {
        return;
    }
    if h.campaign() && (h.player_flag(player) || h.envy()) {
        camo_toggle(h, unit).await;
    } else {
        flashlight(h, unit).await;
    }
}

fn flags_of<H: UnitHost>(h: &H, unit: Datum) -> u32 {
    rec(h.table(), "light", unit.raw()).unit_field(UnitPart::FLAGS)
}

fn set_flags<H: UnitHost>(h: &mut H, unit: Datum, f: u32) {
    rec_mut(h.table_mut(), "light", unit.raw()).set_unit_field(UnitPart::FLAGS, f);
}

async fn flashlight<H: UnitHost>(h: &mut H, unit: Datum) {
    if rec(h.table(), "light", unit.raw()).unit_field(UnitPart::CONTROL_FLAGS) & TOGGLE != 0 {
        if flags_of(h, unit) & LIGHT_ON != 0 {
            h.light_state(unit, STATE_LIGHT_OFF).await;
            let f = flags_of(h, unit);
            set_flags(h, unit, f & !LIGHT_ON);
        } else {
            h.light_state(unit, STATE_LIGHT_ON).await;
            let f = flags_of(h, unit) | LIGHT_ON;
            let timer = h.light_timer();
            set_flags(h, unit, f);
            rec_mut(h.table_mut(), "light", unit.raw()).set_unit_field(UnitPart::LIGHT_TIMER, timer);
        }
    }
    let dt = h.tick_seconds();
    let rate = f32::from(h.tick_rate());
    if flags_of(h, unit) & LIGHT_ON != 0 {
        let timer = rec(h.table(), "light", unit.raw()).unit_field(UnitPart::LIGHT_TIMER);
        // `comiss timer, 0; jbe`: not above 0, unordered included, skips.
        if timer > 0.0 {
            let next = timer - dt;
            // `comiss 0, next; jb`: kept unless 0 is above it (unordered
            // keeps it).
            let kept = if 0.0 >= next { 0.0 } else { next };
            rec_mut(h.table_mut(), "light", unit.raw()).set_unit_field(UnitPart::LIGHT_TIMER, kept);
        }
        let paused = h.paused();
        let r = rec(h.table(), "light", unit.raw());
        let clear = if !r.field(ObjectCore::PARENT).is_none() || r.field(ObjectCore::DAMAGE_FLAGS) & LIGHT_CUT != 0 {
            true
        } else if paused {
            false
        } else {
            r.unit_field(UnitPart::LIGHT_TIMER) == 0.0
        };
        if clear {
            let f = flags_of(h, unit);
            set_flags(h, unit, f & !LIGHT_ON);
        }
        let level = rec(h.table(), "light", unit.raw()).unit_field(UnitPart::LIGHT_LEVEL);
        if level == 1.0 {
            return;
        }
        let n = fistp(rate * h.light_on_scale()) as f32;
        let next = 1.0 / n + level;
        // `comiss next, 1; jbe`: stored as is unless above 1.
        let next = if next > 1.0 { 1.0 } else { next };
        rec_mut(h.table_mut(), "light", unit.raw()).set_unit_field(UnitPart::LIGHT_LEVEL, next);
    } else {
        let level = rec(h.table(), "light", unit.raw()).unit_field(UnitPart::LIGHT_LEVEL);
        if level == 0.0 {
            return;
        }
        let n = fistp(rate * h.light_off_scale()) as f32;
        let next = level - 1.0 / n;
        // `comiss 0, next; jbe`: stored as is unless below 0.
        let next = if 0.0 <= next || next.is_nan() { next } else { 0.0 };
        rec_mut(h.table_mut(), "light", unit.raw()).set_unit_field(UnitPart::LIGHT_LEVEL, next);
    }
}

async fn camo_toggle<H: UnitHost>(h: &mut H, unit: Datum) {
    let r = rec(h.table(), "light", unit.raw());
    if r.unit_field(UnitPart::CONTROL_FLAGS) & TOGGLE != 0 {
        if r.unit_field(UnitPart::CAMO_MODE) != 1 {
            h.camo_set(unit, true).await;
        }
        let f = flags_of(h, unit);
        set_flags(h, unit, f ^ CAMO_TOGGLE);
    }
    let r = rec_mut(h.table_mut(), "light", unit.raw());
    let ticks = r.unit_field(UnitPart::CAMO_TICKS);
    if ticks <= 0 {
        return;
    }
    let ticks = ticks - 1;
    r.set_unit_field(UnitPart::CAMO_TICKS, ticks);
    if ticks != 0 {
        return;
    }
    match r.unit_field(UnitPart::CAMO_MODE) as i8 {
        1 => h.camo_set(unit, false).await,
        2 => {
            h.light_state(unit, STATE_CAMO_END).await;
            rec_mut(h.table_mut(), "light", unit.raw()).set_unit_field(UnitPart::CAMO_MODE, 0);
        }
        _ => {}
    }
}
