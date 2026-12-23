//! The trigger input state machine `1027b0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `1027b0 (eax: trigger, ecx: object; stack: first, second, third byte
//! pointers)`; `ret 0c`. The three bytes (`first`, `second`, `third`) start
//! at zero. The body's bytes `+170` (the held input), `+171` (the last
//! one), `+172` (the count mark), `+173` (the edge: 0 none, 1 down, 255
//! up) and `+174` (the hold counter) step by the comparison of `+170` with
//! `+171`: an edge that lasted more than 20 ticks sets `first` (down) or
//! `third` (up); a held input counts up and, once the counter reaches the
//! trigger record's `+10` rate delay, sets `first` (or `second` when the
//! gap reaches the `+14` times `[45dc38]` truncated, or `+170` is 250 or
//! more). The trigger's body record (`+20c`, 12 bytes) flags `+4` bits 3 and
//! 4 (the down and held marks) clear `first` and `second` as the trigger's
//! definition flags `+0` bit 0 allows. The held input moves to `+171` and
//! `+170` clears. `eax` leaves as the last register retail used, which no
//! caller reads.

use guest_layout::Datum;
use sim_tags::generated::layout::{Weap, WeapTriggers};

use super::fp::ftol;
use super::slot::fistp;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::weapon::part::{TriggerState, WeaponPart, trigger_state};

/// The guest globals the input machine reads.
pub mod global {
    /// `[45dc38]`: the scale of the trigger record's `+14`.
    pub const GAP_SCALE: u32 = 0x0045_dc38;
    /// `[510c54]`: the clock record; its word `+2` is the tick rate.
    pub const CLOCK: u32 = 0x0051_0c54;
}

use global::*;

/// The edge values of [`WeaponPart::INPUT_EDGE`].
const EDGE_DOWN: u8 = 1;
const EDGE_UP: u8 = 0xff;
/// An edge that lasted more than this many ticks sets `first` or `third`.
const EDGE_TICKS: i32 = 0x14;
/// A held input at least this large counts as a second press.
const HELD_SECOND: u8 = 250;
/// [`TriggerState::FLAGS`] bits: the down and held marks.
const MARK_DOWN: u32 = 1 << 3;
const MARK_HELD: u32 = 1 << 4;
/// [`WeapTriggers::FLAGS`] bit 0: the trigger lets the second mark through.
const SECOND_ALLOWED: u32 = 1;

fn sext8(v: u8) -> i32 {
    i32::from(v as i8)
}

/// `1027b0`.
pub fn inputs<H: GuestMem + ?Sized>(h: &mut H, trigger: u32, object: u32, out: [u32; 3]) {
    let [first, second, third] = out;
    let body = h.body(Datum(object));
    let part = kind_part(body);
    let record = trigger_state(body, trigger);
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let t = h.field(def, Weap::TRIGGERS).wrapping_add(trigger << 6);
    let rate = f32::from(h.read_u16(h.read_u32(CLOCK).wrapping_add(2)) as i16);
    let ticks = fistp(rate * h.field(t, WeapTriggers::AUTOFIRE_TIME)) as i32;
    let gap = ftol(f64::from(h.field(t, WeapTriggers::AUTOFIRE_THROW)) * f64::from(h.f32_at(GAP_SCALE))) as u8;
    h.write_u8(first, 0);
    h.write_u8(second, 0);
    h.write_u8(third, 0);
    let (a, c) = (h.field(part, WeaponPart::INPUT_HELD), h.field(part, WeaponPart::INPUT_LAST));
    let edge = h.field(part, WeaponPart::INPUT_EDGE);
    // `8a3`: the hold counter steps and the held input is compared with the mark.
    let hold = |h: &mut H| {
        let since = i32::from(a) - i32::from(h.field(part, WeaponPart::INPUT_MARK));
        let counter = (sext8(h.field(part, WeaponPart::INPUT_COUNT)) + 1).min(0xff) as u8;
        h.set_field(part, WeaponPart::INPUT_COUNT, counter);
        if sext8(counter) < ticks {
            return;
        }
        if since >= i32::from(gap) || a >= HELD_SECOND {
            h.write_u8(second, 1);
        } else {
            h.write_u8(first, 1);
        }
    };
    if a < c {
        if edge == EDGE_DOWN {
            if i32::from(c) - i32::from(h.field(part, WeaponPart::INPUT_MARK)) > EDGE_TICKS {
                h.write_u8(first, 1);
            }
            h.set_field(part, WeaponPart::INPUT_MARK, h.field(part, WeaponPart::INPUT_LAST));
            h.set_field(part, WeaponPart::INPUT_EDGE, EDGE_UP);
            h.set_field(part, WeaponPart::INPUT_COUNT, 0);
        }
    } else if a == c {
        if edge == EDGE_DOWN {
            hold(h);
        }
    } else if edge == EDGE_UP {
        if i32::from(h.field(part, WeaponPart::INPUT_MARK)) - i32::from(c) > EDGE_TICKS {
            h.write_u8(third, 1);
        }
        h.set_field(part, WeaponPart::INPUT_MARK, h.field(part, WeaponPart::INPUT_LAST));
        h.set_field(part, WeaponPart::INPUT_EDGE, EDGE_DOWN);
        h.set_field(part, WeaponPart::INPUT_COUNT, 0);
    } else if edge == 0 {
        h.set_field(part, WeaponPart::INPUT_MARK, 0);
        h.set_field(part, WeaponPart::INPUT_EDGE, EDGE_DOWN);
        h.set_field(part, WeaponPart::INPUT_COUNT, 0);
    } else {
        hold(h);
    }
    // `949`.
    let held = h.field(part, WeaponPart::INPUT_HELD);
    if held == 0 && h.read_u8(first) == 0 && h.read_u8(second) == 0 {
        h.write_u8(third, 1);
    } else if h.read_u8(third) == 0 {
        if h.read_u8(first) != 0 && h.field(record, TriggerState::FLAGS) & (MARK_DOWN | MARK_HELD) != 0 {
            h.write_u8(first, 0);
        }
        if h.read_u8(second) != 0 {
            let flags = h.field(record, TriggerState::FLAGS);
            if flags & MARK_HELD != 0 || (h.field(t, WeapTriggers::FLAGS) & SECOND_ALLOWED != 0 && flags & MARK_DOWN != 0) {
                h.write_u8(second, 0);
            }
        }
    }
    h.set_field(part, WeaponPart::INPUT_LAST, held);
    h.set_field(part, WeaponPart::INPUT_HELD, 0);
}
