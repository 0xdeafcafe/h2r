//! The per-pass parameter walks: each entry evaluates an animated function into
//! a register constant, a render state or a device call.

use super::*;

/// The dirty mask of the register constants.
const DIRTY: u32 = 0x40_7490;
/// The register constants, 32 per stage.
const CONSTANTS: u32 = 0x40_4dd0;

/// The function record of the parameter at `[c.EBX|EBP]`: EAX is the pass data,
/// ECX the record index.
fn record(c: &mut CpuAbi, g: &Guest, element: u32, third: u32) -> Fault {
    c.ecx = byte(g, at(element, third))?;
    c.edx = g.u32(at(c.eax, 0x50))?;
    c.ecx = half(g, at(c.edx, times(c.ecx, 2)))?;
    c.edx = g.u32(at(c.eax, 0x48))?;
    Ok(())
}

/// The evaluated scalar remapped through the range at `range + 4`.
fn remap(c: &mut CpuAbi, g: &mut Guest, range: u32, pc: u32, slot: u32) -> Fault {
    let kind = byte(g, at(range, 1))?;
    test8(c, kind & 0xf0);
    let raw = !equal(c);
    store_ss(c, g, 0, slot)?;
    if raw {
        return Ok(());
    }
    c.xmm[3] = [0; 16];
    let value = low_ss(c, 0);
    comiss(c, pc, 3, value)?;
    let under = above(c);
    load_ss(c, g, 2, at(range, 4))?;
    load_ss(c, g, 1, at(range, 8))?;
    if under {
        c.xmm[0] = c.xmm[3];
    } else {
        load_ss(c, g, 3, 0x45_dbc0)?;
        let one = low_ss(c, 3);
        comiss(c, pc + 0x17, 0, one)?;
        if above(c) {
            c.xmm[0] = c.xmm[3];
        }
    }
    sse_rr(c, pc + 0x1f, SseOp::SubSs, 1, 2)?;
    sse_rr(c, pc + 0x23, SseOp::MulSs, 1, 0)?;
    sse_rr(c, pc + 0x27, SseOp::AddSs, 1, 2)?;
    store_ss(c, g, 1, slot)?;
    Ok(())
}

fn store_constant(g: &mut Guest, index: u32, dirty: u32, value: u32) -> Fault {
    g.set_u32(DIRTY, dirty)?;
    g.set_u32(at(CONSTANTS, times(index, 4)), value)
}

/// The pixel walk uses EDI for the dirty mask, the stage walk EBX.
/// A fault on the scalar load or either store exposes that register.
fn scalar_constant(
    c: &mut CpuAbi,
    g: &mut Guest,
    slot: u32,
    sampler: bool,
    float: bool,
    dirty: fn(&mut CpuAbi) -> &mut u32,
) -> Fault {
    if !sampler {
        c.ecx = g.u32(at(0x43_e5e8, times(c.edx, 4)))?;
    }
    *dirty(c) = g.u32(DIRTY)?;
    if sampler {
        c.ecx = c.eax;
        c.esi = shl(c, 1, c.ecx);
    }
    let mask = if sampler { c.esi } else { c.ecx };
    let integer_sampler = sampler && !float;
    if integer_sampler {
        c.ecx = g.u32(at(c.esp, slot))?;
    }
    let merged = *dirty(c) | mask;
    *dirty(c) = merged;
    c.eax = shl(c, c.eax, 5);
    c.eax = add(c, c.eax, c.edx);
    let value = if integer_sampler {
        c.ecx
    } else {
        c.edx = g.u32(at(c.esp, slot))?;
        c.edx
    };
    store_constant(g, c.eax, merged, value)
}

/// The scalar at `[esp + from]` scaled into the top byte of `[esp + out]`.
fn alpha(c: &mut CpuAbi, g: &mut Guest, from: u32, scale: u32, out: u32, pcs: [u32; 4]) -> Fault {
    load_ss(c, g, 0, 0x45_dc38)?;
    let scale = at(c.esp, scale);
    let out = at(c.esp, out);
    store_ss(c, g, 0, scale)?;
    g.set_u32(out, 0)?;
    x87(c, g, pcs[0], Some(at(c.esp, from)))?;
    x87(c, g, pcs[1], Some(scale))?;
    x87(c, g, pcs[2], None)?;
    x87(c, g, pcs[3], Some(out))?;
    let value = g.u32(out)?;
    g.set_u32(out, value << 24)?;
    shl(c, value, 24);
    Ok(())
}

