//! `db210`, a damage record's notice of the passengers of a unit, as a typed
//! kernel (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Damage instance callees"). Read at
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

use super::guest::GuestMem;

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
const RECORD_DWORDS: u32 = 0x22;
/// The object table's pointer.
const OBJECTS: u32 = 0x004e_0300;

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
        h.enter(f.wrapping_sub(0x20));
        let rec_def = h.definition(h.read_u32(record));
        let body = h.body(object);
        let info = h.info(object);
        let obj_def = h.definition(h.read_u32(body));
        let copy = f.wrapping_add(local::COPY);
        let iterator = f.wrapping_add(local::ITERATOR);
        for k in 0..RECORD_DWORDS {
            let v = h.read_u32(record.wrapping_add(k * 4));
            h.write_u32(copy.wrapping_add(k * 4), v);
        }
        h.write_u32(iterator, object.raw());
        h.write_u32(iterator.wrapping_add(4), u32::MAX);
        h.write_u16(iterator.wrapping_add(8), 0xffff);
        let first = h.read_u32(body.wrapping_add(0x10));
        h.write_u32(iterator.wrapping_add(0x0c), first);
        let flags = h.read_u32(copy.wrapping_add(4));
        h.write_u32(copy.wrapping_add(4), flags | 0x200);

        while h.next_child(iterator).await {
            let c = Datum(h.read_u32(iterator.wrapping_add(4)));
            let cb = h.body(c);
            let section = h.read_u16(cb.wrapping_add(0x1fc));
            let dx = h.f32_at(cb.wrapping_add(0x30)) - h.f32_at(record.wrapping_add(0x30));
            let dy = h.f32_at(cb.wrapping_add(0x34)) - h.f32_at(record.wrapping_add(0x34));
            let dz = h.f32_at(cb.wrapping_add(0x38)) - h.f32_at(record.wrapping_add(0x38));
            let squared = dz * dz + dy * dy + dx * dx;
            if section == 0xffff || c.raw() == h.read_u32(record.wrapping_add(0x18)) {
                continue;
            }
            let rule = h.read_u32(rec_def.wrapping_add(0x14));
            if rule & 1 != 0 && c.raw() == h.read_u32(record.wrapping_add(0x0c)) {
                continue;
            }
            if rule & 8 != 0 {
                let table = h.read_u32(h.read_u32(OBJECTS).wrapping_add(0x44));
                let cx = (table & 0xffff_0000) | u32::from(h.read_u16(cb.wrapping_add(0x138)));
                let si = (iterator & 0xffff_0000) | u32::from(h.read_u16(record.wrapping_add(0x10)));
                if !h.team_test(cx, si).await {
                    continue;
                }
            }
            let index = i32::from(section as i16) as u32;
            let table = h.read_u32(obj_def.wrapping_add(0x1cc));
            let key = h.read_u32(index.wrapping_mul(0xb0).wrapping_add(table).wrapping_add(4));
            let count = h.read_u32(info.wrapping_add(0xd8)) as i32;
            if count <= 0 {
                continue;
            }
            let rows = h.read_u32(info.wrapping_add(0xdc));
            let Some(row) = (0..count as u32)
                .map(|j| rows.wrapping_add(j.wrapping_mul(0x14)))
                .find(|&r| h.read_u32(r) == key)
            else {
                continue;
            };
            let reach = h.f32_at(row.wrapping_add(8));
            let amount = if reach * reach > squared {
                h.f32_at(row.wrapping_add(0x0c)) * h.f32_at(rec_def.wrapping_add(0x48))
            } else {
                h.f32_at(row.wrapping_add(0x10)) * h.f32_at(rec_def.wrapping_add(0x4c))
            };
            let scaled = h.f32_at(record.wrapping_add(0x5c)) * amount;
            h.put_f32(copy.wrapping_add(0x5c), scaled);
            h.apply(copy, c).await;
        }

        let mut c = h.read_u32(body.wrapping_add(0x10));
        while c != u32::MAX {
            let cb = h.body(Datum(c));
            if (1u32 << (h.read_u8(cb.wrapping_add(0xaa)) & 31)) & 2 != 0 {
                let link = h.read_u32(h.definition(h.read_u32(cb)).wrapping_add(0x38));
                if link != u32::MAX {
                    let d2 = h.definition(link);
                    if (h.read_u32(d2.wrapping_add(0x60)) as i32) > 0 && h.read_u32(d2.wrapping_add(0x64)) != 0 {
                        notice(h, f.wrapping_sub(CHILD_FRAME_DELTA), copy, Datum(c)).await;
                    }
                }
            }
            c = h.read_u32(cb.wrapping_add(0x0c));
        }
    })
}

#[cfg(test)]
mod tests;
