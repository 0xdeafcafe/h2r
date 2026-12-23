//! The friction contacts of the contact forces `206090` (`2067c4` to
//! `207658`; [`super`] has the frame and the callees), and the contact
//! setup `207ab0` it calls for each ([`setup`]).
//!
//! Contact `i` is the buffer's [`FrictionContact`] with the set's friction
//! row ([`VehiFrictionPoints`]) and the frame's [`ContactRecord`]
//! (`1821d0`'s). A contact whose `RELEASED` byte is set is released
//! (`2079f0`). Otherwise its velocity (less the ground's when it stands on
//! moving ground) and its setup give the normal and the depth; a contact
//! deeper than `SMALL` takes the spring (gravity over the set's ground
//! depth times the depth, less the set's ground damping along the normal),
//! pushes the other object's rigid body (`1d1010`, unless the record names
//! none, the body is fixed or its motion type is 6), then friction along
//! the tangent: static (the row's braking or slip limits) or sliding, and
//! feeds its hold record twice (`2078f0`, the second with `AGAIN` set),
//! keeping each answered handle once in the frame's list (`HELD`, at most
//! 32). Every contact's force and torque add to the vectors; a tread's (row
//! flags bit 1) slides the buffer's [`ContactBuffer::SLIDE`].

use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Vehi, VehiFrictionPoints};
use x87::abi::arith_op;

use super::callee::*;
use super::global::*;
use super::{ContactRecord, Frame, HoldRecord, Locals, accumulate, copy3, is_zero, length3, small, vehicle_of};
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;
use crate::vehicle_gather::{
    BODY_ENTRY_BODY, BODY_ENTRY_SIZE, BODY_FIXED, BODY_RIGID, ContactBuffer, FRICTION_CONTACTS, FrictionContact,
    PhysicsComponent, buffer_definition, physics_component,
};

/// `207ab0 (eax: index, ecx: record, edx: buffer)`: contact `i`'s normal
/// (the default `[4687b0]`, else the record's), material word
/// (`[54e898]`, else the record's), depth (0, else the row's radius less the
/// record's depth, at least `FLOOR` and at most the radius), and, from a
/// record whose first byte is set, `RECORDED` = -1, the moving ground flag
/// and the ground velocity.
pub fn setup<H: GuestMem + ?Sized>(h: &mut H, s: &mut Sse, i: u32, buffer: u32, record: u32) {
    let c = i.wrapping_mul(FrictionContact::SIZE).wrapping_add(buffer).wrapping_add(FRICTION_CONTACTS);
    let vehicle = buffer_definition(h, buffer);
    let row = i.wrapping_mul(VehiFrictionPoints::SIZE).wrapping_add(h.field(vehicle, Vehi::FRICTION_POINTS));
    let normal = h.read_u32(NORMAL);
    copy3(h, FrictionContact::NORMAL.at(c), normal);
    let material = h.read_u16(NO_MATERIAL);
    h.set_field(c, FrictionContact::MATERIAL, material);
    h.set_field(c, FrictionContact::DEPTH, 0.0);
    if h.field(record, ContactRecord::VALID) == 0 {
        return;
    }
    let material = h.field(record, ContactRecord::MATERIAL);
    let floor = h.f32_at(FLOOR);
    h.set_field(c, FrictionContact::MATERIAL, material);
    copy3(h, FrictionContact::NORMAL.at(c), ContactRecord::NORMAL.at(record));
    let reach = h.field(row, VehiFrictionPoints::RADIUS);
    let depth = s.sub(reach, h.field(record, ContactRecord::DEPTH));
    let depth = if s.above(floor, depth) {
        floor
    } else {
        let again = s.sub(h.field(row, VehiFrictionPoints::RADIUS), h.field(record, ContactRecord::DEPTH));
        if s.above(again, h.field(row, VehiFrictionPoints::RADIUS)) {
            h.field(row, VehiFrictionPoints::RADIUS)
        } else {
            depth
        }
    };
    h.set_field(c, FrictionContact::DEPTH, depth);
    h.set_field(c, FrictionContact::RECORDED, u32::MAX);
    let ground = h.field(record, ContactRecord::MOVING);
    h.set_field(c, FrictionContact::MOVING_GROUND, ground);
    copy3(h, FrictionContact::GROUND_VELOCITY.at(c), ContactRecord::GROUND_VELOCITY.at(record));
}

/// `2079f0 (eax: buffer; stack: index, 0)`: the contact's holds released.
async fn release<H: Callout>(h: &mut H, buffer: u32, i: u32) {
    h.call("contact forces hold release 2079f0", GuestCall::new(HOLD_RELEASE).eax(buffer).args([i, 0])).await;
}

/// `2067c4` to `207658`: every friction contact, `INDEX` the index.
pub async fn run<H: Callout>(h: &mut H, fr: &Frame) {
    let a = fr.a;
    loop {
        let i = h.field(a, Locals::INDEX);
        let buffer = h.field(a, Locals::BUFFER);
        let c = i.wrapping_mul(FrictionContact::SIZE).wrapping_add(buffer).wrapping_add(FRICTION_CONTACTS);
        if h.field(c, FrictionContact::RELEASED) != 0 {
            release(h, buffer, i).await;
        } else {
            contact(h, fr, i, c).await;
        }
        let i = h.field(a, Locals::INDEX).wrapping_add(1);
        let count = h.field(vehicle_of(h.field(a, Locals::PHYSICS_SET)), Vehi::FRICTION_POINTS_COUNT);
        h.set_field(a, Locals::INDEX, i);
        if i as i32 >= count {
            return;
        }
    }
}

