//! The friction contacts of the contact forces `206090` (`2067c4` to
//! `207658`; [`super`] has the frame and the callees), and the contact
//! setup `207ab0` it calls for each ([`setup`]).
//!
//! Contact `i` is the buffer's block `c = buffer + b10 + d8h * i` with the
//! set's friction row `+48 + 4ch * i` and the frame's record
//! `a + 1dc + 3ch * i` (`1821d0`'s). A contact whose `+b3` byte is set is
//! released (`2079f0`). Otherwise its velocity (`c + 4c`, less the ground's
//! `+74` when `+70` is set) and its setup give the normal `c + a0` and the
//! depth `c + 84`; a contact deeper than `K_SMALL` takes the spring
//! `c + 88` (gravity over the set's `+8` times the depth, less the set's
//! `+c` damping along the normal), pushes the other object's rigid body
//! (`1d1010`, unless the record names none, the body is fixed or its
//! motion type is 6), then friction along the tangent: static (the row's
//! `+1c`/`+20` under its `+18`/`+24` limit) or sliding (`c + 81`), and
//! feeds its hold record twice (`2078f0`, the second with `+154` set),
//! keeping each answered handle once in the frame's list (`a + 15c`, at
//! most 32). Every contact's force (`c + 58`) and torque (`c + 64`) add to
//! the vectors; a tread's (row `+4` bit 1) slides the buffer's `+70`.

use guest_layout::entry::GuestCall;
use x87::abi::arith_op;

use super::addr::*;
use super::{Frame, accumulate, copy3, is_zero, length3, small};
use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::projectile_hit::fpu::Fpu;
use crate::sse::Sse;

/// `207ab0 (eax: index, ecx: record, edx: buffer)`: contact `i`'s normal
/// (the default `[4687b0]`, else the record's `+18`), material word
/// (`[54e898]`, else the record's `+8`), depth `+84` (0, else the row's
/// `+c` less the record's `+4`, at least `K_FLOOR` and at most the row's
/// `+c`), and, from a record whose first byte is set, `+ac` = -1, the
/// ground flag `+70` and the ground velocity `+74`.
pub fn setup<H: GuestMem + ?Sized>(h: &mut H, s: &mut Sse, i: u32, buffer: u32, record: u32) {
    let c = i.wrapping_mul(0xd8).wrapping_add(buffer).wrapping_add(0xb10);
    let set = h.read_u32(buffer.wrapping_add(4));
    let row = i.wrapping_mul(0x4c).wrapping_add(h.read_u32(set.wrapping_add(0x48)));
    let normal = h.read_u32(NORMAL);
    copy3(h, c.wrapping_add(0xa0), normal);
    let material = h.read_u16(NO_MATERIAL);
    h.write_u16(c.wrapping_add(0xb0), material);
    h.put_f32(c.wrapping_add(0x84), 0.0);
    if h.read_u8(record) == 0 {
        return;
    }
    let material = h.read_u16(record.wrapping_add(8));
    let floor = h.f32_at(K_FLOOR);
    h.write_u16(c.wrapping_add(0xb0), material);
    copy3(h, c.wrapping_add(0xa0), record.wrapping_add(0x18));
    let reach = h.f32_at(row.wrapping_add(0xc));
    let depth = s.sub(reach, h.f32_at(record.wrapping_add(4)));
    let depth = if s.above(floor, depth) {
        floor
    } else {
        let again = s.sub(h.f32_at(row.wrapping_add(0xc)), h.f32_at(record.wrapping_add(4)));
        if s.above(again, h.f32_at(row.wrapping_add(0xc))) { h.f32_at(row.wrapping_add(0xc)) } else { depth }
    };
    h.put_f32(c.wrapping_add(0x84), depth);
    h.write_u32(c.wrapping_add(0xac), u32::MAX);
    let ground = h.read_u8(record.wrapping_add(0x2c));
    h.write_u8(c.wrapping_add(0x70), ground);
    copy3(h, c.wrapping_add(0x74), record.wrapping_add(0x30));
}

/// `2079f0 (eax: buffer; stack: index, 0)`: the contact's holds released.
async fn release<H: Callout>(h: &mut H, buffer: u32, i: u32) {
    h.call("contact forces hold release 2079f0", GuestCall::new(HOLD_RELEASE).eax(buffer).args([i, 0])).await;
}

