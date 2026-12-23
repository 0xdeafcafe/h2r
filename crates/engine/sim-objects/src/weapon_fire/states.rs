//! The small state callees of the weapon update `fdfb0` as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at their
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
use sim_tags::generated::layout::{Weap, WeapBarrels, WeapBarrelsFiringEffects, WeapTriggers};

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, IMAGE_ONE, IMAGE_ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::weapon::part::{BarrelState, TriggerState, WeaponPart, barrel_state, trigger_state};

/// The guest functions the state callees call.
pub mod callee {
    /// `(eax: holder; stack: 1)`, the holder's notice of a trigger state (`c86e0`); `ret 4`.
    pub const TRIGGER_NOTICE: u32 = 0x000c_86e0;
    /// `(eax: effect, ecx: weapon; stack: instance, scale, extra) -> eax`; `ret 0c`, the effect start (typed, `WEAPON_START_EFFECT`).
    pub const START_EFFECT: u32 = 0x0010_39a0;
    /// `(stack: weapon, state, force) -> al`; `ret 0c`, the state setter (typed, `WEAPON_SET_STATE`).
    pub const SET_STATE: u32 = 0x0010_58b0;
}

/// The guest globals the state callees read.
pub mod global {
    /// `[510c54]`: the pointer to the record whose word `+2` the third marker stores.
    pub const WORD_RECORD: u32 = 0x0051_0c54;
}

use callee::*;
use global::*;

/// [`WeaponPart::FLAGS`] bit 0: the weapon is in a holder's hand.
const HELD: u32 = 1;
/// [`WeapBarrels::FLAGS`] bit 4: the barrel's recovery sets its ejection
/// fraction.
const RECOVERY_FLASH: u32 = 1 << 4;
/// The weapon states [`flash`] and [`reset`] test: the barrels' firing
/// states, and the three [`reset`] leaves alone.
const STATE_FIRST_BARREL: u32 = 3;
const STATE_KEPT_FIRST: i32 = 7;
const STATE_KEPT_LAST: i32 = 8;
const STATE_KEPT_OTHER: i32 = 10;

fn sext16(v: u32) -> u32 {
    i32::from(v as u16 as i16) as u32
}

/// `103a90`: whether the trigger may fire; `al`.
pub fn can_fire<H: GuestMem + ?Sized>(h: &H, weapon: u32, trigger: u32) -> u8 {
    let b = h.body(Datum(weapon));
    let def = h.definition(h.field(b, ObjectCore::DEFINITION).0);
    let record = h.field(def, Weap::TRIGGERS).wrapping_add(sext16(trigger).wrapping_mul(WeapTriggers::SIZE));
    let mut al = 1u8;
    let barrel = h.field(record, WeapTriggers::SECONDARY_BARREL_INDEX) as u16;
    if barrel != 0xffff {
        let barrel = i32::from(barrel as i16);
        if barrel < h.field(def, Weap::BARRELS_COUNT) && h.field(barrel_state(b, barrel as u32), BarrelState::STATE) != 0 {
            al = 0;
        }
    }
    // `comiss xmm0, [one]; jb`: below one (or unordered) keeps the answer.
    if h.field(kind_part(b), WeaponPart::AGE) >= h.f32_at(IMAGE_ONE) {
        al = 0;
    }
    al
}

/// `103b10` (state 3), `103b70` (state 7) and `103bd0` (state 6, with the
/// word). The answer is the holder notice's `eax` when it runs, else the
/// holder handle (none), which no caller reads.
pub async fn mark_trigger<H: Callout>(h: &mut H, weapon: u32, trigger: u32, state: u8, with_word: bool) -> u32 {
    let b = h.body(Datum(weapon));
    let part = kind_part(b);
    let holder = if h.field(part, WeaponPart::FLAGS) & HELD != 0 { h.field(part, WeaponPart::HOLDER) } else { NONE };
    let word = if with_word { h.read_u16(h.read_u32(WORD_RECORD).wrapping_add(2)) } else { 0 };
    let record = trigger_state(b, sext16(trigger));
    h.set_field(record, TriggerState::DELAY, word);
    h.set_field(record, TriggerState::STATE, state);
    if holder == NONE {
        return holder;
    }
    h.call("weapon trigger notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await.eax
}

/// `105740`: `eax` leaves as the body's address.
pub fn flash<H: GuestMem + ?Sized>(h: &mut H, weapon: u32) -> u32 {
    let b = h.body(Datum(weapon));
    let state = h.field(kind_part(b), WeaponPart::STATE) as u32;
    let state = state.wrapping_sub(STATE_FIRST_BARREL);
    let def = h.definition(h.field(b, ObjectCore::DEFINITION).0);
    let block = h.field(def, Weap::BARRELS);
    let barrel = match state {
        0 | 1 => state,
        _ => return b,
    };
    let record = block.wrapping_add(barrel.wrapping_mul(WeapBarrels::SIZE));
    // The limit is read before the flags, as retail does.
    let limit = h.field(record, WeapBarrels::EJECTION_PORT_RECOVERY_TIME);
    let flags = h.field(record, WeapBarrels::FLAGS);
    if limit > h.f32_at(IMAGE_ZERO) && flags & RECOVERY_FLASH != 0 {
        let one = h.f32_at(IMAGE_ONE);
        h.set_field(barrel_state(b, barrel), BarrelState::EJECTION, one);
    }
    b
}

/// `105800`: `eax` is the state setter's, else the state read.
pub async fn reset<H: Callout>(h: &mut H, weapon: u32) -> u32 {
    let b = h.body(Datum(weapon));
    let state = h.field(kind_part(b), WeaponPart::STATE);
    if state < STATE_KEPT_FIRST || (state > STATE_KEPT_LAST && state != STATE_KEPT_OTHER) {
        return h.call("weapon reset state 1058b0", GuestCall::new(SET_STATE).args([weapon, 0, 1])).await.eax;
    }
    state as u32
}

/// `105840`: `eax` is the effect start's, else the last word read (the
/// definition, the block or the effect).
pub async fn idle_effect<H: Callout>(h: &mut H, weapon: u32) -> u32 {
    let b = h.body(Datum(weapon));
    let def = h.definition(h.field(b, ObjectCore::DEFINITION).0);
    if h.field(def, Weap::BARRELS_COUNT) <= 0 {
        return def;
    }
    let block = h.field(def, Weap::BARRELS);
    if h.field(block, WeapBarrels::FIRING_EFFECTS_COUNT) <= 0 {
        return block;
    }
    let effect = h.field(h.field(block, WeapBarrels::FIRING_EFFECTS), WeapBarrelsFiringEffects::EMPTY_EFFECT).0;
    if effect == NONE {
        return effect;
    }
    h.call("weapon idle effect 1039a0", GuestCall::new(START_EFFECT).eax(effect).ecx(weapon).args([NONE, 0x3f80_0000, 0])).await.eax
}
