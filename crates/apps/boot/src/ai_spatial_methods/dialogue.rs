//! Team awareness and vocalization decisions for clump props.
use super::clump::{clump_offset, prop_offset};
use super::*;

pub(super) fn team(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26b900 => {
            c.esp = sub(c, c.esp, 32);
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.ebx = c.ecx;
            c.ecx = c.esi;
            return m.call(c, 0x26b8a0, 0x26b910);
        }
        0x26b910 => {
            let immediate = c.eax as u8;
            low8(&mut c.ebx, immediate);
            test8(c, immediate);
            put8(m, c.esp, 11, immediate)?;
            if immediate != 0 {
                return result(c, m, immediate);
            }
            c.eax = get(m, c.esp, 0x2c)?;
            c.ecx = m.u32(CLUMPS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = add(c, clump_offset(c.eax), c.edx);
            c.eax = sx(get16(m, c.eax, 0x12)?);
            push(c, m, c.ebp)?;
            push(c, m, c.edi)?;
            return m.call(c, 0x20f040, 0x26b943);
        }
        0x26b943 => {
            c.edx = m.u32(PROPS)?;
            c.edi = get(m, c.edx, 0x44)?;
            put(m, c.esp, 0x14, c.eax)?;
            c.eax = m.u32(AI)?;
            let enabled = get8(m, c.eax, 1)?;
            low8(&mut c.ecx, enabled);
            c.esi = at(prop_offset(c.esi), c.edi);
            put(m, c.esp, 0x18, c.esi)?;
            if enabled != 0 {
                c.ebp = m.u32(CLUMPS)?;
                put(m, c.esp, 0x28, NONE)?
            } else {
                c.ebp = get(m, c.esp, 0x20)?
            }
        }
        0x26b9af => {
            if c.eax == NONE {
                c.edx = get(m, c.ebp, 0x20)?;
                put(m, c.esp, 0x28, c.edx)?;
                c.esi = NONE
            } else {
                c.ecx = get(m, c.ebp, 0x24)?.wrapping_mul(c.eax);
                c.edx = get(m, c.ebp, 0x44)?;
                c.ecx = at(c.ecx, c.edx);
                c.esi = u32::from(get16(m, c.ecx, 0)?) << 16 | c.eax;
                put(m, c.esp, 0x28, c.eax)?;
                c.edi = c.ecx
            }
            if c.edi == 0 {
                return end_scan(c, m);
            }
            let owner = get(m, c.esp, 0x34)?;
            cmp(c, owner, c.esi);
            if owner != c.esi {
                low16(&mut c.eax, get16(m, c.edi, 0x12)?);
                return m.call(c, 0x20f040, 0x26b9e1);
            }
        }
        0x26b9e1 => {
            let team = get16(m, c.esp, 0x14)?;
            cmp16(c, team, c.eax as u16);
            if team == c.eax as u16 {
                c.eax = get(m, c.esp, 0x18)?;
                c.edi = get(m, c.eax, 8)?;
                c.ecx = c.esi;
                return m.call(c, 0x26b230, 0x26b9f6);
            }
        }
        0x26b9f6 => {
            if c.eax != NONE {
                c.ebx = logic(c, NONE);
                c.ecx = c.eax;
                return m.call(c, 0x26b8a0, 0x26ba05);
            }
        }
        _ => {
            if c.eax as u8 != 0 {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
                return result(c, m, 1);
            }
            low8(&mut c.ebx, get8(m, c.esp, 0x13)?)
        }
    }
    c.ecx = m.u32(AI)?;
    let enabled = get8(m, c.ecx, 1)?;
    low8(&mut c.eax, enabled);
    c.edi = 0;
    test8(c, enabled);
    if enabled == 0 {
        return end_scan(c, m);
    }
    c.edx = get(m, c.esp, 0x28)?;
    engine::sim_native::inc_flags(c, c.edx);
    c.edx = at(c.edx, 1);
    c.ecx = c.ebp;
    m.call(c, 0x16bc00, 0x26b9af)
}

fn end_scan(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    result(c, m, c.ebx as u8)
}
fn result(c: &mut CpuAbi, m: &Guest, value: u8) -> Step {
    c.esi = pop(c, m)?;
    c.eax = value.into();
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 32);
    m.ret(c, 4)
}

pub(super) fn found(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x26ba40 {
        cmp(c, c.ecx, NONE);
        low8(&mut c.eax, 1);
        if c.ecx != NONE {
            c.eax = get(m, c.esp, 8)?;
            push(c, m, c.ecx)?;
            c.ecx = get(m, c.esp, 8)?;
            return m.call(c, 0x26b900, 0x26ba55);
        }
    } else {
        let immediate = c.eax != 0;
        c.eax = c.eax.wrapping_neg();
        low8(&mut c.eax, u8::from(!immediate));
        // NEG followed by SBB AL,AL and INC AL. The carry from
        // subtracting one from zero survives the byte increment.
        c.eflags = (c.eflags & !0x8d5) | if immediate { 0x55 } else { 0 };
        c.eflags_defined |= 0x8d5;
    }
    m.ret(c, 8)
}

