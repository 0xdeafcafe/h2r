//! Age stamps, eviction notifications and the prediction queue.
use super::*;

pub(super) fn close(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12c290 {
        push(c, m, c.ebx)?;
        m.set_u8(0x4e6479, 1)?;
        return m.call(c, 0x12d0a0, 0x12c29d);
    }
    if pc == 0x12c29d {
        c.eax = m.u32(TEXTURES)?;
        c.ecx = m.u32(PREDICTIONS)?;
        c.ebx = 0;
        logic_flags(c, 0);
        m.set_u8(c.eax.wrapping_add(41), 0)?;
        let block = m.u32(0x4e646c)?;
        cmp(c, block, 0);
        m.set_u8(c.ecx.wrapping_add(41), 0)?;
        if block != 0 {
            m.set_u32(0x4e646c, 0)?;
        }
        c.eax = m.u32(LRU)?;
        push(c, m, c.ebx)?;
        return m.call(c, 0x13d8b0, 0x12c2c9);
    }
    m.set_u32(0x4e6460, c.ebx)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn idle_five_times_per_second(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12c2e0 {
        c.eax = m.u32(LRU)?;
        c.xmm[1] = [0; 16];
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = r(m, c.eax, 0x30)?;
        c.ebx = 0;
        cmp(c, c.esi, 0);
        c.xmm[0] = c.xmm[1];
        if c.esi as i32 > 0 {
            push(c, m, 5)?;
            push(c, m, c.eax)?;
            return m.call(c, 0x13d950, 0x12c2fe);
        }
    } else {
        sse(c, 0x12c2fe, SseOp::Cvtsi2ss, 0, c.eax)?;
        c.eax = m.u32(LRU)?;
        sse(c, 0x12c307, SseOp::Cvtsi2ss, 1, c.esi)?;
        sse(c, 0x12c30b, SseOp::DivSs, 0, scalar(c, 1))?;
        c.xmm[1] = [0; 16];
    }
    w(m, c.eax, 0x2c, 2)?;
    let enabled = m.u8(0x468841)?;
    cmp8(c, enabled, c.ebx as u8);
    let mut clamp = true;
    if enabled != c.ebx as u8 {
        cmp(c, c.esi, c.ebx);
        if c.esi as i32 > c.ebx as i32 {
            adjust_bias(c, m)?;
            if !above(c, 0x12c3d2, 1, scalar(c, 0))? {
                load(c, 1, m.u32(0x45dc0c)?);
                clamp = above(c, 0x12c3df, 0, scalar(c, 1))?;
            }
        }
    }
    if clamp {
        m.set_u32(BIAS, scalar(c, 1))?;
    }
    c.esi = pop(c, m)?;
    m.set_u8(0x4e647a, c.ebx as u8)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

fn at_least(c: &mut CpuAbi, pc: u32, i: usize, rhs: u32) -> Result<bool, GuestFault> {
    sse(c, pc, SseOp::Comiss, i, rhs)?;
    Ok(c.eflags & 1 == 0)
}

fn adjust_bias(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    let mut pressure = at_least(c, 0x12c32d, 0, m.u32(0x45ddac)?)?;
    if !pressure {
        let forced = m.u8(0x4e647a)?;
        cmp8(c, forced, c.ebx as u8);
        pressure = forced != c.ebx as u8;
    }
    let (pc, op, step) = if pressure {
        (0x12c3c2, SseOp::AddSs, 0x45dc1c)
    } else if at_least(c, 0x12c342, 0, m.u32(0x45dc30)?)? {
        (0x12c353, SseOp::AddSs, 0x45df0c)
    } else {
        let mut selected = None;
        for (limit, check, pc, step) in [
            (0x45dbbc, 0x12c365, 0x12c372, 0x45dc1c),
            (0x44ae8c, 0x12c384, 0x12c391, 0x45df0c),
            (0x45dd1c, 0x12c3a3, 0x12c3b0, 0x45dc7c),
        ] {
            load(c, 2, m.u32(limit)?);
            if at_least(c, check, 2, scalar(c, 0))? {
                selected = Some((pc, SseOp::SubSs, step));
                break;
            }
        }
        let Some(choice) = selected else {
            load(c, 0, m.u32(BIAS)?);
            return Ok(());
        };
        choice
    };
    load(c, 0, m.u32(BIAS)?);
    sse(c, pc, op, 0, m.u32(step)?)?;
    m.set_u32(BIAS, scalar(c, 0))
}

const STOLEN: u32 = 0x4e645c;
pub(super) fn idle_stolen_blocks(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12c400 {
        c.ecx = m.u32(STOLEN)?;
        logic_flags(c, c.ecx);
        push(c, m, c.esi)?;
        c.esi = c.ecx;
    } else {
        c.ecx = m.u32(STOLEN)?;
        next_stolen(c, m)?;
    }
    // A callback can free any block. Between calls the links are stable,
    // so detect cycles without probing ahead of the actual walk.
    let mut checkpoint = 0;
    for n in 1u32..=131072 {
        if c.esi == 0 {
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
        if c.esi == checkpoint {
            return Err(invalid(c.esi));
        }
        if n.is_power_of_two() {
            checkpoint = c.esi;
        }
        c.eax = r(m, c.esi, 20)?;
        if test(c, c.eax) {
            c.ecx = r(m, c.esi, 16)?;
            c.edx = r(m, c.esi, 8)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            return m.call(c, c.eax, 0x12c421);
        }
        next_stolen(c, m)?;
    }
    Err(invalid(c.esi))
}

fn next_stolen(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.eax = c.ecx;
    let mut checkpoint = 0;
    let mut n = 1u32;
    while test(c, c.eax) {
        if c.eax == checkpoint || n > 131072 {
            return Err(invalid(c.eax));
        }
        if n.is_power_of_two() {
            checkpoint = c.eax;
        }
        n += 1;
        cmp(c, c.eax, c.esi);
        if c.eax == c.esi {
            c.esi = r(m, c.esi, 32)?;
            logic_flags(c, c.esi);
            return Ok(());
        }
        c.eax = r(m, c.eax, 32)?;
    }
    c.esi = c.ecx;
    logic_flags(c, c.esi);
    Ok(())
}

pub(super) fn predict_idle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x12c450 => {
            reserve(c, 20);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(PREDICTIONS)?;
            low(&mut c.eax, m.u8(c.ebp.wrapping_add(41))?);
            if !test8(c, c.eax as u8) {
                return end_predict(c, m, false);
            }
            let pending = m.u32(0x4e28f0)?;
            cmp(c, pending, 25);
            if pending as i32 > 25 {
                return end_predict(c, m, false);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            w(m, c.esp, 12, 0)?;
            c.eax = NONE;
            logic_flags(c, NONE);
            push(c, m, c.edi)?;
        }
        0x12c48a => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return end_predict(c, m, true);
            }
            c.edi = r(m, c.ebp, 0x24)?;
            c.esi = r(m, c.ebp, 0x44)?;
            c.edi = imul(c, c.edi, c.eax);
            c.ebx = signed_word(m, c.edi.wrapping_add(c.esi))?;
            c.edi = c.edi.wrapping_add(c.esi);
            c.ebx = c.ebx << 16 | c.eax;
            logic_flags(c, c.ebx);
            w(m, c.esp, 32, c.eax)?;
            let count = arg(c, m, 16)?;
            cmp(c, count, 5);
            if count as i32 >= 5 {
                return end_predict(c, m, true);
            }
            c.esi = r(m, c.edi, 4)?;
            c.eax = r(m, c.esi, 0x70)?;
            let frame = m.u32(AGE)?;
            cmp(c, c.eax, frame);
            if c.eax as i32 > frame as i32 {
                c.eax = r(m, c.esi, 0x50)?;
                if test(c, c.eax) {
                    return remove_prediction(c, m);
                }
            }
            c.eax = r(m, c.esi, 0x50)?;
            c.xmm[2] = [0; 16];
            c.edx = 2;
            c.xmm[1] = c.xmm[2];
            return m.call(c, 0x12ccf0, 0x12c4ed);
        }
        0x12c4ed => {
            if test(c, c.eax) {
                return remove_prediction(c, m);
            }
            push(c, m, 2)?;
            push(c, m, c.esi)?;
            c.xmm[1] = c.xmm[2];
            return m.call(c, 0x12ce00, 0x12c4fc);
        }
        0x12c4fc => return remove_prediction(c, m),
        _ => {
            let count = arg(c, m, 16)?;
            w(m, c.esp, 16, count.wrapping_add(1))?;
            inc_flags(c, count);
            c.eax = arg(c, m, 32)?;
        }
    }
    c.edx = c.eax.wrapping_add(1);
    c.ecx = c.ebp;
    m.call(c, 0x16bc00, 0x12c48a)
}

