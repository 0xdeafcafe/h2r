use super::*;

const STATS: u32 = 0x304;

fn status(c: &mut CpuAbi, m: &mut Guest, leading: bool) -> Outcome {
    c.eax = m.u32(sp(c, 44))?;
    let tie = if leading {
        byte(&mut c.ecx, m.u8(at(c.esp, 18))?);
        c.edx = m.u32(sp(c, 48))?;
        c.edx
    } else {
        c.ecx = m.u32(sp(c, 48))?;
        c.ecx
    };
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    m.set_u8(c.eax, leading as u8)?;
    m.set_u8(tie, if leading { c.ecx as u8 } else { 0 })?;
    c.ebx = pop(c, m)?;
    release(c, 20);
    m.ret(c, 12)
}

/// Compare the candidate against other active teams or against every
/// other player. A superior score overrides any ties already found.
pub(super) fn winning_status(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x159460 => {
            reserve(c, 20);
            c.eax = m.u32(sp(c, 24))?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(PLAYERS)?;
            push(c, m, c.esi)?;
            c.eax = mask_slot(c, c.eax);
            c.esi = imul(c, c.eax, PLAYER_SIZE);
            push(c, m, c.edi)?;
            c.esi = add(c, c.esi, m.u32(at(c.ebp, 0x44))?);
            c.edi = m.u32(ENGINE)?;
            c.ecx = mode(m, c.edi)?;
            c.ecx = engine(m, c.ecx)?;
            test(c, c.ecx);
            m.set_u8(sp(c, 18), 0)?;
            if c.ecx != 0 {
                c.edx = m.u32(OPTIONS)?;
                let team = m.u8(at(c.edx, 0x184))? & 1;
                byte(&mut c.edx, team);
                logic_flags(c, team.into());
                m.set_u8(sp(c, 19), team)?;
                if team != 0 {
                    c.edi = m.u8(at(c.esi, 0xc0))? as i8 as u32;
                    return m.call(c, 0x1587f0, 0x1594be);
                }
            }
            c.ebx = 0;
            if test(c, c.ecx) {
                c.ecx = at(c.edi, STATS);
                if test(c, c.ecx) {
                    c.eax = imul(c, c.eax, 28);
                    c.ebx = short(m, at(at(c.eax, c.ecx), 4))?;
                }
            }
            c.eax = NONE;
            logic_flags(c, NONE);
            c.esi = sp(c, 20);
            player_iterator(m, c.esi, c.ebp)?;
            return m.call(c, NEXT_PLAYER, 0x159541);
        }
        0x159541 | 0x15958f => {
            if !test_al(c) {
                return status(c, m, true);
            }
            c.eax = m.u32(sp(c, 28))?;
            if !equal(c, c.eax, m.u32(sp(c, 40))?) {
                c.edx = mode(m, c.edi)?;
                c.esi = engine(m, c.edx)?;
                c.ecx = 0;
                if test(c, c.esi) {
                    c.edx = at(c.edi, STATS);
                    if test(c, c.edx) {
                        c.eax = imul(c, c.eax & 0xffff, 28);
                        c.ecx = short(m, at(at(c.eax, c.edx), 4))?;
                    }
                }
                c.ecx = sub(c, c.ecx, c.ebx);
                if c.ecx == 0 {
                    m.set_u8(sp(c, 18), 1)?
                }
                test(c, c.ecx);
                if c.ecx as i32 > 0 {
                    return status(c, m, false);
                }
            }
            c.esi = sp(c, 20);
            return m.call(c, NEXT_PLAYER, 0x15958f);
        }
        0x1594be => {
            c.ebp = c.eax;
            c.edi = 0;
            logic_flags(c, 0)
        }
        0x1594d4 => {
            if test_al(c) {
                return m.call(c, 0x1587f0, 0x1594dd);
            }
        }
        _ => {
            c.eax = sub(c, c.eax, c.ebp);
            if c.eax == 0 {
                m.set_u8(sp(c, 18), 1)?
            } else if c.eax as i32 > 0 {
                return status(c, m, false);
            }
        }
    }
    if pc != 0x1594be {
        c.edi = inc(c, c.edi);
        equal(c, c.edi, 8);
    }
    while (c.edi as i32) < 8 {
        c.eax = m.u8(at(c.esi, 0xc0))? as i8 as u32;
        if !equal(c, c.edi, c.eax) {
            c.ecx = c.edi;
            return m.call(c, 0x161e60, 0x1594d4);
        }
        c.edi = inc(c, c.edi);
        equal(c, c.edi, 8);
    }
    status(c, m, true)
}

