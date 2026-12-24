use super::*;

/// The map initializer fills the state, local-user records and player
/// handles with REP STOSD. Keep a partial fill visible on a guest fault.
fn fill(c: &mut CpuAbi, m: &mut Guest, count: u32) -> Result<(), GuestFault> {
    c.ecx = count;
    let stride = if c.eflags & 0x400 == 0 {
        4
    } else {
        0u32.wrapping_sub(4)
    };
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = c.edi.wrapping_add(stride);
        c.ecx -= 1;
    }
    Ok(())
}

fn clear_mapping(m: &mut Guest, at: u32) -> Result<(), GuestFault> {
    for offset in [0, 4, 8, 12] {
        m.set_u32(at.wrapping_add(offset), NONE)?;
    }
    set_word(m, at.wrapping_add(16), NONE)
}

pub(super) fn new_map(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x1574c0 => {
            push(c, m, c.ebx)?;
            c.ebx = m.u32(ENGINE)?;
            c.eax = 0;
            logic_flags(c, 0);
            for v in [c.ebp, c.esi, c.edi] {
                push(c, m, v)?;
            }
            c.edi = c.ebx;
            fill(c, m, 0x327)?;
            c.edi = 0x4e9af0;
            fill(c, m, 0x32)?;
            c.eax = m.u32(OPTIONS)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x180))?;
            m.set_u32(c.ebx.wrapping_add(0xc14), c.ecx)?;
            c.ebp = NONE;
            logic_flags(c, NONE);
            for offset in [0x24, 0x28] {
                m.set_u32(c.ebx.wrapping_add(offset), NONE)?;
            }
            c.eax = NONE;
            c.edi = c.ebx.wrapping_add(0x2c);
            fill(c, m, 16)?;
            c.eax = c.ebx.wrapping_add(0x10);
            c.edx = NONE;
            clear_mapping(m, c.eax)?;
            c.ecx = mode(m, c.ebx)?;
            c.eax = engine(m, c.ecx)?;
            if test(c, c.eax) {
                c.edi = c.ebx.wrapping_add(0x304);
                if test(c, c.edi) {
                    c.eax = 0;
                    logic_flags(c, 0);
                    fill(c, m, 0x95)?;
                }
            }

            // No multiplayer globals for this map disables the variant.
            c.edx = mode(m, c.ebx)?;
            c.eax = engine(m, c.edx)?;
            if test(c, c.eax) {
                c.eax = m.u32(GLOBALS)?;
                c.eax = m.u32(c.eax.wrapping_add(0x16c))?;
                let missing = equal(c, c.eax, c.ebp);
                if !missing {
                    c.ecx = m.u32(TAGS)?;
                    c.eax = (c.eax & 0xffff) << 4;
                    c.edx = m.u32(c.ecx.wrapping_add(c.eax).wrapping_add(8))?;
                    c.eax = m.u32(c.edx.wrapping_add(8))?;
                }
                if missing || c.eax == 0 {
                    m.set_u32(c.ebx.wrapping_add(0xc14), 0)?;
                }
            }
            c.eax = mode(m, c.ebx)?;
            c.ecx = engine(m, c.eax)?;
            if test(c, c.ecx) {
                return m.call(c, 0x23aea0, 0x157598);
            }
        }
        0x157598 => return m.call(c, 0x19cad0, 0x15759d),
        0x15759d => return m.call(c, 0x23f0a0, 0x1575a2),
        0x1575a2 => {
            c.esi = c.ebx.wrapping_add(0x7dc);
            return m.call(c, 0x15ace0, 0x1575ad);
        }
        0x1575ad => {
            c.ecx = mode(m, c.ebx)?;
            c.ecx = engine(m, c.ecx)?;
            c.edx = m.u32(c.ecx)?;
            return m.call(c, m.u32(c.edx.wrapping_add(4))?, 0x1575bf);
        }
        0x1575bf => {
            if !test_al(c) {
                c.eax = m.u32(ENGINE)?;
                m.set_u32(c.eax.wrapping_add(0xc14), c.ebp)?;
            }
            return m.call(c, 0x157970, 0x1575d3);
        }
        0x1575d3 => return m.call(c, 0x1579f0, 0x1575d8),
        0x1575d8 => c.ebx = m.u32(ENGINE)?,
        _ => unreachable!(),
    }
    c.ecx = mode(m, c.ebx)?;
    c.eax = engine(m, c.ecx)?;
    if test(c, c.eax) {
        c.eax = c.ebx.wrapping_add(0x304);
        if test(c, c.eax) {
            m.set_u8(c.eax, 1)?;
        }
    }
    // The initial search uses EDX for the cursor. Subsequent searches
    // use ECX and return the index in EDX.
    c.esi = m.u32(USERS)?;
    c.eax = c.ebp;
    c.ecx = 0;
    c.edx = c.esi.wrapping_add(12);
    while c.ecx < 4 {
        if m.u32(c.edx)? != c.ebp {
            c.eax = c.ecx;
            break;
        }
        c.ecx += 1;
        c.edx = c.edx.wrapping_add(4);
    }
    while !equal(c, c.eax, c.ebp) {
        if m.u32(c.esi.wrapping_add(c.eax * 4 + 12))? != c.ebp {
            c.edx = c.eax * 3;
            m.set_u32(USER_STATES + c.edx * 4, c.ebp)?;
        }
        c.edx = c.ebp;
        c.eax += 1;
        if c.eax < 4 {
            c.ecx = c.esi.wrapping_add(c.eax * 4 + 12);
            while c.eax < 4 {
                if m.u32(c.ecx)? != c.ebp {
                    c.edx = c.eax;
                    break;
                }
                c.eax += 1;
                c.ecx = c.ecx.wrapping_add(4);
            }
        }
        c.eax = c.edx;
    }
    restore_saved(c, m)?;
    m.ret(c, 0)
}

