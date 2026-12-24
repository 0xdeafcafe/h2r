//! Shader constant evaluators: the periodic functions, the animated colour and
//! the per-pass transform rows, and the lens animation walk.

use super::*;

// ---- periodic functions ----

/// `(cos|sin(t * 2pi) + 1) / 2` or `1/2 - cos|sin(t * 2pi) / 2` on the float at
/// `[esp + slot]`. True when the result came out below zero.
fn wave(c: &mut CpuAbi, g: &mut Guest, pcs: [u32; 9], slot: u32, plus: bool) -> Fault<bool> {
    let value = at(c.esp, slot);
    let third = if plus { 0x45_dbc0 } else { 0x45_dbbc };
    let operands = [
        Some(value),
        Some(0x43_f17c),
        None,
        Some(third),
        Some(0x45_dbbc),
        Some(value),
        Some(0x45_dbd8),
        None,
        None,
    ];
    for (pc, operand) in pcs.into_iter().zip(operands) {
        x87(c, g, pc, operand)?;
    }
    Ok(above(c))
}

// ---- 0x1b2c0 ----

fn finish_periodic(c: &mut CpuAbi, g: &mut Guest) -> Step {
    low8(&mut c.eax, 1);
    c.esi = pop(c, g)?;
    g.ret(c, 8)
}

fn store_periodic(c: &mut CpuAbi, g: &mut Guest) -> Step {
    store_ss(c, g, 0, at(c.eax, times(c.edi, 4)))?;
    finish_periodic(c, g)
}

pub(super) fn periodic(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.edi, 4);
    let below = less(c);
    push(c, g, c.esi)?;
    c.esi = g.u32(at(c.esp, 8))?;
    if !below {
        return periodic_colour(c, g);
    }
    load_ss(c, g, 0, at(c.edx, times(c.ecx, 4)).wrapping_add(0x5c))?;
    c.ecx = g.u32(at(c.esp, 0xc))?;
    c.ecx = dec(c, c.ecx);
    cmp(c, c.ecx, 4);
    store_ss(c, g, 0, at(c.esp, 8))?;
    if above(c) {
        return store_periodic(c, g);
    }
    let arm = g.u32(at(0x01_b52c, times(c.ecx, 4)))?;
    let negative = match arm {
        0x01_b2ef => {
            load_ss(c, g, 1, 0x45_dbc0)?;
            sse_rr(c, 0x01_b2f7, SseOp::SubSs, 1, 0)?;
            c.xmm[0] = c.xmm[1];
            return store_periodic(c, g);
        }
        0x01_b309 => wave(
            c,
            g,
            [
                0x01_b309, 0x01_b30d, 0x01_b313, 0x01_b315, 0x01_b31b, 0x01_b321, 0x01_b325,
                0x01_b32b, 0x01_b32d,
            ],
            8,
            true,
        )?,
        0x01_b34a => wave(
            c,
            g,
            [
                0x01_b34a, 0x01_b34e, 0x01_b354, 0x01_b356, 0x01_b35c, 0x01_b362, 0x01_b366,
                0x01_b36c, 0x01_b36e,
            ],
            8,
            false,
        )?,
        0x01_b37a => wave(
            c,
            g,
            [
                0x01_b37a, 0x01_b37e, 0x01_b384, 0x01_b386, 0x01_b38c, 0x01_b392, 0x01_b396,
                0x01_b39c, 0x01_b39e,
            ],
            8,
            true,
        )?,
        0x01_b3aa => wave(
            c,
            g,
            [
                0x01_b3aa, 0x01_b3ae, 0x01_b3b4, 0x01_b3b6, 0x01_b3bc, 0x01_b3c2, 0x01_b3c6,
                0x01_b3cc, 0x01_b3ce,
            ],
            8,
            false,
        )?,
        other => return Ok(TransferAbi::jump(other)),
    };
    if negative {
        c.xmm[0] = [0; 16];
        return store_periodic(c, g);
    }
    load_ss(c, g, 0, at(c.esp, 8))?;
    load_ss(c, g, 1, 0x45_dbc0)?;
    let one = low_ss(c, 1);
    comiss(c, 0x01_b3e4, 0, one)?;
    if above(c) {
        c.xmm[0] = c.xmm[1];
    }
    store_periodic(c, g)
}

