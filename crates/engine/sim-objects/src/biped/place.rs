//! Sub-state 1's placement `0xe1b60` (`BIPED_STATE1_PLACE`) as a typed
//! kernel over a [`Callout`] (docs/engine/sim-world/sim-world-design.md,
//! slice K3), transcribed from the disassembly. The animation start
//! `e16b0` and the periodic `e1a80` (`super::state1`) call it, in Rust.
//!
//! `181bd0` fills the frame's record (`+0c`: a count, then the unit's
//! record byte at `+10`). The unit's record count (`+74` of its row) must
//! be 1 to 32, the record's count positive and its byte a record below the
//! unit's count; then `e1c40` tries the record at the position and weight
//! (`al` the answer, kept at `+08`), the record's bit is set in the mask at
//! `+04`, and `e23e0` applies it: its `eax` is the answer. Any other way
//! out answers 0.
//!
//! The frame is retail's, `0x114` bytes below the entry's `ESP` (after
//! `sub esp, 110` and `push ebp`); `esi` and `ebx` are pushed below it
//! before the last two calls. Every callee is one guest call at the `ESP`
//! retail's call gives it, with the registers it has there (`ebp`, the
//! position, is not a register a guest call sets).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::state1::{UnitRow, unit_row};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The frame below the entry's `ESP`.
pub const FRAME: u32 = 0x114;

/// The frame's slots.
pub mod slot {
    /// The mask of the records tried.
    pub const MASK: u32 = 0x04;
    /// `e1c40`'s answer (its low byte; the rest is the frame's).
    pub const ANSWER: u32 = 0x08;
    /// `181bd0`'s record: its count, then the record byte at `+4`.
    pub const RECORD: u32 = 0x0c;
}
use slot::*;

/// The guest functions.
pub mod callee {
    /// `eax`, `edi` object; `(&record)`; `ret 4`.
    pub const SELECT: u32 = 0x0018_1bd0;
    /// `(object, &position, weight, record, -1, -1, 0) -> al`; `ret 0x1c`.
    pub const TRY: u32 = 0x000e_1c40;
    /// `(object, &position, weight, &record, &mask, record, answer) ->
    /// eax`; `ret 0x1c`.
    pub const APPLY: u32 = 0x000e_23e0;
}

/// Every guest function the kernel calls.
pub const GUEST_CALLS: &[u32] = &[callee::SELECT, callee::TRY, callee::APPLY];

const NONE: u32 = u32::MAX;

/// `0xe1b60 (object: edi, position: stack 0, weight: stack 1) -> eax`;
/// `ret 8`. `esp` is the entry's; `ebx` and `esi` are the caller's, which
/// `181bd0` sees. Its `eax`: `e23e0`'s, or 0.
pub async fn place<H: Callout>(h: &mut H, esp: u32, object: u32, ebx: u32, esi: u32, position: u32, weight: u32) -> u32 {
    let f = esp.wrapping_sub(FRAME);
    h.enter(f);
    let call = GuestCall::new(callee::SELECT).eax(object).ebx(ebx).esi(esi).edi(object).args([f + RECORD]);
    h.call("biped place 181bd0", call).await;
    let index = h.field(h.body(Datum(object)), ObjectCore::PHYSICS);
    let count = h.field(unit_row(h, index), UnitRow::RECORD_COUNT) as i32;
    h.write_u32(f + MASK, 0);
    if !(1..=32).contains(&count) || h.read_u32(f + RECORD) as i32 <= 0 {
        return 0;
    }
    let record = i32::from(h.read_u8(f + RECORD + 4) as i8);
    if record < 0 || record > count - 1 {
        return 0;
    }
    let record = record as u32;

    // `push esi; push ebx`: the last two calls go below them.
    h.enter(f.wrapping_sub(8));
    let call = GuestCall::new(callee::TRY)
        .eax(0)
        .ecx((count - 1) as u32)
        .edx((index & 0xffff).wrapping_mul(160))
        .ebx(weight)
        .esi(record)
        .edi(object)
        .args([object, position, weight, record, NONE, NONE, 0]);
    let answer = h.call("biped place e1c40", call).await.eax;
    h.write_u8(f + ANSWER, answer as u8);
    // `sar edx, 5`: the record is below 32, so the mask's first word.
    let word = f + MASK + ((record >> 5) << 2);
    h.write_u32(word, h.read_u32(word) | 1 << (record & 31));
    let answer = h.read_u32(f + ANSWER);
    let call = GuestCall::new(callee::APPLY)
        .eax(answer)
        .ecx(f + MASK)
        .edx(f + RECORD)
        .ebx(weight)
        .esi(record)
        .edi(object)
        .args([object, position, weight, f + RECORD, f + MASK, record, answer]);
    h.call("biped place e23e0", call).await.eax
}
