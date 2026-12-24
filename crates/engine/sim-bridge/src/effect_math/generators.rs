//! The two point generators that place particles by an effect's locations:
//! accelerations (`0x179fb0`) and the event's own parts (`0x17a380`).

use runtime::{CpuAbi, Guest, TransferAbi};

use super::cpu::*;
use super::math::*;

const TAGS: u32 = 0x4e_3b44;
const EVENTS: u32 = 0x4e_a938;
const OBJECTS: u32 = 0x4e_0300;
const ONE: u32 = 0x45_dbc0;
const RANDOM: u32 = 0x4e_7408;

const NODE_MATRIX: u32 = 0x17_aec0;
const NEXT_LOCATION: u32 = 0x17_ae50;

/// Scale the point and axis read from a location by the matrix's scale at
/// `[esp + matrix]`, leaving them in `xmm2, xmm5, xmm6` and two slots.
fn scale_point(
    c: &mut CpuAbi,
    g: &mut Guest,
    location: u32,
    matrix: u32,
    slots: [u32; 2],
) -> Fault {
    let [x, z] = slots;
    movss(c, g, 0, at(c.esp, matrix))?;
    let v = g.u32(ONE)?;
    ucomiss(c, 0, v)?;
    movss(c, g, 2, at(location, 0x30))?;
    movss(c, g, 6, at(location, 0x38))?;
    movss(c, g, 5, at(location, 0x34))?;
    lahf(c);
    test8(c, (c.eax >> 8) as u8 & 0x44);
    store_ss(c, g, at(c.esp, x), 2)?;
    store_ss(c, g, at(c.esp, z), 6)?;
    if parity(c) {
        movaps(c, 1, 0);
        mul(c, 1, 2)?;
        movaps(c, 2, 1);
        movaps(c, 1, 0);
        mul(c, 0, 6)?;
        mul(c, 1, 5)?;
        movaps(c, 6, 0);
        store_ss(c, g, at(c.esp, x), 2)?;
        movaps(c, 5, 1);
        store_ss(c, g, at(c.esp, z), 6)?;
    }
    Ok(())
}

// ---- 0x179fb0 ----

const ACCELERATION_LOOP: u32 = 0x17_a020;

/// `0x179fb0(esi: effect)`: accelerate the effect's object from each of its
/// locations, a random direction within each record's cone.
pub(super) fn accelerations(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x74);
    c.edx = sx16(u32::from(g.u16(at(c.esi, 0x5c))?));
    c.eax = g.u32(at(c.esi, 4))?;
    c.edx = imul(c, c.edx, 0x38);
    c.ecx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.eax, 0x18))?;
    c.eax = g.u32(at(c.esi, 0x48))?;
    c.edx = add(c, c.edx, c.ebx);
    cmp(c, c.eax, u32::MAX);
    g.set_u32(at(c.esp, 0x18), c.edx)?;
    if equal(c) {
        return acceleration_leave(c, g);
    }
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(OBJECTS)?;
    c.edi = g.u32(at(c.edi, 0x44))?;
    c.eax = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = g.u32(at(c.edi, c.eax.wrapping_mul(4)).wrapping_add(8))?;
    c.eax = g.u32(c.eax)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.ebp = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.ecx = g.u32(at(c.edx, 0x28))?;
    c.eax = zero(c);
    cmp(c, c.ecx, c.eax);
    g.set_u32(at(c.esp, 0x24), c.eax)?;
    if less_or_equal(c) {
        return acceleration_done(c, g);
    }
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    acceleration_records(c, g)
}

/// From `0x17a020`: each acceleration record.
fn acceleration_records(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut skipped = 0u16;
    loop {
        c.ebx = g.u32(at(c.edx, 0x2c))?;
        c.edi = g.u32(at(c.esp, 0x10))?;
        let location = g.u16(at(c.ebx, c.edi).wrapping_add(4))?;
        set_low16(&mut c.eax, u32::from(location));
        c.ebx = add(c, c.ebx, c.edi);
        cmp16(c, location, 0xffff);
        if !equal(c) {
            c.ecx = sx16(c.eax);
            c.eax = g.u32(at(c.esi, c.ecx.wrapping_mul(4)).wrapping_add(0x7c))?;
            g.set_u32(at(c.esp, 0xc), c.eax)?;
            return acceleration_event(c, g);
        }
        if !next_acceleration(c, g)? {
            return acceleration_done(c, g);
        }
        // A 32-bit count of unplaced records can run for a long time.
        skipped = skipped.wrapping_add(1);
        if skipped == 0 {
            return Ok(TransferAbi::resume(ACCELERATION_LOOP));
        }
    }
}

