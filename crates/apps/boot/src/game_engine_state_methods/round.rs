use super::*;

/// A joined player with a team is playing while alive or eligible for
/// another spawn. The lives check is a rule hook.
pub(super) fn player_is_playing(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    let playing = if pc == 0x158a50 {
        c.ecx = m.u32(PLAYERS)?;
        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = imul(c, c.esi & 0xffff, PLAYER_SIZE);
        add_flags(c, c.eax, c.edx);
        c.eax = c.eax.wrapping_add(c.edx);
        half(&mut c.edx, word(m, c.eax.wrapping_add(2))?);
        push(c, m, c.ebx)?;
        byte(&mut c.ebx, 0);
        if !test(c, c.edx & 1) || test(c, c.edx & 2) {
            false
        } else {
            c.ecx = NONE;
            let team = m.u8(c.eax.wrapping_add(0xc0))?;
            sub_flags(c, team.into(), 0xff, 8);
            if team == 0xff {
                false
            } else if !equal(c, m.u32(c.eax.wrapping_add(0x2c))?, NONE) {
                true
            } else if test(c, (c.edx >> 8) & 0x40) {
                false
            } else {
                c.ecx = c.esi;
                return m.call(c, 0x15db30, 0x158a99);
            }
        }
    } else {
        !test_al(c)
    };
    byte(&mut c.eax, if playing { 1 } else { c.ebx as u8 });
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

/// In a team variant, the count is the low eight bits of the historical
/// team mask. Otherwise it counts occupied slots in the player data array.
pub(super) fn ever_active(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    reserve(c, 8);
    for v in [c.ebx, c.ebp, c.esi] {
        push(c, m, v)?;
    }
    c.esi = m.u32(ENGINE)?;
    c.ecx = mode(m, c.esi)?;
    c.edx = engine(m, c.ecx)?;
    c.eax = 0;
    let active = test(c, c.edx);
    push(c, m, c.edi)?;
    let teams = if active {
        c.edx = m.u32(OPTIONS)?;
        let flag = m.u8(c.edx.wrapping_add(0x184))? & 1;
        byte(&mut c.ebx, flag);
        m.set_u8(c.esp.wrapping_add(0x13), flag)?;
        flag != 0
    } else {
        false
    };
    if teams {
        c.eax = (word(m, c.esi.wrapping_add(0xe))? & 0xff).count_ones();
        // Final cursor and limit from the four-way unrolled loop.
        c.edx = 10;
        c.ecx = 8;
    } else {
        c.ebx = m.u32(PLAYERS)?;
        c.edx = 0;
        while (c.edx as i32) >= 0 {
            c.edi = m.u32(c.ebx.wrapping_add(0x38))?;
            if c.edx as i32 >= c.edi as i32 {
                break;
            }
            c.esi = m.u32(c.ebx.wrapping_add(0x48))?;
            while (c.edx as i32) < c.edi as i32 {
                c.ecx = c.edx >> 5;
                c.ebp = 1 << (c.edx & 31);
                if m.u32(c.esi.wrapping_add(c.ecx * 4))? & c.ebp != 0 {
                    break;
                }
                c.edx += 1;
            }
            if c.edx == c.edi {
                break;
            }
            c.ecx = m.u32(c.ebx.wrapping_add(0x24))?;
            c.esi = m.u32(c.ebx.wrapping_add(0x44))?;
            c.ecx = c.ecx.wrapping_mul(c.edx).wrapping_add(c.esi);
            m.set_u32(c.esp.wrapping_add(0x14), c.ecx)?;
            if c.ecx == 0 {
                break;
            }
            c.eax = c.eax.wrapping_add(1);
            c.edx += 1;
        }
    }
    restore_saved(c, m)?;
    release(c, 8);
    m.ret(c, 0)
}

/// Two independent masks count represented teams and teams still in
/// contention. Keep the last eligible handle, even for an already counted
/// team. Stack arguments are that handle, contenders, and represented teams.
pub(super) fn living_or_connecting(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x158c00 {
        reserve(c, 0x20);
        push(c, m, c.ebx)?;
        c.ebx = m.u32(PLAYERS)?;
        push(c, m, c.ebp)?;
        c.eax = 0;
        logic_flags(c, 0);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        for off in [0x14, 0x10, 0x18] {
            m.set_u32(c.esp.wrapping_add(off), 0)?;
        }
        m.set_u32(c.esp.wrapping_add(0x2c), NONE)?;
        m.set_u32(c.esp.wrapping_add(0x1c), 0)?;
    } else if test_al(c) || m.u8(c.edi.wrapping_add(2))? & 3 == 0 {
        c.eax = m.u32(c.esp.wrapping_add(0x14))?;
        c.edx = m.u32(c.esp.wrapping_add(0x34))?;
        m.set_u32(c.edx, c.esi)?;
        if c.eax & c.ebp == 0 {
            c.ecx = c.eax | c.ebp;
            c.eax = m.u32(c.esp.wrapping_add(0x1c))?;
            m.set_u32(c.esp.wrapping_add(0x14), c.ecx)?;
            c.eax = inc(c, c.eax);
            m.set_u32(c.esp.wrapping_add(0x1c), c.eax)?;
        }
    }
    loop {
        c.eax = m.u32(c.esp.wrapping_add(0x2c))?.wrapping_add(1);
        if (c.eax as i32) < 0 {
            break;
        }
        c.esi = m.u32(c.ebx.wrapping_add(0x38))?;
        if c.eax as i32 >= c.esi as i32 {
            break;
        }
        c.edx = m.u32(c.ebx.wrapping_add(0x48))?;
        while (c.eax as i32) < c.esi as i32 {
            c.ecx = c.eax >> 5;
            c.edi = 1 << (c.eax & 31);
            if m.u32(c.edx.wrapping_add(c.ecx * 4))? & c.edi != 0 {
                break;
            }
            c.eax += 1;
        }
        if c.eax == c.esi {
            break;
        }
        c.edi = m.u32(c.ebx.wrapping_add(0x24))?;
        c.esi = m.u32(c.ebx.wrapping_add(0x44))?;
        c.edi = imul(c, c.edi, c.eax);
        c.ecx = m.u8(c.edi.wrapping_add(c.esi).wrapping_add(0xc0))? as i8 as u32;
        c.edi = c.edi.wrapping_add(c.esi);
        c.esi = (word(m, c.edi)? << 16) | c.eax;
        m.set_u32(c.esp.wrapping_add(0x2c), c.eax)?;
        if m.u8(c.edi.wrapping_add(2))? & 2 != 0 || c.ecx >= 16 {
            continue;
        }
        c.eax = m.u32(c.esp.wrapping_add(0x10))?;
        c.ebp = 1 << c.ecx;
        if !test(c, c.ebp & c.eax) {
            c.ecx = c.eax | c.ebp;
            c.eax = m.u32(c.esp.wrapping_add(0x18))?;
            c.eax = inc(c, c.eax);
            m.set_u32(c.esp.wrapping_add(0x10), c.ecx)?;
            m.set_u32(c.esp.wrapping_add(0x18), c.eax)?;
        }
        return m.call(c, 0x158a50, 0x158cee);
    }
    c.eax = m.u32(c.esp.wrapping_add(0x3c))?;
    let represented = test(c, c.eax);
    restore_saved(c, m)?;
    if represented {
        c.ecx = m.u32(c.esp.wrapping_add(8))?;
        m.set_u32(c.eax, c.ecx)?;
    }
    c.eax = m.u32(c.esp.wrapping_add(0x28))?;
    if test(c, c.eax) {
        c.edx = m.u32(c.esp.wrapping_add(12))?;
        m.set_u32(c.eax, c.edx)?;
    }
    release(c, 0x20);
    m.ret(c, 12)
}

/// A solo start ends only with no contenders. After a contested start,
/// one surviving team or player can win. BL records the forfeit case.
pub(super) fn should_end(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x158d20 => {
            reserve(c, 16);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(ENGINE)?;
            c.eax = mode(m, c.ebp)?;
            c.ecx = engine(m, c.eax)?;
            byte(&mut c.ebx, 0);
            let active = test(c, c.ecx);
            m.set_u8(c.esp.wrapping_add(11), 0)?;
            if active {
                push(c, m, c.esi)?;
                m.set_u32(c.esp.wrapping_add(0x18), NONE)?;
                return m.call(c, 0x158ab0, 0x158d55);
            }
        }
        0x158d55 => {
            c.ecx = c.esp.wrapping_add(0x14);
            push(c, m, c.ecx)?;
            c.edx = c.esp.wrapping_add(0x14);
            c.esi = c.eax as i16 as u32;
            push(c, m, c.edx)?;
            c.eax = c.esp.wrapping_add(0x20);
            push(c, m, c.eax)?;
            return m.call(c, 0x158c00, 0x158d6c);
        }
        0x158d6c => {
            c.ecx = m.u32(c.esp.wrapping_add(0x14))?;
            c.eax = m.u32(c.esp.wrapping_add(0x10))?;
            let threshold = if c.esi as i32 > 1 { 2 } else { 1 };
            let end = (c.eax as i32) < threshold;
            m.set_u8(c.esp.wrapping_add(15), u8::from(end))?;
            byte(&mut c.ebx, u8::from((c.ecx as i32) < threshold));
            byte(&mut c.ecx, end.into());
            if end && c.eax == 1 {
                c.esi = m.u32(c.esp.wrapping_add(0x18))?;
                if !equal(c, c.esi, NONE) {
                    return m.call(c, 0x15eaf0, 0x158db0);
                }
            }
            c.esi = pop(c, m)?;
        }
        0x158db0 => {
            if test_al(c) {
                c.ecx = m.u32(PLAYERS)?;
                c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                c.esi = imul(c, c.esi & 0xffff, PLAYER_SIZE);
                c.eax = m.u8(c.edx.wrapping_add(c.esi).wrapping_add(0xc0))? as i8 as u32;
                m.set_u32(c.edi, c.eax)?;
                if c.ebx as u8 == 0 {
                    c.edx = m.u32(OPTIONS)?;
                    c.ecx = m.u32(c.edx.wrapping_add(0x180))?;
                    if matches!(c.ecx, 1 | 9)
                        && m.u32(c.edx.wrapping_add(0x240))? == 1
                        && m.u32(c.ebp.wrapping_add(0x2f0))? == c.eax
                    {
                        m.set_u32(c.edi, NONE)?;
                    }
                }
            } else {
                m.set_u32(c.edi, c.esi)?;
            }
            c.esi = pop(c, m)?;
        }
        _ => unreachable!(),
    }
    c.eax = m.u32(c.esp.wrapping_add(0x1c))?;
    if test(c, c.eax) {
        m.set_u8(c.eax, c.ebx as u8)?;
    }
    byte(&mut c.eax, m.u8(c.esp.wrapping_add(11))?);
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 16);
    m.ret(c, 4)
}

