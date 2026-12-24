//! The vertex shader walks: the per-pass animation records of a shader and its
//! packed colour constants.

use super::*;

// ---- 0x18a90 ----

pub(super) fn pass_animations(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xc);
    c.eax = g.u32(at(c.esp, 0x10))?;
    c.eax = half(g, c.eax)?;
    c.edx = g.u32(at(c.ebx, 0x20))?;
    c.edx = g.u32(at(c.edx, 0xc))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.eax = shr(c, c.eax, 9);
    test(c, c.eax);
    let empty = less_or_equal(c);
    push(c, g, c.ebp)?;
    c.ebp = at(c.edx, times(c.ecx, 4));
    g.set_u32(at(c.esp, 4), 0)?;
    if empty {
        return animations_return(c, g);
    }
    c.edx = g.u32(0x4e_3b44)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    animation_entry(c, g)
}

fn animation_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        if let Some(transfer) = animation_record(c, g)? {
            return Ok(transfer);
        }
        if !next_record(c, g)? {
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            return animations_return(c, g);
        }
    }
}

fn animation_record(c: &mut CpuAbi, g: &mut Guest) -> Fault<Option<TransferAbi>> {
    low8(&mut c.eax, byte(g, c.ebp)?);
    cmp8(c, c.eax, 0xff);
    if !equal(c) {
        c.ecx = byte(g, at(c.ebp, 2))?;
        c.eax = c.eax as u8 as i8 as u32;
        c.ecx = shl(c, c.ecx, 6);
        c.eax = shl(c, c.eax, 6);
        c.edi = at(c.ecx, c.ebx).wrapping_add(0x1320);
        c.esi = at(c.eax, c.ebx).wrapping_add(0x320);
        c.ecx = 0x10;
        copy(c, g)?;
        let flags = byte(g, at(c.ebp, 3))?;
        test8(c, flags & 2);
        if !equal(c) {
            blend_frame(c, g)?;
        }
        mark_slot(c, g)?;
        return Ok(None);
    }
    low8(&mut c.eax, byte(g, at(c.ebp, 1))?);
    test8(c, c.eax);
    if equal(c) {
        c.ecx = byte(g, at(c.ebp, 2))?;
        c.ecx = shl(c, c.ecx, 6);
        g.set_u32(at(c.ecx, c.ebx).wrapping_add(0x1320), u32::MAX)?;
        return Ok(None);
    }
    cmp8(c, c.eax, 0xb);
    if equal(c) {
        damage_record(c, g)?;
        return Ok(None);
    }
    c.ecx = byte(g, at(c.ebp, 2))?;
    c.ecx = shl(c, c.ecx, 6);
    g.set_u32(at(c.ecx, c.ebx).wrapping_add(0x1320), u32::MAX)?;
    c.ecx = byte(g, at(c.ebp, 2))?;
    c.edx = c.ecx;
    c.edx = shl(c, c.edx, 6);
    c.eax = at(c.edx, c.ebx);
    c.edx = at(c.eax, 0x132c);
    push(c, g, c.edx)?;
    c.eax = add(c, c.eax, 0x1328);
    push(c, g, c.eax)?;
    c.eax = byte(g, at(c.ebp, 1))? as u8 as i8 as u32;
    push(c, g, c.ecx)?;
    push(c, g, c.ebx)?;
    g.call(c, 0x01_9530, 0x01_8bf3).map(Some)
}

/// `rep movsd`, leaving ESI, EDI and ECX where a fault stopped it.
fn copy(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    while c.ecx != 0 {
        let value = g.u32(c.esi)?;
        g.set_u32(c.edi, value)?;
        let step = if c.eflags & DF == 0 {
            4
        } else {
            4u32.wrapping_neg()
        };
        c.esi = c.esi.wrapping_add(step);
        c.edi = c.edi.wrapping_add(step);
        c.ecx -= 1;
    }
    Ok(())
}

