use super::*;

/// Compare the path two bytes at a time as the guest does. If neither
/// string ends, suspend with both cursors live at the loop head.
pub(super) fn matches(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x1384a0 {
        reserve(c, 12);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(sp(c, 24))?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(sp(c, 36))?;
        c.esi = at(c.edi, 28);
        c.eax = at(c.ebp, 28);
    }
    for _ in 0..0x8000 {
        for n in 0..2 {
            byte(&mut c.edx, m.u8(at(c.eax, n))?);
            byte(&mut c.ebx, m.u8(at(c.esi, n))?);
            byte(&mut c.ecx, c.edx as u8);
            if !cmp8(c, c.edx as u8, c.ebx as u8) {
                c.eax = if (c.edx as u8) < c.ebx as u8 { NONE } else { 1 };
                test(c, c.eax);
                return mismatch(c, m);
            }
            if n == 1 {
                c.eax = add(c, c.eax, 2);
                c.esi = add(c, c.esi, 2);
            }
            if !test(c, c.ecx as i8 as u32) {
                return compare_settings(c, m);
            }
        }
    }
    Ok(TransferAbi::resume(0x1384b5))
}
fn mismatch(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    byte(&mut c.eax, 0);
    logic_flags(c, 0);
    restore_saved(c, m)?;
    release(c, 12);
    m.ret(c, 8)
}
fn compare_settings(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = 0;
    logic_flags(c, 0);
    c.eax = m.u32(c.ebp)?;
    if !equal(c, c.eax, m.u32(c.edi)?) {
        return mismatch(c, m);
    }
    half(&mut c.eax, word(m, at(c.ebp, 6))?);
    if !cmp16(c, c.eax, word(m, at(c.edi, 6))?) {
        return mismatch(c, m);
    }
    c.ecx = 0;
    logic_flags(c, 0);
    m.set_u32(sp(c, 16), 0)?;
    for _ in 0..2 {
        c.edx = if test(c, c.ecx) { c.edi } else { c.ebp };
        let local = load_al(c, m, at(c.edx, 0x2cc))?;
        m.set_u32(sp(c, at(c.ecx.wrapping_mul(4), 20)), 0)?;
        if local {
            c.eax = at(c.edx, 0x2dc);
            c.ebx = 16;
            for _ in 0..16 {
                if !cmp8(c, m.u8(c.eax.wrapping_sub(8))?, 0)
                    && cmp8(c, m.u8(c.eax.wrapping_sub(7))?, 0)
                {
                    c.ecx = 3;
                    c.edi = at(c.edx, 0x2cd);
                    c.esi = c.eax;
                    c.ebp = 0;
                    logic_flags(c, 0);
                    if same(c, m, 2)? {
                        byte(&mut c.ecx, m.u8(c.eax.wrapping_sub(6))?);
                        c.esi = shl(c, 1, c.ecx);
                        c.ecx = m.u32(sp(c, 16))?;
                        let mask = sp(c, at(c.ecx.wrapping_mul(4), 20));
                        let merged = m.u32(mask)? | c.esi;
                        m.set_u32(mask, merged)?;
                        logic_flags(c, merged);
                    } else {
                        c.ecx = m.u32(sp(c, 16))?
                    }
                }
                c.eax = add(c, c.eax, 0xe4);
                c.ebx = dec(c, c.ebx);
            }
            c.edi = m.u32(sp(c, 36))?;
            c.ebp = m.u32(sp(c, 32))?;
        }
        c.ecx = inc(c, c.ecx);
        equal(c, c.ecx, 2);
        m.set_u32(sp(c, 16), c.ecx)?;
    }
    c.ecx = m.u32(sp(c, 20))?;
    if !equal(c, c.ecx, m.u32(sp(c, 24))?) {
        return mismatch(c, m);
    }
    c.ecx = dec(c, m.u32(c.ebp)?);
    byte(&mut c.eax, 1);
    if c.ecx == 0 {
        byte(&mut c.eax, m.u8(at(c.ebp, 0x12c))?);
        if !cmp8(c, c.eax as u8, m.u8(at(c.edi, 0x12c))?) {
            return mismatch(c, m);
        }
        half(&mut c.ecx, word(m, at(c.ebp, 0x12a))?);
        if !cmp16(c, c.ecx, word(m, at(c.edi, 0x12a))?) {
            return mismatch(c, m);
        }
        byte(&mut c.eax, 1);
    } else {
        c.ecx = dec(c, c.ecx);
        if c.ecx == 0 {
            c.edi = add(c, c.edi, 0x134);
            c.esi = at(c.ebp, 0x134);
            c.ecx = 76;
            c.edx = 0;
            logic_flags(c, 0);
            let matched = same(c, m, 4)?;
            byte(&mut c.eax, matched as u8);
        }
    }
    restore_saved(c, m)?;
    release(c, 12);
    m.ret(c, 8)
}