/// `2067c4` to `207658`: every friction contact, `[a + 1c]` the index.
pub async fn run<H: Callout>(h: &mut H, fr: &Frame) {
    let l = |o: u32| fr.l(o);
    loop {
        let i = h.read_u32(l(0x1c));
        let buffer = h.read_u32(l(0x5a0));
        let c = i.wrapping_mul(0xd8).wrapping_add(buffer).wrapping_add(0xb10);
        if h.read_u8(c.wrapping_add(0xb3)) != 0 {
            release(h, buffer, i).await;
        } else {
            contact(h, fr, i, c).await;
        }
        let i = h.read_u32(l(0x1c)).wrapping_add(1);
        let count = h.read_u32(h.read_u32(l(0x20)).wrapping_add(0x44));
        h.write_u32(l(0x1c), i);
        if i as i32 >= count as i32 {
            return;
        }
    }
}

/// `2067f8` to `207640`: contact `i` at `c`.
#[allow(clippy::too_many_lines)]
async fn contact<H: Callout>(h: &mut H, fr: &Frame, i: u32, c: u32) {
    let l = |o: u32| fr.l(o);
    let at = move |o: u32| c.wrapping_add(o);
    let mut s = Sse::new();
    let mut f = Fpu::new();
    let buffer = h.read_u32(l(0x5a0));

    // The velocity at the contact (`c + 4c`), the friction row, and the
    // force's start: the zero vector at `a + 54`.
    let set = h.read_u32(l(0x20));
    let rows = h.read_u32(set.wrapping_add(0x48));
    let rx = s.sub(h.f32_at(at(0x34)), h.f32_at(buffer.wrapping_add(0x60)));
    let mut row = i.wrapping_mul(0x4c).wrapping_add(rows);
    let processed = h.read_u32(l(0x34));
    let flags = h.read_u32(row.wrapping_add(4));
    let wx = h.f32_at(l(0xc0));
    let wy = h.f32_at(l(0xc4));
    let wz = h.f32_at(l(0xc8));
    h.write_u8(l(0x13), ((flags >> 1) & 1) as u8);
    let zv = h.read_u32(ZERO);
    let z0 = h.read_u32(zv);
    h.write_u32(l(0x54), z0);
    let z1 = h.read_u32(zv.wrapping_add(4));
    let z2 = h.read_u32(zv.wrapping_add(8));
    h.put_f32(at(0x40), rx);
    let v = s.sub(h.f32_at(at(0x38)), h.f32_at(buffer.wrapping_add(0x64)));
    h.put_f32(at(0x44), v);
    let v = s.sub(h.f32_at(at(0x3c)), h.f32_at(buffer.wrapping_add(0x68)));
    h.put_f32(at(0x48), v);
    let rz = h.f32_at(at(0x48));
    h.write_u32(l(0x58), z1);
    let wy_rx = s.mul(wy, h.f32_at(at(0x40)));
    let wy_rz = s.mul(wy, h.f32_at(at(0x48)));
    let wx_ry = s.mul(wx, h.f32_at(at(0x44)));
    let cz = s.sub(wx_ry, wy_rx);
    let wz_rx = s.mul(wz, h.f32_at(at(0x40)));
    let wz_ry = s.mul(wz, h.f32_at(at(0x44)));
    h.put_f32(at(0x54), cz);
    let lx = h.f32_at(l(0xb4));
    h.write_u32(l(0x34), processed.wrapping_add(1));
    let rz_wx = s.mul(rz, wx);
    let cy = s.sub(wz_rx, rz_wx);
    h.put_f32(at(0x50), cy);
    let cx = s.sub(wy_rz, wz_ry);
    h.put_f32(at(0x4c), cx);
    let v = s.add(lx, cx);
    h.put_f32(at(0x4c), v);
    let v = s.add(h.f32_at(at(0x50)), h.f32_at(l(0xb8)));
    h.put_f32(at(0x50), v);
    let v = s.add(h.f32_at(at(0x54)), h.f32_at(l(0xbc)));
    h.write_u32(l(0x5c), z2);
    let record = l(0x1dc).wrapping_add(i.wrapping_mul(0x3c));
    h.write_u32(l(0x24), row);
    h.write_u32(l(0x14), record);
    h.put_f32(at(0x54), v);
    setup(h, &mut s, i, buffer, record);

    // A contact on moving ground takes the velocity relative to it.
    if h.read_u8(at(0x70)) != 0 {
        for o in [0u32, 4, 8] {
            let v = s.sub(h.f32_at(at(0x4c + o)), h.f32_at(at(0x74 + o)));
            h.put_f32(at(0x4c + o), v);
        }
        h.write_u8(l(0x1b), 1);
    }

    if !s.above(h.f32_at(at(0x84)), h.f32_at(K_SMALL)) {
        // Not deep enough: its holds released.
        release(h, buffer, h.read_u32(l(0x1c))).await;
    } else {
        // The spring along the normal `n = c + a0`.
        let n = at(0xa0);
        let x1 = s.mul(h.f32_at(at(0x54)), h.f32_at(at(0xa8)));
        let x0 = s.mul(h.f32_at(at(0x50)), h.f32_at(at(0xa4)));
        let dv = h.read_u32(NORMAL);
        let (d0, d1, d2) = (h.read_u32(dv), h.read_u32(dv.wrapping_add(4)), h.read_u32(dv.wrapping_add(8)));
        let x1 = s.add(x1, x0);
        let x0 = s.mul(h.f32_at(at(0x4c)), h.f32_at(at(0xa0)));
        let along = s.add(x1, x0);
        h.write_u32(l(0x44), d0);
        let g = h.f32_at(h.read_u32(GRAVITY));
        let set = h.read_u32(l(0x20));
        let x0 = s.div(g, h.f32_at(set.wrapping_add(8)));
        let damping = h.f32_at(set.wrapping_add(0xc));
        let x0 = s.mul(x0, h.f32_at(at(0x84)));
        let x2 = s.mul(damping, along);
        h.put_f32(l(0x94), along);
        h.write_u32(l(0x48), d1);
        let x0 = s.sub(x0, x2);
        let spring = s.mul(x0, h.f32_at(buffer.wrapping_add(0x6c)));
        h.put_f32(at(0x88), spring);
        let v = s.mul(spring, h.f32_at(n));
        h.put_f32(at(0x94), v);
        h.write_u32(l(0x4c), d2);
        let record = h.read_u32(l(0x14));
        let other = h.read_u32(record.wrapping_add(0x24));
        let v = s.mul(h.f32_at(n.wrapping_add(4)), spring);
        h.put_f32(at(0x98), v);
        let v = s.mul(h.f32_at(n.wrapping_add(8)), spring);
        h.put_f32(at(0x9c), v);
        if other != u32::MAX && s.above(h.f32_at(at(0x88)), h.f32_at(K_ZERO)) {
            push(h, &mut s, fr, c, record, other).await;
            row = h.read_u32(l(0x24));
        }
        tangent(h, &mut s, &mut f, fr, c, row).await;
    }

    // The contact's force and torque, into the vectors.
    let fx = h.f32_at(l(0x54));
    for o in [0x58u32, 0x5c, 0x60] {
        let v = s.add(h.f32_at(at(o)), h.f32_at(at(o + 0x3c)));
        h.put_f32(at(o), v);
    }
    let fy = h.f32_at(l(0x58));
    let fz = h.f32_at(l(0x5c));
    let force = h.read_u32(l(0x5a4));
    let v = s.add(fx, h.f32_at(at(0x58)));
    h.put_f32(at(0x58), v);
    let v = s.add(h.f32_at(at(0x5c)), fy);
    h.put_f32(at(0x5c), v);
    let v = s.add(h.f32_at(at(0x60)), fz);
    h.put_f32(at(0x60), v);
    let x0 = s.mul(h.f32_at(at(0x5c)), h.f32_at(at(0x40)));
    let x2 = s.mul(h.f32_at(at(0x44)), h.f32_at(at(0x58)));
    let x5 = s.mul(h.f32_at(at(0x60)), h.f32_at(at(0x40)));
    let x6 = s.mul(h.f32_at(at(0x48)), h.f32_at(at(0x5c)));
    let x0 = s.sub(x0, x2);
    let x2 = s.mul(h.f32_at(at(0x48)), h.f32_at(at(0x58)));
    let x2 = s.sub(x2, x5);
    let x5 = s.mul(h.f32_at(at(0x44)), h.f32_at(at(0x60)));
    h.put_f32(at(0x68), x2);
    h.put_f32(at(0x6c), x0);
    let x5 = s.sub(x5, x6);
    h.put_f32(at(0x64), x5);
    accumulate(h, &mut s, force, at(0x58), [false, false, false]);
    let torque = h.read_u32(l(0x5a8));
    accumulate(h, &mut s, torque, at(0x64), [false, false, false]);

    // A tread's friction along its direction (`c + 4`) slides the buffer's
    // `+70` by the force's length along it.
    if h.read_u8(l(0x13)) == 0 || h.read_u8(at(0x80)) == 0 {
        return;
    }
    let x2 = s.mul(h.f32_at(at(0xc)), fz);
    let x0 = s.mul(fx, h.f32_at(at(4)));
    let x0 = s.add(x0, x2);
    let x2 = s.mul(h.f32_at(at(8)), fy);
    let along = s.add(x0, x2);
    let v = s.mul(along, h.f32_at(at(4)));
    h.put_f32(l(0xa8), v);
    let w = h.read_u32(l(0xa8));
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    let z = s.mul(along, h.f32_at(at(0xc)));
    let y = s.mul(along, h.f32_at(at(8)));
    h.put_f32(l(0xb0), z);
    let w = h.read_u32(l(0xb0));
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    h.put_f32(l(0xac), y);
    let dz = h.f32_at(at(0xc));
    let dy = h.f32_at(at(8));
    f.faddp();
    let x1 = s.mul(fx, h.f32_at(at(4)));
    let w = h.read_u32(l(0xac));
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    let x0 = s.mul(dz, fz);
    let x2 = s.mul(dy, fy);
    let x0 = s.add(x0, x2);
    f.faddp();
    let x0 = s.add(x0, x1);
    let forward = s.above(x0, h.f32_at(K_ZERO));
    let buffer = h.read_u32(l(0x5a0));
    let slide = h.f32_at(buffer.wrapping_add(0x70));
    f.sqrt();
    h.write_u32(l(0x14), f.store(true));
    let v = if forward { s.sub(slide, h.f32_at(l(0x14))) } else { s.add(slide, h.f32_at(l(0x14))) };
    h.put_f32(buffer.wrapping_add(0x70), v);
}

