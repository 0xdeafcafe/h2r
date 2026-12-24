use super::*;

const OBJECTS: u32 = 0x4e0300;
const RESPAWN: u32 = 0x164;
const TEAM: u32 = 0xc0;

pub(super) fn rejoin(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x157ed0 => {
            reserve(c, 0x28);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(ENGINE)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = mode(m, c.ebp)?;
            c.ecx = engine(m, c.eax)?;
            if test(c, c.ecx) {
                c.eax = m.u32(OPTIONS)?;
                let protocol = m.u8(c.eax.wrapping_add(12))?;
                byte(&mut c.ecx, protocol);
                push(c, m, c.esi)?;
                c.esi = c.edi & 0xffff;
                sub_flags(c, protocol.into(), 4, 8);
                if protocol != 4 {
                    let teams = m.u8(c.eax.wrapping_add(0x184))? & 1;
                    byte(&mut c.ecx, teams);
                    logic_flags(c, teams.into());
                    m.set_u8(c.esp.wrapping_add(15), teams)?;
                    if teams != 0 {
                        return m.call(c, 0x158140, 0x157f1c);
                    }
                }
                return notify_rejoin(c, m);
            }
        }
        0x157f1c => return notify_rejoin(c, m),
        0x157f2f => {
            c.edx = m.u32(PLAYERS)?;
            c.ecx = imul(c, c.esi, PLAYER_SIZE);
            c.eax = 0;
            c.ebp = NONE;
            logic_flags(c, NONE);
            let event = c.esp.wrapping_add(0x10);
            m.set_u32(event, 0)?;
            m.set_u32(event.wrapping_add(0x1c), 0)?;
            c.eax = m.u32(c.edx.wrapping_add(0x44))?;
            c.edx = m.u32(OPTIONS)?;
            for (off, v) in [(16, NONE), (4, 0x18), (8, NONE), (20, NONE), (24, NONE)] {
                m.set_u32(event.wrapping_add(off), v)?;
            }
            set_word(m, event.wrapping_add(32), NONE)?;
            m.set_u32(event.wrapping_add(12), c.edi)?;
            c.ecx = m.u8(c.ecx.wrapping_add(c.eax).wrapping_add(TEAM))? as i8 as u32;
            let protocol = m.u8(c.edx.wrapping_add(12))?;
            sub_flags(c, protocol.into(), 4, 8);
            m.set_u32(event.wrapping_add(16), c.ecx)?;
            if protocol != 4 {
                c.edx = event;
                return m.call(c, 0x0a7c50, 0x157f8f);
            }
            return m.call(c, 0x196470, 0x157f9d);
        }
        0x157f8f => {
            c.edi = c.esp.wrapping_add(16);
            return m.call(c, 0x19eb30, 0x157f98);
        }
        0x157f98 => return m.call(c, 0x196470, 0x157f9d),
        0x157f9d => {
            byte(&mut c.eax, m.u8(0x510ca0)?);
            if test_al(c) {
                byte(&mut c.eax, m.u8(0x510ca1)?);
                if !test_al(c) {
                    c.eax = word(m, 0x46ddc8)?;
                    c.ecx = word(m, 0x46ddca)?;
                    if c.esi != c.ebp {
                        c.esi = c.esi.wrapping_mul(0x36a).wrapping_add(0x511bf4);
                        if c.eax <= 1 {
                            c.eax = c.ecx.min(1);
                        }
                        // Update the low fifteen bits, retaining the high flag.
                        let old = word(m, c.esi)?;
                        c.ecx = (old ^ c.eax) & 0x7fff;
                        set_word(m, c.esi, old ^ c.ecx)?;
                    }
                }
            }
            c.esi = pop(c, m)?;
        }
        _ => unreachable!(),
    }
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    release(c, 0x28);
    m.ret(c, 0)
}

fn notify_rejoin(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edx = mode(m, c.ebp)?;
    c.ecx = engine(m, c.edx)?;
    c.eax = m.u32(c.ecx)?;
    push(c, m, c.edi)?;
    m.call(c, m.u32(c.eax.wrapping_add(0x20))?, 0x157f2f)
}

