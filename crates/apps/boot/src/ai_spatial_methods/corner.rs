//! Resolve scripted or BSP corners and score the resulting cover direction.
use super::*;

pub(super) fn evaluate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x25e430 => {
            c.eax = get(m, c.esp, 8)?;
            let active = get8(m, c.eax, 0x55)?;
            low8(&mut c.ecx, active);
            c.esp = sub(c, c.esp, 0x54);
            if active == 0 {
                return done(c, m);
            }
            let count = get16(m, c.esp, 0x60)?;
            low16(&mut c.eax, count);
            if count as i16 <= 0 {
                return done(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x6c)?;
            c.ecx = count.into();
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.ebp = add(c, c.ebp, 0x44);
            put(m, c.esp, 0x74, c.ecx)?;
        }
        0x25e4f6 => {
            if c.eax as u8 != 0 && get8(m, c.esp, 0x40)? != 0 {
                c.eax = get(m, c.esp, 0x54)?;
                if c.eax != 0xffff {
                    c.ecx = get(m, c.edi, 12)?;
                    c.edx = c.eax << 4;
                    let edge = get8(m, at(c.ecx, c.edx), 5)? & 8;
                    test8(c, edge);
                    if edge != 0 {
                        c.ecx = m.u32(c.ebp.wrapping_sub(0x44))?;
                        for offset in [0x70, 0x14, 0x30, 0x40] {
                            c.edx = at(c.esp, offset);
                            push(c, m, c.edx)?
                        }
                        return call(c, m, &[c.ecx, c.edi], 0x29d7b0, 0x25e54a);
                    }
                }
            }
        }
        0x25e6eb => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.edx = m.u32(c.ebp.wrapping_sub(0x44))?;
                low16(&mut c.eax, get16(m, c.edx, 12)?);
                c.edi = at(c.esp, 16);
                c.ebx = c.edi;
                return m.call(c, 0x210770, 0x25e701);
            }
        }
        0x25e54a | 0x25e701 => {
            if c.eax as u8 != 0 {
                let side = if pc == 0x25e701 {
                    let side = get8(m, c.ebp, 24)?;
                    put8(m, c.esp, 0x70, side)?;
                    side
                } else {
                    get8(m, c.esp, 0x70)?
                };
                low8(&mut c.eax, side);
                if side != 0 && score(c, m, side)? {
                    c.eax = m.u32(c.ebp.wrapping_sub(0x44))?;
                    let area = get16(m, c.eax, 12)?;
                    low16(&mut c.eax, area);
                    c.edx = at(c.esp, 28);
                    c.edi = c.ebp.wrapping_sub(0x38);
                    return call(c, m, &[c.edx], 0x2104b0, 0x25e757);
                }
            }
        }
        _ => {}
    }
    let mut advance = pc != 0x25e430;
    loop {
        if advance {
            c.eax = get(m, c.esp, 0x74)?;
            c.ebp = add(c, c.ebp, CANDIDATE_STRIDE);
            c.eax = dec(c, c.eax);
            put(m, c.esp, 0x74, c.eax)?;
            if c.eax == 0 {
                clump::restore(c, m)?;
                return done(c, m);
            }
        }
        advance = true;
        if get8(m, c.ebp, 8)? == 0 {
            continue;
        }
        c.edx = m.u32(c.ebp.wrapping_sub(0x44))?;
        if get8(m, c.edx, 14)? & 16 == 0 {
            continue;
        }
        if m.u8(c.ebp.wrapping_sub(0x3d))? & 0x80 != 0 {
            c.eax = get(m, get(m, c.esp, 0x6c)?, 0x64)?;
            if c.eax == 0 {
                continue;
            }
            c.ecx = sx(get16(m, c.ebp.wrapping_sub(0x40), 0)?).wrapping_mul(0x70);
            load_ss(c, 0, get(m, c.ebp, 4)?);
            load_ss(c, 1, m.u32(c.ebp.wrapping_sub(4))?);
            c.eax = add(c, c.eax, c.ecx);
            c.ecx = at(c.eax, 0x54);
            c.esi = m.u32(c.ecx)?;
            put(m, c.esp, 16, c.esi)?;
            c.esi = get(m, c.ecx, 4)?;
            c.ecx = get(m, c.ecx, 8)?;
            sse(c, 0x25e6ab, MulSs, 1, get(m, c.esp, 16)?)?;
            put(m, c.esp, 24, c.ecx)?;
            sse(c, 0x25e6b5, MulSs, 0, c.ecx)?;
            sse(c, 0x25e6bb, AddSs, 0, lane(c, 1))?;
            put(m, c.esp, 20, c.esi)?;
            load_ss(c, 1, c.esi);
            sse(c, 0x25e6c9, MulSs, 1, m.u32(c.ebp)?)?;
            sse(c, 0x25e6ce, AddSs, 0, lane(c, 1))?;
            if greater(c, 0x25e6d2, 0, m.u32(0x45e22c)?)? {
                c.ecx = at(c.eax, 0x60);
                low16(&mut c.eax, get16(m, c.edx, 12)?);
                c.ebx = at(c.esp, 40);
                return m.call(c, 0x210690, 0x25e6eb);
            }
            put16(m, c.ebp, 24, 0)?;
            continue;
        }
        c.eax = m.u32(0x4e0348)?;
        c.ecx = get(m, c.eax, 0xc4)?;
        if c.ecx as i32 <= 0 {
            continue;
        }
        c.edi = logic(c, get(m, c.eax, 0xc8)?);
        if c.edi == 0 {
            continue;
        }
        load_ss(c, 0, m.u32(0x45dbcc)?);
        load_ss(c, 1, m.u32(c.ebp.wrapping_sub(4))?);
        c.eax = get(m, c.edx, 20)?;
        push(c, m, 0)?;
        push(c, m, 0x3eb33333)?;
        sse(c, 0x25e4bc, MulSs, 1, lane(c, 0))?;
        put(m, c.esp, 0x3c, lane(c, 1))?;
        load_ss(c, 1, m.u32(c.ebp)?);
        c.ecx = at(c.esp, 0x3c);
        push(c, m, c.ecx)?;
        sse(c, 0x25e4d0, MulSs, 1, lane(c, 0))?;
        push(c, m, NONE)?;
        put(m, c.esp, 0x48, lane(c, 1))?;
        load_ss(c, 1, get(m, c.ebp, 4)?);
        push(c, m, c.edx)?;
        sse(c, 0x25e4e2, MulSs, 1, lane(c, 0))?;
        push(c, m, c.edi)?;
        c.esi = at(c.esp, 0x58);
        put(m, c.esp, 0x54, lane(c, 1))?;
        return m.call(c, 0x26c590, 0x25e4f6);
    }
}
fn done(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esp = add(c, c.esp, 0x54);
    m.ret(c, 16)
}
fn score(c: &mut CpuAbi, m: &mut Guest, side: u8) -> Result<bool, GuestFault> {
    let scripted = m.u8(c.ebp.wrapping_sub(0x3d))? & 0x80;
    test8(c, scripted);
    load_ss(c, 0, get(m, c.ebp, 16)?);
    sse(c, 0x25e567, AddSs, 0, m.u32(0x45dc10)?)?;
    low16(&mut c.ecx, side as i8 as u16);
    put16(m, c.ebp, 24, c.ecx as u16)?;
    for (src, dst) in [(40, 28), (16, 40)] {
        c.edx = at(c.ebp, dst);
        for off in [0, 4, 8] {
            c.ecx = get(m, c.esp, src + off)?;
            put(m, c.edx, off, c.ecx)?
        }
    }
    put(m, c.ebp, 16, lane(c, 0))?;
    if scripted != 0 {
        return Ok(false);
    }
    c.ecx = get(m, c.esp, 0x6c)?;
    let active = get8(m, c.ecx, 0x618)?;
    low8(&mut c.edx, active);
    if active == 0 {
        return Ok(false);
    }
    let kind = get16(m, c.ecx, 0)?;
    low16(&mut c.ecx, kind);
    if !matches!(kind, 0 | 3) || !matches!(side, 1 | 2) {
        return Ok(false);
    }
    cmp8(c, side, side);
    load_ss(c, 5, m.u32(0x4407b8)?);
    load_ss(c, 1, get(m, c.esp, 16)?);
    load_ss(c, 4, get(m, c.esp, 20)?);
    c.xmm[0] = [0; 16];
    load_ss(c, 2, get(m, c.esp, 40)?);
    load_ss(c, 6, get(m, c.esp, 24)?);
    sse(c, 0x25e603, SubSs, 0, lane(c, 4))?;
    c.xmm[3] = c.xmm[1];
    sse(c, 0x25e60a, MulSs, 3, lane(c, 5))?;
    sse(c, 0x25e60e, SubSs, 2, lane(c, 3))?;
    load_ss(c, 3, get(m, c.esp, 44)?);
    sse(c, 0x25e618, MulSs, 4, lane(c, 5))?;
    sse(c, 0x25e61c, SubSs, 3, lane(c, 4))?;
    load_ss(c, 4, get(m, c.esp, 48)?);
    c.eax = dec(c, u32::from(side));
    sse(c, 0x25e62a, MulSs, 6, lane(c, 5))?;
    sse(c, 0x25e62e, SubSs, 4, lane(c, 6))?;
    for i in 0..3 {
        put(m, c.esp, 28 + i * 4, lane(c, 2 + i as usize))?
    }
    let (site, dst, op) = if side == 1 {
        (0x25e721, 2, SubSs)
    } else {
        c.eax = dec(c, c.eax);
        (0x25e659, 0, AddSs)
    };
    load_ss(c, 5, m.u32(0x45dc20)?);
    sse(c, site, MulSs, 0, lane(c, 5))?;
    sse(c, site + 4, MulSs, 1, lane(c, 5))?;
    for i in 0..2 {
        sse(
            c,
            site + 8 + i * 4,
            op,
            dst + i as usize,
            lane(c, 2 - dst + i as usize),
        )?;
        put(m, c.esp, 28 + i * 4, lane(c, dst + i as usize))?
    }
    put(m, c.esp, 36, lane(c, 4))?;
    Ok(true)
}