/// `206a4c` to `206bce`: the push on the other object's rigid body, the
/// component the record's `+24` names, its body `+28`. None for a fixed
/// body (its `+40` byte) or a motion type of 6; else `1d1010` with the
/// spring over the body's mass (`+2c`'s inverse, clamped to the step's
/// `45df78`/`44541c` multiples), at most `max(45dc18, rate * along)`,
/// along `-n` over the step.
async fn push<H: Callout>(h: &mut H, s: &mut Sse, fr: &Frame, c: u32, record: u32, other: u32) {
    let l = |o: u32| fr.l(o);
    let at = move |o: u32| c.wrapping_add(o);
    let n = at(0xa0);
    let data = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(0x44));
    let component = (other & 0xffff).wrapping_mul(0xa0).wrapping_add(data);
    let index = h.read_u32(record.wrapping_add(0x28));
    let holder = h.read_u32(component.wrapping_add(0x70));
    h.write_u32(l(0x28), index);
    let offset = index.wrapping_mul(0x60);
    h.write_u32(l(0x14), offset);
    let body = h.read_u32(offset.wrapping_add(holder).wrapping_add(0x40));
    if h.read_u8(body.wrapping_add(0x40)) != 0 {
        return;
    }
    let rigid = h.read_u32(body.wrapping_add(0x3c));
    let motion = h.read_u32(h.read_u32(rigid).wrapping_add(0x18));
    let r = h
        .call("contact forces motion type [vtable+18]", GuestCall::new(motion).eax(rigid).ecx(rigid))
        .await;
    if r.eax == 6 {
        return;
    }
    let clock = h.read_u32(CLOCK);
    let rate = h.read_u16(clock.wrapping_add(2)) as i16;
    let holder = h.read_u32(component.wrapping_add(0x70));
    let one = h.f32_at(K_ONE);
    let rate = f32::from(rate);
    let body = h.read_u32(h.read_u32(l(0x14)).wrapping_add(holder).wrapping_add(0x40));
    let rigid = h.read_u32(body.wrapping_add(0x3c));
    let mass = h.f32_at(rigid.wrapping_add(0x2c));
    let rate = s.mul(rate, h.f32_at(l(0x94)));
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
    let buffer = h.read_u32(l(0x5a0));
    let high = s.mul(h.f32_at(buffer.wrapping_add(0x6c)), h.f32_at(K_PUSH_HIGH));
    let above = s.above(high, inverse);
    let low = s.mul(h.f32_at(buffer.wrapping_add(0x6c)), h.f32_at(K_PUSH_LOW));
    let clamped = if above {
        high
    } else if s.above(inverse, low) {
        low
    } else {
        inverse
    };
    let x0 = s.add(h.f32_at(at(0xa8)), one);
    let x0 = s.mul(x0, h.f32_at(K_HALF));
    let x0 = s.div(x0, clamped);
    let floor = h.f32_at(K_PUSH_FLOOR);
    let wide = s.above(floor, rate);
    let x0 = s.mul(x0, h.f32_at(at(0x88)));
    let x0 = s.mul(x0, x0);
    let cap = if wide { floor } else { rate };
    let x0 = if s.above(x0, cap) {
        if s.above(floor, rate) { floor } else { rate }
    } else {
        x0
    };
    let x1 = s.mul(h.f32_at(clock.wrapping_add(4)), x0);
    let index = h.read_u32(l(0x28));
    let x1 = s.mul(x1, h.f32_at(K_MINUS_ONE));
    for (k, o) in [0u32, 4, 8].into_iter().enumerate() {
        let v = s.mul(h.f32_at(n.wrapping_add(o)), x1);
        h.put_f32(l(0x110 + 4 * k as u32), v);
    }
    h.call("contact forces push 1d1010", GuestCall::new(PUSH).ecx(index).edx(l(0x110)).esi(component)).await;
}

