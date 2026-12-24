use super::*;

pub(super) fn map_options(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x137dd0 {
        c.eax = m.u32(OPTIONS)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(sp(c, 8))?;
        c.edx = at(c.eax, 8);
        push(c, m, c.edi)?;
        c.ecx = 0x446;
        c.edi = c.edx;
        copy(c, m)?;
        c.esi = m.u32(c.edx)?;
        c.ecx = 0;
        let multiplayer = equal(c, c.esi, 2);
        m.set_u8(at(c.eax, 0x12c), 0)?;
        if multiplayer || !equal(c, m.u32(at(c.eax, 0x180))?, 0) {
            push(c, m, c.ebx)?;
            c.ebx = at(c.eax, 0x13c);
            return m.call(c, 0x19d650, 0x137e0a);
        }
    } else {
        c.eax = m.u32(OPTIONS)?;
        c.ecx = 0;
        logic_flags(c, 0);
        c.ebx = pop(c, m)?;
    }
    c.esi = m.u32(0x4e7408)?;
    c.edx = m.u32(at(c.eax, 24))?;
    m.set_u32(c.esi, c.edx)?;
    c.edi = pop(c, m)?;
    m.set_u8(at(c.eax, 0x1121), 0)?;
    m.set_u8(at(c.eax, 0x1128), 0)?;
    set_word(m, at(c.eax, 0x11fa), 0)?;
    m.set_u32(at(c.eax, 0x1130), 0)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn create_players(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x137e40 => {
            if load_al(c, m, 0x4ed39c)? {
                return m.ret(c, 0);
            }
            push(c, m, c.ebx)?;
            c.ebx = m.u32(OPTIONS)?;
            c.ecx = m.u32(at(c.ebx, 0x270))?;
            c.ebx = add(c, c.ebx, 8);
            c.eax = at(c.ebx, 0x26c);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            return m.call(c, 0x14c630, 0x137e6a);
        }
        0x137e6a => {
            if load_al(c, m, at(c.ebx, 0x2cc))? {
                c.edx = at(c.ebx, 0x2cd);
                push(c, m, c.edx)?;
            } else {
                push(c, m, 0)?
            }
            return m.call(c, 0x14c880, 0x137e84);
        }
        0x137e84 | 0x137e9a => {
            let mut advance = pc == 0x137e9a;
            if !advance {
                push(c, m, c.edi)?;
                c.edi = 0;
                c.ebx = add(c, c.ebx, 0x2d4);
            }
            loop {
                if advance {
                    c.edi = inc(c, c.edi);
                    c.ebx = add(c, c.ebx, 0xe4);
                    equal(c, c.edi, 16);
                    if c.edi >= 16 {
                        break;
                    }
                }
                if !cmp8(c, m.u8(c.ebx)?, 0) {
                    return m.call(c, 0x14bc00, 0x137e9a);
                }
                advance = true;
            }
            let live = load_al(c, m, 0x4cf770)?;
            c.edi = pop(c, m)?;
            if live && !load_al(c, m, 0x4cf77b)? {
                c.ebx = m.u32(0x4cf780)?;
                return m.call(c, 0x83510, 0x137ec4);
            }
        }
        _ => {}
    }
    c.ebx = pop(c, m)?;
    Ok(TransferAbi::jump(0x1e73b0))
}

pub(super) fn in_progress(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(OPTIONS)?;
    byte(&mut c.eax, 0);
    if test(c, c.ecx) {
        byte(&mut c.edx, m.u8(at(c.ecx, 0x1120))?);
        if test(c, c.edx as i8 as u32) {
            byte(&mut c.eax, 1)
        }
    }
    m.ret(c, 0)
}
pub(super) fn cooperative(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(OPTIONS)?;
    if equal(c, m.u32(at(c.eax, 8))?, 1) {
        byte(&mut c.ecx, m.u8(at(c.eax, 0x134))?);
        if test(c, c.ecx as i8 as u32) {
            c.eax = 1;
            return m.ret(c, 0);
        }
    }
    c.eax = 0;
    logic_flags(c, 0);
    m.ret(c, 0)
}
pub(super) fn networked(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(OPTIONS)?;
    c.ecx = m.u8(at(c.ecx, 12))? as i8 as u32;
    byte(&mut c.eax, 0);
    equal(c, c.ecx, 2);
    if c.ecx as i32 >= 2 {
        equal(c, c.ecx, 5);
        if c.ecx <= 5 {
            byte(&mut c.eax, 1)
        }
    }
    m.ret(c, 0)
}
pub(super) fn authority(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(OPTIONS)?;
    byte(&mut c.edx, m.u8(at(c.ecx, 12))?);
    let client = cmp8(c, c.edx as u8, 4);
    byte(&mut c.eax, client as u8);
    if pc == 0x138860 {
        c.edx = (!test_al(c)) as u32;
        byte(&mut c.eax, c.edx as u8)
    }
    m.ret(c, 0)
}
pub(super) fn finished(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(OPTIONS)?;
    byte(&mut c.ecx, m.u8(at(c.eax, 0x1128))?);
    if test(c, c.ecx as i8 as u32) {
        c.ecx = m.u32(at(c.eax, 0x112c))?;
        if !test(c, c.ecx) {
            c.eax = 1;
            return m.ret(c, 0);
        }
    }
    c.eax = 0;
    logic_flags(c, 0);
    m.ret(c, 0)
}

