//! The trigger fire `103ce0` and the barrel's fractional counters `103e60`
//! and `103f60` as typed kernels (docs/rewrites/sim-bridge/lifted-to-rust-map.md,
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

use super::NONE;
use super::fp::{floor, ftol};
use super::slot::fistp;
use super::states::{START_EFFECT, TRIGGER_NOTICE};
use super::triggers::{RATE_RECORD, barrel_clear};
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE};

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
    let def = h.definition(h.read_u32(b));
    let record = h.read_u32(def.wrapping_add(0x2cc)).wrapping_add((trigger as u32) << 6);
    let holder = if h.read_u8(b.wrapping_add(0x12c)) & 1 != 0 { h.read_u32(b.wrapping_add(0x154)) } else { NONE };
    let effect = h.read_u32(record.wrapping_add(0x34));
    let started = h.call("trigger fire effect 1039a0", GuestCall::new(START_EFFECT).eax(effect).ecx(weapon).args([NONE, 0, 0])).await.eax;
    let at = b.wrapping_add((trigger as u32).wrapping_mul(12));
    h.write_u32(at.wrapping_add(0x214), started);
    let delay = fistp(rate(&*h) as f32 * h.f32_at(record.wrapping_add(0x1c)));
    let body = h.body(Datum(weapon)).wrapping_add((trigger as u32).wrapping_mul(12));
    h.write_u8(body.wrapping_add(0x20c), 1);
    h.write_u16(body.wrapping_add(0x20e), delay as u16);
    if holder == NONE {
        return holder;
    }
    h.call("trigger fire notice c86e0", GuestCall::new(TRIGGER_NOTICE).eax(holder).args([1])).await.eax
}

/// `103e60`.
pub fn recover<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let barrel = sext16(barrel) as u32;
    let body = h.body(Datum(weapon));
    let def = h.definition(h.read_u32(body));
    let one = h.f32_at(ONE);
    let record = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add(barrel.wrapping_mul(0xec));
    let block = body.wrapping_add(barrel.wrapping_mul(0x34)).wrapping_add(0x1a4);
    let kept = one - h.f32_at(record.wrapping_add(0x24));
    let whole = rate(&*h) as f32 * h.f32_at(record.wrapping_add(0x20));
    let scaled = kept * whole;
    let mut count = ftol(floor(f64::from(scaled)));
    let fraction = (f64::from(whole) - floor(f64::from(whole))) as f32;
    let sum = h.f32_at(block.wrapping_add(0x28)) + fraction;
    h.put_f32(block.wrapping_add(0x28), sum);
    // `comiss; jb`: below one, or unordered, skips the carry.
    if !(sum < one) {
        let carry = floor(f64::from(sum));
        let rest = (f64::from(h.f32_at(block.wrapping_add(0x28))) - carry) as f32;
        h.put_f32(block.wrapping_add(0x28), rest);
        count = count.wrapping_add(ftol(carry));
    }
    h.write_u16(block.wrapping_add(2), count as u16);
    h.write_u8(block.wrapping_add(1), 2);
}

/// `103f60`.
pub fn drain<H: GuestMem + ?Sized>(h: &mut H, weapon: u32, barrel: u32) {
    let index = sext16(barrel) as u32;
    let body = h.body(Datum(weapon));
    let def = h.definition(h.read_u32(body));
    let block = body.wrapping_add(index.wrapping_mul(0x34)).wrapping_add(0x1a4);
    let record = h.read_u32(def.wrapping_add(0x2d4)).wrapping_add(index.wrapping_mul(0xec));
    let whole = f64::from(rate(&*h)) * f64::from(h.f32_at(record.wrapping_add(0x20)));
    let all = ftol(floor(whole));
    let kept = f64::from(h.f32_at(ONE)) - f64::from(h.f32_at(record.wrapping_add(0x24)));
    let scaled = kept * f64::from(rate(&*h)) * f64::from(h.f32_at(record.wrapping_add(0x20)));
    let left = all.wrapping_sub(ftol(floor(scaled)));
    h.write_u8(block.wrapping_add(1), 3);
    h.write_u16(block.wrapping_add(2), left as u16);
    if left == 0 {
        barrel_clear(h, weapon, barrel);
    }
}
