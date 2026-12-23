//! The magazine total `1008f0` and the take `100b80` as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at their addresses
//! with `h2 disasm`. The slot `index` of an object counts rounds in a block of
//! `0x10` bytes from `+224` (the rounds are the word `+6` of it, `+22a`).
//!
//! | Function | In | Out |
//! |---|---|---|
//! | `1008f0` total | `eax` index; stack: object, skip byte; `ret 8` | `eax` the rounds of the slot: the object's own, plus those of the holder's four weapon slots (`+218`, `+21c`, `+220`, `+224`) of the same tag, unless `skip` |
//! | `100b80` take | `eax` index; stack: object, amount; `ret 8` | `al` 1 when the total reaches the amount, the rounds taken from the object first, then from the holder's weapons, else 0 |
//!
//! In the game mode where the game-state test `106030` holds (mode 2, the
//! object held by a unit that the netgame's test answers), the rounds are the
//! definition's block instead: the word `+c` of its `0x5c`-byte records at
//! `[+2c4]`, counted by `+2c0`; a slot past the count has none.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Weap, WeapMagazines};

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::weapon::part::{MagazineState, WeaponPart, magazine_state};

/// The guest functions the total and the take call.
pub mod callee {
    /// `(eax: object) -> al`, the game-state test of the rounds' source (`106030`).
    pub const SOURCE_TEST: u32 = 0x0010_6030;
    /// `(eax: object)`, marks the object's data changed.
    pub const MARK_CHANGED: u32 = 0x000b_7360;
}

use callee::*;

/// The four weapon slots of a holder, in the unit part's weapon handles.
const SLOTS: [u32; 4] = [0, 1, 2, 3];

/// The rounds of `index` in the object whose body is `body`, as `1008f0`
/// reads them: from the definition's records when `source`, else from the
/// magazine's state; none for a slot past the definition's count.
fn rounds<H: GuestMem + ?Sized>(h: &H, source: bool, body: u32, index: u32) -> Option<i32> {
    if source {
        let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
        if h.field(def, Weap::MAGAZINES_COUNT) > (index as i32) {
            let table = h.field(def, Weap::MAGAZINES);
            return Some(i32::from(h.field(table.wrapping_add(index.wrapping_mul(WeapMagazines::SIZE)), WeapMagazines::ROUNDS_INVENTORY_MAXIMUM)));
        }
        return None;
    }
    Some(i32::from(h.field(magazine_state(body, index), MagazineState::ROUNDS_TOTAL)))
}

/// The holder's weapon handle in slot `slot`.
fn held<H: GuestMem + ?Sized>(h: &H, holder_body: u32, slot: u32) -> u32 {
    h.element(kind_part(holder_body), UnitPart::WEAPONS, slot).0
}

/// `1008f0`: the total.
pub async fn total<H: Callout>(h: &mut H, index: u32, object: u32, skip: u8) -> u32 {
    let body = h.body(Datum(object));
    let source = h.call("ammo total source test 106030", GuestCall::new(SOURCE_TEST).eax(object)).await.eax as u8 != 0;
    let mut sum = rounds(h, source, body, index).unwrap_or(0) as u32;
    let holder = h.field(kind_part(body), WeaponPart::HOLDER);
    if holder == NONE || skip != 0 {
        return sum;
    }
    let hb = h.body(Datum(holder));
    let tag = h.field(body, ObjectCore::DEFINITION);
    for slot in SLOTS {
        let other = held(h, hb, slot);
        if other == NONE || other == object {
            continue;
        }
        let ob = h.body(Datum(other));
        if h.field(ob, ObjectCore::DEFINITION) != tag {
            continue;
        }
        if let Some(n) = rounds(h, source, ob, index) {
            sum = sum.wrapping_add(n as u32);
        }
    }
    sum
}

/// `100b80`: take `amount` rounds of slot `index`; `al`.
pub async fn take<H: Callout>(h: &mut H, index: u32, object: u32, amount: u32) -> bool {
    let body = h.body(Datum(object));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let have = total(h, index, object, 0).await;
    h.call("ammo take source test 106030", GuestCall::new(SOURCE_TEST).eax(object)).await;
    if (have as i32) < (amount as i32) {
        return false;
    }
    let mut taken = 0i32;
    // The object's own block, when the slot is inside the definition's count.
    if (index as i32) >= 0 && (index as i32) < h.field(def, Weap::MAGAZINES_COUNT) {
        let block = magazine_state(body, index);
        let have = i32::from(h.field(block, MagazineState::ROUNDS_TOTAL));
        let n = (amount as i32).min(have);
        taken = n;
        h.set_field(block, MagazineState::ROUNDS_TOTAL, (have - n) as i16);
        if n > 0 {
            h.call("ammo take mark changed b7360", GuestCall::new(MARK_CHANGED).eax(object)).await;
        }
    }
    let holder = h.field(kind_part(body), WeaponPart::HOLDER);
    if holder == NONE || taken >= amount as i32 {
        return true;
    }
    let hb = h.body(Datum(holder));
    let tag = h.field(body, ObjectCore::DEFINITION);
    for slot in SLOTS {
        let other = held(h, hb, slot);
        if other == NONE || other == object {
            continue;
        }
        let ob = h.body(Datum(other));
        if h.field(ob, ObjectCore::DEFINITION) != tag {
            continue;
        }
        let block = magazine_state(ob, index);
        let have = i32::from(h.field(block, MagazineState::ROUNDS_TOTAL));
        let n = ((amount as i32).wrapping_sub(taken)).min(have);
        if n > 0 {
            h.set_field(block, MagazineState::ROUNDS_TOTAL, (have - n) as i16);
            taken += n;
        }
    }
    true
}
