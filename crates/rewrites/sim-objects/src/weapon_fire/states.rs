//! The small state callees of the weapon update `fdfb0` as typed kernels
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at their
//! addresses with `h2 disasm`.
//!
//! | Function | In | Does |
//! |---|---|---|
//! | `103a90` can fire | `eax` weapon; stack: trigger word; `ret 4` | `al` 1 unless the trigger's record (`+2cc`, `0x40` bytes; word `+a`) names a barrel whose block byte `+1a5` is set, or the heat `+184` is at least one |
//! | `103b10`, `103b70`, `103bd0` mark trigger | `eax` weapon; stack: trigger word; `ret 4` | the trigger's body record (`+20c`, `0xc` bytes each) takes state 3, 7 or 6 and a word (0, 0, and the word `+2` of `[510c54]`); a weapon with a holder tells it (`c86e0`, a tail call with 1) |
//! | `105740` flash | `eax` weapon | in state 3 or 4 the barrel record's float (`+9c`, `+188`) above zero with its flag bit 4 sets the body's float `+1b8` or `+1ec` to one |
//! | `105800` reset | `ecx` weapon | any state but 7, 8 and 10 is set to 0 (`1058b0`, forced) |
//! | `105840` idle effect | `ecx` weapon | the first barrel's effect (`+18` of the block `[+2d4 + 0xe8]`) starts at scale one (`1039a0`) |

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE, ZERO};

/// `(eax: holder; stack: 1)`, the holder's notice of a trigger state (`c86e0`); `ret 4`.
pub const TRIGGER_NOTICE: u32 = 0x000c_86e0;
/// `(eax: effect, ecx: weapon; stack: instance, scale, extra) -> eax`; `ret 0c`, the effect start (typed, `WEAPON_START_EFFECT`).
pub const START_EFFECT: u32 = 0x0010_39a0;
/// `(stack: weapon, state, force) -> al`; `ret 0c`, the state setter (typed, `WEAPON_SET_STATE`).
pub const SET_STATE: u32 = 0x0010_58b0;
/// `[510c54]`: the pointer to the record whose word `+2` the third marker stores.
pub const WORD_RECORD: u32 = 0x0051_0c54;

fn sext16(v: u32) -> u32 {
    i32::from(v as u16 as i16) as u32
}

/// `103a90`: whether the trigger may fire; `al`.
pub fn can_fire<H: GuestMem + ?Sized>(h: &H, weapon: u32, trigger: u32) -> u8 {
    let b = h.body(Datum(weapon));
    let def = h.definition(h.read_u32(b));
    let record = h.read_u32(def.wrapping_add(0x2cc)).wrapping_add(sext16(trigger) << 6);
    let mut al = 1u8;
    let barrel = h.read_u16(record.wrapping_add(0xa));
    if barrel != 0xffff {
        let barrel = i32::from(barrel as i16);
        if barrel < (h.read_u32(def.wrapping_add(0x2d0)) as i32) && h.read_u8(b.wrapping_add((barrel as u32).wrapping_mul(0x34)).wrapping_add(0x1a5)) != 0 {
            al = 0;
        }
    }
    // `comiss xmm0, [one]; jb`: below one (or unordered) keeps the answer.
    if h.f32_at(b.wrapping_add(0x184)) >= h.f32_at(ONE) {
        al = 0;
    }
    al
}

/// `103b10` (state 3), `103b70` (state 7) and `103bd0` (state 6, with the
/// word). The answer is the holder notice's `eax` when it runs, else the
/// holder handle (none), which no caller reads.
pub async fn mark_trigger<H: Callout>(h: &mut H, weapon: u32, trigger: u32, state: u8, with_word: bool) -> u32 {
    let b = h.body(Datum(weapon));
    let holder = if h.read_u8(b.wrapping_add(0x12c)) & 1 != 0 { h.read_u32(b.wrapping_add(0x154)) } else { NONE };
    let word = if with_word { h.read_u16(h.read_u32(WORD_RECORD).wrapping_add(2)) } else { 0 };
    let record = b.wrapping_add(sext16(trigger).wrapping_mul(12));
    h.write_u16(record.wrapping_add(0x20e), word);
    h.write_u8(record.wrapping_add(0x20c), state);
    if holder == NONE {
        return holder;
    }
    h.call("weapon trigger notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await.eax
}

/// `105740`: `eax` leaves as the body's address.
pub fn flash<H: GuestMem + ?Sized>(h: &mut H, weapon: u32) -> u32 {
    let b = h.body(Datum(weapon));
    let state = h.read_u32(b.wrapping_add(0x178)).wrapping_sub(3);
    let def = h.definition(h.read_u32(b));
    let block = h.read_u32(def.wrapping_add(0x2d4));
    let (limit, flags, slot) = match state {
        0 => (h.f32_at(block.wrapping_add(0x9c)), h.read_u32(block), 0x1b8),
        1 => (h.f32_at(block.wrapping_add(0x188)), h.read_u32(block.wrapping_add(0xec)), 0x1ec),
        _ => return b,
    };
    if limit > h.f32_at(ZERO) && (flags >> 4) & 1 != 0 {
        let one = h.f32_at(ONE);
        h.put_f32(b.wrapping_add(slot), one);
    }
    b
}

/// `105800`: `eax` is the state setter's, else the state read.
pub async fn reset<H: Callout>(h: &mut H, weapon: u32) -> u32 {
    let b = h.body(Datum(weapon));
    let current = h.read_u32(b.wrapping_add(0x178));
    let state = current as i32;
    if state < 7 || (state > 8 && state != 10) {
        return h.call("weapon reset state 1058b0", GuestCall::new(SET_STATE).args([weapon, 0, 1])).await.eax;
    }
    current
}

/// `105840`: `eax` is the effect start's, else the last word read (the
/// definition, the block or the effect).
pub async fn idle_effect<H: Callout>(h: &mut H, weapon: u32) -> u32 {
    let b = h.body(Datum(weapon));
    let def = h.definition(h.read_u32(b));
    if (h.read_u32(def.wrapping_add(0x2d0)) as i32) <= 0 {
        return def;
    }
    let block = h.read_u32(def.wrapping_add(0x2d4));
    if (h.read_u32(block.wrapping_add(0xe4)) as i32) <= 0 {
        return block;
    }
    let effect = h.read_u32(h.read_u32(block.wrapping_add(0xe8)).wrapping_add(0x18));
    if effect == NONE {
        return effect;
    }
    h.call("weapon idle effect 1039a0", GuestCall::new(START_EFFECT).eax(effect).ecx(weapon).args([NONE, 0x3f80_0000, 0])).await.eax
}
