//! `d8b50 (edx rates, esi count, ebx pending, edi sum; stack: flag) -> al`,
//! `ret 4`: the recent damage's decay, as a kernel over guest memory,
//! transcribed from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Biped leaves"). It calls nothing; its floats are retail's scalar SSE
//! and its two `fistp`s round to nearest as the game's control word does.

use std::cmp::Ordering;

use guest_layout::Off;

use super::guest::GuestMem;
use crate::fields::Fields;
use crate::sse::Sse;
use crate::unit_update::fistp;

/// The image's words, by address.
pub mod global {
    /// `[45dc0c]`: the decay rate used when no rates record is given.
    pub const DEFAULT_RATE: u32 = 0x0045_dc0c;
    /// `[45dbc0]`: `1.0`.
    pub const ONE: u32 = super::super::guest::IMAGE_ONE;
    /// `[45dbdc]`: the smallest rate that decays.
    pub const FLOOR: u32 = super::super::guest::IMAGE_EPSILON;
    /// `[510c54]`: the tick rate's record, the rate a word at `+2`.
    pub const TICK_RATE: u32 = 0x0051_0c54;
}

/// The rates record: the delay before, and the rate of, the decay of the
/// sum and of the pending damage.
const SUM_DELAY: Off<f32> = Off::new(0x30);
const SUM_RATE: Off<f32> = Off::new(0x34);
const PENDING_DELAY: Off<f32> = Off::new(0x38);
const PENDING_RATE: Off<f32> = Off::new(0x3c);
/// The tick rate record's word, the ticks per second.
const TICKS_PER_SECOND: Off<i16> = Off::new(2);
/// The count byte that stops the decay: nothing is left to decay.
const DONE: u8 = 0xff;
/// The count the byte steps up to at most.
const COUNT_MAX: i32 = 0x7f;

/// `d8b50`. `e` is the entry `ESP` (`E-8` and `E-4` take the `fistp`
/// words as retail); `eax` the entry's. A count byte of `ff` answers 0 at
/// once. Else the count steps (at most `7f`); `rates` (or, when 0, the
/// default `[45dc0c]` four times; `rates+30` a delay and `+34` a rate for
/// the sum, `+38` and `+3c` for the pending) decay each positive float
/// once the count reaches its delay in ticks, by one over the rate in
/// ticks, never below 0 (to 0 at once with a rate under `[45dbdc]`).
/// `flag` zeroes the sum; with both at 0 the count becomes `ff`. Answers
/// 1 in `al`, the final comparison flags in `ah` and the tick rate
/// pointer's high word.
pub fn recent<H: GuestMem>(h: &mut H, e: u32, eax: u32, rates: u32, count: u32, pending: u32, sum: u32, flag: u32) -> u32 {
    let c = h.read_u8(count);
    if c == DONE {
        return eax & !0xff;
    }
    let mut s = Sse::new();
    let k = h.f32_at(global::DEFAULT_RATE);
    let (d_sum, r_sum, d_pend, r_pend) = if rates == 0 {
        (0.0, k, k, k)
    } else {
        (h.field(rates, SUM_DELAY), h.field(rates, SUM_RATE), h.field(rates, PENDING_DELAY), h.field(rates, PENDING_RATE))
    };
    let n = (i32::from(c as i8) + 1).min(COUNT_MAX);
    h.write_u8(count, n as u8);
    let floor = h.f32_at(global::FLOOR);
    let one = h.f32_at(global::ONE);
    let ticks = h.read_u32(global::TICK_RATE);
    let rate = f32::from(h.field(ticks, TICKS_PER_SECOND));
    if s.above(h.f32_at(sum), 0.0) {
        let delay = s.mul(rate, d_sum);
        h.write_u32(e.wrapping_sub(8), delay.to_bits());
        let whole = fistp(delay);
        h.write_u32(e.wrapping_sub(4), whole as u32);
        if i32::from(h.read_u8(count) as i8) >= whole {
            decay(h, &mut s, sum, rate, r_sum, floor, one);
        }
    }
    if s.above(h.f32_at(pending), 0.0) {
        let delay = s.mul(rate, d_pend);
        h.write_u32(e.wrapping_sub(4), delay.to_bits());
        let whole = fistp(delay);
        h.write_u32(e.wrapping_sub(8), whole as u32);
        if i32::from(h.read_u8(count) as i8) >= whole {
            decay(h, &mut s, pending, rate, r_pend, floor, one);
        }
    }
    // Both exits run LAHF after comparing a float to zero. A nonzero
    // sum returns immediately, so only read pending if that path falls through.
    let answer = |order| {
        let ah: u32 = match order {
            Some(Ordering::Equal) => 0x42,
            Some(Ordering::Greater) => 0x02,
            Some(Ordering::Less) => 0x03,
            None => 0x47,
        };
        (ticks & 0xffff_0000) | (ah << 8) | 1
    };
    if flag as u8 != 0 {
        h.write_u32(sum, 0);
    } else {
        let order = s.ucmp(h.f32_at(sum), 0.0);
        if order != Some(Ordering::Equal) {
            return answer(order);
        }
    }
    let order = s.ucmp(h.f32_at(pending), 0.0);
    if order == Some(Ordering::Equal) {
        h.write_u8(count, DONE);
    }
    answer(order)
}

/// One float's step: less one over `rate · r` when `r` passes the floor,
/// kept at least 0, else 0.
fn decay<H: GuestMem>(h: &mut H, s: &mut Sse, at: u32, rate: f32, r: f32, floor: f32, one: f32) {
    if !s.above(r, floor) {
        h.write_u32(at, 0);
        return;
    }
    let per = s.mul(rate, r);
    let step = s.div(one, per);
    let v = s.sub(h.f32_at(at), step);
    h.write_u32(at, if s.above(0.0, v) { 0 } else { v.to_bits() });
}

#[test]
fn recent_returns_the_last_comparison_flags() {
    use super::guest::fake::Mem;

    for (sum, pending, flag, expected) in [
        (0.0f32, 0.0f32, 0, 0x42u32),
        (1.0, -1.0, 0, 0x02),
        (1.0, -1.0, 1, 0x03),
        (0.0, f32::NAN, 0, 0x47),
    ] {
        let mut h = Mem::new();
        h.write_u32(global::TICK_RATE, 0x0060_3700);
        h.write_u16(0x0060_3702, 30);
        h.put_f32(0x1030, 1.0);
        h.put_f32(0x2004, pending);
        h.put_f32(0x2008, sum);
        let eax = recent(&mut h, 0x3000, 0, 0x1000, 0x2000, 0x2004, 0x2008, flag);
        assert_eq!(eax, 0x0060_0001 | (expected << 8));
    }
}
