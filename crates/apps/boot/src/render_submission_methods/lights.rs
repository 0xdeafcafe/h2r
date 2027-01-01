//! The dynamic light pool: map reset, creation, deletion and geometry.

use super::*;

const LIGHTS: u32 = 0x4e_030c;
const TAGS: u32 = 0x4e_3b44;
const SCENARIO: u32 = 0x4e_0350;
const DELETE: u32 = 0x0c_3260;

// ---- 0xc0040 ----

const DATA_EMPTY: u32 = 0x16_b7a0;

pub(super) fn new_map(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(LIGHTS)?;
    low8(&mut c.ebx, 1);
    push(c, g, c.edi)?;
    set_byte(g, at(c.esi, 0x29), c.ebx)?;
    g.call(c, DATA_EMPTY, 0x0c_0053)
}

pub(super) fn new_map_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x0c_0053 => {
            c.eax = g.u32(0x51_07e8)?;
            set_byte(g, at(c.eax, 8), c.ebx)?;
            c.edi = g.u32(0x4e_0310)?;
            c.eax = or(c, c.eax, u32::MAX);
            c.ecx = 0x200;
            fill(c, g)?;
            c.eax = g.u32(0x4e_0318)?;
            c.esi = c.eax;
            set_byte(g, at(c.eax, 0x29), c.ebx)?;
            g.call(c, DATA_EMPTY, 0x0c_007a)
        }
        0x0c_007a => {
            c.eax = g.u32(0x4e_0314)?;
            c.esi = c.eax;
            set_byte(g, at(c.eax, 0x29), c.ebx)?;
            g.call(c, DATA_EMPTY, 0x0c_0089)
        }
        _ => {
            c.eax = g.u32(0x51_07e8)?;
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            set_byte(g, c.eax, 0)?;
            g.set_u32(at(c.eax, 4), 0)?;
            c.ebx = pop(c, g)?;
            g.ret(c, 0)
        }
    }
}

// ---- the pool walk of 0xc01c0 and 0xc1670 ----

/// Step to the used light after index ESI of the data array at EDI. When one
/// exists, ECX is its datum, EDX its handle and ESI its index.
fn next_light(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    c.eax = at(c.esi, 1);
    test(c, c.eax);
    if sign(c) {
        return Ok(false);
    }
    c.esi = g.u32(at(c.edi, 0x38))?;
    cmp(c, c.eax, c.esi);
    if !less(c) {
        return Ok(false);
    }
    c.edx = g.u32(at(c.edi, 0x48))?;
    loop {
        c.ecx = c.eax;
        c.ecx = and(c, c.ecx, 0x1f);
        c.ebp = 1;
        c.ebp = shl(c, c.ebp, c.ecx);
        c.ecx = c.eax;
        c.ecx = sar(c, c.ecx, 5);
        let used = g.u32(at(c.edx, times(c.ecx, 4)))?;
        test(c, used & c.ebp);
        if !equal(c) {
            break;
        }
        c.eax = inc(c, c.eax);
        cmp(c, c.eax, c.esi);
        if !less(c) {
            return Ok(false);
        }
    }
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return Ok(false);
    }
    c.ecx = g.u32(at(c.edi, 0x24))?;
    c.edx = g.u32(at(c.edi, 0x44))?;
    c.ecx = imul(c, c.ecx, c.eax);
    c.ecx = add(c, c.ecx, c.edx);
    c.edx = signed_half(g, c.ecx)?;
    c.edx = shl(c, c.edx, 0x10);
    c.edx = or(c, c.edx, c.eax);
    c.esi = c.eax;
    Ok(true)
}

// ---- 0xc01c0 ----

pub(super) fn delete_all(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(LIGHTS)?;
    c.esi = or(c, c.esi, u32::MAX);
    delete_next(c, g)
}

