//! The barrel's firing gate `102100` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `102100 (eax: barrel; stack: object, first, second) -> al`; `ret 0c`.
//! The barrel's period is the definition record's `+4` and `+8` blended by
//! the block's float `+10`; the rate over it, scaled by the definition's
//! `+258` cooling and the body's heat `+184`, is `x`. Whether the barrel
//! may go on this tick (`al`) turns on its record's flags (`+0` bits 9, 10),
//! the other barrel's state, the block's counter, and the record's two
//! round limits (`+1c`, `+1e`), which set `first` and `second` (bytes the
//! caller passes). A weapon held in one of its holder's hands with its twin
//! in the other, the twin's barrel mid-fire, ends it; a period under one
//! tick adds `1 / x` to the block's float `+24` (the block is `0x34` bytes
//! at `+1a4`, its record `0xec` bytes at `[def + 2d4]`).

use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{Weap, WeapBarrels};

use super::NONE;
use crate::damage::guest::{GuestMem, IMAGE_EPSILON, IMAGE_ONE};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::weapon::part::{BarrelState, WeaponPart, barrel_state};

/// The guest globals the gate reads.
pub mod global {
    /// `[510c54]`: the clock record; its word `+2` is the tick rate.
    pub const CLOCK: u32 = 0x0051_0c54;
}

use global::*;

/// The clock record's tick rate word.
const TICK_RATE: Off<i16> = Off::new(2);

/// [`WeapBarrels::FLAGS`] bits the gate tests: the barrel waits for its
/// twin to stop firing (bit 9) or to finish (bit 10).
const WAITS_TWIN_FIRING: u32 = 1 << 9;
const WAITS_TWIN_DONE: u32 = 1 << 10;
/// The barrel states of the twin the gate waits on.
const FIRING: u8 = 1;
const RECOVERING: u8 = 2;
const COOLING: u8 = 3;
/// [`BarrelState::FLAGS`] bit 6: the barrel is held back.
const HELD_BACK: u8 = 1 << 6;
/// [`WeaponPart::FLAGS`] bit 0: the weapon is in a holder's hand.
const HELD: u32 = 1;

fn sext16(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

/// The weapon a unit holds in the hand whose index byte is `hand`.
fn in_hand<H: GuestMem + ?Sized>(h: &H, unit: u32, hand: Off<i8>) -> u32 {
    let part = kind_part(unit);
    let slot = i32::from(h.field(part, hand));
    if slot == -1 { NONE } else { h.element(part, UnitPart::WEAPONS, slot as u32).0 }
}

/// `102100`.
pub fn gate<H: GuestMem + ?Sized>(h: &mut H, barrel: u32, object: u32, first: u32, second: u32) -> u8 {
    let index = sext16(barrel) as u32;
    let body = h.body(Datum(object));
    let part = kind_part(body);
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let rec = h.field(def, Weap::BARRELS).wrapping_add(index.wrapping_mul(WeapBarrels::SIZE));
    let block = barrel_state(body, index);
    let flags = h.field(rec, WeapBarrels::FLAGS);
    let (one, small) = (h.f32_at(IMAGE_ONE), h.f32_at(IMAGE_EPSILON));
    let period = (h.element(rec, WeapBarrels::ROUNDS_PER_SECOND, 1) - h.element(rec, WeapBarrels::ROUNDS_PER_SECOND, 0)) * h.field(block, BarrelState::FIRING)
        + h.element(rec, WeapBarrels::ROUNDS_PER_SECOND, 0);
    let mut x = if period > small { f32::from(h.field(h.read_u32(CLOCK), TICK_RATE)) / period } else { 0.0 };
    let cooling = h.field(def, Weap::AGE_RATE_OF_FIRE_PENALTY);
    if cooling > 0.0 {
        x *= h.field(part, WeaponPart::AGE) * cooling + one;
    }
    let (mut ok, mut other_busy) = (0u8, 0u8);
    let bit9 = flags & WAITS_TWIN_FIRING != 0;
    let skip = if (bit9 || flags & WAITS_TWIN_DONE != 0) && h.field(def, Weap::BARRELS_COUNT) > 1 {
        let twin = barrel_state(body, u32::from(barrel as u16 == 0));
        let state = h.field(twin, BarrelState::STATE);
        if state == FIRING && bit9 {
            other_busy = state;
        }
        ((state == COOLING || state == RECOVERING) && flags & WAITS_TWIN_DONE != 0) || other_busy != 0
    } else {
        false
    };
    if !skip && (h.field(block, BarrelState::ROUNDS_FIRED) == 0 || f32::from(h.field(block, BarrelState::LATCH) as i8) + one >= x) {
        ok = 1;
    }
    let count = i32::from(h.field(block, BarrelState::ROUNDS_FIRED));
    let (low, high) = (i32::from(h.element(rec, WeapBarrels::SHOTS_PER_FIRE, 0)), i32::from(h.element(rec, WeapBarrels::SHOTS_PER_FIRE, 1)));
    let (has_low, has_high) = (low != 0, high != 0);
    if has_low && count < low {
        h.write_u8(first, 0);
        h.write_u8(second, 0);
    } else if has_high && count >= high {
        h.write_u8(first, 0);
        ok = 0;
        h.write_u8(second, 1);
    } else {
        h.write_u8(first, 1);
        h.write_u8(second, 0);
    }
    if h.field(block, BarrelState::FLAGS) & HELD_BACK != 0 {
        h.write_u8(second, 1);
        return 0;
    }
    if ok == 0 {
        return 0;
    }
    if h.field(part, WeaponPart::FLAGS) & HELD != 0 {
        let holder = h.field(part, WeaponPart::HOLDER);
        if holder != NONE {
            let hb = h.body(Datum(holder));
            let (right, left) = (in_hand(h, hb, UnitPart::WEAPON_INDEX), in_hand(h, hb, UnitPart::LEFT_WEAPON_INDEX));
            let mut twin = NONE;
            if object == right {
                twin = left;
            }
            if object == left {
                twin = right;
            }
            if twin != NONE {
                let tb = h.body(Datum(twin));
                let same = h.field(tb, ObjectCore::DEFINITION) == h.field(body, ObjectCore::DEFINITION);
                let twin_barrel = barrel_state(tb, index);
                if same && h.field(twin_barrel, BarrelState::STATE) == FIRING && h.field(twin_barrel, BarrelState::LATCH) == 0 {
                    return 0;
                }
            }
        }
    }
    if one > x && x > small {
        let owed = h.field(block, BarrelState::ROUNDS_OWED);
        h.set_field(block, BarrelState::ROUNDS_OWED, one / x + owed);
    }
    ok
}