/// From `0x17a350`: whether another record follows.
fn next_acceleration(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(at(c.esp, 0x24))?;
    c.edi = g.u32(at(c.esp, 0x10))?;
    c.ecx = g.u32(at(c.edx, 0x28))?;
    c.eax = inc(c, c.eax);
    c.edi = add(c, c.edi, 0x14);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0x24), c.eax)?;
    g.set_u32(at(c.esp, 0x10), c.edi)?;
    Ok(less(c))
}

fn after_acceleration(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if !next_acceleration(c, g)? {
        return acceleration_done(c, g);
    }
    acceleration_records(c, g)
}

/// From `0x17a043`, with `eax` the next location's datum.
fn acceleration_event(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return after_acceleration(c, g);
    }
    c.ecx = g.u32(EVENTS)?;
    c.edi = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x3c);
    c.eax = add(c, c.eax, c.edi);
    c.edi = c.eax;
    c.eax = g.u32(at(c.edi, 4))?;
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    let node = g.u16(at(c.edi, 2))?;
    set_low16(&mut c.eax, u32::from(node));
    cmp16(c, node, 0xffff);
    if !equal(c) {
        test8(c, (node >> 8) as u8);
        if node & 0x8000 != 0 {
            push(c, g, 0)?;
            c.ecx = at(c.esp, 0x10);
            push(c, g, c.ecx)?;
            push(c, g, c.esi)?;
            return g.call(c, NEXT_LOCATION, 0x17_a083);
        }
    }
    acceleration_location(c, g)
}

/// From `0x17a089`, with `edi` the location.
fn acceleration_location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test(c, c.edi);
    if equal(c) {
        return after_acceleration(c, g);
    }
    c.eax = zero(c);
    let node = g.u16(at(c.edi, 2))?;
    set_low16(&mut c.eax, u32::from(node));
    cmp16(c, node, 0xffff);
    if !equal(c) {
        c.ecx = at(c.esp, 0x4c);
        c.edx = c.esi;
        return g.call(c, NODE_MATRIX, 0x17_a0ac);
    }
    c.edx = at(c.edi, 0x30);
    c.eax = g.u32(c.edx)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    c.edx = g.u32(at(c.edx, 8))?;
    c.edi = add(c, c.edi, 0xc);
    g.set_u32(at(c.esp, 0x40), c.eax)?;
    c.eax = g.u32(c.edi)?;
    g.set_u32(at(c.esp, 0x44), c.ecx)?;
    c.ecx = g.u32(at(c.edi, 4))?;
    g.set_u32(at(c.esp, 0x48), c.edx)?;
    c.edx = g.u32(at(c.edi, 8))?;
    g.set_u32(at(c.esp, 0x34), c.eax)?;
    g.set_u32(at(c.esp, 0x38), c.ecx)?;
    g.set_u32(at(c.esp, 0x3c), c.edx)?;
    acceleration_cone(c, g)
}

