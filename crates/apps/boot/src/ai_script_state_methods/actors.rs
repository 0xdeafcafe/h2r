//! Operations on the actors selected by an AI reference.

use super::*;

fn begin(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Exit {
    push(c, m, c.esi)?;
    next(c, m, 4, ACTOR_NEW, resume)
}

fn next(c: &mut CpuAbi, m: &mut Guest, offset: u32, target: u32, resume: u32) -> Exit {
    c.esi = at(c.esp, offset);
    m.call(c, target, resume)
}

fn done(c: &mut CpuAbi, m: &Guest) -> Exit {
    c.esi = pop(c, m)?;
    release(c, m, 0x30, 0)
}

pub(super) fn kill(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x273670 => {
            reserve(c, 0x30);
            if missing(c, c.ecx) {
                return release(c, m, 0x30, 0);
            }
            begin(c, m, 0x273682)
        }
        0x273682 => m.call(c, ACTOR_NEXT, 0x273687),
        0x2736a5 => next(c, m, 8, ACTOR_NEXT, 0x2736ae),
        _ => {
            if !test(c, c.eax) {
                if pc == 0x2736ae {
                    c.edi = pop(c, m)?;
                }
                return done(c, m);
            }
            if pc == 0x273687 {
                push(c, m, c.edi)?;
            }
            c.edi = m.u32(at(c.esp, 0x10))?;
            let current = m.u32(SCRIPT_ACTOR)?;
            sub_flags(c, c.edi, current, 32);
            low(&mut c.eax, u8::from(c.edi == current));
            push(c, m, c.eax)?;
            low(&mut c.eax, c.ebx as u8);
            m.call(c, 0x1e2a00, 0x2736a5)
        }
    }
}

pub(super) fn berserk(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x275b20 => {
            reserve(c, 0x30);
            if missing(c, c.ecx) {
                return release(c, m, 0x30, 0);
            }
            begin(c, m, 0x275b32)
        }
        0x275b32 => m.call(c, ACTOR_NEXT, 0x275b37),
        0x275b4b => next(c, m, 4, ACTOR_NEXT, 0x275b54),
        _ => {
            if !test(c, c.eax) {
                return done(c, m);
            }
            c.eax = m.u32(at(c.esp, 12))?;
            low(&mut c.edx, c.ebx as u8);
            m.call(c, 0x1e4650, 0x275b4b)
        }
    }
}

pub(super) fn disposable(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x2738a0 => {
            reserve(c, 0x30);
            if missing(c, c.ecx) {
                return release(c, m, 0x30, 0);
            }
            return begin(c, m, 0x2738b2);
        }
        0x2738b2 => return m.call(c, ACTOR_NEXT, 0x2738b7),
        _ => {}
    }
    if !test(c, c.eax) {
        if pc == 0x2738ed {
            c.edi = pop(c, m)?;
        }
        return done(c, m);
    }
    if pc == 0x2738b7 {
        push(c, m, c.edi)?;
        c.edi = m.u32(DISPOSABLES)?;
    }
    test_byte(c, c.ebx);
    m.set_u8(at(c.eax, 12), c.ebx as u8)?;
    if c.ebx as u8 != 0 {
        c.eax = m.u32(at(c.eax, 0x7c))?;
        if !missing(c, c.eax) {
            c.ecx = records(m, c.edi)?;
            c.eax = (c.eax & 0xffff) * 0x50;
            logic_flags(c, c.eax);
            c.eflags_defined &= !0x800;
            m.set_u8(at(at(c.eax, c.ecx), 0x3c), 1)?;
        }
    }
    next(c, m, 8, ACTOR_NEXT, 0x2738ed)
}

pub(super) fn active_camo(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x273eb0 => {
            reserve(c, 0x30);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.esp, 0x3c))?;
            next(c, m, 8, ACTOR_NEW, 0x273ec2)
        }
        0x273ec2 => m.call(c, ACTOR_NEXT, 0x273ec7),
        0x273eda => next(c, m, 8, ACTOR_NEXT, 0x273ee3),
        _ => {
            if !test(c, c.eax) {
                c.edi = pop(c, m)?;
                c.esi = pop(c, m)?;
                return release(c, m, 0x30, 4);
            }
            c.eax = m.u32(at(c.esp, 0x10))?;
            push(c, m, c.edi)?;
            m.call(c, 0x1e32e0, 0x273eda)
        }
    }
}

pub(super) fn suppress(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x273ef0 => {
            reserve(c, 0x30);
            begin(c, m, 0x273efd)
        }
        0x273efd => m.call(c, ACTOR_NEXT, 0x273f02),
        _ => {
            if !test(c, c.eax) {
                return done(c, m);
            }
            c.esi = at(c.esp, 4);
            m.set_u8(at(c.eax, 0x223), c.ebx as u8)?;
            m.call(c, ACTOR_NEXT, 0x273f1f)
        }
    }
}

