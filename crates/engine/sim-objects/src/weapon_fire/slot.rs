//! The weapon's trigger-slot installer `105a80` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`.
//!
//! `105a80 (eax: selector; stack: object, slot)`; `ret 8`. The object body's
//! slot record (`+224 + 0x10 * slot`) takes a selector word, a time word and
//! a handle word (stored twice, `+0xc` and `+0xe`); the slot's definition
//! record is `+2c4` of the object's definition, `0x5c` bytes a slot. Retail
//! jumps through a six-entry table (`105b80`) without a bound check; any
//! other selector is a named panic here.
//!
//! | Selector | Time word | Handle word | Tell the owner |
//! |---|---|---|---|
//! | 0, 4 | none | none | no |
//! | 5 | the clock's rate (`[510c54] + 2`) times the definition record's `+18`, rounded (`fistp`) | none | no |
//! | 1, 2, 3 | `1685a6(selector word, 0)` | selector 2 none, else `1685a6(selector word, 3)` | `105fa0(code)` |
//!
//! The selector word is `1665c2(code)`, the code [`code`] (`105ba0`, a
//! three-entry table by the slot's word `+8` being zero). `eax` leaves as
//! the last callee left it, which no caller reads.

use guest_layout::entry::GuestCall;
use guest_layout::Datum;
use sim_tags::generated::layout::{Weap, WeapMagazines};

use super::NONE;
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::weapon::part::{MagazineState, magazine_state};

/// The pushes of the entry: `ecx`, `ebx`, `ebp`, `esi`, `edi`.
pub const FRAME: u32 = 0x14;

/// The guest functions the installer calls.
pub mod callee {
    /// `(ecx: code) -> eax`, the code's selector word.
    pub const CODE_SELECTOR: u32 = 0x0016_65c2;
    /// `(ecx: object; stack: selector word, mode) -> ax`, `ret 8`.
    pub const SELECTOR_TIME: u32 = 0x0016_85a6;
    /// `(ebx: object; stack: code)`, tells the owner of the slot's new code (`ret 4`).
    pub const NOTIFY: u32 = 0x0010_5fa0;
}

/// The guest globals the installer reads.
pub mod global {
    /// `[510c54]`: the clock record; its word `+2` is the tick rate.
    pub const CLOCK: u32 = 0x0051_0c54;
}

use callee::*;
use global::*;

/// The clock record's tick rate word.
const TICK_RATE: guest_layout::Off<i16> = guest_layout::Off::new(2);

/// `105ba0`: the code of selector `selector` (1 to 3); `unarmed` is the
/// slot's word `+8` being zero (`neg cl; sbb ecx, ecx` makes it `-1`).
pub fn code(selector: i16, unarmed: bool) -> u32 {
    match selector {
        1 => {
            if unarmed {
                7
            } else {
                8
            }
        }
        2 => 9,
        3 => {
            if unarmed {
                10
            } else {
                11
            }
        }
        s => panic!("trigger slot code 105ba0: selector {s} (the table has three)"),
    }
}

/// `fistp dword` under round-to-nearest-even: the integer indefinite for a
/// value that does not fit.
pub(super) fn fistp(v: f32) -> u32 {
    if !v.is_finite() || v.abs() >= 2_147_483_648.0 {
        return 0x8000_0000;
    }
    v.round_ties_even() as i32 as u32
}

/// `105a80`.
pub async fn install_slot<H: Callout>(h: &mut H, entry_esp: u32, selector: u32, object: u32, slot: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let sel = selector as u16 as i16;
    let slot = i32::from(slot as u16 as i16);
    let body = h.body(Datum(object));
    let record = magazine_state(body, slot as u32);
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let entry = h.field(def, Weap::MAGAZINES).wrapping_add((slot as u32).wrapping_mul(WeapMagazines::SIZE));
    let unarmed = h.field(record, MagazineState::ROUNDS_LOADED) == 0;
    let mut time = NONE;
    let mut handle = NONE;
    let mut told = NONE;
    match sel {
        0 | 4 | 5 => {}
        6 => {
            let rate = i32::from(h.field(h.read_u32(CLOCK), TICK_RATE));
            time = fistp(rate as f32 * h.field(entry, WeapMagazines::CHAMBER_TIME));
        }
        1..=3 => {
            told = code(sel, unarmed);
            let word = h.call("slot selector 1665c2", GuestCall::new(CODE_SELECTOR).ecx(told)).await.eax;
            time = h.call("slot time 1685a6", GuestCall::new(SELECTOR_TIME).ecx(object).args([word, 0])).await.eax;
            if sel != 2 {
                handle = h.call("slot time 1685a6", GuestCall::new(SELECTOR_TIME).ecx(object).args([word, 3])).await.eax;
            }
        }
        s => panic!("trigger slot 105a80: selector {s} (retail's table has six)"),
    }
    h.set_field(record, MagazineState::STATE, sel);
    h.set_field(record, MagazineState::COUNTDOWN, time as i16);
    h.set_field(record, MagazineState::HOLD, handle as i16);
    h.set_field(record, MagazineState::HOLD_COPY, handle as i16);
    if told != NONE {
        h.call("slot notify 105fa0", GuestCall::new(NOTIFY).ebx(object).args([told])).await;
    }
}