/// `2067f8` to `207640`: contact `i` at `c`.
#[allow(clippy::too_many_lines)]
async fn contact<H: Callout>(h: &mut H, fr: &Frame, i: u32, c: u32) {
    let a = fr.a;
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let buffer = h.field(a, Locals::BUFFER);

    // The velocity at the contact, the friction row, and the force's start:
    // the zero vector.
    let set = h.field(a, Locals::PHYSICS_SET);
    let rows = h.field(vehicle_of(set), Vehi::FRICTION_POINTS);
    let rx = s.sub(
        h.element(c, FrictionContact::POSITION, 0),
        f32::from_bits(h.element(buffer, ContactBuffer::CENTRE, 0)),
    );
    let mut row = i.wrapping_mul(VehiFrictionPoints::SIZE).wrapping_add(rows);
    let processed = h.field(a, Locals::PROCESSED);
    let flags = h.field(row, VehiFrictionPoints::FLAGS);
    let wx = h.element(a, Locals::ANGULAR, 0);
    let wy = h.element(a, Locals::ANGULAR, 1);
    let wz = h.element(a, Locals::ANGULAR, 2);
    h.set_field(a, Locals::TREAD, ((flags >> 1) & 1) as u8);
    let zv = h.read_u32(ZERO);
    let z0 = h.read_u32(zv);
    h.set_element(a, Locals::FRICTION, 0, f32::from_bits(z0));
    let z1 = h.read_u32(zv.wrapping_add(4));
    let z2 = h.read_u32(zv.wrapping_add(8));
    h.set_element(c, FrictionContact::OFFSET, 0, rx);
    let v = s.sub(
        h.element(c, FrictionContact::POSITION, 1),
        f32::from_bits(h.element(buffer, ContactBuffer::CENTRE, 1)),
    );
    h.set_element(c, FrictionContact::OFFSET, 1, v);
    let v = s.sub(
        h.element(c, FrictionContact::POSITION, 2),
        f32::from_bits(h.element(buffer, ContactBuffer::CENTRE, 2)),
    );
    h.set_element(c, FrictionContact::OFFSET, 2, v);
    let offset = |h: &H, k: u32| h.element(c, FrictionContact::OFFSET, k);
    let rz = offset(h, 2);
    h.set_element(a, Locals::FRICTION, 1, f32::from_bits(z1));
    let wy_rx = s.mul(wy, offset(h, 0));
    let wy_rz = s.mul(wy, offset(h, 2));
    let wx_ry = s.mul(wx, offset(h, 1));
    let cz = s.sub(wx_ry, wy_rx);
    let wz_rx = s.mul(wz, offset(h, 0));
    let wz_ry = s.mul(wz, offset(h, 1));
    h.set_element(c, FrictionContact::VELOCITY, 2, cz);
    let lx = h.element(a, Locals::LINEAR, 0);
    h.set_field(a, Locals::PROCESSED, processed.wrapping_add(1));
    let rz_wx = s.mul(rz, wx);
    let cy = s.sub(wz_rx, rz_wx);
    h.set_element(c, FrictionContact::VELOCITY, 1, cy);
    let cx = s.sub(wy_rz, wz_ry);
    h.set_element(c, FrictionContact::VELOCITY, 0, cx);
    let v = s.add(lx, cx);
    h.set_element(c, FrictionContact::VELOCITY, 0, v);
    let v = s.add(h.element(c, FrictionContact::VELOCITY, 1), h.element(a, Locals::LINEAR, 1));
    h.set_element(c, FrictionContact::VELOCITY, 1, v);
    let v = s.add(h.element(c, FrictionContact::VELOCITY, 2), h.element(a, Locals::LINEAR, 2));
    h.set_element(a, Locals::FRICTION, 2, f32::from_bits(z2));
    let record = Locals::RECORDS.at(a).wrapping_add(i.wrapping_mul(ContactRecord::SIZE));
    h.set_field(a, Locals::ROW, row);
    h.set_field(a, Locals::RECORD, record);
    h.set_element(c, FrictionContact::VELOCITY, 2, v);
    setup(h, &mut s, i, buffer, record);

    // A contact on moving ground takes the velocity relative to it.
    if h.field(c, FrictionContact::MOVING_GROUND) != 0 {
        for k in 0..3 {
            let v = s.sub(
                h.element(c, FrictionContact::VELOCITY, k),
                h.element(c, FrictionContact::GROUND_VELOCITY, k),
            );
            h.set_element(c, FrictionContact::VELOCITY, k, v);
        }
        h.set_field(a, Locals::MOVING_GROUND, 1);
    }

    if !s.above(h.field(c, FrictionContact::DEPTH), h.f32_at(SMALL)) {
        // Not deep enough: its holds released.
        release(h, buffer, h.field(a, Locals::INDEX)).await;
    } else {
        // The spring along the normal.
        let normal = |h: &H, k: u32| h.element(c, FrictionContact::NORMAL, k);
        let x1 = s.mul(h.element(c, FrictionContact::VELOCITY, 2), normal(h, 2));
        let x0 = s.mul(h.element(c, FrictionContact::VELOCITY, 1), normal(h, 1));
        let dv = h.read_u32(NORMAL);
        let (d0, d1, d2) = (h.read_u32(dv), h.read_u32(dv.wrapping_add(4)), h.read_u32(dv.wrapping_add(8)));
        let x1 = s.add(x1, x0);
        let x0 = s.mul(h.element(c, FrictionContact::VELOCITY, 0), normal(h, 0));
        let along = s.add(x1, x0);
        h.set_element(a, Locals::DIRECTION, 0, f32::from_bits(d0));
        let g = h.f32_at(h.read_u32(GRAVITY));
        let vehicle = vehicle_of(h.field(a, Locals::PHYSICS_SET));
        let x0 = s.div(g, h.field(vehicle, Vehi::GROUND_DEPTH));
        let damping = h.field(vehicle, Vehi::GROUND_DAMP_FACTOR);
        let x0 = s.mul(x0, h.field(c, FrictionContact::DEPTH));
        let x2 = s.mul(damping, along);
        h.set_field(a, Locals::ALONG, along);
        h.set_element(a, Locals::DIRECTION, 1, f32::from_bits(d1));
        let x0 = s.sub(x0, x2);
        let spring = s.mul(x0, h.field(buffer, ContactBuffer::MASS));
        h.set_field(c, FrictionContact::SPRING, spring);
        let v = s.mul(spring, normal(h, 0));
        h.set_element(c, FrictionContact::NORMAL_FORCE, 0, v);
        h.set_element(a, Locals::DIRECTION, 2, f32::from_bits(d2));
        let record = h.field(a, Locals::RECORD);
        let other = h.field(record, ContactRecord::OTHER);
        let v = s.mul(normal(h, 1), spring);
        h.set_element(c, FrictionContact::NORMAL_FORCE, 1, v);
        let v = s.mul(normal(h, 2), spring);
        h.set_element(c, FrictionContact::NORMAL_FORCE, 2, v);
        if other != u32::MAX && s.above(h.field(c, FrictionContact::SPRING), h.f32_at(ZERO_SCALAR)) {
            push(h, &mut s, fr, c, record, other).await;
            row = h.field(a, Locals::ROW);
        }
        tangent(h, &mut s, &mut f, fr, c, row).await;
    }

    // The contact's force and torque, into the vectors.
    let fx = h.element(a, Locals::FRICTION, 0);
    for k in 0..3 {
        let v = s.add(h.element(c, FrictionContact::FORCE, k), h.element(c, FrictionContact::NORMAL_FORCE, k));
        h.set_element(c, FrictionContact::FORCE, k, v);
    }
    let fy = h.element(a, Locals::FRICTION, 1);
    let fz = h.element(a, Locals::FRICTION, 2);
    let force = h.field(a, Locals::FORCE_OUT);
    let force_at = |h: &H, k: u32| h.element(c, FrictionContact::FORCE, k);
    let v = s.add(fx, force_at(h, 0));
    h.set_element(c, FrictionContact::FORCE, 0, v);
    let v = s.add(force_at(h, 1), fy);
    h.set_element(c, FrictionContact::FORCE, 1, v);
    let v = s.add(force_at(h, 2), fz);
    h.set_element(c, FrictionContact::FORCE, 2, v);
    let x0 = s.mul(force_at(h, 1), offset(h, 0));
    let x2 = s.mul(offset(h, 1), force_at(h, 0));
    let x5 = s.mul(force_at(h, 2), offset(h, 0));
    let x6 = s.mul(offset(h, 2), force_at(h, 1));
    let x0 = s.sub(x0, x2);
    let x2 = s.mul(offset(h, 2), force_at(h, 0));
    let x2 = s.sub(x2, x5);
    let x5 = s.mul(offset(h, 1), force_at(h, 2));
    h.set_element(c, FrictionContact::TORQUE, 1, x2);
    h.set_element(c, FrictionContact::TORQUE, 2, x0);
    let x5 = s.sub(x5, x6);
    h.set_element(c, FrictionContact::TORQUE, 0, x5);
    accumulate(h, &mut s, force, FrictionContact::FORCE.at(c), [false, false, false]);
    let torque = h.field(a, Locals::TORQUE_OUT);
    accumulate(h, &mut s, torque, FrictionContact::TORQUE.at(c), [false, false, false]);

    // A tread's friction along its direction slides the buffer's
    // `SLIDE` by the force's length along it.
    if h.field(a, Locals::TREAD) == 0 || h.field(c, FrictionContact::PRESSED) == 0 {
        return;
    }
    let forward = |h: &H, k: u32| h.element(c, FrictionContact::FORWARD, k);
    let x2 = s.mul(forward(h, 2), fz);
    let x0 = s.mul(fx, forward(h, 0));
    let x0 = s.add(x0, x2);
    let x2 = s.mul(forward(h, 1), fy);
    let along = s.add(x0, x2);
    let v = s.mul(along, forward(h, 0));
    h.set_element(a, Locals::ALONG_DIRECTION, 0, v);
    let w = h.element(a, Locals::ALONG_DIRECTION, 0).to_bits();
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    let z = s.mul(along, forward(h, 2));
    let y = s.mul(along, forward(h, 1));
    h.set_element(a, Locals::ALONG_DIRECTION, 2, z);
    let w = h.element(a, Locals::ALONG_DIRECTION, 2).to_bits();
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    h.set_element(a, Locals::ALONG_DIRECTION, 1, y);
    let dz = forward(h, 2);
    let dy = forward(h, 1);
    f.faddp();
    let x1 = s.mul(fx, forward(h, 0));
    let w = h.element(a, Locals::ALONG_DIRECTION, 1).to_bits();
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    let x0 = s.mul(dz, fz);
    let x2 = s.mul(dy, fy);
    let x0 = s.add(x0, x2);
    f.faddp();
    let x0 = s.add(x0, x1);
    let ahead = s.above(x0, h.f32_at(ZERO_SCALAR));
    let buffer = h.field(a, Locals::BUFFER);
    let slide = h.field(buffer, ContactBuffer::SLIDE);
    f.sqrt();
    h.set_field(a, Locals::LENGTH, f32::from_bits(f.store(true)));
    let length = h.field(a, Locals::LENGTH);
    let v = if ahead { s.sub(slide, length) } else { s.add(slide, length) };
    h.set_field(buffer, ContactBuffer::SLIDE, v);
}