/// The types from 4 up: the light colour, or a row of bitmap scales.
fn periodic_colour(c: &mut CpuAbi, g: &mut Guest) -> Step {
    if equal(c) {
        c.esi = times(c.ecx, 3).wrapping_add(0x42);
        c.esi = g.u32(at(c.edx, times(c.esi, 4)))?;
        c.ecx = times(c.ecx, 3);
        g.set_u32(c.eax, c.esi)?;
        c.ecx = at(c.edx, times(c.ecx, 4));
        c.edx = g.u32(at(c.ecx, 0x10c))?;
        g.set_u32(at(c.eax, 4), c.edx)?;
        c.ecx = g.u32(at(c.ecx, 0x110))?;
        g.set_u32(at(c.eax, 8), c.ecx)?;
        return finish_periodic(c, g);
    }
    test(c, c.esi);
    let fallback = equal(c);
    load_ss(c, g, 2, 0x45_dbc0)?;
    c.xmm[0] = c.xmm[2];
    c.xmm[1] = c.xmm[2];
    if !fallback {
        c.esi = shl(c, c.esi, 6);
        let base = at(c.esi, c.edx);
        let width = g.u32(at(base, 0x12e8))?;
        sse(c, 0x01_b435, SseOp::Cvtsi2ss, 0, width)?;
        let height = g.u32(at(base, 0x12ec))?;
        sse(c, 0x01_b43e, SseOp::Cvtsi2ss, 1, height)?;
        c.ecx = base;
    }
    c.ecx = c.edi.wrapping_sub(5);
    // ZERO marks the point where xorps clears XMM0.
    const ZERO: usize = 3;
    let arm = g.u32(at(0x01_b540, times(c.ecx, 4)))?;
    let stores: &[(u32, usize)] = match arm {
        0x01_b454 => {
            return store_periodic_at(c, g, at(c.eax, times(c.ecx, 4)));
        }
        0x01_b45f => &[(4, 1), (0, 0)],
        0x01_b46e => &[(8, 0), (0xc, 1)],
        0x01_b47e => &[(ZERO as u32, ZERO), (4, 0), (0, 0)],
        0x01_b490 => &[(0, 0), (4, 1), (ZERO as u32, ZERO), (8, 0), (0xc, 0)],
        0x01_b499 => &[(ZERO as u32, ZERO), (8, 0), (0xc, 0)],
        0x01_b4ac => &[(4, 1), (8, 2), (0, 0)],
        0x01_b4c0 => &[(ZERO as u32, ZERO), (8, 0), (4, 0), (0, 0)],
        0x01_b4d7 => &[(0, 0), (ZERO as u32, ZERO), (4, 0), (8, 0), (0xc, 0)],
        0x01_b4f3 => &[(ZERO as u32, ZERO), (4, 1), (8, 0), (0xc, 0), (0, 0)],
        0x01_b50f => &[(ZERO as u32, ZERO), (0xc, 0), (8, 0), (4, 0), (0, 0)],
        other => return Ok(TransferAbi::jump(other)),
    };
    for &(offset, register) in stores {
        if register == ZERO {
            c.xmm[0] = [0; 16];
        } else {
            store_ss(c, g, register, at(c.eax, offset))?;
        }
    }
    finish_periodic(c, g)
}

fn store_periodic_at(c: &mut CpuAbi, g: &mut Guest, address: u32) -> Step {
    store_ss(c, g, 0, address)?;
    finish_periodic(c, g)
}

// ---- 0x1b580 ----

pub(super) fn animated(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0xc);
    c.ecx = g.u32(at(c.eax, 8))?;
    c.edx = g.u32(at(c.eax, 4))?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x1c))?;
    push(c, g, c.esi)?;
    c.esi = g.u32(c.eax)?;
    push(c, g, c.edi)?;
    c.edi = at(c.eax, 0xc);
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    c.eax = c.edi;
    g.call(c, 0x01_b230, 0x01_b59e)
}

pub(super) fn animated_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_b59e => animated_value(c, g),
        0x01_b725 => {
            c.ecx = c.eax;
            c.eax = at(c.esp, 0xc);
            g.call(c, 0x13_1bb0, 0x01_b730)
        }
        0x01_b730 => animated_vector(c, g),
        _ => no_resume(pc, c, g),
    }
}