/// Overlay the frame pair of the bitmap an animation record names.
fn blend_frame(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.eax = byte(g, c.ebp)? as u8 as i8 as u32;
    c.eax = shl(c, c.eax, 6);
    c.ecx = at(c.eax, c.ebx);
    c.eax = g.u32(at(c.ecx, 0x320))?;
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return Ok(());
    }
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.esi = g.u32(at(c.eax, c.edx).wrapping_add(8))?;
    let frames = g.u32(at(c.esi, 0x44))?;
    sse(c, 0x01_8b2c, SseOp::Cvtsi2ss, 0, frames)?;
    let time = g.u32(at(c.ecx, 0x338))?;
    comiss(c, 0x01_8b31, 0, time)?;
    if !above(c) {
        return Ok(());
    }
    load_ss(c, g, 0, at(c.ecx, 0x338))?;
    store_ss(c, g, 0, at(c.esp, 0x10))?;
    load_ss(c, g, 0, at(c.esp, 0x10))?;
    floor_eax(c, g, [0x01_8b52, 0x01_8b56, 0x01_8b5a, 0x01_8b5f])?;
    c.eax = imul(c, c.eax, 0x74);
    c.edi = g.u32(at(c.esi, 0x48))?;
    low8(&mut c.ecx, byte(g, at(c.eax, c.edi).wrapping_add(0xe))?);
    c.eax = add(c, c.eax, c.edi);
    test8(c, c.ecx & 0x10);
    if equal(c) {
        return Ok(());
    }
    c.esi = byte(g, c.ebp)? as u8 as i8 as u32;
    c.ecx = signed_half(g, at(c.eax, 4))?;
    c.esi = shl(c, c.esi, 6);
    g.set_u32(at(c.esi, c.ebx).wrapping_add(0x328), c.ecx)?;
    c.ecx = byte(g, c.ebp)? as u8 as i8 as u32;
    c.eax = signed_half(g, at(c.eax, 6))?;
    c.ecx = shl(c, c.ecx, 6);
    g.set_u32(at(c.ecx, c.ebx).wrapping_add(0x32c), c.eax)
}

fn mark_slot(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    low8(&mut c.ecx, byte(g, at(c.ebp, 2))?);
    c.eax = 1;
    c.eax = shl(c, c.eax, c.ecx & 0xff);
    or_memory(c, g, at(c.ebx, 0x1420), c.eax)
}

/// Animation source 0xb: the frame of the damaged object's bitmap, with its
/// duration as the log of its larger side.
fn damage_record(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    if !damage_frame(c, g)? {
        c.ecx = byte(g, at(c.ebp, 2))?;
        c.eax = g.u32(0x48_5a80)?;
        c.eax = g.u32(at(c.eax, 0x64))?;
        c.ecx = shl(c, c.ecx, 6);
        g.set_u32(at(c.ecx, c.ebx).wrapping_add(0x1320), c.eax)?;
    }
    Ok(())
}

