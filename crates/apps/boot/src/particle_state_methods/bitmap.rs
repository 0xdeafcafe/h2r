//! Bitmap requests, resident checks and selection among the three cache
//! levels. The resident and blocking paths both update the LRU stamp.
use super::*;

pub(super) fn cache_usage_is_game(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    low(&mut c.eax, 0);
    c.ecx = c.ecx.wrapping_sub(1);
    cmp(c, c.ecx, 17);
    if c.ecx <= 17 {
        // Classification and both destinations at 0x12cccc are pinned by
        // the method fingerprint. Formats twelve through sixteen are UI.
        c.ecx = u32::from((11..=15).contains(&c.ecx));
        if c.ecx == 0 {
            low(&mut c.eax, 1);
        }
    }
    m.ret(c, 0)
}

fn stamp(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.edx = m.u32(TEXTURES)?;
    c.edx = r(m, c.edx, 0x44)?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    c.ecx = c.edx.wrapping_add(c.eax * 40);
    c.edx = m.u32(LRU)?;
    c.esi = r(m, c.edx, 0x64)?;
    c.esi = r(m, c.esi, 0x44)?;
    c.edx = r(m, c.edx, 0x38)?;
    c.eax *= 3;
    w(m, c.esi.wrapping_add(c.eax * 8), 20, c.edx)?;
    low(&mut c.eax, m.u8(c.ecx.wrapping_add(3))?);
    Ok(test8(c, c.eax as u8))
}

pub(super) fn predict(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut resident = false;
    match pc {
        0x12cc10 => {
            c.edx = m.u32(PREDICTIONS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            low(&mut c.eax, m.u8(c.edx.wrapping_add(41))?);
            low(&mut c.ebx, 0);
            if test8(c, c.eax as u8) {
                c.eax = r(m, c.esi, 40)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    resident = stamp(c, m)?;
                } else if !test8(c, m.u8(c.esi.wrapping_add(15))? & 4) {
                    return m.call(c, 0x16b840, 0x12cc6c);
                }
            }
        }
        0x12cc6c => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return m.call(c, 0x3314b0, 0x12cc8b);
            }
            c.ecx = r(m, c.edx, 0x44)?;
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            w(m, c.ecx.wrapping_add(c.eax * 8), 4, c.esi)?;
            let at = c.esi.wrapping_add(15);
            let flags = m.u8(at)? | 4;
            m.set_u8(at, flags)?;
            test_byte(c, flags);
        }
        0x12cc8b => {
            let deadline = m.u32(0x55e724)?;
            cmp(c, c.eax, deadline);
            if c.eax > deadline {
                return m.call(c, 0x3314b0, 0x12cc98);
            }
        }
        _ => {
            c.eax = add(c, c.eax, 30000);
            m.set_u32(0x55e724, c.eax)?;
        }
    }
    c.esi = pop(c, m)?;
    low(&mut c.eax, if resident { 1 } else { c.ebx as u8 });
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn compute_ideal_texture_size(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.xmm[1] = [0; 16];
    load(c, 2, m.u32(0x45dbc0)?);
    load(c, 3, m.u32(0x45dc0c)?);
    reserve(c, 12);
    c.eax = 0;
    c.ecx = 0;
    c.edx = add(c, c.edx, 0x34);
    push(c, m, c.esi)?;
    while c.ecx < 3 {
        let file = m.u32(c.edx.wrapping_sub(24))?;
        cmp(c, file, NONE);
        if file != NONE {
            c.esi = m.u32(c.edx)?;
            if test(c, c.esi) {
                logic_flags(c, c.ecx);
                if c.ecx != 0 {
                    cmp(c, c.esi, 1024);
                }
                if c.ecx == 0 || c.esi as i32 > 1024 {
                    store(c, m, 4, 1)?;
                    store(c, m, 8, 2)?;
                    store(c, m, 12, 3)?;
                    load(c, 4, arg(c, m, 4 + c.ecx * 4)?);
                    if above(c, 0x12cb60, 4, scalar(c, 0))? {
                        break;
                    }
                    c.eax = c.ecx;
                }
            }
        }
        c.ecx += 1;
        c.edx = c.edx.wrapping_add(4);
        cmp(c, c.ecx, 3);
    }
    c.esi = pop(c, m)?;
    release(c, 12);
    m.ret(c, 0)
}

