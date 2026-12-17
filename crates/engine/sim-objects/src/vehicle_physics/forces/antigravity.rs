//! The anti-gravity points of the contact forces `206090` (`206144` to
//! `206772`; [`super`] has the frame and the callees).
//!
//! The set's `+3c` rows (`+40`, `4ch` bytes each) pair with the buffer's
//! points (`e` below is the point's `edi`, `buffer + e0 + a8h * i`): its
//! position at `e - 1c`, its offset from the centre at `e - 10`, its
//! velocity (the linear velocity plus `w x r`) at `e - 4`. The lift is the
//! row's weight (`+10`, `+20`) times one plus the tilt (`set +2c` times
//! the buffer's lean `+74`, `+78`, past a dead band), along the up vector
//! `[4687bc]`; when the point's `+31` byte asks and the body's component
//! has a probe (`+4` bit 5, `+9c`), `182800` casts it, and a hit under the
//! hover band (`+18` to `+1c`) springs (`+14`), damped by the velocity
//! along the hit's normal, rippled by `17c900` when `e + 50` is above
//! `K_ZERO`. The force (`e + 8`) and its torque `r x f` (`e + 14`) add to
//! the vectors.

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use super::addr::*;
use super::{Frame, accumulate, is_zero, size};
use crate::callout::Callout;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// `206144` to `206772`; whether the loop ran (then retail reloads the body
/// from the frame).
#[allow(clippy::too_many_lines)]
pub async fn run<H: Callout>(h: &mut H, fr: &Frame, set: u32) -> bool {
    let (buffer, l) = (fr.buffer, |o: u32| fr.l(o));
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    h.write_u32(l(0x1c), 0);
    if h.read_u32(set.wrapping_add(0x3c)) as i32 <= 0 {
        return false;
    }
    // `ecx`: the up vector, reloaded after the probe's call.
    let mut up = h.read_u32(UP);
    h.write_u32(l(0x24), 0);
    let mut e = buffer.wrapping_add(0xe0);
    loop {
        let p = move |o: i32| e.wrapping_add(o as u32);
        let row = h.read_u32(set.wrapping_add(0x40)).wrapping_add(h.read_u32(l(0x24)));

        // The offset from the centre and the velocity at the point.
        let px = h.f32_at(p(-0x1c));
        let wy = h.f32_at(l(0xc4));
        let wx = h.f32_at(l(0xc0));
        let wz = h.f32_at(l(0xc8));
        let neg = h.f32_at(K_MINUS_ONE);
        let v = s.sub(px, h.f32_at(buffer.wrapping_add(0x60)));
        h.put_f32(p(-0x10), v);
        let v = s.sub(h.f32_at(p(-0x18)), h.f32_at(buffer.wrapping_add(0x64)));
        h.put_f32(p(-0xc), v);
        let v = s.sub(h.f32_at(p(-0x14)), h.f32_at(buffer.wrapping_add(0x68)));
        h.put_f32(p(-8), v);
        let ry = h.f32_at(p(-0xc));
        let one = h.f32_at(K_ONE);
        let wy_rx = s.mul(wy, h.f32_at(p(-0x10)));
        let wy_rz = s.mul(wy, h.f32_at(p(-8)));
        let ry_wx = s.mul(ry, wx);
        let wx_rz = s.mul(wx, h.f32_at(p(-8)));
        let cz = s.sub(ry_wx, wy_rx);
        let wz_rx = s.mul(wz, h.f32_at(p(-0x10)));
        let wz_ry = s.mul(wz, h.f32_at(p(-0xc)));
        let cy = s.sub(wz_rx, wx_rz);
        h.put_f32(p(0), cy);
        let lx = h.f32_at(l(0xb4));
        h.put_f32(p(4), cz);
        let cx = s.sub(wy_rz, wz_ry);
        h.put_f32(p(-4), cx);
        let v = s.add(lx, cx);
        h.put_f32(p(-4), v);
        let v = s.add(h.f32_at(l(0xb8)), h.f32_at(p(0)));
        h.put_f32(p(0), v);
        let v = s.add(h.f32_at(l(0xbc)), h.f32_at(p(4)));
        h.put_f32(p(4), v);

        // The tilt, clamped to [-1, 1], signed against the lean.
        let tilt = s.mul(h.f32_at(set.wrapping_add(0x30)), h.f32_at(buffer.wrapping_add(0x8c)));
        let tilt = s.mul(tilt, h.f32_at(K_TILT));
        let weight = h.f32_at(row.wrapping_add(0x20));
        let height = h.f32_at(p(0x38));
        let tilt = if s.above(neg, tilt) {
            neg
        } else if s.above(tilt, one) {
            one
        } else {
            tilt
        };
        let lean = h.f32_at(buffer.wrapping_add(0x74));
        let sign = if s.at_least(lean, zero) { neg } else { one };
        let pitch = h.f32_at(buffer.wrapping_add(0x78));
        let x0 = s.mul(sign, tilt);
        let level = is_zero(&mut s, x0);
        let pitch = s.mul(pitch, height);
        let pull = s.sub(zero, pitch);
        let eax: i32 = if level {
            0
        } else if s.above(zero, x0) {
            -1
        } else {
            1
        };
        let pull_negative = s.below(pull, zero);
        let x0 = s.mul(x0, x0);
        let x0 = s.mul(x0, eax as f32);
        let x0 = s.mul(x0, height);
        let pull_size = if pull_negative { s.sub(zero, pull) } else { pull };
        let x0_size = size(&mut s, x0);
        let x0 = if s.above(pull_size, x0_size) { pull } else { x0 };
        let x1 = if s.above(x0, zero) {
            let x0 = s.sub(x0, h.f32_at(K_DEAD_BAND));
            if s.above(zero, x0) {
                zero
            } else if s.above(x0, one) {
                one
            } else {
                x0
            }
        } else {
            let x0 = s.add(x0, h.f32_at(K_DEAD_BAND));
            if s.above(neg, x0) {
                neg
            } else if s.above(x0, zero) {
                zero
            } else {
                x0
            }
        };

        // The lift: the row's weights times one plus the tilt, along up.
        let x0 = s.mul(h.f32_at(set.wrapping_add(0x2c)), x1);
        let row10 = h.f32_at(row.wrapping_add(0x10));
        let pos_y = h.read_u32(p(-0x18));
        let pos_x = h.read_u32(p(-0x1c));
        let x0 = s.add(x0, one);
        let w20 = s.mul(x0, weight);
        h.put_f32(l(0x3c), w20);
        let w10 = s.mul(x0, row10);
        h.put_f32(l(0x38), w10);
        let lift = s.add(w10, w20);
        let v = s.mul(lift, h.f32_at(up));
        h.put_f32(l(0xf4), v);
        let v = s.mul(h.f32_at(up.wrapping_add(4)), lift);
        h.put_f32(l(0xf8), v);
        let up_z = h.f32_at(up.wrapping_add(8));
        h.write_u32(l(0xec), pos_y);
        let probe = h.read_u8(p(0x31));
        h.write_u32(l(0xe8), pos_x);
        let pos_z = h.read_u32(p(-0x14));
        let v = s.mul(up_z, lift);
        h.put_f32(l(0x30), lift);
        h.put_f32(l(0xfc), v);
        h.write_u32(l(0xf0), pos_z);

        if probe != 0 {
            let handle = h.read_u32(h.read_u32(l(0x50)).wrapping_add(0xb4));
            if handle != u32::MAX {
                let data = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(0x44));
                let rec = (handle & 0xffff).wrapping_mul(0xa0);
                let flags = h.read_u32(rec.wrapping_add(data).wrapping_add(4)) >> 5;
                let rec = rec.wrapping_add(data);
                let shape = if flags & 1 != 0 { h.read_u32(rec.wrapping_add(0x9c)) } else { 0 };
                if shape != 0 {
                    let r = h
                        .call(
                            "contact forces probe 182800",
                            GuestCall::new(PROBE).eax(l(0xe8)).edx(u32::MAX).esi(shape),
                        )
                        .await;
                    if r.eax as u8 != 0 {
                        lift_under(h, &mut s, &mut f, fr, set, e, row, shape).await;
                    }
                    up = h.read_u32(UP);
                }
            }
        }

        // The point's force (`e + 40` added to `e + 8`) and its torque
        // `r x f` (`e + 14`), into the vectors.
        for o in [0x8u32, 0xc, 0x10] {
            let v = s.add(h.f32_at(e.wrapping_add(0x38 + o)), h.f32_at(e.wrapping_add(o)));
            h.put_f32(e.wrapping_add(o), v);
        }
        let x0 = s.mul(h.f32_at(p(0xc)), h.f32_at(p(-0x10)));
        let x1 = s.mul(h.f32_at(p(-0xc)), h.f32_at(p(8)));
        let x2 = s.mul(h.f32_at(p(0x10)), h.f32_at(p(-0x10)));
        let x3 = s.mul(h.f32_at(p(0xc)), h.f32_at(p(-8)));
        let x0 = s.sub(x0, x1);
        let x1 = s.mul(h.f32_at(p(8)), h.f32_at(p(-8)));
        let x1 = s.sub(x1, x2);
        let x2 = s.mul(h.f32_at(p(-0xc)), h.f32_at(p(0x10)));
        h.put_f32(p(0x18), x1);
        h.put_f32(p(0x1c), x0);
        let x2 = s.sub(x2, x3);
        h.put_f32(p(0x14), x2);
        accumulate(h, &mut s, fr.force, p(8), [false, true, false]);
        accumulate(h, &mut s, fr.torque, p(0x14), [false, false, false]);

        let i = h.read_u32(l(0x1c)).wrapping_add(1);
        let count = h.read_u32(set.wrapping_add(0x3c));
        let offset = h.read_u32(l(0x24)).wrapping_add(0x4c);
        e = e.wrapping_add(0xa8);
        h.write_u32(l(0x1c), i);
        h.write_u32(l(0x24), offset);
        if i as i32 >= count as i32 {
            return true;
        }
    }
}

