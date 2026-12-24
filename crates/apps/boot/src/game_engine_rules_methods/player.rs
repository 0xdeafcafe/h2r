use super::*;

fn count_team(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = m.u8(at(c.esi, 0xc0))? as i8 as u32;
    let address = sp(c, at(c.eax, 28));
    let count = m.u8(address)?;
    c.eax = address;
    let next = count.wrapping_add(1);
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    logic_flags(c, next as i8 as u32);
    c.eflags |= carry | u32::from(count == 0x7f) << 11 | u32::from(count & 15 == 15) << 4;
    c.eflags_defined = (c.eflags_defined & !1) | defined | 0x10;
    byte(&mut c.ecx, next);
    m.set_u8(address, next)
}

fn next_player(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Outcome {
    c.esi = sp(c, 40);
    m.call(c, NEXT_PLAYER, resume)
}

/// The first pass finds the smallest participating team (at least two
/// slots). The second pass orders waiting teammates by time and slot.
pub(super) fn force_even(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x15d920 => {
            reserve(c, 40);
            c.ecx = m.u32(OPTIONS)?;
            c.edx = m.u32(at(c.ecx, 0x184))?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(PLAYERS)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = m.u32(at(c.ebp, 0x44))?;
            c.edi = mask_slot(c, c.edi);
            m.set_u32(sp(c, 28), c.edi)?;
            c.edi = imul(c, c.edi, PLAYER_SIZE);
            c.edi = add(c, c.edi, c.eax);
            c.edx >>= 14;
            byte(&mut c.eax, 0);
            if test(c, c.edx & 1) {
                c.edx = m.u32(ENGINE)?;
                c.edx = mode(m, c.edx)?;
                push(c, m, c.esi)?;
                c.esi = engine(m, c.edx)?;
                if test(c, c.esi) {
                    let teams = m.u8(at(c.ecx, 0x184))? & 1;
                    byte(&mut c.ecx, teams);
                    logic_flags(c, teams.into());
                    m.set_u8(sp(c, 15), teams)?;
                    if teams != 0 {
                        c.ecx = m.u32(at(c.edi, 44))?;
                        push(c, m, c.ebx)?;
                        c.ebx = NONE;
                        if equal(c, c.ecx, c.ebx) {
                            c.edx = 0;
                            logic_flags(c, 0);
                            m.set_u32(sp(c, 28), 0)?;
                            c.esi = sp(c, 40);
                            m.set_u8(sp(c, 19), 1)?;
                            m.set_u32(sp(c, 32), 0)?;
                            player_iterator(m, c.esi, c.ebp)?;
                            return m.call(c, NEXT_PLAYER, 0x15d9be);
                        }
                        c.ebx = pop(c, m)?;
                    }
                }
                c.esi = pop(c, m)?;
            }
            return balance_done(c, m);
        }
        0x15d9be | 0x15da12 => {
            if test_al(c) {
                c.esi = m.u32(sp(c, 40))?;
                if !cmp8(c, m.u8(at(c.esi, 0xc0))?, 255) {
                    if equal(c, m.u32(at(c.esi, 44))?, c.ebx) {
                        c.ebx = m.u32(sp(c, 48))?;
                        c.ecx = c.ebx;
                        return m.call(c, 0x15db30, 0x15d9df);
                    }
                    count_team(c, m)?;
                }
                return next_player(c, m, 0x15da12);
            }
            m.set_u32(sp(c, 20), 16)?;
            c.esi = 0;
            logic_flags(c, 0);
            c.ecx = 0;
            return m.call(c, 0x161e10, 0x15da27);
        }
        0x15d9df | 0x15d9ea => {
            let skip = test_al(c);
            if pc == 0x15d9df && !skip {
                c.eax = c.ebx;
                return m.call(c, 0x15d770, 0x15d9ea);
            }
            c.ebx = NONE;
            logic_flags(c, NONE);
            if !skip {
                count_team(c, m)?
            }
            return next_player(c, m, 0x15da12);
        }
        0x15da27 => {
            if test_al(c) {
                c.eax = m.u8(sp(c, at(c.esi, 28)))? as i8 as u32;
                let least = m.u32(sp(c, 20))?;
                equal(c, least, c.eax);
                if least as i32 > c.eax as i32 {
                    m.set_u32(sp(c, 20), c.eax)?
                }
            }
            c.esi = inc(c, c.esi);
            equal(c, c.esi, 8);
            if (c.esi as i32) < 8 {
                c.ecx = c.esi;
                return m.call(c, 0x161e10, 0x15da27);
            }
            c.ecx = m.u32(sp(c, 20))?;
            c.eax = 2;
            equal(c, c.ecx, 2);
            if c.ecx as i32 <= 2 {
                m.set_u32(sp(c, 20), 2)?
            }
            c.eax = m.u8(at(c.edi, 0xc0))? as i8 as u32;
            c.ecx = m.u8(sp(c, at(c.eax, 28)))? as i8 as u32;
            let limit = m.u32(sp(c, 20))?;
            equal(c, limit, c.ecx);
            if (limit as i32) < c.ecx as i32 {
                c.eax = 0;
                logic_flags(c, 0);
                c.esi = sp(c, 40);
                m.set_u32(sp(c, 24), 0)?;
                m.set_u32(sp(c, 28), 0)?;
                player_iterator(m, c.esi, c.ebp)?;
                return m.call(c, NEXT_PLAYER, 0x15da86);
            }
        }
        0x15da86 | 0x15daf5 => {
            if test_al(c) {
                c.esi = m.u32(sp(c, 40))?;
                byte(&mut c.edx, m.u8(at(c.edi, 0xc0))?);
                if cmp8(c, c.edx as u8, m.u8(at(c.esi, 0xc0))?) && !equal(c, c.esi, c.edi) {
                    c.ebp = m.u32(at(c.esi, 44))?;
                    let waiting = equal(c, c.ebp, NONE);
                    c.ebx = m.u32(sp(c, 48))?;
                    if waiting {
                        c.ecx = c.ebx;
                        return m.call(c, 0x15db30, 0x15dab9);
                    }
                    increment_local(c, m, 24)?;
                }
                return next_player(c, m, 0x15daf5);
            }
            c.eax = m.u32(sp(c, 20))?;
            c.eax = sub(c, c.eax, m.u32(sp(c, 24))?);
            test(c, c.eax);
            let full = if c.eax as i32 <= 0 {
                true
            } else {
                let waiting = m.u32(sp(c, 28))?;
                equal(c, waiting, c.eax);
                waiting as i32 >= c.eax as i32
            };
            if full {
                byte(&mut c.eax, m.u8(at(c.esp, 19))?);
                c.ebx = pop(c, m)?;
                c.esi = pop(c, m)?;
                return balance_done(c, m);
            }
        }
        _ => {
            if !test_al(c) {
                if !equal(c, c.ebp, NONE) {
                    increment_local(c, m, 24)?
                } else {
                    c.esi = m.u32(at(c.esi, 0x1b4))?;
                    c.eax = m.u32(at(c.edi, 0x1b4))?;
                    let earlier = if equal(c, c.esi, c.eax) {
                        c.eax = m.u32(sp(c, 36))?;
                        c.ebx = mask_slot(c, c.ebx);
                        equal(c, c.eax, c.ebx);
                        c.eax as i32 >= c.ebx as i32
                    } else {
                        (c.esi as i32) < c.eax as i32
                    };
                    if earlier {
                        increment_local(c, m, 28)?
                    }
                }
            }
            return next_player(c, m, 0x15daf5);
        }
    }
    c.ebx = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    byte(&mut c.eax, 0);
    logic_flags(c, 0);
    c.ebp = pop(c, m)?;
    release(c, 40);
    m.ret(c, 0)
}

