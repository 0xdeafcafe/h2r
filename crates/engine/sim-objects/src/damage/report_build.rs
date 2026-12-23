//! `d9490`, the damage report built from a record and an instance's frame,
//! as a typed kernel (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage instance
//! callees"). Read at its address with `h2 disasm`: `eax` the report
//! (`0x54` bytes), `edi` the frame, `esi` the record; one stack word, the
//! victim. `eax` is whatever the last callee left.
//!
//! The report copies the record's tag (`+0`, to `+8`), points (`+30`, to
//! `+24`; `+08`, to `+0c`), the share times the amount (`+5c * +54`, to
//! `+34`), `+58` (to `+38`), `+60` (to `+4c`), the point `+48` (when the
//! record's flag byte `+4` has bit 0) or `+3c` (to `+18`), and `+84` (a
//! byte, to `+0`); and the frame's `+28` (to `+44`), `+20` (to `+48`),
//! the sign-extended word `+08` (to `+3c`) and the word `+10` (to `+40`).
//! Its flag word (`+4`) is built from the frame's flag byte (`+30`:
//! bits 0, 2, 3, 4, 6 and 7 to the report's bits 0, 10, 1, 4, 6 and 7), the
//! frame's dword bit 9 (to 8), the record's flags (bits 0, 7, 4 and 13 to
//! the report's bits 2, 11, 5 and 9) and the frame's `+18` float, strictly
//! over 0 (to 3).
//!
//! Then a unit victim runs `c9e70(victim, frame flags, record, report)`;
//! a victim of type 12 runs `119280(victim, frame flags)` with the report in `ebx`.

use std::future::Future;

use guest_layout::{DamageReport, Datum};

use super::guest::{GuestMem, IMAGE_ZERO, unit_kind};
use super::record::{DamageRecord, InstanceFrame};
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The report's size.
pub const REPORT_BYTES: usize = 0x54;
/// The object type whose victims run `119280`.
pub const KIND_SPECIAL: u8 = 12;

guest_layout::layout! {
    /// The report's words [`DamageReport`] does not name.
    struct ReportTail: 0x54 {
        /// The record's multiplier times its share.
        AMOUNT amount @ 0x34: f32,
        /// The record's weight.
        WEIGHT weight @ 0x38: f32,
        /// The frame's section, sign-extended.
        SECTION section @ 0x3c: u32,
        /// The frame's node word.
        NODE node @ 0x40: u16,
        /// Cleared.
        END end @ 0x50: u32,
    }
}

/// The frame's flag byte bits and the report flags they set: bits 0, 2, 3,
/// 4, 6 and 7.
const FRAME_BYTE_BITS: [(u8, u32); 6] = [(1, 1), (4, 0x400), (8, 2), (0x10, 0x10), (0x40, 0x40), (0x80, 0x80)];
/// The record's flag byte bits and the report flags they set: bits 7, 0
/// and 4.
const RECORD_BYTE_BITS: [(u8, u32); 3] = [(0x80, 0x800), (1, 4), (0x10, 0x20)];
/// The record's flag bit 13 and the report flag it sets.
const RECORD_BIT_13: (u32, u32) = (1 << 13, 0x200);
/// The frame's flag bit 9 and the report flag it sets.
const FRAME_BIT_9: (u32, u32) = (1 << 9, 0x100);
/// The report flag a positive first scale sets.
const FIRST_SCALE_POSITIVE: u32 = 8;

/// The calls the report makes.
pub trait ReportHost: GuestMem {
    /// `c9e70(ebx: report; stack: victim, frame flags, record, report)`.
    fn unit_report(&mut self, victim: Datum, flags: u32, record: u32, report: u32) -> impl Future<Output = ()> + Send;
    /// `119280(eax: victim, ebx: report; stack: frame flags)`.
    fn special_report(&mut self, victim: Datum, flags: u32, report: u32) -> impl Future<Output = ()> + Send;
}

fn copy3<H: GuestMem>(h: &mut H, from: u32, to: u32) {
    for i in 0..3 {
        let v = h.read_u32(from.wrapping_add(i * 4));
        h.write_u32(to.wrapping_add(i * 4), v);
    }
}

/// `d9490 (eax: report, edi: frame, esi: record; stack: victim)`.
pub async fn build_report<H: ReportHost>(h: &mut H, report: u32, frame: u32, record: u32, victim: Datum) {
    let body = h.body(victim);
    h.set_field(report, DamageReport::FLAGS, 0);
    let tag = h.field(record, DamageRecord::DEFINITION);
    h.set_field(report, DamageReport::EFFECT, Datum(tag));
    let v = h.field(frame, InstanceFrame::BODY_TAKEN).to_bits();
    h.write_u32(DamageReport::BODY.at(report), v);
    let v = h.field(frame, InstanceFrame::SHIELD_TAKEN).to_bits();
    h.write_u32(DamageReport::SHIELD.at(report), v);
    copy3(h, DamageRecord::POINT.at(record), DamageReport::ORIGIN.at(report));
    copy3(h, DamageRecord::OWNER_PLAYER.at(record), DamageReport::OWNER_PLAYER.at(report));
    let amount = h.field(record, DamageRecord::MULTIPLIER) * h.field(record, DamageRecord::SHARE);
    h.set_field(report, ReportTail::AMOUNT, amount);
    let v = h.field(record, DamageRecord::WEIGHT).to_bits();
    h.write_u32(ReportTail::WEIGHT.at(report), v);
    let word = i32::from(h.field(frame, InstanceFrame::SECTION) as i16);
    h.set_field(report, ReportTail::SECTION, word as u32);
    let v = h.read_u16(InstanceFrame::NODE.at(frame));
    h.set_field(report, ReportTail::NODE, v);
    let v = h.field(record, DamageRecord::DISTANCE).to_bits();
    h.write_u32(DamageReport::DISTANCE.at(report), v);
    h.set_field(report, ReportTail::END, 0);

    let rflags = h.field(record, DamageRecord::FLAG_BYTE);
    let source = if rflags & 1 != 0 { DamageRecord::TO_CENTRE } else { DamageRecord::TO_NEAR };
    copy3(h, source.at(record), DamageReport::DIRECTION.at(report));
    let v = h.field(record, DamageRecord::TEAM_BYTE);
    h.set_field(report, DamageReport::CODE, v);

    let fb = h.field(frame, InstanceFrame::FLAG_BYTE);
    let mut bits = 0u32;
    for (from, to) in FRAME_BYTE_BITS {
        if fb & from != 0 {
            bits |= to;
        }
    }
    for (from, to) in RECORD_BYTE_BITS {
        if rflags & from != 0 {
            bits |= to;
        }
    }
    let rword = h.field(record, DamageRecord::FLAGS);
    if rword & RECORD_BIT_13.0 != 0 {
        bits |= RECORD_BIT_13.1;
    }
    let fword = h.field(frame, InstanceFrame::FLAGS);
    if fword & FRAME_BIT_9.0 != 0 {
        bits |= FRAME_BIT_9.1;
    }
    if h.field(frame, InstanceFrame::FIRST_SCALE) > h.f32_at(IMAGE_ZERO) {
        bits |= FIRST_SCALE_POSITIVE;
    }
    h.set_field(report, DamageReport::FLAGS, bits);

    let kind = h.field(body, ObjectCore::BODY_KIND);
    if unit_kind(kind) {
        h.unit_report(victim, fword, record, report).await;
    } else if (1u32 << (kind & 31)) & (1 << KIND_SPECIAL) != 0 {
        h.special_report(victim, fword, report).await;
    }
}

#[cfg(test)]
mod tests;