/// Campaign completion notifies the four local controllers. Multiplayer
/// uses the engine's existing game-end hook.
pub(super) fn won(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x1388e0 => {
            c.eax = m.u32(OPTIONS)?;
            if !test(c, c.eax) {
                return m.ret(c, 0);
            }
            byte(&mut c.ecx, m.u8(at(c.eax, 0x1120))?);
            if !test(c, c.ecx as i8 as u32) {
                return m.ret(c, 0);
            }
            c.ecx = m.u32(at(c.eax, 8))?;
            if !equal(c, c.ecx, 1) {
                if equal(c, c.ecx, 2) {
                    return Ok(TransferAbi::jump(0x1389c0));
                }
                return m.ret(c, 0);
            }
            equal(c, c.ecx, c.ecx);
            c.ecx = m.u32(at(c.eax, 32))?;
            let absent = equal(c, c.ecx, NONE);
            push(c, m, c.ebp)?;
            c.ebp = at(c.eax, 32);
            if absent {
                c.ebp = pop(c, m)?;
                return Ok(TransferAbi::jump(0x18e960));
            }
            for v in [c.ebx, c.esi, c.edi] {
                push(c, m, v)?
            }
            c.edi = 0;
            logic_flags(c, 0);
            c.ebx = at(c.eax, 0x132);
        }
        0x138923 => {
            c.eax = if c.edi < 3 { c.edi + 1 } else { NONE };
            let done = equal(c, c.eax, NONE);
            c.edi = c.eax;
            if done {
                return m.call(c, 0x12b980, 0x13893e);
            }
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            c.ebp = pop(c, m)?;
            return Ok(TransferAbi::jump(0x18e960));
        }
    }
    c.eax = short(m, c.ebx)?;
    c.esi = m.u32(c.ebp)?;
    push(c, m, c.eax)?;
    push(c, m, c.edi)?;
    m.call(c, 0x19043f, 0x138923)
}

pub(super) fn camera(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x138a40 {
        reserve(c, 8);
        if !cmp16(c, c.eax, NONE) {
            c.edx = m.u32(0x4e0350)?;
            c.ecx = c.eax as i16 as u32;
            c.eax = m.u32(at(c.edx, 0x1ec))?;
            c.ecx = shl(c, c.ecx, 6);
            push(c, m, c.esi)?;
            c.edx = at(at(c.ecx, c.eax), 40);
            c.esi = sp(c, 4);
            return m.call(c, 0x11bed0, 0x138a7b);
        }
        c.eax = m.u32(OPTIONS)?;
        set_word(m, at(c.eax, 0x11fa), 0)?;
    } else {
        c.eax = m.u32(sp(c, 8))?;
        let absent = cmp16(c, c.eax, NONE);
        c.ecx = m.u32(OPTIONS)?;
        c.esi = pop(c, m)?;
        set_word(m, at(c.ecx, 0x11fa), if absent { 0 } else { 2 })?;
        if !absent {
            set_word(m, at(c.ecx, 0x11fc), c.eax)?
        }
    }
    release(c, 8);
    m.ret(c, 0)
}

