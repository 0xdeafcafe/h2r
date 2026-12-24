use super::*;

/// The placement queries encode twice the place, including the tie bit.
fn place(c: &mut CpuAbi) {
    c.edx = (c.eax as i32 >> 31) as u32;
    let biased = c.eax.wrapping_sub(c.edx);
    c.eax = (biased as i32 >> 1) as u32;
    logic_flags(c, c.eax);
    c.eflags |= biased & 1;
}

fn variant(c: &mut CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    c.eax = m.u32(OPTIONS)?;
    let special = m.u8(at(c.eax, 0x1128))?;
    byte(&mut c.eax, special);
    Ok(test_al(c) as u32)
}

fn solo_rank(c: &mut CpuAbi, m: &mut Guest, resume: u32) -> Outcome {
    c.ecx = variant(c, m)?;
    push(c, m, NONE)?;
    push(c, m, c.ebp)?;
    c.eax = c.ecx;
    m.call(c, 0x23f260, resume)
}

/// Walk the sixteen absolute slots. Team play snapshots each player's
/// own score too, then records the team once using the mask at esp+24.
fn scan(c: &mut CpuAbi, m: &mut Guest, teams: bool, mut advance: bool) -> Outcome {
    loop {
        if advance {
            c.edi = inc(c, c.edi);
            equal(c, c.edi, 16);
            if teams {
                m.set_u32(sp(c, 20), c.edi)?
            }
            if c.edi as i32 >= 16 {
                restore_saved(c, m)?;
                release(c, 16);
                return m.ret(c, 0);
            }
            c.ebx = m.u32(ENGINE)?;
        }
        advance = true;
        let missing = equal(c, c.edi, NONE);
        if !missing {
            test(c, c.edi);
        }
        if (c.edi as i32) < 0 {
            // A corrupted saved slot can be billions of iterations below
            // zero. Yield at the guest loop edge with the next slot saved.
            c.edi = inc(c, c.edi);
            equal(c, c.edi, 16);
            if teams {
                m.set_u32(sp(c, 20), c.edi)?;
            }
            return Ok(TransferAbi::resume(if teams { 0x15c740 } else { 0x15c8f5 }));
        }
        c.eax = m.u32(PLAYERS)?;
        let capacity = m.u32(at(c.eax, 0x38))?;
        equal(c, c.edi, capacity);
        if c.edi as i32 >= capacity as i32 {
            continue;
        }
        let stride = m.u32(at(c.eax, 0x24))?;
        if teams {
            c.ebp = stride
        } else {
            c.esi = stride
        }
        c.edx = m.u32(at(c.eax, 0x44))?;
        let offset = imul(c, stride, c.edi);
        if teams {
            c.ebp = offset
        } else {
            c.esi = offset
        }
        let salt = word(m, at(offset, c.edx))?;
        half(&mut c.eax, salt);
        let player = add(c, offset, c.edx);
        if teams {
            c.ebp = player
        } else {
            c.esi = player
        }
        if !test(c, salt as i16 as u32) || cmp8(c, m.u8(at(player, 0xc0))?, 255) {
            continue;
        }
        let id = (salt << 16) | c.edi;
        if teams {
            c.edx = mode(m, c.ebx)?;
            c.esi = engine(m, c.edx)?;
            c.eax = id;
            c.ecx = if test(c, c.esi) { at(c.ebx, 0x304) } else { 0 };
            c.edx = imul(c, c.eax & 0xffff, 28);
            half(&mut c.esi, word(m, at(at(c.edx, c.ecx), 6))?);
            c.ecx = m.u32(OPTIONS)?;
            let flag = m.u8(at(c.ecx, 0x1128))?;
            byte(&mut c.ecx, flag);
            c.edx = test(c, flag as i8 as u32) as u32;
            push(c, m, NONE)?;
            push(c, m, c.eax)?;
            c.eax = c.edx;
            return m.call(c, 0x23f260, 0x15c7d9);
        }
        c.ecx = mode(m, c.ebx)?;
        c.edx = engine(m, c.ecx)?;
        c.ebp = id;
        c.eax = if test(c, c.edx) { at(c.ebx, 0x304) } else { 0 };
        c.edx = imul(c, c.ebp & 0xffff, 28);
        half(&mut c.ebx, word(m, at(at(c.edx, c.eax), 6))?);
        return solo_rank(c, m, 0x15c991);
    }
}

fn team_rank(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    byte(&mut c.ecx, m.u8(at(c.ebp, 0xc0))?);
    if cmp8(c, c.ecx as u8, 255) {
        return scan(c, m, true, true);
    }
    c.eax = word(m, sp(c, 24))?;
    c.edx = bit(c, c.ecx);
    if test(c, c.eax & c.edx) {
        return scan(c, m, true, true);
    }
    c.ecx = m.u32(ENGINE)?;
    c.edx = mode(m, c.ecx)?;
    c.esi = engine(m, c.edx)?;
    c.eax = if test(c, c.esi) { at(c.ecx, 0x304) } else { 0 };
    c.ecx = m.u8(at(c.ebp, 0xc0))? as i8 as u32;
    c.edx = c.ecx.wrapping_mul(9);
    half(
        &mut c.esi,
        word(m, at(at(c.eax, c.edx.wrapping_mul(2)), 0x1c6))?,
    );
    c.edx = variant(c, m)?;
    c.edi = c.ecx;
    c.eax = c.edx;
    m.call(c, 0x23f360, 0x15c8aa)
}