/// The unused controller sentinel sorts after all real slots.
pub(super) fn compare_controller(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(sp(c, 4))?;
    half(&mut c.ecx, word(m, c.eax)?);
    let missing = cmp16(c, c.ecx, NONE);
    c.edx = m.u32(sp(c, 8))?;
    half(&mut c.eax, word(m, c.edx)?);
    if missing {
        if !cmp16(c, c.eax, c.ecx) {
            c.eax = 1;
            return m.ret(c, 0);
        }
    } else if cmp16(c, c.eax, NONE) {
        c.eax = NONE;
        logic_flags(c, NONE);
        return m.ret(c, 0);
    }
    cmp16(c, c.ecx, c.eax);
    if c.ecx as i16 > c.eax as i16 {
        c.eax = 1
    } else {
        c.edx = dec(c, u32::from(c.ecx as i16 >= c.eax as i16));
        c.eax = c.edx;
    }
    m.ret(c, 0)
}

fn controller(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    c.eax = 0;
    logic_flags(c, 0);
    for i in 0..4 {
        c.ecx = c.eax as i16 as u32;
        c.edx = m.u32(at(0x4e61cc, c.ecx * 4))?;
        if test(c, c.edx) {
            byte(&mut c.ecx, m.u8(at(at(c.esp, c.eax), 40))?);
            if !test(c, c.ecx as i8 as u32) {
                equal(c, c.eax, c.ebx);
                c.edx = c.eax;
                break;
            }
        }
        c.ecx = if i < 3 { i + 1 } else { c.ebx };
        equal(c, c.ecx, c.ebx);
        c.eax = c.ecx;
        if c.eax == c.ebx {
            c.edx = 0;
            logic_flags(c, 0);
            break;
        }
    }
    if load_al(c, m, sp(c, at(c.edx, 40)))? {
        c.eax = 0;
        logic_flags(c, 0);
        for i in 0..4 {
            byte(&mut c.ecx, m.u8(at(at(c.esp, c.eax), 40))?);
            if !test(c, c.ecx as i8 as u32) {
                c.edx = c.eax;
                break;
            }
            c.ecx = if i < 3 { i + 1 } else { c.ebx };
            equal(c, c.ecx, c.ebx);
            c.eax = c.ecx;
        }
    }
    Ok(())
}