fn animated_value(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.ebx, 4);
    let colour = equal(c);
    store_ss(c, g, 0, at(c.esp, 0x24))?;
    if colour {
        c.eax = g.u32(at(c.edi, 4))?;
        test(c, c.eax);
        if !equal(c) {
            let count = g.u32(c.edi)?;
            cmp(c, count, 0);
            if !less_or_equal(c) {
                c.eax = g.u32(at(c.esp, 0x24))?;
                push(c, g, c.eax)?;
                c.ecx = c.edi;
                return g.call(c, 0x13_bc00, 0x01_b725);
            }
        }
        c.ecx = g.u32(0x46_86cc)?;
        c.ecx = add(c, c.ecx, 4);
        c.edx = g.u32(c.ecx)?;
        c.eax = g.u32(at(c.ecx, 4))?;
        c.ecx = g.u32(at(c.ecx, 8))?;
        g.set_u32(at(c.esp, 0xc), c.edx)?;
        g.set_u32(at(c.esp, 0x10), c.eax)?;
        g.set_u32(at(c.esp, 0x14), c.ecx)?;
        return animated_vector(c, g);
    }
    c.edi = g.u32(at(c.edi, 4))?;
    let kind = byte(g, at(c.edi, 1))?;
    test8(c, kind & 0xf0);
    let raw = !equal(c);
    c.xmm[4] = [0; 16];
    load_ss(c, g, 2, 0x45_dbc0)?;
    if !raw {
        let value = low_ss(c, 0);
        comiss(c, 0x01_b5c1, 4, value)?;
        let under = above(c);
        load_ss(c, g, 3, at(c.edi, 4))?;
        load_ss(c, g, 1, at(c.edi, 8))?;
        if under {
            c.xmm[0] = c.xmm[4];
        } else {
            let one = low_ss(c, 2);
            comiss(c, 0x01_b5d5, 0, one)?;
            if above(c) {
                c.xmm[0] = c.xmm[2];
            }
        }
        sse_rr(c, 0x01_b5dd, SseOp::SubSs, 1, 3)?;
        sse_rr(c, 0x01_b5e1, SseOp::MulSs, 1, 0)?;
        sse_rr(c, 0x01_b5e5, SseOp::AddSs, 1, 3)?;
        c.xmm[0] = c.xmm[1];
    }
    c.eax = g.u32(at(c.esp, 0x20))?;
    c.eax = dec(c, c.eax);
    cmp(c, c.eax, 4);
    store_ss(c, g, 0, at(c.esp, 0x24))?;
    if above(c) {
        c.edi = pop(c, g)?;
        return animated_store(c, g);
    }
    let arm = g.u32(at(0x01_b77c, times(c.eax, 4)))?;
    let negative = match arm {
        0x01_b607 => {
            c.edi = pop(c, g)?;
            sse_rr(c, 0x01_b608, SseOp::SubSs, 2, 0)?;
            c.xmm[0] = c.xmm[2];
            return animated_store(c, g);
        }
        0x01_b61f => wave(
            c,
            g,
            [
                0x01_b61f, 0x01_b623, 0x01_b629, 0x01_b62b, 0x01_b631, 0x01_b637, 0x01_b63b,
                0x01_b641, 0x01_b643,
            ],
            0x24,
            true,
        )?,
        0x01_b652 => wave(
            c,
            g,
            [
                0x01_b652, 0x01_b656, 0x01_b65c, 0x01_b65e, 0x01_b664, 0x01_b66a, 0x01_b66e,
                0x01_b674, 0x01_b676,
            ],
            0x24,
            false,
        )?,
        0x01_b682 => wave(
            c,
            g,
            [
                0x01_b682, 0x01_b686, 0x01_b68c, 0x01_b68e, 0x01_b694, 0x01_b69a, 0x01_b69e,
                0x01_b6a4, 0x01_b6a6,
            ],
            0x24,
            true,
        )?,
        0x01_b6c6 => wave(
            c,
            g,
            [
                0x01_b6c6, 0x01_b6ca, 0x01_b6d0, 0x01_b6d2, 0x01_b6d8, 0x01_b6de, 0x01_b6e2,
                0x01_b6e8, 0x01_b6ea,
            ],
            0x24,
            false,
        )?,
        other => return Ok(TransferAbi::jump(other)),
    };
    if negative {
        c.edi = pop(c, g)?;
        c.xmm[0] = c.xmm[4];
        return animated_store(c, g);
    }
    load_ss(c, g, 0, at(c.esp, 0x24))?;
    let one = low_ss(c, 2);
    comiss(c, 0x01_b6f4, 0, one)?;
    if above(c) {
        c.xmm[0] = c.xmm[2];
    }
    c.edi = pop(c, g)?;
    animated_store(c, g)
}

