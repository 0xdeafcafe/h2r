//! `0x179880`: place the event's lens flares, light volumes and decals at
//! the part's locations.

use runtime::{CpuAbi, Guest, TransferAbi};

use super::cpu::*;
use super::math::*;

const TAGS: u32 = 0x4e_3b44;
const ONE: u32 = 0x45_dbc0;
const ONE_BITS: u32 = 0x3f80_0000;

const LENS: u32 = 0x6c65_6e73;
const LIGHT_VOLUME: u32 = 0x4d47_5332;
const DETAIL: u32 = 0x7464_746c;

const NEXT_LOCATION: u32 = 0x17_ae50;
const RECORD_LOOP: u32 = 0x17_98d6;

/// `0x179880(stack: effect, user)`: walk the part's records; `ret 8`.
pub(super) fn placements(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x94);
    c.ecx = g.u32(TAGS)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x9c))?;
    c.eax = g.u32(at(c.ebp, 4))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = sx16(u32::from(g.u16(at(c.ebp, 0x5c))?));
    c.edi = imul(c, c.edi, 0x38);
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.ecx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.edx = g.u32(at(c.ecx, 0x18))?;
    c.eax = g.u32(at(c.edi, c.edx).wrapping_add(0x18))?;
    c.edi = add(c, c.edi, c.edx);
    c.esi = zero(c);
    cmp(c, c.eax, c.esi);
    g.set_u32(at(c.esp, 0x58), c.ecx)?;
    g.set_u32(at(c.esp, 0x68), c.edi)?;
    g.set_u32(at(c.esp, 0x20), c.esi)?;
    g.set_u32(at(c.esp, 0x50), c.esi)?;
    if less_or_equal(c) {
        return leave(c, g);
    }
    push(c, g, c.ebx)?;
    g.set_u32(at(c.esp, 0x20), c.esi)?;
    records(c, g)
}

/// From `0x1798e0`: each record.
fn records(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let mut skipped = 0u16;
    loop {
        if let Some(step) = record(c, g)? {
            return Ok(step);
        }
        if !next_record(c, g)? {
            return done_records(c, g);
        }
        // A 32-bit count of unwanted records can run for a long time.
        skipped = skipped.wrapping_add(1);
        if skipped == 0 {
            return Ok(TransferAbi::resume(RECORD_LOOP));
        }
        c.ecx = g.u32(at(c.esp, 0x5c))?;
    }
}

/// From `0x179e49`: whether another record follows.
fn next_record(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(at(c.esp, 0x54))?;
    c.edx = g.u32(at(c.esp, 0x20))?;
    c.ecx = g.u32(at(c.edi, 0x18))?;
    c.eax = inc(c, c.eax);
    c.edx = add(c, c.edx, 0x38);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0x54), c.eax)?;
    g.set_u32(at(c.esp, 0x20), c.edx)?;
    Ok(less(c))
}

/// Start on a record's locations, or `None` when it places nothing here.
fn record(c: &mut CpuAbi, g: &mut Guest) -> Fault<Option<TransferAbi>> {
    c.eax = g.u32(at(c.esp, 0x20))?;
    c.ebx = g.u32(at(c.edi, 0x1c))?;
    c.ebx = add(c, c.ebx, c.eax);
    c.eax = g.u32(at(c.ebx, 0xc))?;
    let wanted = [LENS, LIGHT_VOLUME, DETAIL].into_iter().any(|group| {
        cmp(c, c.eax, group);
        equal(c)
    });
    if !wanted {
        return Ok(None);
    }
    let tag = g.u32(at(c.ebx, 0x10))?;
    cmp(c, tag, u32::MAX);
    if equal(c) {
        return Ok(None);
    }
    let location = g.u16(at(c.ebx, 4))?;
    set_low16(&mut c.eax, u32::from(location));
    test16(c, location);
    if less(c) {
        return Ok(None);
    }
    c.edx = g.u32(at(c.ecx, 0xc))?;
    c.eax = sx16(u32::from(location));
    cmp(c, c.eax, c.edx);
    if !less(c) {
        return Ok(None);
    }
    c.edx = g.u32(at(c.ebp, c.eax.wrapping_mul(4)).wrapping_add(0x7c))?;
    c.eax = g.u32(at(c.ebp, 0x58))?;
    cmp(c, c.eax, u32::MAX);
    g.set_u32(at(c.esp, 0x50), c.edx)?;
    if !equal(c) {
        let viewer = g.u32(0x4b_9ed8)?;
        cmp(c, viewer, c.eax);
        if equal(c) {
            return g.call(c, 0x15_5760, 0x17_9947).map(Some);
        }
    }
    g.set_u32(at(c.esp, 0x34), 2)?;
    first_location(c, g).map(Some)
}