/// `xor`, `and 0xffffff`, `xor`: keep the low 24 bits of `old` and take the
/// top byte of `new`.
fn merge(c: &mut CpuAbi, value: u32, keep: u32) -> u32 {
    let mixed = and(c, value, 0xff_ffff);
    let r = mixed ^ keep;
    test(c, r);
    r
}

// ---- 0x17b60 ----

const STATE_INT: [u32; 28] = [
    0x01_7cd3, 0x01_7cea, 0x01_7d01, 0x01_7d18, 0x01_7d2f, 0x01_7d46, 0x01_7d5d, 0x01_7d74,
    0x01_7d8b, 0x01_7da2, 0x01_7db9, 0x01_7dd0, 0x01_7de7, 0x01_7dfe, 0x01_7e15, 0x01_7e2c,
    0x01_7e43, 0x01_7e5a, 0x01_7e71, 0x01_7e88, 0x01_7e9f, 0x01_7eb6, 0x01_7ecd, 0x01_7ee4,
    0x01_7efb, 0x01_7f12, 0x01_7f29, 0x01_7f40,
];
const STATE_FLOAT: [u32; 28] = [
    0x01_7fc0, 0x01_7fd7, 0x01_7fee, 0x01_8005, 0x01_801c, 0x01_8033, 0x01_804a, 0x01_8061,
    0x01_8078, 0x01_808f, 0x01_80a6, 0x01_80bd, 0x01_80d4, 0x01_80eb, 0x01_8102, 0x01_8119,
    0x01_8130, 0x01_8147, 0x01_815e, 0x01_8175, 0x01_818c, 0x01_81a3, 0x01_81ba, 0x01_81d1,
    0x01_81e8, 0x01_81ff, 0x01_8216, 0x01_822d,
];
const STATE_COLOUR: [u32; 28] = [
    0x01_8339, 0x01_834c, 0x01_835f, 0x01_8372, 0x01_8385, 0x01_8398, 0x01_83ab, 0x01_83be,
    0x01_83d1, 0x01_83e4, 0x01_83f7, 0x01_840a, 0x01_841d, 0x01_8430, 0x01_8443, 0x01_8456,
    0x01_8469, 0x01_847c, 0x01_848f, 0x01_84a2, 0x01_84b5, 0x01_84c8, 0x01_84d8, 0x01_84e8,
    0x01_84f8, 0x01_8508, 0x01_8518, 0x01_8528,
];
/// Where every device call of the walk ends up.
const STATE_NEXT: u32 = 0x01_8538;

pub(super) fn states(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 8))?;
    c.eax = half(g, c.eax)?;
    c.esp = sub(c, c.esp, 0x18);
    test(c, c.eax & 0xfe00);
    if below_or_equal(c) {
        return states_return(c, g);
    }
    c.edx = g.u32(at(c.esp, 0x1c))?;
    c.edx = g.u32(at(c.edx, 0xc))?;
    c.edx = g.u32(at(c.edx, 0x58))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.eax = shr(c, c.eax, 9);
    test(c, c.eax);
    let empty = less_or_equal(c);
    push(c, g, c.ebx)?;
    c.ebx = at(c.edx, times(c.ecx, 4));
    g.set_u32(at(c.esp, 0x10), 0)?;
    if empty {
        c.ebx = pop(c, g)?;
        return states_return(c, g);
    }
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    state_entry(c, g)
}

fn state_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x2c))?;
    c.eax = g.u32(at(c.eax, 0xc))?;
    record(c, g, c.ebx, 3)?;
    c.edi = byte(g, c.ebx)?;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.ecx = signed_half(g, at(c.edx, times(c.ecx, 4)))?;
    c.edx = g.u32(at(c.eax, 0x40))?;
    c.ecx = times(c.ecx, 5);
    c.esi = g.u32(at(c.edx, times(c.ecx, 4)))?;
    c.eax = at(c.edx, times(c.ecx, 4));
    low8(&mut c.ecx, byte(g, at(c.ebx, 1))?);
    c.edx = g.u32(at(c.eax, 4))?;
    cmp8(c, c.ecx, 1);
    let keyed = equal(c);
    c.ecx = g.u32(at(c.eax, 8))?;
    c.ebp = at(c.eax, 0xc);
    push(c, g, c.ecx)?;
    c.edi = times(c.edi, 4).wrapping_add(0x46_7020);
    c.eax = c.ebp;
    push(c, g, c.edx)?;
    g.call(c, 0x01_b230, if keyed { 0x01_7bf7 } else { 0x01_82d4 })
}

