//! The anti-gravity points of the contact forces `206090` (`206144` to
//! `206772`; [`super`] has the frame and the callees).
//!
//! The set's anti-gravity rows ([`VehiAntiGravityPoints`], `4ch` bytes
//! each) pair with the buffer's [`HoverPoint`]s: its position, its offset
//! from the centre and its velocity (the linear velocity plus `w x r`). The
//! lift is the row's weight (`ANTIGRAV_HEIGHT`, `RADIUS`) times one plus the
//! tilt (the set's bank lift times the buffer's lean, past a dead band),
//! along the up vector `[4687bc]`; when the point's marker was found and the
//! body's component has a probe shape, `182800` casts it, and a hit under the
//! hover band (`ANTIGRAV_NORMAL_K1` to `ANTIGRAV_NORMAL_K0`) springs
//! (`ANTIGRAV_DAMP_FACTOR`), damped by the velocity along the hit's normal,
//! rippled by `17c900` when the point's ripple is above `ZERO_SCALAR`. The
//! force and its torque `r x f` add to the vectors.

use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Vehi, VehiAntiGravityPoints};
use x87::abi::arith_op;

use super::callee::*;
use super::global::*;
use super::{Frame, Locals, ProbeQuery, accumulate, is_zero, size, vehicle_of};
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::vehicle_gather::{ContactBuffer, HOVER_POINTS, HoverPoint, PhysicsComponent, physics_component};

