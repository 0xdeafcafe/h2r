//! A tick first schedules work and clears the command buffer. The output
//! pass then takes either the swarm route or the unit route.
use super::*;

pub(super) fn update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let (target, resume) = match pc {
        0x1e34e0 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebx = c.eax;
            c.eax = m.u32(ACTORS)?;
            c.ebp = m.u32(c.eax.wrapping_add(0x44))?;
            push(c, m, c.esi)?;
            c.esi = offset(c, c.ebx);
            low(&mut c.eax, m.u8(c.ebp.wrapping_add(c.esi).wrapping_add(6))?);
            c.ebp = c.ebp.wrapping_add(c.esi);
            test_byte(c, c.eax as u8);
            m.set_u32(CURRENT, c.ebx)?;
            if c.eax as u8 == 0 {
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                m.set_u32(CURRENT, NONE)?;
                c.ebx = pop(c, m)?;
                return m.ret(c, 0);
            }
            push(c, m, c.edi)?;
            c.eax = c.ebx;
            (0x1a6f70, 0x1e3517)
        }
        0x1e3517 => {
            c.eax = c.ebx;
            (0x1e3790, 0x1e351e)
        }
        0x1e351e => {
            c.eax = c.ebx;
            (0x262ba0, 0x1e3525)
        }
        0x1e3525 => (0x204ca0, 0x1e352a),
        0x1e352a => {
            push(c, m, c.ebx)?;
            (0x26dde0, 0x1e3530)
        }
        0x1e3530 => {
            push(c, m, c.ebx)?;
            (0x266640, 0x1e3536)
        }
        0x1e3536 => {
            push(c, m, c.ebx)?;
            (0x267c50, 0x1e353c)
        }
        0x1e353c => {
            c.eax = c.ebx;
            (0x1e36d0, 0x1e3543)
        }
        0x1e3543 => {
            pool(c, m)?;
            c.edx = c.edx.wrapping_add(c.esi);
            c.eax = 0;
            logic_flags(c, 0);
            c.edi = c.edx.wrapping_add(0x41c);
            c.ecx = 0x24;
            let step = if c.eflags & 0x400 == 0 {
                4
            } else {
                0u32.wrapping_sub(4)
            };
            while c.ecx != 0 {
                m.set_u32(c.edi, 0)?;
                c.edi = c.edi.wrapping_add(step);
                c.ecx -= 1;
            }
            c.esi = NONE;
            logic_flags(c, NONE);
            push(c, m, c.ebx)?;
            m.set_u32(c.edx.wrapping_add(0x450), NONE)?;
            set_word(m, c.edx.wrapping_add(0x454), 0xffff)?;
            (0x258660, 0x1e3573)
        }
        0x1e3573 => {
            push(c, m, c.ebx)?;
            (0x1a7cc0, 0x1e3579)
        }
        0x1e3579 => {
            c.edx = c.ebx;
            (0x1a82d0, 0x1e3580)
        }
        0x1e3580 => {
            c.eax = c.ebx;
            (0x1e3860, 0x1e3587)
        }
        0x1e3587 => {
            c.edx = c.ebx;
            (0x1a8320, 0x1e358e)
        }
        0x1e358e => {
            low(&mut c.eax, m.u8(c.ebp.wrapping_add(7))?);
            test_byte(c, c.eax as u8);
            c.edi = pop(c, m)?;
            if c.eax as u8 == 0 {
                push(c, m, c.ebx)?;
                (0x25a380, 0x1e35b3)
            } else {
                c.eax = m.u32(c.ebp.wrapping_add(0x1c))?;
                logic_flags(c, c.eax);
                if c.eax == 0 {
                    return done(c, m);
                }
                push(c, m, c.ebx)?;
                (0x28f700, 0x1e35a3)
            }
        }
        0x1e35b3 => {
            c.eax = c.ebx;
            (0x1f3190, 0x1e35ba)
        }
        0x1e35ba => {
            c.eax = c.ebx;
            (0x1f38c0, 0x1e35c1)
        }
        0x1e35c1 => {
            c.eax = c.ebx;
            (0x298370, 0x1e35c8)
        }
        0x1e35c8 => {
            push(c, m, c.ebx)?;
            (0x1fc7e0, 0x1e35ce)
        }
        0x1e35ce => {
            c.eax = c.ebx;
            (0x1e4390, 0x1e35d5)
        }
        _ => return done(c, m),
    };
    m.call(c, target, resume)
}

fn done(c: &mut CpuAbi, m: &mut Guest) -> Step {
    m.set_u32(CURRENT, c.esi)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn memory_update(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    pool(c, m)?;
    c.eax = offset(c, c.eax);
    c.ecx = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(0x2e8))?;
    c.eax = c.eax.wrapping_add(c.edx);
    c.edx = NONE;
    cmp(c, c.ecx, NONE);
    if c.ecx != NONE {
        let timer = c.eax.wrapping_add(0x2ee);
        let next = word(m, timer)?.wrapping_sub(1);
        set_word(m, timer, next)?;
        let remaining = word(m, timer)?;
        cmp16(c, remaining, 0);
        if remaining as i16 <= 0 {
            m.set_u32(c.eax.wrapping_add(0x2e8), NONE)?;
            set_word(m, c.eax.wrapping_add(0x2ec), 0xffff)?;
            set_word(m, timer, 0xffff)?;
            m.set_u8(c.eax.wrapping_add(0x2f0), 0)?;
        }
    }
    for field in [0x2f2, 0x2f4, 0x304] {
        let timer = c.eax.wrapping_add(field);
        c.ecx = 0;
        logic_flags(c, 0);
        c.ecx = word(m, timer)?.into();
        logic_flags(c, c.ecx as i16 as u32);
        if c.ecx as i16 > 0 {
            c.ecx -= 1;
            set_word(m, timer, c.ecx as u16)?;
            if field == 0x304 && c.ecx == 0 {
                m.set_u32(c.eax.wrapping_add(0x300), NONE)?;
            }
        }
    }
    let age = c.eax.wrapping_add(0x306);
    c.ecx = 0;
    logic_flags(c, 0);
    c.ecx = word(m, age)?.into();
    logic_flags(c, c.ecx as i16 as u32);
    if c.ecx as i16 >= 0 {
        cmp16(c, c.ecx as u16, 0x7fff);
        if c.ecx < 0x7fff {
            inc_flags(c, c.ecx);
            c.ecx += 1;
            set_word(m, age, c.ecx as u16)?;
        }
    }
    m.ret(c, 0)
}