/// `206a4c` to `206bce`: the push on the other object's rigid body, the
/// component the record names, its body the record's index. None for a fixed
/// body or a motion type of 6; else `1d1010` with the spring over the body's
/// mass (`+2c`'s inverse, clamped to the step's `PUSH_HIGH`/`PUSH_LOW`
/// multiples), at most `max(PUSH_FLOOR, rate * along)`, along `-n` over the
/// step.
async fn push<H: Callout>(h: &mut H, s: &mut Sse, fr: &Frame, c: u32, record: u32, other: u32) {
    let a = fr.a;
    let normal = |h: &H, k: u32| h.element(c, FrictionContact::NORMAL, k);
    let component = physics_component(h, other);
    let index = h.field(record, ContactRecord::OTHER_INDEX);
    let holder = h.field(component, PhysicsComponent::BODIES);
    h.set_field(a, Locals::OTHER_INDEX, index);
    let offset = index.wrapping_mul(BODY_ENTRY_SIZE);
    h.set_field(a, Locals::OFFSET, offset);
    let body = h.read_u32(offset.wrapping_add(holder).wrapping_add(BODY_ENTRY_BODY));
    if h.read_u8(body.wrapping_add(BODY_FIXED)) != 0 {
        return;
    }
    let rigid = h.read_u32(body.wrapping_add(BODY_RIGID));
    let motion = h.read_u32(h.read_u32(rigid).wrapping_add(0x18));
    let r = h
        .call("contact forces motion type [vtable+18]", GuestCall::new(motion).eax(rigid).ecx(rigid))
        .await;
    if r.eax == 6 {
        return;
    }
    let clock = h.read_u32(CLOCK);
    let rate = h.read_u16(clock.wrapping_add(2)) as i16;
    let holder = h.field(component, PhysicsComponent::BODIES);
    let one = h.f32_at(ONE);
    let rate = f32::from(rate);
    let body = h.read_u32(h.field(a, Locals::OFFSET).wrapping_add(holder).wrapping_add(BODY_ENTRY_BODY));
    let rigid = h.read_u32(body.wrapping_add(BODY_RIGID));
    let mass = h.f32_at(rigid.wrapping_add(0x2c));
    let rate = s.mul(rate, h.field(a, Locals::ALONG));
    let inverse = if is_zero(s, mass) {
        one
    } else {
        let q = s.div(one, mass);
        if s.above(one, q) {
            one
        } else {
            let mass = h.f32_at(rigid.wrapping_add(0x2c));
            if is_zero(s, mass) { 0.0 } else { s.div(one, mass) }
        }
    };
    let buffer = h.field(a, Locals::BUFFER);
    let high = s.mul(h.field(buffer, ContactBuffer::MASS), h.f32_at(PUSH_HIGH));
    let above = s.above(high, inverse);
    let low = s.mul(h.field(buffer, ContactBuffer::MASS), h.f32_at(PUSH_LOW));
    let clamped = if above {
        high
    } else if s.above(inverse, low) {
        low
    } else {
        inverse
    };
    let x0 = s.add(normal(h, 2), one);
    let x0 = s.mul(x0, h.f32_at(HALF));
    let x0 = s.div(x0, clamped);
    let floor = h.f32_at(PUSH_FLOOR);
    let wide = s.above(floor, rate);
    let x0 = s.mul(x0, h.field(c, FrictionContact::SPRING));
    let x0 = s.mul(x0, x0);
    let cap = if wide { floor } else { rate };
    let x0 = if s.above(x0, cap) {
        if s.above(floor, rate) { floor } else { rate }
    } else {
        x0
    };
    let x1 = s.mul(h.f32_at(clock.wrapping_add(4)), x0);
    let index = h.field(a, Locals::OTHER_INDEX);
    let x1 = s.mul(x1, h.f32_at(MINUS_ONE));
    for k in 0..3 {
        let v = s.mul(normal(h, k), x1);
        h.set_element(a, Locals::PUSH, k, v);
    }
    h.call(
        "contact forces push 1d1010",
        GuestCall::new(PUSH).ecx(index).edx(Locals::PUSH.at(a)).esi(component),
    )
    .await;
}