/// The scalar epilogue, after EDI is popped.
fn animated_store(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    store_ss(c, g, 0, at(c.ebp, times(c.ebx, 4)))?;
    animated_return(c, g)
}

fn animated_vector(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load_ss(c, g, 0, at(c.esp, 0xc))?;
    store_ss(c, g, 0, c.ebp)?;
    load_ss(c, g, 0, at(c.esp, 0x10))?;
    c.edi = pop(c, g)?;
    store_ss(c, g, 0, at(c.ebp, 4))?;
    load_ss(c, g, 0, at(c.esp, 0x10))?;
    c.esi = pop(c, g)?;
    store_ss(c, g, 0, at(c.ebp, 8))?;
    animated_return(c, g)
}

fn animated_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    low8(&mut c.eax, 1);
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0xc);
    g.ret(c, 0xc)
}

// ---- 0x1b790 ----

pub(super) fn transform_rows(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.xmm[5] = [0; 16];
    load_ss(c, g, 0, 0x45_dbc0)?;
    c.esp = sub(c, c.esp, 0x3c);
    c.eax = shl(c, c.eax, 6);
    let record = at(c.eax, c.ecx);
    x87(c, g, 0x01_b7a1, Some(at(record, 0x354)))?;
    load_ss(c, g, 6, at(record, 0x33c))?;
    load_ss(c, g, 4, at(record, 0x340))?;
    x87(c, g, 0x01_b7ba, None)?;
    push(c, g, c.esi)?;
    c.esi = at(record, 0x320);
    x87(c, g, 0x01_b7c4, Some(0x45_dbdc))?;
    push(c, g, c.edi)?;
    c.eax = zero(c);
    c.ecx = 0xd;
    c.edi = at(c.esp, 0x10);
    x87(c, g, 0x01_b7d6, None)?;
    x87(c, g, 0x01_b7d8, None)?;
    c.xmm[2] = c.xmm[5];
    c.xmm[7] = c.xmm[0];
    fill(c, g)?;
    if !above(c) {
        load_ss(c, g, 1, at(c.esi, 0x34))?;
        sse_rm(c, g, 0x01_b7e9, SseOp::MulSs, 1, 0x43_f17c)?;
        let slot = at(c.esp, 8);
        let out = at(c.esp, 0xc);
        store_ss(c, g, 1, slot)?;
        x87(c, g, 0x01_b7f7, Some(slot))?;
        store_ss(c, g, 1, slot)?;
        x87(c, g, 0x01_b801, None)?;
        x87(c, g, 0x01_b803, Some(out))?;
        x87(c, g, 0x01_b807, Some(slot))?;
        load_ss(c, g, 2, out)?;
        x87(c, g, 0x01_b811, None)?;
        x87(c, g, 0x01_b813, Some(slot))?;
        load_ss(c, g, 7, slot)?;
    }
    c.eax = g.u32(at(c.esp, 0x48))?;
    sse_rr(c, 0x01_b821, SseOp::SubSs, 0, 7)?;
    c.xmm[1] = c.xmm[6];
    sse_rr(c, 0x01_b828, SseOp::MulSs, 1, 2)?;
    sse_rr(c, 0x01_b82c, SseOp::SubSs, 5, 1)?;
    c.xmm[1] = c.xmm[0];
    sse_rr(c, 0x01_b833, SseOp::AddSs, 1, 2)?;
    sse_rr(c, 0x01_b837, SseOp::MulSs, 1, 6)?;
    sse_rm(c, g, 0x01_b83b, SseOp::MulSs, 1, 0x45_dbbc)?;
    sse_rm(c, g, 0x01_b843, SseOp::AddSs, 1, at(c.esi, 0x28))?;
    c.xmm[3] = c.xmm[6];
    sse_rr(c, 0x01_b84b, SseOp::SubSs, 0, 2)?;
    c.xmm[6] = c.xmm[4];
    sse_rr(c, 0x01_b852, SseOp::MulSs, 6, 2)?;
    load_ss(c, g, 2, at(c.esi, 0x20))?;
    sse_rr(c, 0x01_b85b, SseOp::MulSs, 0, 2)?;
    sse_rm(c, g, 0x01_b85f, SseOp::MulSs, 0, 0x45_dbbc)?;
    sse_rm(c, g, 0x01_b867, SseOp::AddSs, 0, at(c.esi, 0x2c))?;
    load_ss(c, g, 2, at(c.esi, 0x24))?;
    sse_rr(c, 0x01_b871, SseOp::MulSs, 3, 7)?;
    sse_rr(c, 0x01_b875, SseOp::MulSs, 4, 7)?;
    load_ss(c, g, 7, at(c.esi, 0x30))?;
    c.edi = pop(c, g)?;
    c.eax = add(c, c.eax, (-5i32) as u32);
    c.esi = pop(c, g)?;
    let arm = g.u32(at(0x01_b9b8, times(c.eax, 4)))?;
    // Stores are (offset from EDX, XMM register).
    let stores: &[(u32, usize)] = match arm {
        0x01_b88a => {
            store_ss(c, g, 3, at(c.edx, times(c.eax, 4)))?;
            &[]
        }
        0x01_b897 => &[(0, 3), (4, 4)],
        0x01_b8a8 => &[(8, 3), (0xc, 4)],
        0x01_b8ba => &[(0, 1), (4, 0)],
        0x01_b8cb => &[(0, 3), (4, 4), (8, 1), (0xc, 0)],
        0x01_b8e6 => {
            c.xmm[0] = [0; 16];
            &[(0, 3), (4, 5), (8, 0), (0xc, 1)]
        }
        0x01_b904 => {
            c.xmm[1] = [0; 16];
            &[(0, 6), (4, 4), (8, 1), (0xc, 0)]
        }
        0x01_b922 => &[(0, 3), (4, 4), (8, 2)],
        0x01_b938 => &[(0, 1), (8, 7), (4, 0)],
        0x01_b94e => {
            load_ss(c, g, 0, at(c.esp, 0x24))?;
            &[(0, 3), (4, 5), (8, 0), (0xc, 1)]
        }
        0x01_b96f => {
            load_ss(c, g, 1, at(c.esp, 0x28))?;
            &[(0, 6), (4, 4), (8, 1), (0xc, 0)]
        }
        0x01_b97e => &[(8, 1), (0xc, 0)],
        0x01_b990 => {
            load_ss(c, g, 0, at(c.esp, 0x14))?;
            store_ss(c, g, 0, c.edx)?;
            load_ss(c, g, 0, at(c.esp, 0x20))?;
            &[(8, 2), (0xc, 7), (4, 0)]
        }
        other => return Ok(TransferAbi::jump(other)),
    };
    for &(offset, register) in stores {
        store_ss(c, g, register, at(c.edx, offset))?;
    }
    low8(&mut c.eax, 1);
    c.esp = add(c, c.esp, 0x3c);
    g.ret(c, 4)
}

