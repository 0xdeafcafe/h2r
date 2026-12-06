//! `c58f0 (unit) -> al`: the unit's state update, as the values retail
//! computes. Field names are ours and likely (L); the answer is whether a
//! timer or a state changed.

use guest_layout::Datum;

use super::{UnitHost, idle, leaves, rec, rec_mut, weapon_in};
use crate::unit_part::UnitPart;
use crate::ObjectCore;

/// Definition flags bit 10: the unit's weapon states stay as they are.
const DEF_KEEPS_STATES: u32 = 1 << 10;
/// Definition flags bit 11: the unit's update stops at the timers and
/// the weapons are not told.
const DEF_STOPS: u32 = 1 << 11;
/// Unit flags bit 1: the first gate runs.
const GATED: u32 = 1 << 1;
/// Control flags bit 27 picks the second gate; bit 14, with a biped's type
/// byte, does too.
const CONTROL_SECOND_GATE: u32 = 1 << 27;
const CONTROL_SECOND_GATE_BIPED: u32 = 1 << 14;
/// Control flags bit 28: states 0 and 10.
const CONTROL_STATES: u32 = 1 << 28;
/// The record word's bits that make a weapon ready: 22, 26 and 27.
const READY_BITS: [u32; 3] = [22, 26, 27];
/// The object's gate byte, bit 3.
const GATE_SET: u8 = 8;
/// Damage flags bit 2.
const DAMAGE_GATE: u16 = 1 << 2;

/// The held weapon slots of the update, the first hand then the second.
const HANDS: [i8; 2] = [0, 1];

/// The record word the unit points at: `body + record_offset + 4`, its
/// bits say what the unit is doing.
fn record_word(r: &crate::ObjectRecord, who: &str) -> u32 {
    let at = i64::from(r.unit_field(UnitPart::RECORD_OFFSET)) + 4;
    let w = usize::try_from(at)
        .ok()
        .and_then(|a| r.body.get(a..a + 4))
        .unwrap_or_else(|| panic!("unit_update::{who}: the record word at body{at:+#x} is outside the body"));
    u32::from_le_bytes(w.try_into().expect("four bytes"))
}

/// The slot byte of hand `hand`: `weapon_index` or `left_weapon_index`.
fn hand_slot(r: &crate::ObjectRecord, hand: i8) -> i8 {
    if hand == 0 { r.unit_field(UnitPart::WEAPON_INDEX) } else { r.unit_field(UnitPart::LEFT_WEAPON_INDEX) }
}

/// The slot a registered grenade step picks for a unit of a match whose
/// globals it claims (`cbec0`'s question over more than two slots), `None`
/// when Halo 2's two slots answer: no step claims the globals, the match's
/// model does not enable the step (a named gap), or the step is unported.
fn registered_pick<H: UnitHost>(h: &mut H, unit: Datum, want: i16, have: i8, low: [i8; 2]) -> Option<u16> {
    use crate::grenade_steps::{Held, NoHost, Route};
    let steps = h.grenade_steps();
    let format = h.grenade_format();
    if !steps.claims_any(format) {
        return None;
    }
    let model = h.grenade_model();
    match steps.route(model, format) {
        Route::Registered(model) => {
            let step = steps.for_model(model)?;
            let held = Held { selected: have, wanted: want as i8, low };
            let answer = match h.grenade_host() {
                Some(host) => step.pick(unit.raw(), want, 0, held, host),
                None => step.pick(unit.raw(), want, 0, held, &mut NoHost),
            };
            crate::grenade_steps::ran(answer, model)
        }
        Route::Gap(model) => {
            logging::gap!(
                None,
                "{model} grenades: the match has another game's grenade table and its movement model does not enable it"
            )
        }
        Route::Halo2 => None,
    }
}

