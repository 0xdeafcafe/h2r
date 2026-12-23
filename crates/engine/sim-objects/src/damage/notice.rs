//! `db210`, a damage record's notice of the passengers of a unit, as a typed
//! kernel (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage instance callees"). Read at
//! its address with `h2 disasm`: two stack words (`ret 8`), the record
//! (`0x88` bytes) and the object; `eax` is not defined.
//!
//! The record is copied into the frame with bit 9 of its flags (`+4`) set;
//! the copy is what is applied. Each unit child of the object (`d05c0`
//! steps the iterator in the frame: the first child at `+0`, the current
//! one at `+4`) with a section index (`+1fc`, not -1) other than the
//! record's causer (`+18`), and its owner (`+0c`) when the damage
//! definition's flag word (`+14`) has bit 0, and passing the team test
//! (`1df560`) when it has bit 3, takes the row of the object's information
//! (`+d8` count, `+dc` rows of `0x14` bytes) whose key (`+0`) is the key of
//! the section's entry (the object's definition `+1cc`, `0xb0` bytes
//! apiece, `+4`). The squared distance between the record's point (`+30`)
//! and the child's (`+30`) is compared with the row's `+8` squared: inside,
//! the amount is the row's `+0c` times the definition's `+48`; outside,
//! `+10` times `+4c`. The copy's `+5c` becomes the record's times that
//! amount, and the copy is applied to the child (`d7b80`, nodes, part and
//! marker -1, extra 0). Then each vehicle child of the object (`+10` first,
//! `+0c` next) whose definition links a definition with a block (`+60`
//! count over 0, `+64` data) is told the same way, in a frame below.

use std::future::Future;
use std::pin::Pin;

use guest_layout::Datum;
use sim_tags::generated::layout::{
    Hlmt, HlmtNewDamageInfoDamageSeats as SeatRow, Jpt, Obje, Vehi, VehiSeats, HlmtNewDamageInfo as Information,
};

use super::guest::GuestMem;
use super::owner_chain::{RECORDS, global::OBJECTS};
use super::record::flags::AREA_PASS;
use super::record::{ChildIterator, DamageRecord};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;

/// The retail frame from `f` to the return address, and where a callee's
/// frame lies below the caller's.
pub const FRAME_BYTES: u32 = 0xbc;
pub const CHILD_FRAME_DELTA: u32 = 0xc8;
/// The frame's pieces, from `f`.
pub mod local {
    pub const ITERATOR: u32 = 0x24;
    pub const COPY: u32 = 0x34;
}
/// The record's size, in dwords.
const RECORD_DWORDS: u32 = DamageRecord::SIZE / 4;
/// How far below `f` the callee's frame lies: the four argument words and
/// the saved registers.
const CALL_DEPTH: u32 = 0x20;
/// [`Jpt::DAMAGE_FLAGS`] bit 0: a child that is the record's owner is skipped.
const SKIPS_OWNER: u32 = 1;
/// [`Jpt::DAMAGE_FLAGS`] bit 3: a child must pass the team test.
const TEAM_TESTED: u32 = 1 << 3;
/// The type mask of a vehicle.
const VEHICLES: u32 = 2;

/// The calls the notice makes.
pub trait NoticeHost: GuestMem {
    /// `d05c0(esi: iterator)`: steps to the next unit child, answering
    /// whether there was one (`eax`), and leaves it at the iterator's `+4`.
    fn next_child(&mut self, iterator: u32) -> impl Future<Output = bool> + Send;
    /// `1df560(ecx, esi)`: the team test (`al`).
    fn team_test(&mut self, ecx: u32, esi: u32) -> impl Future<Output = bool> + Send;
    /// `d7b80(stack: record, object, -1, -1, -1, 0)`.
    fn apply(&mut self, record: u32, object: Datum) -> impl Future<Output = ()> + Send;
}