/// Delete the next light no object owns.
fn delete_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    while next_light(c, g)? {
        cmp(c, g.u32(at(c.ecx, 0x4c))?, u32::MAX);
        if equal(c) {
            push(c, g, 1)?;
            push(c, g, c.edx)?;
            return g.call(c, DELETE, 0x0c_0228);
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn delete_all_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    delete_next(c, g)
}

// ---- 0xc1670 ----

pub(super) fn deleted_object(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(0x4e_0300)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    c.eax = c.ebx;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = times(c.eax, 3);
    c.eax = g.u32(at(c.edx, times(c.eax, 4)).wrapping_add(8))?;
    g.set_u32(at(c.esp, 8), c.eax)?;
    c.eax = g.u32(at(c.eax, 4))?;
    c.eax = shr(c, c.eax, 6);
    test8(c, c.eax & 1);
    if equal(c) {
        return release_object(c, g);
    }
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(LIGHTS)?;
    c.esi = or(c, c.esi, u32::MAX);
    push(c, g, c.ebp)?;
    delete_attached(c, g)
}

/// Delete the next light attached to the object in EBX.
fn delete_attached(c: &mut CpuAbi, g: &mut Guest) -> Step {
    while next_light(c, g)? {
        cmp(c, g.u32(at(c.ecx, 0x58))?, c.ebx);
        if equal(c) {
            push(c, g, 0)?;
            push(c, g, c.edx)?;
            return g.call(c, DELETE, 0x0c_1711);
        }
    }
    c.ebp = pop(c, g)?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    release_object(c, g)
}

/// Clear the object's "has lights" bit.
fn release_object(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 8))?;
    let flagged = g.u32(at(c.eax, 4))?;
    let cleared = and(c, flagged, !0x40);
    g.set_u32(at(c.eax, 4), cleared)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

pub(super) fn deleted_object_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    delete_attached(c, g)
}

// ---- 0xc0230 ----

pub(super) fn new_attached(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.ecx = g.u32(TAGS)?;
    c.edx = g.u32(0x4e_6948)?;
    c.eax = and(c, c.eax, 0xffff);
    push(c, g, c.ebx)?;
    c.eax = shl(c, c.eax, 4);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.ecx = g.u32(at(c.edx, 8))?;
    c.ebx = or(c, c.ebx, u32::MAX);
    cmp(c, c.ecx, 5);
    push(c, g, c.esi)?;
    c.eax = c.ebx;
    let mut cinematic = equal(c);
    if !cinematic {
        cmp(c, c.ecx, 4);
        cinematic = equal(c);
    }
    if cinematic {
        low8(&mut c.ecx, 1);
    } else {
        low8(&mut c.ecx, 0);
        logic_flags(c, 0);
    }
    cmp16(c, half(g, at(c.ebp, 0xa4))?, 2);
    let lensed = u32::from(equal(c));
    low8(&mut c.edx, lensed);
    let flags_byte = byte(g, c.ebp)?;
    test8(c, flags_byte & 1);
    if !equal(c) {
        cmp(c, g.u32(at(c.ebp, 0x94))?, c.ebx);
        if equal(c) {
            return attached_end(c, g);
        }
    }
    test8(c, c.ecx);
    if equal(c) {
        test8(c, c.edx);
        if !equal(c) {
            return attached_end(c, g);
        }
    }
    c.edx = g.u32(LIGHTS)?;
    push(c, g, c.edi)?;
    g.call(c, 0x16_b840, 0x0c_029c)
}

fn attached_pop(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = c.edi;
    c.edi = pop(c, g)?;
    attached_end(c, g)
}

fn attached_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0x14)
}

pub(super) fn new_attached_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x0c_0328 {
        c.ecx = g.u32(0x4e_0308)?;
        c.ecx = dec(c, c.ecx);
        g.set_u32(at(c.esi, 0xc), c.ecx)?;
        g.set_u32(at(c.esi, 0x10c), c.ebx)?;
        return attached_pop(c, g);
    }
    c.edi = c.eax;
    cmp(c, c.edi, c.ebx);
    if equal(c) {
        return attached_pop(c, g);
    }
    c.ecx = g.u32(at(c.edx, 0x44))?;
    c.eax = g.u32(at(c.esp, 0x14))?;
    let value = half(g, at(c.esp, 0x1c))?;
    low16(&mut c.edx, value);
    load_ss(c, g, 0, 0x45_dbc0)?;
    c.esi = c.edi;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0x110);
    c.esi = add(c, c.esi, c.ecx);
    c.ecx = g.u32(at(c.esp, 0x18))?;
    g.set_u32(at(c.esi, 4), c.eax)?;
    c.eax = g.u32(at(c.esp, 0x20))?;
    g.set_u32(at(c.esi, 0x4c), c.ecx)?;
    let value = half(g, at(c.esp, 0x24))?;
    low16(&mut c.ecx, value);
    set_half(g, at(c.esi, 2), 0)?;
    set_half(g, at(c.esi, 0x54), c.edx)?;
    g.set_u32(at(c.esi, 0x50), c.eax)?;
    g.set_u32(at(c.esi, 0x14), c.ebx)?;
    g.set_u32(at(c.esi, 8), c.ebx)?;
    set_half(g, at(c.esi, 0x56), c.ecx)?;
    g.set_u32(at(c.esi, 0x58), c.ebx)?;
    set_half(g, at(c.esi, 0x5c), c.ebx)?;
    store_ss(c, g, 0, at(c.esi, 0xd0))?;
    store_ss(c, g, 0, at(c.esi, 0xcc))?;
    let value = byte(g, c.ebp)?;
    low8(&mut c.edx, value);
    c.edx ^= 0xff;
    let bit = c.edx & 1;
    low8(&mut c.edx, bit);
    test8(c, c.edx);
    let value = c.edx & 0xff;
    low16(&mut c.eax, value);
    set_half(g, at(c.esi, 2), c.eax)?;
    let state = byte(g, at(c.esi, 2))? & 0xef;
    test8(c, state);
    set_byte(g, at(c.esi, 2), state)?;
    push(c, g, c.edi)?;
    g.set_u32(at(c.esi, 0x10), c.ebx)?;
    g.call(c, 0x0c_0c80, 0x0c_0328)
}

