//! Global firing-position passes. A rejected point may keep its active
//! flag when the evaluation context requests scores for rejected points.
use super::*;

pub(super) fn evaluate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x25e21b {
        return facing(c, m);
    }
    if pc == 0x25dd50 {
        c.eax = m.u32(ACTORS)?;
        c.ecx = get(m, c.eax, 68)?;
        c.esp = sub(c, c.esp, 48);
        push(c, m, c.ebx)?;
        c.ebx = actor_offset(get(m, c.esp, 56)?);
        push(c, m, c.ebp)?;
        c.ebx = add(c, c.ebx, c.ecx);
        low16(&mut c.ecx, get16(m, c.esp, 68)?);
        test16(c, c.ecx as u16);
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        if c.ecx as i16 <= 0 {
            return preferences(c, m);
        }
        c.ebp = get(m, c.esp, 80)?;
        c.ecx &= 0xffff;
        c.ebp = add(c, c.ebp, 16);
        put(m, c.esp, 24, c.ecx)?
    } else if let Some(transfer) = candidate(pc, c, m)? {
        return Ok(transfer);
    } else if !advance(c, m)? {
        return preferences(c, m);
    }
    loop {
        low8(&mut c.eax, get8(m, c.ebp, 60)?);
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            c.edx = m.u32(c.ebp.wrapping_sub(12))?;
            c.eax = get(m, c.esp, 68)?;
            return call(c, m, &[c.edx], 0x262890, 0x25dda8);
        }
        if !advance(c, m)? {
            return preferences(c, m);
        }
    }
}
fn advance(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = get(m, c.esp, 24)?;
    c.ebp = add(c, c.ebp, CANDIDATE_STRIDE);
    c.eax = dec(c, c.eax);
    put(m, c.esp, 24, c.eax)?;
    if c.eax == 0 {
        low16(&mut c.ecx, get16(m, c.esp, 76)?)
    }
    Ok(c.eax != 0)
}

