//! Shader constant and state submission, and the shader mode signals.

use super::*;

// ---- 0x16ae0 ----

/// `floor` to a long: truncate, then subtract one below zero when inexact.
fn floor_eax(c: &mut CpuAbi, g: &Guest, pc: [u32; 4]) -> Fault {
    let source = low_ss(c, 0).into();
    c.eax = sse_value(c, pc[0], SseOp::Cvttss2si, &[source])? as u32;
    sse(c, pc[1], SseOp::Cvtsi2ss, 1, c.eax)?;
    let value = [u128::from_le_bytes(c.xmm[1]), low_ss(c, 0).into(), 4];
    c.xmm[1] = sse_value(c, pc[2], SseOp::CmpSs, &value)?.to_le_bytes();
    let value = [u128::from_le_bytes(c.xmm[0]), g.u32(0x45_dbd8)?.into(), 1];
    c.xmm[0] = sse_value(c, pc[3], SseOp::CmpSs, &value)?.to_le_bytes();
    let masked = u128::from_le_bytes(c.xmm[0]) & u128::from_le_bytes(c.xmm[1]);
    c.xmm[0] = masked.to_le_bytes();
    c.ecx = (0..4).fold(0, |mask, lane| {
        mask | u32::from(c.xmm[0][lane * 4 + 3] >> 7) << lane
    });
    c.eax = sub(c, c.eax, c.ecx);
    Ok(())
}

pub(super) fn real_to_long_floor(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, at(c.esp, 4))?;
    floor_eax(c, g, [0x01_6ae6, 0x01_6aea, 0x01_6aee, 0x01_6af3])?;
    g.ret(c, 4)
}

// ---- 0x16f60 ----

pub(super) fn bitmaps(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esi, 0xc))?;
    c.ecx = g.u32(at(c.esp, 4))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.eax, 8))?;
    c.eax = half(g, c.ecx)?;
    c.ecx = g.u32(at(c.esi, 0x10))?;
    c.ecx = g.u32(at(c.ecx, 0x24))?;
    c.edx = c.eax;
    push(c, g, c.edi)?;
    c.edx = and(c, c.edx, 0x1ff);
    c.eax = shr(c, c.eax, 9);
    c.edi = zero(c);
    test(c, c.eax);
    c.edx = at(c.ecx, times(c.edx, 4));
    if !less_or_equal(c) {
        c.xmm[0] = [0; 16];
        load_ss(c, g, 1, 0x45_dbd4)?;
        push(c, g, c.ebp)?;
        loop {
            c.ecx = byte(g, at(c.edx, 3))?;
            c.eax = byte(g, c.edx)?;
            c.ecx = times(c.ecx, 3);
            c.ebp = g.u32(at(c.ebx, times(c.ecx, 4)))?;
            c.ecx = at(c.ebx, times(c.ecx, 4));
            c.eax = shl(c, c.eax, 6);
            cmp(c, c.ebp, u32::MAX);
            c.eax = at(c.eax, c.esi).wrapping_add(0x320);
            if !equal(c) {
                g.set_u32(c.eax, c.ebp)?;
                let scale = g.u32(at(c.ecx, 4))?;
                sse(c, 0x01_6fb6, SseOp::Cvtsi2ss, 2, scale)?;
                store_ss(c, g, 2, at(c.eax, 0x18))?;
                c.ecx = g.u32(at(c.ecx, 8))?;
                g.set_u32(at(c.eax, 0x14), c.ecx)?;
            } else {
                c.ecx = g.u32(0x48_5a80)?;
                c.ecx = g.u32(at(c.ecx, 0x64))?;
                g.set_u32(c.eax, c.ecx)?;
                store_ss(c, g, 0, at(c.eax, 0x18))?;
                store_ss(c, g, 0, at(c.eax, 0x14))?;
            }
            store_ss(c, g, 1, at(c.eax, 0x10))?;
            c.eax = g.u32(at(c.esp, 0x10))?;
            c.ecx = half(g, c.eax)?;
            c.edx = add(c, c.edx, 4);
            c.edi = inc(c, c.edi);
            c.ecx = shr(c, c.ecx, 9);
            cmp(c, c.edi, c.ecx);
            if !less(c) {
                break;
            }
        }
        c.ebp = pop(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

// ---- 0x17420 and 0x174d0 ----

/// Follow the pass tables at EDX to the leaf for EAX, ECX, `third` and EBX
/// (or `fourth`), leaving the leaf's index in EAX. False when any index is out
/// of range.
fn pass_index(c: &mut CpuAbi, g: &Guest, third: u32) -> Fault<bool> {
    c.ebp = g.u32(at(c.edx, 0x20))?;
    c.eax = times(c.eax, 3);
    c.eax = at(c.ebp, times(c.eax, 2));
    c.ebp = 1;
    c.ebp = shl(c, c.ebp, c.ecx);
    let present = g.u32(c.eax)?;
    test(c, present & c.ebp);
    if equal(c) {
        return Ok(false);
    }
    c.eax = half(g, at(c.eax, 4))?;
    c.ebp = c.eax;
    c.ebp = shr(c, c.ebp, 9);
    cmp(c, c.ecx, c.ebp);
    if !less(c) {
        return Ok(false);
    }
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.ecx);
    next_level(c, g, 0x28, third)
}

/// Read the span at `table[eax]` and check `index` against its count.
fn next_level(c: &mut CpuAbi, g: &Guest, table: u32, index: u32) -> Fault<bool> {
    c.ecx = g.u32(at(c.edx, table))?;
    c.eax = at(c.ecx, times(c.eax, 2));
    c.eax = half(g, c.eax)?;
    c.ecx = c.eax;
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, index, c.ecx);
    Ok(less(c))
}