/// False when there is no damaged object to take the bitmap from.
fn damage_frame(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = g.u32(0x4e_0344)?;
    test(c, c.eax);
    if equal(c) {
        return Ok(false);
    }
    c.ecx = g.u32(at(c.eax, 0x80))?;
    test(c, c.ecx);
    if less_or_equal(c) {
        return Ok(false);
    }
    c.ecx = g.u32(0x4e_0348)?;
    test(c, c.ecx);
    if equal(c) {
        return Ok(false);
    }
    c.esi = g.u32(at(c.eax, 0x84))?;
    let tag = g.u32(at(c.esi, 0x1c))?;
    cmp(c, tag, u32::MAX);
    if equal(c) {
        return Ok(false);
    }
    c.eax = g.u32(at(c.esi, 4))?;
    let owner = g.u32(at(c.ecx, 8))?;
    cmp(c, c.eax, owner);
    if !equal(c) {
        return Ok(false);
    }
    c.ecx = g.u32(0x48_5a60)?;
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return Ok(false);
    }
    c.eax = byte(g, at(c.ebp, 2))?;
    c.eax = shl(c, c.eax, 6);
    c.edi = g.u32(at(c.eax, c.ebx).wrapping_add(0x1320))?;
    c.eax = add(c, c.eax, c.ebx);
    let tag = g.u32(at(c.esi, 0x1c))?;
    cmp(c, c.edi, tag);
    if equal(c) {
        load_ss(c, g, 1, at(c.eax, 0x1338))?;
        sse(c, 0x01_8c6f, SseOp::Cvtsi2ss, 0, c.ecx)?;
        let frame = low_ss(c, 0).into();
        let held = u128::from_le_bytes(c.xmm[1]);
        let bits = sse_value(c, 0x01_8c73, SseOp::Ucomiss, &[held, frame])? as u32;
        flags(c, bits, STATUS, 0);
        // `lahf`, `test ah, 0x44`, `jnp`: an ordered equal keeps the frame.
        let ah = c.eflags & 0xd5 | 2;
        c.eax = c.eax & !0xff00 | ah << 8;
        test8(c, ah & 0x44);
        if c.eflags & PF == 0 {
            mark_slot(c, g)?;
            return Ok(true);
        }
    }
    c.eax = g.u32(at(c.esi, 0x1c))?;
    c.ecx = imul(c, c.ecx, 0x74);
    load_ss(c, g, 0, 0x45_dbd4)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = g.u32(at(c.eax, c.edx).wrapping_add(8))?;
    c.edi = g.u32(at(c.eax, 0x48))?;
    c.eax = byte(g, at(c.ebp, 2))?;
    c.eax = shl(c, c.eax, 6);
    store_ss(c, g, 0, at(c.eax, c.ebx).wrapping_add(0x1330))?;
    c.eax = byte(g, at(c.ebp, 2))?;
    c.esi = g.u32(at(c.esi, 0x1c))?;
    c.eax = shl(c, c.eax, 6);
    g.set_u32(at(c.eax, c.ebx).wrapping_add(0x1320), c.esi)?;
    c.eax = byte(g, at(c.ebp, 2))?;
    let frame = g.u32(0x48_5a60)?;
    sse(c, 0x01_8cc2, SseOp::Cvtsi2ss, 0, frame)?;
    c.eax = shl(c, c.eax, 6);
    store_ss(c, g, 0, at(c.eax, c.ebx).wrapping_add(0x1338))?;
    c.ecx = add(c, c.ecx, c.edi);
    c.eax = zero(c);
    low16(&mut c.eax, half(g, at(c.ecx, 4))?);
    let value = half(g, at(c.ecx, 6))?;
    low16(&mut c.ecx, value);
    cmp16(c, c.eax, c.ecx);
    if less_or_equal(c) {
        c.eax = c.ecx;
    }
    c.ecx = c.eax as u16 as i16 as u32;
    g.set_u32(at(c.esp, 0x14), c.ecx)?;
    c.eax = byte(g, at(c.ebp, 2))?;
    x87(c, g, 0x01_8cf3, Some(at(c.esp, 0x14)))?;
    x87(c, g, 0x01_8cf7, None)?;
    c.eax = shl(c, c.eax, 6);
    x87(c, g, 0x01_8cfc, None)?;
    x87(c, g, 0x01_8cfe, None)?;
    x87(c, g, 0x01_8d00, Some(0x44_a04c))?;
    x87(c, g, 0x01_8d06, Some(at(c.eax, c.ebx).wrapping_add(0x1334)))?;
    mark_slot(c, g)?;
    Ok(true)
}

/// True while the pass has records left.
fn next_record(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.ecx = g.u32(at(c.esp, 0x1c))?;
    c.ecx = half(g, c.ecx)?;
    c.eax = g.u32(at(c.esp, 0xc))?;
    c.ebp = add(c, c.ebp, 4);
    c.eax = inc(c, c.eax);
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    Ok(less(c))
}

fn animations_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0xc);
    g.ret(c, 4)
}

pub(super) fn animations_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc != 0x01_8bf3 {
        return no_resume(pc, c, g);
    }
    c.edx = g.u32(0x4e_3b44)?;
    if next_record(c, g)? {
        return animation_entry(c, g);
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    animations_return(c, g)
}