fn state_scalar(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = g.u32(at(c.ebp, 4))?;
    let slot = at(c.esp, 0x10);
    remap(c, g, c.ebp, 0x01_7c09, slot)?;
    c.eax = byte(g, at(c.edi, 3))?;
    c.eax = sub(c, c.eax, 0);
    if equal(c) {
        alpha(
            c,
            g,
            0x10,
            0x20,
            0x18,
            [0x01_825e, 0x01_8262, 0x01_8266, 0x01_8268],
        )?;
        c.esi = half(g, c.edi)?;
        c.eax = g.u32(at(c.esp, 0x18))?;
        c.edi = g.u32(at(0x40_7498, times(c.esi, 4)))?;
        c.edi ^= c.eax;
        test(c, c.edi);
        c.edi = merge(c, c.edi, c.eax);
        return state_computed(c, g);
    }
    c.eax = dec(c, c.eax);
    if equal(c) {
        c.esi = half(g, c.edi)?;
        cmp(c, c.esi, 0x5c);
        if less(c) {
            c.edi = g.u32(at(c.esp, 0x10))?;
            return state_set(c, g);
        }
        cmp(c, c.esi, 0x88);
        if less(c) {
            c.eax = g.u32(DIRTY)?;
            c.edx = g.u32(at(0x43_e4d0, times(c.esi, 4)))?;
            c.eax = or(c, c.eax, c.edx);
            g.set_u32(DIRTY, c.eax)?;
            c.eax = g.u32(at(c.esp, 0x10))?;
            g.set_u32(at(0x40_7498, times(c.esi, 4)), c.eax)?;
            return state_next(c, g);
        }
        if equal(c) {
            c.eax = g.u32(at(c.esp, 0x10))?;
            c.ecx = g.u32(0x40_7488)?;
            g.set_u32(at(c.ecx, 0x790), c.eax)?;
            return state_fog(c, g);
        }
        return state_chain(c, g, &STATE_FLOAT, Some(0x10));
    }
    c.eax = dec(c, c.eax);
    if !equal(c) {
        return state_next(c, g);
    }
    let out = at(c.esp, 0x14);
    x87(c, g, 0x01_7c55, Some(at(c.esp, 0x10)))?;
    x87(c, g, 0x01_7c59, Some(out))?;
    c.esi = half(g, c.edi)?;
    cmp(c, c.esi, 0x5c);
    if less(c) {
        c.edi = g.u32(out)?;
        return state_set(c, g);
    }
    cmp(c, c.esi, 0x88);
    if less(c) {
        c.ecx = g.u32(DIRTY)?;
        c.eax = g.u32(at(0x43_e4d0, times(c.esi, 4)))?;
        c.ecx = or(c, c.ecx, c.eax);
        g.set_u32(DIRTY, c.ecx)?;
        c.ecx = g.u32(at(c.esp, 0x14))?;
        g.set_u32(at(0x40_7498, times(c.esi, 4)), c.ecx)?;
        return state_next(c, g);
    }
    if equal(c) {
        c.eax = g.u32(at(c.esp, 0x14))?;
        c.edx = g.u32(0x40_7488)?;
        g.set_u32(at(c.edx, 0x790), c.eax)?;
        return state_fog(c, g);
    }
    state_chain(c, g, &STATE_INT, Some(0x14))
}

fn state_fog(c: &mut CpuAbi, g: &mut Guest) -> Step {
    or_memory(c, g, DIRTY, 0x4000)?;
    g.set_u32(0x40_76b8, c.eax)?;
    state_next(c, g)
}