pub(super) fn volatile_state(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 0xc))?;
    c.edx = g.u32(at(c.esi, 0xc))?;
    cmp(c, c.eax, g.u32(at(c.edx, 0x1c))?);
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esp, 0x14))?;
    if !less(c) || !pass_index(c, g, c.edi)? {
        return volatile_end(c, g);
    }
    c.ecx = g.u32(at(c.edx, 0x30))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.edi);
    c.eax = at(c.ecx, times(c.eax, 2));
    c.eax = half(g, c.eax)?;
    c.ecx = c.eax;
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.ebx, c.ecx);
    if !less(c) {
        return volatile_end(c, g);
    }
    c.ecx = g.u32(at(c.edx, 0x38))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.ebx);
    c.eax = times(c.eax, 5);
    c.edi = at(c.ecx, times(c.eax, 2));
    c.edx = at(c.edi, 6);
    push(c, g, c.edx)?;
    g.call(c, 0x01_76a0, 0x01_74a4)
}

fn volatile_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.ret(c, 8)
}

pub(super) fn volatile_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_74a4 => {
            c.eax = at(c.edi, 8);
            push(c, g, c.eax)?;
            push(c, g, c.esi)?;
            g.call(c, 0x01_7960, 0x01_74ae)
        }
        0x01_74ae => {
            c.ecx = at(c.edi, 2);
            push(c, g, c.ecx)?;
            push(c, g, c.esi)?;
            g.call(c, 0x01_7b60, 0x01_74b8)
        }
        0x01_74b8 => {
            c.edi = add(c, c.edi, 4);
            push(c, g, c.edi)?;
            push(c, g, c.esi)?;
            g.call(c, 0x01_8560, 0x01_74c2)
        }
        _ => volatile_end(c, g),
    }
}

pub(super) fn volatile_bitmap_state(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esp, 8))?;
    c.edx = g.u32(at(c.ebx, 0xc))?;
    push(c, g, c.ebp)?;
    cmp(c, c.eax, g.u32(at(c.edx, 0x1c))?);
    if !less(c) || !pass_index(c, g, c.esi)? {
        return volatile_bitmap_end(c, g);
    }
    c.ecx = g.u32(at(c.edx, 0x30))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.esi);
    c.eax = at(c.ecx, times(c.eax, 2));
    c.eax = half(g, c.eax)?;
    c.ecx = c.eax;
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.edi, c.ecx);
    if !less(c) {
        return volatile_bitmap_end(c, g);
    }
    c.ecx = g.u32(at(c.edx, 0x38))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.edi);
    c.eax = times(c.eax, 5);
    c.edx = at(c.ecx, times(c.eax, 2));
    push(c, g, c.edx)?;
    g.call(c, 0x01_7550, 0x01_7548)
}

