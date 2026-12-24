//! Weapon and motion inputs. The boost check also writes the decision
//! back into its argument when a vehicle takes control.
use super::*;

pub(super) fn get_secondary_weapon(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    actor(c, m)?;
    c.edx = m.u32(c.eax.wrapping_add(0x18))?;
    c.ecx = NONE;
    cmp(c, c.edx, NONE);
    if c.edx == NONE {
        c.eax = NONE;
    } else {
        c.eax = c.edx & 0xffff;
        logic_flags(c, c.eax);
        c.edx = c.eax * 3;
        c.eax = m.u32(OBJECTS)?;
        c.ecx = m.u32(c.eax.wrapping_add(0x44))?;
        c.ecx = m.u32(c.ecx.wrapping_add(c.edx * 4).wrapping_add(8))?;
        let i = m.u8(c.ecx.wrapping_add(0x213))? as i8 as i16;
        low_word(&mut c.edx, i as u16);
        c.eax = NONE;
        cmp16(c, i as u16, 0xffff);
        if i != -1 {
            c.edx = i as u32;
            c.eax = m.u32(
                c.ecx
                    .wrapping_add(c.edx.wrapping_mul(4))
                    .wrapping_add(0x218),
            )?;
        }
    }
    m.ret(c, 0)
}

pub(super) fn handle_projectile_attach(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e2930 {
        c.edx = m.u32(OBJECTS)?;
        c.edx = m.u32(c.edx.wrapping_add(0x44))?;
        c.eax = c.ecx & 0xffff;
        logic_flags(c, c.eax);
        c.eax = body(m, c.edx, c.eax)?;
        c.edx = m.u32(c.eax)?;
        c.eax = m.u32(0x4e3b44)?;
        c.edx = (c.edx & 0xffff) << 4;
        logic_flags(c, c.edx);
        c.eflags_defined &= !0x800;
        c.edx = m.u32(c.edx.wrapping_add(c.eax).wrapping_add(8))?;
        load(c, 0, m.u32(c.edx.wrapping_add(0xd0))?);
        if above(c, 0x1e2963, 0, m.u32(0x45dbd8)?)? {
            c.eax = arg(c, m, 4)?;
            for v in [NONE, NONE, NONE, 4, c.ecx, c.eax] {
                push(c, m, v)?;
            }
            return m.call(c, 0x25d020, 0x1e297f);
        }
    }
    m.ret(c, 4)
}

pub(super) fn estimate_position(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e3b00 {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(c.ecx.wrapping_add(0x44))?;
        c.eax = c.esi & 0xffff;
        logic_flags(c, c.eax);
        c.eax = body(m, c.edx, c.eax)?;
        low(&mut c.ecx, m.u8(c.eax.wrapping_add(0xaa))?);
        c.edx = 1u32.wrapping_shl(c.ecx);
        logic_flags(c, c.edx & 3);
        if c.edx & 3 != 0 {
            c.eax = arg(c, m, 16)?;
            c.ecx = arg(c, m, 12)?;
            c.edx = arg(c, m, 8)?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            c.eax = arg(c, m, 12)?;
            for v in [c.ecx, c.edx, c.eax, c.esi] {
                push(c, m, v)?;
            }
            return m.call(c, 0xcb500, 0x1e3b44);
        }
        c.eax = add(c, c.eax, 0x30);
        c.ecx = m.u32(c.eax)?;
        m.set_u32(c.edi, c.ecx)?;
        c.edx = m.u32(c.eax.wrapping_add(4))?;
        m.set_u32(c.edi.wrapping_add(4), c.edx)?;
        c.eax = m.u32(c.eax.wrapping_add(8))?;
        m.set_u32(c.edi.wrapping_add(8), c.eax)?;
    }
    m.ret(c, 16)
}

pub(super) fn lower_weapon(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(ACTORS)?;
    c.eax = offset(c, c.eax);
    c.eax = add(c, c.eax, m.u32(c.edx.wrapping_add(0x44))?);
    let lower = c.ecx as u8;
    m.set_u8(c.eax.wrapping_add(0x6d0), lower)?;
    test_byte(c, lower);
    c.ecx = m.u32(c.eax.wrapping_add(0x810))?;
    if lower != 0 {
        c.ecx |= 1 << 27;
    } else {
        c.ecx &= !(1 << 27);
    }
    logic_flags(c, c.ecx);
    m.set_u32(c.eax.wrapping_add(0x810), c.ecx)?;
    m.ret(c, 0)
}

