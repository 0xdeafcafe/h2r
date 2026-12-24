use super::*;

pub(super) fn dispose(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(ENGINE)?;
    c.ecx = mode(m, c.eax)?;
    c.eax = engine(m, c.ecx)?;
    if test(c, c.eax) {
        if load_al(c, m, 0x510ca0)? {
            m.set_u8(0x510ca0, 0)?
        }
        if !load_al(c, m, RESULTS + 1)? {
            m.set_u8(RESULTS + 2, 1)?;
            return Ok(TransferAbi::jump(0x196390));
        }
    }
    m.ret(c, 0)
}

pub(super) fn finalize(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x196390 => {
            c.eax = m.u32(OPTIONS)?;
            m.set_u8(RESULTS + 1, 1)?;
            if equal(c, m.u32(at(c.eax, 8))?, 2) {
                push(c, m, c.ebx)?;
                push(c, m, c.esi)?;
                c.edx = RESULTS;
                return m.call(c, 0x199290, 0x1963ae);
            }
        }
        0x1963ae | 0x1963c6 => {
            if pc == 0x1963ae {
                c.esi = c.eax;
                byte(&mut c.ebx, 0);
                if !equal(c, c.esi, NONE) {
                    push(c, m, 0x4cf7cc)?;
                    c.edx = RESULTS;
                    return m.call(c, 0x199250, 0x1963c6);
                }
            } else {
                let local = equal(c, c.eax, c.esi);
                byte(&mut c.ebx, local as u8);
            }
            c.ecx = m.u32(0x510de4)?;
            c.edx = m.u32(0x510de0)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            return m.call(c, 0x73b10, 0x1963de);
        }
        0x1963de | 0x1963ed => {
            if pc == 0x1963de {
                if equal(c, c.eax, 2) {
                    c.ecx = RESULTS;
                    return m.call(c, 0x73ca0, 0x1963ed);
                }
                c.eax = m.u32(0x510518)?;
                if test(c, c.eax) {
                    m.set_u8(0x51051c, 1)?;
                    m.set_u8(0x51051d, 0)?;
                }
            }
            c.esi = pop(c, m)?;
            let local = test(c, c.ebx as i8 as u32);
            c.ebx = pop(c, m)?;
            if local && !load_al(c, m, RESULTS + 2)? {
                push(c, m, RESULTS)?;
                return m.call(c, 0xb3e90, 0x19641f);
            }
        }
        _ => {}
    }
    Ok(TransferAbi::jump(0x232d77))
}
pub(super) fn finished(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x196430 => {
            push(c, m, c.esi)?;
            c.edx = RESULTS;
            return m.call(c, 0x199290, 0x19643b);
        }
        0x19643b => {
            push(c, m, 0)?;
            c.esi = c.eax;
            m.set_u8(0x511028, 1)?;
            return m.call(c, 0x321aae, 0x19644b);
        }
        0x19644b => {
            release(c, 4);
            let missing = equal(c, c.esi, NONE);
            m.set_u32(0x51102c, c.eax)?;
            if missing {
                push(c, m, 0x4cf7cc)?;
                c.edx = RESULTS;
                return m.call(c, 0x199250, 0x196467);
            }
        }
        0x196467 => {
            c.esi = c.eax;
            return m.call(c, 0x1994a0, 0x19646e);
        }
        _ => {}
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn host(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = 0;
    logic_flags(c, 0);
    c.eax = MACHINES + 8;
    for _ in 0..16 {
        byte(&mut c.edx, m.u8(c.eax - 2)?);
        if test(c, c.edx as i8 as u32) {
            let selected = equal(c, c.ecx, c.esi);
            byte(&mut c.edx, selected as u8);
            m.set_u8(c.eax, c.edx as u8)?;
        }
        c.eax = add(c, c.eax, 11);
        c.ecx = inc(c, c.ecx);
        equal(c, c.eax, 0x51e98c);
    }
    m.ret(c, 0)
}

fn flag(c: &mut CpuAbi, m: &Guest, address: u32) -> Result<bool, GuestFault> {
    byte(&mut c.edx, m.u8(address)?);
    Ok(test(c, c.edx as i8 as u32))
}

pub(super) fn standing(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if flag(c, m, 0x510ca0)? && !flag(c, m, RESULTS + 1)? {
        test(c, c.eax);
        if c.eax as i32 >= 0 {
            equal(c, c.eax, 8);
            if c.eax < 8 {
                c.eax = shl(c, c.eax * 3, 3);
                if flag(c, m, RESULT_TEAMS + c.eax)? {
                    let score = c.ecx as i32;
                    equal(
                        c,
                        c.ecx,
                        if score < -32768 {
                            (-32768i32) as u32
                        } else {
                            32767
                        },
                    );
                    c.ecx = score.clamp(-32768, 32767) as u32;
                    set_word(m, RESULT_TEAMS + c.eax + 2, c.ecx)?;
                    byte(&mut c.ecx, m.u8(at(c.esp, 4))?);
                    m.set_u8(RESULT_TEAMS + c.eax + 1, c.ecx as u8)?;
                }
            }
        }
    }
    m.ret(c, 4)
}

/// The statistic occupies the low 15 bits. Keep the change marker even
/// when the signed increment saturates at the descriptor's bounds.
pub(super) fn damage(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if flag(c, m, 0x510ca0)? && !flag(c, m, 0x510ca1)? {
        c.edx = m.u32(sp(c, 4))?;
        c.ecx = imul(c, c.ecx, 0x1b5);
        c.ecx = add(c, c.ecx, c.eax);
        c.eax = shl(c, c.eax, 4);
        push(c, m, c.esi)?;
        c.esi = at(c.ecx, c.edx.wrapping_mul(8));
        c.edx = word(m, at(c.eax, 0x46e098))?;
        push(c, m, c.edi)?;
        c.edi = word(m, at(c.eax, 0x46e09a))?;
        c.eax = 0;
        logic_flags(c, 0);
        let counter = at(c.esi.wrapping_mul(2), 0x511c90);
        c.eax = word(m, counter)?;
        c.esi = counter;
        c.ecx = add(c, c.eax & 0x7fff, c.ebx);
        c.ecx = if (c.ecx as i32) < c.edx as i32 {
            c.edx
        } else {
            c.ecx.min(c.edi)
        };
        c.edx = ((c.eax ^ c.ecx) & 0x7fff) ^ c.eax;
        logic_flags(c, c.edx);
        c.edi = pop(c, m)?;
        set_word(m, c.esi, c.edx)?;
        c.esi = pop(c, m)?;
    }
    m.ret(c, 4)
}

pub(super) fn kill(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x197160 => {
            byte(&mut c.eax, m.u8(0x510ca0)?);
            reserve(c, 36);
            if test_al(c) && !load_al(c, m, 0x510ca1)? {
                c.eax = 0;
                logic_flags(c, 0);
                m.set_u32(sp(c, 1), 0)?;
                byte(&mut c.ecx, m.u8(at(c.esp, 40))?);
                for off in (5..=29).step_by(4) {
                    m.set_u32(sp(c, off), 0)?
                }
                set_word(m, sp(c, 33), 0)?;
                m.set_u8(sp(c, 35), 0)?;
                m.set_u8(c.esp, 1)?;
                m.set_u8(sp(c, 1), c.ebx as u8)?;
                m.set_u8(sp(c, 2), c.ecx as u8)?;
                push(c, m, 0)?;
                return m.call(c, 0x321aae, 0x1971be);
            }
        }
        0x1971be => {
            c.eax = sub(c, c.eax, m.u32(0x511024)?);
            byte(&mut c.ecx, m.u8(at(c.esp, 48))?);
            release(c, 4);
            m.set_u32(sp(c, 32), c.eax)?;
            return m.call(c, 0x196ef0, 0x1971d4);
        }
        0x1971d4 => {
            c.edx = sp(c, 4);
            push(c, m, c.edx)?;
            c.ecx = c.ebx;
            m.set_u32(sp(c, 32), c.eax)?;
            return m.call(c, 0x1994d0, 0x1971e4);
        }
        0x1971e4 => {
            if test_al(c) {
                c.ecx = m.u32(sp(c, 40))?;
                c.eax = sp(c, 16);
                push(c, m, c.eax)?;
                return m.call(c, 0x1994d0, 0x1971f6);
            }
        }
        0x1971f6 => {
            if test_al(c) {
                c.edx = c.esp;
                return m.call(c, 0x197120, 0x197202);
            }
        }
        _ => {}
    }
    release(c, 36);
    m.ret(c, 8)
}