/// The location in world space through the matrix at `[esp + 0x4c]`.
fn acceleration_transform(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    scale_point(c, g, c.edi, 0x4c, [0x18, 0x14])?;
    movss(c, g, 0, at(c.esp, 0x68))?;
    movss(c, g, 3, at(c.esp, 0x5c))?;
    movaps(c, 1, 0);
    mul(c, 1, 6)?;
    movaps(c, 4, 3);
    mul(c, 4, 5)?;
    add_ss(c, 1, 4)?;
    movss(c, g, 4, at(c.esp, 0x50))?;
    movaps(c, 7, 4);
    mul(c, 7, 2)?;
    add_ss(c, 1, 7)?;
    add_m(c, g, 1, at(c.esp, 0x74))?;
    store_ss(c, g, at(c.esp, 0x40), 1)?;
    movss(c, g, 1, at(c.esp, 0x6c))?;
    movaps(c, 7, 1);
    mul(c, 7, 6)?;
    movss(c, g, 6, at(c.esp, 0x60))?;
    mul(c, 6, 5)?;
    add_ss(c, 7, 6)?;
    movss(c, g, 6, at(c.esp, 0x54))?;
    mul(c, 6, 2)?;
    movss(c, g, 2, at(c.esp, 0x70))?;
    add_ss(c, 7, 6)?;
    add_m(c, g, 7, at(c.esp, 0x78))?;
    store_ss(c, g, at(c.esp, 0x44), 7)?;
    movss(c, g, 7, at(c.esp, 0x64))?;
    mul(c, 7, 5)?;
    movss(c, g, 5, at(c.esp, 0x58))?;
    mul_m(c, g, 5, at(c.esp, 0x18))?;
    movaps(c, 6, 2);
    mul_m(c, g, 6, at(c.esp, 0x14))?;
    add_ss(c, 6, 7)?;
    movss(c, g, 7, at(c.edi, 0x14))?;
    mul(c, 0, 7)?;
    add_ss(c, 6, 5)?;
    add_m(c, g, 6, at(c.esp, 0x7c))?;
    movss(c, g, 5, at(c.edi, 0xc))?;
    store_ss(c, g, at(c.esp, 0x48), 6)?;
    movss(c, g, 6, at(c.edi, 0x10))?;
    mul(c, 3, 6)?;
    add_ss(c, 0, 3)?;
    mul(c, 4, 5)?;
    add_ss(c, 0, 4)?;
    store_ss(c, g, at(c.esp, 0x34), 0)?;
    movss(c, g, 0, at(c.esp, 0x60))?;
    mul(c, 0, 6)?;
    mul(c, 1, 7)?;
    add_ss(c, 1, 0)?;
    movss(c, g, 0, at(c.esp, 0x54))?;
    mul(c, 0, 5)?;
    add_ss(c, 1, 0)?;
    movss(c, g, 0, at(c.esp, 0x64))?;
    mul(c, 0, 6)?;
    mul(c, 2, 7)?;
    add_ss(c, 2, 0)?;
    movss(c, g, 0, at(c.esp, 0x58))?;
    mul(c, 0, 5)?;
    add_ss(c, 2, 0)?;
    store_ss(c, g, at(c.esp, 0x38), 1)?;
    store_ss(c, g, at(c.esp, 0x3c), 2)?;
    Ok(())
}

/// From `0x17a24f`: a direction within the record's cone.
fn acceleration_cone(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.ebx, 0x10))?;
    c.ecx = g.u32(at(c.ebx, 0xc))?;
    c.edi = g.u32(RANDOM)?;
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    c.eax = at(c.esp, 0x30);
    c.ecx = at(c.esp, 0x3c);
    g.call(c, 0x14_6320, 0x17_a26a)
}

/// From `0x17a26a`: normalize the direction, scale it, and hand it to
/// `0x0b7880` with the object.
fn accelerate(c: &mut CpuAbi, g: &mut Guest) -> Step {
    fld_m(c, g, (0x17_a26a, 0xd944), at(c.esp, 0x30))?;
    fmul_m(c, g, (0x17_a26e, 0xd84c), at(c.esp, 0x30))?;
    movss(c, g, 1, at(c.esp, 0x30))?;
    fld_m(c, g, (0x17_a278, 0xd944), at(c.esp, 0x2c))?;
    movss(c, g, 2, at(c.esp, 0x2c))?;
    fmul_m(c, g, (0x17_a282, 0xd84c), at(c.esp, 0x2c))?;
    faddp(c, (0x17_a286, 0xdec1))?;
    fld_m(c, g, (0x17_a288, 0xd944), at(c.esp, 0x28))?;
    fmul_m(c, g, (0x17_a28c, 0xd84c), at(c.esp, 0x28))?;
    faddp(c, (0x17_a290, 0xdec1))?;
    fsqrt(c, (0x17_a292, 0xd9fa))?;
    if too_short(c, g, 0x17_a294, at(c.esp, 0x1c))? {
        movss(c, g, 3, at(c.esp, 0x28))?;
    } else {
        movss(c, g, 0, ONE)?;
        let v = g.u32(at(c.esp, 0x1c))?;
        divss(c, 0, v)?;
        movaps(c, 3, 0);
        mul_m(c, g, 3, at(c.esp, 0x28))?;
        mul(c, 2, 0)?;
        mul(c, 1, 0)?;
    }
    c.eax = g.u32(at(c.esi, 0x48))?;
    movss(c, g, 0, at(c.ebx, 8))?;
    mul_m(c, g, 0, at(c.ebp, 0x14))?;
    c.eax = and(c, c.eax, 0xffff);
    c.edx = at(c.eax, c.eax.wrapping_mul(2));
    c.eax = g.u32(OBJECTS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    c.eax = g.u32(at(c.ecx, c.edx.wrapping_mul(4)).wrapping_add(8))?;
    c.edx = g.u32(at(c.esi, 0x50))?;
    g.set_u32(at(c.eax, 0xc8), c.edx)?;
    c.ecx = g.u32(at(c.esi, 0x4c))?;
    g.set_u32(at(c.eax, 0xc4), c.ecx)?;
    let v = g.u16(at(c.esi, 0x54))?;
    set_low16(&mut c.edx, u32::from(v));
    push(c, g, 0)?;
    set_u16(g, at(c.eax, 0xc2), c.edx)?;
    c.edx = g.u32(at(c.esi, 0x48))?;
    c.eax = at(c.esp, 0x2c);
    push(c, g, c.eax)?;
    c.ecx = at(c.esp, 0x48);
    push(c, g, c.ecx)?;
    push(c, g, u32::MAX)?;
    movaps(c, 4, 0);
    mul(c, 4, 3)?;
    mul(c, 2, 0)?;
    mul(c, 1, 0)?;
    push(c, g, c.edx)?;
    store_ss(c, g, at(c.esp, 0x3c), 4)?;
    store_ss(c, g, at(c.esp, 0x40), 2)?;
    store_ss(c, g, at(c.esp, 0x44), 1)?;
    g.call(c, 0x0b_7880, 0x17_a343)
}

pub(super) fn accelerations_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x17_a083 => {
            c.edx = g.u32(at(c.esp, 0x20))?;
            c.edi = c.eax;
            acceleration_location(c, g)
        }
        0x17_a0ac => {
            acceleration_transform(c, g)?;
            acceleration_cone(c, g)
        }
        0x17_a26a => accelerate(c, g),
        0x17_a343 => {
            c.eax = g.u32(at(c.esp, 0xc))?;
            c.edx = g.u32(at(c.esp, 0x20))?;
            acceleration_event(c, g)
        }
        ACCELERATION_LOOP => acceleration_records(c, g),
        _ => unreachable!("no effect resume at {pc:#x}"),
    }
}