fn first_location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x34))?;
    push(c, g, c.eax)?;
    c.ecx = at(c.esp, 0x54);
    push(c, g, c.ecx)?;
    push(c, g, c.ebp)?;
    g.call(c, NEXT_LOCATION, 0x17_996b)
}

/// Copy three words to the stack slots from `to`, through `ecx` and `edx`.
fn location_vectors(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = at(c.eax, 0x30);
    c.ecx = g.u32(c.edx)?;
    g.set_u32(at(c.esp, 0x38), c.ecx)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.esp, 0x3c), c.ecx)?;
    g.set_u32(at(c.esp, 0x40), c.edx)?;
    movss(c, g, 0, ONE)?;
    c.ecx = at(c.eax, 0xc);
    c.edx = g.u32(c.ecx)?;
    g.set_u32(at(c.esp, 0x14), c.edx)?;
    c.edx = g.u32(at(c.ecx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0x18), c.edx)?;
    g.set_u32(at(c.esp, 0x1c), c.ecx)?;
    c.edx = at(c.eax, 0x24);
    c.ecx = g.u32(c.edx)?;
    g.set_u32(at(c.esp, 0x28), c.ecx)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.esp, 0x2c), c.ecx)?;
    c.ecx = g.u32(0x46_86cc)?;
    c.ecx = add(c, c.ecx, 4);
    g.set_u32(at(c.esp, 0x30), c.edx)?;
    c.edx = g.u32(c.ecx)?;
    g.set_u32(at(c.esp, 0x44), c.edx)?;
    c.edx = g.u32(at(c.ecx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0x4c), c.ecx)?;
    let scaled = g.u8(at(c.ebx, 0x30))? & 0x20;
    test8(c, scaled);
    store_ss(c, g, at(c.esp, 0x10), 0)?;
    g.set_u32(at(c.esp, 0x48), c.edx)?;
    if scaled != 0 {
        movss(c, g, 1, at(c.ebp, 0x6c))?;
        store_ss(c, g, at(c.esp, 0x10), 1)?;
    }
    let scaled = g.u8(at(c.ebx, 0x34))? & 0x20;
    test8(c, scaled);
    if scaled != 0 {
        movss(c, g, 1, at(c.ebp, 0x70))?;
        mul_m(c, g, 1, at(c.esp, 0x10))?;
        store_ss(c, g, at(c.esp, 0x10), 1)?;
    }
    Ok(())
}

/// From `0x179973`, with `eax` the location.
fn location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    location_vectors(c, g)?;
    let node = g.u16(at(c.eax, 2))?;
    c.eax = sx16(u32::from(node));
    cmp16(c, node, 0xffff);
    if !equal(c) {
        c.ecx = at(c.esp, 0x70);
        c.edx = c.ebp;
        return g.call(c, 0x17_aec0, 0x17_9a24);
    }
    place(c, g)
}

