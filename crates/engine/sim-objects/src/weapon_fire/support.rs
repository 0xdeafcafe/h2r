//! The support velocity `109e00` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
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

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::Obje;

use super::{NONE, callee};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The guest globals the support velocity reads.
pub mod global {
    /// The mover table's pointer.
    pub const MOVERS: u32 = 0x0051_07f0;
}

use global::*;

/// The mover count in the table.
const COUNT: Off<i32> = Off::new(0x1d80);
/// The support ids of the movers, a dword each.
const IDS: Off<[u32; 32]> = Off::new(0x1d00);
/// The movers' first record; a record is [`Mover::SIZE`] bytes.
const RECORDS: u32 = 0;

guest_layout::layout! {
    /// A mover record in the table.
    pub struct Mover: 0xe8 {
        /// The centre the object's position is taken relative to.
        CENTRE centre @ 0x0c: [f32; 3],
        /// The velocity the support adds.
        VELOCITY velocity @ 0x24: [f32; 3],
        /// The angular vector `[c, a, b]`.
        ANGULAR angular @ 0x3c: [f32; 3],
        /// Whether the record is active.
        ACTIVE active @ 0xe5: u8,
    }
}

/// A vector in guest memory.
const VECTOR: Off<[f32; 3]> = Off::new(0);
/// [`ObjectCore::PHYSICS_FLAGS`] bits that give the root a support record.
const SUPPORTED_A: u8 = 1 << 1;
const SUPPORTED_B: u8 = 1 << 2;
/// [`Obje::FLAGS`] bit 7 of the id's definition, which the flag byte asks
/// for.
const ID_FLAG: u16 = 1 << 7;

/// `109e00`. `frame` is the entry's `esp`: the position's out vector is the
/// 12 bytes at `frame - 0xc`, and the guest call goes below the frame's
/// `0x24` bytes.
pub async fn support_velocity<H: Callout>(h: &mut H, frame: u32, object: u32, out: u32, flag: u8) -> bool {
    let mut root = NONE;
    if object != NONE {
        let mut o = object;
        loop {
            root = o;
            let parent = h.field(h.body(Datum(o)), ObjectCore::PARENT).0;
            if parent == NONE {
                break;
            }
            o = parent;
        }
    }
    let rb = h.body(Datum(root));
    let flags = h.field(rb, ObjectCore::PHYSICS_FLAGS);
    if flags & SUPPORTED_A == 0 && flags & SUPPORTED_B == 0 {
        return false;
    }
    let key = h.field(rb, ObjectCore::WOKEN_BY).0;
    let table = h.read_u32(MOVERS);
    let mut count = h.field(table, COUNT);
    if count <= 0 {
        return false;
    }
    let position = frame.wrapping_sub(0xc);
    let mut found = false;
    let mut i = 0u32;
    while (i as i32) < count {
        let skip = h.element(table, IDS, i) != key || {
            // The flag byte asks for the id's definition flag.
            flag != 0 && {
                let d = h.definition(h.field(h.body(Datum(key)), ObjectCore::DEFINITION).0);
                h.field(d, Obje::FLAGS) & ID_FLAG == 0
            }
        };
        let record = table.wrapping_add(RECORDS).wrapping_add(i.wrapping_mul(Mover::SIZE));
        if !skip && h.field(record, Mover::ACTIVE) != 0 {
            h.call("support velocity world position b9dd0", GuestCall::new(callee::WORLD_POSITION).eax(object).esi(position)).await;
            let [x, y, z] = h.field(position, VECTOR);
            let dy = y - h.element(record, Mover::CENTRE, 1);
            let dx = x - h.element(record, Mover::CENTRE, 0);
            let dz = z - h.element(record, Mover::CENTRE, 2);
            let (a, b, c) = (h.element(record, Mover::ANGULAR, 1), h.element(record, Mover::ANGULAR, 2), h.element(record, Mover::ANGULAR, 0));
            let t4 = a * dx;
            let x0 = dx * b;
            let y2 = dy * c;
            let y1 = dy * b;
            let y2 = y2 - t4;
            let z4 = dz * c;
            let x0 = x0 - z4;
            let t4 = a * dz;
            let t4 = t4 - y1;
            h.set_element(out, VECTOR, 1, x0);
            h.set_element(out, VECTOR, 2, y2);
            h.set_element(out, VECTOR, 0, t4);
            let vx = h.element(record, Mover::VELOCITY, 0) + t4;
            h.set_element(out, VECTOR, 0, vx);
            let vy = h.element(record, Mover::VELOCITY, 1) + x0;
            h.set_element(out, VECTOR, 1, vy);
            let vz = h.element(record, Mover::VELOCITY, 2) + y2;
            h.set_element(out, VECTOR, 2, vz);
            found = true;
        }
        count = h.field(table, COUNT);
        i += 1;
    }
    found
}