// ---- 0x19ca0 ----

pub(super) fn colours(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x28);
    c.eax = g.u32(at(c.esp, 0x2c))?;
    c.eax = half(g, c.eax)?;
    c.edx = g.u32(at(c.esi, 0x20))?;
    c.xmm[6] = [0; 16];
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0x1ff);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.edx, 0x3c))?;
    c.ebx = at(c.edi, times(c.ecx, 4));
    c.ecx = g.u32(at(c.esi, 0x24))?;
    let mode = half(g, at(c.ecx, 0xf6))?;
    low16(&mut c.ecx, mode);
    c.eax = shr(c, c.eax, 9);
    test8(c, (c.ecx >> 8) & 0xfe);
    let shaded = !equal(c);
    for offset in [0x14, 0x18, 0x1c, 0x20] {
        store_ss(c, g, 6, at(c.esp, offset))?;
    }
    g.set_u32(at(c.esp, 0xc), 0)?;
    if shaded {
        c.edx = g.u32(at(c.edx, 0x24))?;
        c.ecx = and(c, c.ecx, 0x1ff);
        test(c, c.eax);
        let empty = less_or_equal(c);
        c.ecx = at(c.edx, times(c.ecx, 4));
        g.set_u32(at(c.esp, 0x10), c.ecx)?;
        if empty {
            return colours_return(c, g);
        }
    } else {
        test(c, c.eax);
        if less_or_equal(c) {
            return colours_return(c, g);
        }
    }
    load_ss(c, g, 3, 0x45_dbc0)?;
    load_ss(c, g, 5, 0x45_dbbc)?;
    if shaded {
        shaded_colour(c, g)
    } else {
        evaluate_colour(c, g, 0x01_9d38)
    }
}

/// One element of the pass-limited walk, from 0x19f40.
fn shaded_colour(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        c.eax = half(g, c.ebx)?;
        c.ecx = g.u32(at(c.esp, 0x10))?;
        c.edx = c.eax;
        c.edx = and(c, c.edx, 7);
        c.ecx = at(c.ecx, times(c.edx, 4));
        let limit = half(g, c.ecx)?;
        low16(&mut c.ecx, limit);
        cmp16(c, c.ecx, 0xffff);
        if equal(c) {
            return evaluate_colour(c, g, 0x01_9f98);
        }
        c.edx = c.ecx as u16 as i16 as u32;
        c.ecx = g.u32(at(c.esi, times(c.edx, 4)).wrapping_add(0x300))?;
        c.eax = shr(c, c.eax, 3);
        c.eax = and(c, c.eax, 7);
        cmp(c, c.eax, c.ecx);
        if equal(c) {
            return evaluate_colour(c, g, 0x01_9f98);
        }
        if !next_colour(c, g)? {
            return colours_return(c, g);
        }
    }
}

fn evaluate_colour(c: &mut CpuAbi, g: &mut Guest, resume: u32) -> Step {
    c.eax = byte(g, at(c.ebx, 2))?;
    c.ecx = byte(g, at(c.ebx, 3))?;
    c.edi = c.eax;
    c.eax = shr(c, c.eax, 3);
    c.eax = and(c, c.eax, 7);
    push(c, g, c.eax)?;
    c.edi = and(c, c.edi, 7);
    c.ebp = g.u32(at(0x46_7068, times(c.edi, 4)))?;
    push(c, g, 0)?;
    c.eax = at(c.esp, 0x1c);
    c.edx = c.esi;
    g.call(c, 0x01_b2c0, resume)
}

