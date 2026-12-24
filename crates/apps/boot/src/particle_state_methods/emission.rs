//! Resolve only missing property inputs, then pulse or directly populate
//! a system's location list. External emitters own the particle data.
use super::*;

pub(super) fn update_state_list(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x173ba0 {
        push(c, m, c.ebx)?;
        c.ebx = arg(c, m, 8)?;
        logic_flags(c, c.ebx);
        push(c, m, c.ebp)?;
        c.ebp = arg(c, m, 28)?;
        w(m, c.esp, 28, 0)?;
        if c.ebx != 0 {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
        }
    } else {
        logic_flags(c, c.ebx);
        w(m, c.ebp, c.edi.wrapping_mul(4), scalar(c, 0))?;
        if c.ebx == 0 {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
    }
    if c.ebx == 0 {
        c.ebp = pop(c, m)?;
        c.ebx = pop(c, m)?;
        return m.ret(c, 20);
    }
    let mask = arg(c, m, 20)?;
    c.eflags = c.eflags & !0x8d5 | u32::from(mask == 0) << 6;
    c.eflags_defined = c.eflags_defined & !0x8d5 | 0x40;
    if mask != 0 {
        c.ecx = mask.trailing_zeros();
    }
    w(m, c.esp, 36, c.ecx)?;
    c.edi = arg(c, m, 36)?;
    c.esi = arg(c, m, 32)?;
    c.edx = arg(c, m, 28)?;
    c.ecx = c.edi;
    c.eax = shl(c, 1, c.ecx);
    c.ecx = arg(c, m, 24)?;
    c.ebx &= !c.eax;
    logic_flags(c, c.ebx);
    c.eax = c.edi;
    w(m, c.esp, 20, c.ebx)?;
    m.call(c, 0x248df0, 0x173bf1)
}

pub(super) fn update_states(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x173c10 {
        c.eax = r(m, c.esi, 0x50)?;
        c.ecx = r(m, c.esi, 0x4c)?;
        c.edx = r(m, c.esi, 0x48)?;
        push(c, m, c.esi)?;
        push(c, m, c.eax)?;
        c.eax = r(m, c.esi, 0x44)?;
        push(c, m, c.ecx)?;
        c.eax = !c.eax;
        push(c, m, c.edx)?;
        c.eax &= c.edi;
        logic_flags(c, c.eax);
        push(c, m, c.eax)?;
        return m.call(c, 0x173ba0, 0x173c2a);
    }
    let ready = r(m, c.esi, 0x44)? | c.edi;
    w(m, c.esi, 0x44, ready)?;
    logic_flags(c, ready);
    m.ret(c, 0)
}

pub(super) fn shader_context_function(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ecx)?;
    c.eax = arg(c, m, 12)?;
    c.eax = sub(c, c.eax, 0x3000577);
    c.xmm[0] = [0; 16];
    store(c, m, 0, 0)?;
    let pc = if c.eax == 0 {
        c.edx = arg(c, m, 8)?;
        load(c, 0, r(m, c.edx, 4)?);
        store(c, m, 0, 0)?;
        0x173c86
    } else {
        c.eax = sub(c, c.eax, 0xa000127);
        if c.eax == 0 {
            c.ecx = arg(c, m, 8)?;
            load(c, 0, r(m, c.ecx, 0x28)?);
            store(c, m, 0, 0)?;
            0x173c71
        } else {
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                c.eax = arg(c, m, 8)?;
                load(c, 0, r(m, c.eax, 0x2c)?);
                store(c, m, 0, 0)?;
                0x173c5c
            } else {
                0x173c86
            }
        }
    };
    scalar_math::fp(c, m, pc, 0x104, Code::Fld_m32fp, c.esp)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

