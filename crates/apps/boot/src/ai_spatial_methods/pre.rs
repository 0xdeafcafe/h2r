//! Candidate scoring before line-of-sight evaluation. Distances and
//! directions share a 0x78-byte record with the score and validity flags.
use super::*;

fn count(c: &mut CpuAbi, m: &Guest) -> Result<u16, GuestFault> {
    let n = get16(m, c.esp, 12)?;
    low16(&mut c.ecx, n);
    test16(c, n);
    Ok(n)
}

pub(super) fn uncover(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let n = count(c, m)?;
    if n as i16 <= 0 {
        return m.ret(c, 16);
    }
    c.eax = get(m, c.esp, 16)?;
    c.edx = get(m, c.esp, 8)?;
    c.xmm[1] = [0; 16];
    load_ss(c, 3, m.u32(0x45dc08)?);
    c.eax = add(c, c.eax, 0x28);
    c.ecx = n.into();
    push(c, m, c.ebx)?;
    while c.ecx != 0 {
        let valid = get8(m, c.eax, 0x24)?;
        low8(&mut c.ebx, valid);
        test8(c, valid);
        if valid != 0 {
            sse(c, 0x25e7ab, Cvtsi2ss, 0, get(m, c.edx, 0x684)?)?;
            if !greater(c, 0x25e7b3, 0, m.u32(c.eax)?)?
                && !greater(c, 0x25e7b8, 0, get(m, c.eax, 4)?)?
            {
                sse(c, 0x25e7be, Cvtsi2ss, 0, get(m, c.edx, 0x688)?)?;
                greater(c, 0x25e7c6, 1, lane(c, 0))?;
                c.xmm[2] = c.xmm[1];
                if c.eflags & 1 == 0 || greater(c, 0x25e7ce, 0, m.u32(c.eax)?)? {
                    c.xmm[2] = c.xmm[3]
                } else {
                    sse(c, 0x25e7d3, AddSs, 0, lane(c, 3))?;
                    sse(c, 0x25e7d7, SubSs, 0, m.u32(c.eax)?)?;
                    if greater(c, 0x25e7db, 0, lane(c, 1))? {
                        c.xmm[2] = c.xmm[0]
                    }
                }
                load_ss(c, 0, get(m, c.eax, 0x2c)?);
                sse(c, 0x25e7ed, AddSs, 0, lane(c, 2))?;
                put(m, c.eax, 0x2c, lane(c, 0))?;
            }
        }
        c.eax = add(c, c.eax, CANDIDATE_STRIDE);
        c.ecx = dec(c, c.ecx)
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn hint_plane(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 8)?;
    for offset in [0x618, 0x54, 0x668] {
        let active = get8(m, c.ecx, offset)?;
        low8(&mut c.eax, active);
        test8(c, active);
        if active == 0 {
            return m.ret(c, 16);
        }
    }
    let n = get16(m, c.esp, 12)?;
    low16(&mut c.edx, n);
    test16(c, n);
    if n as i16 <= 0 {
        return m.ret(c, 16);
    }
    c.eax = add(c, get(m, c.esp, 16)?, 0x38);
    c.edx = n.into();
    push(c, m, c.ebx)?;
    while c.edx != 0 {
        let valid = get8(m, c.eax, 0x14)?;
        low8(&mut c.ebx, valid);
        test8(c, valid);
        if valid != 0 {
            // Multiply by the absolute dot product in guest extended precision.
            x87(c, m, 0x0025eb3b, &[0xd9, 0x40, 0x04], Some(at(c.eax, 4)))?;
            x87(
                c,
                m,
                0x0025eb3e,
                &[0xd8, 0x89, 0x74, 0x06, 0x00, 0x00],
                Some(at(c.ecx, 0x674)),
            )?;
            x87(
                c,
                m,
                0x0025eb44,
                &[0xd9, 0x81, 0x70, 0x06, 0x00, 0x00],
                Some(at(c.ecx, 0x670)),
            )?;
            x87(c, m, 0x0025eb4a, &[0xd8, 0x08], Some(c.eax))?;
            x87(c, m, 0x0025eb4c, &[0xde, 0xc1], None)?;
            x87(
                c,
                m,
                0x0025eb4e,
                &[0xd9, 0x40, 0xfc],
                Some(c.eax.wrapping_sub(4)),
            )?;
            x87(
                c,
                m,
                0x0025eb51,
                &[0xd8, 0x89, 0x6c, 0x06, 0x00, 0x00],
                Some(at(c.ecx, 0x66c)),
            )?;
            x87(c, m, 0x0025eb57, &[0xde, 0xc1], None)?;
            x87(c, m, 0x0025eb59, &[0xd9, 0xe1], None)?;
            x87(c, m, 0x0025eb5b, &[0xd8, 0x48, 0x1c], Some(at(c.eax, 0x1c)))?;
            x87(c, m, 0x0025eb5e, &[0xd9, 0x58, 0x1c], Some(at(c.eax, 0x1c)))?;
        }
        c.eax = add(c, c.eax, CANDIDATE_STRIDE);
        c.edx = dec(c, c.edx)
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn panic_distance(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let n = count(c, m)?;
    if n as i16 <= 0 {
        return m.ret(c, 16);
    }
    c.eax = get(m, c.esp, 16)?;
    c.xmm[2] = [0; 16];
    load_ss(c, 4, m.u32(0x45dc0c)?);
    load_ss(c, 3, m.u32(0x45dc18)?);
    load_ss(c, 5, m.u32(0x45dc00)?);
    c.edx = n.into();
    c.ecx = get(m, c.esp, 8)?;
    c.eax = add(c, c.eax, 0x18);
    push(c, m, c.ebx)?;
    while c.edx != 0 {
        let valid = get8(m, c.eax, 0x34)?;
        low8(&mut c.ebx, valid);
        test8(c, valid);
        if valid != 0 {
            let min = get(m, c.ecx, 8)?;
            load_ss(c, 1, min);
            let d = m.u32(c.eax)?;
            let near = greater(c, 0x25ebc0, 1, d)?;
            c.xmm[0] = c.xmm[2];
            if !near {
                sse(c, 0x25ebcf, MulSs, 1, lane(c, 4))?;
                if greater(c, 0x25ebd3, 1, d)? {
                    load_ss(c, 0, d);
                    sse(c, 0x25ebdc, SubSs, 0, min)?;
                    sse(c, 0x25ebe1, DivSs, 0, min)?;
                    sse(c, 0x25ebe6, MulSs, 0, lane(c, 3))?;
                } else {
                    load_ss(c, 6, get(m, c.ecx, 0x18)?);
                    if greater(c, 0x25ebf1, 6, d)? {
                        c.xmm[0] = c.xmm[6];
                        sse(c, 0x25ebf9, SubSs, 0, d)?;
                        sse(c, 0x25ebfd, MulSs, 0, lane(c, 3))?;
                        sse(c, 0x25ec01, SubSs, 6, lane(c, 1))?;
                        sse(c, 0x25ec05, DivSs, 0, lane(c, 6))?;
                    }
                }
            }
            load_ss(c, 1, get(m, c.eax, 0x3c)?);
            sse(c, 0x25ec0e, AddSs, 1, lane(c, 0))?;
            put(m, c.eax, 0x3c, lane(c, 1))?;
            let active = get8(m, c.ecx, 0x618)?;
            low8(&mut c.ebx, active);
            test8(c, active);
            if active != 0 {
                load_ss(c, 0, get(m, c.ecx, 12)?);
                c.xmm[6] = c.xmm[0];
                sse(c, 0x25ec29, MulSs, 6, lane(c, 0))?;
                let squared = get(m, c.eax, 0x18)?;
                if greater(c, 0x25ec2d, 6, squared)? {
                    c.xmm[0] = c.xmm[2]
                } else {
                    load_ss(c, 0, get(m, c.ecx, 16)?);
                    c.xmm[6] = c.xmm[0];
                    sse(c, 0x25ec40, MulSs, 6, lane(c, 0))?;
                    if greater(c, 0x25ec44, 6, squared)? {
                        // Interpolate between the inner and outer radii.
                        x87(c, m, 0x0025ec4a, &[0xd9, 0x40, 0x18], Some(at(c.eax, 0x18)))?;
                        x87(c, m, 0x0025ec4d, &[0xd9, 0xfa], None)?;
                        x87(c, m, 0x0025ec4f, &[0xd8, 0x61, 0x0c], Some(at(c.ecx, 12)))?;
                        x87(
                            c,
                            m,
                            0x0025ec52,
                            &[0xd8, 0x0d, 0x00, 0xdc, 0x45, 0x00],
                            Some(0x45dc00),
                        )?;
                        x87(c, m, 0x0025ec58, &[0xd9, 0x41, 0x10], Some(at(c.ecx, 16)))?;
                        x87(c, m, 0x0025ec5b, &[0xd8, 0x61, 0x0c], Some(at(c.ecx, 12)))?;
                        x87(c, m, 0x0025ec5e, &[0xde, 0xf9], None)?;
                        x87(
                            c,
                            m,
                            0x0025ec60,
                            &[0xd9, 0x5c, 0x24, 0x10],
                            Some(at(c.esp, 16)),
                        )?;

                        load_ss(c, 0, get(m, c.esp, 16)?);
                    } else {
                        c.xmm[0] = c.xmm[5]
                    }
                }
                sse(c, 0x25ec6f, AddSs, 1, lane(c, 0))?;
                put(m, c.eax, 0x3c, lane(c, 1))?;
            }
        }
        c.eax = add(c, c.eax, CANDIDATE_STRIDE);
        c.edx = dec(c, c.edx)
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn guard(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 8)?;
    load_ss(c, 0, get(m, c.edx, 0x18)?);
    c.xmm[1] = [0; 16];
    let positive = greater(c, 0x25ec9c, 0, 0)?;
    push(c, m, c.esi)?;
    let n = get16(m, c.esp, 16)?;
    low16(&mut c.esi, n);
    push(c, m, c.edi)?;
    c.edi = get(m, c.esp, 0x18)?;
    if positive && n as i16 > 0 {
        load_ss(c, 2, m.u32(0x45dbc0)?);
        load_ss(c, 3, m.u32(0x45dc18)?);
        c.eax = at(c.edi, 0x54);
        c.ecx = n.into();
        push(c, m, c.ebx)?;
        while c.ecx != 0 {
            let valid = m.u8(c.eax.wrapping_sub(8))?;
            low8(&mut c.ebx, valid);
            test8(c, valid);
            if valid != 0 {
                load_ss(c, 4, m.u32(c.eax.wrapping_sub(0x3c))?);
                sse(c, 0x25ecd4, DivSs, 4, get(m, c.edx, 0x18)?)?;
                c.xmm[0] = c.xmm[2];
                sse(c, 0x25ecdc, SubSs, 0, lane(c, 4))?;
                sse(c, 0x25ece0, MulSs, 0, lane(c, 3))?;
                if greater(c, 0x25ece4, 1, lane(c, 0))? {
                    c.xmm[0] = c.xmm[1]
                }
                sse(c, 0x25ecec, AddSs, 0, m.u32(c.eax)?)?;
                m.set_u32(c.eax, lane(c, 0))?;
            }
            c.eax = add(c, c.eax, CANDIDATE_STRIDE);
            c.ecx = dec(c, c.ecx)
        }
        c.ebx = pop(c, m)?;
    }
    let restricted = get8(m, c.edx, 0x68c)?;
    low8(&mut c.eax, restricted);
    test8(c, restricted);
    if restricted != 0 {
        test16(c, n);
        if n as i16 > 0 {
            c.eax = at(c.edi, 6);
            c.esi = n.into();
            while c.esi != 0 {
                let valid = get8(m, c.eax, 0x46)?;
                low8(&mut c.ecx, valid);
                if valid != 0 {
                    let zone = get16(m, c.eax, 0)?;
                    low16(&mut c.ecx, zone);
                    let inside = if zone as i16 >= 0 && zone == get16(m, c.edx, 0x68e)? {
                        c.ecx = m.u32(c.eax.wrapping_sub(6))?;
                        let area = get16(m, c.ecx, 0x10)?;
                        low16(&mut c.ecx, area);
                        area == get16(m, c.edx, 0x690)?
                    } else {
                        false
                    };
                    if !inside {
                        let keep = reject(m, c.edx, c.eax.wrapping_sub(6))?;
                        low8(&mut c.ecx, keep)
                    }
                }
                c.eax = add(c, c.eax, CANDIDATE_STRIDE);
                c.esi = dec(c, c.esi);
            }
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 16)
}

pub(super) fn postsearch(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let n = count(c, m)?;
    if n as i16 <= 0 {
        return m.ret(c, 16);
    }
    c.eax = get(m, c.esp, 16)?;
    load_ss(c, 2, m.u32(0x45dc1c)?);
    load_ss(c, 3, m.u32(0x45dbc0)?);
    load_ss(c, 4, m.u32(0x45dc18)?);
    c.xmm[1] = [0; 16];
    c.eax = add(c, c.eax, 0x54);
    c.ecx = n.into();
    while c.ecx != 0 {
        let valid = m.u8(c.eax.wrapping_sub(8))?;
        low8(&mut c.edx, valid);
        test8(c, valid);
        if valid != 0 {
            load_ss(c, 5, m.u32(c.eax.wrapping_sub(0x2c))?);
            sse(c, 0x25ed9c, MulSs, 5, lane(c, 2))?;
            c.xmm[0] = c.xmm[3];
            sse(c, 0x25eda3, SubSs, 0, lane(c, 5))?;
            sse(c, 0x25eda7, MulSs, 0, lane(c, 4))?;
            if greater(c, 0x25edab, 1, lane(c, 0))? {
                c.xmm[0] = c.xmm[1]
            }
            sse(c, 0x25edb3, AddSs, 0, m.u32(c.eax)?)?;
            m.set_u32(c.eax, lane(c, 0))?;
        }
        c.eax = add(c, c.eax, CANDIDATE_STRIDE);
        c.ecx = dec(c, c.ecx)
    }
    m.ret(c, 16)
}

pub(super) fn hide(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = get(m, c.esp, 8)?;
    let active = get8(m, c.edx, 0x618)?;
    low8(&mut c.eax, active);
    test8(c, active);
    if active == 0 {
        return m.ret(c, 16);
    }
    load_ss(c, 0, get(m, c.edx, 0x61c)?);
    c.xmm[2] = [0; 16];
    if !greater(c, 0x25eded, 0, 0)? {
        return m.ret(c, 16);
    }
    let n = count(c, m)?;
    if n as i16 <= 0 {
        return m.ret(c, 16);
    }
    c.eax = get(m, c.esp, 16)?;
    for (i, address) in [
        (6, 0x44aed4),
        (3, 0x44ae88),
        (1, 0x45dbc0),
        (4, 0x45dbbc),
        (5, 0x45dc18),
    ] {
        load_ss(c, i, m.u32(address)?)
    }
    c.eax = add(c, c.eax, 0x2c);
    c.ecx = n.into();
    while c.ecx != 0 {
        if get8(m, c.eax, 0x20)? != 0 {
            let mut score = true;
            if greater(c, 0x25ee3c, 6, m.u32(c.eax)?)? {
                load_ss(c, 7, get(m, c.edx, 0x61c)?);
                load_ss(c, 0, m.u32(c.eax)?);
                sse(c, 0x25ee4d, MulSs, 7, lane(c, 3))?;
                sse(c, 0x25ee51, DivSs, 0, lane(c, 7))?;
                if greater(c, 0x25ee55, 4, lane(c, 0))? {
                    score = reject(m, c.edx, c.eax.wrapping_sub(0x2c))? != 0;
                }
                if score {
                    if greater(c, 0x25ee6a, 2, lane(c, 0))? {
                        c.xmm[0] = c.xmm[2]
                    } else if greater(c, 0x25ee74, 0, lane(c, 1))? {
                        c.xmm[0] = c.xmm[1]
                    }
                }
            } else {
                c.xmm[0] = c.xmm[1]
            }
            if score {
                sse(c, 0x25ee7c, MulSs, 0, lane(c, 5))?;
                sse(c, 0x25ee80, AddSs, 0, get(m, c.eax, 0x28)?)?;
                put(m, c.eax, 0x28, lane(c, 0))?;
            }
        }
        c.eax = add(c, c.eax, CANDIDATE_STRIDE);
        c.ecx = dec(c, c.ecx)
    }
    m.ret(c, 16)
}

/// Cache the last tested zone/area while scoring pursuit candidates.
pub(super) fn pursuit(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut first = pc == 0x25e800;
    if first {
        c.esp = sub(c, c.esp, 16);
        c.xmm[2] = [0; 16];
        push(c, m, c.ebp)?;
        push(c, m, c.edi)?;
        c.edi = get(m, c.esp, 32)?;
        let hint = get8(m, c.edi, 0x668)?;
        low8(&mut c.eax, hint);
        test8(c, hint);
        c.ebp = NONE;
        for off in [12, 16, 20] {
            put(m, c.esp, off, NONE)?
        }
        for off in [9, 11, 10] {
            put8(m, c.esp, off, 0)?
        }
        if hint != 0 {
            load_ss(c, 3, get(m, c.edi, 0x66c)?);
            load_ss(c, 1, get(m, c.edi, 0x670)?);
            load_ss(c, 0, get(m, c.edi, 0x674)?);
            c.xmm[4] = c.xmm[3];
            sse(c, 0x25e84f, MulSs, 4, lane(c, 3))?;
            c.xmm[3] = c.xmm[1];
            sse(c, 0x25e856, MulSs, 3, lane(c, 1))?;
            c.xmm[1] = c.xmm[0];
            sse(c, 0x25e85d, AddSs, 4, lane(c, 3))?;
            sse(c, 0x25e861, MulSs, 1, lane(c, 0))?;
            sse(c, 0x25e865, AddSs, 4, lane(c, 1))?;
            if greater(c, 0x25e869, 4, 0)? {
                low8(&mut c.eax, get8(m, c.edi, 0x55)?);
                low8(&mut c.ecx, get8(m, c.edi, 0x54)?);
                put8(m, c.esp, 11, c.eax as u8)?;
                put8(m, c.esp, 10, c.ecx as u8)?;
            }
        }
        if get8(m, c.edi, 4)? != 0 {
            c.edx = get(m, c.edi, 8)?;
            put(m, c.esp, 12, c.edx)?
        }
        let count = get16(m, c.esp, 0x24)?;
        low16(&mut c.eax, count);
        if count as i16 <= 0 {
            return pursuit_result(c, m);
        }
        for (i, address) in [(4, 0x45dbc0), (6, 0x45dbbc), (3, 0x45dfe4), (5, 0x45dbf8)] {
            load_ss(c, i, m.u32(address)?)
        }
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = add(c, get(m, c.esp, 0x30)?, 0x38);
        c.eax = count.into();
        put(m, c.esp, 0x2c, c.eax)?;
    } else if pc == 0x25e8e7 {
        if c.eax != 0 {
            c.ebp = get16(m, c.eax, 16)?.into()
        }
        if c.ebx as u16 != get16(m, c.esp, 24)? || c.ebp as u16 != get16(m, c.esp, 28)? {
            c.ecx = get(m, c.esp, 20)?;
            c.edx = m.u32(REFS)?;
            c.eax = get(m, c.edx, 0x44)?;
            c.ecx = crate::callback_abi::imul(c, c.ecx & 0xffff, 0x3c);
            c.ecx = get(m, at(c.ecx, c.eax), 8)?;
            return call(c, m, &[c.ebp, c.ebx], 0x1b6070, 0x25e920);
        }
    } else {
        put8(m, c.esp, 17, c.eax as u8)?;
        put(m, c.esp, 24, c.ebx)?;
        put(m, c.esp, 28, c.ebp)?;
    }
    let mut excluded = !first && get8(m, c.esp, 17)? != 0;
    loop {
        if first && get(m, c.esp, 20)? != c.ebp {
            let zone = get16(m, c.esi.wrapping_sub(0x32), 0)?;
            low16(&mut c.ebx, zone);
            test8(c, (zone >> 8) as u8);
            if zone as i16 >= 0 {
                c.eax = m.u32(c.esi.wrapping_sub(0x34))?;
                return call(c, m, &[c.eax], DEFINITION, 0x25e8e7);
            }
            excluded = true
        }
        let candidate = c.esi.wrapping_sub(0x38);
        if (!excluded || reject(m, c.edi, candidate)? != 0) && get8(m, candidate, 0x4c)? != 0 {
            pursuit_score(c, m, candidate)?
        }
        c.eax = get(m, c.esp, 0x2c)?;
        c.esi = add(c, c.esi, CANDIDATE_STRIDE);
        c.eax = dec(c, c.eax);
        put(m, c.esp, 0x2c, c.eax)?;
        if c.eax == 0 {
            break;
        }
        c.ebp = NONE;
        first = true;
        excluded = false;
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    pursuit_result(c, m)
}
fn pursuit_result(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 16);
    m.ret(c, 16)
}
fn pursuit_score(c: &mut CpuAbi, m: &mut Guest, p: u32) -> Fault {
    let unrestricted = get8(m, c.edi, 17)?;
    low8(&mut c.eax, unrestricted);
    test8(c, unrestricted);
    load_ss(c, 1, m.u32(0x45dbf0)?);
    if unrestricted != 0 {
        c.xmm[1] = c.xmm[4]
    }
    let radius = get(m, c.edi, 24)?;
    let distance = get(m, p, 24)?;
    load_ss(c, 0, radius);
    sse(c, 0x25e96a, MulSs, 0, lane(c, 6))?;
    if !greater(c, 0x25e96e, 0, distance)? {
        load_ss(c, 0, radius);
        if greater(c, 0x25e979, 0, distance)? {
            sse(c, 0x25e97f, MulSs, 0, lane(c, 6))?;
            c.xmm[7] = c.xmm[4];
            sse(c, 0x25e986, DivSs, 7, lane(c, 0))?;
            load_ss(c, 0, radius);
            sse(c, 0x25e98f, SubSs, 0, distance)?;
            sse(c, 0x25e994, MulSs, 7, lane(c, 0))?;
            sse(c, 0x25e998, MulSs, 7, lane(c, 1))?;
            c.xmm[1] = c.xmm[7];
        } else {
            c.xmm[1] = c.xmm[2]
        }
    }
    load_ss(c, 0, get(m, p, 0x54)?);
    sse(c, 0x25e9a9, AddSs, 0, lane(c, 1))?;
    put(m, p, 0x54, lane(c, 0))?;
    if get8(m, c.edi, 0x618)? == 0 {
        return Ok(());
    }
    load_ss(c, 1, m.u32(0x45dc08)?);
    if greater(c, 0x25e9c8, 1, get(m, p, 0x28)?)? {
        sse(c, 0x25e9ce, SubSs, 1, get(m, p, 0x28)?)?;
        sse(c, 0x25e9d3, MulSs, 1, m.u32(0x45dc20)?)?;
        sse(c, 0x25e9db, AddSs, 1, lane(c, 0))?;
        put(m, p, 0x54, lane(c, 1))?;
    } else if unrestricted == 0 && reject(m, c.edi, p)? == 0 {
        return Ok(());
    }
    for (index, site) in [(0, 0x25e9f5), (1, 0x25ea83)] {
        let active = get8(m, c.esp, 18 + index)?;
        low8(&mut c.eax, active);
        test8(c, active);
        if active == 0 {
            continue;
        }
        let offset = 0x34 + 12 * index;
        load_ss(c, 0, get(m, p, offset + 8)?);
        sse(c, site, MulSs, 0, get(m, c.edi, 0x674)?)?;
        let middle = if index == 0 { 0 } else { 4 };
        load_ss(c, 1, get(m, p, offset + middle)?);
        sse(c, site + 13, MulSs, 1, get(m, c.edi, 0x66c + middle)?)?;
        sse(c, site + 21, AddSs, 0, lane(c, 1))?;
        if index == 0 {
            load_ss(c, 1, get(m, c.edi, 0x670)?);
            sse(c, 0x25ea16, MulSs, 1, get(m, p, offset + 4)?)?;
        } else {
            load_ss(c, 1, get(m, p, offset)?);
            sse(c, 0x25eaa1, MulSs, 1, get(m, c.edi, 0x66c)?)?;
        }
        let sum = if index == 0 { 0x25ea1a } else { 0x25eaa9 };
        sse(c, sum, AddSs, 0, lane(c, 1))?;
        let negative = greater(c, sum + 4, 2, lane(c, 0))?;
        if index == 0 {
            c.xmm[1] = c.xmm[2]
        }
        if negative {
            if reject(m, c.edi, p)? == 0 || index == 1 {
                return Ok(());
            }
        } else {
            let scale = if index == 0 { 0x25ea55 } else { 0x25eac3 };
            sse(c, scale, MulSs, 0, lane(c, 3))?;
            if greater(c, scale + 4, 2, lane(c, 0))? {
                c.xmm[0] = c.xmm[2]
            }
            sse(c, scale + 12, MulSs, 0, lane(c, 5))?;
            if index == 0 {
                c.xmm[1] = c.xmm[0]
            }
        }
        if index == 0 {
            load_ss(c, 0, get(m, p, 0x54)?);
            sse(c, 0x25ea6d, AddSs, 0, lane(c, 1))?;
        } else {
            sse(c, 0x25ead3, AddSs, 0, get(m, p, 0x54)?)?
        }
        put(m, p, 0x54, lane(c, 0))?;
    }
    Ok(())
}