/// `206bd2` to `207420`: the friction along the tangent, `row` the
/// friction row (`esi`).
#[allow(clippy::too_many_lines)]
async fn tangent<H: Callout>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, c: u32, row: u32) {
    let l = |o: u32| fr.l(o);
    let at = move |o: u32| c.wrapping_add(o);
    let n = at(0xa0);
    let zero = 0.0f32;

    // The contact's direction `c + 4` less its normal part: the tangent
    // `t` (`a + 78`, normalised in `x6`, `x7`, `a + 80`).
    let x0 = s.mul(h.f32_at(at(0xc)), h.f32_at(n.wrapping_add(8)));
    let x1 = s.mul(h.f32_at(at(8)), h.f32_at(n.wrapping_add(4)));
    let x6 = h.f32_at(at(4));
    let x3 = h.f32_at(n.wrapping_add(8));
    let x2 = h.f32_at(n.wrapping_add(4));
    let x7 = h.f32_at(at(8));
    let x0 = s.add(x0, x1);
    let x1 = s.mul(h.f32_at(n), h.f32_at(at(4)));
    let d = s.add(x0, x1);
    let x1 = s.mul(d, h.f32_at(n));
    let x6 = s.sub(x6, x1);
    let x1 = h.f32_at(at(0xc));
    let x3 = s.mul(x3, d);
    let tz = s.sub(x1, x3);
    h.put_f32(l(0x80), tz);
    let w = h.read_u32(l(0x80));
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    let x2 = s.mul(x2, d);
    let x7 = s.sub(x7, x2);
    h.put_f32(l(0x7c), x7);
    let w = h.read_u32(l(0x7c));
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    h.put_f32(l(0x78), x6);
    let set = h.read_u32(l(0x20));
    f.faddp();
    let w = h.read_u32(l(0x78));
    f.ld(w);
    f.op_mem(arith_op::MUL, w);
    f.faddp();
    f.sqrt();
    let (x6, x7, length) = if small(h, f, l(0x14)) {
        (x6, x7, zero)
    } else {
        let length = h.f32_at(l(0x14));
        let k = s.div(h.f32_at(K_ONE), length);
        let x6 = s.mul(k, x6);
        let x7 = s.mul(k, x7);
        let z = s.mul(k, tz);
        h.put_f32(l(0x7c), x7);
        h.put_f32(l(0x80), z);
        (x6, x7, length)
    };
    // No tangent: no friction (`a + 54` keeps the zero vector, `a + 44`
    // the default normal).
    if s.ucmp(length, h.f32_at(K_ZERO)) != Some(std::cmp::Ordering::Equal) {
        slide(h, s, f, fr, c, row, set, x6, x7);
    }
    h.write_u8(at(0x80), 1);

    // The hold records: for a contact deep enough under the row's reach
    // and past the set's `+18`.
    if !s.above(h.f32_at(row.wrapping_add(0xc)), h.f32_at(K_SMALL)) {
        return;
    }
    let set = h.read_u32(l(0x20));
    if !s.above(h.f32_at(at(0xa8)), h.f32_at(set.wrapping_add(0x18))) {
        return;
    }
    feed(h, s, f, fr, c, row).await;
}