/// The evaluated colour, biased into [0, 1] when `signed`, packed through
/// 0x131e50.
fn pack_colour(c: &mut CpuAbi, g: &mut Guest, signed: bool, base: u32) -> Step {
    for (register, offset) in [(0, 0x20), (1, 0x1c), (2, 0x18), (4, 0x14)] {
        load_ss(c, g, register, at(c.esp, offset))?;
    }
    if signed {
        for (i, register) in (0..).zip([4, 2, 1, 0]) {
            sse_rr(c, base + i * 4, SseOp::AddSs, register, 3)?;
        }
        for (i, register) in (0..).zip([4, 2, 1, 0]) {
            sse_rr(c, base + 0x10 + i * 4, SseOp::MulSs, register, 5)?;
        }
        for (register, offset) in [(4, 0x14), (2, 0x18), (1, 0x1c), (0, 0x20)] {
            store_ss(c, g, register, at(c.esp, offset))?;
        }
    }
    let channels = [
        (4, 0x14, base + 0x38, base + 0x42),
        (2, 0x18, base + 0x50, base + 0x5a),
        (1, 0x1c, base + 0x68, base + 0x72),
        (0, 0x20, base + 0x80, base + 0x8a),
    ];
    for (register, offset, under, over) in channels {
        let value = low_ss(c, register);
        comiss(c, under, 6, value)?;
        if above(c) {
            c.xmm[register] = c.xmm[6];
        } else {
            let one = low_ss(c, 3);
            comiss(c, over, register, one)?;
            if !above(c) {
                continue;
            }
            c.xmm[register] = c.xmm[3];
        }
        // Both clamp branches write back to the evaluated colour on the stack.
        store_ss(c, g, register, at(c.esp, offset))?;
    }
    // The first walk passes the block in EDX, the second in EAX.
    let first = base == 0x01_9d56;
    let argument = at(c.esp, 0x24);
    if first {
        c.edx = argument;
    } else {
        c.eax = argument;
    }
    push(c, g, argument)?;
    for (register, offset) in [(4, 0x2c), (2, 0x30), (1, 0x34), (0, 0x28)] {
        store_ss(c, g, register, at(c.esp, offset))?;
    }
    let resume = if first { 0x01_9e10 } else { 0x01_a072 };
    g.call(c, 0x13_1e50, resume)
}

/// Merge the packed colour into the element's state word.
fn apply_colour(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = zero(c);
    low16(&mut c.ecx, half(g, c.ebx)?);
    c.esp = add(c, c.esp, 4);
    c.eax = and(c, c.eax, c.ebp);
    c.edx = c.ecx;
    c.edx = and(c, c.edx, 0x3c0);
    cmp(c, c.edx, 0x200);
    if equal(c) {
        return apply_shared(c, g, c.ecx, false);
    }
    test8(c, (c.ecx >> 8) & 4);
    let second = !equal(c);
    c.edx = !c.ebp;
    let (table, dirty) = if second {
        (0x146c, 0x151c)
    } else {
        (0x144c, 0x1518)
    };
    c.ecx = shr(c, c.ecx, 6);
    c.ecx = and(c, c.ecx, 0xf);
    let address = at(c.esi, times(c.ecx, 4)).wrapping_add(table);
    c.edi = g.u32(address)?;
    c.ecx = address;
    c.edx = and(c, c.edx, c.edi);
    c.edx = or(c, c.edx, c.eax);
    g.set_u32(c.ecx, c.edx)?;
    c.ecx = zero(c);
    low16(&mut c.ecx, half(g, c.ebx)?);
    c.eax = 1;
    c.ecx = shr(c, c.ecx, 6);
    c.ecx = and(c, c.ecx, 0xf);
    c.eax = shl(c, c.eax, c.ecx);
    or_memory(c, g, at(c.esi, dirty), c.eax)
}

