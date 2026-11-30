//! The support velocity `109e00` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`. The only callee is the object's world position
//! `b9dd0` (typed, `OBJECT_WORLD_POSITION`).
//!
//! `109e00 (stack: object, out, flag byte) -> al`; `ret 0c`.
//!
//! The object's root (the end of its parent chain `+14`) has a support
//! record id at `+b8` when its flags word `+c0` has bit 1 or bit 2 set. The
//! mover table (`[5107f0]`: count `+1d80`, ids from `+1d00`, records of
//! `e8` bytes from `+40`) is searched for every record with that id (and,
//! with the flag byte, whose id's definition byte `+2` has bit 7 set) whose
//! byte `+a5` is set. For each, the object's world position relative to the
//! record's centre is rotated by the record's angular vector and added to
//! the record's velocity, into `out`; the answer is 1 when any record
//! wrote it. The later of several matching records wins.
//!
//! The record's fields, relative to `edi` (the record plus `40`): the
//! centre at `-34`, `-30`, `-2c`; the velocity at `-1c`, `-18`, `-14`; the
//! angular vector at `0`, `+4`, `-4` (a, b, c below).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::{NONE, addr};
use crate::callout::Callout;
use crate::damage::guest::GuestMem;

/// The mover table's pointer.
pub const MOVERS: u32 = 0x0051_07f0;

/// `109e00`. `frame` is the entry's `esp`: the position's out vector is the
/// 12 bytes at `frame - 0xc`, and the guest call goes below the frame's
/// `0x24` bytes.
pub async fn support_velocity<H: Callout>(h: &mut H, frame: u32, object: u32, out: u32, flag: u8) -> bool {
    let mut root = NONE;
    if object != NONE {
        let mut o = object;
        loop {
            root = o;
            let parent = h.read_u32(h.body(Datum(o)).wrapping_add(0x14));
            if parent == NONE {
                break;
            }
            o = parent;
        }
    }
    let rb = h.body(Datum(root));
    let flags = h.read_u16(rb.wrapping_add(0xc0)) as u8;
    if flags & 2 == 0 && (flags >> 2) & 1 == 0 {
        return false;
    }
    let key = h.read_u32(rb.wrapping_add(0xb8));
    let table = h.read_u32(MOVERS);
    let mut count = h.read_u32(table.wrapping_add(0x1d80)) as i32;
    if count <= 0 {
        return false;
    }
    let position = frame.wrapping_sub(0xc);
    let mut found = false;
    let mut i = 0u32;
    while (i as i32) < count {
        let skip = h.read_u32(table.wrapping_add(0x1d00).wrapping_add(4 * i)) != key || {
            // The flag byte asks for the id's definition flag.
            flag != 0 && {
                let d = h.definition(h.read_u32(h.body(Datum(key))));
                h.read_u8(d.wrapping_add(2)) >> 7 == 0
            }
        };
        let record = table.wrapping_add(0x40).wrapping_add(i.wrapping_mul(0xe8));
        if !skip && h.read_u8(record.wrapping_add(0xa5)) != 0 {
            h.call("support velocity world position b9dd0", GuestCall::new(addr::WORLD_POSITION).eax(object).esi(position)).await;
            let at = |d: i32| record.wrapping_add(d as u32);
            let (x, y, z) = (h.f32_at(position), h.f32_at(position.wrapping_add(4)), h.f32_at(position.wrapping_add(8)));
            let dy = y - h.f32_at(at(-0x30));
            let dx = x - h.f32_at(at(-0x34));
            let dz = z - h.f32_at(at(-0x2c));
            let (a, b, c) = (h.f32_at(at(0)), h.f32_at(at(4)), h.f32_at(at(-4)));
            let t4 = a * dx;
            let x0 = dx * b;
            let y2 = dy * c;
            let y1 = dy * b;
            let y2 = y2 - t4;
            let z4 = dz * c;
            let x0 = x0 - z4;
            let t4 = a * dz;
            let t4 = t4 - y1;
            h.put_f32(out.wrapping_add(4), x0);
            h.put_f32(out.wrapping_add(8), y2);
            h.put_f32(out, t4);
            let vx = h.f32_at(at(-0x1c)) + t4;
            h.put_f32(out, vx);
            let vy = h.f32_at(at(-0x18)) + x0;
            h.put_f32(out.wrapping_add(4), vy);
            let vz = h.f32_at(at(-0x14)) + y2;
            h.put_f32(out.wrapping_add(8), vz);
            found = true;
        }
        count = h.read_u32(table.wrapping_add(0x1d80)) as i32;
        i += 1;
    }
    found
}
