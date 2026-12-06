//! `c85c0 (unit) -> al`: the idle test.

use guest_layout::Datum;

use super::{UnitHost, rec};
use crate::{ObjectCore, ObjectRecord};
use crate::unit_part::UnitPart;

/// The unit state tests, in the order retail asks them.
pub const IDLE_STATES: [u32; 7] = [0x16, 8, 0x12, 0, 1, 0xa, 0xb];

/// The little-endian word at body offset `at`, `None` outside the body.
fn body_word(r: &ObjectRecord, at: i64) -> Option<u32> {
    let at = usize::try_from(at).ok()?;
    let b = r.body.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(b.try_into().expect("four bytes")))
}

/// Whether the unit is idle: it has no parent, the record word at
/// `body + record_offset + 4` has neither bit 26 nor bit 27, none of the
/// seven state tests in [`IDLE_STATES`] answers, and neither held weapon
/// (the held slot, then the left hand's) answers the weapon test. Each
/// test stops the rest at its first yes.
pub async fn idle<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    {
        let r = rec(h.table(), "idle", unit.raw());
        if !r.field(ObjectCore::PARENT).is_none() {
            return false;
        }
        let at = i64::from(r.unit_field(UnitPart::RECORD_OFFSET)) + 4;
        let word = body_word(r, at).unwrap_or_else(|| {
            panic!(
                "unit_update::idle: the record word at body{at:+#x} is outside the {:#x}-byte body of {unit:?}",
                r.body.len()
            )
        });
        if (word >> 26) & 1 != 0 || (word >> 27) & 1 != 0 {
            return false;
        }
    }
    for state in IDLE_STATES {
        if rec(h.table(), "idle", unit.raw()).unit_state(state) {
            return false;
        }
    }
    for hand in 0..2 {
        // The slot is read afresh after the first hand's callout.
        let (slot, weapons) = {
            let r = rec(h.table(), "idle", unit.raw());
            let slot = if hand == 0 {
                r.unit_field(UnitPart::WEAPON_INDEX)
            } else {
                r.unit_field(UnitPart::LEFT_WEAPON_INDEX)
            };
            (slot, r)
        };
        if slot == -1 {
            continue;
        }
        // Retail indexes the four weapon words by the signed byte, whatever
        // its value: a slot outside the four reads the words around them.
        let from = (UnitPart::WEAPONS.offset as usize + crate::unit_part::BODY_OFFSET) as i64 + i64::from(slot) * 4;
        let weapon = Datum(body_word(weapons, from).unwrap_or_else(|| {
            panic!(
                "unit_update::idle: weapon slot {slot} at body{from:+#x} is outside the {:#x}-byte body of {unit:?}",
                weapons.body.len()
            )
        }));
        if weapon.is_none() {
            continue;
        }
        if h.weapon_test(weapon).await {
            return false;
        }
    }
    true
}