/// The colour path's value in EDI, from 0x18289.
fn state_computed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.esi, 0x5c);
    if less(c) {
        return state_set(c, g);
    }
    cmp(c, c.esi, 0x88);
    if less(c) {
        c.eax = g.u32(DIRTY)?;
        c.ecx = g.u32(at(0x43_e4d0, times(c.esi, 4)))?;
        c.eax = or(c, c.eax, c.ecx);
        g.set_u32(DIRTY, c.eax)?;
        g.set_u32(at(0x40_7498, times(c.esi, 4)), c.edi)?;
        return state_next(c, g);
    }
    if equal(c) {
        c.eax = g.u32(DIRTY)?;
        c.edx = g.u32(0x40_7488)?;
        c.eax = or(c, c.eax, 0x4000);
        g.set_u32(at(c.edx, 0x790), c.edi)?;
        g.set_u32(DIRTY, c.eax)?;
        g.set_u32(0x40_76b8, c.edi)?;
        return state_next(c, g);
    }
    state_chain(c, g, &STATE_COLOUR, None)
}

/// A simple render state, set through 0x3f5cf0.
fn state_set(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(0x43_e6f0, times(c.esi, 4)))?;
    c.edx = c.edi;
    g.call(c, 0x3f_5cf0, 0x01_829c)
}

/// The states with their own device call. `value` is the stack slot the call's
/// argument is loaded from, or EDI.
fn state_chain(c: &mut CpuAbi, g: &mut Guest, resumes: &[u32; 28], value: Option<u32>) -> Step {
    for (i, &(code, target)) in CHAIN.iter().enumerate() {
        cmp(c, c.esi, code);
        if !equal(c) {
            continue;
        }
        let argument = match value {
            None => c.edi,
            Some(slot) => {
                let v = g.u32(at(c.esp, slot))?;
                // The load rotates through EAX, ECX and EDX.
                let first = if slot == 0x14 { 0 } else { 2 };
                match (i + first) % 3 {
                    0 => c.eax = v,
                    1 => c.ecx = v,
                    _ => c.edx = v,
                }
                v
            }
        };
        push(c, g, argument)?;
        let resume = resumes.get(i).copied().unwrap_or(STATE_NEXT);
        return g.call(c, target, resume);
    }
    state_next(c, g)
}

fn state_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 0x30))?;
    c.edx = half(g, c.ecx)?;
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ebx = add(c, c.ebx, 4);
    c.eax = inc(c, c.eax);
    c.edx = shr(c, c.edx, 9);
    cmp(c, c.eax, c.edx);
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    if less(c) {
        return state_entry(c, g);
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    states_return(c, g)
}

fn states_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 0x18);
    g.ret(c, 8)
}

pub(super) fn states_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_7bf7 => state_scalar(c, g),
        0x01_82d4 => {
            store_ss(c, g, 0, at(c.esp, 0x24))?;
            c.eax = g.u32(at(c.esp, 0x24))?;
            push(c, g, c.eax)?;
            c.ecx = c.ebp;
            g.call(c, 0x13_bc00, 0x01_82e6)
        }
        0x01_82e6 => {
            c.esi = half(g, c.edi)?;
            c.edi = g.u32(at(0x40_7498, times(c.esi, 4)))?;
            c.ecx = g.u32(at(0x40_7498, times(c.esi, 4)))?;
            c.edi ^= c.eax;
            test(c, c.edi);
            c.edi = merge(c, c.edi, c.ecx);
            state_computed(c, g)
        }
        0x01_829c => {
            g.set_u32(at(0x40_7498, times(c.esi, 4)), c.edi)?;
            state_next(c, g)
        }
        STATE_NEXT => state_next(c, g),
        pc if STATE_INT.contains(&pc)
            || STATE_FLOAT.contains(&pc)
            || STATE_COLOUR.contains(&pc) =>
        {
            state_next(c, g)
        }
        _ => no_resume(pc, c, g),
    }
}

// ---- 0x18560 ----