pub(super) fn setup(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let next = match pc {
        0x138640 | 0x1386b0 => {
            if pc == 0x138640 {
                reserve(c, 16);
                push(c, m, c.ebx)?;
                push(c, m, c.ebp)?;
                c.ebp = m.u32(sp(c, 32))?;
                c.eax = at(c.ebp, 0x26c);
                c.ecx = 0;
                logic_flags(c, 0);
                c.edx = c.eax;
                m.set_u32(at(c.ebp, 0x268), 1)?;
                m.set_u32(c.edx, 0)?;
                set_word(m, at(c.edx, 4), 0)?;
                c.edx = m.u32(c.eax)?;
                let end = word(m, at(c.eax, 4))?;
                half(&mut c.eax, end);
                c.ecx = at(c.ebp, 0x2cd);
                m.set_u32(c.ecx, c.edx)?;
                set_word(m, at(c.ecx, 4), c.eax)?;
                c.eax = 0;
                logic_flags(c, 0);
                push(c, m, c.esi)?;
                m.set_u8(at(c.ebp, 0x2cc), 1)?;
                c.ebx = NONE;
                for i in 0..4 {
                    test(c, c.eax);
                    m.set_u8(sp(c, 36 + i), 0)?;
                    m.set_u32(sp(c, 12 + 4 * i), NONE)?;
                    c.ecx = if i == 3 { NONE } else { i + 1 };
                    equal(c, c.ecx, c.ebx);
                    c.eax = c.ecx;
                }
                c.esi = m.u32(sp(c, 32))?;
                push(c, m, c.edi)?;
                c.edi = 0;
                test(c, c.esi);
            }
            for _ in 0..256 {
                if c.edi as i32 >= c.esi as i32 {
                    break;
                }
                controller(c, m)?;
                m.set_u32(sp(c, at(16, c.edi.wrapping_mul(4))), c.edx)?;
                c.edi = inc(c, c.edi);
                equal(c, c.edi, c.esi);
                m.set_u8(sp(c, at(c.edx, 40)), 1)?;
            }
            if (c.edi as i32) < c.esi as i32 {
                return Ok(TransferAbi::resume(0x1386b0));
            }
            push(c, m, 0x138600)?;
            push(c, m, 4)?;
            c.edx = sp(c, 24);
            push(c, m, 4)?;
            push(c, m, c.edx)?;
            return m.call(c, 0x321460, 0x138731);
        }
        0x138731 => {
            c.eax = 0;
            release(c, 16);
            c.ecx = 0x390;
            c.edi = at(c.ebp, 0x2d4);
            c.ebx = 0;
            test(c, c.esi);
            fill(c, m)?;
            c.edi = pop(c, m)?;
            if c.esi as i32 > 0 {
                c.esi = at(c.ebp, 0x2d5);
                true
            } else {
                false
            }
        }
        _ => {
            c.eax = 0;
            logic_flags(c, 0);
            set_word(m, at(c.esi, 0x59), 0)?;
            c.ecx = at(c.esi, 0x5b);
            for n in [0, 4, 8, 12] {
                m.set_u32(at(c.ecx, n), 0)?
            }
            c.eax = m.u32(c.ebp)?;
            release(c, 12);
            let team = if equal(c, c.eax, 2) { c.ebx as u8 } else { 1 };
            m.set_u8(at(c.esi, 0x97), team)?;
            c.eax = m.u32(sp(c, 32))?;
            c.ebx = inc(c, c.ebx);
            c.esi = add(c, c.esi, 0xe4);
            equal(c, c.ebx, c.eax);
            (c.ebx as i32) < c.eax as i32
        }
    };
    if next {
        m.set_u8(c.esi.wrapping_sub(1), 1)?;
        m.set_u8(c.esi, 0)?;
        c.eax = at(c.ebp, 0x2cd);
        c.edx = m.u32(c.eax)?;
        c.ecx = at(c.esi, 7);
        m.set_u32(c.ecx, c.edx)?;
        let suffix = word(m, at(c.eax, 4))?;
        half(&mut c.eax, suffix);
        set_word(m, at(c.ecx, 4), c.eax)?;
        c.ecx = m.u32(sp(c, at(c.ebx.wrapping_mul(4), 12)))?;
        m.set_u32(at(c.esi, 3), c.ecx)?;
        c.eax = at(c.esi, 13);
        c.edx = 0;
        logic_flags(c, 0);
        set_word(m, at(c.esi, 1), c.ebx)?;
        c.ecx = c.eax;
        for off in [0, 4, 8] {
            m.set_u32(at(c.ecx, off), 0)?
        }
        push(c, m, 31)?;
        c.edx = at(c.esi, 27);
        push(c, m, 0x450aac)?;
        push(c, m, c.edx)?;
        m.set_u8(c.eax, c.ebx as u8)?;
        for off in 14..=16 {
            m.set_u8(at(c.esi, off), 255)?
        }
        return m.call(c, 0x3207ed, 0x1387b4);
    }
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 16);
    m.ret(c, 8)
}