fn volatile_bitmap_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

pub(super) fn volatile_bitmap_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    volatile_bitmap_end(c, g)
}

// ---- 0x189a0 ----

/// The dirty-stage mask of the texture states.
const DIRTY_STAGES: u32 = 0x40_7490;

pub(super) fn texture_states(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.eax = half(g, c.eax)?;
    c.edx = g.u32(at(c.edx, 0x20))?;
    c.edx = g.u32(at(c.edx, 0x1c))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0x1ff);
    push(c, g, c.ebp)?;
    c.eax = shr(c, c.eax, 9);
    c.ecx = times(c.ecx, 3);
    c.ebp = zero(c);
    test(c, c.eax);
    push(c, g, c.esi)?;
    c.esi = at(c.edx, times(c.ecx, 8));
    if less_or_equal(c) {
        return texture_states_end(c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.edi)?;
    c.edi = 0x40_4dd4;
    texture_stage(c, g)
}

/// Copy one stage's 24 packed bytes into its state block, up to the first call.
fn texture_stage(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let esi = c.esi;
    let edi = c.edi;
    c.eax = byte(g, at(esi, 4))?;
    g.set_u32(edi.wrapping_sub(4), c.eax)?;
    c.ecx = byte(g, at(esi, 5))?;
    g.set_u32(edi, c.ecx)?;
    c.edx = byte(g, at(esi, 6))?;
    g.set_u32(at(edi, 4), c.edx)?;
    c.eax = zero(c);
    let value = byte(g, at(esi, 1))?;
    low8(&mut c.eax, value);
    c.ebx = g.u32(DIRTY_STAGES)?;
    c.eax = and(c, c.eax, 0xf);
    g.set_u32(at(edi, 8), c.eax)?;
    c.ecx = byte(g, esi)?;
    c.ecx = shr(c, c.ecx, 4);
    g.set_u32(at(edi, 0xc), c.ecx)?;
    c.edx = byte(g, at(esi, 1))?;
    c.edx = shr(c, c.edx, 4);
    g.set_u32(at(edi, 0x10), c.edx)?;
    c.eax = g.u32(at(esi, 0x14))?;
    g.set_u32(at(edi, 0x14), c.eax)?;
    c.ecx = byte(g, at(esi, 3))?;
    c.ecx = shr(c, c.ecx, 4);
    g.set_u32(at(edi, 0x18), c.ecx)?;
    c.edx = zero(c);
    let value = byte(g, at(esi, 3))?;
    low8(&mut c.edx, value);
    c.edx = and(c, c.edx, 0xf);
    g.set_u32(at(edi, 0x1c), c.edx)?;
    c.eax = byte(g, at(esi, 2))?;
    c.eax = shr(c, c.eax, 4);
    g.set_u32(at(edi, 0x20), c.eax)?;
    c.ecx = g.u32(at(esi, 0x10))?;
    g.set_u32(at(edi, 0x24), c.ecx)?;
    c.eax = zero(c);
    let value = byte(g, at(esi, 2))?;
    low8(&mut c.eax, value);
    c.ecx = c.ebp;
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.ebx = or(c, c.ebx, c.edx);
    c.eax = and(c, c.eax, 0xf);
    g.set_u32(at(edi, 0x28), c.eax)?;
    g.set_u32(DIRTY_STAGES, c.ebx)?;
    c.ebx = g.u32(at(esi, 8))?;
    c.eax = c.ebp;
    g.call(c, 0x3f_5ea0, 0x01_8a5a)
}