fn acceleration_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    acceleration_leave(c, g)
}

fn acceleration_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x74);
    g.ret(c, 0)
}

// ---- 0x17a380 ----

const PART_LOOP: u32 = 0x17_a3cb;
/// Where `0x17a7a0` jumps for each environment rule.
const PART_CASES: u32 = 0x17_a888;

/// `0x17a380(stack: effect)`: create each part of the effect's event at each
/// of its locations; `ret 4`.
pub(super) fn parts(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x7c);
    c.ecx = g.u32(TAGS)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esp, 0x8c))?;
    c.ebx = sx16(u32::from(g.u16(at(c.edi, 0x5c))?));
    c.eax = g.u32(at(c.edi, 4))?;
    c.ebx = imul(c, c.ebx, 0x38);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.ecx = g.u32(at(c.edx, 0x18))?;
    c.eax = g.u32(at(c.ebx, c.ecx).wrapping_add(0x18))?;
    c.ebx = add(c, c.ebx, c.ecx);
    c.ebp = zero(c);
    cmp(c, c.eax, c.ebp);
    g.set_u32(at(c.esp, 0x24), c.edx)?;
    g.set_u32(at(c.esp, 0x2c), c.ebx)?;
    g.set_u32(at(c.esp, 0x20), c.ebp)?;
    if less_or_equal(c) {
        return parts_leave(c, g);
    }
    push(c, g, c.esi)?;
    part_records(c, g)
}

/// From `0x17a3d0`: each part record.
fn part_records(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut skipped = 0u16;
    loop {
        if let Some(step) = part_record(c, g)? {
            return Ok(step);
        }
        if !next_part(c, g)? {
            return parts_done(c, g);
        }
        // The 16-bit counter never passes a count beyond `0x7fff`.
        skipped = skipped.wrapping_add(1);
        if skipped == 0 {
            return Ok(TransferAbi::resume(PART_LOOP));
        }
        c.edx = g.u32(at(c.esp, 0x28))?;
    }
}

/// From `0x17a867`: whether another record follows.
fn next_part(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(at(c.esp, 0x24))?;
    c.eax = inc(c, c.eax);
    c.ebp = sx16(c.eax);
    g.set_u32(at(c.esp, 0x24), c.eax)?;
    let count = g.u32(at(c.ebx, 0x18))?;
    cmp(c, c.ebp, count);
    Ok(less(c))
}