/// `db210 (record: stack 0, object: stack 1)`, in the retail frame whose
/// lowest address is `f`.
pub fn notice<'a, H: NoticeHost + Send>(
    h: &'a mut H,
    f: u32,
    record: u32,
    object: Datum,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        h.enter(f.wrapping_sub(CALL_DEPTH));
        let rec_def = h.definition(h.field(record, DamageRecord::DEFINITION));
        let body = h.body(object);
        let info = h.info(object);
        let obj_def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
        let copy = f.wrapping_add(local::COPY);
        let iterator = f.wrapping_add(local::ITERATOR);
        for k in 0..RECORD_DWORDS {
            let v = h.read_u32(record.wrapping_add(k * 4));
            h.write_u32(copy.wrapping_add(k * 4), v);
        }
        h.set_field(iterator, ChildIterator::OBJECT, object.raw());
        h.set_field(iterator, ChildIterator::CHILD, u32::MAX);
        h.set_field(iterator, ChildIterator::WORD, 0xffff);
        let first = h.field(body, ObjectCore::FIRST_CHILD).0;
        h.set_field(iterator, ChildIterator::NEXT, first);
        let flags = h.field(copy, DamageRecord::FLAGS);
        h.set_field(copy, DamageRecord::FLAGS, flags | AREA_PASS);

        while h.next_child(iterator).await {
            let c = Datum(h.field(iterator, ChildIterator::CHILD));
            let cb = h.body(c);
            let section = h.field(kind_part(cb), UnitPart::SEAT);
            let (centre, point) = (ObjectCore::BOUND_CENTER.at(cb), DamageRecord::POINT.at(record));
            let dx = h.f32_at(centre) - h.f32_at(point);
            let dy = h.f32_at(centre.wrapping_add(4)) - h.f32_at(point.wrapping_add(4));
            let dz = h.f32_at(centre.wrapping_add(8)) - h.f32_at(point.wrapping_add(8));
            let squared = dz * dz + dy * dy + dx * dx;
            if section == -1 || c.raw() == h.field(record, DamageRecord::SKIPPED_OBJECT).0 {
                continue;
            }
            let rule = h.field(rec_def, Jpt::DAMAGE_FLAGS);
            if rule & SKIPS_OWNER != 0 && c.raw() == h.field(record, DamageRecord::OWNER_OBJECT).0 {
                continue;
            }
            if rule & TEAM_TESTED != 0 {
                let table = h.field(h.read_u32(OBJECTS), RECORDS);
                let cx = (table & 0xffff_0000) | u32::from(h.field(kind_part(cb), UnitPart::TEAM) as u16);
                let si = (iterator & 0xffff_0000) | u32::from(h.field(record, DamageRecord::OWNER_TEAM) as u16);
                if !h.team_test(cx, si).await {
                    continue;
                }
            }
            let index = i32::from(section) as u32;
            let table = h.field(obj_def, Vehi::SEATS);
            let key = h.field(index.wrapping_mul(VehiSeats::SIZE).wrapping_add(table), VehiSeats::LABEL);
            let count = h.field(info, Information::DAMAGE_SEATS_COUNT);
            if count <= 0 {
                continue;
            }
            let rows = h.field(info, Information::DAMAGE_SEATS);
            let Some(row) = (0..count as u32)
                .map(|j| rows.wrapping_add(j.wrapping_mul(SeatRow::SIZE)))
                .find(|&r| h.field(r, SeatRow::SEAT_LABEL) == key)
            else {
                continue;
            };
            let reach = h.field(row, SeatRow::DAMAGE_TRANSFER_FALL_OFF_RADIUS);
            let amount = if reach * reach > squared {
                h.field(row, SeatRow::MAXIMUM_TRANSFER_DAMAGE_SCALE) * h.field(rec_def, Jpt::RIDER_MAXIMUM_TRANSFER_DAMAGE_SCALE)
            } else {
                h.field(row, SeatRow::MINIMUM_TRANSFER_DAMAGE_SCALE) * h.field(rec_def, Jpt::RIDER_MINIMUM_TRANSFER_DAMAGE_SCALE)
            };
            let scaled = h.field(record, DamageRecord::MULTIPLIER) * amount;
            h.set_field(copy, DamageRecord::MULTIPLIER, scaled);
            h.apply(copy, c).await;
        }

        let mut c = h.field(body, ObjectCore::FIRST_CHILD).0;
        while c != u32::MAX {
            let cb = h.body(Datum(c));
            if (1u32 << (h.field(cb, ObjectCore::BODY_KIND) & 31)) & VEHICLES != 0 {
                let link = h.field(h.definition(h.field(cb, ObjectCore::DEFINITION).0), Obje::MODEL).0;
                if link != u32::MAX {
                    let d2 = h.definition(link);
                    if h.field(d2, Hlmt::NEW_DAMAGE_INFO_COUNT) > 0 && h.field(d2, Hlmt::NEW_DAMAGE_INFO) != 0 {
                        notice(h, f.wrapping_sub(CHILD_FRAME_DELTA), copy, Datum(c)).await;
                    }
                }
            }
            c = h.field(cb, ObjectCore::NEXT_SIBLING).0;
        }
    })
}

#[cfg(test)]
mod tests;