pub(super) fn pixel_constants(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 8))?;
    c.eax = half(g, c.eax)?;
    c.esp = sub(c, c.esp, 0x18);
    test(c, c.eax & 0xfe00);
    if below_or_equal(c) {
        return pixel_return(c, g);
    }
    c.edx = g.u32(at(c.esp, 0x1c))?;
    c.edx = g.u32(at(c.edx, 0xc))?;
    c.edx = g.u32(at(c.edx, 0x58))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.eax = shr(c, c.eax, 9);
    test(c, c.eax);
    let empty = less_or_equal(c);
    push(c, g, c.ebp)?;
    c.ebp = at(c.edx, times(c.ecx, 4));
    g.set_u32(at(c.esp, 0x10), 0)?;
    if empty {
        c.ebp = pop(c, g)?;
        return pixel_return(c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    pixel_entry(c, g)
}

fn pixel_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x2c))?;
    c.eax = g.u32(at(c.eax, 0xc))?;
    record(c, g, c.ebp, 3)?;
    c.edi = byte(g, at(c.ebp, 1))?;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.ecx = signed_half(g, at(c.edx, times(c.ecx, 4)))?;
    c.edx = g.u32(at(c.eax, 0x40))?;
    c.ecx = times(c.ecx, 5);
    c.esi = g.u32(at(c.edx, times(c.ecx, 4)))?;
    c.eax = at(c.edx, times(c.ecx, 4));
    let kind = byte(g, at(c.ebp, 2))?;
    cmp8(c, kind, 1);
    let keyed = equal(c);
    c.edi = times(c.edi, 4).wrapping_add(0x46_703c);
    c.ebx = at(c.eax, 0xc);
    if keyed {
        c.ecx = g.u32(at(c.eax, 8))?;
        c.edx = g.u32(at(c.eax, 4))?;
        push(c, g, c.ecx)?;
        push(c, g, c.edx)?;
        c.eax = c.ebx;
        g.call(c, 0x01_b230, 0x01_85f6)
    } else {
        c.edx = g.u32(at(c.eax, 8))?;
        c.ecx = g.u32(at(c.eax, 4))?;
        push(c, g, c.edx)?;
        push(c, g, c.ecx)?;
        c.eax = c.ebx;
        g.call(c, 0x01_b230, 0x01_880c)
    }
}

fn pixel_scalar(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = g.u32(at(c.ebx, 4))?;
    let slot = at(c.esp, 0x10);
    remap(c, g, c.ebx, 0x01_8608, slot)?;
    c.eax = byte(g, at(c.edi, 3))?;
    c.eax = sub(c, c.eax, 0);
    if equal(c) {
        alpha(
            c,
            g,
            0x10,
            0x20,
            0x18,
            [0x01_87c5, 0x01_87c9, 0x01_87cd, 0x01_87cf],
        )?;
        c.eax = byte(g, c.ebp)?;
        c.edx = half(g, c.edi)?;
        c.ecx = c.eax;
        c.ecx = shl(c, c.ecx, 5);
        c.ecx = add(c, c.ecx, c.edx);
        c.ebx = g.u32(at(CONSTANTS, times(c.ecx, 4)))?;
        c.ecx = g.u32(at(c.esp, 0x18))?;
        c.ebx ^= c.ecx;
        test(c, c.ebx);
        c.ebx = merge(c, c.ebx, c.ecx);
        return pixel_computed(c, g);
    }
    c.eax = dec(c, c.eax);
    let float = equal(c);
    let value = if float {
        0x10
    } else {
        c.eax = dec(c, c.eax);
        if !equal(c) {
            return pixel_next(c, g);
        }
        x87(c, g, 0x01_8654, Some(at(c.esp, 0x10)))?;
        x87(c, g, 0x01_8658, Some(at(c.esp, 0x14)))?;
        0x14
    };
    c.edx = half(g, c.edi)?;
    cmp(c, c.edx, 0xc);
    let sampler = less(c);
    c.eax = byte(g, c.ebp)?;
    if !sampler {
        cmp(c, c.edx, 0x16);
    }
    if sampler || less(c) {
        scalar_constant(c, g, value, sampler, float, |c| &mut c.edi)?;
        return pixel_next(c, g);
    }
    cmp(c, c.edx, 0x1c);
    if equal(c) {
        c.ecx = g.u32(at(c.esp, value))?;
        push(c, g, c.ecx)?;
        c.esi = c.eax;
        return g.call(c, 0x3f_5d20, if float { 0x01_8771 } else { 0x01_86d4 });
    }
    cmp(c, c.edx, 0x1d);
    if equal(c) {
        c.ebx = g.u32(at(c.esp, value))?;
        return g.call(c, 0x3f_5ea0, if float { 0x01_8784 } else { 0x01_86e7 });
    }
    cmp(c, c.edx, 0x1e);
    if equal(c) {
        c.ebx = g.u32(at(c.esp, value))?;
        return g.call(c, 0x3f_5ef0, if float { 0x01_8797 } else { 0x01_86fa });
    }
    cmp(c, c.edx, 0x1b);
    if greater(c) {
        return pixel_next(c, g);
    }
    c.ecx = g.u32(at(c.esp, value))?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    g.call(c, 0x3f_5e30, 0x01_88d2)
}

