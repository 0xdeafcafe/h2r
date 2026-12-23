//! `dc230`, the weight a damage chain link passes on, as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage instance callees"). Read at its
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

use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{Jpt, Vehi, VehiSeats};

use super::guest::{GuestMem, IMAGE_ONE, unit_kind};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;

/// The damage information's weight rows (`d5b60`): their count, and the
/// first row.
const ROWS_COUNT: Off<i32> = Off::new(0xd8);
const ROWS: Off<u32> = Off::new(0xdc);

guest_layout::layout! {
    /// A row of the damage information's weights.
    pub struct Row: 0x14 {
        /// The seat label the row weighs.
        KEY key @ 0x00: u32,
        /// The weight of damage passing through that seat.
        WEIGHT weight @ 0x04: f32,
    }
}

/// [`Jpt::DAMAGE_FLAGS`] bit 13: the damage does not pass through riders'
/// seats.
const IGNORES_SEATS: u32 = 1 << 13;

/// `dc230 (eax: object, ecx: next, edx: record) -> xmm0`.
pub fn chain_weight<H: GuestMem>(h: &mut H, object: Datum, next: Datum, record: u32) -> f32 {
    let one = h.f32_at(IMAGE_ONE);
    let rec_def = h.definition(h.read_u32(record));
    let a = h.body(object);
    let b = h.body(next);
    let info = h.info(next);
    if info == 0 || !unit_kind(h.field(a, ObjectCore::BODY_KIND)) || !unit_kind(h.field(b, ObjectCore::BODY_KIND)) {
        return one;
    }
    if h.field(rec_def, Jpt::DAMAGE_FLAGS) & IGNORES_SEATS != 0 {
        return one;
    }
    let index = i32::from(h.field(kind_part(a), UnitPart::SEAT));
    if index == -1 {
        return one;
    }
    let next_def = h.definition(h.field(b, ObjectCore::DEFINITION).0);
    let table = h.field(next_def, Vehi::SEATS);
    let key = h.field((index as u32).wrapping_mul(VehiSeats::SIZE).wrapping_add(table), VehiSeats::LABEL);
    let count = h.field(info, ROWS_COUNT);
    if count <= 0 {
        return one;
    }
    let list = h.field(info, ROWS);
    for i in 0..count as u32 {
        let row = list.wrapping_add(i.wrapping_mul(Row::SIZE));
        if h.field(row, Row::KEY) == key {
            return h.field(row, Row::WEIGHT) * h.field(rec_def, Jpt::RIDER_DIRECT_DAMAGE_SCALE);
        }
    }
    one
}

#[cfg(test)]
mod tests;