/// A lower standing sorts first. Equal standings sort by descending score.
pub(super) fn compare(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let base = if pc == 0x199010 {
        c.ecx = m.u32(sp(c, 4))?;
        c.edx = m.u32(sp(c, 8))?;
        c.ecx = imul(c, c.ecx, 0xa4);
        0x5110d4
    } else {
        c.eax = m.u32(sp(c, 4))?;
        c.ecx = c.eax.wrapping_mul(3);
        c.eax = m.u32(sp(c, 8))?;
        c.edx = c.eax.wrapping_mul(3);
        c.ecx = shl(c, c.ecx, 3);
        RESULT_TEAMS + 1
    };
    c.eax = m.u8(at(base, c.ecx))? as i8 as u32;
    c.edx = if pc == 0x199010 {
        imul(c, c.edx, 0xa4)
    } else {
        shl(c, c.edx, 3)
    };
    push(c, m, c.esi)?;
    c.esi = m.u8(at(base, c.edx))? as i8 as u32;
    c.eax = sub(c, c.eax, c.esi);
    c.esi = pop(c, m)?;
    if c.eax == 0 {
        let score = if pc == 0x199010 { base + 2 } else { base + 1 };
        c.eax = short(m, at(score, c.edx))?;
        c.ecx = short(m, at(score, c.ecx))?;
        c.eax = sub(c, c.eax, c.ecx);
    }
    test(c, c.eax);
    c.edx = u32::from(c.eax as i32 > 0);
    byte(&mut c.eax, c.edx as u8);
    m.ret(c, 12)
}