/// `206144` to `206772`; whether the loop ran (then retail reloads the body
/// from the frame).
#[allow(clippy::too_many_lines)]
pub async fn run<H: Callout>(h: &mut H, fr: &Frame, set: u32) -> bool {
    let (buffer, a) = (fr.buffer, fr.a);
    let vehicle = vehicle_of(set);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let zero = 0.0f32;

    h.set_field(a, Locals::INDEX, 0);
    if h.field(vehicle, Vehi::ANTI_GRAVITY_POINTS_COUNT) <= 0 {
        return false;
    }
    // `ecx`: the up vector, reloaded after the probe's call.
    let mut up = h.read_u32(UP);
    h.set_field(a, Locals::ROW_OFFSET, 0);
    let mut point = buffer.wrapping_add(HOVER_POINTS);
    loop {
        let row = h.field(vehicle, Vehi::ANTI_GRAVITY_POINTS).wrapping_add(h.field(a, Locals::ROW_OFFSET));
        let position = |h: &H, k: u32| h.element(point, HoverPoint::POSITION, k);
        let offset = |h: &H, k: u32| h.element(point, HoverPoint::OFFSET, k);

        // The offset from the centre and the velocity at the point.
        let px = position(h, 0);
        let wy = h.element(a, Locals::ANGULAR, 1);
        let wx = h.element(a, Locals::ANGULAR, 0);
        let wz = h.element(a, Locals::ANGULAR, 2);
        let neg = h.f32_at(MINUS_ONE);
        let v = s.sub(px, f32::from_bits(h.element(buffer, ContactBuffer::CENTRE, 0)));
        h.set_element(point, HoverPoint::OFFSET, 0, v);
        let v = s.sub(position(h, 1), f32::from_bits(h.element(buffer, ContactBuffer::CENTRE, 1)));
        h.set_element(point, HoverPoint::OFFSET, 1, v);
        let v = s.sub(position(h, 2), f32::from_bits(h.element(buffer, ContactBuffer::CENTRE, 2)));
        h.set_element(point, HoverPoint::OFFSET, 2, v);
        let ry = offset(h, 1);
        let one = h.f32_at(ONE);
        let wy_rx = s.mul(wy, offset(h, 0));
        let wy_rz = s.mul(wy, offset(h, 2));
        let ry_wx = s.mul(ry, wx);
        let wx_rz = s.mul(wx, offset(h, 2));
        let cz = s.sub(ry_wx, wy_rx);
        let wz_rx = s.mul(wz, offset(h, 0));
        let wz_ry = s.mul(wz, offset(h, 1));
        let cy = s.sub(wz_rx, wx_rz);
        h.set_element(point, HoverPoint::VELOCITY, 1, cy);
        let lx = h.element(a, Locals::LINEAR, 0);
        h.set_element(point, HoverPoint::VELOCITY, 2, cz);
        let cx = s.sub(wy_rz, wz_ry);
        h.set_element(point, HoverPoint::VELOCITY, 0, cx);
        let v = s.add(lx, cx);
        h.set_element(point, HoverPoint::VELOCITY, 0, v);
        let v = s.add(h.element(a, Locals::LINEAR, 1), h.element(point, HoverPoint::VELOCITY, 1));
        h.set_element(point, HoverPoint::VELOCITY, 1, v);
        let v = s.add(h.element(a, Locals::LINEAR, 2), h.element(point, HoverPoint::VELOCITY, 2));
        h.set_element(point, HoverPoint::VELOCITY, 2, v);

        // The tilt, clamped to [-1, 1], signed against the lean.
        let tilt = s.mul(
            h.field(vehicle, Vehi::STEERING_BANK_REACTION_SCALE),
            f32::from_bits(h.field(buffer, ContactBuffer::CLEARED_8C)),
        );
        let tilt = s.mul(tilt, h.f32_at(TILT));
        let weight = h.field(row, VehiAntiGravityPoints::RADIUS);
        let height = h.element(point, HoverPoint::MARKER_VECTOR, 1);
        let height = f32::from_bits(height);
        let tilt = if s.above(neg, tilt) {
            neg
        } else if s.above(tilt, one) {
            one
        } else {
            tilt
        };
        let lean = h.element(buffer, ContactBuffer::THROTTLE, 0);
        let sign = if s.at_least(lean, zero) { neg } else { one };
        let pitch = h.element(buffer, ContactBuffer::THROTTLE, 1);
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
            let x0 = s.sub(x0, h.f32_at(DEAD_BAND));
            if s.above(zero, x0) {
                zero
            } else if s.above(x0, one) {
                one
            } else {
                x0
            }
        } else {
            let x0 = s.add(x0, h.f32_at(DEAD_BAND));
            if s.above(neg, x0) {
                neg
            } else if s.above(x0, zero) {
                zero
            } else {
                x0
            }
        };

        // The lift: the row's weights times one plus the tilt, along up.
        let x0 = s.mul(h.field(vehicle, Vehi::ANTI_GRAVITY_BANK_LIFT), x1);
        let row10 = h.field(row, VehiAntiGravityPoints::ANTIGRAV_HEIGHT);
        let pos_y = position(h, 1).to_bits();
        let pos_x = position(h, 0).to_bits();
        let x0 = s.add(x0, one);
        let w20 = s.mul(x0, weight);
        h.set_field(a, Locals::LIFT_RADIUS, w20);
        let w10 = s.mul(x0, row10);
        h.set_field(a, Locals::LIFT_HOVER, w10);
        let lift = s.add(w10, w20);
        let query = Locals::QUERY.at(a);
        let v = s.mul(lift, h.f32_at(up));
        h.set_element(query, ProbeQuery::RAY, 0, v);
        let v = s.mul(h.f32_at(up.wrapping_add(4)), lift);
        h.set_element(query, ProbeQuery::RAY, 1, v);
        let up_z = h.f32_at(up.wrapping_add(8));
        h.set_element(query, ProbeQuery::POINT, 1, f32::from_bits(pos_y));
        let probe = h.field(point, HoverPoint::MARKER_FOUND);
        h.set_element(query, ProbeQuery::POINT, 0, f32::from_bits(pos_x));
        let pos_z = position(h, 2).to_bits();
        let v = s.mul(up_z, lift);
        h.set_field(a, Locals::LIFT, lift);
        h.set_element(query, ProbeQuery::RAY, 2, v);
        h.set_element(query, ProbeQuery::POINT, 2, f32::from_bits(pos_z));

        if probe != 0 {
            let handle = h.field(h.field(a, Locals::BODY), ObjectCore::PHYSICS);
            if handle != u32::MAX {
                let component = physics_component(h, handle);
                let flags = h.field(component, PhysicsComponent::FLAGS) >> 5;
                let shape = if flags & 1 != 0 { h.field(component, PhysicsComponent::SHAPE) } else { 0 };
                if shape != 0 {
                    let r = h
                        .call(
                            "contact forces probe 182800",
                            GuestCall::new(PROBE).eax(query).edx(u32::MAX).esi(shape),
                        )
                        .await;
                    if r.eax as u8 != 0 {
                        lift_under(h, &mut s, &mut f, fr, vehicle, point, row, shape).await;
                    }
                    up = h.read_u32(UP);
                }
            }
        }

        // The point's force (the lift added to it) and its torque `r x f`,
        // into the vectors.
        for k in 0..3 {
            let v = s.add(h.element(point, HoverPoint::LIFT, k), h.element(point, HoverPoint::FORCE, k));
            h.set_element(point, HoverPoint::FORCE, k, v);
        }
        let force = |h: &H, k: u32| h.element(point, HoverPoint::FORCE, k);
        let x0 = s.mul(force(h, 1), offset(h, 0));
        let x1 = s.mul(offset(h, 1), force(h, 0));
        let x2 = s.mul(force(h, 2), offset(h, 0));
        let x3 = s.mul(force(h, 1), offset(h, 2));
        let x0 = s.sub(x0, x1);
        let x1 = s.mul(force(h, 0), offset(h, 2));
        let x1 = s.sub(x1, x2);
        let x2 = s.mul(offset(h, 1), force(h, 2));
        h.set_element(point, HoverPoint::TORQUE, 1, x1);
        h.set_element(point, HoverPoint::TORQUE, 2, x0);
        let x2 = s.sub(x2, x3);
        h.set_element(point, HoverPoint::TORQUE, 0, x2);
        accumulate(h, &mut s, fr.force, HoverPoint::FORCE.at(point), [false, true, false]);
        accumulate(h, &mut s, fr.torque, HoverPoint::TORQUE.at(point), [false, false, false]);

        let i = h.field(a, Locals::INDEX).wrapping_add(1);
        let count = h.field(vehicle, Vehi::ANTI_GRAVITY_POINTS_COUNT);
        let offset = h.field(a, Locals::ROW_OFFSET).wrapping_add(VehiAntiGravityPoints::SIZE);
        point = point.wrapping_add(HoverPoint::SIZE);
        h.set_field(a, Locals::INDEX, i);
        h.set_field(a, Locals::ROW_OFFSET, offset);
        if i as i32 >= count {
            return true;
        }
    }
}