pub(super) fn search(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26ba60 => {
            c.edx = m.u32(PROPS)?;
            c.esp = sub(c, c.esp, 16);
            push(c, m, c.esi)?;
            c.esi = get(m, c.edx, 0x44)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.ecx = at(prop_offset(c.edi), c.esi);
            let silent = get8(m, c.ecx, 0x34)?;
            low8(&mut c.edx, silent);
            low8(&mut c.eax, 0);
            if silent != 0 {
                return leave(c, m);
            }
            c.ecx = get(m, c.ecx, 8)?;
            c.edx = get(m, m.u32(OBJECTS)?, 0x44)?;
            c.ecx = get(m, at(c.edx, (c.ecx & 0xffff) * 12), 8)?;
            let flags = get8(m, c.ecx, 0x10a)? >> 2;
            low8(&mut c.edx, flags);
            if flags & 1 != 0 {
                return leave(c, m);
            }
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 0x24)?;
            c.esi = NONE;
            if c.ebx == NONE {
                c.ebx = pop(c, m)?;
                return leave(c, m);
            }
            c.ecx = m.u32(CLUMPS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = clump_offset(c.ebx);
            let team = get16(m, at(c.eax, c.edx), 0x12)?;
            low16(&mut c.eax, team);
            cmp16(c, team, 0xffff);
            if team == 0xffff {
                return ask_team(c, m);
            }
            c.ecx = get(m, m.u32(0x4e6948)?, 8)?;
            match c.ecx {
                1 => {
                    test16(c, team);
                    if (team as i16) < 0 {
                        return ask_team(c, m);
                    }
                    cmp16(c, team, 16);
                    if team >= 16 {
                        return ask_team(c, m);
                    }
                    c.edx = u32::from(team) << 4;
                    c.eax = add(c, m.u32(0x4f55ec)?, 0xc4);
                    engine::sim_native::inc_flags(c, c.edx);
                    c.edx += 1;
                    return call(c, m, &[c.eax], 0x0bfe60, 0x26bb29);
                }
                2 => {
                    cmp(c, c.ecx, 2);
                    return call(c, m, &[1, c.eax], 0x15e020, 0x26bb3e);
                }
                _ => low8(&mut c.eax, u8::from(team != 1)),
            }
        }
        0x26bb29 => {
            let deny = c.eax as u8 == 0;
            low8(&mut c.eax, u8::from(deny))
        }
        0x26bb3e => {}
        0x26bb79 | 0x26bbaa => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.ebx = get(m, c.esp, 0x18)?;
                return m.call(c, 0x1c8180, 0x26bb89);
            }
            if pc == 0x26bbaa {
                let allowed = get8(m, c.esp, 0x24)?;
                low8(&mut c.eax, allowed);
                test8(c, allowed);
                if allowed == 0 {
                    return scanned(c, m);
                }
                c.ebx = get(m, c.esp, 0x28)?;
            }
            c.ecx = at(c.esp, 16);
            push(c, m, c.ecx)?;
            c.eax = c.ebx;
            return m.call(c, 0x26bda0, 0x26bbca);
        }
        0x26bb89 => {
            logic(c, c.eax);
            if c.eax != 0 {
                c.esi = get(m, c.eax, 12)?;
                c.eax = sx(get16(m, c.edi, 2)?);
                c.edx = c.ebp.wrapping_sub(c.esi);
                cmp(c, c.edx, c.eax);
                if (c.edx as i32) < c.eax as i32 {
                    put8(m, c.esp, 0x24, 0)?
                }
            }
            c.esi = at(c.esp, 16);
            return m.call(c, 0x06b380, 0x26bbaa);
        }
        0x26bbca => {
            c.edx = m.u32(REFS)?;
            c.esi = m.u32(ACTORS)?;
            c.ecx = get(m, c.esp, 20)?;
            while c.ecx != NONE {
                c.ebx = get(m, c.esi, 0x44)?;
                c.eax = at(actor_offset(c.ecx), c.ebx);
                c.ecx = get(m, c.eax, 0x80)?;
                c.eax = get(m, c.eax, 0x338)?;
                if c.eax != NONE {
                    c.ebx = get(m, c.edx, 0x44)?;
                    c.eax = at((c.eax & 0xffff) * 0x3c, c.ebx);
                    let state = get16(m, c.eax, 0x24)?;
                    low16(&mut c.eax, state);
                    if matches!(state, 1 | 2) {
                        low8(&mut c.eax, 0);
                        return scanned(c, m);
                    }
                }
            }
            low8(&mut c.eax, get8(m, c.esp, 0x24)?);
            return scanned(c, m);
        }
        _ => {
            let silent = c.eax != 0;
            c.eax = c.eax.wrapping_neg();
            low8(&mut c.eax, u8::from(!silent));
            c.ebx = pop(c, m)?;
            return leave(c, m);
        }
    }
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        return ask_team(c, m);
    }
    c.ecx = m.u32(0x4e8c24)?;
    c.edi = m.u32(TIME)?;
    put(m, c.esp, 24, c.esi)?;
    put(m, c.esp, 20, c.esi)?;
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.edi, 8)?;
    c.esi = at(c.esp, 16);
    put8(m, c.esp, 0x24, 1)?;
    put(m, c.esp, 20, c.ecx)?;
    m.call(c, 0x06b380, 0x26bb79)
}

fn scanned(c: &mut CpuAbi, m: &Guest) -> Step {
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)
}
fn ask_team(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 32)?;
    push(c, m, c.ebx)?;
    c.eax = c.edi;
    m.call(c, 0x26b900, 0x26bc3e)
}
fn leave(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, 16);
    m.ret(c, 8)
}