pub(super) fn launch_script(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x138f10 => {
            reserve(c, 256);
            push(c, m, c.esi)?;
            push(c, m, 0x453664)?;
            push(c, m, 0x453654)?;
            return m.call(c, 0x321b42, 0x138f26);
        }
        0x138f26 => {
            c.esi = c.eax;
            release(c, 8);
            if test(c, c.esi) {
                push(c, m, 0x453648)?;
                push(c, m, c.esi)?;
                return m.call(c, 0x321b55, 0x138f3a);
            }
        }
        0x138f3a => {
            release(c, 8);
            if !test(c, c.eax) {
                push(c, m, c.esi)?;
                c.eax = sp(c, 8);
                push(c, m, 255)?;
                push(c, m, c.eax)?;
                return m.call(c, 0x321b9f, 0x138f51);
            }
        }
        0x138f51 => {
            release(c, 12);
            if test(c, c.eax) {
                c.ecx = sp(c, 4);
                push(c, m, 0x453644)?;
                push(c, m, c.ecx)?;
                return m.call(c, 0x321940, 0x138f67);
            }
        }
        0x138f67 => {
            release(c, 8);
            if test(c, c.eax) {
                m.set_u8(c.eax, 0)?
            }
            c.edx = sp(c, 4);
            push(c, m, c.edx)?;
            return m.call(c, 0x209f00, 0x138f7b);
        }
        0x138f7b => {
            if !equal(c, c.eax, NONE) {
                push(c, m, c.eax)?;
                return m.call(c, 0x209c80, 0x138f86);
            }
        }
        0x138f8c => release(c, 4),
        _ => {}
    }
    if !matches!(pc, 0x138f26 | 0x138f8c) {
        push(c, m, c.esi)?;
        return m.call(c, 0x321c71, 0x138f8c);
    }
    c.esi = pop(c, m)?;
    release(c, 256);
    m.ret(c, 0)
}

pub(super) fn ragdoll(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x138fa0 {
        reserve(c, 16);
        c.eax = m.u32(PLAYERS)?;
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        m.set_u32(sp(c, 12), c.eax)?;
        c.eax = NONE;
        logic_flags(c, NONE);
        push(c, m, c.edi)?;
        c.esi = sp(c, 12);
        byte(&mut c.ebx, 0);
        c.edi = 0;
        logic_flags(c, 0);
        m.set_u32(sp(c, 24), NONE)?;
        m.set_u32(sp(c, 20), NONE)?;
        return m.call(c, NEXT_PLAYER, 0x138fc7);
    }
    if test_al(c) {
        c.esi = sp(c, 12);
        c.edi = inc(c, c.edi);
        return m.call(c, NEXT_PLAYER, 0x138fda);
    }
    let allowed = if pc == 0x138fda && {
        equal(c, c.edi, 8);
        c.edi as i32 > 8
    } {
        false
    } else {
        c.ecx = m.u32(OPTIONS)?;
        c.ecx = m.u32(at(c.ecx, 0x1130))?;
        equal(c, c.ecx, 3);
        if c.ecx as i32 >= 3 {
            false
        } else {
            c.eax = m.u32(sp(c, 32))?;
            equal(c, c.eax, 0) || (c.ecx as i32) < 2
        }
    };
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    byte(&mut c.eax, allowed as u8);
    c.ebx = pop(c, m)?;
    release(c, 16);
    m.ret(c, 4)
}

pub(super) fn date(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x139030 {
        c.eax = 0;
        logic_flags(c, 0);
        c.ecx = c.esi;
        for off in [0, 4, 8, 12] {
            m.set_u32(at(c.ecx, off), 0)?
        }
        reserve(c, 16);
        c.edx = c.esp;
        m.set_u32(at(c.ecx, 16), 0)?;
        push(c, m, c.edx)?;
        m.set_u32(at(c.ecx, 20), 0)?;
        return m.call(c, 0x33198b, 0x139051);
    }
    c.eax = word(m, c.esp)?;
    c.ecx = word(m, sp(c, 2))?;
    c.edx = word(m, sp(c, 6))?;
    m.set_u32(c.esi, c.eax)?;
    c.eax = word(m, sp(c, 8))?;
    m.set_u32(at(c.esi, 4), c.ecx)?;
    c.ecx = word(m, sp(c, 10))?;
    m.set_u32(at(c.esi, 8), c.edx)?;
    c.edx = word(m, sp(c, 12))?;
    m.set_u32(at(c.esi, 12), c.eax)?;
    m.set_u32(at(c.esi, 16), c.ecx)?;
    m.set_u32(at(c.esi, 20), c.edx)?;
    release(c, 16);
    m.ret(c, 0)
}

pub(super) fn holiday(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x139090 {
        reserve(c, 24);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = sp(c, 8);
        c.edi = 0;
        logic_flags(c, 0);
        return m.call(c, 0x139030, 0x1390a0);
    }
    c.eax = m.u32(sp(c, 12))?;
    let day = if matches!(c.eax, 1 | 7 | 10 | 12) {
        equal(c, c.eax, c.eax);
        m.u32(sp(c, 16))?
    } else {
        0
    };
    c.edi = match (c.eax, day) {
        (12, 25) => 1,
        (1, 1) => 2,
        (10, 31) => 3,
        (7, 7) => 4,
        (7, 4) => 5,
        (12, 12) => 6,
        _ => c.edi,
    };
    c.eax = c.edi;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 24);
    m.ret(c, 0)
}
