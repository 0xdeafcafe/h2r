//! The projectile step's small callees as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile leaves"): the
//! attachment slot `fd410` reads and `fd460` sets, the state `faa30`
//! raises, the perpendicular `11d000` and the root test `b9d20`. Each is
//! read at its address with `h2 disasm`; none calls guest code, and every
//! read and write goes through [`GuestMem`].
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `fd410` | `eax` object | `eax` the attachment handle, all ones for none |
//! | `fd460` | `eax` object; stack: handle | `eax` the body, or the slot's index when set |
//! | `faa30` | `eax` object, `cx` state | `eax` the body |
//! | `11d000` | `eax` out vector, `ecx` vector | the out vector |
//! | `b9d20` | `eax` object | `eax` 0 or 1 |
//! | `17bbd0` | `esi` effect; stack: reset byte, elapsed | none |
//!
//! The body's attachment slot index (`+14c`) names an eight-byte entry of the
//! table at the body plus the signed word `+11e`, whose size in bytes is the
//! signed word `+11c` (the count is that shifted right by 3, as a 32-bit
//! logical shift of the sign extension, so a negative size is a large
//! count). An entry is an attachment when its byte `+0` is 3; its `+4` is
//! the handle.

use std::future::Future;

use guest_layout::{Datum, DatumArray, ObjectHeader};

use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::projectile_part::ProjectilePart;
use crate::trail_spawn::Trail;

/// The body's fields, as offsets from the body.
pub mod body {
    use crate::fields::KIND_PART;
    use crate::object_core::ObjectCore;
    use crate::projectile_part::ProjectilePart;

    pub const PARENT: u32 = ObjectCore::PARENT.offset;
    pub const SIZE: u32 = ObjectCore::ATTACHMENTS_SIZE.offset;
    pub const OFFSET: u32 = ObjectCore::ATTACHMENTS_OFFSET.offset;
    pub const STATE: u32 = KIND_PART + ProjectilePart::STATE.offset;
    pub const SLOT: u32 = KIND_PART + ProjectilePart::ATTACHMENT.offset;
}

/// The entry kind that holds an attachment.
pub const ATTACHMENT: u8 = 3;

/// The table's base: the body plus the signed word `+11e`.
fn base<H: GuestMem + ?Sized>(h: &H, body: u32) -> u32 {
    body.wrapping_add(i32::from(h.field(body, ObjectCore::ATTACHMENTS_OFFSET)) as u32)
}

/// Whether `index` is in the table: not negative, under the count.
fn in_table<H: GuestMem + ?Sized>(h: &H, body: u32, index: i32) -> bool {
    let count = (i32::from(h.field(body, ObjectCore::ATTACHMENTS_SIZE)) as u32) >> 3;
    index >= 0 && index < count as i32
}

/// `fd410 (eax: object) -> eax`.
pub fn attachment<H: GuestMem + ?Sized>(h: &H, object: Datum) -> u32 {
    let body = h.body(object);
    let index = h.field(kind_part(body), ProjectilePart::ATTACHMENT) as i32;
    if index == -1 || !in_table(h, body, index) {
        return u32::MAX;
    }
    let e = base(h, body).wrapping_add((index as u32).wrapping_mul(8));
    if h.read_u8(e) != ATTACHMENT {
        return u32::MAX;
    }
    h.read_u32(e.wrapping_add(4))
}

/// `fd460 (eax: object; stack: handle) -> eax`; `ret 4`. The slot's index
/// is read again after the kind is written, as retail does.
pub fn attachment_set<H: GuestMem + ?Sized>(h: &mut H, object: Datum, handle: u32) -> u32 {
    let body = h.body(object);
    let index = h.field(kind_part(body), ProjectilePart::ATTACHMENT) as i32;
    if index == -1 || !in_table(h, body, index) {
        return body;
    }
    let base = base(h, body);
    h.write_u8(base.wrapping_add((index as u32).wrapping_mul(8)), ATTACHMENT);
    let again = h.field(kind_part(body), ProjectilePart::ATTACHMENT);
    h.write_u32(base.wrapping_add(again.wrapping_mul(8)).wrapping_add(4), handle);
    again
}

