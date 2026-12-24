//! Shader setup: resolve the shader's pass, cache its records and submit the
//! pass, stage by stage.

use super::*;

/// The calls that only pass through to the next instruction, by return address.
const PASS: u32 = 0x01_6bd1;

pub(super) fn setup(c: &mut CpuAbi, g: &mut Guest) -> Step {
    push(c, g, c.ecx)?;
    c.edx = g.u32(at(c.esp, 0xc))?;
    c.ecx = g.u32(0x4e_3b44)?;
    push(c, g, c.ebx)?;
    c.ebx = c.edx as u16 as i16 as u32;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x10))?;
    c.ebx = shl(c, c.ebx, 4);
    c.eax = g.u32(at(c.ebx, c.ecx))?;
    cmp(c, c.eax, 0x5052_544d);
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    let mut particle = equal(c);
    if !particle {
        cmp(c, c.eax, 0x7072_7433);
        particle = equal(c);
    }
    if particle {
        return g.call(c, 0x13_7bd0, PASS);
    }
    plain_template(c, g)?;
    select_pass(c, g)
}

/// The definition pointer of the plain tag EDX, in EAX.
fn plain_template(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = and(c, c.edx, 0xffff);
    c.edx = shl(c, c.edx, 4);
    c.eax = g.u32(at(c.edx, c.ecx).wrapping_add(8))?;
    c.eax = g.u32(at(c.eax, 0x24))?;
    Ok(())
}

/// From 0x16bde: find the pass for this layer and compare the cached keys.
fn select_pass(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(c.eax)?;
    c.esi = g.u32(at(c.esp, 0x20))?;
    c.edi = g.u32(at(c.esp, 0x24))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.edx = g.u32(at(c.edx, 0x5c))?;
    c.eax = g.u32(at(c.edx, 4))?;
    c.esi = times(c.esi, 5);
    c.esi = shl(c, c.esi, 1);
    c.eax = half(g, at(c.esi, c.eax))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.edi);
    c.edi = g.u32(at(c.edx, 0xc))?;
    c.eax = half(g, at(c.edi, times(c.eax, 2)))?;
    c.edi = g.u32(at(c.esp, 0x28))?;
    c.edx = g.u32(at(c.edx, 0x14))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.edi);
    c.edi = g.u32(at(c.esp, 0x2c))?;
    c.eax = times(c.eax, 5);
    c.edi = imul(c, c.edi, 0x132);
    c.eax = g.u32(at(c.edx, times(c.eax, 2)).wrapping_add(4))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.eax = g.u32(at(c.edx, 0x20))?;
    let base = g.u32(at(c.eax, 4))?;
    c.edi = add(c, c.edi, base);
    let cached = g.u32(at(c.ebp, 0x24))?;
    cmp(c, c.edi, cached);
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    let mut changed = !equal(c);
    if !changed {
        let cached = g.u32(at(c.ebp, 0x20))?;
        cmp(c, c.eax, cached);
        set_byte(g, at(c.esp, 0x18), 0)?;
        changed = !equal(c);
    }
    if changed {
        set_byte(g, at(c.esp, 0x18), 1)?;
    }
    c.eax = g.u32(c.ebp)?;
    c.edx = g.u32(at(c.esp, 0x1c))?;
    load_ss(c, g, 1, at(c.esp, 0x30))?;
    cmp(c, c.edx, c.eax);
    let differs = u32::from(!equal(c));
    set_byte(g, at(c.esp, 0x1c), differs)?;
    let zero_word = g.u32(0x45_dbd8)?;
    comiss(c, 0x01_6c6e, 1, zero_word)?;
    let positive = above(c);
    g.set_u32(at(c.ebp, 4), c.eax)?;
    g.set_u32(c.ebp, c.edx)?;
    if positive {
        load_ss(c, g, 0, 0x45_dbc0)?;
        sse_rr(c, 0x01_6c85, SseOp::DivSs, 0, 1)?;
    } else {
        load_ss(c, g, 0, 0x45_de10)?;
    }
    store_ss(c, g, 0, at(c.esp, 0x30))?;
    x87(c, g, 0x01_6c99, Some(at(c.esp, 0x30)))?;
    c.eax = zero(c);
    x87(c, g, 0x01_6c9f, None)?;
    store_ss(c, g, 0, at(c.ebp, 0x28))?;
    x87(c, g, 0x01_6ca6, None)?;
    x87(c, g, 0x01_6ca8, None)?;
    x87(c, g, 0x01_6caa, Some(0x44_a04c))?;
    x87(c, g, 0x01_6cb0, Some(at(c.ebp, 0x2c)))?;
    g.set_u32(at(c.ebp, 0x58), c.eax)?;
    set_byte(g, at(c.ebp, 0x1514), c.eax)?;
    g.set_u32(at(c.ebp, 0x1518), c.eax)?;
    g.set_u32(at(c.ebp, 0x151c), c.eax)?;
    low8(&mut c.eax, byte(g, at(c.esp, 0x18))?);
    test8(c, c.eax);
    if equal(c) {
        low8(&mut c.eax, byte(g, at(c.esp, 0x1c))?);
        test8(c, c.eax);
        if equal(c) {
            return flush(c, g);
        }
    }
    c.ebx = g.u32(at(c.ebx, c.ecx))?;
    cmp(c, c.ebx, 0x5052_544d);
    let mut particle = equal(c);
    if !particle {
        cmp(c, c.ebx, 0x7072_7433);
        particle = equal(c);
    }
    if particle {
        return g.call(c, 0x13_7bd0, 0x01_6d06);
    }
    plain_template(c, g)?;
    cache_pass(c, g)
}