pub(super) fn test_end(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15ba20 {
        reserve(c, 8);
        c.eax = m.u32(ENGINE)?;
        c.ecx = mode(m, c.eax)?;
        c.edx = engine(m, c.ecx)?;
        let active = test(c, c.edx);
        m.set_u32(c.esp.wrapping_add(4), NONE)?;
        m.set_u8(c.esp, 0)?;
        if active {
            c.ecx = 1;
            if word(m, c.eax.wrapping_add(0x6c))? == 1 {
                c.edx = m.u32(OPTIONS)?;
                push(c, m, c.ebx)?;
                let protocol = m.u8(c.edx.wrapping_add(12))?;
                sub_flags(c, protocol.into(), 4, 8);
                if protocol == 4 || equal(c, m.u32(c.eax.wrapping_add(0xc04))?, 1) {
                    push(c, m, c.edi)?;
                    c.eax = c.esp.wrapping_add(8);
                    push(c, m, c.eax)?;
                    c.edi = c.esp.wrapping_add(16);
                    return m.call(c, 0x158d20, 0x15ba74);
                }
                c.ebx = pop(c, m)?;
            }
        }
    } else {
        if pc == 0x15ba74 {
            let end = test_al(c);
            c.edi = pop(c, m)?;
            if end {
                c.ecx = m.u32(c.esp.wrapping_add(4))?;
                c.ebx = m.u32(c.esp.wrapping_add(8))?;
                push(c, m, c.ecx)?;
                return m.call(c, 0x15b3a0, 0x15ba87);
            }
        }
        c.ebx = pop(c, m)?;
    }
    release(c, 8);
    m.ret(c, 0)
}