fn after_part(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if !next_part(c, g)? {
        return parts_done(c, g);
    }
    c.edx = g.u32(at(c.esp, 0x28))?;
    part_records(c, g)
}

/// Ask for the record's first location, or `None` when it is not wanted.
fn part_record(c: &mut CpuAbi, g: &mut Guest) -> Fault<Option<TransferAbi>> {
    c.esi = g.u32(at(c.ebx, 0x1c))?;
    c.ebp = imul(c, c.ebp, 0x38);
    let location = g.u16(at(c.ebp, c.esi).wrapping_add(4))?;
    set_low16(&mut c.eax, u32::from(location));
    c.ebp = add(c, c.ebp, c.esi);
    test16(c, location);
    if less(c) {
        return Ok(None);
    }
    c.esi = g.u32(at(c.edx, 0xc))?;
    c.ecx = sx16(u32::from(location));
    cmp(c, c.ecx, c.esi);
    if !less(c) {
        return Ok(None);
    }
    let datum = g.u32(at(c.ebp, 0x10))?;
    cmp(c, datum, u32::MAX);
    if equal(c) {
        return Ok(None);
    }
    cmp16(c, location, 0xffff);
    if equal(c) {
        return Ok(None);
    }
    let flags = g.u8(at(c.edi, 2))?;
    set_low8(&mut c.edx, u32::from(flags));
    let perspective = g.u16(at(c.ebp, 2))?;
    set_low16(&mut c.eax, u32::from(perspective));
    let first_person = (flags >> 5) & 1;
    set_low8(&mut c.edx, u32::from(first_person));
    test8(c, first_person);
    g.set_u8(at(c.esp, 0x13), first_person)?;
    cmp16(c, perspective, if first_person != 0 { 1 } else { 2 });
    let wanted = !equal(c);
    set_low8(&mut c.eax, u32::from(wanted));
    test8(c, u8::from(wanted));
    if !wanted {
        return Ok(None);
    }
    c.eax = g.u32(at(c.edi, c.ecx.wrapping_mul(4)).wrapping_add(0x7c))?;
    push(c, g, 0)?;
    c.ecx = at(c.esp, 0x24);
    push(c, g, c.ecx)?;
    push(c, g, c.edi)?;
    g.set_u32(at(c.esp, 0x2c), c.eax)?;
    g.call(c, NEXT_LOCATION, 0x17_a445).map(Some)
}

/// From `0x17a450`, with `esi` the location.
fn part_location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let flags = g.u8(at(c.ebp, 6))?;
    let force = (flags >> 2) & 1;
    set_low8(&mut c.ebx, u32::from(flags >> 2));
    c.eax = zero(c);
    let node = g.u16(at(c.esi, 2))?;
    set_low16(&mut c.eax, u32::from(node));
    set_low8(&mut c.ebx, u32::from(force));
    test8(c, force);
    cmp16(c, node, 0xffff);
    if !equal(c) {
        c.ecx = at(c.esp, 0x58);
        c.edx = c.edi;
        return g.call(c, NODE_MATRIX, 0x17_a474);
    }
    c.edx = at(c.esi, 0x30);
    c.eax = g.u32(c.edx)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.esp, 0x34), c.eax)?;
    g.set_u32(at(c.esp, 0x38), c.ecx)?;
    c.eax = at(c.esi, 0xc);
    c.ecx = g.u32(c.eax)?;
    g.set_u32(at(c.esp, 0x40), c.ecx)?;
    g.set_u32(at(c.esp, 0x3c), c.edx)?;
    c.edx = g.u32(at(c.eax, 4))?;
    c.eax = g.u32(at(c.eax, 8))?;
    c.ecx = at(c.esi, 0x24);
    g.set_u32(at(c.esp, 0x44), c.edx)?;
    c.edx = g.u32(c.ecx)?;
    g.set_u32(at(c.esp, 0x48), c.eax)?;
    c.eax = g.u32(at(c.ecx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0x4c), c.edx)?;
    g.set_u32(at(c.esp, 0x50), c.eax)?;
    g.set_u32(at(c.esp, 0x54), c.ecx)?;
    part_placed(c, g)
}