pub(super) fn texture_states_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    if pc == 0x01_8a5a {
        c.ebx = g.u32(at(c.esi, 0xc))?;
        c.eax = c.ebp;
        return g.call(c, 0x3f_5ef0, 0x01_8a64);
    }
    c.ecx = g.u32(at(c.esp, 0x14))?;
    c.edx = half(g, c.ecx)?;
    c.esi = add(c, c.esi, 0x18);
    c.ebp = inc(c, c.ebp);
    c.edx = shr(c, c.edx, 9);
    c.edi = add(c, c.edi, 0x80);
    cmp(c, c.ebp, c.edx);
    if less(c) {
        return texture_stage(c, g);
    }
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    texture_states_end(c, g)
}

fn texture_states_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.ret(c, 4)
}

// ---- 0x18e80 ----

pub(super) fn dirty_constants(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 8);
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.esi, 0x1734))?;
    test(c, c.ebx);
    g.set_u32(at(c.esp, 4), c.ebx)?;
    if equal(c) {
        return dirty_constants_end(c, g);
    }
    push(c, g, c.edi)?;
    dirty_constant(c, g)
}

/// Upload the lowest dirty constant.
fn dirty_constant(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let pending = g.u32(at(c.esp, 8))?;
    c.ecx = bsf(c, c.ecx, pending);
    g.set_u32(at(c.esp, 0xc), c.ecx)?;
    c.edi = g.u32(at(c.esp, 0xc))?;
    c.edx = at(c.edi, 0x163);
    c.edx = shl(c, c.edx, 4);
    c.edx = add(c, c.edx, c.esi);
    c.ecx = at(c.edi, 0x12);
    g.call(c, 0x3f_7230, 0x01_8eb3)
}

fn dirty_constants_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 8);
    g.ret(c, 0)
}

pub(super) fn dirty_constants_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = c.edi;
    c.eax = 1;
    c.eax = shl(c, c.eax, c.ecx);
    c.ecx = g.u32(at(c.esi, 0x1734))?;
    c.eax = !c.eax;
    c.ebx = and(c, c.ebx, c.eax);
    c.ecx = and(c, c.ecx, c.eax);
    test(c, c.ebx);
    g.set_u32(at(c.esp, 8), c.ebx)?;
    g.set_u32(at(c.esi, 0x1734), c.ecx)?;
    if !equal(c) {
        return dirty_constant(c, g);
    }
    c.edi = pop(c, g)?;
    dirty_constants_end(c, g)
}

// ---- 0x19be0 ----

pub(super) fn pass_vertex_constants(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x10);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x1c))?;
    c.eax = at(c.ebp, 0x1530);
    g.set_u32(at(c.esp, 8), c.eax)?;
    c.ecx = at(c.ebp, 0x1630);
    g.set_u32(at(c.esp, 0xc), c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x20))?;
    c.eax = at(c.ebp, 0x1734);
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    c.eax = half(g, c.ecx)?;
    c.ecx = g.u32(at(c.ebp, 0x20))?;
    c.ecx = g.u32(at(c.ecx, 0x3c))?;
    c.edx = at(c.ebp, 0x1730);
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    c.edx = c.eax;
    c.edx = and(c, c.edx, 0x1ff);
    c.eax = shr(c, c.eax, 9);
    c.ebx = zero(c);
    test(c, c.eax);
    push(c, g, c.esi)?;
    c.esi = at(c.ecx, times(c.edx, 4));
    if less_or_equal(c) {
        return pass_vertex_end(c, g);
    }
    push(c, g, c.edi)?;
    pass_vertex_constant(c, g)
}

/// Build one extern constant into the block its record names.
fn pass_vertex_constant(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = half(g, c.esi)?;
    c.ecx = byte(g, at(c.esi, 3))?;
    c.edx = c.eax;
    c.edx = shr(c, c.edx, 0xd);
    push(c, g, 0)?;
    push(c, g, c.edx)?;
    c.edx = c.eax;
    c.edi = c.eax;
    c.edx = shr(c, c.edx, 4);
    c.eax = and(c, c.eax, 0xf);
    c.edx = and(c, c.edx, 1);
    c.eax = shl(c, c.eax, 4);
    let block = g.u32(at(c.esp, times(c.edx, 4)).wrapping_add(0x18))?;
    c.eax = add(c, c.eax, block);
    c.edi = shr(c, c.edi, 5);
    c.edi = and(c, c.edi, 0x1f);
    c.edx = c.ebp;
    g.call(c, 0x01_b2c0, 0x01_9c64)
}