pub(super) fn build_lighting(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x158e20 {
        reserve(c, 16);
        c.eax = m.u32(PLAYERS)?;
        push(c, m, c.esi)?;
        m.set_u32(c.esp.wrapping_add(8), c.eax)?;
        c.eax = NONE;
        logic_flags(c, NONE);
        push(c, m, c.edi)?;
        c.esi = c.esp.wrapping_add(8);
        c.edi = 0;
        logic_flags(c, 0);
        m.set_u32(c.esp.wrapping_add(0x14), NONE)?;
        m.set_u32(c.esp.wrapping_add(0x10), NONE)?;
        return m.call(c, NEXT_PLAYER, 0x158e44);
    }
    if test_al(c) {
        c.esi = c.esp.wrapping_add(8);
        c.edi = inc(c, c.edi);
        return m.call(c, NEXT_PLAYER, 0x158e5a);
    }
    if pc == 0x158e5a {
        c.eax = m.u32(ENGINE)?;
        for (min, flag) in [(7, 2), (5, 4), (9, 8)] {
            if c.edi as i32 >= min {
                let v = m.u32(c.eax)? | flag;
                m.set_u32(c.eax, v)?;
                logic_flags(c, v);
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 16);
    m.ret(c, 0)
}

/// The place queries return twice the place with a tie bit. The signed
/// division truncates toward zero (CDQ, SUB, SAR).
fn place(c: &mut CpuAbi) {
    c.edx = (c.eax as i32 >> 31) as u32;
    let biased = c.eax.wrapping_sub(c.edx);
    c.eax = (biased as i32 >> 1) as u32;
    logic_flags(c, c.eax);
    c.eflags |= biased & 1;
}

fn select_standings(c: &mut CpuAbi, flag: u8) {
    logic_flags(c, flag as i8 as u32);
    c.ecx = u32::from(flag != 0);
    c.eax = c.ecx;
}

pub(super) fn team_place(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x158e90 {
        c.eax = m.u32(OPTIONS)?;
        select_standings(c, m.u8(c.eax.wrapping_add(0x1128))?);
        return m.call(c, 0x23f360, 0x158ea9);
    }
    place(c);
    m.ret(c, 0)
}

pub(super) fn teams_tied(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x158eb0 {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(OPTIONS)?;
        push(c, m, c.esi)?;
        c.esi = m.u32(ENGINE)?;
        push(c, m, c.edi)?;
        byte(&mut c.ebx, 1);
        c.edi = 0;
    } else {
        place(c);
        if c.eax as i32 > 0 {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            byte(&mut c.eax, 0);
            logic_flags(c, 0);
            c.ebx = pop(c, m)?;
            c.ecx = pop(c, m)?;
            return m.ret(c, 0);
        }
        c.edi = c.edi.wrapping_add(1);
    }
    while c.edi < 8 {
        c.eax = mode(m, c.esi)?;
        c.ecx = engine(m, c.eax)?;
        if test(c, c.ecx) {
            let teams = m.u8(c.ebp.wrapping_add(0x184))? & 1;
            byte(&mut c.ecx, teams);
            m.set_u8(c.esp.wrapping_add(0x13), teams)?;
            if teams != 0 {
                c.edx = word(m, c.esi.wrapping_add(0xe))?;
                c.ecx = c.edi;
                c.eax = u32::from(c.edx & (1 << c.edi) != 0);
                if c.eax != 0 {
                    select_standings(c, m.u8(c.ebp.wrapping_add(0x1128))?);
                    return m.call(c, 0x23f360, 0x158f23);
                }
            }
        }
        c.edi += 1;
    }
    sub_flags(c, c.edi, 8, 32);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    byte(&mut c.eax, c.ebx as u8);
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn players_tied(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x158f50 {
        reserve(c, 0x14);
        c.eax = m.u32(PLAYERS)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = c.esp.wrapping_add(12);
        c.edi = 0;
        logic_flags(c, 0);
        m.set_u8(c.esp.wrapping_add(11), 1)?;
        player_iterator(m, c.esi, c.eax)?;
        return m.call(c, NEXT_PLAYER, 0x158f7e);
    }
    if pc == 0x158fac {
        place(c);
        logic_flags(c, c.eax);
        if c.eax as i32 <= 0 {
            c.esi = c.esp.wrapping_add(16);
            return m.call(c, NEXT_PLAYER, 0x158fbe);
        }
        byte(&mut c.eax, 0);
    } else if test_al(c) {
        if pc == 0x158f7e {
            push(c, m, c.ebp)?;
            c.ebp = m.u32(OPTIONS)?;
        }
        let flag = m.u8(c.ebp.wrapping_add(0x1128))?;
        c.edx = m.u32(c.esp.wrapping_add(0x18))?;
        c.edi = c.edi.wrapping_add(1);
        select_standings(c, flag);
        push(c, m, NONE)?;
        push(c, m, c.edx)?;
        return m.call(c, 0x23f260, 0x158fac);
    } else {
        byte(
            &mut c.eax,
            m.u8(c.esp.wrapping_add(if pc == 0x158f7e { 11 } else { 15 }))?,
        );
    }
    if pc != 0x158f7e {
        c.ebp = pop(c, m)?;
        if c.edi == 1 {
            byte(&mut c.eax, 0);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 0x14);
    m.ret(c, 0)
}