pub(super) fn bitmap_permanently_lock(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12cb80 {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = arg(c, m, 16)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        m.set_u8(c.esp.wrapping_add(24), 1)?;
        c.edi = 0;
        logic_flags(c, 0);
        c.esi = c.ebp.wrapping_add(0x34);
    } else {
        c.eax = m.u32(c.esi.wrapping_sub(12))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.edx = c.eax * 5;
            c.eax = m.u32(TEXTURES)?;
            c.ecx = r(m, c.eax, 0x44)?;
            c.eax = c.ecx.wrapping_add(c.edx * 8).wrapping_add(2);
            let flags = m.u8(c.eax)? | 2;
            m.set_u8(c.eax, flags)?;
            test_byte(c, flags);
        } else {
            m.set_u8(c.esp.wrapping_add(24), 0)?;
        }
        c.edi = c.edi.wrapping_add(1);
        c.esi = c.esi.wrapping_add(4);
        cmp(c, c.edi, 3);
    }
    for _ in 0..3 {
        if c.edi as i32 >= 3 {
            break;
        }
        let file = m.u32(c.esi.wrapping_sub(24))?;
        cmp(c, file, NONE);
        if file != NONE {
            c.eax = m.u32(c.esi)?;
            if test(c, c.eax) {
                logic_flags(c, c.edi);
                if c.edi != 0 {
                    cmp(c, c.eax, 1024);
                }
                if c.edi == 0 || c.eax as i32 > 1024 {
                    c.eax = c.esp.wrapping_add(18);
                    push(c, m, c.eax)?;
                    c.ecx = c.esp.wrapping_add(23);
                    push(c, m, c.ecx)?;
                    push(c, m, 0)?;
                    push(c, m, 1)?;
                    push(c, m, c.ebp)?;
                    c.ebx = 7;
                    low(&mut c.ecx, 1);
                    c.eax = c.edi;
                    return m.call(c, 0x12c990, 0x12cbc7);
                }
            }
        }
        c.edi = c.edi.wrapping_add(1);
        c.esi = c.esi.wrapping_add(4);
        cmp(c, c.edi, 3);
    }
    low(&mut c.eax, m.u8(c.esp.wrapping_add(24))?);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn get_specified_texture(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x12c990 => {
            push(c, m, c.esi)?;
            c.esi = c.eax;
            let pending = m.u32(0x4e28f0)?;
            cmp(c, pending, 25);
            push(c, m, c.edi)?;
            c.edi = arg(c, m, 12)?;
            w(m, c.esp, 12, 0)?;
            let mut busy = pending as i32 > 25;
            if !busy {
                let loads = m.u32(0x4e6484)?;
                cmp(c, loads, 10);
                busy = loads as i32 >= 10;
            }
            low(&mut c.eax, u8::from(busy));
            let mut request = test8(c, c.ecx as u8);
            if request {
                low(&mut c.ecx, m.u8(c.esp.wrapping_add(16))?);
                if !test8(c, c.ecx as u8) {
                    cmp(c, c.ebx, 2);
                    if c.ebx as i32 <= 2 {
                        request = !test8(c, c.eax as u8);
                    }
                }
            }
            let level = c.edi.wrapping_add(c.esi.wrapping_mul(4));
            if !request {
                c.eax = r(m, level, 0x28)?;
                cmp(c, c.eax, NONE);
                if c.eax != NONE && stamp(c, m)? {
                    c.ecx = add(c, c.ecx, 20);
                    w(m, c.esp, 12, c.ecx)?;
                }
                return end_specified(c, m, false);
            }
            let resource = r(m, level, 0x1c)?;
            cmp(c, resource, NONE);
            if resource == NONE {
                return end_specified(c, m, false);
            }
            c.eax = r(m, level, 0x34)?;
            if !test(c, c.eax) {
                return end_specified(c, m, false);
            }
            if test(c, c.esi) {
                cmp(c, c.eax, 1024);
                if c.eax as i32 <= 1024 {
                    return end_specified(c, m, false);
                }
            }
            let handle = r(m, level, 0x28)?;
            cmp(c, handle, NONE);
            if handle == NONE {
                c.eax = arg(c, m, 20)?;
                push(c, m, c.ebx)?;
                push(c, m, c.eax)?;
                low(&mut c.eax, c.ecx as u8);
                push(c, m, c.esi)?;
                c.ecx = c.edi;
                return m.call(c, 0x12d5a0, 0x12ca12);
            }
        }
        0x12ca12 => {
            if !test8(c, c.eax as u8) {
                c.ecx = arg(c, m, 28)?;
                m.set_u8(c.ecx, 1)?;
            }
            let handle = r(m, c.edi.wrapping_add(c.esi.wrapping_mul(4)), 0x28)?;
            cmp(c, handle, NONE);
            if handle == NONE {
                return end_specified(c, m, false);
            }
        }
        0x12ca76 | 0x12ca8e => {
            let mut ready = loaded(c, m)?;
            if pc == 0x12ca76 && !ready {
                ready = loaded(c, m)?;
            }
            if !ready {
                return m.call(c, 0x2d2084, 0x12ca89);
            }
            if pc == 0x12ca8e {
                ready = loaded(c, m)?;
            }
            return end_specified(c, m, ready);
        }
        0x12ca89 => return m.call(c, 0x125d60, 0x12ca8e),
        _ => {
            let ready = loaded(c, m)?;
            return end_specified(c, m, ready);
        }
    }
    c.eax = r(m, c.edi.wrapping_add(c.esi.wrapping_mul(4)), 0x28)?;
    c.ecx = m.u32(TEXTURES)?;
    c.ecx = r(m, c.ecx, 0x44)?;
    c.eax &= 0xffff;
    logic_flags(c, c.eax);
    c.edx = c.eax * 5;
    c.edi = c.ecx.wrapping_add(c.edx * 8);
    c.ecx = m.u32(LRU)?;
    c.edx = r(m, c.ecx, 0x64)?;
    c.edx = r(m, c.edx, 0x44)?;
    c.ecx = r(m, c.ecx, 0x38)?;
    c.eax *= 3;
    w(m, c.edx.wrapping_add(c.eax * 8), 20, c.ecx)?;
    if loaded(c, m)? {
        return end_specified(c, m, true);
    }
    low(&mut c.eax, m.u8(c.esp.wrapping_add(16))?);
    if test8(c, c.eax as u8) {
        c.edx = arg(c, m, 24)?;
        m.set_u8(c.edx, 1)?;
        c.esi = r(m, c.edi, 12)?;
        push(c, m, 7)?;
        return m.call(c, 0x120ce0, 0x12ca76);
    }
    let priority = r(m, c.edi, 8)?;
    cmp(c, c.ebx, priority);
    if c.ebx as i32 > priority as i32 {
        c.esi = r(m, c.edi, 12)?;
        push(c, m, c.ebx)?;
        w(m, c.edi, 8, c.ebx)?;
        return m.call(c, 0x120ce0, 0x12caa8);
    }
    let ready = loaded(c, m)?;
    end_specified(c, m, ready)
}