/// `20640b` to `206654`: the probe hit; the spring under the hover band,
/// rippled, along the hit's normal (`a + 104`), into `e + 40`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn lift_under<H: Callout>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, set: u32, e: u32, row: u32, shape: u32) {
    let (buffer, l) = (fr.buffer, |o: u32| fr.l(o));
    let p = move |o: i32| e.wrapping_add(o as u32);
    let zero = 0.0f32;

    // The hit's height over the lift, and where it sits in the band
    // (`+18` to `+1c`): 0 at or past one end, 1 at or past the other.
    let x0 = s.mul(h.f32_at(l(0x30)), h.f32_at(l(0x100)));
    let x0 = s.sub(x0, h.f32_at(l(0x3c)));
    let low = h.f32_at(row.wrapping_add(0x18));
    let at = h.f32_at(p(-0x2c));
    h.put_f32(l(0x40), x0);
    let high = h.f32_at(row.wrapping_add(0x1c));
    let span = s.sub(low, high);
    let span_size = size(s, span);
    let floor = h.f32_at(K_FLOOR);
    let band = 'band: {
        if !s.above(floor, span_size) {
            let back = s.sub(high, low);
            let back_size = size(s, back);
            if !s.above(floor, back_size) {
                let v = if s.above(low, high) {
                    if !s.below(high, at) {
                        zero
                    } else if s.at_least(at, low) {
                        h.f32_at(K_ONE)
                    } else {
                        let d = s.sub(at, high);
                        s.div(d, span)
                    }
                } else if s.at_least(low, at) {
                    h.f32_at(K_ONE)
                } else if !s.below(at, high) {
                    zero
                } else {
                    let d = s.sub(high, at);
                    s.div(d, back)
                };
                break 'band v;
            }
        }
        if s.at_least(high, at) { zero } else { h.f32_at(K_ONE) }
    };

    // The spring: the gap's share of the lift, squared, against the
    // velocity along the normal.
    let gap = h.f32_at(l(0x40));
    let share = if s.above(gap, zero) {
        let q = s.div(gap, h.f32_at(l(0x38)));
        let v = s.sub(h.f32_at(K_ONE), q);
        h.put_f32(l(0x2c), v);
        v
    } else {
        let v = h.f32_at(K_ONE);
        h.put_f32(l(0x2c), v);
        v
    };
    let ny = h.f32_at(l(0x108));
    let vz = h.f32_at(p(4));
    let nz = h.f32_at(l(0x10c));
    let g = h.f32_at(h.read_u32(GRAVITY));
    let vz = s.mul(vz, nz);
    let t = s.mul(ny, h.f32_at(p(0)));
    let along = s.add(vz, t);
    let nx = h.f32_at(l(0x104));
    let spring = s.mul(g, share);
    let spring = s.mul(spring, share);
    let t = s.mul(nx, h.f32_at(p(-4)));
    let along = s.add(along, t);
    let along = s.mul(along, h.f32_at(row.wrapping_add(0x14)));
    let x0 = s.sub(spring, along);
    let x0 = s.mul(x0, h.f32_at(p(0x4c)));
    let x0 = s.mul(x0, h.f32_at(row.wrapping_add(8)));
    let x0 = s.mul(x0, h.f32_at(buffer.wrapping_add(0x6c)));
    let clock = h.read_u32(CLOCK);
    let x0 = s.mul(x0, band);
    let depth = h.f32_at(p(0x50));
    let ripple = s.above(depth, h.f32_at(K_ZERO));
    h.put_f32(l(0x34), x0);
    let (mut nx, mut ny, mut nz, mut x0, mut x1) = (nx, ny, nz, x0, share);
    if ripple {
        // `(i + 1) / count` and `i` set the ripple's phase; `17c900`
        // (channel 8) answers its noise.
        let count = h.read_u32(set.wrapping_add(0x3c)) as i32;
        let next = (h.read_u32(l(0x1c)) as i32).wrapping_add(1);
        // The loop runs only while `i < count`, so `count` is positive.
        let q = ripple_quotient(next, count);
        h.write_u32(l(0x14), q as u32);
        f.ld_int(h.read_u32(l(0x14)) as i32);
        f.op_mem(arith_op::MUL, h.read_u32(K_RIPPLE_SPREAD));
        f.op_mem(arith_op::ADD, h.read_u32(K_TWO));
        f.op_i32(arith_op::MUL, h.read_u32(clock.wrapping_add(8)));
        f.op_mem(arith_op::MUL, h.read_u32(clock.wrapping_add(4)));
        f.op_mem(arith_op::MUL, h.read_u32(K_RIPPLE_RATE));
        f.ld_int(h.read_u32(l(0x1c)) as i32);
        f.op_mem(arith_op::MUL, h.read_u32(K_RIPPLE_STEP));
        f.faddp();
        h.write_u32(l(0x14), f.store(true));
        let phase = h.read_u32(l(0x14));
        // 2065cd keeps the probe shape in ESI (2063e6) and the clock in ECX (206568).
        let noise = GuestCall::new(NOISE).eax(8).ecx(clock).esi(shape).args([phase]);
        let r = h.call("contact forces noise 17c900", noise).await;
        let n = s.mul(f32::from_bits(r.xmm0 as u32), h.f32_at(K_RIPPLE_SCALE));
        let n = s.add(n, h.f32_at(K_RIPPLE_BIAS));
        let n = s.mul(n, h.f32_at(p(0x50)));
        let rest = s.sub(h.f32_at(K_ONE), n);
        let v = s.mul(rest, h.f32_at(l(0x34)));
        h.put_f32(l(0x34), v);
        nx = h.f32_at(l(0x104));
        ny = h.f32_at(l(0x108));
        nz = h.f32_at(l(0x10c));
        x1 = h.f32_at(l(0x2c));
        x0 = h.f32_at(l(0x34));
    }
    for (n, o) in [(nx, 0x40u32), (ny, 0x44), (nz, 0x48)] {
        let v = s.mul(n, x0);
        let v = s.add(v, h.f32_at(e.wrapping_add(o)));
        h.put_f32(e.wrapping_add(o), v);
    }
    h.write_u8(p(0x30), 1);
    h.put_f32(p(0x54), x1);
}

/// `(i + 1) / count` (`idiv`). The loop runs only while `i < count`, so a
/// count that is not positive here means guest memory changed under it; retail
/// would fault, the port logs a gap and takes 0.
fn ripple_quotient(next: i32, count: i32) -> i32 {
    match next.checked_div(count) {
        Some(q) => q,
        None => logging::gap!(0, "contact forces anti-gravity ripple: the count {count:#x} is zero or overflows the quotient; phase 0"),
    }
}

#[cfg(test)]
mod tests {
    use super::ripple_quotient;

    #[test]
    fn a_bad_count_is_a_gap_not_a_panic() {
        assert_eq!(ripple_quotient(3, 2), 1);
        for (next, count) in [(3, 0), (i32::MIN, -1)] {
            if let Some(q) = logging::gap::probe(|| ripple_quotient(next, count)) {
                assert_eq!(q, 0);
            }
        }
    }
}
