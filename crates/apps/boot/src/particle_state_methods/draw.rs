//! Draw packet setup and first-person filtering. Material interfaces and
//! device state changes stay at the original call boundaries.
use super::*;

pub(super) fn render_transparent(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x173c90 {
        c.eax = arg(c, m, 4)?;
        c.ecx = r(m, c.eax, 4)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(c.eax)?;
        push(c, m, 0)?;
        push(c, m, 15)?;
        push(c, m, c.ecx)?;
        return m.call(c, 0x174f80, 0x173ca4);
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn build_opaque(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x173cb0 {
        c.edx = arg(c, m, 4)?;
        c.eax = c.edx as i16 as u32;
        push(c, m, c.esi)?;
        c.esi = m.u32(TAGS)?;
        c.eax = shl(c, c.eax, 4);
        c.eax = r(m, c.esi, c.eax)?;
        if matches!(c.eax, 0x5052544d | 0x70727433) {
            cmp(c, c.eax, c.eax);
            return m.call(c, 0x137bd0, 0x173ce9);
        }
        c.edx = tag_offset(c, c.edx);
        c.ecx = r(m, c.edx.wrapping_add(c.esi), 8)?;
        c.eax = r(m, c.ecx, 0x24)?;
    } else if pc == 0x173ce9 {
        c.edx = m.u32(c.eax)?;
        c.ecx = c.eax;
        return m.call(c, r(m, c.edx, 0x28)?, 0x173cf0);
    } else {
        c.esi = m.u32(TAGS)?;
    }
    // Resolve the shader template, pass and implementation through the
    // packed first-index fields in its postprocess blocks.
    c.eax = tag_offset(c, m.u32(c.eax)?);
    c.ecx = r(m, c.eax.wrapping_add(c.esi), 8)?;
    c.ecx = r(m, c.ecx, 0x5c)?;
    c.eax = arg(c, m, 16)?;
    c.edx = c.eax.wrapping_mul(5);
    c.eax = r(m, c.ecx, 4)?;
    c.edx = word(m, c.eax.wrapping_add(c.edx.wrapping_mul(2)))?.into();
    c.eax = arg(c, m, 20)?;
    c.edx = add(c, c.edx & 0x1ff, c.eax);
    c.eax = r(m, c.ecx, 12)?;
    c.eax = word(m, c.eax.wrapping_add(c.edx.wrapping_mul(2)))?.into();
    c.edx = arg(c, m, 24)?;
    c.eax = add(c, c.eax & 0x1ff, c.edx);
    c.edx = c.eax.wrapping_mul(5);
    c.eax = r(m, c.ecx, 20)?;
    c.ecx = tag_offset(c, r(m, c.eax.wrapping_add(c.edx.wrapping_mul(2)), 4)?);
    c.edx = r(m, c.ecx.wrapping_add(c.esi), 8)?;
    c.eax = r(m, c.edx, 32)?;
    c.ecx = r(m, c.eax, 4)?;
    c.eax = arg(c, m, 32)?;
    low_word(&mut c.edx, word(m, c.esp.wrapping_add(28))?);
    w(m, c.eax, 16, c.ecx)?;
    c.ecx = 0;
    logic_flags(c, 0);
    m.set_u8(c.eax.wrapping_add(5), 3)?;
    m.set_u8(c.eax.wrapping_add(4), 0)?;
    set_word(m, c.eax.wrapping_add(8), 7)?;
    w(m, c.eax, 20, 0)?;
    set_word(m, c.eax.wrapping_add(6), c.edx as u16)?;
    w(m, c.eax, 12, NONE)?;
    low(&mut c.eax, 1);
    c.esi = pop(c, m)?;
    m.ret(c, 28)
}

pub(super) fn render_opaque(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x173d80 {
        c.eax = m.u32(SYSTEMS)?;
        c.ecx = r(m, c.eax, 0x44)?;
        push(c, m, c.esi)?;
        c.esi = slot(c, arg(c, m, 28)?, 0x54);
        c.esi = add(c, c.esi, c.ecx);
        push(c, m, c.edi)?;
        c.edi = r(m, c.esi, 0x30)?;
        cmp(c, c.edi, NONE);
        if c.edi != NONE {
            push(c, m, c.ebx)?;
            c.ebx = arg(c, m, 32)?;
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 32)?;
        }
    } else {
        c.edi = r(m, c.edi, 12)?;
        cmp(c, c.edi, NONE);
        if c.edi == NONE {
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
        }
    }
    if c.edi != NONE {
        c.ecx = m.u32(LOCATIONS)?;
        c.edx = r(m, c.ecx, 0x44)?;
        c.edi = slot(c, c.edi, 0x34);
        push(c, m, c.ebx)?;
        c.edi = add(c, c.edi, c.edx);
        push(c, m, c.ebp)?;
        push(c, m, c.edi)?;
        return m.call(c, 0x174f80, 0x173dcc);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 28)
}

pub(super) fn render(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x174f80 => {
            reserve(c, 16);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.ecx = c.esi;
            return m.call(c, 0x1751d0, 0x174f8d);
        }
        0x174f8d => {
            c.edx = r(m, c.eax, 4)?;
            return m.call(c, 0x137bd0, 0x174f95);
        }
        0x174f95 => {
            c.ecx = signed_word(m, c.esi.wrapping_add(32))?;
            c.edi = m.u32(0x4b9f8c)?;
            c.ebp = c.eax;
            return m.call(c, 0x16e210, 0x174fa6);
        }
        0x174fa6 | 0x174fb1 => {
            if pc == 0x174fa6 {
                low(&mut c.ebx, c.eax as u8);
                if !test8(c, c.ebx as u8) {
                    return m.call(c, 0x25ca0, 0x174fb1);
                }
            }
            c.ecx = arg(c, m, 40)?;
            c.edx = arg(c, m, 36)?;
            c.eax = m.u32(c.ebp)?;
            push(c, m, c.ecx)?;
            c.ecx = arg(c, m, 36)?;
            push(c, m, c.edx)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            c.ecx = c.ebp;
            return m.call(c, r(m, c.eax, 0x2c)?, 0x174fc9);
        }
        0x174fc9 => {
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            let skipped = test8(c, c.ebx as u8);
            c.ebx = pop(c, m)?;
            if !skipped {
                return restore_constant(c, m);
            }
        }
        _ => debug_assert_eq!(pc, 0x17505b),
    }
    release(c, 16);
    m.ret(c, 12)
}