fn loaded(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    low(&mut c.eax, m.u8(c.edi.wrapping_add(3))?);
    Ok(test8(c, c.eax as u8))
}
fn end_specified(c: &mut CpuAbi, m: &mut Guest, ready: bool) -> Step {
    if ready {
        c.edi = add(c, c.edi, 20);
        w(m, c.esp, 12, c.edi)?;
        c.eax = c.edi;
    } else {
        c.eax = arg(c, m, 12)?;
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 20)
}

fn biased_level(c: &mut CpuAbi, m: &Guest, bitmap: u32, at: u32) -> Result<(), GuestFault> {
    c.xmm[0] = c.xmm[1];
    if c.eax as u8 != 0 {
        c.eax = m.u8(bitmap.wrapping_add(0x16))?.into();
        sse(c, at, SseOp::Cvtsi2ss, 0, c.eax)?;
        sse(c, at + 4, SseOp::MulSs, 0, m.u32(0x45dc7c)?)?;
        sse(c, at + 12, SseOp::AddSs, 0, scalar(c, 1))?;
        sse(c, at + 16, SseOp::AddSs, 0, m.u32(BIAS)?)?;
    }
    Ok(())
}

pub(super) fn bitmap_get_hardware_format_fast_path(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x12ccf0 {
        low(&mut c.eax, m.u8(0x468841)?);
        push(c, m, c.ebx)?;
        c.ebx = 0;
        test_byte(c, c.eax as u8);
        biased_level(c, m, c.esi, 0x12cd03)?;
        c.edx = (c.edx >> 2) & 0xffffff01;
        if test8(c, c.edx as u8) {
            c.xmm[0] = [0; 16];
        }
        if !test8(c, m.u8(c.esi.wrapping_add(15))? & 2) {
            c.ebx = r(m, c.esi, 0x50)?;
            return end_fast(c, m);
        }
        low(&mut c.eax, m.u8(0x4e647b)?);
        if test8(c, c.eax as u8) {
            c.ecx = m.u8(c.esi.wrapping_add(0x17))?.into();
            return m.call(c, 0x12ccb0, 0x12cd46);
        }
    } else if pc == 0x12cd5c {
        c.ebx = c.eax;
        return end_fast(c, m);
    } else if test8(c, c.eax as u8) {
        if test8(c, c.edx as u8) {
            c.ebx = 0;
            logic_flags(c, 0);
            return end_fast(c, m);
        }
        c.eax = c.esi;
        return m.call(c, 0x12c960, 0x12cd5c);
    }
    load(c, 1, r(m, c.esi, 0x58)?);
    if above(c, 0x12cd65, 1, scalar(c, 0))? {
        c.ecx = 0;
        logic_flags(c, 0);
        sse(c, 0x12cd6c, SseOp::Comiss, 0, m.u32(0x45dc0c)?)?;
        if c.eflags & CF == 0 {
            c.ecx = 2;
        } else {
            sse(c, 0x12cd7c, SseOp::Comiss, 0, m.u32(0x45dbc0)?)?;
            if c.eflags & CF == 0 {
                c.ecx = 1;
            }
        }
        c.eax = r(m, c.esi.wrapping_add(c.ecx * 4), 0x28)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(TEXTURES)?;
            c.edi = r(m, c.edi, 0x44)?;
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.edx = c.edi.wrapping_add(c.eax * 40);
            c.edi = m.u32(LRU)?;
            c.ebp = r(m, c.edi, 0x64)?;
            c.ebp = r(m, c.ebp, 0x44)?;
            c.edi = r(m, c.edi, 0x38)?;
            c.eax *= 3;
            w(m, c.ebp.wrapping_add(c.eax * 8), 20, c.edi)?;
            low(&mut c.eax, m.u8(c.edx.wrapping_add(3))?);
            test_byte(c, c.eax as u8);
            c.edi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            if c.eax as u8 != 0 {
                logic_flags(c, c.ecx);
                c.ebx = c.edx.wrapping_add(20);
                if c.ecx == 0 {
                    c.ecx = m.u32(AGE)?;
                    c.ecx = add(c, c.ecx, 2);
                    w(m, c.esi, 0x70, c.ecx)?;
                    w(m, c.esi, 0x50, c.ebx)?;
                }
            }
        }
    }
    end_fast(c, m)
}