/// The location in world space through the matrix at `[esp + 0x58]`.
fn part_transform(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    scale_point(c, g, c.esi, 0x58, [0x1c, 0x18])?;
    movss(c, g, 0, at(c.esp, 0x74))?;
    movss(c, g, 3, at(c.esp, 0x68))?;
    movaps(c, 1, 0);
    mul(c, 1, 6)?;
    movaps(c, 4, 3);
    mul(c, 4, 5)?;
    add_ss(c, 1, 4)?;
    movss(c, g, 4, at(c.esp, 0x5c))?;
    movaps(c, 7, 4);
    mul(c, 7, 2)?;
    add_ss(c, 1, 7)?;
    add_m(c, g, 1, at(c.esp, 0x80))?;
    store_ss(c, g, at(c.esp, 0x34), 1)?;
    movss(c, g, 1, at(c.esp, 0x78))?;
    movaps(c, 7, 1);
    mul(c, 7, 6)?;
    movss(c, g, 6, at(c.esp, 0x6c))?;
    mul(c, 6, 5)?;
    add_ss(c, 7, 6)?;
    movss(c, g, 6, at(c.esp, 0x60))?;
    mul(c, 6, 2)?;
    add_ss(c, 7, 6)?;
    add_m(c, g, 7, at(c.esp, 0x84))?;
    movss(c, g, 2, at(c.esp, 0x7c))?;
    store_ss(c, g, at(c.esp, 0x38), 7)?;
    movss(c, g, 7, at(c.esp, 0x70))?;
    mul(c, 7, 5)?;
    movss(c, g, 5, at(c.esp, 0x64))?;
    mul_m(c, g, 5, at(c.esp, 0x1c))?;
    movaps(c, 6, 2);
    mul_m(c, g, 6, at(c.esp, 0x18))?;
    add_ss(c, 6, 7)?;
    add_ss(c, 6, 5)?;
    add_m(c, g, 6, at(c.esp, 0x88))?;
    movss(c, g, 5, at(c.esi, 0x10))?;
    store_ss(c, g, at(c.esp, 0x3c), 6)?;
    movss(c, g, 6, at(c.esi, 0x14))?;
    movaps(c, 7, 0);
    mul(c, 7, 6)?;
    movaps(c, 6, 3);
    mul(c, 6, 5)?;
    movss(c, g, 5, at(c.esi, 0xc))?;
    add_ss(c, 7, 6)?;
    movaps(c, 6, 4);
    mul(c, 6, 5)?;
    movss(c, g, 5, at(c.esi, 0x14))?;
    add_ss(c, 7, 6)?;
    store_ss(c, g, at(c.esp, 0x40), 7)?;
    movss(c, g, 7, at(c.esp, 0x6c))?;
    movaps(c, 6, 1);
    mul(c, 6, 5)?;
    movss(c, g, 5, at(c.esi, 0x10))?;
    mul(c, 7, 5)?;
    movss(c, g, 5, at(c.esi, 0xc))?;
    add_ss(c, 6, 7)?;
    movss(c, g, 7, at(c.esp, 0x60))?;
    mul(c, 7, 5)?;
    movss(c, g, 5, at(c.esi, 0x14))?;
    add_ss(c, 6, 7)?;
    movss(c, g, 7, at(c.esp, 0x70))?;
    store_ss(c, g, at(c.esp, 0x44), 6)?;
    movaps(c, 6, 2);
    mul(c, 6, 5)?;
    movss(c, g, 5, at(c.esi, 0x10))?;
    mul(c, 7, 5)?;
    movss(c, g, 5, at(c.esi, 0xc))?;
    add_ss(c, 6, 7)?;
    movss(c, g, 7, at(c.esp, 0x64))?;
    mul(c, 7, 5)?;
    movss(c, g, 5, at(c.esi, 0x24))?;
    add_ss(c, 6, 7)?;
    movss(c, g, 7, at(c.esi, 0x2c))?;
    store_ss(c, g, at(c.esp, 0x48), 6)?;
    movss(c, g, 6, at(c.esi, 0x28))?;
    mul(c, 0, 7)?;
    mul(c, 3, 6)?;
    add_ss(c, 0, 3)?;
    mul(c, 4, 5)?;
    add_ss(c, 0, 4)?;
    store_ss(c, g, at(c.esp, 0x4c), 0)?;
    mul(c, 1, 7)?;
    movss(c, g, 0, at(c.esp, 0x6c))?;
    mul(c, 0, 6)?;
    add_ss(c, 1, 0)?;
    movss(c, g, 0, at(c.esp, 0x60))?;
    mul(c, 0, 5)?;
    add_ss(c, 1, 0)?;
    movss(c, g, 0, at(c.esp, 0x70))?;
    mul(c, 0, 6)?;
    mul(c, 2, 7)?;
    add_ss(c, 2, 0)?;
    movss(c, g, 0, at(c.esp, 0x64))?;
    mul(c, 0, 5)?;
    add_ss(c, 2, 0)?;
    store_ss(c, g, at(c.esp, 0x50), 1)?;
    store_ss(c, g, at(c.esp, 0x54), 2)?;
    Ok(())
}

