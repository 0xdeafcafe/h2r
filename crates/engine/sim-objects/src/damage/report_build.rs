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

use guest_layout::Datum;

use super::guest::{GuestMem, ZERO, unit_kind};

/// The report's size.
pub const REPORT_BYTES: usize = 0x54;
/// The object type whose victims run `119280`.
pub const KIND_SPECIAL: u8 = 12;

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
    let at = |o: u32| report.wrapping_add(o);
    h.write_u32(at(4), 0);
    let tag = h.read_u32(record);
    h.write_u32(at(8), tag);
    let v = h.read_u32(frame.wrapping_add(0x28));
    h.write_u32(at(0x44), v);
    let v = h.read_u32(frame.wrapping_add(0x20));
    h.write_u32(at(0x48), v);
    copy3(h, record.wrapping_add(0x30), at(0x24));
    copy3(h, record.wrapping_add(0x08), at(0x0c));
    let amount = h.f32_at(record.wrapping_add(0x5c)) * h.f32_at(record.wrapping_add(0x54));
    h.put_f32(at(0x34), amount);
    let v = h.read_u32(record.wrapping_add(0x58));
    h.write_u32(at(0x38), v);
    let word = i32::from(h.read_u16(frame.wrapping_add(8)) as i16);
    h.write_u32(at(0x3c), word as u32);
    let v = h.read_u16(frame.wrapping_add(0x10));
    h.write_u16(at(0x40), v);
    let v = h.read_u32(record.wrapping_add(0x60));
    h.write_u32(at(0x4c), v);
    h.write_u32(at(0x50), 0);

    let rflags = h.read_u8(record.wrapping_add(4));
    let source = if rflags & 1 != 0 { 0x48 } else { 0x3c };
    copy3(h, record.wrapping_add(source), at(0x18));
    let v = h.read_u8(record.wrapping_add(0x84));
    h.write_u8(at(0), v);

    let fb = h.read_u8(frame.wrapping_add(0x30));
    let mut bits = 0u32;
    if fb & 1 != 0 {
        bits = 1;
    }
    if fb & 4 != 0 {
        bits |= 0x400;
    }
    if fb & 8 != 0 {
        bits |= 2;
    }
    if rflags & 0x80 != 0 {
        bits |= 0x800;
    }
    if rflags & 1 != 0 {
        bits |= 4;
    }
    if fb & 0x10 != 0 {
        bits |= 0x10;
    }
    if rflags & 0x10 != 0 {
        bits |= 0x20;
    }
    if fb & 0x40 != 0 {
        bits |= 0x40;
    }
    if fb & 0x80 != 0 {
        bits |= 0x80;
    }
    let rword = h.read_u32(record.wrapping_add(4));
    if (rword >> 8) & 0x20 != 0 {
        bits |= 0x200;
    }
    let fword = h.read_u32(frame.wrapping_add(0x30));
    if fword & 0x200 != 0 {
        bits |= 0x100;
    }
    if h.f32_at(frame.wrapping_add(0x18)) > h.f32_at(ZERO) {
        bits |= 8;
    }
    h.write_u32(at(4), bits);

    let kind = h.read_u8(body.wrapping_add(0xaa));
    if unit_kind(kind) {
        h.unit_report(victim, fword, record, report).await;
    } else if (1u32 << (kind & 31)) & 0x1000 != 0 {
        h.special_report(victim, fword, report).await;
    }
}

#[cfg(test)]
mod tests;