/// `206ccb` to `207154`: the friction along the tangent (`x6`, `x7` and
/// `a + 80`), into `a + 54` and its direction into `a + 44`; `set` is
/// `ecx`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn slide<H: GuestMem + ?Sized>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, c: u32, row: u32, set: u32, x6: f32, x7: f32) {
    let l = |o: u32| fr.l(o);
    let at = move |o: u32| c.wrapping_add(o);
    let n = at(0xa0);
    let zero = 0.0f32;

    // The velocity's tangential part `vt` (`a + 84`), the velocity at
    // `a + 60` the friction works against.
    let x0 = s.mul(h.f32_at(at(0x54)), h.f32_at(n.wrapping_add(8)));
    let x1 = s.mul(h.f32_at(at(0x50)), h.f32_at(n.wrapping_add(4)));
    let x3 = h.f32_at(at(0x4c));
    let x4 = h.f32_at(at(0x50));
    let x5 = h.f32_at(at(0x54));
    copy3(h, l(0x84), at(0x4c));
    let n0 = h.read_u32(n);
    let x0 = s.add(x0, x1);
    let x1 = s.mul(h.f32_at(n), h.f32_at(at(0x4c)));
    h.write_u32(l(0xd0), n0);
    let (n1, n2) = (h.read_u32(n.wrapping_add(4)), h.read_u32(n.wrapping_add(8)));
    let vn = s.add(x0, x1);
    let x1 = h.f32_at(l(0xd0));
    h.write_u32(l(0xd8), n2);
    let tread = h.read_u8(l(0x13));
    let x1 = s.mul(x1, vn);
    let x0 = s.mul(vn, h.f32_at(l(0xd8)));
    h.write_u32(l(0xd4), n1);
    let x2 = s.mul(vn, h.f32_at(l(0xd4)));
    let x3 = s.sub(x3, x1);
    let x4 = s.sub(x4, x2);
    let x5 = s.sub(x5, x0);
    h.put_f32(l(0x84), x3);
    h.put_f32(l(0x88), x4);
    h.put_f32(l(0x8c), x5);
    let one = if tread != 0 {
        // A tread rolls: the velocity less its roll speed `c + 8c` along t.
        let k = s.sub(zero, h.f32_at(at(0x8c)));
        let z = s.mul(k, h.f32_at(l(0x80)));
        let v = s.mul(k, x6);
        let v = s.add(v, x3);
        h.put_f32(l(0x60), v);
        let one = h.f32_at(K_ONE);
        let y = s.mul(k, x7);
        let y = s.add(y, x4);
        let z = s.add(z, x5);
        h.put_f32(l(0x64), y);
        h.put_f32(l(0x68), z);
        one
    } else {
        // Else the part along t is the roll speed (`c + 8c`, signed by
        // its direction) and the rest slides.
        let x0 = s.mul(x5, h.f32_at(l(0x80)));
        let x1 = s.mul(x4, x7);
        let x0 = s.add(x0, x1);
        let x1 = s.mul(x3, x6);
        let st = s.add(x0, x1);
        let ty = s.mul(st, x7);
        let tz = h.f32_at(l(0x80));
        let tx = s.mul(x6, st);
        let tz2 = s.mul(st, tz);
        let x5 = s.sub(x5, tz2);
        h.put_f32(l(0xa4), tz2);
        let x3 = s.sub(x3, tx);
        let x4 = s.sub(x4, ty);
        h.put_f32(l(0x9c), tx);
        h.put_f32(l(0xa0), ty);
        let y = s.mul(ty, h.f32_at(l(0x7c)));
        let z = s.mul(tz2, tz);
        let x = s.mul(tx, x6);
        let dot = s.add(z, y);
        let dot = s.add(dot, x);
        let ahead = s.above(dot, h.f32_at(K_ZERO));
        let one = h.f32_at(K_ONE);
        h.put_f32(l(0x60), x3);
        h.put_f32(l(0x64), x4);
        h.put_f32(l(0x68), x5);
        if ahead {
            h.put_f32(l(0x38), one);
        } else {
            let v = h.f32_at(K_MINUS_ONE);
            h.put_f32(l(0x38), v);
        }
        length3(h, f, [l(0xa4), l(0xa0), l(0x9c)]);
        f.op_mem(arith_op::MUL, h.read_u32(l(0x38)));
        h.write_u32(at(0x8c), f.store(true));
        one
    };

    // The slide speed (`a + 28`, `c + 90`) and the row's limits.
    let rolling = h.read_u8(at(0x82));
    length3(h, f, [l(0x68), l(0x64), l(0x60)]);
    let v = f.store(false);
    h.write_u32(l(0x28), v);
    h.write_u32(at(0x90), f.store(true));
    let held = rolling != 0 || h.read_u8(at(0x83)) != 0;
    let grip = if rolling != 0 { h.f32_at(row.wrapping_add(0x1c)) } else { h.f32_at(set.wrapping_add(0x10)) };
    h.put_f32(l(0x40), grip);
    let limit = if rolling != 0 { h.f32_at(row.wrapping_add(0x24)) } else { h.f32_at(row.wrapping_add(0x18)) };
    let rest = if rolling != 0 { h.f32_at(row.wrapping_add(0x20)) } else { h.f32_at(set.wrapping_add(4)) };
    h.put_f32(l(0x3c), rest);
    let (speed, from) = if held {
        length3(h, f, [l(0x8c), l(0x88), l(0x84)]);
        h.write_u32(l(0x28), f.store(true));
        (h.f32_at(l(0x28)), l(0x84))
    } else {
        (h.f32_at(l(0x28)), l(0x60))
    };

    // The contact's share by its depth against the set's `+14`/`+18`.
    let top = h.f32_at(set.wrapping_add(0x14));
    let span = s.sub(h.f32_at(set.wrapping_add(0x14)), h.f32_at(set.wrapping_add(0x18)));
    let top = s.sub(top, h.f32_at(at(0xa8)));
    let share = s.div(top, span);
    let share = if s.above(zero, share) {
        zero
    } else {
        // Retail computes the share again for each test.
        let x2 = s.sub(h.f32_at(set.wrapping_add(0x14)), h.f32_at(at(0xa8)));
        let x4 = s.sub(h.f32_at(set.wrapping_add(0x14)), h.f32_at(set.wrapping_add(0x18)));
        let x2 = s.div(x2, x4);
        if s.above(x2, one) {
            one
        } else {
            let x2 = s.sub(h.f32_at(set.wrapping_add(0x14)), h.f32_at(at(0xa8)));
            let x4 = s.sub(h.f32_at(set.wrapping_add(0x14)), h.f32_at(set.wrapping_add(0x18)));
            s.div(x2, x4)
        }
    };
    let weight = s.sub(one, share);
    h.put_f32(l(0x98), weight);

    if s.above(speed, limit) {
        // Sliding: `-(row +8) sqrt(2 grip) weight spring` along the
        // velocity's direction.
        let w = h.read_u32(l(0x40));
        f.ld(w);
        f.op_mem(arith_op::MUL, h.read_u32(K_TWO));
        let (v0, v1, v2) = (h.read_u32(from), h.read_u32(from.wrapping_add(4)), h.read_u32(from.wrapping_add(8)));
        h.write_u32(l(0x74), v2);
        f.sqrt();
        h.write_u32(l(0x70), v1);
        h.write_u32(l(0x6c), v0);
        h.write_u32(l(0x28), f.store(true));
        length3(h, f, [l(0x74), l(0x70), l(0x6c)]);
        let (x3, x2, x5) = if small(h, f, l(0x14)) {
            (h.f32_at(l(0x6c)), h.f32_at(l(0x70)), h.f32_at(l(0x74)))
        } else {
            let k = s.div(one, h.f32_at(l(0x14)));
            let x3 = s.mul(k, h.f32_at(l(0x6c)));
            let x5 = s.mul(k, h.f32_at(l(0x74)));
            let x2 = s.mul(k, h.f32_at(l(0x70)));
            (x3, x2, x5)
        };
        let x1 = s.mul(h.f32_at(row.wrapping_add(8)), h.f32_at(l(0x28)));
        let x1 = s.mul(x1, weight);
        let x1 = s.mul(x1, h.f32_at(at(0x88)));
        let x0 = s.sub(zero, x1);
        let fx = s.mul(x0, x3);
        let fy = s.mul(x0, x2);
        let fz = s.mul(x0, x5);
        h.put_f32(l(0x54), fx);
        h.put_f32(l(0x58), fy);
        h.put_f32(l(0x5c), fz);
        h.write_u8(at(0x81), 1);
    } else {
        // Static: the same with the rest grip `a + 3c` over the step, and
        // one more static contact counted.
        let clock = h.read_u32(CLOCK);
        f.ld(h.read_u32(l(0x3c)));
        f.op_mem(arith_op::MUL, h.read_u32(K_TWO));
        f.sqrt();
        f.op_mem(arith_op::MUL, h.read_u32(row.wrapping_add(8)));
        f.op_mem(arith_op::MUL, h.read_u32(clock.wrapping_add(4)));
        f.op_mem(arith_op::MUL, h.read_u32(l(0x98)));
        f.op_mem(arith_op::MUL, h.read_u32(at(0x88)));
        f.chs();
        f.ld_st(0);
        f.op_mem(arith_op::MUL, h.read_u32(from));
        h.write_u32(l(0x54), f.store(true));
        f.ld_st(0);
        f.op_mem(arith_op::MUL, h.read_u32(from.wrapping_add(4)));
        h.write_u32(l(0x58), f.store(true));
        f.op_mem(arith_op::MUL, h.read_u32(from.wrapping_add(8)));
        let statics = h.read_u32(l(0x90)).wrapping_add(1);
        h.write_u32(l(0x90), statics);
        h.write_u32(l(0x5c), f.store(true));
    }
    copy3(h, l(0x44), l(0x60));
}