/// From 0x16d13: cache the pass records and submit its bitmaps.
fn cache_pass(c: &mut CpuAbi, g: &mut Guest) -> Step {
    g.set_u32(at(c.ebp, 0xc), c.eax)?;
    c.eax = g.u32(c.eax)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.ecx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    c.eax = g.u32(at(c.ecx, 0x5c))?;
    g.set_u32(at(c.ebp, 0x10), c.eax)?;
    c.edx = g.u32(at(c.eax, 4))?;
    c.ecx = g.u32(at(c.ebp, 0x10))?;
    c.ebx = g.u32(at(c.esp, 0x28))?;
    c.eax = at(c.edx, c.esi);
    g.set_u32(at(c.ebp, 0x14), c.eax)?;
    c.eax = half(g, c.eax)?;
    c.edx = g.u32(at(c.ecx, 0xc))?;
    c.ecx = g.u32(at(c.ecx, 0x14))?;
    c.esi = g.u32(at(c.esp, 0x24))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.esi);
    c.eax = half(g, at(c.edx, times(c.eax, 2)))?;
    c.edx = g.u32(at(c.esp, 0x2c))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.ebx);
    c.eax = times(c.eax, 5);
    c.eax = at(c.ecx, times(c.eax, 2));
    g.set_u32(at(c.ebp, 0x18), c.eax)?;
    c.eax = half(g, at(c.eax, 8))?;
    c.eax = and(c, c.eax, 0x1ff);
    c.eax = add(c, c.eax, c.edx);
    c.edx = times(c.eax, 3);
    c.eax = g.u32(at(c.ebp, 0x10))?;
    c.ecx = g.u32(at(c.eax, 0x1c))?;
    c.edx = at(c.ecx, times(c.edx, 2));
    g.set_u32(at(c.ebp, 0x1c), c.edx)?;
    for (source, target, register) in [
        (0x48_506c, 0x30, 1),
        (0x48_5070, 0x34, 3),
        (0x48_509c, 0x38, 6),
        (0x48_50a0, 0x3c, 1),
    ] {
        or_mask(c, g, source, target, register)?;
    }
    c.ecx = g.u32(0x48_505c)?;
    or_memory(c, g, at(c.ebp, 0x40), c.ecx)?;
    c.edx = g.u32(at(c.ebp, 0x1c))?;
    push(c, g, c.edx)?;
    c.esi = c.ebp;
    g.call(c, 0x01_6f60, 0x01_6dca)
}

/// One `or [ebp+target], [source]`, with the retail register pairing.
fn or_mask(c: &mut CpuAbi, g: &mut Guest, source: u32, target: u32, register: u32) -> Fault {
    let address = at(c.ebp, target);
    let (mask, old) = match source {
        0x48_506c => {
            c.eax = g.u32(source)?;
            c.ecx = g.u32(address)?;
            (c.eax, c.ecx)
        }
        0x48_5070 => {
            c.ebx = g.u32(address)?;
            c.ecx = g.u32(source)?;
            (c.ecx, c.ebx)
        }
        0x48_509c => {
            c.edx = g.u32(source)?;
            c.esi = g.u32(address)?;
            (c.edx, c.esi)
        }
        _ => {
            c.ecx = g.u32(address)?;
            c.eax = g.u32(source)?;
            (c.eax, c.ecx)
        }
    };
    let merged = or(c, old, mask);
    match register {
        1 => c.ecx = merged,
        3 => c.ebx = merged,
        _ => c.esi = merged,
    }
    g.set_u32(address, merged)
}