pub(super) fn pulse(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x175270 => {
            reserve(c, 0x54);
            let flags = word(m, c.ebx.wrapping_add(12))? | 0x101;
            set_word(m, c.ebx.wrapping_add(12), flags)?;
            logic_flags(c, flags as i16 as u32);
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 0x5c)?;
            push(c, m, c.esi)?;
            c.esi = r(m, c.ebp, 8)?;
            c.edx = 0;
            c.eax = 0;
            c.ecx = 0;
            cmp(c, c.esi, NONE);
            push(c, m, c.edi)?;
            for at in [0x50, 0x54, 0x58, 0x5c] {
                w(m, c.esp, at, 0)?;
            }
            if c.esi == NONE {
                return m.call(c, 0x248620, 0x1752a3);
            }
            return pulse_inputs(c, m);
        }
        0x1752a3 => {
            cmp(c, c.eax, NONE);
            w(m, c.ebp, 8, c.eax)?;
            if c.eax != NONE {
                c.ecx = m.u32(LOCATIONS)?;
                c.edx = r(m, c.ecx, 0x44)?;
                c.eax = slot(c, c.eax, 0x34);
                c.eax = add(c, c.eax, c.edx);
                c.edx = c.ebx.wrapping_add(0x34);
                c.esi = c.eax;
                push(c, m, c.edx)?;
                c.edi = c.ebx.wrapping_add(0x30);
                return m.call(c, 0x248d90, 0x1752d0);
            }
        }
        0x1752d0 => {
            c.eax = arg(c, m, 0x68)?;
            c.eax = add(c, c.eax, 0x28);
            c.ecx = m.u32(c.eax)?;
            c.esi = add(c, c.esi, 16);
            m.set_u32(c.esi, c.ecx)?;
            c.edx = r(m, c.eax, 4)?;
            w(m, c.esi, 4, c.edx)?;
            c.eax = r(m, c.eax, 8)?;
            w(m, c.esi, 8, c.eax)?;
            c.edx = arg(c, m, 0x58)?;
            c.ecx = arg(c, m, 0x54)?;
            c.eax = arg(c, m, 0x50)?;
            return pulse_inputs(c, m);
        }
        0x17535e => {
            c.ecx = arg(c, m, 0x50)?;
            c.eax = r(m, c.ebp, 4)?;
            c.ecx |= 0x1ffff;
            logic_flags(c, c.ecx);
            w(m, c.esp, 0x50, c.ecx)?;
            c.ecx = arg(c, m, 0x68)?;
            push(c, m, c.ecx)?;
            c.edx = c.esp.wrapping_add(16);
            push(c, m, c.edx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.eax)?;
            low(&mut c.eax, m.u8(c.esp.wrapping_add(0x7c))?);
            push(c, m, c.esi)?;
            return m.call(c, 0x248970, 0x175385);
        }
        _ => {
            c.ecx = r(m, c.esi, 12)?;
            w(m, c.ebp, 8, c.ecx)?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    release(c, 0x54);
    m.ret(c, 12)
}

fn pulse_inputs(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load(c, 0, r(m, c.ebp, 4)?);
    sse(c, 0x1752fb, SseOp::AddSs, 0, m.u32(c.ebp)?)?;
    sse(c, 0x175300, SseOp::MulSs, 0, r(m, c.ebx, 8)?)?;
    c.edi = m.u32(LOCATIONS)?;
    w(m, c.ebx, 4, scalar(c, 0))?;
    c.esi = r(m, c.ebp, 8)?;
    c.esi = slot(c, c.esi, 0x34);
    c.esi = add(c, c.esi, r(m, c.edi, 0x44)?);
    cmp(c, c.ebx, c.ecx);
    if c.ebx != c.ecx {
        c.ecx = c.ebx;
        c.eax &= 0xfffff98f;
        logic_flags(c, c.eax);
        w(m, c.esp, 0x54, c.ecx)?;
        w(m, c.esp, 0x50, c.eax)?;
    }
    cmp(c, c.esi, c.edx);
    if c.esi != c.edx {
        c.edx = c.esi;
        c.eax &= 0xfffecf7f;
        logic_flags(c, c.eax);
        w(m, c.esp, 0x58, c.edx)?;
        w(m, c.esp, 0x50, c.eax)?;
    }
    c.edi = c.esp.wrapping_add(12);
    push(c, m, c.edi)?;
    c.edi = arg(c, m, 0x60)?;
    push(c, m, c.edi)?;
    push(c, m, c.edx)?;
    c.eax = !c.eax;
    push(c, m, c.ecx)?;
    c.eax &= 0x1ffff;
    logic_flags(c, c.eax);
    push(c, m, c.eax)?;
    m.call(c, 0x173ba0, 0x17535e)
}