/// From `0x17a6d9`: default axes, and the sound a flagged part makes.
fn part_placed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let flags = g.u8(at(c.ebp, 6))?;
    let upright = flags & 1;
    set_low8(&mut c.edx, u32::from(upright));
    test8(c, upright);
    g.set_u8(at(c.esp, 0x13), upright)?;
    if upright != 0 {
        c.eax = g.u32(0x46_87bc)?;
        c.ecx = g.u32(c.eax)?;
        c.edx = g.u32(at(c.eax, 4))?;
        c.eax = g.u32(at(c.eax, 8))?;
        g.set_u32(at(c.esp, 0x40), c.ecx)?;
        c.ecx = g.u32(0x46_87a8)?;
        g.set_u32(at(c.esp, 0x44), c.edx)?;
        c.edx = g.u32(c.ecx)?;
        g.set_u32(at(c.esp, 0x48), c.eax)?;
        c.eax = g.u32(at(c.ecx, 4))?;
        c.ecx = g.u32(at(c.ecx, 8))?;
        g.set_u32(at(c.esp, 0x4c), c.edx)?;
        g.set_u32(at(c.esp, 0x50), c.eax)?;
        g.set_u32(at(c.esp, 0x54), c.ecx)?;
    }
    let flags = g.u8(at(c.ebp, 6))?;
    let audible = (flags >> 1) & 1;
    set_low8(&mut c.edx, u32::from(audible));
    test8(c, audible);
    g.set_u8(at(c.esp, 0x13), audible)?;
    if audible == 0 {
        return part_environment(c, g);
    }
    // A random value in `[ebp + 0x28, ebp + 0x2c]`.
    c.ecx = g.u32(RANDOM)?;
    fld_m(c, g, (0x17_a72c, 0xd945), at(c.ebp, 0x2c))?;
    c.eax = g.u32(at(c.ecx, 4))?;
    fld_m(c, g, (0x17_a732, 0xd945), at(c.ebp, 0x28))?;
    c.eax = imul(c, c.eax, 0x19_660d);
    c.eax = add(c, c.eax, 0x3c6e_f35f);
    g.set_u32(at(c.ecx, 4), c.eax)?;
    c.eax = shr(c, c.eax, 0x10);
    test(c, c.eax);
    g.set_u32(at(c.esp, 0x2c), c.eax)?;
    let v = g.u32(at(c.esp, 0x2c))?;
    fild32(c, (0x17_a74c, 0xdb44), at(c.esp, 0x2c), v)?;
    if less(c) {
        let v = g.u32(0x45_dbb8)?;
        fadd32(c, (0x17_a752, 0xd805), 0x45_dbb8, v)?;
    }
    let v = g.u32(0x45_dc50)?;
    fmul32(c, (0x17_a758, 0xd80d), 0x45_dc50, v)?;
    c.eax = g.u32(at(c.edi, 0x48))?;
    cmp(c, c.eax, u32::MAX);
    fxch_st(c, (0x17_a764, 0xd9ca), 2)?;
    fsub_st(c, (0x17_a766, 0xd8e1), 1)?;
    fmulp_st(c, (0x17_a768, 0xdeca), 2)?;
    fxch(c, (0x17_a76a, 0xd9c9))?;
    fadd_st(c, (0x17_a76c, 0xd8c1), 1)?;
    fstp32(c, g, (0x17_a76e, 0xd95c), at(c.esp, 0x2c))?;
    fdrop(c, (0x17_a772, 0xddd8))?;
    if !equal(c) {
        return g.call(c, 0x0b_af40, 0x17_a77b);
    }
    part_sound(c, g)
}

fn part_sound(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = at(c.esp, 0x2c);
    push(c, g, c.ecx)?;
    c.edx = at(c.esp, 0x38);
    push(c, g, c.edx)?;
    push(c, g, u32::MAX)?;
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x3c))?;
    push(c, g, c.eax)?;
    c.ecx = c.edx;
    push(c, g, c.ecx)?;
    push(c, g, 0x0d80_0005)?;
    g.call(c, 0x16_a8e0, 0x17_a79a)
}