/// A swarm actor has no unit. Follow the swarm's object chain instead.
pub(super) fn cannot_die(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x273200 {
        reserve(c, 0x30);
        return begin(c, m, 0x27320d);
    }
    if pc == 0x27320d {
        return m.call(c, ACTOR_NEXT, 0x273212);
    }
    if pc != 0x273280 {
        if !test(c, c.eax) {
            if pc == 0x273252 {
                c.edi = pop(c, m)?;
                c.ebp = pop(c, m)?;
            }
            return done(c, m);
        }
        if pc == 0x273212 {
            push(c, m, c.ebp)?;
            c.ebp = m.u32(SWARMS)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(OBJECTS)?;
        }
        c.ecx = m.u32(at(c.eax, 0x18))?;
        if !missing(c, c.ecx) {
            c.ecx &= 0xffff;
            logic_flags(c, c.ecx);
            c.eax = triple(c.ecx);
            c.ecx = records(m, c.edi)?;
            protect(c, m, c.ecx, c.eax)?;
            return next(c, m, 12, ACTOR_NEXT, 0x273252);
        }
        c.eax = m.u32(at(c.eax, 0x1c))?;
        if missing(c, c.eax) {
            return next(c, m, 12, ACTOR_NEXT, 0x273252);
        }
        c.edx = records(m, c.ebp)?;
        c.eax = imul(c, c.eax & 0xffff, 0x34);
        c.esi = m.u32(at(at(c.eax, c.edx), 0x18))?;
    }
    for _ in 0..256 {
        if missing(c, c.esi) {
            return next(c, m, 12, ACTOR_NEXT, 0x273252);
        }
        c.edx = records(m, c.edi)?;
        logic_flags(c, c.esi & 0xffff);
        c.eax = triple(c.esi);
        c.ecx = object(m, c.edx, c.eax)?;
        c.eax = c.esi;
        c.esi = m.u32(at(c.ecx, 0x134))?;
        if !test(c, c.esi) {
            c.esi = m.u16(at(c.ecx, 0x13a))? as i16 as u32;
            c.esi = add(c, c.esi, c.ecx);
            if c.esi != 0 {
                c.esi = m.u32(at(c.esi, 12))?;
            } else {
                c.esi = NONE;
            }
        } else {
            c.esi = NONE;
        }
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        c.ecx = triple(c.eax);
        protect(c, m, c.edx, c.ecx)?;
    }
    Ok(TransferAbi::resume(0x273280))
}

fn protect(c: &mut CpuAbi, m: &mut Guest, base: u32, index: u32) -> Result<(), GuestFault> {
    c.eax = object(m, base, index)?;
    c.eax = add(c, c.eax, 0x10a);
    let enabled = test_byte(c, c.ebx);
    toggle(c, m, at(c.eax, 1), 0x40, enabled)
}

pub(super) fn force_unit(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if !missing(c, c.eax) {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = records(m, c.ecx)?;
        c.eax = triple(c.eax);
        c.eax = object(m, c.edx, c.eax)?;
        c.eax = m.u32(at(c.eax, 0x12c))?;
        if !missing(c, c.eax) {
            c.ecx = m.u32(ACTORS)?;
            c.edx = records(m, c.ecx)?;
            c.eax = actor(c, c.eax);
            low(&mut c.ecx, m.u8(at(at(c.eax, c.edx), 10))?);
            c.eax = add(c, c.eax, c.edx);
            if test_byte(c, c.ecx) {
                low(&mut c.edx, m.u8(at(c.esp, 4))?);
                m.set_u8(at(c.eax, 11), c.edx as u8)?;
            }
        }
    }
    m.ret(c, 4)
}

pub(super) fn braindead(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x274e70 => {
            reserve(c, 0x34);
            if missing(c, c.ecx) {
                return release(c, m, 0x34, 4);
            }
            push(c, m, c.esi)?;
            return next(c, m, 8, ACTOR_NEW, 0x274e86);
        }
        0x274e86 => return m.call(c, ACTOR_NEXT, 0x274e8b),
        0x274eea | 0x274ef8 => {
            if pc == 0x274ef8 {
                c.edi = m.u32(ACTORS)?;
            }
            m.set_u8(at(c.esi, 8), 1)?;
        }
        _ => {
            if !test(c, c.eax) {
                if pc == 0x274f20 {
                    c.edi = pop(c, m)?;
                }
                c.esi = pop(c, m)?;
                return release(c, m, 0x34, 4);
            }
            if pc == 0x274e8b {
                push(c, m, c.edi)?;
                c.edi = m.u32(ACTORS)?;
            }
            c.eax = m.u32(at(c.esp, 0x14))?;
            c.esi = records(m, c.edi)?;
            low(&mut c.edx, m.u8(at(c.esp, 0x40))?);
            m.set_u32(at(c.esp, 8), c.eax)?;
            c.eax &= 0xffff;
            c.ecx = actor(c, c.eax);
            c.ecx = add(c, c.ecx, c.esi);
            if test_byte(c, c.edx) {
                c.eax = actor(c, c.eax);
                m.set_u16(at(c.ecx, 0x84), 0)?;
                c.eax = add(c, c.eax, records(m, c.edi)?);
                c.esi = c.eax;
                low(&mut c.eax, m.u8(at(c.esi, 7))?);
                if test_byte(c, c.eax) {
                    c.eax = m.u32(at(c.esi, 0x1c))?;
                    if !missing(c, c.eax) {
                        return m.call(c, 0x290040, 0x274eea);
                    }
                }
                c.edi = m.u32(at(c.esi, 0x18))?;
                return m.call(c, 0x1e31b0, 0x274ef8);
            }
            let state = m.u16(at(c.ecx, 0x84))?;
            sub_flags(c, state.into(), 0, 16);
            if state == 0 {
                m.set_u16(at(c.ecx, 0x84), 3)?;
            }
        }
    }
    next(c, m, 12, ACTOR_NEXT, 0x274f20)
}