pub(super) fn get_active_particle_count(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1753a0 {
        push(c, m, c.esi)?;
        c.esi = r(m, c.eax, 0x30)?;
        push(c, m, c.edi)?;
        c.edi = 0;
        cmp(c, c.esi, NONE);
        if c.esi != NONE {
            c.ecx = m.u32(LOCATIONS)?;
            push(c, m, c.ebx)?;
            c.ebx = r(m, c.ecx, 0x44)?;
        }
    } else {
        c.esi = r(m, c.esi, 12)?;
        c.edi = c.edi.wrapping_add(c.eax);
        cmp(c, c.esi, NONE);
        if c.esi == NONE {
            c.ebx = pop(c, m)?;
        }
    }
    if c.esi != NONE {
        c.esi = slot(c, c.esi, 0x34);
        c.esi = add(c, c.esi, c.ebx);
        c.eax = c.esi;
        return m.call(c, 0x248d50, 0x1753d2);
    }
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn release_particles(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1753f0 {
        c.eax = r(m, c.ebx, 0x30)?;
        push(c, m, c.ebp)?;
        c.ebp = NONE;
        cmp(c, c.eax, c.ebp);
        if c.eax != c.ebp {
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(LOCATIONS)?;
        }
    } else {
        cmp(c, c.esi, c.ebp);
        c.eax = c.esi;
        if c.eax == c.ebp {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
        }
    }
    if c.eax != c.ebp {
        c.edx = r(m, c.edi, 0x44)?;
        c.ecx = slot(c, c.eax, 0x34);
        c.esi = r(m, c.edx.wrapping_add(c.ecx), 12)?;
        push(c, m, c.eax)?;
        return m.call(c, 0x2486e0, 0x17541b);
    }
    w(m, c.ebx, 0x30, c.ebp)?;
    w(m, c.ebx, 0x34, c.ebp)?;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

// Validate all three components by comparing each with its clamped value.
// Unordered inputs take the rejection path and preserve the comparison status.
fn vector_in_range(
    c: &mut CpuAbi,
    m: &Guest,
    base: u32,
    velocity: bool,
) -> Result<bool, GuestFault> {
    let instructions = if velocity {
        [
            (0x1754d0, 0x1754e6, 0x1754f2),
            (0x1754ff, 0x17550f, 0x17551c),
            (0x17552a, 0x175535, 0x175542),
        ]
    } else {
        [
            (0x175448, 0x175458, 0x175465),
            (0x175473, 0x175483, 0x175490),
            (0x17549e, 0x1754a9, 0x1754b6),
        ]
    };
    for (i, (lower, upper, compare)) in instructions.into_iter().enumerate() {
        let dst = usize::from(i != 2);
        let a = base.wrapping_add(i as u32 * 4);
        let below = above(c, lower, 0, m.u32(a)?)?;
        if velocity && i == 0 {
            load(c, 2, m.u32(0x445420)?);
        }
        if below {
            c.xmm[dst] = c.xmm[0];
        } else {
            load(c, dst, m.u32(a)?);
            let clipped = above(c, upper, dst, scalar(c, 2))?;
            c.xmm[dst] = c.xmm[2];
            if !clipped {
                load(c, dst, m.u32(a)?);
            }
        }
        sse(c, compare, SseOp::Ucomiss, dst, m.u32(a)?)?;
        let status = c.eflags & 0xd5 | 2;
        c.eax = c.eax & !0xff00 | status << 8;
        logic_flags(c, status & 0x44);
        if c.eflags & 4 != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn add_particle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x175430 => {
            load(c, 0, m.u32(0x45e30c)?);
            load(c, 2, m.u32(0x45de10)?);
            reserve(c, 0x54);
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 0x60)?;
            if !vector_in_range(c, m, c.ebp, false)? {
                return end_add(c, m, false);
            }
            c.ecx = arg(c, m, 0x64)?;
            load(c, 0, m.u32(0x45ddd4)?);
            if !vector_in_range(c, m, c.ecx, true)? {
                return end_add(c, m, false);
            }
            push(c, m, c.ebx)?;
            c.ebx = m.u32(LOCATIONS)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = arg(c, m, 0x68)?;
            c.eax = r(m, c.edi, 0x30)?;
            c.edi = c.edi.wrapping_add(0x30);
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return m.call(c, 0x248620, 0x17556d);
            }
        }
        0x17556d => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return end_add(c, m, true);
            }
            c.edx = r(m, c.ebx, 0x44)?;
            c.eax = slot(c, c.eax, 0x34);
            c.eax = add(c, c.eax, c.edx);
            c.esi = c.eax;
            c.eax = arg(c, m, 0x68)?;
            c.eax = add(c, c.eax, 0x34);
            push(c, m, c.eax)?;
            return m.call(c, 0x248d90, 0x175592);
        }
        0x175592 => {
            c.ecx = c.ebp;
            c.edx = m.u32(c.ecx)?;
            c.esi = add(c, c.esi, 16);
            m.set_u32(c.esi, c.edx)?;
            c.eax = r(m, c.ecx, 4)?;
            w(m, c.esi, 4, c.eax)?;
            c.ecx = r(m, c.ecx, 8)?;
            w(m, c.esi, 8, c.ecx)?;
        }
        0x1755eb => {
            c.eax = arg(c, m, 0x70)?;
            c.ecx = arg(c, m, 0x68)?;
            push(c, m, c.eax)?;
            push(c, m, c.ebp)?;
            push(c, m, c.ecx)?;
            c.edx = c.esp.wrapping_add(0x1c);
            push(c, m, c.edx)?;
            c.eax = c.ebx;
            return m.call(c, 0x248cc0, 0x175602);
        }
        _ => return end_add(c, m, true),
    }
    c.eax = m.u32(c.edi)?;
    cmp(c, c.eax, NONE);
    if c.eax == NONE {
        return end_add(c, m, true);
    }
    c.edx = r(m, c.ebx, 0x44)?;
    c.eax = slot(c, c.eax, 0x34);
    c.ecx = 0;
    c.eax = add(c, c.eax, c.edx);
    c.edx = arg(c, m, 0x68)?;
    w(m, c.esp, 0x5c, 0)?;
    w(m, c.esp, 0x60, 0)?;
    c.ebx = c.eax;
    w(m, c.esp, 0x58, c.edx)?;
    w(m, c.esp, 0x54, 0)?;
    if c.eax != 0 {
        w(m, c.esp, 0x5c, c.ebx)?;
        w(m, c.esp, 0x54, 0)?;
    }
    c.edi = 0x1ffff;
    c.esi = c.esp.wrapping_add(16);
    m.call(c, 0x173c10, 0x1755eb)
}