/// `206bd2` to `207420`: the friction along the tangent, `row` the
/// friction row (`esi`).
#[allow(clippy::too_many_lines)]
async fn tangent<H: Callout>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, c: u32, row: u32) {
    let a = fr.a;
    let normal = |h: &H, k: u32| h.element(c, FrictionContact::NORMAL, k);
    let forward = |h: &H, k: u32| h.element(c, FrictionContact::FORWARD, k);
    let zero = 0.0f32;

    // The contact's direction less its normal part: the tangent `t`
    // (normalised in `x6`, `x7` and `TANGENT`'s z).
    let x0 = s.mul(forward(h, 2), normal(h, 2));
    let x1 = s.mul(forward(h, 1), normal(h, 1));
    let x6 = forward(h, 0);
    let x3 = normal(h, 2);
    let x2 = normal(h, 1);
    let x7 = forward(h, 1);
    let x0 = s.add(x0, x1);
    let x1 = s.mul(normal(h, 0), forward(h, 0));
    let d = s.add(x0, x1);
    let x1 = s.mul(d, normal(h, 0));
    let x6 = s.sub(x6, x1);
    let x1 = forward(h, 2);
    let x3 = s.mul(x3, d);
    let tz = s.sub(x1, x3);
    h.set_element(a, Locals::TANGENT, 2, tz);
    let w = h.element(a, Locals::TANGENT, 2).to_bits();
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    let x2 = s.mul(x2, d);
    let x7 = s.sub(x7, x2);
    h.set_element(a, Locals::TANGENT, 1, x7);
    let w = h.element(a, Locals::TANGENT, 1).to_bits();
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    h.set_element(a, Locals::TANGENT, 0, x6);
    let set = h.field(a, Locals::PHYSICS_SET);
    f.faddp();
    let w = h.element(a, Locals::TANGENT, 0).to_bits();
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    f.faddp();
    f.sqrt();
    let (x6, x7, length) = if small(h, f, Locals::LENGTH.at(a)) {
        (x6, x7, zero)
    } else {
        let length = h.field(a, Locals::LENGTH);
        let k = s.div(h.f32_at(ONE), length);
        let x6 = s.mul(k, x6);
        let x7 = s.mul(k, x7);
        let z = s.mul(k, tz);
        h.set_element(a, Locals::TANGENT, 1, x7);
        h.set_element(a, Locals::TANGENT, 2, z);
        (x6, x7, length)
    };
    // No tangent: no friction (`FRICTION` keeps the zero vector,
    // `DIRECTION` the default normal).
    if s.ucmp(length, h.f32_at(ZERO_SCALAR)) != Some(std::cmp::Ordering::Equal) {
        slide(h, s, f, fr, c, row, set, x6, x7);
    }
    h.set_field(c, FrictionContact::PRESSED, 1);

    // The hold records: for a contact deep enough under the row's reach
    // and past the set's slope.
    if !s.above(h.field(row, VehiFrictionPoints::RADIUS), h.f32_at(SMALL)) {
        return;
    }
    let vehicle = vehicle_of(h.field(a, Locals::PHYSICS_SET));
    if !s.above(normal(h, 2), h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_1)) {
        return;
    }
    feed(h, s, f, fr, c, row).await;
}