// Compare time elapsed with half a second, once per scheduling group.
// At most one actor takes each group's slice. Keep the high-water mark
// for actors which could not take one.
fn take_slice(c: &mut CpuAbi, m: &mut Guest, second: bool) -> Result<bool, GuestFault> {
    let age = c.esi.wrapping_add(if second { 0x46 } else { 0x42 });
    let group = c.eax.wrapping_add(if second { 0xc } else { 6 });
    let busy = group.wrapping_add(4);
    low(&mut c.ecx, m.u8(busy)?);
    if second {
        low(&mut c.ebx, 0);
    }
    test_byte(c, c.ecx as u8);
    if c.ecx as u8 == 0 {
        low_word(&mut c.ecx, word(m, age)?);
        let threshold = word(m, group)?;
        cmp16(c, c.ecx as u16, threshold);
        if c.ecx as i16 > threshold as i16 {
            c.ecx = c.ecx as i16 as u32;
            let at = if second { 0x1e382a } else { 0x1e37e8 };
            sse(c, at, SseOp::Cvtsi2ss, 1, c.ecx)?;
            sse(c, at + 4, SseOp::MulSs, 1, m.u32(c.edi.wrapping_add(4))?)?;
            if above(c, at + 9, 1, scalar(c, 0))? {
                set_word(m, age, 0)?;
                m.set_u8(busy, c.edx as u8)?;
                return Ok(true);
            }
        }
    }
    low_word(&mut c.ecx, word(m, age)?);
    let high = word(m, group.wrapping_add(2))?;
    cmp16(c, c.ecx as u16, high);
    if c.ecx as i16 > high as i16 {
        set_word(m, group.wrapping_add(2), c.ecx as u16)?;
    }
    Ok(false)
}

pub(super) fn get_timeslices(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e3790 {
        c.ecx = m.u32(ACTORS)?;
        push(c, m, c.ebx)?;
        c.ebx = m.u32(c.ecx.wrapping_add(0x44))?;
        push(c, m, c.esi)?;
        c.esi = offset(c, c.eax);
        c.esi = add(c, c.esi, c.ebx);
        for field in [0x42, 0x46] {
            let at = c.esi.wrapping_add(field);
            let v = word(m, at)?.wrapping_add(1);
            set_word(m, at, v)?;
        }
        push(c, m, c.edi)?;
        low(&mut c.ebx, 0);
        logic_flags(c, 0);
        return m.call(c, 0x26c120, 0x1e37bb);
    }
    c.edi = m.u32(TIME)?;
    load(c, 0, m.u32(0x45dbbc)?);
    let eligible = c.eax as u8;
    test_byte(c, eligible);
    c.eax = m.u32(AI)?;
    low(&mut c.edx, 1);
    if eligible != 0 && take_slice(c, m, false)? {
        low(&mut c.ebx, c.edx as u8);
    }
    m.set_u8(c.esi.wrapping_add(0x40), c.ebx as u8)?;
    let granted = take_slice(c, m, true)?;
    let value = if granted {
        low(&mut c.eax, c.edx as u8);
        c.eax as u8
    } else {
        c.ebx as u8
    };
    c.edi = pop(c, m)?;
    m.set_u8(c.esi.wrapping_add(0x44), value)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn clear_output(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor(c, m)?;
    push(c, m, c.esi)?;
    c.xmm[0] = [0; 16];
    for (from, to) in [(0x290, 0x828), (0x29c, 0x834), (0x2a8, 0x840)] {
        let src = c.eax.wrapping_add(from);
        let dst = c.eax.wrapping_add(to);
        c.esi = m.u32(src)?;
        m.set_u32(dst, c.esi)?;
        c.esi = m.u32(src.wrapping_add(4))?;
        let z = m.u32(src.wrapping_add(8))?;
        m.set_u32(dst.wrapping_add(4), c.esi)?;
        m.set_u32(dst.wrapping_add(8), z)?;
    }
    c.edx = m.u32(0x4687a4)?;
    for o in [0x810, 0x820, 0x824] {
        m.set_u32(c.eax.wrapping_add(o), 0)?;
    }
    c.esi = m.u32(c.edx)?;
    c.ecx = c.eax.wrapping_add(0x814);
    m.set_u32(c.ecx, c.esi)?;
    c.esi = m.u32(c.edx.wrapping_add(4))?;
    m.set_u32(c.ecx.wrapping_add(4), c.esi)?;
    c.edx = m.u32(c.edx.wrapping_add(8))?;
    m.set_u32(c.ecx.wrapping_add(8), c.edx)?;
    m.set_u32(c.eax.wrapping_add(0x800), NONE)?;
    m.set_u32(c.eax.wrapping_add(0x7fc), 0x06000086)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}