fn end_add(c: &mut CpuAbi, m: &Guest, saved: bool) -> Step {
    if saved {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    c.ebp = pop(c, m)?;
    release(c, 0x54);
    m.ret(c, 12)
}

pub(super) fn update_tint_color(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x175a80 => {
            low(&mut c.edx, m.u8(c.esp.wrapping_add(4))?);
            reserve(c, 24);
            let has_base = test8(c, c.edx as u8);
            if test8(c, c.eax as u8) {
                c.eax = c.esp;
                if !has_base {
                    c.ecx = c.edi;
                }
                return m.call(c, 0x131bb0, if has_base { 0x175aef } else { 0x175a99 });
            }
            if has_base {
                w(m, c.esi, 0x50, c.ecx)?;
            }
        }
        0x175a99 => {
            load(c, 0, m.u32(0x45dbbc)?);
            for (off, pc) in [(0, 0x175aa6), (4, 0x175ab5), (8, 0x175ac7)] {
                load(c, 1, arg(c, m, off)?);
                if off == 8 {
                    c.ecx = c.eax;
                }
                sse(c, pc, SseOp::MulSs, 1, scalar(c, 0))?;
                if off == 8 {
                    push(c, m, c.ecx)?;
                    store(c, m, 12, 1)?;
                } else {
                    store(c, m, off, 1)?;
                }
            }
            return m.call(c, 0x131ed0, 0x175ad7);
        }
        0x175aef => {
            c.eax = c.esp.wrapping_add(12);
            c.ecx = c.edi;
            return m.call(c, 0x131bb0, 0x175afa);
        }
        0x175afa => {
            for (off, pc) in [(0, 0x175aff), (4, 0x175b10), (8, 0x175b22)] {
                load(c, 0, arg(c, m, off)?);
                sse(c, pc, SseOp::MulSs, 0, arg(c, m, off + 12)?)?;
                if off == 8 {
                    c.eax = c.esp;
                    push(c, m, c.eax)?;
                    store(c, m, 12, 0)?;
                } else {
                    store(c, m, off, 0)?;
                }
            }
            return m.call(c, 0x131ed0, 0x175b37);
        }
        _ => {
            release(c, 4);
            w(m, c.esi, 0x50, c.eax)?;
        }
    }
    release(c, 24);
    m.ret(c, 4)
}