#[test]
fn a_failed_dirty_store_exposes_the_computed_index_and_mask() {
    let mut g = Guest::new();
    g.map_zeroed(DIRTY & !0xfff, 0x1000, runtime::guest::Permissions::READ)
        .unwrap();
    let mut c = CpuAbi {
        eax: 2,
        edx: 1,
        ebx: 0x1234,
        ..CpuAbi::default()
    };
    let fault = pixel_computed(&mut c, &mut g).unwrap_err();
    assert_eq!((fault.addr, fault.access), (DIRTY, Access::Write));
    assert_eq!((c.eax, c.ecx, c.esi, c.edi), (65, 2, 4, 4));
}

/// The colour paths' value in EBX, from 0x1884d.
fn pixel_computed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.edx, 0xc);
    if less(c) {
        c.edi = g.u32(DIRTY)?;
        c.ecx = c.eax;
        c.esi = shl(c, 1, c.ecx);
        c.eax = shl(c, c.eax, 5);
        c.edi = or(c, c.edi, c.esi);
        c.eax = add(c, c.eax, c.edx);
        store_constant(g, c.eax, c.edi, c.ebx)?;
        return pixel_next(c, g);
    }
    cmp(c, c.edx, 0x16);
    if less(c) {
        c.edi = g.u32(DIRTY)?;
        c.ecx = g.u32(at(0x43_e5e8, times(c.edx, 4)))?;
        c.eax = shl(c, c.eax, 5);
        c.edi = or(c, c.edi, c.ecx);
        c.eax = add(c, c.eax, c.edx);
        store_constant(g, c.eax, c.edi, c.ebx)?;
        return pixel_next(c, g);
    }
    cmp(c, c.edx, 0x1c);
    if equal(c) {
        c.esi = c.eax;
        push(c, g, c.ebx)?;
        return g.call(c, 0x3f_5d20, 0x01_88ac);
    }
    cmp(c, c.edx, 0x1d);
    if equal(c) {
        return g.call(c, 0x3f_5ea0, 0x01_88b8);
    }
    cmp(c, c.edx, 0x1e);
    if equal(c) {
        return g.call(c, 0x3f_5ef0, 0x01_88c4);
    }
    cmp(c, c.edx, 0x1b);
    if greater(c) {
        return pixel_next(c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.edx)?;
    g.call(c, 0x3f_5e30, 0x01_88d2)
}

fn pixel_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x30))?;
    c.ecx = half(g, c.edx)?;
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ebp = add(c, c.ebp, 4);
    c.eax = inc(c, c.eax);
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    if less(c) {
        return pixel_entry(c, g);
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ebp = pop(c, g)?;
    pixel_return(c, g)
}

fn pixel_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = add(c, c.esp, 0x18);
    g.ret(c, 8)
}

pub(super) fn pixel_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_85f6 => pixel_scalar(c, g),
        0x01_880c => {
            store_ss(c, g, 0, at(c.esp, 0x24))?;
            c.edx = g.u32(at(c.esp, 0x24))?;
            push(c, g, c.edx)?;
            c.ecx = c.ebx;
            g.call(c, 0x13_bc00, 0x01_881e)
        }
        0x01_881e => {
            c.edx = half(g, c.edi)?;
            c.ecx = c.eax;
            c.eax = byte(g, c.ebp)?;
            c.esi = c.eax;
            c.esi = shl(c, c.esi, 5);
            c.esi = add(c, c.esi, c.edx);
            c.ebx = g.u32(at(CONSTANTS, times(c.esi, 4)))?;
            c.ebx ^= c.ecx;
            test(c, c.ebx);
            c.ecx = c.eax;
            c.ecx = shl(c, c.ecx, 5);
            c.ecx = add(c, c.ecx, c.edx);
            c.esi = g.u32(at(CONSTANTS, times(c.ecx, 4)))?;
            c.ebx = merge(c, c.ebx, c.esi);
            pixel_computed(c, g)
        }
        0x01_86d4 | 0x01_86e7 | 0x01_86fa | 0x01_8771 | 0x01_8784 | 0x01_8797 | 0x01_88ac
        | 0x01_88b8 | 0x01_88c4 | 0x01_88d2 => pixel_next(c, g),
        _ => no_resume(pc, c, g),
    }
}