/// Release the old unit. Only if the unit remains linked does retail
/// force the player out and set the two-second respawn delay.
pub(super) fn prepare_team_change(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x158090 {
        push(c, m, c.ecx)?;
        c.eax = m.u32(ENGINE)?;
        c.ecx = mode(m, c.eax)?;
        c.eax = engine(m, c.ecx)?;
        if test(c, c.eax) {
            c.eax = m.u32(OPTIONS)?;
            let teams = m.u8(c.eax.wrapping_add(0x184))? & 1;
            byte(&mut c.edx, teams);
            m.set_u8(c.esp.wrapping_add(3), teams)?;
            if test(c, teams.into()) {
                let protocol = m.u8(c.eax.wrapping_add(12))?;
                sub_flags(c, protocol.into(), 4, 8);
                if protocol != 4 {
                    c.eax = m.u32(PLAYERS)?;
                    c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
                    push(c, m, c.ebp)?;
                    c.ebp = m.u32(c.esp.wrapping_add(12))?;
                    c.ebp = imul(c, c.ebp & 0xffff, PLAYER_SIZE);
                    add_flags(c, c.ebp, c.ecx);
                    c.ebp = c.ebp.wrapping_add(c.ecx);
                    let old = m.u8(c.ebp.wrapping_add(TEAM))? as i8 as u16 as u32;
                    half(&mut c.ecx, old);
                    let next = word(m, c.esp.wrapping_add(16))?;
                    sub_flags(c, next, old, 16);
                    if old != next {
                        push(c, m, c.ebx)?;
                        push(c, m, c.edi)?;
                        c.edi = m.u32(c.ebp.wrapping_add(0x2c))?;
                        c.ebx = NONE;
                        if !equal(c, c.edi, c.ebx) {
                            for v in [c.esi, 1, 1, 0] {
                                push(c, m, v)?;
                            }
                            c.esi = 0;
                            logic_flags(c, 0);
                            return m.call(c, 0x0dbfb0, 0x158109);
                        }
                        c.edi = pop(c, m)?;
                        c.ebx = pop(c, m)?;
                    }
                    c.ebp = pop(c, m)?;
                }
            }
        }
    } else {
        if pc == 0x158109 {
            let removed = equal(c, m.u32(c.ebp.wrapping_add(0x2c))?, c.ebx);
            c.esi = pop(c, m)?;
            if !removed {
                c.edx = m.u32(c.esp.wrapping_add(0x14))?;
                push(c, m, c.edx)?;
                return m.call(c, 0x14cad0, 0x158119);
            }
        } else {
            c.eax = m.u32(CLOCK)?;
            let rate = word(m, c.eax.wrapping_add(2))? as i16 as u32;
            c.ecx = rate << 1;
            logic_flags(c, c.ecx);
            let carry = rate >> 31;
            c.eflags |= carry | ((carry ^ (c.ecx >> 31)) << 11);
            m.set_u32(c.ebp.wrapping_add(RESPAWN), c.ecx)?;
        }
        c.edi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.ebp = pop(c, m)?;
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 8)
}

pub(super) fn changed_team(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x1582d0 => {
            reserve(c, 0x28);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(ENGINE)?;
            c.esi = c.eax;
            c.eax = mode(m, c.edi)?;
            c.ecx = engine(m, c.eax)?;
            if test(c, c.ecx) {
                c.ecx = m.u32(OPTIONS)?;
                let teams = m.u8(c.ecx.wrapping_add(0x184))? & 1;
                byte(&mut c.edx, teams);
                m.set_u8(c.esp.wrapping_add(11), teams)?;
                if teams != 0 {
                    let protocol = m.u8(c.ecx.wrapping_add(12))?;
                    sub_flags(c, protocol.into(), 4, 8);
                    c.eax = c.edi.wrapping_add(0x304);
                    if protocol == 4 {
                        return notify_team_change(c, m);
                    }
                    push(c, m, c.eax)?;
                    c.edx = 0;
                    logic_flags(c, 0);
                    c.eax = c.esi;
                    return m.call(c, 0x1e9c90, 0x158321);
                }
            }
        }
        0x158321 => return notify_team_change(c, m),
        0x158334 | 0x158345 => {
            if pc == 0x158334 {
                c.edi = m.u32(OPTIONS)?;
                let protocol = m.u8(c.edi.wrapping_add(12))?;
                sub_flags(c, protocol.into(), 4, 8);
                if protocol != 4 {
                    return m.call(c, 0x158140, 0x158345);
                }
            }
            c.eax = m.u32(CLOCK)?;
            if m.u32(c.eax.wrapping_add(8))? as i32 > 1 {
                c.ecx = m.u32(PLAYERS)?;
                c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
                c.ecx = word(m, c.esp.wrapping_add(0x34))? as i16 as u32;
                let event = c.esp.wrapping_add(12);
                m.set_u32(event.wrapping_add(12), c.esi)?;
                c.esi = imul(c, c.esi & 0xffff, PLAYER_SIZE);
                c.eax = NONE;
                logic_flags(c, NONE);
                for off in [16, 24, 8, 20] {
                    m.set_u32(event.wrapping_add(off), NONE)?;
                }
                set_word(m, event.wrapping_add(32), NONE)?;
                m.set_u32(event, 0)?;
                m.set_u32(event.wrapping_add(4), 0x17)?;
                m.set_u32(event.wrapping_add(28), 0)?;
                c.eax = m.u8(c.edx.wrapping_add(c.esi).wrapping_add(TEAM))? as i8 as u32;
                m.set_u32(event.wrapping_add(16), c.eax)?;
                let protocol = m.u8(c.edi.wrapping_add(12))?;
                sub_flags(c, protocol.into(), 4, 8);
                m.set_u32(event.wrapping_add(24), c.ecx)?;
                if protocol != 4 {
                    c.edx = event;
                    return m.call(c, 0x0a7c50, 0x1583bd);
                }
            }
        }
        0x1583bd => {
            c.edi = c.esp.wrapping_add(12);
            return m.call(c, 0x19eb30, 0x1583c6);
        }
        0x1583c6 => {}
        _ => unreachable!(),
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 0x28);
    m.ret(c, 4)
}