fn pass_vertex_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x10);
    g.ret(c, 8)
}

pub(super) fn pass_vertex_resume(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = half(g, c.esi)?;
    c.eax = c.ecx;
    c.ecx = and(c, c.ecx, 0xf);
    c.eax = shr(c, c.eax, 4);
    c.eax = and(c, c.eax, 1);
    c.eax = g.u32(at(c.esp, times(c.eax, 4)).wrapping_add(0x18))?;
    c.edx = 1;
    c.edx = shl(c, c.edx, c.ecx);
    c.ecx = g.u32(c.eax)?;
    c.esi = add(c, c.esi, 4);
    c.ecx = or(c, c.ecx, c.edx);
    g.set_u32(c.eax, c.ecx)?;
    c.eax = g.u32(at(c.esp, 0x28))?;
    c.ecx = half(g, c.eax)?;
    c.ebx = inc(c, c.ebx);
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.ebx, c.ecx);
    if less(c) {
        return pass_vertex_constant(c, g);
    }
    c.edi = pop(c, g)?;
    pass_vertex_end(c, g)
}

// ---- 0x1bd50 and 0x1be50 ----

/// The extern masks: four accumulated words at `0x485b78`.
const MASKS: u32 = 0x48_5b78;

pub(super) fn signal_extern(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let current = g.u32(0x48_5a58)?;
    cmp(c, current, c.eax);
    if equal(c) {
        test(c, c.eax);
        if !equal(c) {
            return g.ret(c, 0);
        }
    }
    c.ecx = g.u32(at(MASKS, 4))?;
    c.edx = g.u32(0x48_5090)?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(0x48_50bc)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(0x48_508c)?;
    g.set_u32(0x48_5a58, c.eax)?;
    c.eax = g.u32(MASKS)?;
    c.eax = or(c, c.eax, c.esi);
    c.esi = g.u32(at(MASKS, 0xc))?;
    push(c, g, c.edi)?;
    c.edi = g.u32(0x48_50c0)?;
    c.ecx = or(c, c.ecx, c.edx);
    c.edx = g.u32(at(MASKS, 8))?;
    c.esi = or(c, c.esi, c.edi);
    c.edi = g.u32(at(MASKS, 0x10))?;
    c.edx = or(c, c.edx, c.ebx);
    let value = g.u32(0x48_5068)?;
    c.edi = or(c, c.edi, value);
    let value = g.u32(0x48_507c)?;
    c.eax = or(c, c.eax, value);
    g.set_u32(MASKS, c.eax)?;
    let value = g.u32(0x48_5080)?;
    c.ecx = or(c, c.ecx, value);
    let value = g.u32(0x48_50ac)?;
    c.edx = or(c, c.edx, value);
    c.eax = g.u32(0x48_5060)?;
    g.set_u32(at(MASKS, 4), c.ecx)?;
    let value = g.u32(0x48_50b0)?;
    c.esi = or(c, c.esi, value);
    c.edi = or(c, c.edi, c.eax);
    g.set_u32(at(MASKS, 0x10), c.edi)?;
    c.edi = pop(c, g)?;
    g.set_u32(at(MASKS, 0xc), c.esi)?;
    c.esi = pop(c, g)?;
    g.set_u32(at(MASKS, 8), c.edx)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn signal_light(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(0x48_5084)?;
    c.ecx = g.u32(MASKS)?;
    c.edx = g.u32(at(MASKS, 4))?;
    c.ecx = or(c, c.ecx, c.eax);
    c.eax = g.u32(at(MASKS, 8))?;
    g.set_u32(MASKS, c.ecx)?;
    c.ecx = g.u32(0x48_5088)?;
    c.edx = or(c, c.edx, c.ecx);
    c.ecx = g.u32(at(MASKS, 0xc))?;
    g.set_u32(at(MASKS, 4), c.edx)?;
    c.edx = g.u32(0x48_50b4)?;
    c.eax = or(c, c.eax, c.edx);
    g.set_u32(at(MASKS, 8), c.eax)?;
    c.eax = g.u32(0x48_50b8)?;
    c.ecx = or(c, c.ecx, c.eax);
    c.eax = g.u32(at(MASKS, 0x10))?;
    g.set_u32(at(MASKS, 0xc), c.ecx)?;
    c.ecx = g.u32(0x48_5064)?;
    c.eax = or(c, c.eax, c.ecx);
    g.set_u32(at(MASKS, 0x10), c.eax)?;
    g.ret(c, 0)
}

// ---- 0x1c0d0 ----

const BITMAP_FRAMES: u32 = 0x03_5510;
const RENDER_TO_TARGET: u32 = 0x01_6610;

/// The tag data of the handle in EAX, into `eax + ecx`.
fn tag_slot(c: &mut CpuAbi) {
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
}

pub(super) fn offscreen_textures(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return g.ret(c, 0);
    }
    c.ecx = g.u32(0x4e_3b44)?;
    tag_slot(c);
    c.eax = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.eax = g.u32(at(c.eax, 4))?;
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return g.ret(c, 0);
    }
    tag_slot(c);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    let value = byte(g, at(c.esi, 0xe))?;
    low8(&mut c.eax, value);
    low8(&mut c.ecx, 0);
    logic_flags(c, 0);
    test8(c, c.eax & 1);
    if !equal(c) {
        cmp(c, c.edi, 0xf);
        if equal(c) {
            push(c, g, 1)?;
            push(c, g, u32::MAX)?;
            return g.call(c, 0x03_52e0, 0x01_c11b);
        }
    }
    first_target(c, g)
}