// ---- 0xc09c0 ----

pub(super) fn place(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    cmp(c, c.eax, 5);
    c.edx = g.u32(SCENARIO)?;
    let mut editable = equal(c);
    if !editable {
        cmp(c, c.eax, 4);
        set_byte(g, c.esp, 0)?;
        editable = equal(c);
    }
    if editable {
        set_byte(g, c.esp, 1)?;
    }
    c.eax = g.u32(at(c.edx, 0xe8))?;
    push(c, g, c.ebx)?;
    c.ebx = at(c.edx, 0xe8);
    push(c, g, c.esi)?;
    c.esi = zero(c);
    test(c, c.eax);
    if less_or_equal(c) {
        return place_end(c, g);
    }
    push(c, g, c.ebp)?;
    push(c, g, c.edi)?;
    c.edi = zero(c);
    place_from(c, g)
}

/// Create the next scenario light whose palette entry names a tag.
fn place_from(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.ecx = g.u32(at(c.edx, 0xec))?;
        c.eax = signed_half(g, at(c.ecx, c.edi))?;
        c.ecx = add(c, c.ecx, c.edi);
        cmp(c, c.eax, u32::MAX);
        if !equal(c) {
            test(c, c.eax);
            if !sign(c) {
                cmp(c, c.eax, g.u32(at(c.edx, 0xf0))?);
                if less(c) {
                    c.ebp = g.u32(at(c.edx, 0xf4))?;
                    c.eax = times(c.eax, 5);
                    c.eax = at(c.ebp, times(c.eax, 8));
                    c.eax = g.u32(at(c.eax, 4))?;
                    cmp(c, c.eax, u32::MAX);
                    if !equal(c) {
                        push(c, g, c.ecx)?;
                        c.ecx = g.u32(at(c.esp, 0x14))?;
                        push(c, g, c.ecx)?;
                        push(c, g, c.esi)?;
                        return g.call(c, 0x0c_0520, 0x0c_0a2f);
                    }
                }
            }
        }
        if !place_advance(c, g)? {
            break;
        }
    }
    place_done(c, g)
}

fn place_advance(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    c.eax = g.u32(c.ebx)?;
    c.esi = inc(c, c.esi);
    c.edi = add(c, c.edi, 0x6c);
    cmp(c, c.esi, c.eax);
    Ok(less(c))
}

fn place_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    place_end(c, g)
}

fn place_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn place_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(SCENARIO)?;
    if place_advance(c, g)? {
        place_from(c, g)
    } else {
        place_done(c, g)
    }
}

// ---- 0xc1930, 0xc1980 and 0xc19f0 ----