// ---- 0x1ab50 ----

pub(super) fn stage_constants(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 8))?;
    c.eax = half(g, c.eax)?;
    c.esp = sub(c, c.esp, 0x10);
    test(c, c.eax & 0xfe00);
    let none = below_or_equal(c);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x18))?;
    if none {
        return stage_return(c, g);
    }
    c.edx = g.u32(at(c.ebp, 0x20))?;
    c.edx = g.u32(at(c.edx, 0x3c))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0x1ff);
    c.eax = shr(c, c.eax, 9);
    test(c, c.eax);
    let empty = less_or_equal(c);
    push(c, g, c.edi)?;
    c.edi = at(c.edx, times(c.ecx, 4));
    g.set_u32(at(c.esp, 0x10), 0)?;
    if empty {
        c.edi = pop(c, g)?;
        return stage_return(c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    stage_entry(c, g)
}

fn stage_entry(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = byte(g, at(c.edi, 1))?;
    let kind = byte(g, at(c.edi, 2))?;
    cmp8(c, kind, 1);
    let direct = equal(c);
    c.eax = byte(g, at(c.edi, 3))?;
    c.ecx = times(c.ecx, 4).wrapping_add(0x46_703c);
    if !direct {
        c.eax = add(c, c.eax, 0x16);
        c.edx = times(c.eax, 3);
        c.eax = at(c.ebp, times(c.edx, 4));
        push(c, g, c.eax)?;
        return g.call(c, 0x13_1ed0, 0x01_ad8a);
    }
    load_ss(c, g, 0, at(c.ebp, times(c.eax, 4)).wrapping_add(0x5c))?;
    c.eax = byte(g, at(c.ecx, 3))?;
    c.eax = sub(c, c.eax, 0);
    let colour = equal(c);
    store_ss(c, g, 0, at(c.esp, 0x24))?;
    if colour {
        alpha(
            c,
            g,
            0x24,
            0x1c,
            0x14,
            [0x01_ad43, 0x01_ad47, 0x01_ad4b, 0x01_ad4d],
        )?;
        c.eax = byte(g, c.edi)?;
        c.edx = half(g, c.ecx)?;
        c.ecx = c.eax;
        c.ecx = shl(c, c.ecx, 5);
        c.ecx = add(c, c.ecx, c.edx);
        c.ebx = g.u32(at(CONSTANTS, times(c.ecx, 4)))?;
        c.ecx = g.u32(at(c.esp, 0x14))?;
        c.ebx ^= c.ecx;
        test(c, c.ebx);
        c.ebx = merge(c, c.ebx, c.ecx);
        return stage_computed(c, g);
    }
    c.eax = dec(c, c.eax);
    let float = equal(c);
    let value = if float {
        0x24
    } else {
        c.eax = dec(c, c.eax);
        if !equal(c) {
            return stage_next(c, g);
        }
        x87(c, g, 0x01_abd4, Some(at(c.esp, 0x24)))?;
        x87(c, g, 0x01_abd8, Some(at(c.esp, 0x10)))?;
        0x10
    };
    c.edx = half(g, c.ecx)?;
    cmp(c, c.edx, 0xc);
    let sampler = less(c);
    c.eax = byte(g, c.edi)?;
    if !sampler {
        cmp(c, c.edx, 0x16);
    }
    if sampler || less(c) {
        scalar_constant(c, g, value, sampler, float, |c| &mut c.ebx)?;
        return stage_next(c, g);
    }
    cmp(c, c.edx, 0x1c);
    if equal(c) {
        c.ecx = g.u32(at(c.esp, value))?;
        push(c, g, c.ecx)?;
        c.esi = c.eax;
        return g.call(c, 0x3f_5d20, if float { 0x01_acef } else { 0x01_ac53 });
    }
    cmp(c, c.edx, 0x1d);
    if equal(c) {
        c.ebx = g.u32(at(c.esp, value))?;
        return g.call(c, 0x3f_5ea0, if float { 0x01_ad02 } else { 0x01_ac66 });
    }
    cmp(c, c.edx, 0x1e);
    if equal(c) {
        c.ebx = g.u32(at(c.esp, value))?;
        return g.call(c, 0x3f_5ef0, if float { 0x01_ad15 } else { 0x01_ac79 });
    }
    cmp(c, c.edx, 0x1b);
    if greater(c) {
        return stage_next(c, g);
    }
    c.ecx = g.u32(at(c.esp, value))?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    g.call(c, 0x3f_5e30, 0x01_ae40)
}

/// The colour paths' value in EBX, from 0x1adbb.
fn stage_computed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.edx, 0xc);
    if less(c) {
        c.ecx = c.eax;
        c.esi = shl(c, 1, c.ecx);
        c.ecx = g.u32(DIRTY)?;
        c.eax = shl(c, c.eax, 5);
        c.ecx = or(c, c.ecx, c.esi);
        c.eax = add(c, c.eax, c.edx);
        store_constant(g, c.eax, c.ecx, c.ebx)?;
        return stage_next(c, g);
    }
    cmp(c, c.edx, 0x16);
    if less(c) {
        c.esi = g.u32(DIRTY)?;
        c.ecx = g.u32(at(0x43_e5e8, times(c.edx, 4)))?;
        c.eax = shl(c, c.eax, 5);
        c.esi = or(c, c.esi, c.ecx);
        c.eax = add(c, c.eax, c.edx);
        store_constant(g, c.eax, c.esi, c.ebx)?;
        return stage_next(c, g);
    }
    cmp(c, c.edx, 0x1c);
    if equal(c) {
        c.esi = c.eax;
        push(c, g, c.ebx)?;
        return g.call(c, 0x3f_5d20, 0x01_ae1a);
    }
    cmp(c, c.edx, 0x1d);
    if equal(c) {
        return g.call(c, 0x3f_5ea0, 0x01_ae26);
    }
    cmp(c, c.edx, 0x1e);
    if equal(c) {
        return g.call(c, 0x3f_5ef0, 0x01_ae32);
    }
    cmp(c, c.edx, 0x1b);
    if greater(c) {
        return stage_next(c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.edx)?;
    g.call(c, 0x3f_5e30, 0x01_ae40)
}