pub(super) fn choose_winner(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15b330 {
        reserve(c, 112);
        push(c, m, c.esi)?;
        push(c, m, 0)?;
        push(c, m, 0)?;
        c.esi = sp(c, 16);
        return m.call(c, 0x23f3e0, 0x15b341);
    }
    c.eax = m.u32(ENGINE)?;
    c.ecx = mode(m, c.eax)?;
    c.eax = engine(m, c.ecx)?;
    let active = test(c, c.eax);
    c.esi = pop(c, m)?;
    let team = if active {
        c.edx = m.u32(OPTIONS)?;
        let flag = m.u8(at(c.edx, 0x184))? & 1;
        byte(&mut c.eax, flag);
        logic_flags(c, flag.into());
        m.set_u8(sp(c, 3), flag)?;
        flag != 0
    } else {
        false
    };
    byte(&mut c.eax, m.u8(at(c.esp, if team { 100 } else { 84 }))?);
    c.eax = if test_al(c) {
        NONE
    } else if team {
        short(m, sp(c, 68))?
    } else {
        m.u32(sp(c, 4))?
    };
    release(c, 112);
    m.ret(c, 0)
}

fn record_win(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.ecx = mode(m, c.ebp)?;
    c.edx = engine(m, c.ecx)?;
    c.eax = if test(c, c.edx) { at(c.ebp, STATS) } else { 0 };
    c.esi = mask_slot(c, m.u32(sp(c, 24))?);
    c.edx = imul(c, c.esi, 28);
    c.edi = at(at(c.edx, c.eax), 18);
    c.eax = inc(c, short(m, c.edi)?);
    equal(
        c,
        c.eax,
        if (c.eax as i32) < -30000 {
            (-30000i32) as u32
        } else {
            30000
        },
    );
    c.eax = (c.eax as i32).clamp(-30000, 30000) as u32;
    set_word(m, c.edi, c.eax)?;
    c.eax = mode(m, c.ebp)?;
    c.ecx = engine(m, c.eax)?;
    if !test(c, c.ecx) {
        return Ok(false);
    }
    c.eax = m.u32(at(c.ebp, 40))?;
    if equal(c, c.eax, NONE) {
        return Ok(false);
    }
    c.ecx = c.esi;
    c.edx = bit(c, c.ecx);
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    Ok(true)
}

/// The results table stores a 15-bit count alongside an independent flag.
fn mirror_win(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    byte(&mut c.eax, m.u8(0x510ca0)?);
    let active = test_al(c);
    c.ecx = short(m, c.edi)?;
    if !active {
        return Ok(());
    }
    byte(&mut c.eax, m.u8(0x510ca1)?);
    if test_al(c) {
        return Ok(());
    }
    let absent = equal(c, c.esi, NONE);
    c.eax = word(m, 0x46de28)?;
    c.edx = word(m, 0x46de2a)?;
    if !absent {
        c.esi = imul(c, c.esi, 0x36a);
        c.esi = add(c, c.esi, 0x511c00);
        if c.ecx as i32 >= c.eax as i32 {
            c.eax = c.ecx.min(c.edx)
        }
        c.ecx = 0;
        logic_flags(c, 0);
        c.ecx = (word(m, c.esi)? ^ c.eax) & 0x7fff;
        logic_flags(c, c.ecx);
        let value = word(m, c.esi)? ^ c.ecx;
        set_word(m, c.esi, value)?;
        logic_flags(c, value as i16 as u32);
    }
    Ok(())
}