/// `206ccb` to `207154`: the friction along the tangent (`x6`, `x7` and
/// `TANGENT`'s z), into `FRICTION` and its direction into `DIRECTION`; `set`
/// is `ecx`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn slide<H: GuestMem + ?Sized>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, c: u32, row: u32, set: u32, x6: f32, x7: f32) {
    let a = fr.a;
    let vehicle = vehicle_of(set);
    let normal = |h: &H, k: u32| h.element(c, FrictionContact::NORMAL, k);
    let zero = 0.0f32;

    // The velocity's tangential part `vt` (`TANGENTIAL`), the velocity at
    // `AGAINST` the friction works against.
    let x0 = s.mul(h.element(c, FrictionContact::VELOCITY, 2), normal(h, 2));
    let x1 = s.mul(h.element(c, FrictionContact::VELOCITY, 1), normal(h, 1));
    let x3 = h.element(c, FrictionContact::VELOCITY, 0);
    let x4 = h.element(c, FrictionContact::VELOCITY, 1);
    let x5 = h.element(c, FrictionContact::VELOCITY, 2);
    copy3(h, Locals::TANGENTIAL.at(a), FrictionContact::VELOCITY.at(c));
    let n0 = normal(h, 0);
    let x0 = s.add(x0, x1);
    let x1 = s.mul(normal(h, 0), h.element(c, FrictionContact::VELOCITY, 0));
    h.set_element(a, Locals::NORMAL_COPY, 0, n0);
    let (n1, n2) = (normal(h, 1), normal(h, 2));
    let vn = s.add(x0, x1);
    let x1 = h.element(a, Locals::NORMAL_COPY, 0);
    h.set_element(a, Locals::NORMAL_COPY, 2, n2);
    let tread = h.field(a, Locals::TREAD);
    let x1 = s.mul(x1, vn);
    let x0 = s.mul(vn, h.element(a, Locals::NORMAL_COPY, 2));
    h.set_element(a, Locals::NORMAL_COPY, 1, n1);
    let x2 = s.mul(vn, h.element(a, Locals::NORMAL_COPY, 1));
    let x3 = s.sub(x3, x1);
    let x4 = s.sub(x4, x2);
    let x5 = s.sub(x5, x0);
    h.set_element(a, Locals::TANGENTIAL, 0, x3);
    h.set_element(a, Locals::TANGENTIAL, 1, x4);
    h.set_element(a, Locals::TANGENTIAL, 2, x5);
    let one = if tread != 0 {
        // A tread rolls: the velocity less its roll speed `SPIN` along t.
        let k = s.sub(zero, h.field(c, FrictionContact::SPIN));
        let z = s.mul(k, h.element(a, Locals::TANGENT, 2));
        let v = s.mul(k, x6);
        let v = s.add(v, x3);
        h.set_element(a, Locals::AGAINST, 0, v);
        let one = h.f32_at(ONE);
        let y = s.mul(k, x7);
        let y = s.add(y, x4);
        let z = s.add(z, x5);
        h.set_element(a, Locals::AGAINST, 1, y);
        h.set_element(a, Locals::AGAINST, 2, z);
        one
    } else {
        // Else the part along t is the roll speed (`SPIN`, signed by its
        // direction) and the rest slides.
        let x0 = s.mul(x5, h.element(a, Locals::TANGENT, 2));
        let x1 = s.mul(x4, x7);
        let x0 = s.add(x0, x1);
        let x1 = s.mul(x3, x6);
        let st = s.add(x0, x1);
        let ty = s.mul(st, x7);
        let tz = h.element(a, Locals::TANGENT, 2);
        let tx = s.mul(x6, st);
        let tz2 = s.mul(st, tz);
        let x5 = s.sub(x5, tz2);
        h.set_element(a, Locals::ALONG_TANGENT, 2, tz2);
        let x3 = s.sub(x3, tx);
        let x4 = s.sub(x4, ty);
        h.set_element(a, Locals::ALONG_TANGENT, 0, tx);
        h.set_element(a, Locals::ALONG_TANGENT, 1, ty);
        let y = s.mul(ty, h.element(a, Locals::TANGENT, 1));
        let z = s.mul(tz2, tz);
        let x = s.mul(tx, x6);
        let dot = s.add(z, y);
        let dot = s.add(dot, x);
        let ahead = s.above(dot, h.f32_at(ZERO_SCALAR));
        let one = h.f32_at(ONE);
        h.set_element(a, Locals::AGAINST, 0, x3);
        h.set_element(a, Locals::AGAINST, 1, x4);
        h.set_element(a, Locals::AGAINST, 2, x5);
        if ahead {
            h.set_field(a, Locals::SIGN, one);
        } else {
            let v = h.f32_at(MINUS_ONE);
            h.set_field(a, Locals::SIGN, v);
        }
        length3(
            h,
            f,
            [
                Locals::ALONG_TANGENT.at(a).wrapping_add(8),
                Locals::ALONG_TANGENT.at(a).wrapping_add(4),
                Locals::ALONG_TANGENT.at(a),
            ],
        );
        f.op_mem(arith_op::MUL, h.field(a, Locals::SIGN).to_bits());
        h.set_field(c, FrictionContact::SPIN, f32::from_bits(f.store(true)));
        one
    };

    // The slide speed (`SLIDE_SPEED`) and the row's limits.
    let braking = h.field(c, FrictionContact::BRAKING);
    length3(
        h,
        f,
        [
            Locals::AGAINST.at(a).wrapping_add(8),
            Locals::AGAINST.at(a).wrapping_add(4),
            Locals::AGAINST.at(a),
        ],
    );
    let v = f.store(false);
    h.set_field(a, Locals::SLIDE_SPEED, f32::from_bits(v));
    h.set_field(c, FrictionContact::SLIDE_SPEED, f32::from_bits(f.store(true)));
    let held = braking != 0 || h.field(c, FrictionContact::COASTING) != 0;
    let grip = if braking != 0 {
        h.field(row, VehiFrictionPoints::BRAKING_SLIDE_FRICTION)
    } else {
        h.field(vehicle, Vehi::GROUND_MOVING_FRICTION)
    };
    h.set_field(a, Locals::GRIP, grip);
    let limit = if braking != 0 {
        h.field(row, VehiFrictionPoints::BRAKING_SLIP_VELOCITY)
    } else {
        h.field(row, VehiFrictionPoints::SLIP_VELOCITY_DIFFERENCE)
    };
    let rest = if braking != 0 {
        h.field(row, VehiFrictionPoints::HANDBRAKE_FRICTION)
    } else {
        h.field(vehicle, Vehi::GROUND_FRICTION)
    };
    h.set_field(a, Locals::REST_GRIP, rest);
    let (speed, from) = if held {
        length3(
            h,
            f,
            [
                Locals::TANGENTIAL.at(a).wrapping_add(8),
                Locals::TANGENTIAL.at(a).wrapping_add(4),
                Locals::TANGENTIAL.at(a),
            ],
        );
        h.set_field(a, Locals::SLIDE_SPEED, f32::from_bits(f.store(true)));
        (h.field(a, Locals::SLIDE_SPEED), Locals::TANGENTIAL.at(a))
    } else {
        (h.field(a, Locals::SLIDE_SPEED), Locals::AGAINST.at(a))
    };

    // The contact's share by its normal's z against the set's slopes.
    let top = h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_0);
    let span = s.sub(
        h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_0),
        h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_1),
    );
    let top = s.sub(top, normal(h, 2));
    let share = s.div(top, span);
    let share = if s.above(zero, share) {
        zero
    } else {
        // Retail computes the share again for each test.
        let x2 = s.sub(h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_0), normal(h, 2));
        let x4 = s.sub(
            h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_0),
            h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_1),
        );
        let x2 = s.div(x2, x4);
        if s.above(x2, one) {
            one
        } else {
            let x2 = s.sub(h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_0), normal(h, 2));
            let x4 = s.sub(
                h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_0),
                h.field(vehicle, Vehi::GROUND_MAXIMUM_SLOPE_1),
            );
            s.div(x2, x4)
        }
    };
    let weight = s.sub(one, share);
    h.set_field(a, Locals::WEIGHT, weight);

    if s.above(speed, limit) {
        // Sliding: `-(row mass fraction) sqrt(2 grip) weight spring` along
        // the velocity's direction.
        let w = h.field(a, Locals::GRIP).to_bits();
        f.ld(w);
        f.op_mem(arith_op::MUL, h.read_u32(TWO));
        let (v0, v1, v2) = (h.read_u32(from), h.read_u32(from.wrapping_add(4)), h.read_u32(from.wrapping_add(8)));
        h.set_element(a, Locals::SLIDING, 2, f32::from_bits(v2));
        f.sqrt();
        h.set_element(a, Locals::SLIDING, 1, f32::from_bits(v1));
        h.set_element(a, Locals::SLIDING, 0, f32::from_bits(v0));
        h.set_field(a, Locals::SLIDE_SPEED, f32::from_bits(f.store(true)));
        length3(
            h,
            f,
            [
                Locals::SLIDING.at(a).wrapping_add(8),
                Locals::SLIDING.at(a).wrapping_add(4),
                Locals::SLIDING.at(a),
            ],
        );
        let (x3, x2, x5) = if small(h, f, Locals::LENGTH.at(a)) {
            (
                h.element(a, Locals::SLIDING, 0),
                h.element(a, Locals::SLIDING, 1),
                h.element(a, Locals::SLIDING, 2),
            )
        } else {
            let k = s.div(one, h.field(a, Locals::LENGTH));
            let x3 = s.mul(k, h.element(a, Locals::SLIDING, 0));
            let x5 = s.mul(k, h.element(a, Locals::SLIDING, 2));
            let x2 = s.mul(k, h.element(a, Locals::SLIDING, 1));
            (x3, x2, x5)
        };
        let x1 = s.mul(h.field(row, VehiFrictionPoints::FRACTION_OF_TOTAL_MASS), h.field(a, Locals::SLIDE_SPEED));
        let x1 = s.mul(x1, weight);
        let x1 = s.mul(x1, h.field(c, FrictionContact::SPRING));
        let x0 = s.sub(zero, x1);
        let fx = s.mul(x0, x3);
        let fy = s.mul(x0, x2);
        let fz = s.mul(x0, x5);
        h.set_element(a, Locals::FRICTION, 0, fx);
        h.set_element(a, Locals::FRICTION, 1, fy);
        h.set_element(a, Locals::FRICTION, 2, fz);
        h.set_field(c, FrictionContact::SLIDING, 1);
    } else {
        // Static: the same with the rest grip `REST_GRIP` over the step, and
        // one more static contact counted.
        let clock = h.read_u32(CLOCK);
        f.ld(h.field(a, Locals::REST_GRIP).to_bits());
        f.op_mem(arith_op::MUL, h.read_u32(TWO));
        f.sqrt();
        f.op_mem(arith_op::MUL, h.field(row, VehiFrictionPoints::FRACTION_OF_TOTAL_MASS).to_bits());
        f.op_mem(arith_op::MUL, h.read_u32(clock.wrapping_add(4)));
        f.op_mem(arith_op::MUL, h.field(a, Locals::WEIGHT).to_bits());
        f.op_mem(arith_op::MUL, h.field(c, FrictionContact::SPRING).to_bits());
        f.chs();
        f.ld_st(0);
        f.op_mem(arith_op::MUL, h.read_u32(from));
        h.set_element(a, Locals::FRICTION, 0, f32::from_bits(f.store(true)));
        f.ld_st(0);
        f.op_mem(arith_op::MUL, h.read_u32(from.wrapping_add(4)));
        h.set_element(a, Locals::FRICTION, 1, f32::from_bits(f.store(true)));
        f.op_mem(arith_op::MUL, h.read_u32(from.wrapping_add(8)));
        let statics = h.field(a, Locals::STATIC_COUNT).wrapping_add(1);
        h.set_field(a, Locals::STATIC_COUNT, statics);
        h.set_element(a, Locals::FRICTION, 2, f32::from_bits(f.store(true)));
    }
    copy3(h, Locals::DIRECTION.at(a), Locals::AGAINST.at(a));
}