fn candidate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Result<Option<TransferAbi>, GuestFault> {
    match pc {
        0x25dda8 => {
            test8(c, c.eax as u8);
            c.esi = get(m, c.esp, 72)?;
            if c.eax as u8 != 0 {
                let keep = reject(m, c.esi, c.ebp.wrapping_sub(16))?;
                low8(&mut c.eax, keep);
                test8(c, keep);
                if keep == 0 {
                    return Ok(None);
                }
            }
            low8(&mut c.eax, get8(m, c.esi, 81)?);
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                avoidance(c, m)?;
                return Ok(None);
            }
            if inside_radius(c, m)? {
                x87(
                    c,
                    m,
                    0x0025de7b,
                    &[0xd9, 0x44, 0x24, 0x30],
                    Some(at(c.esp, 48)),
                )?;
                x87(
                    c,
                    m,
                    0x0025de7f,
                    &[0xd8, 0x4c, 0x24, 0x30],
                    Some(at(c.esp, 48)),
                )?;
                x87(
                    c,
                    m,
                    0x0025de83,
                    &[0xd9, 0x44, 0x24, 0x2c],
                    Some(at(c.esp, 44)),
                )?;
                x87(
                    c,
                    m,
                    0x0025de87,
                    &[0xd8, 0x4c, 0x24, 0x2c],
                    Some(at(c.esp, 44)),
                )?;
                x87(c, m, 0x0025de8b, &[0xde, 0xc1], None)?;
                x87(
                    c,
                    m,
                    0x0025de8d,
                    &[0xd9, 0x44, 0x24, 0x28],
                    Some(at(c.esp, 40)),
                )?;
                x87(
                    c,
                    m,
                    0x0025de91,
                    &[0xd8, 0x4c, 0x24, 0x28],
                    Some(at(c.esp, 40)),
                )?;
                x87(c, m, 0x0025de95, &[0xde, 0xc1], None)?;
                x87(c, m, 0x0025de97, &[0xd9, 0xfa], None)?;
                x87(
                    c,
                    m,
                    0x0025de99,
                    &[0xd9, 0x05, 0xd8, 0xdb, 0x45, 0x00],
                    Some(0x45dbd8),
                )?;
                x87(c, m, 0x0025de9f, &[0xd9, 0xc9], None)?;
                x87(c, m, 0x0025dea1, &[0xdf, 0xf1], None)?;
                x87(c, m, 0x0025dea3, &[0xdd, 0xd8], None)?;

                if c.eflags & 0x41 == 0 {
                    c.eax = at(c.esp, 40);
                    return m.call(c, 0x11e000, 0x25deb0).map(Some);
                }
                x87(c, m, 0x0025deb8, &[0xd9, 0x01], Some(c.ecx))?;
                x87(c, m, 0x0025deba, &[0xd8, 0x22], Some(c.edx))?;
                x87(c, m, 0x0025debc, &[0xd9, 0x41, 0x04], Some(at(c.ecx, 4)))?;
                x87(c, m, 0x0025debf, &[0xd8, 0x65, 0x00], Some(c.ebp))?;
                x87(c, m, 0x0025dec2, &[0xd9, 0x41, 0x08], Some(at(c.ecx, 8)))?;
                x87(c, m, 0x0025dec5, &[0xd8, 0x65, 0x04], Some(at(c.ebp, 4)))?;
                x87(c, m, 0x0025dec8, &[0xd9, 0xc0], None)?;
                x87(c, m, 0x0025deca, &[0xd8, 0xc9], None)?;
                x87(c, m, 0x0025decc, &[0xd9, 0xc2], None)?;
                x87(c, m, 0x0025dece, &[0xd8, 0xcb], None)?;
                x87(c, m, 0x0025ded0, &[0xde, 0xc1], None)?;
                x87(c, m, 0x0025ded2, &[0xd9, 0xc3], None)?;
                x87(c, m, 0x0025ded4, &[0xd8, 0xcc], None)?;
                x87(c, m, 0x0025ded6, &[0xde, 0xc1], None)?;
                x87(c, m, 0x0025ded8, &[0xd9, 0xfa], None)?;
                x87(c, m, 0x0025deda, &[0xdd, 0xdb], None)?;
                x87(c, m, 0x0025dedc, &[0xdd, 0xd8], None)?;
                x87(c, m, 0x0025dede, &[0xdd, 0xd8], None)?;
                x87(
                    c,
                    m,
                    0x0025dee0,
                    &[0xd9, 0x5c, 0x24, 0x10],
                    Some(at(c.esp, 16)),
                )?;

                load_ss(c, 0, get(m, c.esp, 16)?);
                if !radial_score(c, m)? {
                    return Ok(None);
                }
            }
        }
        0x25deb0 => {
            put(m, c.esp, 16, lane(c, 0))?;
            if !radial_score(c, m)? {
                return Ok(None);
            }
        }
        0x25dfbb => {
            if crossing(c, m)? {
                load_ss(c, 0, get(m, c.ebx, 0x36c)?);
                c.esi = at(c.esp, 52);
                c.edi = c.edx;
                put(m, c.esp, 36, lane(c, 0))?;
                return m.call(c, 0x11e130, 0x25e048).map(Some);
            }
            avoidance(c, m)?;
            return Ok(None);
        }
        0x25e048 => {
            c.xmm[1] = c.xmm[0];
            load_ss(c, 0, m.u32(at(c.esp, 0x24))?);
            c.xmm[2] = c.xmm[0];
            sse(c, 0x0025e054, MulSs, 2, lane(c, 0))?;

            if greater(c, 0x25e058, 2, lane(c, 1))? {
                c.eax = get(m, c.esp, 72)?;
                let keep = reject(m, c.eax, c.ebp.wrapping_sub(16))?;
                low8(&mut c.ecx, keep);
                test8(c, keep);
                if keep == 0 {
                    return Ok(None);
                }
            }
            c.esi = get(m, c.esp, 72)?;
            avoidance(c, m)?;
            return Ok(None);
        }
        _ => unreachable!(),
    }
    load_ss(c, 0, m.u32(at(c.ebx, 0x39c))?);
    sse(c, 0x0025df6d, AddSs, 0, m.u32(0x45dbd4)?)?;
    c.xmm[1] = c.xmm[0];
    sse(c, 0x0025df78, MulSs, 1, lane(c, 0))?;

    if greater(c, 0x25df7c, 1, get(m, c.ebx, 0x398)?)? {
        load_ss(c, 0, get(m, c.ebx, 0x394)?);
        if greater(c, 0x25df91, 0, get(m, c.ebx, 0x36c)?)? {
            load_ss(c, 0, get(m, c.ebx, 0x36c)?);
            c.edx = at(c.ebx, 0x238);
            c.eax = at(c.esp, 40);
            put(m, c.esp, 32, lane(c, 0))?;
            return m.call(c, 0x11e000, 0x25dfbb).map(Some);
        }
    }
    avoidance(c, m)?;
    Ok(None)
}
fn inside_radius(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    load_ss(c, 0, m.u32(at(c.ebx, 0x388))?);
    sse(c, 0x0025ddd7, SubSs, 0, m.u32(at(c.ebx, 0x370))?)?;
    load_ss(c, 2, m.u32(at(c.ebp, 4))?);
    sse(c, 0x0025dde4, SubSs, 2, m.u32(at(c.ebx, 0x3a8))?)?;
    load_ss(c, 1, m.u32(c.ebp)?);
    sse(c, 0x0025ddf1, SubSs, 1, m.u32(at(c.ebx, 0x3a4))?)?;
    load_ss(c, 3, m.u32(at(c.ebx, 0x39c))?);
    sse(c, 0x0025de01, AddSs, 3, m.u32(0x45dbf4)?)?;
    m.set_u32(at(c.esp, 0x28), lane(c, 0))?;
    load_ss(c, 0, m.u32(at(c.ebx, 0x38c))?);
    sse(c, 0x0025de17, SubSs, 0, m.u32(at(c.ebx, 0x374))?)?;

    c.ecx = at(c.ebx, 0x370);
    m.set_u32(at(c.esp, 0x2c), lane(c, 0))?;
    load_ss(c, 0, m.u32(at(c.ebx, 0x390))?);
    sse(c, 0x0025de33, SubSs, 0, m.u32(at(c.ecx, 8))?)?;
    m.set_u32(at(c.esp, 0x30), lane(c, 0))?;
    load_ss(c, 0, m.u32(c.ebp.wrapping_sub(4))?);
    sse(c, 0x0025de43, SubSs, 0, m.u32(at(c.ebx, 0x3a0))?)?;
    c.xmm[4] = c.xmm[2];
    sse(c, 0x0025de4e, MulSs, 4, lane(c, 2))?;

    c.edx = c.ebp.wrapping_sub(4);
    c.xmm[2] = c.xmm[1];
    sse(c, 0x0025de58, MulSs, 2, lane(c, 1))?;
    c.xmm[1] = c.xmm[0];
    sse(c, 0x0025de5f, MulSs, 1, lane(c, 0))?;
    sse(c, 0x0025de63, AddSs, 4, lane(c, 2))?;
    c.xmm[0] = c.xmm[3];
    sse(c, 0x0025de6a, AddSs, 4, lane(c, 1))?;
    sse(c, 0x0025de6e, MulSs, 0, lane(c, 3))?;

    greater(c, 0x25de72, 0, lane(c, 4))
}
fn radial_score(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    load_ss(c, 1, m.u32(at(c.ebx, 0x36c))?);
    c.xmm[2] = [0; 16];
    c.xmm[3] = c.xmm[1];
    sse(c, 0x0025def8, MulSs, 3, lane(c, 1))?;

    if greater(c, 0x25defc, 3, lane(c, 0))? {
        let keep = reject(m, c.esi, c.ebp.wrapping_sub(16))?;
        low8(&mut c.eax, keep);
        test8(c, keep);
        if keep == 0 {
            return Ok(false);
        }
    } else {
        load_ss(c, 1, m.u32(at(c.ebx, 0x36c))?);
        sse(c, 0x0025df1d, AddSs, 1, m.u32(0x45dbf4)?)?;
        c.xmm[2] = c.xmm[1];
        sse(c, 0x0025df28, MulSs, 2, lane(c, 1))?;

        if greater(c, 0x25df2c, 2, lane(c, 0))? {
            x87(
                c,
                m,
                0x0025df31,
                &[0xd9, 0x44, 0x24, 0x10],
                Some(at(c.esp, 16)),
            )?;
            x87(c, m, 0x0025df35, &[0xd9, 0xfa], None)?;
            x87(
                c,
                m,
                0x0025df37,
                &[0xd8, 0xa3, 0x6c, 0x03, 0x00, 0x00],
                Some(at(c.ebx, 0x36c)),
            )?;
            x87(
                c,
                m,
                0x0025df3d,
                &[0xd8, 0x0d, 0x18, 0xdc, 0x45, 0x00],
                Some(0x45dc18),
            )?;
            x87(
                c,
                m,
                0x0025df43,
                &[0xd9, 0x5c, 0x24, 0x1c],
                Some(at(c.esp, 28)),
            )?;

            load_ss(c, 2, get(m, c.esp, 28)?)
        } else {
            load_ss(c, 2, m.u32(0x45dc08)?)
        }
    }
    load_ss(c, 0, m.u32(at(c.ebp, 0x44))?);
    sse(c, 0x0025df5c, AddSs, 0, lane(c, 2))?;
    m.set_u32(at(c.ebp, 0x44), lane(c, 0))?;

    Ok(true)
}
fn crossing(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.xmm[1] = c.xmm[0];
    load_ss(c, 0, m.u32(at(c.esp, 0x20))?);
    c.xmm[2] = c.xmm[0];
    sse(c, 0x0025dfc7, MulSs, 2, lane(c, 0))?;

    if !greater(c, 0x25dfcb, 1, lane(c, 2))? {
        return Ok(false);
    }
    load_ss(c, 3, m.u32(0x45dbd4)?);
    load_ss(c, 0, m.u32(at(c.ebp, 0x0c))?);
    load_ss(c, 1, m.u32(at(c.ebp, 0x10))?);
    load_ss(c, 2, m.u32(at(c.ebp, 0x14))?);
    sse(c, 0x0025dfeb, MulSs, 1, lane(c, 3))?;
    sse(c, 0x0025dfef, MulSs, 0, lane(c, 3))?;
    sse(c, 0x0025dff3, MulSs, 2, lane(c, 3))?;
    c.xmm[3] = c.xmm[2];
    sse(c, 0x0025dffa, MulSs, 3, lane(c, 2))?;
    m.set_u32(at(c.esp, 0x3c), lane(c, 2))?;
    c.xmm[2] = c.xmm[1];
    sse(c, 0x0025e007, MulSs, 2, lane(c, 1))?;
    m.set_u32(at(c.esp, 0x38), lane(c, 1))?;
    c.xmm[1] = c.xmm[0];
    sse(c, 0x0025e014, AddSs, 3, lane(c, 2))?;
    sse(c, 0x0025e018, MulSs, 1, lane(c, 0))?;
    sse(c, 0x0025e01c, AddSs, 3, lane(c, 1))?;

    let significant = greater(c, 0x25e020, 3, m.u32(0x45dbdc)?)?;
    put(m, c.esp, 52, lane(c, 0))?;
    Ok(significant)
}
/// Find the smallest squared distance relative to any avoidance radius.
fn avoidance(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.edx = get(m, c.esi, 112)?;
    logic(c, c.edx);
    if c.edx as i32 <= 0 {
        return Ok(());
    }
    load_ss(c, 6, m.u32(0x45dbc0)?);
    c.ecx = 0;
    c.xmm[5] = c.xmm[6];
    put(m, c.esp, 20, lane(c, 5))?;
    c.eax = logic(c, 0);
    while (c.eax as i32) < c.edx as i32 {
        x87(
            c,
            m,
            0x0025e0a1,
            &[0xdd, 0x05, 0xe0, 0xdb, 0x45, 0x00],
            Some(0x45dbe0),
        )?;

        load_ss(c, 0, m.u32(0x44aed4)?);
        c.eax <<= 4;
        let center = at(c.eax, c.esi);
        x87(
            c,
            m,
            0x0025e0b2,
            &[0xd9, 0x44, 0x30, 0x74],
            Some(at(center, 116)),
        )?;

        for i in 1..=3 {
            load_ss(c, i, get(m, center, 116 + 4 * i as u32)?)
        }
        sse(c, 0x0025e0cb, SubSs, 1, m.u32(c.ebp.wrapping_sub(4))?)?;
        sse(c, 0x0025e0d0, SubSs, 2, m.u32(c.ebp)?)?;
        sse(c, 0x0025e0d5, SubSs, 3, m.u32(at(c.ebp, 4))?)?;

        c.eax = add(c, c.eax, c.esi);
        x87(c, m, 0x0025e0dc, &[0xdf, 0xf1], None)?;
        x87(c, m, 0x0025e0de, &[0xdd, 0xd8], None)?;

        if c.eflags & 0x41 == 0 {
            load_ss(c, 4, m.u32(at(c.eax, 0x74))?);
            c.xmm[0] = c.xmm[3];
            sse(c, 0x0025e0ea, MulSs, 0, lane(c, 3))?;
            c.xmm[3] = c.xmm[2];
            sse(c, 0x0025e0f1, MulSs, 3, lane(c, 2))?;
            c.xmm[2] = c.xmm[1];
            sse(c, 0x0025e0f8, MulSs, 2, lane(c, 1))?;
            sse(c, 0x0025e0fc, AddSs, 0, lane(c, 3))?;
            c.xmm[1] = c.xmm[4];
            sse(c, 0x0025e103, AddSs, 0, lane(c, 2))?;
            sse(c, 0x0025e107, MulSs, 1, lane(c, 4))?;
            sse(c, 0x0025e10b, DivSs, 0, lane(c, 1))?;
        }
        if greater(c, 0x25e10f, 5, lane(c, 0))? {
            c.xmm[5] = c.xmm[0]
        }
        c.ecx = at(c.ecx, 1);
        c.eax = sx(c.ecx as u16);
        cmp(c, c.eax, c.edx)
    }
    put(m, c.esp, 20, lane(c, 5))?;
    let inside = greater(c, 0x25e125, 6, lane(c, 5))?;
    load_ss(c, 0, m.u32(0x45dc00)?);
    if inside {
        x87(
            c,
            m,
            0x0025e132,
            &[0xd9, 0x44, 0x24, 0x14],
            Some(at(c.esp, 20)),
        )?;
        x87(c, m, 0x0025e136, &[0xd9, 0xfa], None)?;
        x87(
            c,
            m,
            0x0025e138,
            &[0xd8, 0x0d, 0x00, 0xdc, 0x45, 0x00],
            Some(0x45dc00),
        )?;
        x87(
            c,
            m,
            0x0025e13e,
            &[0xd9, 0x5c, 0x24, 0x1c],
            Some(at(c.esp, 28)),
        )?;

        load_ss(c, 0, get(m, c.esp, 28)?)
    }
    load_ss(c, 1, m.u32(at(c.ebp, 0x44))?);
    sse(c, 0x0025e14d, AddSs, 1, lane(c, 0))?;
    m.set_u32(at(c.ebp, 0x44), lane(c, 1))?;

    Ok(())
}
fn preferences(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebp = logic(c, NONE);
    test16(c, c.ecx as u16);
    if c.ecx as i16 > 0 {
        c.eax = get(m, c.esp, 80)?;
        load_ss(c, 0, m.u32(0x45dc10)?);
        c.eax = add(c, c.eax, 84);
        c.esi = c.ecx & 0xffff;
        while c.esi != 0 {
            low8(&mut c.ecx, m.u8(c.eax.wrapping_sub(8))?);
            if c.ecx as u8 != 0 {
                c.edx = get(m, c.esp, 72)?;
                low8(&mut c.ecx, get8(m, c.edx, 0x698)?);
                if c.ecx as u8 != 0 {
                    c.ecx = m.u32(c.eax.wrapping_sub(84))?;
                    c.ecx = sx(get16(m, c.ecx, 14)?);
                    c.edx = sx(get16(m, c.edx, 0x69a)?) & c.ecx;
                    if c.edx as u16 == c.ecx as u16 {
                        load_ss(c, 1, m.u32(c.eax)?);
                        sse(c, 0x0025e1b5, AddSs, 1, lane(c, 0))?;
                        m.set_u32(c.eax, lane(c, 1))?;
                    }
                }
                low8(&mut c.ecx, get8(m, c.eax, 6)?);
                if c.ecx as u8 != 0 && get(m, c.ebx, 0x26c)? == NONE {
                    load_ss(c, 1, m.u32(c.eax)?);
                    sse(c, 0x0025e1d0, AddSs, 1, lane(c, 0))?;
                    m.set_u32(c.eax, lane(c, 1))?;
                }
            }
            c.eax = add(c, c.eax, CANDIDATE_STRIDE);
            c.esi = dec(c, c.esi)
        }
    }
    c.edi = get(m, c.esp, 72)?;
    low8(&mut c.eax, get8(m, c.edi, 91)?);
    test8(c, c.eax as u8);
    if c.eax as u8 == 0 {
        return preferred_point(c, m);
    }
    c.eax = get(m, c.ebx, 0x26c)?;
    c.ecx = m.u32(OBJECTS)?;
    c.edx = get(m, c.ecx, 68)?;
    if c.eax == NONE {
        c.eax = get(m, c.ebx, 24)?
    }
    c.eax = logic(c, c.eax & 0xffff) * 3;
    c.ebp = get(m, c.edx, c.eax * 4 + 8)?;
    c.eax = get(m, c.ebx, 24)?;
    c.esi = at(c.esp, 52);
    m.call(c, 0xb9dd0, 0x25e21b)
}
fn facing(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if get16(m, c.esp, 76)? as i16 > 0 {
        c.eax = get(m, c.esp, 80)?;
        c.ecx = get16(m, c.esp, 76)?.into();
        load_ss(c, 6, get(m, c.esp, 60)?);
        load_ss(c, 5, m.u32(0x45dfd8)?);
        c.eax = add(c, c.eax, 20);
        while c.ecx != 0 {
            low8(&mut c.edx, get8(m, c.eax, 56)?);
            test8(c, c.edx as u8);
            if c.edx as u8 != 0 {
                facing_score(c, m)?
            }
            c.eax = add(c, c.eax, CANDIDATE_STRIDE);
            c.ecx = dec(c, c.ecx)
        }
    }
    preferred_point(c, m)
}
/// Project the offset from the unit onto its forward vector. The velocity
/// check only applies when the context hasn't forced directional scoring.
fn facing_score(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    load_ss(c, 2, m.u32(c.eax)?);
    load_ss(c, 1, m.u32(c.eax.wrapping_sub(8))?);
    sse(c, 0x0025e255, SubSs, 1, m.u32(at(c.esp, 0x34))?)?;
    load_ss(c, 0, m.u32(c.eax.wrapping_sub(4))?);
    sse(c, 0x0025e260, SubSs, 0, m.u32(at(c.esp, 0x38))?)?;
    sse(c, 0x0025e266, SubSs, 2, lane(c, 6))?;
    c.xmm[3] = c.xmm[2];
    m.set_u32(at(c.esp, 0x28), lane(c, 1))?;
    sse(c, 0x0025e273, MulSs, 3, lane(c, 2))?;
    m.set_u32(at(c.esp, 0x30), lane(c, 2))?;
    sse(c, 0x0025e27d, MulSs, 1, lane(c, 1))?;
    c.xmm[2] = c.xmm[0];
    sse(c, 0x0025e284, AddSs, 1, lane(c, 3))?;
    sse(c, 0x0025e288, MulSs, 2, lane(c, 0))?;
    sse(c, 0x0025e28c, AddSs, 1, lane(c, 2))?;
    m.set_u32(at(c.esp, 0x48), lane(c, 1))?;

    x87(
        c,
        m,
        0x0025e296,
        &[0xd9, 0x44, 0x24, 0x48],
        Some(at(c.esp, 72)),
    )?;

    put(m, c.esp, 44, lane(c, 0))?;
    x87(c, m, 0x0025e2a0, &[0xd9, 0xe1], None)?;
    x87(
        c,
        m,
        0x0025e2a2,
        &[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00],
        Some(0x45dbdc),
    )?;
    x87(c, m, 0x0025e2a8, &[0xdf, 0xf1], None)?;
    x87(c, m, 0x0025e2aa, &[0xdd, 0xd8], None)?;

    if c.eflags & 0x41 == 0 {
        return Ok(());
    }
    load_ss(c, 0, m.u32(0x45e0c0)?);
    if !greater(c, 0x25e2ba, 0, lane(c, 1))? {
        return Ok(());
    }
    x87(
        c,
        m,
        0x0025e2c3,
        &[0xd9, 0x44, 0x24, 0x30],
        Some(at(c.esp, 48)),
    )?;

    low8(&mut c.edx, get8(m, c.edi, 92)?);
    test8(c, c.edx as u8);
    x87(c, m, 0x0025e2cc, &[0xd8, 0x4d, 0x78], Some(at(c.ebp, 120)))?;
    x87(
        c,
        m,
        0x0025e2cf,
        &[0xd9, 0x44, 0x24, 0x2c],
        Some(at(c.esp, 44)),
    )?;
    x87(c, m, 0x0025e2d3, &[0xd8, 0x4d, 0x74], Some(at(c.ebp, 116)))?;
    x87(c, m, 0x0025e2d6, &[0xde, 0xc1], None)?;
    x87(
        c,
        m,
        0x0025e2d8,
        &[0xd9, 0x44, 0x24, 0x28],
        Some(at(c.esp, 40)),
    )?;
    x87(c, m, 0x0025e2dc, &[0xd8, 0x4d, 0x70], Some(at(c.ebp, 112)))?;
    x87(c, m, 0x0025e2df, &[0xde, 0xc1], None)?;
    x87(
        c,
        m,
        0x0025e2e1,
        &[0xd9, 0x44, 0x24, 0x48],
        Some(at(c.esp, 72)),
    )?;
    x87(c, m, 0x0025e2e5, &[0xd9, 0xfa], None)?;
    x87(c, m, 0x0025e2e7, &[0xd9, 0xc9], None)?;
    x87(c, m, 0x0025e2e9, &[0xd9, 0xc9], None)?;
    x87(c, m, 0x0025e2eb, &[0xde, 0xf9], None)?;
    x87(
        c,
        m,
        0x0025e2ed,
        &[0xd9, 0x5c, 0x24, 0x44],
        Some(at(c.esp, 68)),
    )?;

    load_ss(c, 0, get(m, c.esp, 68)?);
    let moving = if c.edx as u8 != 0 {
        true
    } else {
        load_ss(c, 4, m.u32(at(c.ebp, 0x88))?);
        load_ss(c, 3, m.u32(at(c.ebp, 0x8c))?);
        load_ss(c, 2, m.u32(at(c.ebp, 0x90))?);
        c.xmm[7] = c.xmm[4];
        sse(c, 0x0025e314, MulSs, 7, lane(c, 4))?;
        c.xmm[4] = c.xmm[3];
        sse(c, 0x0025e31b, MulSs, 4, lane(c, 3))?;
        c.xmm[3] = c.xmm[2];
        sse(c, 0x0025e322, AddSs, 7, lane(c, 4))?;
        sse(c, 0x0025e326, MulSs, 3, lane(c, 2))?;
        sse(c, 0x0025e32a, AddSs, 7, lane(c, 3))?;

        greater(c, 0x25e32e, 7, m.u32(0x45e1e0)?)?
    };
    if moving {
        load_ss(c, 2, m.u32(0x45dc90)?);
        if greater(c, 0x25e33f, 2, lane(c, 1))? {
            load_ss(c, 1, m.u32(0x45e22c)?);
            if greater(c, 0x25e34c, 1, lane(c, 0))? {
                let keep = reject(m, c.edi, c.eax.wrapping_sub(20))?;
                low8(&mut c.edx, keep);
                test8(c, keep);
                if keep == 0 {
                    return Ok(());
                }
            }
        }
    }
    load_ss(c, 1, get(m, c.edi, 96)?);
    c.xmm[2] = [0; 16];
    if greater(c, 0x25e36a, 1, 0)? {
        sse(c, 0x25e36f, MulSs, 1, m.u32(0x45dbbc)?)?
    } else {
        load_ss(c, 1, m.u32(0x45dbf0)?)
    }
    if greater(c, 0x25e381, 2, lane(c, 0))? {
        c.xmm[2] = c.xmm[1];
        sse(c, 0x0025e389, MulSs, 2, lane(c, 0))?;
        sse(c, 0x0025e38d, MulSs, 2, m.u32(0x45dbcc)?)?;
        sse(c, 0x0025e395, SubSs, 1, lane(c, 2))?;
    } else if greater(c, 0x25e39b, 0, lane(c, 5))? {
        sse(c, 0x0025e3a0, SubSs, 0, lane(c, 5))?;
        sse(c, 0x0025e3a4, MulSs, 0, m.u32(0x45e278)?)?;
        sse(c, 0x0025e3ac, AddSs, 0, m.u32(0x45dbc0)?)?;
        sse(c, 0x0025e3b4, MulSs, 0, lane(c, 1))?;
        c.xmm[1] = c.xmm[0];
    }
    sse(c, 0x0025e3bb, AddSs, 1, m.u32(at(c.eax, 0x40))?)?;
    m.set_u32(at(c.eax, 0x40), lane(c, 1))?;

    Ok(())
}
fn preferred_point(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low8(&mut c.eax, get8(m, c.edi, 0x692)?);
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        low16(&mut c.ecx, get16(m, c.esp, 76)?);
        test16(c, c.ecx as u16);
        if c.ecx as i16 > 0 {
            c.eax = get(m, c.esp, 80)?;
            c.eax = add(c, c.eax, 84);
            c.ecx &= 0xffff;
            while c.ecx != 0 {
                c.edx = m.u32(c.eax.wrapping_sub(80))?;
                if c.edx == get(m, c.edi, 0x694)? {
                    low8(&mut c.edx, m.u8(c.eax.wrapping_sub(8))?);
                    if c.edx as u8 != 0 {
                        load_ss(c, 0, m.u32(c.eax)?);
                        sse(c, 0x0025e406, AddSs, 0, m.u32(0x45dc00)?)?;
                        m.set_u32(c.eax, lane(c, 0))?;
                    }
                }
                c.eax = add(c, c.eax, CANDIDATE_STRIDE);
                c.ecx = dec(c, c.ecx)
            }
        }
    }
    clump::restore(c, m)?;
    c.esp = add(c, c.esp, 48);
    m.ret(c, 16)
}