pub(super) fn end_round(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x15b3a0 => {
            reserve(c, 20);
            push(c, m, c.ebp)?;
            c.ebp = m.u32(ENGINE)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = NONE;
            c.edi = 0;
            if !equal(c, c.ebx, c.esi) {
                c.eax = mode(m, c.ebp)?;
                c.ecx = engine(m, c.eax)?;
                if test(c, c.ecx) {
                    c.ecx = m.u32(OPTIONS)?;
                    let team = m.u8(at(c.ecx, 0x184))? & 1;
                    byte(&mut c.edx, team);
                    logic_flags(c, team.into());
                    m.set_u8(sp(c, 15), team)?;
                    if team != 0 {
                        push(c, m, 1)?;
                        c.edx = at(c.ebp, STATS);
                        push(c, m, c.ebx)?;
                        c.ecx = 6;
                        c.eax = 7;
                        return m.call(c, 0x1e9df0, 0x15b3ff);
                    }
                }
                c.esi = m.u32(PLAYERS)?;
                c.eax = c.ebx;
                return m.call(c, 0x16bae0, 0x15b53f);
            }
        }
        0x15b3ff => {
            c.eax = m.u32(PLAYERS)?;
            m.set_u32(sp(c, 28), c.esi)?;
            m.set_u32(sp(c, 24), c.esi)?;
            c.esi = sp(c, 16);
            m.set_u32(sp(c, 20), c.eax)?;
            return m.call(c, NEXT_PLAYER, 0x15b419);
        }
        0x15b419 | 0x15b504 | 0x15b4aa => {
            if pc == 0x15b4aa || test_al(c) {
                if pc == 0x15b4aa {
                    mirror_win(c, m)?
                } else {
                    c.ecx = m.u32(sp(c, 16))?;
                    c.edx = m.u8(at(c.ecx, 0xc0))? as i8 as u32;
                    if equal(c, c.edx, c.ebx) {
                        if record_win(c, m)? {
                            return m.call(c, 0xb58c0, 0x15b4aa);
                        }
                        mirror_win(c, m)?;
                    }
                }
                c.esi = sp(c, 16);
                return m.call(c, NEXT_PLAYER, 0x15b504);
            }
            c.edx = mode(m, c.ebp)?;
            c.ecx = engine(m, c.edx)?;
            c.eax = if test(c, c.ecx) { at(c.ebp, STATS) } else { 0 };
            c.ecx = c.ebx.wrapping_mul(9);
            c.edi = short(m, at(at(c.eax, c.ecx.wrapping_mul(2)), 0x1d2))?;
        }
        0x15b53f => {
            if test(c, c.eax) {
                for v in [0, 1, 7] {
                    push(c, m, v)?
                }
                return m.call(c, 0x162030, 0x15b54e);
            }
        }
        0x15b54e => {
            push(c, m, c.eax)?;
            c.ecx = 6;
            c.eax = c.ebx;
            return m.call(c, 0x1e9ce0, 0x15b55b);
        }
        0x15b55b => return m.call(c, 0x162030, 0x15b560),
        0x15b560 => {
            c.edx = imul(c, c.ebx & 0xffff, 28);
            c.edi = short(m, at(at(c.eax, c.edx), 18))?;
        }
        0x15b61c | 0x15b635 => return finish_round(c, m, pc == 0x15b635),
        _ => unreachable!(),
    }
    c.edx = m.u32(OPTIONS)?;
    c.eax = m.u32(at(c.edx, 0x188))?;
    test(c, c.eax);
    c.ecx = 4;
    let complete = match c.eax {
        0..=3 => {
            if c.eax != 0 {
                equal(c, c.eax, c.eax);
            }
            let limit = [0, 1, 3, 5][c.eax as usize];
            let played = word(m, at(c.ebp, 0x6e))?;
            cmp16(c, played, limit);
            played as i16 >= limit as i16
        }
        4..=6 => {
            if equal(c, c.ebx, NONE) {
                false
            } else {
                let wins = c.eax - 2;
                equal(c, c.edi, wins);
                c.edi as i32 >= wins as i32
            }
        }
        _ => {
            equal(c, c.eax, 6);
            false
        }
    };
    if complete {
        m.set_u8(sp(c, 36), 1)?
    }
    let rounds = word(m, at(c.ebp, 0x6e))?;
    cmp16(c, rounds, 31);
    if (rounds as i16) < 31 {
        byte(&mut c.eax, m.u8(at(c.esp, 36))?);
        if !test_al(c) {
            push(c, m, 0)?;
            return m.call(c, 0x15b980, 0x15b635);
        }
    }
    if !cmp8(c, m.u8(at(c.edx, 12))?, 4) {
        m.set_u32(at(c.ebp, 0xc04), 2)?
    }
    byte(&mut c.eax, m.u8(at(c.edx, 0x1128))?);
    if !test_al(c) && !cmp8(c, m.u8(at(c.edx, 12))?, 4) {
        return m.call(c, 0x1389c0, 0x15b61c);
    }
    finish_round(c, m, false)
}