fn restore_constant(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, 0, m.u32(0x45dbdc)?);
    load(c, 1, m.u32(0x4b9fa4)?);
    if above(c, 0x174fe4, 0, scalar(c, 1))? {
        c.xmm[1] = c.xmm[0];
    }
    load(c, 2, m.u32(0x45dbc0)?);
    load(c, 3, m.u32(0x4b9ff8)?);
    c.xmm[0] = c.xmm[2];
    sse(c, 0x174fff, SseOp::DivSs, 0, scalar(c, 1))?;
    c.xmm[1] = [0; 16];
    sse(c, 0x175006, SseOp::MulSs, 3, scalar(c, 0))?;
    c.xmm[0] = c.xmm[1];
    sse(c, 0x17500d, SseOp::SubSs, 0, scalar(c, 3))?;
    if above(c, 0x175011, 1, scalar(c, 0))? {
        store(c, m, 0, 1)?;
    } else {
        let clipped = above(c, 0x17501d, 0, scalar(c, 2))?;
        store(c, m, 0, 2)?;
        if !clipped {
            store(c, m, 0, 0)?;
        }
    }
    load(c, 0, m.u32(0x4b9f18)?);
    store(c, m, 8, 0)?;
    load(c, 0, m.u32(0x4b9f9c)?);
    c.edx = c.esp;
    c.ecx = 15;
    store(c, m, 4, 1)?;
    store(c, m, 12, 0)?;
    m.call(c, 0x3f71d0, 0x17505b)
}

pub(super) fn submit_systems(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x174220 => {
            reserve(c, 20);
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(SYSTEMS)?;
            c.edx = 0;
            logic_flags(c, 0);
            c.ecx = c.edi;
            m.call(c, 0x16bc00, 0x174234)
        }
        0x174234 | 0x1743e4 => current(c, m, pc == 0x174234),
        0x17427d => {
            let cluster = word(m, c.esi.wrapping_add(32))?;
            low_word(&mut c.ecx, cluster);
            cmp16(c, cluster, c.ebp as u16);
            if cluster == c.ebp as u16 {
                return next(c, m);
            }
            c.eax = u32::from(word(m, c.eax.wrapping_add(0x16))?) >> 9;
            if !test8(c, c.eax as u8 & 1) {
                c.edx = cluster as i16 as u32;
                c.eax = 1u32.wrapping_shl(c.edx);
                c.ecx = sar(c, c.edx, 5);
                if !test(c, r(m, 0x5481a4, c.ecx.wrapping_mul(4))? & c.eax) {
                    return m.call(c, 0x3eb20, 0x1742b7);
                }
            }
            consider(c, m)
        }
        0x1742b7 => {
            if test8(c, c.eax as u8) {
                consider(c, m)
            } else {
                next(c, m)
            }
        }
        0x1742db => {
            cmp(c, c.edi, c.ebp);
            w(m, c.esp, 20, c.eax)?;
            if c.edi != c.ebp {
                c.eax = m.u32(0x4ea93c)?;
                c.ecx = r(m, c.eax, 0x44)?;
                c.edx = slot(c, c.edi, 0x190);
                c.ebp = r(m, c.edx.wrapping_add(c.ecx), 0x58)?;
            }
            c.esi = m.u32(0x4b9ed8)?;
            low(&mut c.ebx, 0);
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                c.eax = c.esi;
                return m.call(c, 0x155760, 0x174311);
            }
            classify(c, m)
        }
        0x174311 => {
            if !test(c, c.eax) {
                low(&mut c.ebx, 1);
            }
            classify(c, m)
        }
        0x17433f => {
            let related = test8(c, c.eax as u8);
            c.esi = m.u32(0x4b9ed8)?;
            submit_if_visible(c, m, related)
        }
        _ => next(c, m),
    }
}

