//! `dc230`, the weight a damage chain link passes on, as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Damage instance callees"). Read at its
//! address with `h2 disasm`: `eax` the object, `ecx` the next object up the
//! chain, `edx` the damage record; `xmm0` the weight (1.0 for none).
//!
//! The answer is 1.0 unless the next object has a damage information, both
//! objects are units (a biped or a vehicle), the record's definition
//! (`+14`) does not have bit 13 set, and the object's section index
//! (`+1fc`, a signed word, not -1) names an entry of the next object's
//! definition table (`+1cc`, `0xb0` bytes apiece) whose key (`+4`) is one
//! of the information's weights (`+d8` count, `+dc` list of `0x14`-byte
//! rows): then the row's `+4` times the record definition's `+44`.

use guest_layout::Datum;

use super::guest::{GuestMem, ONE, unit_kind};

/// `dc230 (eax: object, ecx: next, edx: record) -> xmm0`.
pub fn chain_weight<H: GuestMem>(h: &mut H, object: Datum, next: Datum, record: u32) -> f32 {
    let one = h.f32_at(ONE);
    let rec_def = h.definition(h.read_u32(record));
    let a = h.body(object);
    let b = h.body(next);
    let info = h.info(next);
    if info == 0 || !unit_kind(h.read_u8(a.wrapping_add(0xaa))) || !unit_kind(h.read_u8(b.wrapping_add(0xaa))) {
        return one;
    }
    if (h.read_u32(rec_def.wrapping_add(0x14)) >> 8) & 0x20 != 0 {
        return one;
    }
    let index = i32::from(h.read_u16(a.wrapping_add(0x1fc)) as i16);
    if index == -1 {
        return one;
    }
    let next_def = h.definition(h.read_u32(b));
    let table = h.read_u32(next_def.wrapping_add(0x1cc));
    let key = h.read_u32((index as u32).wrapping_mul(0xb0).wrapping_add(table).wrapping_add(4));
    let count = h.read_u32(info.wrapping_add(0xd8)) as i32;
    if count <= 0 {
        return one;
    }
    let list = h.read_u32(info.wrapping_add(0xdc));
    for i in 0..count as u32 {
        let row = list.wrapping_add(i.wrapping_mul(0x14));
        if h.read_u32(row) == key {
            return h.f32_at(row.wrapping_add(4)) * h.f32_at(rec_def.wrapping_add(0x44));
        }
    }
    one
}

#[cfg(test)]
mod tests;