/// From `0x17a79c`: the record's environment rule.
fn part_environment(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = sx16(u32::from(g.u16(c.ebp)?));
    let target = g.u32(at(PART_CASES, c.edx.wrapping_mul(4)))?;
    match target {
        0x17_a7e4 => part_create(c, g),
        0x17_a7a7 => part_underwater(c, g, 0x17_a7bc),
        0x17_a7c4 => part_underwater(c, g, 0x17_a7d9),
        0x17_a84c => part_next_location(c, g),
        _ => Ok(TransferAbi::jump(target)),
    }
}

fn part_underwater(c: &mut CpuAbi, g: &mut Guest, resume: u32) -> Step {
    c.ecx = g.u32(at(c.esp, 0x90))?;
    push(c, g, 0)?;
    c.edi = at(c.esp, 0x38);
    c.ecx = add(c, c.ecx, 0x1c);
    g.call(c, 0x11_c120, resume)
}

/// From `0x17a7d9`, with `al` whether the rule allows this location.
fn part_allowed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.eax as u8);
    c.edi = g.u32(at(c.esp, 0x90))?;
    if equal(c) {
        return part_next_location(c, g);
    }
    part_create(c, g)
}

/// From `0x17a7e4`: the part's scale, then `0x17a8a0`.
fn part_create(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let scaled = g.u8(at(c.ebp, 0x30))? & 0x20;
    test8(c, scaled);
    movss(c, g, 0, ONE)?;
    store_ss(c, g, at(c.esp, 0x14), 0)?;
    if scaled != 0 {
        movss(c, g, 0, at(c.edi, 0x6c))?;
        store_ss(c, g, at(c.esp, 0x14), 0)?;
    }
    let scaled = g.u8(at(c.ebp, 0x34))? & 0x20;
    test8(c, scaled);
    if scaled != 0 {
        movss(c, g, 1, at(c.edi, 0x70))?;
        mul(c, 1, 0)?;
        store_ss(c, g, at(c.esp, 0x14), 1)?;
    }
    c.eax = zero(c);
    let flags = g.u16(at(c.edi, 2))?;
    set_low16(&mut c.eax, u32::from(flags));
    c.eax = shr(c, c.eax, 0xa);
    test8(c, c.eax as u8 & 1);
    if !equal(c) {
        let group = g.u32(at(c.ebp, 8))?;
        cmp(c, group, 0x6f62_6a65);
        if equal(c) {
            return part_next_location(c, g);
        }
    }
    c.ecx = g.u32(at(c.esp, 0x14))?;
    push(c, g, c.ecx)?;
    c.edx = at(c.esp, 0x44);
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x3c);
    push(c, g, c.eax)?;
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    c.eax = at(c.esp, 0x60);
    set_low8(&mut c.edx, c.ebx);
    c.ecx = c.esi;
    g.call(c, 0x17_a8a0, 0x17_a84c)
}

fn part_next_location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, 0)?;
    c.ecx = at(c.esp, 0x24);
    push(c, g, c.ecx)?;
    push(c, g, c.edi)?;
    g.call(c, NEXT_LOCATION, 0x17_a859)
}

pub(super) fn parts_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x17_a445 => {
            c.esi = c.eax;
            test(c, c.esi);
            if equal(c) {
                return after_part(c, g);
            }
            part_location(c, g)
        }
        0x17_a474 => {
            part_transform(c, g)?;
            part_placed(c, g)
        }
        0x17_a77b => part_sound(c, g),
        0x17_a79a => {
            set_low8(&mut c.ebx, 1);
            part_environment(c, g)
        }
        0x17_a7bc => {
            let inside = c.eax as u8 != 0;
            set_low8(&mut c.eax, u32::from(!inside));
            part_allowed(c, g)
        }
        0x17_a7d9 => part_allowed(c, g),
        0x17_a84c => part_next_location(c, g),
        0x17_a859 => {
            c.esi = c.eax;
            test(c, c.esi);
            if !equal(c) {
                return part_location(c, g);
            }
            c.ebx = g.u32(at(c.esp, 0x30))?;
            after_part(c, g)
        }
        PART_LOOP => {
            c.edx = g.u32(at(c.esp, 0x28))?;
            part_records(c, g)
        }
        _ => unreachable!("no effect resume at {pc:#x}"),
    }
}

fn parts_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    parts_leave(c, g)
}

fn parts_leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x7c);
    g.ret(c, 4)
}
