//! The vehicle's contact gather `205be0`, as a typed kernel
//! (docs/rewrites/sim-objects/object-update-bodies-units.md, "Vehicle contact gather"),
//! transcribed from `h2 disasm`. Every guest callee stays one [`Callout`]
//! with the registers and stack arguments retail sets; the frame is
//! retail's, so a callee handed a pointer into it (the velocity, the marker
//! block, the shape's vector block) sees what retail wrote there.
//!
//! `205be0 (stack: buffer, object) -> al`; `ret 8`. `al` is whether the
//! gather ran: none when the body has no physics row (`+b4` none), the
//! definition's `+2ac` has bit 0 set or the row's count (`+74`) is not
//! positive. The buffer it fills (`buffer` below):
//!
//! | At | Holds |
//! |---|---|
//! | `+0`, `+4` | the object and the definition's `+2ac` address |
//! | `+8` | the world matrix (`ba160`, `0x34` bytes) |
//! | `+60` | the physics node's `+70`, `+74`, `+78` (as three words, `+60` first) |
//! | `+6c`, `+70` | the row's value `1d0bb0` answers; zero |
//! | `+74` | the body's velocity (`+1b0`) |
//! | `+80` | the velocity in the matrix's frame, made unit (`30bf0`) |
//! | `+8c` | zero |
//! | `+90`.. | `count * 0xa8` zero bytes, then `count` entries of `0xa8` bytes from `+c4 - 0x34` (the matrix, the marker's position at `+0`, a vector at `+50`, a flag byte at `+4d`), `count` the definition's `+2e8` |
//! | `+b10`.. | `count2 * 0xd8` zero bytes, then `count2` entries from `+b44 - 0x34` (the matrix, the position at `+0`, bytes at `+4e` and `+7f`), `count2` the definition's `+2f0` |
//!
//! The row's own markers (`b8d30`) give each entry its position. The frame
//! is `0xa8` bytes of locals and four saved registers below them; `t` is
//! `ESP` after the `sub`, and a retail `[esp + x]` is `t + x - d` with `d`
//! the bytes pushed so far (`0x10` through the loops).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE};
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// Bytes of locals; the saved registers lie below `t`.
pub const FRAME_BYTES: u32 = 0xa8;
/// Bytes of the saved registers `esi`, `edi`, `ebp` and `ebx`.
pub const SAVED_BYTES: u32 = 0x10;

/// The guest functions, globals and constants.
pub mod addr {
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    pub const ROW_PREPARE: u32 = 0x001d_0b20;
    pub const ROW_VALUE: u32 = 0x001d_0bb0;
    pub const WORLD_MATRIX: u32 = 0x000b_a160;
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    pub const MARKER: u32 = 0x000b_8d30;
    pub const ROW_FINISH: u32 = 0x001c_fac0;
    pub const ROW_PLACE: u32 = 0x001c_fb90;
    /// The pointer to the table of rows of `0xa0` bytes (`[+44]`).
    pub const ROWS: u32 = 0x0051_e9b8;
}
use addr::*;

/// Copies thirteen words from `from` to `to` (`rep movsd`).
fn copy13<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32) {
    for i in 0..13 {
        let v = h.read_u32(from.wrapping_add(4 * i));
        h.write_u32(to.wrapping_add(4 * i), v);
    }
}

/// `n` zero bytes from `at` (`rep stosd` then `rep stosb`).
fn zero<H: GuestMem + ?Sized>(h: &mut H, at: u32, n: u32) {
    for i in 0..n >> 2 {
        h.write_u32(at.wrapping_add(4 * i), 0);
    }
    for i in 0..n & 3 {
        h.write_u8(at.wrapping_add(n & !3).wrapping_add(i), 0);
    }
}

