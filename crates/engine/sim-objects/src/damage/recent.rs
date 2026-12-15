//! `d8b50 (edx rates, esi count, ebx pending, edi sum; stack: flag) -> al`,
//! `ret 4`: the recent damage's decay, as a kernel over guest memory,
//! transcribed from `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Biped leaves"). It calls nothing; its floats are retail's scalar SSE
//! and its two `fistp`s round to nearest as the game's control word does.

use super::guest::GuestMem;
use crate::sse::Sse;
use crate::unit_update::fistp;

/// The image's words, by address.
pub mod addr {
    /// The default rates (`[45dc0c]`), one, the floor and the tick rate's
    /// record (`[510c54]`, the rate at `+2`).
    pub const K_RATE: u32 = 0x0045_dc0c;
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_FLOOR: u32 = 0x0045_dbdc;
    pub const TICK_RATE: u32 = 0x0051_0c54;
}

/// `d8b50`. `e` is the entry `ESP` (`E-8` and `E-4` take the `fistp`
/// words as retail); `eax` the entry's. A count byte of `ff` answers 0 at
/// once. Else the count steps (at most `7f`); `rates` (or, when 0, the
/// default `[45dc0c]` four times; `rates+30` a delay and `+34` a rate for
/// the sum, `+38` and `+3c` for the pending) decay each positive float
/// once the count reaches its delay in ticks, by one over the rate in
/// ticks, never below 0 (to 0 at once with a rate under `[45dbdc]`).
/// `flag` zeroes the sum; with both at 0 the count becomes `ff`. Answers
/// 1 in `al`, the tick rate's pointer past it.
pub fn recent<H: GuestMem>(h: &mut H, e: u32, eax: u32, rates: u32, count: u32, pending: u32, sum: u32, flag: u32) -> u32 {
    let c = h.read_u8(count);
    if c == 0xff {
        return eax & !0xff;
    }
    let mut s = Sse::new();
    let k = h.f32_at(addr::K_RATE);
    let (d_sum, r_sum, d_pend, r_pend) = if rates == 0 {
        (0.0, k, k, k)
    } else {
        let f = |o: u32| h.f32_at(rates.wrapping_add(o));
        (f(0x30), f(0x34), f(0x38), f(0x3c))
    };
    let n = (i32::from(c as i8) + 1).min(0x7f);
    h.write_u8(count, n as u8);
    let floor = h.f32_at(addr::K_FLOOR);
    let one = h.f32_at(addr::K_ONE);
    let ticks = h.read_u32(addr::TICK_RATE);
    let rate = || f32::from(h.read_u16(ticks.wrapping_add(2)) as i16);
    let rate = rate();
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
    let answer = (ticks & !0xff) | 1;
    if flag as u8 != 0 {
        h.write_u32(sum, 0);
    } else if s.differs(h.f32_at(sum), 0.0) {
        return answer;
    }
    if s.differs(h.f32_at(pending), 0.0) {
        return answer;
    }
    h.write_u8(count, 0xff);
    answer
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
