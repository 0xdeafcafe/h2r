//! The magazine total `1008f0` and the take `100b80` as typed kernels
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at their addresses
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

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::GuestMem;

/// `(eax: object) -> al`, the game-state test of the rounds' source (`106030`).
pub const SOURCE_TEST: u32 = 0x0010_6030;
/// `(eax: object)`, marks the object's data changed.
pub const MARK_CHANGED: u32 = 0x000b_7360;

/// The four weapon slots of a holder.
const SLOTS: [u32; 4] = [0x218, 0x21c, 0x220, 0x224];

fn word_sext<H: GuestMem + ?Sized>(h: &H, at: u32) -> i32 {
    i32::from(h.read_u16(at) as i16)
}

/// The rounds of `index` in the object whose body is `body`, as `1008f0`
/// reads them: from the definition's records when `source`, else from the
/// block at `+224` (`+22a`); none for a slot past the definition's count.
fn rounds<H: GuestMem + ?Sized>(h: &H, source: bool, body: u32, index: u32) -> Option<i32> {
    if source {
        let def = h.definition(h.read_u32(body));
        if (h.read_u32(def.wrapping_add(0x2c0)) as i32) > (index as i32) {
            let table = h.read_u32(def.wrapping_add(0x2c4));
            return Some(word_sext(h, table.wrapping_add(index.wrapping_mul(0x5c)).wrapping_add(0xc)));
        }
        return None;
    }
    Some(word_sext(h, body.wrapping_add(index << 4).wrapping_add(0x22a)))
}

/// `1008f0`: the total.
pub async fn total<H: Callout>(h: &mut H, index: u32, object: u32, skip: u8) -> u32 {
    let body = h.body(Datum(object));
    let source = h.call("ammo total source test 106030", GuestCall::new(SOURCE_TEST).eax(object)).await.eax as u8 != 0;
    let mut sum = rounds(h, source, body, index).unwrap_or(0) as u32;
    let holder = h.read_u32(body.wrapping_add(0x154));
    if holder == NONE || skip != 0 {
        return sum;
    }
    let hb = h.body(Datum(holder));
    let tag = h.read_u32(body);
    for slot in SLOTS {
        let other = h.read_u32(hb.wrapping_add(slot));
        if other == NONE || other == object {
            continue;
        }
        let ob = h.body(Datum(other));
        if h.read_u32(ob) != tag {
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
    let def = h.definition(h.read_u32(body));
    let have = total(h, index, object, 0).await;
    h.call("ammo take source test 106030", GuestCall::new(SOURCE_TEST).eax(object)).await;
    if (have as i32) < (amount as i32) {
        return false;
    }
    let mut taken = 0i32;
    // The object's own block, when the slot is inside the definition's count.
    if (index as i32) >= 0 && (index as i32) < (h.read_u32(def.wrapping_add(0x2c0)) as i32) {
        let block = body.wrapping_add(index << 4).wrapping_add(0x224);
        let have = word_sext(h, block.wrapping_add(6));
        let n = (amount as i32).min(have);
        taken = n;
        h.write_u16(block.wrapping_add(6), (have - n) as u16);
        if n > 0 {
            h.call("ammo take mark changed b7360", GuestCall::new(MARK_CHANGED).eax(object)).await;
        }
    }
    let holder = h.read_u32(body.wrapping_add(0x154));
    if holder == NONE || taken >= amount as i32 {
        return true;
    }
    let hb = h.body(Datum(holder));
    let tag = h.read_u32(body);
    for slot in SLOTS {
        let other = h.read_u32(hb.wrapping_add(slot));
        if other == NONE || other == object {
            continue;
        }
        let ob = h.body(Datum(other));
        if h.read_u32(ob) != tag {
            continue;
        }
        let block = ob.wrapping_add(index << 4).wrapping_add(0x224);
        let have = word_sext(h, block.wrapping_add(6));
        let n = ((amount as i32).wrapping_sub(taken)).min(have);
        if n > 0 {
            h.write_u16(block.wrapping_add(6), (have - n) as u16);
            taken += n;
        }
    }
    true
}