/// The second walk's merge, indexed by the element's stage.
fn apply_staged(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edi = zero(c);
    low16(&mut c.edi, half(g, c.ebx)?);
    c.esp = add(c, c.esp, 4);
    c.eax = and(c, c.eax, c.ebp);
    c.ecx = c.edi;
    c.ecx = and(c, c.ecx, 0x3c0);
    cmp(c, c.ecx, 0x200);
    if equal(c) {
        return apply_shared(c, g, c.edi, true);
    }
    c.edx = c.edi & 0xffff;
    c.ecx = c.edx;
    c.ecx = and(c, c.ecx, 7);
    c.ecx = byte(g, at(c.ecx, c.esi).wrapping_add(0x1520))? as u8 as i8 as u32;
    c.edx = shr(c, c.edx, 6);
    c.edx = and(c, c.edx, 0xf);
    c.ecx = add(c, c.ecx, c.edx);
    test(c, c.edi & 0x400);
    let second = !equal(c);
    c.edx = !c.ebp;
    let (table, dirty) = if second {
        (0x146c, 0x151c)
    } else {
        (0x144c, 0x1518)
    };
    let address = at(c.esi, times(c.ecx, 4)).wrapping_add(table);
    let old = g.u32(address)?;
    c.edx = and(c, c.edx, old);
    c.edx = or(c, c.edx, c.eax);
    c.eax = 1;
    c.eax = shl(c, c.eax, c.ecx);
    g.set_u32(address, c.edx)?;
    or_memory(c, g, at(c.esi, dirty), c.eax)
}

/// The 0x200 class, which has one word per pass set. `flags_word` holds the
/// element's flags and `staged` selects the second walk's `test edi, 0x400`.
fn apply_shared(c: &mut CpuAbi, g: &mut Guest, flags_word: u32, staged: bool) -> Fault {
    if staged {
        test(c, flags_word & 0x400);
    } else {
        test8(c, (flags_word >> 8) & 4);
    }
    if equal(c) {
        c.edx = g.u32(at(c.esi, 0x14d0))?;
        c.ecx = c.ebp;
        c.ecx = !c.ecx;
        c.ecx = and(c, c.ecx, c.edx);
        c.ecx = or(c, c.ecx, c.eax);
        c.eax = g.u32(at(c.esi, 0x1518))?;
        c.eax = or(c, c.eax, 0x100);
        g.set_u32(at(c.esi, 0x14d0), c.ecx)?;
        g.set_u32(at(c.esi, 0x1518), c.eax)
    } else {
        c.ecx = g.u32(at(c.esi, 0x14d4))?;
        c.edx = c.ebp;
        c.edx = !c.edx;
        c.edx = and(c, c.edx, c.ecx);
        c.edx = or(c, c.edx, c.eax);
        c.eax = g.u32(at(c.esi, 0x151c))?;
        c.eax = or(c, c.eax, 0x100);
        g.set_u32(at(c.esi, 0x14d4), c.edx)?;
        g.set_u32(at(c.esi, 0x151c), c.eax)
    }
}

/// True while the pass has elements left.
fn next_colour(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.ecx = g.u32(at(c.esp, 0x38))?;
    c.edx = half(g, c.ecx)?;
    c.eax = g.u32(at(c.esp, 0xc))?;
    c.ebx = add(c, c.ebx, 4);
    c.eax = inc(c, c.eax);
    c.edx = shr(c, c.edx, 9);
    cmp(c, c.eax, c.edx);
    g.set_u32(at(c.esp, 0xc), c.eax)?;
    Ok(less(c))
}

fn colours_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x28);
    g.ret(c, 4)
}

pub(super) fn colours_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_9d38 => {
            let flags = byte(g, at(c.ebx, 1))?;
            test8(c, flags & 8);
            let signed = !equal(c);
            pack_colour(c, g, signed, 0x01_9d56)
        }
        0x01_9f98 => {
            let word = half(g, c.ebx)?;
            low16(&mut c.eax, word);
            test8(c, (c.eax >> 8) & 8);
            let signed = !equal(c);
            pack_colour(c, g, signed, 0x01_9fb8)
        }
        0x01_9e10 => {
            apply_colour(c, g)?;
            if next_colour(c, g)? {
                return evaluate_colour(c, g, 0x01_9d38);
            }
            colours_return(c, g)
        }
        0x01_a072 => {
            apply_staged(c, g)?;
            if next_colour(c, g)? {
                return shaded_colour(c, g);
            }
            colours_return(c, g)
        }
        _ => no_resume(pc, c, g),
    }
}