/// `faa30 (eax: object, cx: state) -> eax`: the body's state word is the
/// larger of itself and `state`, signed.
pub fn raise_state<H: GuestMem + ?Sized>(h: &mut H, object: Datum, state: u16) -> u32 {
    let body = h.body(object);
    let at = kind_part(body);
    if (state as i16) > h.field(at, ProjectilePart::STATE) {
        h.set_field(at, ProjectilePart::STATE, state as i16);
    }
    body
}

/// `11d000 (eax: out, ecx: v)`: a vector perpendicular to `v`, from its
/// smallest component's pair. `jb` after `fcomip` and `comiss` is taken when
/// the first operand is below the second or either is a NaN, which is
/// `!(a >= b)`.
pub fn perpendicular<H: GuestMem + ?Sized>(h: &mut H, out: u32, v: u32) {
    let (x, y, z) = (h.f32_at(v).abs(), h.f32_at(v.wrapping_add(4)).abs(), h.f32_at(v.wrapping_add(8)).abs());
    let (raw_x, raw_y, raw_z) = (h.read_u32(v), h.read_u32(v.wrapping_add(4)), h.read_u32(v.wrapping_add(8)));
    let (fx, fy, fz) = (f32::from_bits(raw_x), f32::from_bits(raw_y), f32::from_bits(raw_z));
    if y >= x && z >= x {
        h.put_f32(out, 0.0);
        h.write_u32(out.wrapping_add(4), raw_z);
        h.put_f32(out.wrapping_add(8), 0.0 - fy);
    } else if z >= y {
        h.put_f32(out, 0.0 - fz);
        h.put_f32(out.wrapping_add(4), 0.0);
        h.write_u32(out.wrapping_add(8), raw_x);
    } else {
        h.write_u32(out, raw_y);
        h.put_f32(out.wrapping_add(4), 0.0 - fx);
        h.put_f32(out.wrapping_add(8), 0.0);
    }
}

/// `b9d20 (eax: object) -> eax`: bit 6 of the header's byte `+2` of the
/// object's root, the top of its parent chain (`+14`).
pub fn root_flag<H: GuestMem + ?Sized>(h: &H, object: Datum) -> u32 {
    let mut root = u32::MAX;
    let mut at = object.raw();
    if at != u32::MAX {
        loop {
            root = at;
            at = h.field(h.body(Datum(at)), ObjectCore::PARENT).0;
            if at == u32::MAX {
                break;
            }
        }
    }
    u32::from((h.field(h.header(Datum(root)), ObjectHeader::FLAGS) >> 6) & 1)
}

/// The effects table's owner pointer; its `+44` is the data, `0x48` bytes
/// an effect.
pub const EFFECTS: u32 = 0x004e_a944;
pub const EFFECT_SIZE: u32 = Trail::SIZE;

/// What `17bbd0` calls.
pub trait AttachmentHost: GuestMem {
    /// `17c040(eax: effect; stack: elapsed)`: `ax`.
    fn effect_count(&mut self, effect: u32, elapsed: f32) -> impl Future<Output = u16> + Send;
    /// `17c0e0(eax: effect; stack: count, 0)`.
    fn effect_run(&mut self, effect: u32, count: u32) -> impl Future<Output = ()> + Send;
}

/// `17bbd0 (esi: effect; stack: reset, elapsed)`; `ret 8`. An effect (its
/// flags byte `+2`, the time `+2c` and a word `+8`) the attachment has
/// advanced: a reset clears flag bit 0 and the word; with bit 0 set the
/// effect is run for at least one count (the signed `ax` `17c040` answers,
/// raised to 1); the time grows by the elapsed.
pub async fn attachment_update<H: AttachmentHost>(h: &mut H, effect: u32, reset: u8, elapsed: f32) {
    let data = h.field(h.read_u32(EFFECTS), DatumArray::DATA);
    let at = data.wrapping_add((effect & 0xffff).wrapping_mul(EFFECT_SIZE));
    if reset != 0 {
        let flags = h.field(at, Trail::FLAGS);
        h.set_field(at, Trail::FLAGS, flags & 0xfe);
        h.set_field(at, Trail::OBJECT, u32::MAX);
    }
    if h.field(at, Trail::FLAGS) & 1 != 0 {
        let count = h.effect_count(effect, elapsed).await as i16;
        let count = if count < 1 { 1 } else { i32::from(count) };
        h.effect_run(effect, count as u32).await;
    }
    let time = h.field(at, Trail::TIME) + elapsed;
    h.set_field(at, Trail::TIME, time);
}

#[cfg(test)]
mod tests;