pub(super) fn geometry_from_definition(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.esi = c.eax;
    c.eax = zero(c);
    c.ecx = 0x1f;
    c.edi = c.edx;
    fill(c, g)?;
    c.eax = signed_half(g, at(c.esi, 4))?;
    test16(c, c.eax);
    g.set_u32(c.edx, c.eax)?;
    if equal(c) {
        c.ecx = g.u32(at(c.esi, 0x18))?;
        g.set_u32(at(c.edx, 4), c.ecx)?;
        c.eax = g.u32(at(c.esi, 0x1c))?;
        c.edi = pop(c, g)?;
        g.set_u32(at(c.edx, 8), c.eax)?;
    } else {
        c.esi = add(c, c.esi, 0x20);
        c.ecx = g.u32(c.esi)?;
        c.edx = add(c, c.edx, 4);
        g.set_u32(c.edx, c.ecx)?;
        c.eax = g.u32(at(c.esi, 4))?;
        g.set_u32(at(c.edx, 4), c.eax)?;
        c.ecx = g.u32(at(c.esi, 8))?;
        g.set_u32(at(c.edx, 8), c.ecx)?;
        c.eax = g.u32(at(c.esi, 0xc))?;
        g.set_u32(at(c.edx, 0xc), c.eax)?;
        c.ecx = g.u32(at(c.esi, 0x10))?;
        c.edi = pop(c, g)?;
        g.set_u32(at(c.edx, 0x10), c.ecx)?;
    }
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn geometry_from_scenario(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.edi)?;
    c.eax = zero(c);
    c.ecx = 0x1f;
    c.edi = c.edx;
    fill(c, g)?;
    c.eax = signed_half(g, at(c.esi, 0x3c))?;
    test16(c, c.eax);
    g.set_u32(c.edx, c.eax)?;
    c.edi = pop(c, g)?;
    if equal(c) {
        c.ecx = g.u32(at(c.esi, 0x68))?;
        g.set_u32(at(c.edx, 4), c.ecx)?;
        load_ss(c, g, 0, at(c.esi, 0x68))?;
        store_ss(c, g, 0, at(c.edx, 8))?;
        load_ss(c, g, 1, at(c.ebx, 0x1c))?;
        let zero_value = g.u32(0x45_dbd8)?;
        let args = [low_ss(c, 1).into(), zero_value.into()];
        let bits = sse_value(c, 0x0c_19ad, SseOp::Ucomiss, &args)? as u32;
        flags(c, bits, STATUS, 0);
        let ah = c.eflags & (CF | PF | AF | ZF | SF) | 2;
        c.eax = c.eax & !0xff00 | ah << 8;
        test8(c, ah & 0x44);
        if c.eflags & PF != 0 {
            let divisor = g.u32(at(c.ebx, 0x18))?;
            sse(c, 0x0c_19ba, SseOp::DivSs, 1, divisor)?;
            let source = low_ss(c, 0);
            sse(c, 0x0c_19bf, SseOp::MulSs, 1, source)?;
            store_ss(c, g, 1, at(c.edx, 8))?;
        }
    } else {
        for (field, out) in [
            (0x58, 4),
            (0x5c, 8),
            (0x60, 0xc),
            (0x64, 0x10),
            (0x68, 0x14),
        ] {
            let value = g.u32(at(c.esi, field))?;
            if out & 4 != 0 {
                c.eax = value;
            } else {
                c.ecx = value;
            }
            g.set_u32(at(c.edx, out), value)?;
        }
    }
    g.ret(c, 0)
}

pub(super) fn geometry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(LIGHTS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x110);
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 0x44))?;
    c.edx = g.u32(at(c.eax, c.ebx).wrapping_add(4))?;
    c.ecx = g.u32(TAGS)?;
    c.eax = add(c, c.eax, c.ebx);
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.ebx = g.u32(at(c.edx, c.ecx).wrapping_add(8))?;
    c.ecx = g.u32(at(c.eax, 8))?;
    cmp(c, c.ecx, u32::MAX);
    push(c, g, c.esi)?;
    if !equal(c) {
        c.edx = g.u32(SCENARIO)?;
        c.ecx = imul(c, c.ecx, 0x6c);
        c.esi = g.u32(at(c.edx, 0xec))?;
        let value = byte(g, at(c.ecx, c.esi).wrapping_add(0x3e))?;
        low8(&mut c.eax, value);
        c.ecx = add(c, c.ecx, c.esi);
        test8(c, c.eax & 1);
        if !equal(c) {
            c.edx = c.edi;
            c.esi = c.ecx;
            return g.call(c, 0x0c_1980, 0x0c_1a54);
        }
    }
    c.edx = c.edi;
    c.eax = c.ebx;
    g.call(c, 0x0c_1930, 0x0c_1a49)
}

/// Both geometry sources return here; two light types clear one extent.
pub(super) fn geometry_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(c.edi)?;
    c.eax = dec(c, c.eax);
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    let mut extent = 0xc;
    if !equal(c) {
        c.eax = sub(c, c.eax, 2);
        if !equal(c) {
            return g.ret(c, 0);
        }
        extent = 4;
    }
    c.xmm[0] = [0; 16];
    store_ss(c, g, 0, at(c.edi, extent))?;
    g.ret(c, 0)
}

// ---- 0xc2c50 ----