pub(super) fn update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x15c6f0 => {
            reserve(c, 16);
            push(c, m, c.ebx)?;
            c.ebx = m.u32(ENGINE)?;
            c.eax = mode(m, c.ebx)?;
            c.ecx = engine(m, c.eax)?;
            for v in [c.ebp, c.esi, c.edi] {
                push(c, m, v)?
            }
            c.edi = 0;
            if !equal(c, c.ecx, 0) {
                c.ecx = m.u32(OPTIONS)?;
                let teams = m.u8(at(c.ecx, 0x184))? & 1;
                byte(&mut c.edx, teams);
                logic_flags(c, teams.into());
                m.set_u8(sp(c, 19), teams)?;
                if teams != 0 {
                    return m.call(c, 0x158eb0, 0x15c732);
                }
            }
            m.call(c, 0x158f50, 0x15c8ef)
        }
        0x15c740 | 0x15c8f5 => {
            c.ebx = m.u32(ENGINE)?;
            scan(c, m, pc == 0x15c740, false)
        }
        0x15c732 | 0x15c8ef => {
            m.set_u8(sp(c, 19), c.eax as u8)?;
            if pc == 0x15c732 {
                m.set_u32(sp(c, 24), c.edi)?;
                m.set_u32(sp(c, 20), c.edi)?;
            }
            scan(c, m, pc == 0x15c732, false)
        }
        0x15c7d9 | 0x15c991 => {
            place(c);
            let teams = pc == 0x15c7d9;
            if teams {
                push(c, m, c.eax)?;
                c.eax = c.esi as i16 as u32;
                push(c, m, c.eax)?;
            } else {
                c.edx = c.ebx as i16 as u32;
                push(c, m, c.eax)?;
                push(c, m, c.edx)?;
            }
            c.eax = c.edi;
            m.call(c, 0x196ab0, if teams { 0x15c7ea } else { 0x15c9a2 })
        }
        0x15c7ea => {
            if !test(c, m.u8(at(c.ebp, 2))? as u32 & 2) {
                c.eax = m.u8(at(c.ebp, 0xc0))? as i8 as u32;
                let absent = equal(c, c.eax, NONE);
                m.set_u32(sp(c, 28), c.eax)?;
                if !absent {
                    c.ebx = 1;
                    c.esi = 3;
                    c.ecx = c.edi;
                    return m.call(c, 0x1968b0, 0x15c811);
                }
            }
            team_rank(c, m)
        }
        0x15c811 => {
            byte(&mut c.eax, m.u8(at(c.esp, 19))?);
            if test_al(c) {
                return team_rank(c, m);
            }
            c.edi = m.u32(sp(c, 28))?;
            m.call(c, 0x158e90, 0x15c822)
        }
        0x15c822 | 0x15c83b => {
            if pc == 0x15c822 && !test(c, c.eax) {
                c.eax = m.u8(at(c.ebp, 0xc0))? as i8 as u32;
                c.ecx = m.u32(sp(c, 20))?;
                c.esi = 4;
                return m.call(c, 0x1968b0, 0x15c83b);
            }
            c.edi = m.u32(sp(c, 20))?;
            team_rank(c, m)
        }
        0x15c8aa => {
            place(c);
            push(c, m, c.eax)?;
            c.eax = m.u8(at(c.ebp, 0xc0))? as i8 as u32;
            c.ecx = c.esi as i16 as u32;
            m.call(c, 0x196b00, 0x15c8bf)
        }
        0x15c8bf => {
            byte(&mut c.ecx, m.u8(at(c.ebp, 0xc0))?);
            c.edi = m.u32(sp(c, 20))?;
            c.eax = bit(c, c.ecx);
            let seen = m.u32(sp(c, 24))? | c.eax;
            m.set_u32(sp(c, 24), seen)?;
            logic_flags(c, seen);
            scan(c, m, true, true)
        }
        0x15c9a2 => {
            if test(c, m.u8(at(c.esi, 2))? as u32 & 2) {
                return scan(c, m, false, true);
            }
            c.ebx = 1;
            c.esi = 3;
            c.eax = NONE;
            c.ecx = c.edi;
            m.call(c, 0x1968b0, 0x15c9be)
        }
        0x15c9be => {
            byte(&mut c.eax, m.u8(at(c.esp, 19))?);
            if test_al(c) {
                return scan(c, m, false, true);
            }
            solo_rank(c, m, 0x15c9e2)
        }
        0x15c9e2 => {
            place(c);
            if test(c, c.eax) {
                return scan(c, m, false, true);
            }
            c.esi = 4;
            c.eax = NONE;
            logic_flags(c, NONE);
            c.ecx = c.edi;
            m.call(c, 0x1968b0, 0x15c9fa)
        }
        _ => scan(c, m, false, true),
    }
}