fn increment(c: &mut CpuAbi, m: &mut Guest, a: u32) -> Result<(), GuestFault> {
    let v = m.u32(a)?;
    m.set_u32(a, v.wrapping_add(1))?;
    inc_flags(c, v);
    Ok(())
}

/// Each list is built in groups of four. The sort routine calls back to
/// the two comparators above and sees the original argument list.
pub(super) fn sorted(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x1990b0 {
        let available = flag(c, m, RESULTS)?;
        push(c, m, c.ebx)?;
        c.ebx = m.u32(sp(c, 8))?;
        if !available || !flag(c, m, RESULTS + 1)? {
            m.set_u32(c.eax, 0)?;
            m.set_u32(c.esi, 0)?;
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
        push(c, m, c.edi)?;
        m.set_u32(c.eax, 0)?;
        c.edx = 2;
        c.edi = RESULT_PLAYERS + 0xa4;
        push(c, m, c.ebp)?;
        for _ in 0..4 {
            for row in 0..4 {
                let p = c.edi - 0xa4 + row * 0xa4;
                if !cmp8(c, m.u8(p)?, 0) {
                    c.ebp = m.u32(c.eax)?;
                    let slot = c.edx - 2 + row;
                    if row != 2 {
                        c.ebx = slot
                    }
                    m.set_u32(at(c.ecx, c.ebp.wrapping_mul(4)), slot)?;
                    increment(c, m, c.eax)?;
                    if row != 2 {
                        c.ebx = m.u32(sp(c, 16))?
                    }
                }
            }
            c.edx = add(c, c.edx, 4);
            c.ebp = c.edx - 2;
            c.edi = add(c, c.edi, 0x290);
            equal(c, c.ebp, 16);
        }
        c.eax = m.u32(c.eax)?;
        push(c, m, 0)?;
        push(c, m, 0x199010)?;
        c.edx = sp(c, 24);
        push(c, m, c.edx)?;
        return m.call(c, 0x13de30, 0x199158);
    }
    if pc == 0x199158 {
        m.set_u32(c.esi, 0)?;
        c.eax = 2;
        c.ecx = RESULT_TEAMS + 24;
        c.ebp = pop(c, m)?;
        for _ in 0..4 {
            for row in 0..4 {
                let a = c.ecx - 24 + row * 24;
                let active = if row == 1 {
                    !cmp8(c, m.u8(a)?, 0)
                } else {
                    flag(c, m, a)?
                };
                if active {
                    let count = m.u32(c.esi)?;
                    let slot = c.eax - 2 + row;
                    if row == 2 {
                        c.edx = count
                    } else {
                        c.edi = count;
                        c.edx = slot
                    }
                    m.set_u32(at(c.ebx, count.wrapping_mul(4)), slot)?;
                    increment(c, m, c.esi)?;
                }
            }
            c.eax = add(c, c.eax, 4);
            c.edx = c.eax - 2;
            c.ecx = add(c, c.ecx, 96);
            equal(c, c.edx, 16);
        }
        push(c, m, 0)?;
        push(c, m, 0x199060)?;
        c.eax = sp(c, 20);
        push(c, m, c.eax)?;
        c.eax = m.u32(c.esi)?;
        c.ecx = c.ebx;
        return m.call(c, 0x13de30, 0x1991d2);
    }
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}