fn current(c: &mut CpuAbi, m: &mut Guest, first: bool) -> Step {
    if first {
        c.ebp = NONE;
    }
    cmp(c, c.eax, c.ebp);
    c.ecx = c.ebp;
    if c.eax != c.ebp {
        c.ecx = r(m, c.edi, 0x24)?;
        c.edx = r(m, c.edi, 0x44)?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = signed_word(m, c.ecx.wrapping_add(c.edx))? << 16 | c.eax;
    }
    cmp(c, c.ecx, c.ebp);
    w(m, c.esp, if first { 8 } else { 16 }, c.ecx)?;
    if c.ecx == c.ebp {
        if !first {
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
        }
        c.edi = pop(c, m)?;
        c.ebp = pop(c, m)?;
        release(c, 20);
        return m.ret(c, 4);
    }
    if first {
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
    }
    c.esi = arg(c, m, 16)?;
    c.ebx = r(m, c.edi, 0x44)?;
    c.esi &= 0xffff;
    logic_flags(c, c.esi);
    w(m, c.esp, 32, c.esi)?;
    c.esi = imul(c, c.esi, 0x54);
    c.esi = add(c, c.esi, c.ebx);
    c.ecx = c.esi;
    m.call(c, 0x1751d0, 0x17427d)
}

fn next(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 16)?;
    c.ebp = NONE;
    cmp(c, c.eax, c.ebp);
    if c.eax == c.ebp {
        c.edx = 0;
        logic_flags(c, 0);
    } else {
        c.edx = inc(c, arg(c, m, 32)?);
    }
    c.edi = m.u32(SYSTEMS)?;
    c.ecx = c.edi;
    m.call(c, 0x16bc00, 0x1743e4)
}

fn consider(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let parent = r(m, c.esi, 0x4c)?;
    cmp(c, parent, c.ebp);
    if parent != c.ebp {
        return next(c, m);
    }
    let location = r(m, c.esi, 0x30)?;
    cmp(c, location, c.ebp);
    if location == c.ebp {
        return next(c, m);
    }
    c.edi = r(m, c.esi, 24)?;
    c.ecx = c.esi;
    m.call(c, 0x1751d0, 0x1742db)
}

fn classify(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let special = test8(c, c.ebx as u8);
    let first = c.ebp != NONE && c.esi == c.ebp;
    if first {
        m.set_u8(c.esp.wrapping_add(24), 1)?;
    }
    if !first || !special {
        m.set_u8(c.esp.wrapping_add(24), 0)?;
    }
    if special {
        cmp(c, c.edi, NONE);
        if c.edi != NONE {
            push(c, m, c.esi)?;
            c.eax = c.edi;
            return m.call(c, 0x17afd0, 0x17433f);
        }
    }
    submit_if_visible(c, m, false)
}

fn submit_if_visible(c: &mut CpuAbi, m: &mut Guest, related: bool) -> Step {
    low(&mut c.ecx, u8::from(related));
    if !related {
        logic_flags(c, 0);
    }
    let first = m.u8(c.esp.wrapping_add(24))?;
    low(&mut c.edx, first);
    let pass = m.u8(c.esp.wrapping_add(40))?;
    low(&mut c.eax, u8::from(first == pass));
    test_byte(c, first);
    m.set_u8(c.esp.wrapping_add(28), 0)?;
    if first != 0 {
        cmp(c, c.esi, NONE);
        if c.esi != NONE {
            c.edx = m.u32(0x4ed284)?;
            c.esi = imul(c, c.esi, 0x94);
            let held = word(m, c.esi.wrapping_add(c.edx).wrapping_add(0x42))?;
            cmp16(c, held, 0xffff);
            if held != 0xffff {
                c.eax = arg(c, m, 20)?;
                let flag = (m.u8(c.eax.wrapping_add(0x16))? >> 6) & 1;
                low(&mut c.eax, flag);
                test_byte(c, flag);
            }
        }
        c.ecx = arg(c, m, 20)?;
        let layer = word(m, c.ecx.wrapping_add(12))?;
        cmp16(c, layer, 0);
        if layer != 0 {
            m.set_u8(c.esp.wrapping_add(28), 1)?;
        }
    } else if test8(c, c.ecx as u8) {
        c.edx = arg(c, m, 20)?;
        let kind = word(m, c.edx.wrapping_add(18))?;
        cmp16(c, kind, 2);
        if kind == 2 {
            return next(c, m);
        }
    }
    if !test8(c, c.eax as u8) {
        return next(c, m);
    }
    c.eax = arg(c, m, 28)?;
    c.ecx = arg(c, m, 24)?;
    c.edx = arg(c, m, 16)?;
    push(c, m, 0)?;
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    m.call(c, 0x174420, 0x1743c3)
}