fn finish_round(c: &mut CpuAbi, m: &mut Guest, advance: bool) -> Outcome {
    if advance {
        c.eax = m.u32(ENGINE)?;
        c.ecx = m.u32(c.eax)?;
        c.edi = pop(c, m)?;
        c.ecx |= 32;
        logic_flags(c, c.ecx);
        c.esi = pop(c, m)?;
        m.set_u32(c.eax, c.ecx)?;
    } else {
        c.eax = m.u32(c.ebp)?;
        c.edi = pop(c, m)?;
        c.eax |= 32;
        logic_flags(c, c.eax);
        c.esi = pop(c, m)?;
        m.set_u32(c.ebp, c.eax)?;
    }
    c.ebp = pop(c, m)?;
    release(c, 20);
    m.ret(c, 4)
}
/// Additive scoring applies the supplied delta directly. The minimum
/// and maximum variants only publish a new high-water mark.
pub(super) fn team_score(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x15b650 => {
            c.eax = m.u32(ENGINE)?;
            c.ecx = mode(m, c.eax)?;
            c.edx = engine(m, c.ecx)?;
            reserve(c, 16);
            for v in [c.ebx, c.ebp, c.esi] {
                push(c, m, v)?
            }
            c.ebx = 0;
            test(c, c.edx);
            push(c, m, c.edi)?;
            if c.edx != 0 {
                c.ebx = at(c.eax, STATS)
            }
            c.eax = m.u32(OPTIONS)?;
            c.esi = m.u32(sp(c, 36))?;
            c.ecx = m.u32(at(c.eax, 0x1e0))?;
            test(c, c.ecx);
            c.edx = c.esi.wrapping_mul(9);
            c.ebp = short(m, at(at(c.ebx, c.edx.wrapping_mul(2)), 0x1c4))?;
            c.edi = 0x80000000;
            if c.ecx != 0 {
                c.edx = m.u32(PLAYERS)?;
                c.eax = NONE;
                logic_flags(c, NONE);
                c.esi = sp(c, 16);
                player_iterator(m, c.esi, c.edx)?;
                return m.call(c, NEXT_PLAYER, 0x15b6c2);
            }
            c.ecx = m.u32(sp(c, 40))?;
            c.edi = at(c.ecx, c.ebp);
        }
        0x15b6c2 | 0x15b722 => {
            if test_al(c) {
                c.eax = m.u32(sp(c, 16))?;
                c.ecx = m.u8(at(c.eax, 0xc0))? as i8 as u32;
                if equal(c, c.ecx, m.u32(sp(c, 36))?) {
                    c.edx = imul(c, m.u32(sp(c, 24))? & 0xffff, 28);
                    let first = equal(c, c.edi, 0x80000000);
                    c.eax = short(m, at(at(c.edx, c.ebx), 4))?;
                    if first {
                        c.edi = c.eax
                    } else {
                        c.ecx = m.u32(OPTIONS)?;
                        c.ecx = m.u32(at(c.ecx, 0x1e0))?;
                        c.ecx = dec(c, c.ecx);
                        let minimum = c.ecx == 0;
                        if !minimum {
                            c.ecx = dec(c, c.ecx)
                        }
                        if c.ecx == 0 {
                            equal(c, c.edi, c.eax);
                            if minimum == (c.edi as i32 > c.eax as i32) {
                                c.edi = c.eax
                            }
                        }
                    }
                }
                c.esi = sp(c, 16);
                return m.call(c, NEXT_PLAYER, 0x15b722);
            }
            equal(c, c.edi, c.ebp);
            if c.edi as i32 <= c.ebp as i32 {
                return score_done(c, m);
            }
            c.esi = m.u32(sp(c, 36))?;
        }
        0x15b748 => {
            c.eax = m.u32(OPTIONS)?;
            c.eax = m.u32(at(c.eax, 0x180))?;
            let kind = c.eax;
            c.eax = dec(c, c.eax);
            if c.eax != 0 {
                c.eax = sub(c, c.eax, 2);
                if c.eax != 0 {
                    c.eax = sub(c, c.eax, 6)
                }
            }
            if c.eax == 0 {
                let delta = sub(c, c.edi, c.ebp);
                match kind {
                    1 => c.eax = delta,
                    3 => c.edx = delta,
                    _ => c.ecx = delta,
                }
                push(c, m, delta)?;
                c.ecx = match kind {
                    1 => 14,
                    3 => 23,
                    _ => 18,
                };
                c.eax = NONE;
                logic_flags(c, NONE);
                c.edx = c.esi;
                return m.call(c, 0x1967d0, 0x15b78c);
            }
            return check_limit(c, m);
        }
        0x15b78c => return check_limit(c, m),
        _ => return score_done(c, m),
    }
    if equal(c, c.edi, c.ebp) {
        return score_done(c, m);
    }
    c.edx = sub(c, c.edi, c.ebp);
    push(c, m, c.edx)?;
    push(c, m, c.esi)?;
    c.ecx = NONE;
    c.eax = 0;
    logic_flags(c, 0);
    c.edx = c.ebx;
    m.call(c, 0x1e9df0, 0x15b748)
}
fn check_limit(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    equal(c, c.edi, c.ebp);
    if c.edi as i32 > c.ebp as i32 {
        c.ecx = m.u32(OPTIONS)?;
        c.eax = m.u32(at(c.ecx, 0x18c))?;
        if test(c, c.eax) {
            equal(c, c.edi, c.eax);
            if c.edi as i32 >= c.eax as i32 {
                push(c, m, 0)?;
                c.ebx = c.esi;
                return m.call(c, 0x15b3a0, 0x15b7ad);
            }
        }
    }
    score_done(c, m)
}
fn score_done(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    restore_saved(c, m)?;
    release(c, 16);
    m.ret(c, 8)
}