/// From 0x16dd8: when the pass changed, reload its states and constants.
fn reload(c: &mut CpuAbi, g: &mut Guest) -> Step {
    low8(&mut c.eax, byte(g, at(c.esp, 0x18))?);
    test8(c, c.eax);
    if equal(c) {
        return flush(c, g);
    }
    c.eax = g.u32(at(c.ebp, 0x24))?;
    test(c, c.eax);
    if !equal(c) {
        c.ecx = g.u32(at(c.ebp, 0x20))?;
        test(c, c.ecx);
        if !equal(c) {
            c.eax = add(c, c.eax, 0x11c);
            push(c, g, c.eax)?;
            push(c, g, c.ebp)?;
            return g.call(c, 0x01_8900, 0x01_6dfa);
        }
    }
    cache_keys(c, g)
}

/// From 0x16dfa.
fn cache_keys(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 0x10))?;
    g.set_u32(at(c.ebp, 0x24), c.edi)?;
    g.set_u32(at(c.ebp, 0x20), c.ecx)?;
    c.edx = g.u32(at(c.edi, 0x10c))?;
    g.set_u32(at(c.ebp, 0x44), c.edx)?;
    c.eax = g.u32(at(c.edi, 0x110))?;
    g.set_u32(at(c.ebp, 0x48), c.eax)?;
    c.ecx = g.u32(at(c.edi, 0x104))?;
    g.set_u32(at(c.ebp, 0x4c), c.ecx)?;
    c.edx = g.u32(at(c.edi, 0x108))?;
    g.set_u32(at(c.ebp, 0x50), c.edx)?;
    c.eax = g.u32(at(c.edi, 0x114))?;
    c.edi = add(c, c.edi, 2);
    push(c, g, c.edi)?;
    push(c, g, c.ebp)?;
    g.set_u32(at(c.ebp, 0x54), c.eax)?;
    g.call(c, 0x01_8900, 0x01_6e3b)
}

/// From 0x16e49: flush, then copy or rebuild the constants.
fn flush(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = c.ebp;
    g.call(c, 0x01_ae70, 0x01_6e50)
}

fn flushed(c: &mut CpuAbi, g: &mut Guest) -> Step {
    low8(&mut c.ebx, byte(g, at(c.esp, 0x18))?);
    test8(c, c.ebx);
    let mut dirty = !equal(c);
    if !dirty {
        c.edx = g.u32(at(c.ebp, 0x54))?;
        let mask = g.u32(at(c.ebp, 0x58))?;
        test(c, mask & c.edx);
        dirty = !equal(c);
    }
    if dirty {
        c.eax = g.u32(at(c.ebp, 0x24))?;
        set_byte(g, at(c.ebp, 0x1514), 1)?;
        let flags = byte(g, at(c.eax, 0xf7))?;
        test8(c, flags & 0xfe);
        if !equal(c) {
            c.esi = c.ebp;
            return g.call(c, 0x01_ba00, 0x01_6e8c);
        }
        c.esi = at(c.eax, 6);
        c.edi = at(c.ebp, 0x1424);
        c.ecx = 0x3c;
        copy(c, g)?;
    }
    samplers(c, g)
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

/// From 0x16e8c.
fn samplers(c: &mut CpuAbi, g: &mut Guest) -> Step {
    test8(c, c.ebx);
    let mut run = !equal(c);
    if !run {
        low8(&mut c.eax, byte(g, at(c.esp, 0x1c))?);
        test8(c, c.eax);
        run = !equal(c);
    }
    if !run {
        c.eax = g.u32(at(c.ebp, 0x54))?;
        let mask = g.u32(at(c.ebp, 0x58))?;
        test(c, mask & c.eax);
        run = !equal(c);
    }
    if run {
        c.ecx = g.u32(at(c.ebp, 0x1c))?;
        c.ecx = add(c, c.ecx, 2);
        push(c, g, c.ecx)?;
        c.eax = c.ebp;
        return g.call(c, 0x01_7170, 0x01_6eae);
    }
    stages(c, g)
}

/// From 0x16eae.
fn stages(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = g.u32(at(c.esp, 0x2c))?;
    c.esi = g.u32(at(c.esp, 0x28))?;
    c.ecx = g.u32(at(c.esp, 0x24))?;
    c.eax = g.u32(at(c.esp, 0x20))?;
    push(c, g, c.ebp)?;
    g.call(c, 0x01_74d0, 0x01_6ec4)
}

fn finish_setup(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 0x1c)
}

