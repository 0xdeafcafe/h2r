//! The trigger fire `103ce0` and the barrel's fractional counters `103e60`
//! and `103f60` as typed kernels (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Weapon update callees"), read at their addresses with `h2 disasm`.
//!
//! | Function | In | Does |
//! |---|---|---|
//! | `103ce0` fire | `ecx` weapon; stack: trigger; `ret 4` | starts the trigger record's effect `+34` (`1039a0`, no instance, scale 0), stores its answer at the body record's `+8`, sets the body record to state 1 with the rate times the record's `+1c` as its delay (`fistp`), and tells a holder (`c86e0` with 1, a tail call) |
//! | `103e60` recover | `eax` weapon; stack: barrel; `ret 4` | the barrel block's rounds word `+2` takes the whole part of `(1 - record[+24]) * rate * record[+20]` (`floor`, `_ftol2`) and, with the fraction counter `+28` carrying the fractional part of `rate * record[+20]`, one more when the counter reaches one; the block's byte `+1` becomes 2 |
//! | `103f60` drain | stack: weapon, barrel; `ret 8` | the block's byte `+1` becomes 3 and its word `+2` the whole part of `rate * record[+20]` less that of `(1 - record[+24]) * rate * record[+20]`; at zero the barrel clears (`103dd0`) |
//!
//! The `x87` sequences run as `f64` arithmetic in retail's order ([`super::fp`]).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Weap, WeapBarrels, WeapTriggers};

use super::NONE;
use super::fp::{floor, ftol};
use super::slot::fistp;
use super::states::callee::{START_EFFECT, TRIGGER_NOTICE};
use super::triggers::barrel_clear;
use super::triggers::global::RATE_RECORD;
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, IMAGE_ONE};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::weapon::part::{BarrelState, TriggerState, WeaponPart, barrel_state, trigger_state};

/// [`WeaponPart::FLAGS`] bit 0: the weapon is in a holder's hand.
const HELD: u32 = 1;
/// The trigger state a fire sets.
const TRIGGER_FIRED: u8 = 1;
/// The barrel states [`recover`] and [`drain`] set.
const BARREL_RECOVERING: u8 = 2;
const BARREL_DRAINING: u8 = 3;

fn sext16(v: u32) -> i32 {
    i32::from(v as u16 as i16)
}

/// The tick rate: the clock record's word `+2`, sign-extended.
fn rate<H: GuestMem + ?Sized>(h: &H) -> i32 {
    sext16(u32::from(h.read_u16(h.read_u32(RATE_RECORD).wrapping_add(2))))
}

/// `103ce0`: `eax` is the holder's notice, else the holder handle (none).
pub async fn fire<H: Callout>(h: &mut H, weapon: u32, trigger: u32) -> u32 {
    let trigger = sext16(trigger);
    let b = h.body(Datum(weapon));
    let part = kind_part(b);
    let def = h.definition(h.field(b, ObjectCore::DEFINITION).0);
    let record = h.field(def, Weap::TRIGGERS).wrapping_add((trigger as u32) << 6);
    let holder = if h.field(part, WeaponPart::FLAGS) & HELD != 0 { h.field(part, WeaponPart::HOLDER) } else { NONE };
    let effect = h.field(record, WeapTriggers::CHARGING_EFFECT).0;
    let started = h.call("trigger fire effect 1039a0", GuestCall::new(START_EFFECT).eax(effect).ecx(weapon).args([NONE, 0, 0])).await.eax;
    h.set_field(trigger_state(b, trigger as u32), TriggerState::EFFECT, started);
    let delay = fistp(rate(&*h) as f32 * h.field(record, WeapTriggers::CHARGING_TIME));
    let state = trigger_state(h.body(Datum(weapon)), trigger as u32);
    h.set_field(state, TriggerState::STATE, TRIGGER_FIRED);
    h.set_field(state, TriggerState::DELAY, delay as u16);
    if holder == NONE {
        return holder;
    }
    h.call("trigger fire notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await.eax
}

/// `103e60`.
pub fn recover<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let barrel = sext16(barrel) as u32;
    let body = h.body(Datum(weapon));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let one = h.f32_at(IMAGE_ONE);
    let record = h.field(def, Weap::BARRELS).wrapping_add(barrel.wrapping_mul(WeapBarrels::SIZE));
    let block = barrel_state(body, barrel);
    let kept = one - h.field(record, WeapBarrels::SOFT_RECOVERY_FRACTION);
    let whole = rate(&*h) as f32 * h.field(record, WeapBarrels::FIRE_RECOVERY_TIME);
    let scaled = kept * whole;
    let mut count = ftol(floor(f64::from(scaled)));
    let fraction = (f64::from(whole) - floor(f64::from(whole))) as f32;
    let sum = h.field(block, BarrelState::RECOVERY_FRACTION) + fraction;
    h.set_field(block, BarrelState::RECOVERY_FRACTION, sum);
    // `comiss; jb`: below one, or unordered, skips the carry.
    if !(sum < one) {
        let carry = floor(f64::from(sum));
        let rest = (f64::from(h.field(block, BarrelState::RECOVERY_FRACTION)) - carry) as f32;
        h.set_field(block, BarrelState::RECOVERY_FRACTION, rest);
        count = count.wrapping_add(ftol(carry));
    }
    h.set_field(block, BarrelState::COOLDOWN, count as i16);
    h.set_field(block, BarrelState::STATE, BARREL_RECOVERING);
}

/// `103f60`.
pub fn drain<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let index = sext16(barrel) as u32;
    let body = h.body(Datum(weapon));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let block = barrel_state(body, index);
    let record = h.field(def, Weap::BARRELS).wrapping_add(index.wrapping_mul(WeapBarrels::SIZE));
    let whole = f64::from(rate(&*h)) * f64::from(h.field(record, WeapBarrels::FIRE_RECOVERY_TIME));
    let all = ftol(floor(whole));
    let kept = f64::from(h.f32_at(IMAGE_ONE)) - f64::from(h.field(record, WeapBarrels::SOFT_RECOVERY_FRACTION));
    let scaled = kept * f64::from(rate(&*h)) * f64::from(h.field(record, WeapBarrels::FIRE_RECOVERY_TIME));
    let left = all.wrapping_sub(ftol(floor(scaled)));
    h.set_field(block, BarrelState::STATE, BARREL_DRAINING);
    h.set_field(block, BarrelState::COOLDOWN, left as i16);
    if left == 0 {
        barrel_clear(h, weapon, barrel);
    }
}