// ---- 0x1b0a0 ----

pub(super) fn animations(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x10);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x1c))?;
    c.ebx = g.u32(at(c.ebp, 0x1420))?;
    test(c, c.ebx);
    let none = equal(c);
    g.set_u32(at(c.esp, 8), c.ebx)?;
    if none {
        return animations_return(c, g);
    }
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    animation_loop(c, g)
}

pub(super) fn animations_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_b11d => {
            x87(c, g, 0x01_b11d, Some(at(c.esp, 0x10)))?;
            load_ss(c, g, 0, at(c.esp, 0x10))?;
            floor_eax(c, g, [0x01_b127, 0x01_b12b, 0x01_b12f, 0x01_b134])?;
            c.xmm[2] = [0; 16];
            c.edx = c.eax;
            if let Some(transfer) = animation_step(c, g)? {
                return Ok(transfer);
            }
        }
        0x01_b201 => {
            load_ss(c, g, 0, at(c.esp, 0x1c))?;
            store_ss(c, g, 0, at(c.esi, 0x10))?;
        }
        _ => return no_resume(pc, c, g),
    }
    if animation_next(c, g)? {
        return animation_loop(c, g);
    }
    animations_end(c, g)
}

fn animation_loop(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        let pending = g.u32(at(c.esp, 0x10))?;
        c.ecx = bsf(c, c.ecx, pending);
        g.set_u32(at(c.esp, 0x14), c.ecx)?;
        c.edi = g.u32(at(c.esp, 0x14))?;
        c.eax = c.edi;
        c.eax = shl(c, c.eax, 6);
        c.esi = at(c.eax, c.ebp).wrapping_add(0x1320);
        c.eax = g.u32(c.esi)?;
        cmp(c, c.eax, u32::MAX);
        if !equal(c) {
            x87(c, g, 0x01_b0e4, Some(at(c.esi, 0x18)))?;
            c.xmm[2] = [0; 16];
            x87(c, g, 0x01_b0ea, None)?;
            c.edx = zero(c);
            x87(c, g, 0x01_b0ee, Some(0x45_dbdc))?;
            x87(c, g, 0x01_b0f4, None)?;
            x87(c, g, 0x01_b0f6, None)?;
            store_ss(c, g, 2, at(c.esp, 0x24))?;
            if !above(c) {
                c.ecx = g.u32(0x4e_3b44)?;
                x87(c, g, 0x01_b106, Some(at(c.esi, 0x18)))?;
                c.eax = and(c, c.eax, 0xffff);
                c.eax = shl(c, c.eax, 4);
                c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
                x87(c, g, 0x01_b115, Some(at(c.edx, 0x44)))?;
                return g.call(c, 0x37_3b6a, 0x01_b11d);
            }
            if let Some(transfer) = animation_step(c, g)? {
                return Ok(transfer);
            }
        }
        if !animation_next(c, g)? {
            return animations_end(c, g);
        }
    }
}