pub(super) fn jump(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    pool(c, m)?;
    c.eax = offset(c, c.eax);
    c.ecx = m.u32(c.eax.wrapping_add(c.edx).wrapping_add(0x810))?;
    c.eax = c.eax.wrapping_add(c.edx);
    c.ecx |= 2;
    logic_flags(c, c.ecx);
    m.set_u32(c.eax.wrapping_add(0x810), c.ecx)?;
    m.ret(c, 0)
}

pub(super) fn boost(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    pool(c, m)?;
    let arg = c.esp.wrapping_add(4);
    low(&mut c.ecx, m.u8(arg)?);
    c.eax = offset(c, c.eax);
    c.eax = add(c, c.eax, c.edx);
    let enable = c.ecx as u8 != 0;
    test_byte(c, c.ecx as u8);
    if enable {
        low(&mut c.ecx, m.u8(c.eax.wrapping_add(0x229))?);
        test_byte(c, c.ecx as u8);
        if c.ecx as u8 == 0 {
            c.ecx = m.u32(c.eax.wrapping_add(0x26c))?;
            cmp(c, c.ecx, NONE);
            if c.ecx != NONE {
                c.ecx &= 0xffff;
                logic_flags(c, c.ecx);
                c.edx = c.ecx * 3;
                c.ecx = m.u32(OBJECTS)?;
                c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
                c.edx = m.u32(c.ecx.wrapping_add(c.edx * 4).wrapping_add(8))?;
                push(c, m, c.ebx)?;
                low(&mut c.ebx, m.u8(c.edx.wrapping_add(0x34c))?);
                low(&mut c.ecx, 0);
                let blocked = c.ebx as u8 != 0;
                low(&mut c.edx, u8::from(!blocked));
                // SBB DL,DL followed by INC DL: the carry from CMP survives.
                c.eflags = (c.eflags & !0x8d5) | if blocked { 0x55 } else { 0 };
                c.eflags_defined |= 0x8d5;
                c.ebx = pop(c, m)?;
                m.set_u8(arg, c.edx as u8)?;
                if blocked {
                    return m.ret(c, 4);
                }
            }
        }
    }
    let at = c.eax.wrapping_add(0x810);
    let bits = m.u32(at)?;
    let next = if enable { bits | 0x800 } else { bits & !0x800 };
    logic_flags(c, next);
    m.set_u32(at, next)?;
    m.ret(c, 4)
}

pub(super) fn throw_grenade(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x1e4310 {
        reserve(c, 32);
        actor(c, m)?;
        c.edx = 0;
        logic_flags(c, 0);
        let action = c.esp;
        for i in 0..4 {
            m.set_u32(action.wrapping_add(i * 4), 0)?;
        }
        push(c, m, c.ebx)?;
        m.set_u32(action.wrapping_add(16), 0)?;
        push(c, m, c.esi)?;
        m.set_u32(action.wrapping_add(20), 0)?;
        c.esi = c.eax;
        c.eax = m.u32(c.esi.wrapping_add(0x18))?;
        push(c, m, c.edi)?;
        m.set_u32(action.wrapping_add(24), 0)?;
        c.edi = action;
        low(&mut c.ebx, 0);
        m.set_u32(action.wrapping_add(28), 0)?;
        m.set_u32(action, 0x16)?;
        return m.call(c, 0xe6900, 0x1e4365);
    }
    test_byte(c, c.eax as u8);
    if c.eax as u8 != 0 {
        c.eax = m.u32(TIME)?;
        c.ecx = m.u32(c.eax.wrapping_add(8))?;
        c.edi = pop(c, m)?;
        m.set_u32(c.esi.wrapping_add(0x7c8), c.ecx)?;
        c.esi = pop(c, m)?;
        low(&mut c.eax, 1);
    } else {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        low(&mut c.eax, c.ebx as u8);
    }
    c.ebx = pop(c, m)?;
    release(c, 32);
    m.ret(c, 0)
}