/// From `0x179a24`: the location through the node matrix at `[esp + 0x70]`.
fn transform(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    movss(c, g, 1, at(c.esp, 0x70))?;
    let v = g.u32(ONE)?;
    ucomiss(c, 1, v)?;
    movss(c, g, 2, at(c.esp, 0x38))?;
    movss(c, g, 5, at(c.esp, 0x3c))?;
    movss(c, g, 3, at(c.esp, 0x40))?;
    lahf(c);
    test8(c, (c.eax >> 8) as u8 & 0x44);
    movaps(c, 0, 2);
    movaps(c, 4, 5);
    if parity(c) {
        movaps(c, 0, 1);
        movaps(c, 4, 1);
        mul(c, 0, 2)?;
        mul(c, 4, 5)?;
        mul(c, 3, 1)?;
    }
    movss(c, g, 5, at(c.esp, 0x8c))?;
    movss(c, g, 1, at(c.esp, 0x80))?;
    movaps(c, 2, 5);
    mul(c, 2, 3)?;
    mul(c, 1, 4)?;
    add_ss(c, 2, 1)?;
    movss(c, g, 1, at(c.esp, 0x74))?;
    movaps(c, 6, 1);
    mul(c, 6, 0)?;
    add_ss(c, 2, 6)?;
    add_m(c, g, 2, at(c.esp, 0x98))?;
    movss(c, g, 6, at(c.esp, 0x90))?;
    mul(c, 6, 3)?;
    store_ss(c, g, at(c.esp, 0x38), 2)?;
    movss(c, g, 2, at(c.esp, 0x84))?;
    mul(c, 2, 4)?;
    add_ss(c, 6, 2)?;
    movss(c, g, 2, at(c.esp, 0x78))?;
    movaps(c, 7, 2);
    mul(c, 7, 0)?;
    add_ss(c, 6, 7)?;
    add_m(c, g, 6, at(c.esp, 0x9c))?;
    store_ss(c, g, at(c.esp, 0x3c), 6)?;
    movss(c, g, 6, at(c.esp, 0x94))?;
    mul(c, 6, 3)?;
    movss(c, g, 3, at(c.esp, 0x88))?;
    movaps(c, 7, 3);
    mul(c, 7, 4)?;
    movss(c, g, 4, at(c.esp, 0x7c))?;
    add_ss(c, 6, 7)?;
    movaps(c, 7, 4);
    mul(c, 7, 0)?;
    movss(c, g, 0, at(c.esp, 0x14))?;
    add_ss(c, 6, 7)?;
    add_m(c, g, 6, at(c.esp, 0xa0))?;
    store_ss(c, g, at(c.esp, 0x40), 6)?;
    movss(c, g, 6, at(c.esp, 0x18))?;
    store_ss(c, g, at(c.esp, 0x58), 6)?;
    mul_m(c, g, 6, at(c.esp, 0x80))?;
    store_ss(c, g, at(c.esp, 0x64), 0)?;
    movss(c, g, 0, at(c.esp, 0x1c))?;
    movaps(c, 7, 0);
    mul(c, 7, 5)?;
    add_ss(c, 7, 6)?;
    movaps(c, 5, 1);
    mul_m(c, g, 5, at(c.esp, 0x14))?;
    mul_m(c, g, 1, at(c.esp, 0x28))?;
    add_ss(c, 7, 5)?;
    movss(c, g, 5, at(c.esp, 0x18))?;
    mul_m(c, g, 5, at(c.esp, 0x84))?;
    movaps(c, 6, 0);
    mul_m(c, g, 6, at(c.esp, 0x90))?;
    mul_m(c, g, 0, at(c.esp, 0x94))?;
    add_ss(c, 6, 5)?;
    movss(c, g, 5, at(c.esp, 0x64))?;
    store_ss(c, g, at(c.esp, 0x14), 7)?;
    movaps(c, 7, 2);
    mul(c, 7, 5)?;
    add_ss(c, 6, 7)?;
    store_ss(c, g, at(c.esp, 0x18), 6)?;
    movaps(c, 6, 3);
    mul_m(c, g, 6, at(c.esp, 0x58))?;
    add_ss(c, 0, 6)?;
    movaps(c, 6, 4);
    mul(c, 6, 5)?;
    movss(c, g, 5, at(c.esp, 0x2c))?;
    add_ss(c, 0, 6)?;
    store_ss(c, g, at(c.esp, 0x1c), 0)?;
    movss(c, g, 0, at(c.esp, 0x28))?;
    store_ss(c, g, at(c.esp, 0x60), 0)?;
    movss(c, g, 0, at(c.esp, 0x30))?;
    store_ss(c, g, at(c.esp, 0x68), 5)?;
    mul_m(c, g, 5, at(c.esp, 0x80))?;
    movaps(c, 6, 0);
    mul_m(c, g, 6, at(c.esp, 0x8c))?;
    add_ss(c, 6, 5)?;
    add_ss(c, 6, 1)?;
    movss(c, g, 1, at(c.esp, 0x2c))?;
    movaps(c, 5, 0);
    mul_m(c, g, 5, at(c.esp, 0x90))?;
    store_ss(c, g, at(c.esp, 0x28), 6)?;
    mul_m(c, g, 1, at(c.esp, 0x84))?;
    mul_m(c, g, 0, at(c.esp, 0x94))?;
    mul_m(c, g, 3, at(c.esp, 0x68))?;
    add_ss(c, 5, 1)?;
    movss(c, g, 1, at(c.esp, 0x60))?;
    add_ss(c, 0, 3)?;
    mul(c, 4, 1)?;
    add_ss(c, 0, 4)?;
    mul(c, 2, 1)?;
    add_ss(c, 5, 2)?;
    store_ss(c, g, at(c.esp, 0x30), 0)?;
    movss(c, g, 0, 0x45_dbc0)?;
    store_ss(c, g, at(c.esp, 0x2c), 5)?;
    Ok(())
}