fn increment_local(c: &mut CpuAbi, m: &mut Guest, off: u32) -> Result<(), GuestFault> {
    let address = sp(c, off);
    let previous = m.u32(address)?;
    m.set_u32(address, previous.wrapping_add(1))?;
    inc_flags(c, previous);
    Ok(())
}

fn balance_done(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    release(c, 40);
    m.ret(c, 0)
}

fn state_done(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.edi = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

fn offset_state(c: &mut CpuAbi, m: &mut Guest, base: u32) -> Outcome {
    c.edi = pop(c, m)?;
    c.ebx = add(c, c.ebx, base);
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

fn player_state(c: &mut CpuAbi, m: &mut Guest, value: u32) -> Outcome {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = value;
    state_done(c, m)
}

/// A rule-specific state can take precedence over the shared round,
/// respawn, score and countdown indicators.
pub(super) fn state(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x15ee30 => {
            push(c, m, c.ecx)?;
            c.eax = m.u32(ENGINE)?;
            c.ecx = mode(m, c.eax)?;
            c.ecx = engine(m, c.ecx)?;
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(sp(c, 16))?;
            c.eax = sp(c, 10);
            push(c, m, c.eax)?;
            m.set_u8(sp(c, 14), 0)?;
            c.edx = m.u32(c.ecx)?;
            push(c, m, c.edi)?;
            m.call(c, m.u32(at(c.edx, 0x94))?, 0x15ee5c)
        }
        0x15ee5c => {
            c.ebx = c.eax;
            byte(&mut c.eax, m.u8(at(c.esp, 10))?);
            if !test_al(c) && !equal(c, c.ebx, NONE) {
                return state_done(c, m);
            }
            c.ecx = m.u32(OPTIONS)?;
            byte(&mut c.eax, m.u8(at(c.ecx, 0x1128))?);
            if test_al(c) {
                c.edx = sp(c, 11);
                push(c, m, c.edx)?;
                c.eax = sp(c, 20);
                push(c, m, c.eax)?;
                push(c, m, c.edi)?;
                return m.call(c, 0x159460, 0x15ee8f);
            }
            c.ecx = m.u32(PLAYERS)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = imul(c, c.edi & 0xffff, PLAYER_SIZE);
            c.eax = m.u32(at(at(c.esi, c.edx), 44))?;
            c.esi = add(c, c.esi, c.edx);
            let dead = equal(c, c.eax, NONE);
            c.edx = m.u32(ENGINE)?;
            c.ebp = short(m, at(c.edx, 0xe0))?;
            if !dead {
                return alive(c, m);
            }
            if cmp8(c, m.u8(at(c.esi, 0xc0))?, 255) {
                return player_state(c, m, 1);
            }
            c.ecx = c.edi;
            m.call(c, 0x15db30, 0x15ef0a)
        }
        0x15ee8f => {
            byte(&mut c.eax, m.u8(at(c.esp, 16))?);
            if test_al(c) {
                byte(&mut c.ecx, m.u8(at(c.esp, 11))?);
                c.ebx = test(c, c.ecx as i8 as u32) as u32;
                return offset_state(c, m, 8);
            } else {
                c.ebx = 10
            }
            state_done(c, m)
        }
        0x15ef0a => {
            if test_al(c) {
                return player_state(c, m, 4);
            }
            if test(c, m.u8(at(c.esi, 3))? as u32 & 64) {
                return player_state(c, m, 3);
            }
            c.eax = m.u32(at(c.esi, 0x164))?;
            test(c, c.eax);
            player_state(c, m, if (c.eax as i32) < 0 { c.ebx } else { 2 })
        }
        _ => {
            byte(&mut c.eax, m.u8(at(c.esp, 24))?);
            let place = if test_al(c) {
                byte(&mut c.eax, m.u8(at(c.esp, 19))?);
                if test_al(c) { 6 } else { 5 }
            } else {
                7
            };
            let flag = c.ebx as u8;
            let offset = if flag != 0 { 20 } else { 0 };
            sub_flags(c, 0, flag.into(), 8);
            byte(&mut c.ebx, flag.wrapping_neg());
            if place == 7 {
                c.ebx = add(c, offset, place);
                player_state(c, m, c.ebx)
            } else {
                c.esi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                c.edi = pop(c, m)?;
                c.ebx = add(c, offset, place);
                c.eax = c.ebx;
                c.ebx = pop(c, m)?;
                c.ecx = pop(c, m)?;
                m.ret(c, 4)
            }
        }
    }
}

fn alive(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(CLOCK)?;
    c.eax = short(m, at(c.ecx, 2))?;
    c.edi = c.eax.wrapping_mul(3);
    c.eax = m.u8(at(c.esi, 0x1a8))? as i8 as u32;
    equal(c, c.eax, c.edi);
    if (c.eax as i32) < c.edi as i32 {
        c.eax = m.u32(OPTIONS)?;
        if !equal(c, m.u32(at(c.eax, 0x1b8))?, 0) {
            c.eax = short(m, at(c.esi, 0x1ac))?;
            if equal(c, c.eax, 1) {
                return player_state(c, m, 24);
            }
            c.ebx = equal(c, c.eax, 2) as u32;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            return offset_state(c, m, 22);
        }
    }
    c.eax = m.u32(at(c.ecx, 8))?;
    c.eax = sub(c, c.eax, m.u32(at(c.edx, 0x70))?);
    c.ecx = if (c.eax as i32) < 0 { 0 } else { NONE };
    c.eax &= c.ecx;
    equal(c, c.eax, c.edi);
    if (c.eax as i32) < c.edi as i32 {
        return player_state(c, m, 18);
    }
    if !equal(c, c.ebp, NONE) && test(c, c.ebp) {
        equal(c, c.ebp, 5);
        if (c.ebp as i32) < 5 {
            return player_state(c, m, 17);
        }
    }
    if !equal(c, c.ebx, NONE) {
        return player_state(c, m, c.ebx);
    }
    c.edx = m.u32(OPTIONS)?;
    c.edi = m.u32(at(c.edx, 0x18c))?;
    c.edx = m.u32(sp(c, 24))?;
    c.eax = sp(c, 19);
    push(c, m, c.eax)?;
    c.ecx = sp(c, 28);
    push(c, m, c.ecx)?;
    test(c, c.edi);
    push(c, m, c.edx)?;
    byte(&mut c.ebx, u8::from(c.edi == 0));
    m.call(c, 0x159460, 0x15f010)
}