fn end_fast(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edx = m.u32(AGE)?;
    let expiry = r(m, c.esi, 0x70)?;
    cmp(c, expiry, c.edx);
    if expiry as i32 >= c.edx as i32 {
        c.eax = r(m, c.esi, 0x50)?;
        if !test(c, c.eax) {
            c.eax = c.ebx;
        }
    } else {
        c.eax = c.ebx;
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn bitmap_get_hardware_format_slow_path(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x12ce00 => start_slow(c, m),
        0x12cec1 => {
            c.edx = arg(c, m, 40)?;
            low_detail_policy(c, m)
        }
        0x12cf1a => {
            let restricted = test8(c, c.eax as u8);
            choose_level(c, m, restricted)
        }
        0x12cf37 => {
            c.edx = arg(c, m, 40)?;
            request_level(c, m)
        }
        _ => {
            c.ebx = 0;
            cmp(c, c.eax, 0);
            if c.eax != 0 {
                c.esi = c.eax;
            } else {
                let exact = m.u8(c.esp.wrapping_add(19))?;
                cmp8(c, exact, 0);
                if exact == 0 {
                    return fallback(c, m);
                }
            }
            account(c, m)
        }
    }
}

fn start_slow(c: &mut CpuAbi, m: &mut Guest) -> Step {
    reserve(c, 16);
    c.edx = arg(c, m, 24)?;
    low(&mut c.eax, c.edx as u8 & 1);
    test_byte(c, c.eax as u8);
    m.set_u8(c.esp.wrapping_add(4), c.eax as u8)?;
    push(c, m, c.ebx)?;
    c.eax = (c.edx >> 1) & 0xffffff01;
    test_byte(c, c.eax as u8);
    push(c, m, c.ebp)?;
    c.ebp = arg(c, m, 28)?;
    c.ebx = shr(c, c.edx, 2);
    m.set_u8(c.esp.wrapping_add(10), c.eax as u8)?;
    low(&mut c.eax, m.u8(0x468841)?);
    push(c, m, c.esi)?;
    c.ebx &= 0xffffff01;
    c.esi = 0;
    test_byte(c, c.eax as u8);
    m.set_u8(c.esp.wrapping_add(15), c.ebx as u8)?;
    w(m, c.esp, 24, 0)?;
    biased_level(c, m, c.ebp, 0x12ce42)?;
    low(&mut c.eax, m.u8(0x46883d)?);
    test_byte(c, c.eax as u8);
    m.set_u8(c.esp.wrapping_add(20), 0)?;
    m.set_u8(c.esp.wrapping_add(13), 0)?;
    if c.eax as u8 != 0 {
        c.xmm[0] = [0; 16];
    }
    low(&mut c.eax, m.u8(0x46883c)?);
    if test8(c, c.eax as u8) {
        load(c, 0, m.u32(0x45dbc0)?);
    }
    if !test8(c, m.u8(c.ebp.wrapping_add(15))? & 2) {
        c.eax = r(m, c.ebp, 0x50)?;
        return end_slow(c, m, false);
    }
    test_byte(c, c.ebx as u8);
    push(c, m, c.edi)?;
    if c.ebx as u8 != 0 {
        return check_usage(c, m);
    }
    low(&mut c.eax, m.u8(0x4e6468)?);
    c.edi = 0;
    if test8(c, c.eax as u8) {
        c.ecx = r(m, c.ebp, 0x5c)?;
        logic_flags(c, c.ecx);
        c.eax = c.ebp.wrapping_add(0x5c);
        if c.ecx == 0 {
            c.esi = r(m, c.ebp, 0x64)?;
            logic_flags(c, c.esi);
            if c.esi as i32 <= 0 {
                return low_detail_policy(c, m);
            }
        }
        logic_flags(c, c.ecx);
        c.edi = c.eax;
        if c.ecx as i32 <= 0 {
            c.esi = c.ebp;
            return m.call(c, 0x12c820, 0x12cec1);
        }
    }
    low_detail_policy(c, m)
}

fn low_detail_policy(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = m.u32(0x4e6470)?;
    logic_flags(c, c.ecx);
    c.esi = c.edi;
    w(m, c.esp, 28, c.esi)?;
    if c.ecx as i32 > 0 {
        c.eax = m.u32(0x4e6474)?;
        logic_flags(c, c.eax);
        let mut force = c.eax == 0;
        if !force {
            cmp(c, c.eax, 1);
            if c.eax == 1 {
                let kind = m.u8(c.ebp.wrapping_add(23))?;
                cmp8(c, kind, 3);
                force = kind == 3;
            }
        }
        if force {
            cmp(c, c.ecx, 1);
            m.set_u8(c.esp.wrapping_add(24), 1)?;
            m.set_u8(c.esp.wrapping_add(20), u8::from(c.ecx == 1))?;
            return check_usage(c, m);
        }
    }
    if test(c, c.edi) {
        low(&mut c.eax, m.u8(c.ebp.wrapping_add(14))?);
        test_byte(c, c.eax as u8);
        if c.eax & 0x80 == 0 {
            m.set_u8(c.esp.wrapping_add(20), 0)?;
        }
    }
    check_usage(c, m)
}

fn check_usage(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low(&mut c.eax, m.u8(0x4e647b)?);
    if test8(c, c.eax as u8) {
        c.ecx = m.u8(c.ebp.wrapping_add(23))?.into();
        return m.call(c, 0x12ccb0, 0x12cf1a);
    }
    choose_level(c, m, false)
}

fn choose_level(c: &mut CpuAbi, m: &mut Guest, restricted: bool) -> Step {
    if !restricted {
        sse(c, 0x12cf1e, SseOp::Comiss, 1, r(m, c.ebp, 0x58)?)?;
    }
    if (restricted || c.eflags & CF == 0) && test(c, c.esi) {
        return end_slow(c, m, true);
    }
    if test8(c, c.ebx as u8) {
        c.eax = 0;
        logic_flags(c, 0);
        return request_level(c, m);
    }
    c.edx = c.ebp;
    m.call(c, 0x12cb10, 0x12cf37)
}

fn request_level(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low(&mut c.ebx, m.u8(c.esp.wrapping_add(24))?);
    test_byte(c, c.ebx as u8);
    c.ecx = 2;
    if c.ebx as u8 == 0 {
        low(&mut c.ebx, m.u8(c.esp.wrapping_add(20))?);
        if test8(c, c.ebx as u8) {
            c.ecx = 7;
        } else if test8(c, c.edx as u8 & 8) {
            c.ecx = 5;
        } else if test8(c, c.edx as u8 & 16) {
            c.ecx = 1;
        }
    }
    c.edx = c.esp.wrapping_add(17);
    push(c, m, c.edx)?;
    c.edx = c.esp.wrapping_add(44);
    push(c, m, c.edx)?;
    c.edx = arg(c, m, 32)?;
    push(c, m, c.edx)?;
    c.edx = arg(c, m, 32)?;
    push(c, m, c.edx)?;
    c.ebx = c.ecx;
    low(&mut c.ecx, m.u8(c.esp.wrapping_add(34))?);
    push(c, m, c.ebp)?;
    m.call(c, 0x12c990, 0x12cf8f)
}

fn fallback(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(LRU)?;
    c.edi = c.ebp.wrapping_add(40);
    c.ebp = m.u32(TEXTURES)?;
    w(m, c.esp, 40, 3)?;
    for _ in 0..3 {
        c.eax = m.u32(c.edi)?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.esi = r(m, c.ebp, 0x44)?;
            c.ecx = c.eax & 0xffff;
            logic_flags(c, c.ecx);
            c.ecx = c.esi.wrapping_add(c.ecx * 40);
            c.esi = r(m, c.edx, 0x64)?;
            c.esi = r(m, c.esi, 0x44)?;
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.eax = c.esi.wrapping_add(c.eax * 24);
            c.esi = r(m, c.edx, 0x38)?;
            w(m, c.eax, 20, c.esi)?;
            let ready = m.u8(c.ecx.wrapping_add(3))?;
            cmp8(c, ready, 0);
            if ready != 0 {
                c.eax = c.ecx.wrapping_add(20);
                cmp(c, c.eax, 0);
            }
            if ready != 0 && c.eax != 0 {
                c.esi = c.eax;
                w(m, c.esp, 28, c.esi)?;
                m.set_u8(c.esp.wrapping_add(20), 0)?;
            } else {
                c.esi = arg(c, m, 28)?;
            }
        }
        c.eax = arg(c, m, 40)?;
        c.edi = add(c, c.edi, 4);
        c.eax = dec(c, c.eax);
        w(m, c.esp, 40, c.eax)?;
        if c.eax == 0 {
            break;
        }
    }
    if c.eax != 0 {
        return Err(invalid(c.edi));
    }
    let required = m.u8(c.esp.wrapping_add(20))?;
    cmp8(c, required, 0);
    if required == 0 {
        return account(c, m);
    }
    cmp(c, c.esi, 0);
    if c.esi != 0 {
        return account(c, m);
    }
    c.ecx = arg(c, m, 36)?;
    c.eax = signed_word(m, c.ecx.wrapping_add(10))?;
    cmp(c, c.eax, 0);
    if c.eax != 0 {
        c.eax = dec(c, c.eax);
        c.eax = m.u32(if c.eax == 0 { 0x485ae8 } else { 0x485aec })?;
    } else {
        c.eax = m.u32(0x485ae4)?;
    }
    c.edi = pop(c, m)?;
    c.esi = c.eax;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.set_u8(0x4e647a, 1)?;
    c.ebx = pop(c, m)?;
    release(c, 16);
    m.ret(c, 8)
}

fn account(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let forced = m.u8(c.esp.wrapping_add(17))?;
    cmp8(c, forced, c.ebx as u8);
    if forced != c.ebx as u8 {
        m.set_u8(0x4e647a, 1)?;
    }
    end_slow(c, m, true)
}
fn end_slow(c: &mut CpuAbi, m: &Guest, saved: bool) -> Step {
    if saved {
        c.edi = pop(c, m)?;
        c.eax = c.esi;
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 16);
    m.ret(c, 8)
}