/// One live record from 0x1b14a; the transfer when it has a new frame to show.
fn animation_step(c: &mut CpuAbi, g: &mut Guest) -> Fault<Option<TransferAbi>> {
    let flags = byte(g, at(c.esi, 4))?;
    test8(c, flags & 1);
    if equal(c) {
        low8(&mut c.eax, byte(g, 0x4b_a019)?);
        test8(c, c.eax);
        let frozen = !equal(c);
        c.xmm[0] = c.xmm[2];
        if !frozen {
            load_ss(c, g, 0, at(c.esi, 0x14))?;
            sse_rm(c, g, 0x01_b161, SseOp::AddSs, 0, at(c.ebp, 0x2c))?;
            sse_rm(c, g, 0x01_b166, SseOp::SubSs, 0, 0x45_dbbc)?;
            let value = low_ss(c, 0);
            comiss(c, 0x01_b16e, 2, value)?;
            if above(c) {
                c.xmm[0] = c.xmm[2];
            } else {
                load_ss(c, g, 1, 0x45_dc10)?;
                let limit = low_ss(c, 1);
                comiss(c, 0x01_b180, 0, limit)?;
                if above(c) {
                    c.xmm[0] = c.xmm[1];
                }
            }
        }
        store_ss(c, g, 0, at(c.esp, 0x24))?;
    }
    load_ss(c, g, 3, at(c.esp, 0x24))?;
    store_ss(c, g, 3, at(c.esp, 0x18))?;
    load_ss(c, g, 0, at(c.esp, 0x18))?;
    floor_eax(c, g, [0x01_b1a0, 0x01_b1a4, 0x01_b1a8, 0x01_b1ad])?;
    sse(c, 0x01_b1be, SseOp::Cvtsi2ss, 0, c.eax)?;
    let value = low_ss(c, 0);
    comiss(c, 0x01_b1c2, 2, value)?;
    if above(c) {
        c.xmm[0] = c.xmm[2];
    } else {
        load_ss(c, g, 1, 0x45_dc0c)?;
        let limit = low_ss(c, 1);
        comiss(c, 0x01_b1d4, 0, limit)?;
        if above(c) {
            c.xmm[0] = c.xmm[1];
        }
    }
    load_ss(c, g, 1, at(c.esi, 0x10))?;
    let value = low_ss(c, 0).into();
    c.eax = sse_value(c, 0x01_b1e1, SseOp::Cvttss2si, &[value])? as u32;
    sse(c, 0x01_b1e5, SseOp::Cvtsi2ss, 0, c.eax)?;
    let frame = low_ss(c, 0);
    comiss(c, 0x01_b1e9, 1, frame)?;
    store_ss(c, g, 0, at(c.esp, 0x1c))?;
    if !above(c) {
        return Ok(None);
    }
    c.eax = g.u32(c.esi)?;
    push(c, g, c.edi)?;
    c.ecx = c.edx;
    c.xmm[2] = c.xmm[3];
    g.call(c, 0x01_43c0, 0x01_b201).map(Some)
}

/// Clear this record's pending bit; true while bits remain.
fn animation_next(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.eax = 1;
    c.ecx = c.edi;
    c.eax = shl(c, c.eax, c.ecx);
    c.eax = !c.eax;
    c.ebx = and(c, c.ebx, c.eax);
    g.set_u32(at(c.esp, 0x10), c.ebx)?;
    Ok(!equal(c))
}

fn animations_end(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    animations_return(c, g)
}

fn animations_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = add(c, c.esp, 0x10);
    g.ret(c, 4)
}