/// `205be0`; the `al` it answers. `entry` is the callee's `ESP` at its
/// first instruction.
pub async fn gather<H: Callout>(h: &mut H, entry: u32, buffer: u32, object: u32) -> u8 {
    // `sub esp, 0a8h`; four registers are pushed below.
    let t = entry.wrapping_sub(FRAME_BYTES);
    h.enter(t.wrapping_sub(SAVED_BYTES));
    let l = move |o: u32| t.wrapping_add(o);

    let header = h.header(Datum(object));
    h.write_u32(l(0x0c), (object & 0xffff).wrapping_mul(12));
    let body = h.read_u32(header.wrapping_add(8));
    let def = h.definition(h.read_u32(body));
    h.write_u32(l(0x10), body);
    let handle = h.read_u32(body.wrapping_add(0xb4));
    let dp = def.wrapping_add(0x2ac);
    h.write_u32(l(0x08), dp);
    if handle == NONE {
        return 0;
    }
    let table = h.read_u32(h.read_u32(ROWS).wrapping_add(0x44));
    let row = table.wrapping_add((handle & 0xffff).wrapping_mul(5) << 5);
    h.write_u32(l(0x14), row);
    if h.read_u8(dp) & 1 != 0 || (h.read_u32(row.wrapping_add(0x74)) as i32) <= 0 {
        return 0;
    }

    // The body's velocity, the row's node and the world matrix.
    h.call("gather velocity ba1d0", GuestCall::new(ROOT_VELOCITY).eax(object).ecx(l(0x20)).args([0])).await;
    h.call("gather row prepare 1d0b20", GuestCall::new(ROW_PREPARE).eax(0).ecx(row).esi(buffer.wrapping_add(0x3c))).await;
    let node = h.read_u32(h.read_u32(h.read_u32(row.wrapping_add(0x70)).wrapping_add(0x40)).wrapping_add(0x3c));
    let (w70, w74, w78) = (h.read_u32(node.wrapping_add(0x70)), h.read_u32(node.wrapping_add(0x74)), h.read_u32(node.wrapping_add(0x78)));
    h.write_u32(buffer.wrapping_add(0x60), w70);
    h.write_u32(buffer.wrapping_add(0x64), w74);
    h.write_u32(buffer.wrapping_add(0x68), w78);
    h.write_u32(buffer, object);
    h.write_u32(buffer.wrapping_add(4), dp);
    let value = h.call("gather row value 1d0bb0", GuestCall::new(ROW_VALUE).eax(0).ecx(row)).await.xmm0 as u32;
    h.write_u32(buffer.wrapping_add(0x6c), value);
    h.write_u32(buffer.wrapping_add(0x70), 0);
    let m = buffer.wrapping_add(8);
    h.call("gather world matrix ba160", GuestCall::new(WORLD_MATRIX).eax(object).args([m])).await;

    // The velocity in the matrix's frame, scaled when the matrix's first
    // word is not one.
    let o = buffer.wrapping_add(0x80);
    {
        let mut s = Sse::new();
        let (m0, one) = (h.f32_at(m), h.f32_at(ONE));
        let (mut x0, mut x1, mut x2) = (h.f32_at(l(0x20)), h.f32_at(l(0x24)), h.f32_at(l(0x28)));
        if s.differs(m0, one) {
            let r = s.div(one, m0);
            x0 = s.mul(x0, r);
            x1 = s.mul(x1, r);
            x2 = s.mul(x2, r);
        }
        let mf = |h: &H, i: u32| h.f32_at(m.wrapping_add(4 * i));
        let (a, b) = (s.mul(mf(h, 3), x2), s.mul(mf(h, 2), x1));
        let sum = s.add(a, b);
        let c = s.mul(mf(h, 1), x0);
        let r0 = s.add(sum, c);
        let (a, b) = (s.mul(mf(h, 6), x2), s.mul(mf(h, 5), x1));
        let sum = s.add(a, b);
        let c = s.mul(mf(h, 4), x0);
        let r1 = s.add(sum, c);
        let a = s.mul(mf(h, 9), x2);
        let b = s.mul(mf(h, 8), x1);
        let c = s.mul(mf(h, 7), x0);
        let sum = s.add(a, b);
        let r2 = s.add(sum, c);
        h.put_f32(o, r0);
        h.put_f32(o.wrapping_add(4), r1);
        h.put_f32(o.wrapping_add(8), r2);
    }
    h.call("gather normalise 30bf0", GuestCall::new(NORMALIZE).eax(o)).await;

    h.write_u32(buffer.wrapping_add(0x8c), 0);
    let body_again = h.read_u32(l(0x10));
    for i in 0..3 {
        let v = h.read_u32(body_again.wrapping_add(0x1b0 + 4 * i));
        h.write_u32(buffer.wrapping_add(0x74 + 4 * i), v);
    }
    // The cleared blocks.
    zero(h, buffer.wrapping_add(0x90), h.read_u32(dp.wrapping_add(0x3c)).wrapping_mul(0xa8));
    zero(h, buffer.wrapping_add(0xb10), h.read_u32(dp.wrapping_add(0x44)).wrapping_mul(0xd8));

    // The body's records (`f6670`'s: `+11a` and a tenth of `+118`).
    let w118 = i32::from(h.read_u16(body.wrapping_add(0x118)) as i16);
    let w11a = i32::from(h.read_u16(body.wrapping_add(0x11a)) as i16);
    let records = body.wrapping_add(w11a as u32).wrapping_add(((w118 / 10) as u32).wrapping_mul(2));
    h.write_u32(l(0x1c), records);
    h.write_u32(l(0x0c), 0);

    // The first array: one marker per row of the definition's `+2ec`.
    let count = h.read_u32(dp.wrapping_add(0x3c)) as i32;
    if count > 0 {
        let (mut off, mut dst, mut k) = (0u32, buffer.wrapping_add(0xc4), 0i32);
        h.write_u32(l(0x00), off);
        h.write_u32(l(0x04), dst);
        loop {
            let marker = h.read_u32(h.read_u32(dp.wrapping_add(0x40)).wrapping_add(off));
            h.call(
                "gather marker b8d30",
                GuestCall::new(MARKER).ecx(object & !0xff).ebx(l(0x38)).args([object, marker, 1]),
            )
            .await;
            let found = h.read_u16(l(0x38)) == 0;
            copy13(h, m, dst.wrapping_sub(0x34));
            for i in 0..3 {
                let v = h.read_u32(l(0x98 + 4 * i));
                h.write_u32(dst.wrapping_add(4 * i), v);
                let v = h.read_u32(l(0x64 + 4 * i));
                h.write_u32(dst.wrapping_add(0x50 + 4 * i), v);
            }
            h.write_u8(dst.wrapping_add(0x4d), u8::from(found));
            dst = dst.wrapping_add(0xa8);
            h.write_u32(l(0x04), dst);
            k += 1;
            off = off.wrapping_add(0x4c);
            h.write_u32(l(0x0c), k as u32);
            h.write_u32(l(0x00), off);
            if k >= h.read_u32(dp.wrapping_add(0x3c)) as i32 {
                break;
            }
        }
    }

    // The second array.
    h.write_u32(l(0x0c), 0);
    let count2 = h.read_u32(dp.wrapping_add(0x44)) as i32;
    if count2 > 0 {
        let (mut off, mut dst, mut k) = (0u32, buffer.wrapping_add(0xb44), 0i32);
        h.write_u32(l(0x04), off);
        h.write_u32(l(0x00), dst);
        loop {
            let rows = h.read_u32(dp.wrapping_add(0x48));
            let marker = h.read_u32(rows.wrapping_add(off));
            let rowptr = rows.wrapping_add(off);
            h.write_u32(l(0x18), rowptr);
            h.call(
                "gather marker b8d30",
                GuestCall::new(MARKER).ecx(marker & !0xff).ebx(l(0x38)).args([object, marker, 1]),
            )
            .await;
            copy13(h, m, dst.wrapping_sub(0x34));
            for i in 0..3 {
                let v = h.read_u32(l(0x98 + 4 * i));
                h.write_u32(dst.wrapping_add(4 * i), v);
            }
            let flags = h.read_u32(rowptr.wrapping_add(4));
            let on = flags >> 4 & 1 != 0 && h.read_u8(h.read_u32(l(0x10)).wrapping_add(0x348)) >> 5 & 1 != 0;
            h.write_u8(dst.wrapping_add(0x4e), u8::from(on));
            let link = h.read_u32(rowptr.wrapping_add(0x48));
            if flags >> 5 & 1 != 0 && link != NONE {
                let recs = h.read_u32(l(0x1c));
                let byte = h.read_u8(recs.wrapping_add(link.wrapping_mul(8)).wrapping_add(1)) as i8;
                if i16::from(byte) >= h.read_u16(rowptr.wrapping_add(0x42)) as i16 {
                    h.write_u8(dst.wrapping_add(0x7f), 1);
                }
            }
            k += 1;
            off = off.wrapping_add(0x4c);
            dst = dst.wrapping_add(0xd8);
            h.write_u32(l(0x00), dst);
            h.write_u32(l(0x0c), k as u32);
            h.write_u32(l(0x04), off);
            if k >= h.read_u32(dp.wrapping_add(0x44)) as i32 {
                break;
            }
        }
    }

    // The row finished, then (with a shape that takes it) placed.
    h.call("gather row finish 1cfac0", GuestCall::new(ROW_FINISH).eax(m).ecx(row)).await;
    if h.read_u32(dp.wrapping_add(0x4c)) != 0 {
        let shape = h.read_u32(dp.wrapping_add(0x50));
        if h.read_u8(shape.wrapping_add(0x3c)) & 1 != 0 {
            let s = shape.wrapping_add(0x48);
            for (from, to) in [(0, 0x20), (4, 0x24), (8, 0x28), (0xc, 0x2c), (0x10, 0x30), (0x14, 0x34)] {
                let v = h.read_u32(s.wrapping_add(from));
                h.write_u32(l(to), v);
            }
            h.call("gather row place 1cfb90", GuestCall::new(ROW_PLACE).eax(l(0x20)).ecx(m).esi(row)).await;
        }
    }
    1
}