/// The hold feed's braking flag: 1 when the contact's `BRAKING` (`braking`,
/// already read) or `COASTING` byte is set, else `eax` with `al` cleared
/// (retail loads the bytes into `al` and clears it).
fn braking_flag<H: GuestMem + ?Sized>(h: &H, c: u32, braking: u8, eax: u32) -> u32 {
    if braking != 0 || h.field(c, FrictionContact::COASTING) != 0 { 1 } else { eax & 0xffff_ff00 }
}

/// `20718b` to `20740f`: the hold record (`HOLD_RECORD`) fed to `2078f0`
/// twice, its handle kept once in the frame's list.
#[allow(clippy::too_many_lines)]
async fn feed<H: Callout>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, c: u32, row: u32) {
    let a = fr.a;
    let normal = |h: &H, k: u32| h.element(c, FrictionContact::NORMAL, k);
    let record = Locals::HOLD_RECORD.at(a);
    let zero = 0.0f32;

    // The slip past the row's limit, at least 0, and the velocity's
    // direction `DIRECTION` (the default normal when it has none).
    let slip = s.sub(
        h.field(c, FrictionContact::SLIDE_SPEED),
        h.field(row, VehiFrictionPoints::SLIP_VELOCITY_DIFFERENCE),
    );
    let negative = s.above(zero, slip);
    h.set_field(a, Locals::SLIP, zero);
    if !negative {
        h.set_field(a, Locals::SLIP, slip);
    }
    let direction = Locals::DIRECTION.at(a);
    length3(h, f, [direction, direction.wrapping_add(8), direction.wrapping_add(4)]);
    let reset = if small(h, f, Locals::LENGTH.at(a)) {
        true
    } else {
        let length = h.field(a, Locals::LENGTH);
        let k = s.div(h.f32_at(ONE), length);
        let x = s.mul(k, h.element(a, Locals::DIRECTION, 0));
        let differs = s.differs(length, zero);
        h.set_element(a, Locals::DIRECTION, 0, x);
        let y = s.mul(k, h.element(a, Locals::DIRECTION, 1));
        let z = s.mul(k, h.element(a, Locals::DIRECTION, 2));
        h.set_element(a, Locals::DIRECTION, 1, y);
        h.set_element(a, Locals::DIRECTION, 2, z);
        !differs
    };
    if reset {
        let dv = h.read_u32(NORMAL);
        copy3(h, direction, dv);
    }

    // The record: the contact's point pushed back to the surface, its
    // normal, material, component, row word and index.
    let x1 = s.sub(h.field(row, VehiFrictionPoints::RADIUS), h.field(c, FrictionContact::DEPTH));
    let x1 = s.sub(x1, h.f32_at(SMALL));
    let material = h.field(c, FrictionContact::MATERIAL);
    let body = h.field(a, Locals::BODY);
    let component = h.field(body, crate::object_core::ObjectCore::PHYSICS);
    let word = h.field(row, VehiFrictionPoints::COLLISION_MATERIAL_INDEX) as u16;
    let back = s.sub(zero, x1);
    let v = s.mul(back, normal(h, 0));
    let v = s.add(v, h.element(c, FrictionContact::POSITION, 0));
    h.set_element(a, Locals::SURFACE, 0, v);
    let v = s.mul(normal(h, 1), back);
    let v = s.add(v, h.element(c, FrictionContact::POSITION, 1));
    h.set_element(a, Locals::SURFACE, 1, v);
    let nz = normal(h, 2);
    h.set_field(record, HoldRecord::MATERIAL, material);
    let w = h.element(a, Locals::SURFACE, 0);
    h.set_element(record, HoldRecord::POINT, 0, w);
    let v = s.mul(nz, back);
    let v = s.add(v, h.element(c, FrictionContact::POSITION, 2));
    h.set_element(a, Locals::SURFACE, 2, v);
    let w = h.element(a, Locals::SURFACE, 2);
    h.set_element(record, HoldRecord::POINT, 2, w);
    let n1 = normal(h, 1);
    h.set_field(record, HoldRecord::COMPONENT, component);
    let w = h.element(a, Locals::SURFACE, 1);
    h.set_element(record, HoldRecord::NORMAL, 1, n1);
    let i = h.field(a, Locals::INDEX);
    h.set_element(record, HoldRecord::POINT, 1, w);
    let n0 = normal(h, 0);
    h.set_field(record, HoldRecord::INDEX, i);
    let braking = h.field(c, FrictionContact::BRAKING);
    h.set_element(record, HoldRecord::NORMAL, 0, n0);
    let n2 = normal(h, 2);
    h.set_field(record, HoldRecord::FLAG, 0);
    h.set_field(record, HoldRecord::CLEARED, 0);
    h.set_field(record, HoldRecord::WORD, word);
    h.set_field(record, HoldRecord::FIRST, u32::MAX);
    h.set_field(record, HoldRecord::SECOND, u32::MAX);
    h.set_element(record, HoldRecord::NORMAL, 2, n2);
    h.set_field(record, HoldRecord::AGAIN, 0);
    h.set_field(record, HoldRecord::NONE_A, 0xffff);
    h.set_field(record, HoldRecord::NONE_B, 0xffff);
    let first = braking_flag(h, c, braking, i);
    let slip = h.field(a, Locals::SLIP).to_bits();
    let buffer = h.field(a, Locals::BUFFER);
    let r = h
        .call(
            "contact forces hold feed 2078f0",
            GuestCall::new(HOLD_FEED).args([buffer, record, direction, slip, first]),
        )
        .await;
    let braking = h.field(c, FrictionContact::BRAKING);
    h.set_field(record, HoldRecord::AGAIN, 1);
    let second = braking_flag(h, c, braking, r.eax);
    let r = h
        .call(
            "contact forces hold feed 2078f0",
            GuestCall::new(HOLD_FEED).args([buffer, record, direction, slip, second]),
        )
        .await;
    let handle = r.eax;
    if handle == u32::MAX {
        return;
    }
    let count = h.field(a, Locals::FED);
    if count as i32 > 0 {
        for k in 0..count {
            if h.element(a, Locals::HELD, k) == handle {
                return;
            }
        }
    }
    if count >= 0x20 {
        return;
    }
    h.set_element(a, Locals::HELD, count, handle);
    h.set_field(a, Locals::FED, count.wrapping_add(1));
}