fn notify_team_change(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = mode(m, c.edi)?;
    c.ecx = engine(m, c.eax)?;
    c.edx = m.u32(c.ecx)?;
    push(c, m, c.esi)?;
    m.call(c, m.u32(c.edx.wrapping_add(0x28))?, 0x158334)
}

pub(super) fn has_passengers(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x158ff0 {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = (c.ebx & 0xffff) * 3;
        c.eax = m.u32(c.edx.wrapping_add(c.eax * 4 + 8))?;
        c.ecx = m.u32(c.eax)?;
        c.edx = m.u32(TAGS)?;
        c.ecx = (c.ecx & 0xffff) << 4;
        c.eax = m.u32(c.ecx.wrapping_add(c.edx).wrapping_add(8))?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = m.u32(c.eax.wrapping_add(0x1c8))?;
        c.esi = 0;
        logic_flags(c, c.edi);
    } else if equal(c, c.eax, NONE) {
        c.esi = inc(c, c.esi);
        sub_flags(c, c.esi, c.edi, 32);
    } else {
        return seat_result(c, m);
    }
    if (c.esi as i32) < c.edi as i32 {
        push(c, m, c.esi)?;
        c.eax = c.ebx;
        return m.call(c, 0x0c8f60, 0x159038);
    }
    seat_result(c, m)
}