/// From `0x179c66`: place by the record's tag group.
fn place(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.ebx, 0xc))?;
    cmp(c, c.eax, LENS);
    if equal(c) {
        return lens(c, g);
    }
    cmp(c, c.eax, LIGHT_VOLUME);
    if equal(c) {
        return light_volume(c, g);
    }
    cmp(c, c.eax, DETAIL);
    if !equal(c) {
        return next_location(c, g);
    }
    detail(c, g)
}

/// Whether the effect has a duration, as `ucomiss; lahf; test ah, 0x44`.
fn has_duration(c: &mut CpuAbi, g: &Guest) -> Fault<bool> {
    movss(c, g, 1, at(c.ebp, 0x64))?;
    clear(c, 2);
    ucomiss(c, 1, 0)?;
    lahf(c);
    test8(c, (c.eax >> 8) as u8 & 0x44);
    Ok(parity(c))
}

/// Clamp `xmm1` to `[0, xmm0]`, with `xmm2` zero.
fn clamp(c: &mut CpuAbi) -> Fault {
    comiss(c, 2, low_ss(c, 1))?;
    if above(c) {
        movaps(c, 1, 2);
        return Ok(());
    }
    comiss(c, 1, low_ss(c, 0))?;
    if above(c) {
        movaps(c, 1, 0);
    }
    Ok(())
}

/// A lens flare, at most 64 of them; it fades with the effect's age by the
/// flare's own curve.
fn lens(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.esi, 0x40);
    if !less(c) {
        return next_location(c, g);
    }
    if !has_duration(c, g)? {
        return lens_add(c, g);
    }
    c.edx = g.u32(at(c.ebx, 0x10))?;
    movss(c, g, 3, at(c.ebp, 0x60))?;
    c.eax = g.u32(TAGS)?;
    c.edx = and(c, c.edx, 0xffff);
    divss(c, 3, low_ss(c, 1))?;
    c.edx = shl(c, c.edx, 4);
    c.eax = g.u32(at(c.edx, c.eax).wrapping_add(8))?;
    movaps(c, 1, 0);
    sub_ss(c, 1, 3)?;
    clamp(c)?;
    let curve = g.u16(at(c.eax, 0x3c))?;
    set_low16(&mut c.eax, u32::from(curve));
    sub_ss(c, 0, 1)?;
    g.call(c, 0x17_ca10, 0x17_9cd2)
}

fn lens_add(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 0x10))?;
    push(c, g, ONE_BITS)?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0xb4))?;
    push(c, g, ONE_BITS)?;
    c.edx = at(c.ebp, 0x24);
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x48);
    push(c, g, c.eax)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.ebp, 0x48))?;
    c.ecx = and(c, c.ecx, 0xffff);
    push(c, g, c.ecx)?;
    push(c, g, 1)?;
    g.call(c, 0x03_e9c0, 0x17_9d1b)
}

fn light_volume(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if has_duration(c, g)? {
        fade_color(c, g)?;
    }
    c.edx = g.u32(at(c.esp, 0x10))?;
    c.ecx = g.u32(at(c.ebx, 0x10))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(at(c.ebp, 0x48))?;
    c.eax = at(c.esp, 0x18);
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    c.edx = at(c.esp, 0x54);
    c.eax = at(c.esp, 0x38);
    c.ecx = at(c.esp, 0x48);
    g.call(c, 0x04_2850, 0x17_9deb)
}