fn first_target(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esi, 0x44))?;
    cmp(c, c.edx, u32::MAX);
    if equal(c) {
        return second_target(c, g);
    }
    c.eax = signed_half(g, at(c.esi, 0x48))?;
    g.call(c, BITMAP_FRAMES, 0x01_c12e)
}

fn second_target(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esi, 0x50))?;
    cmp(c, c.edx, u32::MAX);
    if equal(c) {
        return untargeted(c, g);
    }
    c.eax = signed_half(g, at(c.esi, 0x54))?;
    g.call(c, BITMAP_FRAMES, 0x01_c154)
}

/// Neither slot matched; restore the frame only if something was drawn.
fn untargeted(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.ecx);
    if equal(c) {
        return offscreen_end(c, g);
    }
    restore_target(c, g)
}

fn restore_target(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(0x48_58b4)?;
    cmp(c, c.eax, u32::MAX);
    push(c, g, 0)?;
    if equal(c) {
        c.eax = zero(c);
        let value = half(g, 0x48_58b8)?;
        low16(&mut c.eax, value);
    }
    push(c, g, c.eax)?;
    low8(&mut c.eax, 1);
    g.call(c, 0x01_4bc0, 0x01_c189)
}

fn render_target(c: &mut CpuAbi, g: &mut Guest, kind: u32, resume: u32) -> Step {
    for argument in [1, kind, 0, u32::MAX, c.edi, c.edx] {
        push(c, g, argument)?;
    }
    g.call(c, RENDER_TO_TARGET, resume)
}

fn offscreen_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

pub(super) fn offscreen_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_c11b => {
            low8(&mut c.ecx, 1);
            first_target(c, g)
        }
        0x01_c12e => {
            cmp(c, c.eax, c.edi);
            if equal(c) {
                render_target(c, g, 0xd, 0x01_c141)
            } else {
                second_target(c, g)
            }
        }
        0x01_c141 => {
            low8(&mut c.ecx, 1);
            second_target(c, g)
        }
        0x01_c154 => {
            cmp(c, c.eax, c.edi);
            if equal(c) {
                render_target(c, g, 0x11, 0x01_c167)
            } else {
                untargeted(c, g)
            }
        }
        0x01_c167 => restore_target(c, g),
        0x01_c189 => {
            c.esi = 0x48_5b48;
            set_byte(g, 0x46_70bc, 1)?;
            g.call(c, 0x01_6b10, 0x01_c19a)
        }
        _ => offscreen_end(c, g),
    }
}