fn seat_result(c: &mut CpuAbi, m: &Guest) -> Outcome {
    c.eax = u32::from(!equal(c, c.esi, c.edi));
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// Among non-enemies use the earliest positive respawn time no earlier
/// than the stack minimum. EAX is the player, ECX the starting deadline.
pub(super) fn inherit_respawn(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15d6c0 {
        reserve(c, 16);
        c.eax = imul(c, c.eax & 0xffff, PLAYER_SIZE);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = m.u32(c.esp.wrapping_add(0x1c))?;
        c.ebx = c.ecx;
        c.ecx = m.u32(PLAYERS)?;
        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
        push(c, m, c.esi)?;
        add_flags(c, c.eax, c.edx);
        c.eax = c.eax.wrapping_add(c.edx);
        push(c, m, c.edi)?;
        c.edi = c.eax;
        c.eax = NONE;
        logic_flags(c, NONE);
        c.esi = c.esp.wrapping_add(16);
        player_iterator(m, c.esi, c.ecx)?;
        return m.call(c, NEXT_PLAYER, 0x15d6fd);
    }
    if pc == 0x15d738 {
        if !test_al(c) {
            c.eax = m.u32(c.esi.wrapping_add(RESPAWN))?;
            sub_flags(c, c.eax, c.ebp, 32);
            if c.eax as i32 >= c.ebp as i32 {
                sub_flags(c, c.eax, c.ebx, 32);
                if (c.eax as i32) < c.ebx as i32 {
                    c.ebx = c.eax;
                }
            }
        }
    } else if test_al(c) {
        c.esi = m.u32(c.esp.wrapping_add(16))?;
        c.eax = m.u32(c.esi.wrapping_add(RESPAWN))?;
        logic_flags(c, c.eax);
        if c.eax as i32 > 0 {
            c.eax = m.u32(ENGINE)?;
            c.ecx = mode(m, c.eax)?;
            half(&mut c.eax, m.u8(c.edi.wrapping_add(TEAM))? as i8 as u32);
            c.ecx = engine(m, c.ecx)?;
            c.edx = m.u32(c.ecx)?;
            push(c, m, c.eax)?;
            half(&mut c.eax, m.u8(c.esi.wrapping_add(TEAM))? as i8 as u32);
            push(c, m, c.eax)?;
            return m.call(c, m.u32(c.edx.wrapping_add(0x6c))?, 0x15d738);
        }
    } else {
        m.set_u32(c.edi.wrapping_add(RESPAWN), c.ebx)?;
        restore_saved(c, m)?;
        release(c, 16);
        return m.ret(c, 4);
    }
    c.esi = c.esp.wrapping_add(16);
    m.call(c, NEXT_PLAYER, 0x15d755)
}

pub(super) fn team_out_of_lives(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15db80 {
        c.ecx = m.u32(ENGINE)?;
        c.edx = mode(m, c.ecx)?;
        c.ecx = engine(m, c.edx)?;
        reserve(c, 16);
        byte(&mut c.eax, 0);
        let active = test(c, c.ecx);
        push(c, m, c.ebp)?;
        c.ebp = m.u32(c.esp.wrapping_add(0x18))?;
        if active {
            c.ecx = m.u32(OPTIONS)?;
            let teams = m.u8(c.ecx.wrapping_add(0x184))? & 1;
            byte(&mut c.edx, teams);
            m.set_u8(c.esp.wrapping_add(0x18), teams)?;
            if teams != 0 {
                c.edx = m.u32(c.ecx.wrapping_add(0x1b8))?;
                if c.edx as i32 > 0 {
                    c.eax = m.u32(PLAYERS)?;
                    for v in [c.ebx, c.esi, c.edi] {
                        push(c, m, v)?;
                    }
                    c.edi = NONE;
                    logic_flags(c, NONE);
                    c.esi = c.esp.wrapping_add(16);
                    byte(&mut c.ebx, 1);
                    player_iterator(m, c.esi, c.eax)?;
                    return m.call(c, NEXT_PLAYER, 0x15dbe2);
                }
            }
        }
    } else {
        let exhausted = !test_al(c);
        if !exhausted {
            c.eax = m.u32(c.esp.wrapping_add(16))?;
            c.ecx = m.u8(c.eax.wrapping_add(TEAM))? as i8 as u32;
            let skip = if !equal(c, c.ecx, c.ebp) {
                true
            } else if !equal(c, m.u32(c.eax.wrapping_add(0x2c))?, c.edi) {
                false
            } else {
                let lives = word(m, c.eax.wrapping_add(0x1ac))?;
                sub_flags(c, lives, 0, 16);
                lives == 0
            };
            if skip {
                c.esi = c.esp.wrapping_add(16);
                return m.call(c, NEXT_PLAYER, 0x15dc17);
            }
        }
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        if exhausted {
            byte(&mut c.eax, c.ebx as u8);
        }
        c.ebx = pop(c, m)?;
        if !exhausted {
            byte(&mut c.eax, 0);
            logic_flags(c, 0);
        }
    }
    c.ebp = pop(c, m)?;
    release(c, 16);
    m.ret(c, 4)
}

/// Refresh the local users' state indices. Only a change resets the
/// timer and looks up the matching multiplayer globals row.
pub(super) fn update_states(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15ebd0 {
        c.ecx = m.u32(USERS)?;
        push(c, m, c.ebx)?;
        c.ebx = NONE;
        c.eax = 0;
        c.ecx = c.ecx.wrapping_add(12);
        while c.eax < 4 {
            if m.u32(c.ecx)? != NONE {
                c.ebx = c.eax;
                break;
            }
            c.eax += 1;
            c.ecx = c.ecx.wrapping_add(4);
        }
        if equal(c, c.ebx, NONE) {
            c.ebx = pop(c, m)?;
            return m.ret(c, 0);
        }
        for v in [c.ebp, c.esi, c.edi] {
            push(c, m, v)?;
        }
        if let Some(call) = query_user(c, m)? {
            return Ok(call);
        }
    } else {
        c.ecx = c.ebx.wrapping_mul(12);
        let state = USER_STATES.wrapping_add(c.ecx);
        if !equal(c, c.eax, m.u32(state)?) {
            c.edx = m.u32(GLOBALS)?;
            c.edx = m.u32(c.edx.wrapping_add(0x16c))?;
            c.esi = m.u32(TAGS)?;
            c.edx = (c.edx & 0xffff) << 4;
            c.edx = m.u32(c.edx.wrapping_add(c.esi).wrapping_add(8))?;
            c.esi = m.u32(c.edx.wrapping_add(12))?;
            c.edx = 0;
            logic_flags(c, 0);
            m.set_u32(state, c.eax)?;
            m.set_u32(state.wrapping_add(4), 0)?;
            m.set_u32(state.wrapping_add(8), NONE)?;
            c.edi = m.u32(c.esi.wrapping_add(0x538))?;
            if c.edi as i32 > 0 {
                c.esi = m.u32(c.esi.wrapping_add(0x53c))?.wrapping_add(4);
                while c.edx < c.edi {
                    c.ebp = word(m, c.esi)? as i16 as u32;
                    if c.ebp == c.eax {
                        m.set_u32(state.wrapping_add(8), c.edx)?;
                        break;
                    }
                    c.edx += 1;
                    c.esi = c.esi.wrapping_add(0x1c);
                }
            }
        }
    }
    loop {
        c.edx = NONE;
        c.eax = c.ebx.wrapping_add(1);
        if (c.eax as i32) < 4 {
            c.ecx = m.u32(USERS)?;
            c.ecx = c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(12);
            while (c.eax as i32) < 4 {
                if m.u32(c.ecx)? != NONE {
                    c.edx = c.eax;
                    break;
                }
                c.eax = c.eax.wrapping_add(1);
                c.ecx = c.ecx.wrapping_add(4);
            }
        }
        c.ebx = c.edx;
        if equal(c, c.edx, NONE) {
            break;
        }
        if let Some(call) = query_user(c, m)? {
            return Ok(call);
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

fn query_user(c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    c.eax = m.u32(USERS)?;
    c.eax = m.u32(c.eax.wrapping_add(c.ebx.wrapping_mul(4)).wrapping_add(12))?;
    if equal(c, c.eax, NONE) {
        return Ok(None);
    }
    push(c, m, c.eax)?;
    m.call(c, 0x15ee30, 0x15ec1d).map(Some)
}

/// Set the sitting-out bit if eliminated or benched for team balance.
/// Queue replication only on a transition for a bound player.
pub(super) fn sitting_out(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15ed60 {
        c.eax = m.u32(OPTIONS)?;
        let protocol = m.u8(c.eax.wrapping_add(12))?;
        byte(&mut c.ecx, protocol);
        reserve(c, 16);
        if protocol == 4 {
            release(c, 16);
            return m.ret(c, 0);
        }
        c.ecx = m.u32(PLAYERS)?;
        c.eax = NONE;
        logic_flags(c, NONE);
        push(c, m, c.esi)?;
        c.esi = c.esp.wrapping_add(4);
        player_iterator(m, c.esi, c.ecx)?;
        return m.call(c, NEXT_PLAYER, 0x15ed93);
    }
    if matches!(pc, 0x15ed93 | 0x15ee1d) {
        if !test_al(c) {
            if pc == 0x15ee1d {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                c.ebx = pop(c, m)?;
            }
            c.esi = pop(c, m)?;
            release(c, 16);
            return m.ret(c, 0);
        }
        if pc == 0x15ed93 {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(ENGINE)?;
            push(c, m, c.edi)?;
        }
        c.edi = m.u32(c.esp.wrapping_add(0x18))?;
        c.eax = c.edi;
        byte(&mut c.ebx, 0);
        logic_flags(c, 0);
        return m.call(c, 0x15d770, 0x15edb1);
    }
    if pc != 0x15ee14 {
        let out = test_al(c);
        if !out && pc == 0x15edb1 {
            c.eax = c.edi;
            return m.call(c, 0x15d920, 0x15edbc);
        }
        if out {
            byte(&mut c.ebx, 1);
        }
        c.esi = m.u32(c.esp.wrapping_add(16))?;
        c.eax = word(m, c.esi.wrapping_add(2))?;
        c.edx = (c.eax >> 14) & 1;
        sub_flags(c, c.ebx, c.edx, 8);
        if c.ebx as u8 != c.edx as u8 {
            if c.ebx as u8 != 0 {
                c.eax |= 0x4000;
            } else {
                c.eax &= 0xbfff;
            }
            logic_flags(c, c.eax);
            set_word(m, c.esi.wrapping_add(2), c.eax)?;
            c.eax = mode(m, c.ebp)?;
            c.ecx = engine(m, c.eax)?;
            if test(c, c.ecx) {
                c.ecx = c.edi as i16 as u32;
                c.eax = m.u32(c.ebp.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0x2c))?;
                if !equal(c, c.eax, NONE) {
                    push(c, m, 0x400)?;
                    push(c, m, c.eax)?;
                    return m.call(c, 0x0b58c0, 0x15ee14);
                }
            }
        }
    }
    c.esi = c.esp.wrapping_add(16);
    m.call(c, NEXT_PLAYER, 0x15ee1d)
}