/// The hold feed's rolling flag: 1 when the contact's `+82` (`rolling`,
/// already read) or `+83` byte is set, else `eax` with `al` cleared (retail
/// loads the bytes into `al` and clears it).
fn rolling_flag<H: GuestMem + ?Sized>(h: &H, c: u32, rolling: u8, eax: u32) -> u32 {
    if rolling != 0 || h.read_u8(c.wrapping_add(0x83)) != 0 { 1 } else { eax & 0xffff_ff00 }
}

/// `20718b` to `20740f`: the hold record (`a + 11c`, `3ch` bytes) fed to
/// `2078f0` twice, its handle kept once in the frame's list.
#[allow(clippy::too_many_lines)]
async fn feed<H: Callout>(h: &mut H, s: &mut Sse, f: &mut Fpu, fr: &Frame, c: u32, row: u32) {
    let l = |o: u32| fr.l(o);
    let at = move |o: u32| c.wrapping_add(o);
    let n = at(0xa0);
    let zero = 0.0f32;

    // The slip past the row's `+18`, at least 0, and the velocity's
    // direction `a + 44` (the default normal when it has none).
    let slip = s.sub(h.f32_at(at(0x90)), h.f32_at(row.wrapping_add(0x18)));
    let negative = s.above(zero, slip);
    h.put_f32(l(0x30), zero);
    if !negative {
        h.put_f32(l(0x30), slip);
    }
    length3(h, f, [l(0x44), l(0x4c), l(0x48)]);
    let reset = if small(h, f, l(0x14)) {
        true
    } else {
        let length = h.f32_at(l(0x14));
        let k = s.div(h.f32_at(K_ONE), length);
        let x = s.mul(k, h.f32_at(l(0x44)));
        let differs = s.differs(length, zero);
        h.put_f32(l(0x44), x);
        let y = s.mul(k, h.f32_at(l(0x48)));
        let z = s.mul(k, h.f32_at(l(0x4c)));
        h.put_f32(l(0x48), y);
        h.put_f32(l(0x4c), z);
        !differs
    };
    if reset {
        let dv = h.read_u32(NORMAL);
        copy3(h, l(0x44), dv);
    }

    // The record: the contact's point pushed back to the surface, its
    // normal, material, component, row word and index.
    let x1 = s.sub(h.f32_at(row.wrapping_add(0xc)), h.f32_at(at(0x84)));
    let x1 = s.sub(x1, h.f32_at(K_SMALL));
    let material = h.read_u16(at(0xb0));
    let body = h.read_u32(l(0x50));
    let component = h.read_u32(body.wrapping_add(0xb4));
    let word = h.read_u16(row.wrapping_add(0x40));
    let back = s.sub(zero, x1);
    let v = s.mul(back, h.f32_at(n));
    let v = s.add(v, h.f32_at(at(0x34)));
    h.put_f32(l(0xdc), v);
    let v = s.mul(h.f32_at(n.wrapping_add(4)), back);
    let v = s.add(v, h.f32_at(at(0x38)));
    h.put_f32(l(0xe0), v);
    let nz = h.f32_at(n.wrapping_add(8));
    h.write_u16(l(0x134), material);
    let w = h.read_u32(l(0xdc));
    h.write_u32(l(0x138), w);
    let v = s.mul(nz, back);
    let v = s.add(v, h.f32_at(at(0x3c)));
    h.put_f32(l(0xe4), v);
    let w = h.read_u32(l(0xe4));
    h.write_u32(l(0x140), w);
    let n1 = h.read_u32(n.wrapping_add(4));
    h.write_u32(l(0x120), component);
    let w = h.read_u32(l(0xe0));
    h.write_u32(l(0x148), n1);
    let i = h.read_u32(l(0x1c));
    h.write_u32(l(0x13c), w);
    let n0 = h.read_u32(n);
    h.write_u32(l(0x150), i);
    let rolling = h.read_u8(at(0x82));
    h.write_u32(l(0x144), n0);
    let n2 = h.read_u32(n.wrapping_add(8));
    h.write_u8(l(0x11c), 0);
    h.write_u32(l(0x124), 0);
    h.write_u16(l(0x128), word);
    h.write_u32(l(0x12c), u32::MAX);
    h.write_u32(l(0x130), u32::MAX);
    h.write_u32(l(0x14c), n2);
    h.write_u8(l(0x154), 0);
    h.write_u16(l(0x156), 0xffff);
    h.write_u16(l(0x158), 0xffff);
    let first = rolling_flag(h, c, rolling, i);
    let slip = h.read_u32(l(0x30));
    let buffer = h.read_u32(l(0x5a0));
    let r = h
        .call(
            "contact forces hold feed 2078f0",
            GuestCall::new(HOLD_FEED).args([buffer, l(0x11c), l(0x44), slip, first]),
        )
        .await;
    let rolling = h.read_u8(at(0x82));
    h.write_u8(l(0x154), 1);
    let second = rolling_flag(h, c, rolling, r.eax);
    let r = h
        .call(
            "contact forces hold feed 2078f0",
            GuestCall::new(HOLD_FEED).args([buffer, l(0x11c), l(0x44), slip, second]),
        )
        .await;
    let handle = r.eax;
    if handle == u32::MAX {
        return;
    }
    let count = h.read_u32(l(0x2c));
    if count as i32 > 0 {
        for k in 0..count {
            if h.read_u32(l(0x15c).wrapping_add(4 * k)) == handle {
                return;
            }
        }
    }
    if count >= 0x20 {
        return;
    }
    h.write_u32(l(0x15c).wrapping_add(4 * count), handle);
    h.write_u32(l(0x2c), count.wrapping_add(1));
}