pub(super) fn lod_sphere(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(LIGHTS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    c.esp = sub(c, c.esp, 0x7c);
    push(c, g, c.esi)?;
    c.esi = c.ebx;
    c.esi = and(c, c.esi, 0xffff);
    c.esi = imul(c, c.esi, 0x110);
    push(c, g, c.edi)?;
    c.edi = at(c.esp, 8);
    c.eax = c.ebx;
    c.esi = add(c, c.esi, c.ecx);
    g.call(c, 0x0c_19f0, 0x0c_2c78)
}

pub(super) fn lod_sphere_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x0c_2c78 => {
            cmp16(c, half(g, at(c.esp, 8))?, 0);
            if equal(c) {
                c.ecx = at(c.esi, 0x18);
                c.eax = g.u32(c.ecx)?;
                c.edx = at(c.esi, 0x28);
                g.set_u32(c.edx, c.eax)?;
                c.eax = g.u32(at(c.ecx, 4))?;
                c.ecx = g.u32(at(c.ecx, 8))?;
                g.set_u32(at(c.edx, 4), c.eax)?;
                g.set_u32(at(c.edx, 8), c.ecx)?;
                c.edx = g.u32(at(c.esi, 0x24))?;
                c.edi = pop(c, g)?;
                g.set_u32(at(c.esi, 0x34), c.edx)?;
                return lod_end(c, g);
            }
            c.eax = at(c.esp, 8);
            push(c, g, c.eax)?;
            c.edx = c.ebx;
            g.call(c, 0x0c_35a0, 0x0c_2cae)
        }
        0x0c_2cae => {
            test8(c, c.eax);
            if !equal(c) {
                c.ecx = at(c.esi, 0x34);
                push(c, g, c.ecx)?;
                c.esi = add(c, c.esi, 0x28);
                push(c, g, c.esi)?;
                push(c, g, 8)?;
                c.edx = at(c.esp, 0x14);
                push(c, g, c.edx)?;
                return g.call(c, 0x1d_f080, 0x0c_2cc6);
            }
            c.xmm[0] = [0; 16];
            c.eax = g.u32(0x46_8788)?;
            store_ss(c, g, 0, at(c.esi, 0x34))?;
            c.ecx = g.u32(c.eax)?;
            c.esi = add(c, c.esi, 0x28);
            g.set_u32(c.esi, c.ecx)?;
            c.edx = g.u32(at(c.eax, 4))?;
            g.set_u32(at(c.esi, 4), c.edx)?;
            c.eax = g.u32(at(c.eax, 8))?;
            c.edi = pop(c, g)?;
            g.set_u32(at(c.esi, 8), c.eax)?;
            lod_end(c, g)
        }
        _ => {
            c.edi = pop(c, g)?;
            lod_end(c, g)
        }
    }
}

fn lod_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.esp = add(c, c.esp, 0x7c);
    g.ret(c, 0)
}

// ---- 0xc38e0 ----

pub(super) fn index_from_name(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = or(c, c.eax, u32::MAX);
    test16(c, c.ebx);
    if sign(c) {
        return g.ret(c, 0);
    }
    cmp16(c, c.ebx, sim_objects::object_names::limit());
    if !less(c) {
        return g.ret(c, 0);
    }
    push(c, g, c.esi)?;
    c.esi = g.u32(LIGHTS)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(SCENARIO)?;
    c.eax = or(c, c.eax, u32::MAX);
    push(c, g, c.ebp)?;
    next_named(c, g)
}

fn next_named(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = at(c.eax, 1);
    c.ecx = c.esi;
    g.call(c, 0x16_bc00, 0x0c_390b)
}

pub(super) fn index_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        c.ebp = pop(c, g)?;
        c.edi = pop(c, g)?;
        c.eax = or(c, c.eax, u32::MAX);
        c.esi = pop(c, g)?;
        return g.ret(c, 0);
    }
    c.ecx = g.u32(at(c.esi, 0x24))?;
    c.edx = g.u32(at(c.esi, 0x44))?;
    c.ecx = imul(c, c.ecx, c.eax);
    c.ecx = add(c, c.ecx, c.edx);
    c.edx = signed_half(g, c.ecx)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    c.edx = shl(c, c.edx, 0x10);
    c.edx = or(c, c.edx, c.eax);
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return next_named(c, g);
    }
    c.ebp = g.u32(at(c.edi, 0xec))?;
    c.ecx = imul(c, c.ecx, 0x6c);
    cmp16(c, half(g, at(c.ecx, c.ebp).wrapping_add(2))?, c.ebx);
    if !equal(c) {
        return next_named(c, g);
    }
    c.ebp = pop(c, g)?;
    c.edi = pop(c, g)?;
    c.eax = c.edx;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}