/// The unit's state update.
pub async fn state<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let u = unit.raw();
    let def = rec(h.table(), "state", u).field(ObjectCore::DEFINITION);
    let def_flags = h.unit_def_flags(def);
    let mut did = false;

    if def_flags & DEF_STOPS == 0 {
        // The timer that sets two states when it runs out.
        let t = rec(h.table(), "state", u).unit_field(UnitPart::TIMER_A);
        if (t as i8) > 0 {
            let t = t.wrapping_sub(1);
            rec_mut(h.table_mut(), "state", u).set_unit_field(UnitPart::TIMER_A, t);
            if t == 0 {
                h.state_set(unit, 0x13).await;
                h.state_set(unit, 9).await;
            }
            did = true;
        }
        // Two timers that count down.
        for field in [UnitPart::TIMER_B, UnitPart::TIMER_C] {
            let r = rec_mut(h.table_mut(), "state", u);
            let t = r.unit_field(field);
            if t != 0 {
                r.set_unit_field(field, t.wrapping_sub(1));
                did = true;
            }
        }
        let (flags, control, kind) = {
            let r = rec(h.table(), "state", u);
            (r.unit_field(UnitPart::FLAGS), r.unit_field(UnitPart::CONTROL_FLAGS), r.field(ObjectCore::BODY_KIND))
        };
        if flags & GATED != 0 {
            let second = control & CONTROL_SECOND_GATE != 0
                || ((1u32 << (kind & 31)) & 1 != 0 && control & CONTROL_SECOND_GATE_BIPED != 0);
            if second {
                if !rec(h.table(), "state", u).unit_gate_set() {
                    leaves::gate_step(h, unit, true).await;
                    did = true;
                }
            } else if !rec(h.table(), "state", u).unit_gate_clear() {
                leaves::gate_step(h, unit, false).await;
                did = true;
            }
        }
    }

    let keeps = {
        let r = rec(h.table(), "state", u);
        def_flags & DEF_KEEPS_STATES != 0 || r.field(ObjectCore::DAMAGE_FLAGS) & DAMAGE_GATE != 0
    };
    if !keeps {
        if rec(h.table(), "state", u).field(ObjectCore::GATE_FLAGS) & GATE_SET != 0 {
            h.state_set(unit, 0x13).await;
            h.state_set(unit, 9).await;
        } else {
            for hand in HANDS {
                let (slot, last, now) = {
                    let r = rec(h.table(), "state", u);
                    let slot = hand_slot(r, hand);
                    (slot, r.unit_field(UnitPart::HELD_LAST)[hand as usize], slot)
                };
                if slot != -1 {
                    let time = h.game_time();
                    let r = rec_mut(h.table_mut(), "state", u);
                    let mut stamps = r.unit_field(UnitPart::WEAPON_STAMPS);
                    // Retail indexes the stamps by the signed byte.
                    let at = usize::try_from(slot)
                        .ok()
                        .filter(|&n| n < 4)
                        .unwrap_or_else(|| panic!("unit_update::state: weapon slot {slot} of {unit:?} is outside the stamps"));
                    stamps[at] = time;
                    r.set_unit_field(UnitPart::WEAPON_STAMPS, stamps);
                }
                if last != now {
                    h.state_set(unit, if hand == 0 { 8 } else { 0x12 }).await;
                }
            }
        }
        if rec(h.table(), "state", u).unit_field(UnitPart::CONTROL_FLAGS) & CONTROL_STATES != 0 {
            h.state_set(unit, 0).await;
            h.state_set(unit, 0xa).await;
        }
        let (want, have) = {
            let r = rec(h.table(), "state", u);
            (r.unit_field(UnitPart::GRENADE_WANT), r.unit_field(UnitPart::GRENADE_INDEX))
        };
        if want != have && !h.weapon_ready(unit).await {
            let want = rec(h.table(), "state", u).unit_field(UnitPart::GRENADE_WANT);
            let low = rec(h.table(), "state", u).unit_field(UnitPart::GRENADE_COUNTS);
            let pick = match registered_pick(h, unit, i16::from(want), have, low) {
                Some(pick) => pick,
                None => rec(h.table(), "state", u).grenade_pick(i16::from(want), 0),
            };
            if pick != 0xffff {
                rec_mut(h.table_mut(), "state", u).set_unit_field(UnitPart::GRENADE_INDEX, pick as u8 as i8);
            }
        }
        pose(h, unit).await;
    }

    if def_flags & DEF_STOPS == 0 {
        for hand in HANDS {
            let first = hand == 0;
            let slot = hand_slot(rec(h.table(), "state", u), hand);
            if slot == -1 {
                continue;
            }
            let weapon = weapon_in(rec(h.table(), "state", u), "state", unit, slot);
            let mut ready = h.weapon_ready(unit).await;
            let r = rec(h.table(), "state", u);
            if r.unit_field(UnitPart::WEAPON_COUNT) > 0 {
                ready = false;
            }
            let word = record_word(r, "state");
            if READY_BITS.iter().any(|&b| (word >> b) & 1 != 0)
                || (word >> if first { 8 } else { 0x12 }) & 1 != 0
            {
                ready = true;
            }
            let control = r.unit_field(UnitPart::CONTROL_FLAGS);
            let bit = |n: u32| (control >> n) & 1 != 0;
            let base = if first { 0x10 } else { 0x15 };
            let mut f: u16 = 0;
            for (n, v) in [
                (base, 2u16),
                (base + 1, 4),
                (base + 2, 8),
                (base + 3, 0x10),
                (base + 4, 1),
                (if first { 0x1e } else { 0x1f }, 0x80),
                (0x1d, 0x100),
            ] {
                if bit(n) {
                    f |= v;
                }
            }
            if ready {
                f |= 0x20;
            }
            if r.unit_field(UnitPart::IDLE_POSE) != -1 {
                f |= 0x40;
            }
            let value = r.unit_field(UnitPart::WEAPON_VALUE)[if first { 0 } else { 1 }];
            h.weapon_flags(weapon, f, value).await;
        }
        leaves::finish(h, unit).await;
    }
    did
}

/// The idle pose: the unit's pose follows the idle test; a change names
/// the held weapon's (or the globals') line for it.
async fn pose<H: UnitHost>(h: &mut H, unit: Datum) {
    let u = unit.raw();
    let want = if idle(h, unit).await { rec(h.table(), "state", u).unit_field(UnitPart::IDLE_POSE_WANT) } else { -1 };
    let r = rec_mut(h.table_mut(), "state", u);
    if r.unit_field(UnitPart::IDLE_POSE) == want {
        return;
    }
    r.set_unit_field(UnitPart::IDLE_POSE, want);
    if want == -1 {
        r.set_unit_field(UnitPart::IDLE_PHASE, 0.0);
    }
    let slot = r.unit_field(UnitPart::WEAPON_INDEX);
    let weapon = if slot == -1 { Datum::NONE } else { weapon_in(r, "state", unit, slot) };
    let weapon_def = (!weapon.is_none()).then(|| rec(h.table(), "state", weapon.raw()).field(ObjectCore::DEFINITION));
    let lines = weapon_def.map(|d| h.weapon_idle_lines(d)).filter(|l| l.count > 0).unwrap_or_else(|| h.globals_idle_lines());
    let (name, count) = if want == -1 { (lines.end, 0) } else { (lines.begin, lines.count) };
    let fraction = if count > 1 { f32::from(want) / (count - 1) as f32 } else { 1.0 };
    if name != u32::MAX {
        h.idle_pose_start(unit, name, fraction).await;
    }
}