/// `20640b` to `206654`: the probe hit; the spring under the hover band,
/// rippled, along the hit's normal, into the point's lift.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn lift_under<H: Callout>(
    h: &mut H,
    s: &mut Sse,
    f: &mut Fpu,
    fr: &Frame,
    vehicle: u32,
    point: u32,
    row: u32,
    shape: u32,
) {
    let (buffer, a) = (fr.buffer, fr.a);
    let query = Locals::QUERY.at(a);
    let zero = 0.0f32;

    // The hit's height over the lift, and where it sits in the band
    // (`ANTIGRAV_NORMAL_K1` to `ANTIGRAV_NORMAL_K0`): 0 at or past one end,
    // 1 at or past the other.
    let x0 = s.mul(h.field(a, Locals::LIFT), h.field(query, ProbeQuery::FRACTION));
    let x0 = s.sub(x0, h.field(a, Locals::LIFT_RADIUS));
    let low = h.field(row, VehiAntiGravityPoints::ANTIGRAV_NORMAL_K1);
    let at = h.element(point, HoverPoint::UP, 2);
    h.set_field(a, Locals::GAP, x0);
    let high = h.field(row, VehiAntiGravityPoints::ANTIGRAV_NORMAL_K0);
    let span = s.sub(low, high);
    let span_size = size(s, span);
    let floor = h.f32_at(FLOOR);
    let band = 'band: {
        if !s.above(floor, span_size) {
            let back = s.sub(high, low);
            let back_size = size(s, back);
            if !s.above(floor, back_size) {
                let v = if s.above(low, high) {
                    if !s.below(high, at) {
                        zero
                    } else if s.at_least(at, low) {
                        h.f32_at(ONE)
                    } else {
                        let d = s.sub(at, high);
                        s.div(d, span)
                    }
                } else if s.at_least(low, at) {
                    h.f32_at(ONE)
                } else if !s.below(at, high) {
                    zero
                } else {
                    let d = s.sub(high, at);
                    s.div(d, back)
                };
                break 'band v;
            }
        }
        if s.at_least(high, at) { zero } else { h.f32_at(ONE) }
    };

    // The spring: the gap's share of the lift, squared, against the
    // velocity along the normal.
    let gap = h.field(a, Locals::GAP);
    let share = if s.above(gap, zero) {
        let q = s.div(gap, h.field(a, Locals::LIFT_HOVER));
        let v = s.sub(h.f32_at(ONE), q);
        h.set_field(a, Locals::SHARE, v);
        v
    } else {
        let v = h.f32_at(ONE);
        h.set_field(a, Locals::SHARE, v);
        v
    };
    let normal = |h: &H, k: u32| h.element(query, ProbeQuery::NORMAL, k);
    let ny = normal(h, 1);
    let vz = h.element(point, HoverPoint::VELOCITY, 2);
    let nz = normal(h, 2);
    let g = h.f32_at(h.read_u32(GRAVITY));
    let vz = s.mul(vz, nz);
    let t = s.mul(ny, h.element(point, HoverPoint::VELOCITY, 1));
    let along = s.add(vz, t);
    let nx = normal(h, 0);
    let spring = s.mul(g, share);
    let spring = s.mul(spring, share);
    let t = s.mul(nx, h.element(point, HoverPoint::VELOCITY, 0));
    let along = s.add(along, t);
    let along = s.mul(along, h.field(row, VehiAntiGravityPoints::ANTIGRAV_DAMP_FACTOR));
    let x0 = s.sub(spring, along);
    let x0 = s.mul(x0, h.field(point, HoverPoint::SPRING_SCALE));
    let x0 = s.mul(x0, h.field(row, VehiAntiGravityPoints::ANTIGRAV_STRENGTH));
    let x0 = s.mul(x0, h.field(buffer, ContactBuffer::MASS));
    let clock = h.read_u32(CLOCK);
    let x0 = s.mul(x0, band);
    let depth = h.field(point, HoverPoint::RIPPLE);
    let ripple = s.above(depth, h.f32_at(ZERO_SCALAR));
    h.set_field(a, Locals::SPRING, x0);
    let (mut nx, mut ny, mut nz, mut x0, mut x1) = (nx, ny, nz, x0, share);
    if ripple {
        // `(i + 1) / count` and `i` set the ripple's phase; `17c900`
        // (channel 8) answers its noise.
        let count = h.field(vehicle, Vehi::ANTI_GRAVITY_POINTS_COUNT);
        let next = (h.field(a, Locals::INDEX) as i32).wrapping_add(1);
        // The loop runs only while `i < count`, so `count` is positive.
        let q = ripple_quotient(next, count);
        h.set_field(a, Locals::PHASE, q as u32);
        f.ld_int(h.field(a, Locals::PHASE) as i32);
        f.op_mem(arith_op::MUL, h.read_u32(RIPPLE_SPREAD));
        f.op_mem(arith_op::ADD, h.read_u32(TWO));
        f.op_i32(arith_op::MUL, h.read_u32(clock.wrapping_add(8)));
        f.op_mem(arith_op::MUL, h.read_u32(clock.wrapping_add(4)));
        f.op_mem(arith_op::MUL, h.read_u32(RIPPLE_RATE));
        f.ld_int(h.field(a, Locals::INDEX) as i32);
        f.op_mem(arith_op::MUL, h.read_u32(RIPPLE_STEP));
        f.faddp();
        h.set_field(a, Locals::PHASE, f.store(true));
        let phase = h.field(a, Locals::PHASE);
        // 2065cd keeps the probe shape in ESI (2063e6) and the clock in ECX (206568).
        let noise = GuestCall::new(NOISE).eax(8).ecx(clock).esi(shape).args([phase]);
        let r = h.call("contact forces noise 17c900", noise).await;
        let n = s.mul(f32::from_bits(r.xmm0 as u32), h.f32_at(RIPPLE_SCALE));
        let n = s.add(n, h.f32_at(RIPPLE_BIAS));
        let n = s.mul(n, h.field(point, HoverPoint::RIPPLE));
        let rest = s.sub(h.f32_at(ONE), n);
        let v = s.mul(rest, h.field(a, Locals::SPRING));
        h.set_field(a, Locals::SPRING, v);
        nx = normal(h, 0);
        ny = normal(h, 1);
        nz = normal(h, 2);
        x1 = h.field(a, Locals::SHARE);
        x0 = h.field(a, Locals::SPRING);
    }
    for (k, n) in [(0u32, nx), (1, ny), (2, nz)] {
        let v = s.mul(n, x0);
        let v = s.add(v, h.element(point, HoverPoint::LIFT, k));
        h.set_element(point, HoverPoint::LIFT, k, v);
    }
    h.set_field(point, HoverPoint::HIT, 1);
    h.set_field(point, HoverPoint::SHARE, x1);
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