pub(super) fn setup_resume(pc: u32, c: &mut CpuAbi, g: &mut Guest) -> Step {
    match pc {
        PASS => {
            c.edx = g.u32(c.eax)?;
            c.ecx = c.eax;
            let target = g.u32(at(c.edx, 0x28))?;
            g.call(c, target, 0x01_6bd8)
        }
        0x01_6bd8 => {
            c.ecx = g.u32(0x4e_3b44)?;
            select_pass(c, g)
        }
        0x01_6d06 => {
            c.edx = g.u32(c.eax)?;
            c.ecx = c.eax;
            let target = g.u32(at(c.edx, 0x28))?;
            g.call(c, target, 0x01_6d0d)
        }
        0x01_6d0d => {
            c.ecx = g.u32(0x4e_3b44)?;
            cache_pass(c, g)
        }
        0x01_6dca => {
            c.eax = g.u32(at(c.ebp, 0x1c))?;
            c.eax = add(c, c.eax, 4);
            push(c, g, c.eax)?;
            c.eax = c.ebp;
            g.call(c, 0x01_7000, 0x01_6dd8)
        }
        0x01_6dd8 => reload(c, g),
        0x01_6dfa => cache_keys(c, g),
        0x01_6e3b => {
            c.ecx = g.u32(at(c.ebp, 0x24))?;
            c.ecx = add(c, c.ecx, 4);
            push(c, g, c.ecx)?;
            c.edx = c.ebp;
            g.call(c, 0x01_89a0, 0x01_6e49)
        }
        0x01_6e49 => flush(c, g),
        0x01_6e50 => flushed(c, g),
        0x01_6e8c => samplers(c, g),
        0x01_6eae => stages(c, g),
        0x01_6ec4 => {
            c.edx = g.u32(at(c.ebp, 0x24))?;
            push(c, g, c.edx)?;
            c.ebx = c.ebp;
            g.call(c, 0x01_8a90, 0x01_6ecf)
        }
        0x01_6ecf => {
            c.eax = g.u32(at(c.ebp, 0x24))?;
            c.eax = add(c, c.eax, 0x124);
            push(c, g, c.eax)?;
            push(c, g, c.ebp)?;
            g.call(c, 0x01_9be0, 0x01_6ede)
        }
        0x01_6ede => {
            c.ecx = g.u32(at(c.ebp, 0x24))?;
            c.ecx = add(c, c.ecx, 0x122);
            push(c, g, c.ecx)?;
            c.esi = c.ebp;
            g.call(c, 0x01_9ca0, 0x01_6eef)
        }
        0x01_6eef => {
            c.edx = g.u32(at(c.ebp, 0x24))?;
            c.edx = add(c, c.edx, 0x11e);
            push(c, g, c.edx)?;
            g.call(c, 0x01_a170, 0x01_6efe)
        }
        0x01_6efe => {
            c.eax = g.u32(at(c.ebp, 0x24))?;
            c.eax = add(c, c.eax, 0x120);
            push(c, g, c.eax)?;
            push(c, g, c.ebp)?;
            g.call(c, 0x01_ab50, 0x01_6f0d)
        }
        0x01_6f0d => {
            c.ecx = g.u32(at(c.esp, 0x28))?;
            c.eax = g.u32(at(c.esp, 0x20))?;
            push(c, g, c.ecx)?;
            c.ecx = g.u32(at(c.esp, 0x28))?;
            push(c, g, c.ebp)?;
            c.ebx = c.edi;
            g.call(c, 0x01_7420, 0x01_6f22)
        }
        0x01_6f22 => g.call(c, 0x01_8d70, 0x01_6f27),
        0x01_6f27 => g.call(c, 0x01_8e80, 0x01_6f2c),
        0x01_6f2c => {
            push(c, g, c.ebp)?;
            g.call(c, 0x01_b0a0, 0x01_6f32)
        }
        0x01_6f32 => g.call(c, 0x01_cf50, 0x01_6f37),
        0x01_6f37 => {
            low8(&mut c.eax, byte(g, at(c.ebp, 0x1514))?);
            test8(c, c.eax);
            if equal(c) {
                push(c, g, c.ebp)?;
                return g.call(c, 0x01_8ee0, 0x01_6f54);
            }
            g.call(c, 0x01_b050, 0x01_6f46)
        }
        0x01_6f46 | 0x01_6f54 => finish_setup(c, g),
        _ => no_resume(pc, c, g),
    }
}