pub(super) fn wall_lean(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x276380 {
        reserve(c, 0x20);
        push(c, m, c.ebx)?;
        low(&mut c.ebx, 0);
        logic_flags(c, 0);
        return m.call(c, ACTOR_OF, 0x27638b);
    }
    if pc == 0x2763dc {
        c.edi = pop(c, m)?;
    } else if missing(c, c.eax) {
        low(&mut c.eax, c.ebx as u8);
    } else {
        c.ecx = m.u32(ACTORS)?;
        c.edx = records(m, c.ecx)?;
        c.ecx = 0;
        logic_flags(c, 0);
        for offset in [4, 8, 12] {
            m.set_u32(at(c.esp, offset), 0)?;
        }
        c.eax = actor(c, c.eax);
        c.eax = m.u32(at(at(c.eax, c.edx), 0x18))?;
        for offset in [16, 20, 24] {
            m.set_u32(at(c.esp, offset), 0)?;
        }
        push(c, m, c.edi)?;
        m.set_u32(at(c.esp, 0x20), 0)?;
        c.edi = at(c.esp, 8);
        m.set_u32(at(c.esp, 0x24), 0)?;
        m.set_u32(at(c.esp, 8), 0x24)?;
        return m.call(c, ACTION, 0x2763dc);
    }
    c.ebx = pop(c, m)?;
    release(c, m, 0x20, 0)
}

pub(super) fn exit_vehicle(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x274da0 => {
            reserve(c, 0x54);
            push(c, m, c.esi)?;
            return next(c, m, 0x28, ACTOR_NEW, 0x274dad);
        }
        0x274dad => return m.call(c, ACTOR_NEXT, 0x274db2),
        0x274e54 => return next(c, m, 0x30, ACTOR_NEXT, 0x274e5d),
        0x274e0e => {
            if !test_byte(c, c.eax) {
                return next(c, m, 0x30, ACTOR_NEXT, 0x274e5d);
            }
        }
        _ => {
            c.esi = c.eax;
            if !test(c, c.esi) {
                if pc == 0x274e5d {
                    c.edi = pop(c, m)?;
                    c.ebp = pop(c, m)?;
                }
                c.esi = pop(c, m)?;
                return release(c, m, 0x54, 0);
            }
            if pc == 0x274db2 {
                push(c, m, c.ebp)?;
                c.ebp = NONE;
                missing(c, c.ebx);
                push(c, m, c.edi)?;
                m.set_u8(at(c.esp, 15), u8::from(c.ebx == NONE))?;
            }
            low(&mut c.eax, m.u8(at(c.esp, 15))?);
            if !test_byte(c, c.eax) {
                if missing(c, m.u32(at(c.esi, 0x26c))?) {
                    return next(c, m, 0x30, ACTOR_NEXT, 0x274e5d);
                }
                c.eax = m.u32(at(c.esi, 0x18))?;
                c.ecx = m.u32(OBJECTS)?;
                c.edx = records(m, c.ecx)?;
                c.eax = triple(c.eax);
                c.eax = object(m, c.edx, c.eax)?;
                c.edx = m.u32(at(c.eax, 0x14))?;
                if !missing(c, c.edx) {
                    let value = m.u16(at(c.eax, 0x1fc))?;
                    word(&mut c.eax, value);
                    sub_flags(c, c.eax, c.ebp, 16);
                    if c.eax as u16 != 0xffff {
                        c.eax = c.eax as i16 as u32;
                        push(c, m, c.eax)?;
                        c.ecx = c.ebx;
                        return m.call(c, 0x211830, 0x274e0e);
                    }
                }
                return next(c, m, 0x30, ACTOR_NEXT, 0x274e5d);
            }
        }
    }
    if !missing(c, m.u32(at(c.esi, 0x26c))?) {
        c.eax = m.u32(at(c.esi, 0x18))?;
        if !missing(c, c.eax) {
            c.ecx = 0;
            logic_flags(c, 0);
            for i in 0..7 {
                m.set_u32(at(c.esp, 0x10 + 4 * i), 0)?;
            }
            c.edi = at(c.esp, 0x10);
            m.set_u32(at(c.esp, 0x2c), 0)?;
            m.set_u32(c.edi, 0x1d)?;
            return m.call(c, ACTION, 0x274e54);
        }
    }
    next(c, m, 0x30, ACTOR_NEXT, 0x274e5d)
}