fn stage_next(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x28))?;
    c.ecx = half(g, c.edx)?;
    c.eax = g.u32(at(c.esp, 0x18))?;
    c.edi = add(c, c.edi, 4);
    c.eax = inc(c, c.eax);
    c.ecx = shr(c, c.ecx, 9);
    cmp(c, c.eax, c.ecx);
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    if less(c) {
        return stage_entry(c, g);
    }
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.edi = pop(c, g)?;
    stage_return(c, g)
}

fn stage_return(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebp = pop(c, g)?;
    c.esp = add(c, c.esp, 0x10);
    g.ret(c, 8)
}

pub(super) fn stage_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        0x01_ad8a => {
            c.edx = half(g, c.ecx)?;
            c.esi = c.eax;
            c.eax = byte(g, c.edi)?;
            c.ecx = c.eax;
            c.ecx = shl(c, c.ecx, 5);
            c.ecx = add(c, c.ecx, c.edx);
            c.ebx = g.u32(at(CONSTANTS, times(c.ecx, 4)))?;
            c.ecx = c.eax;
            c.ecx = shl(c, c.ecx, 5);
            c.ebx ^= c.esi;
            test(c, c.ebx);
            c.ecx = add(c, c.ecx, c.edx);
            c.esi = g.u32(at(CONSTANTS, times(c.ecx, 4)))?;
            c.ebx = and(c, c.ebx, 0xff_ffff);
            c.esp = add(c, c.esp, 4);
            c.ebx ^= c.esi;
            test(c, c.ebx);
            stage_computed(c, g)
        }
        0x01_ac53 | 0x01_ac66 | 0x01_ac79 | 0x01_acef | 0x01_ad02 | 0x01_ad15 | 0x01_ae1a
        | 0x01_ae26 | 0x01_ae32 | 0x01_ae40 => stage_next(c, g),
        _ => no_resume(pc, c, g),
    }
}