pub(super) fn dispose_map(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(ENGINE)?;
    if pc == 0x157bb0 {
        c.ecx = mode(m, c.eax)?;
        c.ecx = engine(m, c.ecx)?;
        if test(c, c.ecx) {
            c.edx = m.u32(c.ecx)?;
            return m.call(c, m.u32(c.edx.wrapping_add(8))?, 0x157bcb);
        }
    } else {
        m.set_u32(c.eax.wrapping_add(0xc14), NONE)?;
    }
    m.ret(c, 0)
}

/// Ask the active engine about each team separately. It may change or
/// disappear between calls. The saved ECX's high byte is a local flag.
pub(super) fn designators(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x157970 {
        push(c, m, c.ecx)?;
        c.eax = m.u32(ENGINE)?;
        c.ecx = mode(m, c.eax)?;
        c.eax = engine(m, c.ecx)?;
        if test(c, c.eax) {
            c.edx = m.u32(OPTIONS)?;
            let teams = m.u8(c.edx.wrapping_add(0x184))? & 1;
            byte(&mut c.eax, teams);
            logic_flags(c, teams.into());
            m.set_u8(c.esp.wrapping_add(3), teams)?;
        }
        if c.eax as u8 == 0 {
            c.ecx = pop(c, m)?;
            return m.ret(c, 0);
        }
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.edi = 0;
        c.esi = 0;
    } else {
        if test_al(c) {
            c.ecx = c.esi;
            c.edx = 1u32.wrapping_shl(c.ecx);
            c.edi |= c.edx;
        }
        c.esi = c.esi.wrapping_add(1);
    }
    while (c.esi as i32) < 8 {
        c.ecx = m.u32(ENGINE)?;
        c.edx = mode(m, c.ecx)?;
        c.ecx = engine(m, c.edx)?;
        if test(c, c.ecx) {
            c.eax = m.u32(c.ecx)?;
            push(c, m, c.esi)?;
            return m.call(c, m.u32(c.eax.wrapping_add(0x10))?, 0x1579be);
        }
        c.ecx = c.esi;
        c.edx = 1u32.wrapping_shl(c.ecx);
        c.edi |= c.edx;
        c.esi = c.esi.wrapping_add(1);
    }
    sub_flags(c, c.esi, 8, 32);
    c.eax = m.u32(ENGINE)?;
    set_word(m, c.eax.wrapping_add(4), c.edi)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn build_teams(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x157a35 {
        release(c, 4);
        return Ok(TransferAbi::jump(0x158140));
    }
    if pc == 0x1579f0 {
        push(c, m, c.ecx)?;
        c.ecx = m.u32(OPTIONS)?;
        let protocol = m.u8(c.ecx.wrapping_add(12))?;
        sub_flags(c, protocol.into(), 4, 8);
        if protocol != 4 {
            c.eax = m.u32(ENGINE)?;
            c.edx = mode(m, c.eax)?;
            push(c, m, c.esi)?;
            c.esi = engine(m, c.edx)?;
            let active = test(c, c.esi);
            c.esi = pop(c, m)?;
            if active {
                let teams = m.u8(c.ecx.wrapping_add(0x184))? & 1;
                byte(&mut c.ecx, teams);
                logic_flags(c, teams.into());
                m.set_u8(c.esp.wrapping_add(3), teams)?;
                if teams != 0 {
                    let mask = word(m, c.eax.wrapping_add(6))?;
                    sub_flags(c, mask, 0, 16);
                    return if mask == 0 {
                        m.call(c, 0x157790, 0x157a30)
                    } else {
                        m.call(c, 0x157670, 0x157a35)
                    };
                }
            }
        }
        c.ecx = pop(c, m)?;
        return m.ret(c, 0);
    }
    m.call(c, 0x157670, 0x157a35)
}

pub(super) fn available_teams(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    push(c, m, c.ecx)?;
    c.ecx = m.u32(ENGINE)?;
    c.edx = mode(m, c.ecx)?;
    push(c, m, c.esi)?;
    c.esi = engine(m, c.edx)?;
    c.eax = 0;
    let active = test(c, c.esi);
    c.esi = pop(c, m)?;
    if active {
        c.edx = m.u32(OPTIONS)?;
        let teams = m.u8(c.edx.wrapping_add(0x184))? & 1;
        byte(&mut c.edx, teams);
        logic_flags(c, teams.into());
        m.set_u8(c.esp.wrapping_add(3), teams)?;
        if teams != 0 {
            half(&mut c.eax, word(m, c.ecx.wrapping_add(10))?);
        }
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// Rotate through the eight requested teams starting at the engine's first
/// team. Assign the lowest available designator (there are nine) to each.
pub(super) fn team_mapping(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x157670 {
        c.eax = m.u32(ENGINE)?;
        c.ecx = mode(m, c.eax)?;
        c.ecx = engine(m, c.ecx)?;
        c.edx = m.u32(c.ecx)?;
        for v in [c.ebx, c.ebp, c.esi, c.edi] {
            push(c, m, v)?;
        }
        return m.call(c, m.u32(c.edx.wrapping_add(0x68))?, 0x15768b);
    }
    if pc == 0x15768b {
        c.ebp = 8;
        c.edi = if c.eax == NONE { 0 } else { c.eax };
        c.eax = m.u32(ENGINE)?;
        c.ecx = 0;
        logic_flags(c, 0);
        let used = c.eax.wrapping_add(8);
        let mapped = c.eax.wrapping_add(10);
        set_word(m, used, 0)?;
        set_word(m, mapped, 0)?;
        c.edx = NONE;
        logic_flags(c, NONE);
        c.ecx = c.eax.wrapping_add(16);
        clear_mapping(m, c.ecx)?;
        while c.ebp != 0 {
            if c.edi == 8 {
                c.edi = 0;
            }
            let team = 1u32.wrapping_shl(c.edi);
            c.edx = team;
            c.ecx = word(m, c.eax.wrapping_add(6))?;
            if test(c, c.ecx & team) {
                c.ebx = word(m, c.eax.wrapping_add(4))?;
                c.edx = 0;
                while c.edx < 9 {
                    c.esi = 1 << c.edx;
                    c.ecx = c.edx;
                    if test(c, c.ebx & c.esi) {
                        c.ecx = word(m, used)?;
                        if !test(c, c.esi & c.ecx) {
                            break;
                        }
                    }
                    c.edx += 1;
                }
                if !equal(c, c.edx, 9) {
                    c.ecx = c.edi;
                    let used_mask = word(m, used)? | c.esi;
                    set_word(m, used, used_mask)?;
                    c.esi = team;
                    let mapped_mask = word(m, mapped)? | team;
                    set_word(m, mapped, mapped_mask)?;
                    set_word(m, c.eax.wrapping_add(16 + c.edx * 2), c.edi)?;
                    logic_flags(c, mapped_mask as i16 as u32);
                }
            }
            c.edi = inc(c, c.edi);
            c.ebp = dec(c, c.ebp);
        }
        return m.call(c, 0x1523c0, 0x157728);
    }
    c.eax = m.u32(ENGINE)?;
    c.edx = mode(m, c.eax)?;
    c.ecx = engine(m, c.edx)?;
    if test(c, c.ecx) {
        c.eax = m.u32(c.eax.wrapping_add(0x24))?;
        if !equal(c, c.eax, NONE) {
            mark_mapping_changed(c, m)?;
        }
    }
    restore_saved(c, m)?;
    m.ret(c, 0)
}

/// The authoritative machine marks an existing replicated engine entity.
fn mark_mapping_changed(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.edx = m.u32(0x4cf77c)?;
    c.ecx = m.u32(c.edx.wrapping_add(8))?;
    if !equal(c, c.ecx, 4) && !equal(c, c.ecx, 5) {
        return Ok(());
    }
    if equal(c, c.ecx, 3) || equal(c, c.ecx, 5) {
        return Ok(());
    }
    c.ecx = m.u32(c.edx.wrapping_add(4))?;
    c.edx = m.u32(c.ecx.wrapping_add(0x20a4))?;
    c.ecx = c.ecx.wrapping_add(0x2098);
    c.eax &= 0x3ff;
    logic_flags(c, c.eax);
    if test(c, (m.u8(c.edx.wrapping_add(c.eax * 8 + 0x44))? & 4).into()) {
        c.eax = c.ecx.wrapping_add(c.eax * 32 + 0x14);
        let at = c.eax.wrapping_add(12);
        let flags = m.u32(at)? | 1;
        m.set_u32(at, flags)?;
        logic_flags(c, flags);
    }
    Ok(())
}

pub(super) fn client_state(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x15cba0 {
        c.eax = dec(c, c.eax);
        if c.eax != 0 {
            sub_flags(c, c.eax, 2, 32);
            c.eax = c.eax.wrapping_sub(2);
            if c.eax == 0 {
                return Ok(TransferAbi::jump(0x159e20));
            }
            return m.ret(c, 0);
        }
        c.eax = m.u32(CLOCK)?;
        c.ecx = m.u32(c.eax.wrapping_add(8))?;
        push(c, m, c.esi)?;
        c.esi = m.u32(ENGINE)?;
        m.set_u32(c.esi.wrapping_add(0x70), c.ecx)?;
        return m.call(c, 0x157a80, 0x15cbc4);
    }
    c.edx = mode(m, c.esi)?;
    c.ecx = engine(m, c.edx)?;
    let active = test(c, c.ecx);
    c.esi = pop(c, m)?;
    if active {
        c.eax = m.u32(OPTIONS)?;
        if equal(c, m.u32(c.eax.wrapping_add(0x180))?, 4) {
            c.edx = m.u32(c.ecx)?;
            return Ok(TransferAbi::jump(m.u32(c.edx.wrapping_add(12))?));
        }
    }
    m.ret(c, 0)
}

pub(super) fn running(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(ENGINE)?;
    c.ecx = mode(m, c.eax)?;
    c.eax = engine(m, c.ecx)?;
    let active = test(c, c.eax);
    byte(&mut c.eax, active.into());
    m.ret(c, 0)
}

pub(super) fn enemies(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(ENGINE)?;
    c.edx = mode(m, c.ecx)?;
    c.ecx = engine(m, c.edx)?;
    byte(&mut c.eax, 0);
    if test(c, c.ecx) {
        c.eax = m.u32(c.ecx)?;
        return Ok(TransferAbi::jump(m.u32(c.eax.wrapping_add(0x6c))?));
    }
    m.ret(c, 8)
}

pub(super) fn statborg(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.ecx = m.u32(ENGINE)?;
    c.edx = mode(m, c.ecx)?;
    push(c, m, c.esi)?;
    c.esi = engine(m, c.edx)?;
    c.eax = 0;
    let active = test(c, c.esi);
    c.esi = pop(c, m)?;
    if active {
        c.eax = c.ecx.wrapping_add(0x304);
    }
    m.ret(c, 0)
}