/// Scale the colour at `[esp + 0x44]` by the life left, unless the volume
/// opts out.
fn fade_color(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = g.u32(at(c.ebx, 0x10))?;
    c.eax = g.u32(TAGS)?;
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.eax = g.u32(at(c.edx, c.eax).wrapping_add(8))?;
    c.ecx = g.u32(at(c.eax, 8))?;
    test(c, c.ecx);
    if less_or_equal(c) {
        return Ok(());
    }
    c.ecx = g.u32(at(c.eax, 0xc))?;
    let fixed = g.u8(c.ecx)? & 0x10;
    test8(c, fixed);
    if fixed != 0 {
        return Ok(());
    }
    movss(c, g, 3, at(c.ebp, 0x60))?;
    divss(c, 3, low_ss(c, 1))?;
    movaps(c, 1, 0);
    sub_ss(c, 1, 3)?;
    clamp(c)?;
    movaps(c, 2, 1);
    mul_m(c, g, 2, at(c.esp, 0x44))?;
    store_ss(c, g, at(c.esp, 0x44), 2)?;
    movaps(c, 2, 1);
    mul_m(c, g, 2, at(c.esp, 0x48))?;
    mul_m(c, g, 1, at(c.esp, 0x4c))?;
    store_ss(c, g, at(c.esp, 0x48), 2)?;
    store_ss(c, g, at(c.esp, 0x4c), 1)
}

fn detail(c: &mut CpuAbi, g: &mut Guest) -> Step {
    movss(c, g, 3, at(c.ebp, 0x64))?;
    clear(c, 2);
    comiss(c, 3, low_ss(c, 2))?;
    movaps(c, 1, 0);
    if above(c) {
        movss(c, g, 3, at(c.ebp, 0x60))?;
        let v = g.u32(at(c.ebp, 0x64))?;
        divss(c, 3, v)?;
        sub_ss(c, 1, 3)?;
        clamp(c)?;
    }
    c.eax = g.u32(at(c.ebp, 0x48))?;
    c.ecx = g.u32(at(c.ebx, 0x10))?;
    push(c, g, c.eax)?;
    push(c, g, c.ecx)?;
    g.call(c, 0x0c_40f0, 0x17_9e31)
}

/// From `0x179e31`.
fn next_location(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x34))?;
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x54);
    push(c, g, c.eax)?;
    push(c, g, c.ebp)?;
    g.call(c, NEXT_LOCATION, 0x17_9e41)
}

pub(super) fn placements_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x17_9947 => {
            test(c, c.eax);
            g.set_u32(at(c.esp, 0x34), 1)?;
            if !equal(c) {
                g.set_u32(at(c.esp, 0x34), 2)?;
            }
            first_location(c, g)
        }
        0x17_996b => {
            test(c, c.eax);
            if !equal(c) {
                return location(c, g);
            }
            after_record(c, g)
        }
        0x17_9a24 => {
            transform(c, g)?;
            place(c, g)
        }
        0x17_9cd2 => {
            movss(c, g, 1, ONE)?;
            sub_ss(c, 1, 0)?;
            mul_m(c, g, 1, at(c.esp, 0x10))?;
            store_ss(c, g, at(c.esp, 0x10), 1)?;
            lens_add(c, g)
        }
        0x17_9d1b => {
            c.ecx = g.u32(at(c.ebx, 0x10))?;
            c.edi = at(c.esp, 0x34);
            push(c, g, c.eax)?;
            g.call(c, 0x02_dba0, 0x17_9d28)
        }
        0x17_9d28 => {
            c.eax = g.u32(at(c.esp, 0x24))?;
            c.edi = g.u32(at(c.esp, 0x6c))?;
            c.eax = inc(c, c.eax);
            g.set_u32(at(c.esp, 0x24), c.eax)?;
            c.esi = c.eax;
            next_location(c, g)
        }
        0x17_9deb | 0x17_9e31 => next_location(c, g),
        0x17_9e41 => {
            test(c, c.eax);
            if !equal(c) {
                return location(c, g);
            }
            after_record(c, g)
        }
        RECORD_LOOP => {
            c.ecx = g.u32(at(c.esp, 0x5c))?;
            records(c, g)
        }
        _ => unreachable!("no effect resume at {pc:#x}"),
    }
}

fn after_record(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if !next_record(c, g)? {
        return done_records(c, g);
    }
    c.ecx = g.u32(at(c.esp, 0x5c))?;
    records(c, g)
}

fn done_records(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = pop(c, g)?;
    leave(c, g)
}

fn leave(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x94);
    g.ret(c, 8)
}