fn remove_prediction(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = r(m, c.edi, 4)?;
    c.edx = m.u32(PREDICTIONS)?;
    let at = c.edi.wrapping_add(15);
    let flags = m.u8(at)? & !4;
    m.set_u8(at, flags)?;
    test_byte(c, flags);
    c.eax = c.ebx;
    m.call(c, 0x16ba40, 0x12c510)
}
fn end_predict(c: &mut CpuAbi, m: &Guest, saved: bool) -> Step {
    if saved {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
    }
    c.ebp = pop(c, m)?;
    release(c, 20);
    m.ret(c, 0)
}

pub(super) fn reset_lruv_age(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(TEXTURES)?;
    low(&mut c.eax, m.u8(c.esi.wrapping_add(41))?);
    c.ebx = 0;
    cmp8(c, c.eax as u8, 0);
    if c.eax as u8 != 0 {
        c.eax = NONE;
        push(c, m, c.edi)?;
        'entries: loop {
            c.eax = c.eax.wrapping_add(1);
            cmp(c, c.eax, 0);
            if (c.eax as i32) < 0 {
                break;
            }
            let end = r(m, c.esi, 0x38)?;
            cmp(c, c.eax, end);
            if c.eax as i32 >= end as i32 {
                break;
            }
            c.edx = r(m, c.esi, 0x48)?;
            loop {
                if c.eax >= 65536 {
                    return Err(invalid(c.eax));
                }
                c.edi = 1u32.wrapping_shl(c.eax);
                c.ecx = sar(c, c.eax, 5);
                if test(c, r(m, c.edx, c.ecx.wrapping_mul(4))? & c.edi) {
                    break;
                }
                c.ecx = r(m, c.esi, 0x38)?;
                c.eax = c.eax.wrapping_add(1);
                cmp(c, c.eax, c.ecx);
                if c.eax as i32 >= c.ecx as i32 {
                    break 'entries;
                }
            }
            cmp(c, c.eax, NONE);
            c.ecx = r(m, c.esi, 0x24)?;
            c.edx = r(m, c.esi, 0x44)?;
            c.ecx = imul(c, c.ecx, c.eax);
            c.ecx = add(c, c.ecx, c.edx);
            if c.ecx == 0 {
                break;
            }
            c.edx = r(m, c.ecx, 16)?;
            cmp(c, c.edx, 0);
            if c.edx == 0 {
                continue;
            }
            w(m, c.edx, 0x54, 0)?;
            c.edx = r(m, c.ecx, 16)?;
            w(m, c.edx, 0x50, 0)?;
            c.ecx = r(m, c.ecx, 16)?;
            w(m, c.ecx, 0x70, 0)?;
        }
        c.edi = pop(c, m)?;
    }
    c.esi = pop(c, m)?;
    m.set_u32(AGE, 4)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn lruv_idle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12c5b0 {
        let old = m.u32(AGE)?;
        m.set_u32(AGE, old.wrapping_add(1))?;
        inc_flags(c, old);
        if old == NONE {
            return m.call(c, 0x12c530, 0x12c5bd);
        }
    }
    if pc != 0x12c5d8 {
        push(c, m, c.esi)?;
        c.esi = m.u32(LRU)?;
        c.eax = r(m, c.esi, 0x38)?;
        push(c, m, c.edi)?;
        c.edi = 0x7fffffff;
        cmp(c, c.eax, c.edi);
        if c.eax == c.edi {
            c.eax = c.esi;
            return m.call(c, 0x13d230, 0x12c5d8);
        }
        c.eax = inc(c, c.eax);
        w(m, c.esi, 0x38, c.eax)?;
    }
    for off in (0x44..=0x60).step_by(4) {
        w(m, c.esi, off, c.edi)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn usage_block_proc(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = arg(c, m, 4)?;
    c.ecx = m.u32(TEXTURES)?;
    c.edx = r(m, c.ecx, 0x44)?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    c.eax *= 5;
    c.ecx = c.edx.wrapping_add(c.eax * 8);
    low(&mut c.edx, m.u8(c.ecx.wrapping_add(2))?);
    low(&mut c.eax, 0);
    if test8(c, c.edx as u8 & 1) {
        low(&mut c.eax, 16);
    } else {
        c.edx = r(m, c.ecx, 4)?;
        if test(c, c.edx) {
            low(&mut c.eax, 32);
        }
    }
    m.ret(c, 4)
}

pub(super) fn free(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let block = c.esi.wrapping_sub(0x24);
    if pc == 0x12d520 {
        c.eax = m.u32(block)?;
        c.ecx = m.u32(TEXTURES)?;
        c.edx = r(m, c.ecx, 0x44)?;
        c.ecx = r(m, block, 8)?;
        push(c, m, c.ebx)?;
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        push(c, m, c.edi)?;
        c.eax *= 5;
        c.edi = c.edx.wrapping_add(c.eax * 8);
        c.eax = r(m, block, 12)?;
        push(c, m, 0x404)?;
        push(c, m, c.eax)?;
        push(c, m, c.ecx)?;
        return m.call(c, 0x2d15da, 0x12d54b);
    }
    if pc == 0x12d54b {
        let at = c.edi.wrapping_add(2);
        let flags = m.u8(at)? & !1;
        m.set_u8(at, flags)?;
        test_byte(c, flags);
        c.eax = r(m, block, 32)?;
        logic_flags(c, c.eax);
        c.ecx = r(m, block, 28)?;
        w(m, block, 4, 0)?;
        if c.eax != 0 {
            w(m, c.eax, 28, c.ecx)?;
        }
        if test(c, c.ecx) {
            c.edi = m.u32(LRU)?;
            w(m, c.ecx, 32, c.eax)?;
            c.ebx = m.u32(block)?;
            return m.call(c, 0x13d830, 0x12d578);
        }
        c.ebx = m.u32(block)?;
        c.edi = m.u32(LRU)?;
        m.set_u32(STOLEN, c.eax)?;
        return m.call(c, 0x13d830, 0x12d58e);
    }
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}
