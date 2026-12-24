//! Combat movement scoring for range, squad orders and firing lines.
use super::*;

fn finish(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 36);
    m.ret(c, 16)
}
pub(super) fn evaluate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x25f290 => {
            c.esp = sub(c, c.esp, 36);
            c.ecx = m.u32(ACTORS)?;
            c.edx = get(m, c.ecx, 68)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 44)?;
            c.eax = add(c, actor_offset(c.ebx), c.edx);
            push(c, m, c.edi)?;
            c.edi = get(m, c.esp, 52)?;
            put(m, c.esp, 16, c.eax)?;
            low8(&mut c.eax, get8(m, c.edi, 91)?);
            test8(c, c.eax as u8);
            put8(m, c.esp, 48, 0)?;
            if c.eax as u8 != 0 {
                return finish(c, m);
            }
            low8(&mut c.eax, get8(m, c.edi, 0x618)?);
            test8(c, c.eax as u8);
            load_ss(c, 0, m.u32(0x45dc14)?);
            push(c, m, c.ebp)?;
            low16(&mut c.ebp, get16(m, c.esp, 60)?);
            push(c, m, c.esi)?;
            c.xmm[2] = c.xmm[0];
            if c.eax as u8 != 0 {
                c.esi = c.ebx;
                return m.call(c, 0x1e5240, 0x25f2ec);
            }
        }
        0x25f2ec => {}
        0x25f450 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.edi = get(m, c.esp, 60)?;
                return lines(c, m, pc);
            }
            c.edi = get(m, c.edi, 128)?;
            c.esi = at(c.esp, 56);
            c.edx = at(c.esp, 64);
            c.eax = c.edi;
            c.ecx = c.ebx;
            return m.call(c, 0x1b0710, 0x25f46f);
        }
        0x25f46f => {
            x87(
                c,
                m,
                0x0025f46f,
                &[0xd9, 0x44, 0x24, 0x40],
                Some(at(c.esp, 64)),
            )?;
            x87(c, m, 0x0025f473, &[0xd9, 0xfa], None)?;

            c.esi = at(c.esp, 40);
            c.eax = c.edi;
            x87(
                c,
                m,
                0x0025f47b,
                &[0xd9, 0x5c, 0x24, 0x40],
                Some(at(c.esp, 64)),
            )?;
            x87(
                c,
                m,
                0x0025f47f,
                &[0xd9, 0x44, 0x24, 0x38],
                Some(at(c.esp, 56)),
            )?;
            x87(c, m, 0x0025f483, &[0xd9, 0xfa], None)?;
            x87(
                c,
                m,
                0x0025f485,
                &[0xd9, 0x5c, 0x24, 0x38],
                Some(at(c.esp, 56)),
            )?;

            return m.call(c, 0xb9dd0, 0x25f48e);
        }
        0x25f48e => {
            if c.ebp as i16 > 0 {
                order_distance(c, m)?
            }
            put8(m, c.esp, 56, 1)?;
            c.edi = get(m, c.esp, 60)?;
            return lines(c, m, pc);
        }
        0x25f5e4 | 0x25f641 => return lines(c, m, pc),
        _ => unreachable!(),
    }
    if (pc != 0x25f2ec || weight(c, m)?) && c.ebp as i16 > 0 {
        range(c, m)?
    }
    c.edx = get(m, c.esp, 24)?;
    c.eax = get(m, c.edx, 48)?;
    if c.eax != NONE {
        if squad_order(c, m)? {
            return m.call(c, 0x1df560, 0x25f450);
        }
        c.edi = get(m, c.esp, 60)?
    }
    lines(c, m, pc)
}
fn weight(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    logic(c, c.eax);
    if c.eax == 0 {
        return Ok(true);
    }
    load_ss(c, 1, get(m, c.eax, 12)?);
    sse(c, 0x25f2f5, MulSs, 1, m.u32(0x43ff08)?)?;
    load_ss(c, 3, get(m, c.edi, 0x61c)?);
    if !greater(c, 0x25f305, 3, lane(c, 1))? {
        c.xmm[1] = c.xmm[3];
        if !greater(c, 0x25f30d, 1, get(m, c.eax, 12)?)? {
            return Ok(true);
        }
        sse(c, 0x25f313, SubSs, 1, get(m, c.eax, 12)?)?;
        sse(c, 0x25f318, MulSs, 1, get(m, c.eax, 12)?)?;
        sse(c, 0x25f31d, MulSs, 1, m.u32(0x45dc0c)?)?;
        load_ss(c, 2, m.u32(0x45dbc0)?);
        sse(c, 0x25f32d, SubSs, 2, lane(c, 1))?;
        sse(c, 0x25f331, MulSs, 2, lane(c, 0))?;
        if greater(c, 0x25f335, 2, m.u32(0x45dc10)?)? {
            return greater(c, 0x25f348, 2, m.u32(0x45dbd8)?);
        }
    }
    load_ss(c, 2, m.u32(0x45dc10)?);
    Ok(true)
}
fn range(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = get(m, c.esp, 68)?;
    load_ss(c, 4, m.u32(0x45dbc0)?);
    c.xmm[3] = [0; 16];
    c.eax = add(c, c.eax, 24);
    c.ecx = c.ebp & 0xffff;
    while c.ecx != 0 {
        low8(&mut c.edx, get8(m, c.eax, 52)?);
        test8(c, c.edx as u8);
        if c.edx as u8 != 0 {
            load_ss(c, 0, get(m, c.edi, 24)?);
            if greater(c, 0x25f37c, 0, m.u32(c.eax)?)? {
                load_ss(c, 1, m.u32(c.eax)?);
                sse(c, 0x25f385, DivSs, 1, lane(c, 0))?;
                c.xmm[0] = c.xmm[4];
                sse(c, 0x25f38c, SubSs, 0, lane(c, 1))?;
                if greater(c, 0x25f390, 3, lane(c, 0))? {
                    c.xmm[0] = c.xmm[3]
                }
                sse(c, 0x25f398, MulSs, 0, lane(c, 2))?;
                sse(c, 0x25f39c, AddSs, 0, get(m, c.eax, 60)?)?;
                put(m, c.eax, 60, lane(c, 0))?
            }
        }
        c.eax = add(c, c.eax, CANDIDATE_STRIDE);
        c.ecx = dec(c, c.ecx)
    }
    Ok(())
}
fn squad_order(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.ecx = m.u32(0x51e9d8)?;
    c.edx = get(m, c.ecx, 68)?;
    c.eax = add(c, (c.eax & 0xffff) * 0x98, c.edx);
    c.edi = c.eax;
    low16(&mut c.eax, get16(m, c.edi, 42)?);
    if c.eax as u16 == 0xffff {
        return Ok(false);
    }
    c.edx = m.u32(0x4e0350)?;
    c.esi = get(m, c.edx, 0x244)?;
    c.eax = add(c, sx(c.eax as u16).wrapping_mul(124), c.esi);
    if c.eax == 0 {
        return Ok(false);
    }
    c.ecx = get(m, c.eax, 36)?;
    if c.ecx & 16 == 0 && (c.ecx & 32 == 0 || get16(m, c.eax, 78)? == 0xffff) {
        return Ok(false);
    }
    c.eax = get(m, c.edi, 128)?;
    if c.eax == NONE {
        return Ok(false);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = get(m, c.ecx, 68)?;
    c.eax = logic(c, c.eax & 0xffff) * 3;
    c.eax = get(m, c.edx, c.eax * 4 + 8)?;
    low16(&mut c.esi, get16(m, c.eax, 0x138)?);
    c.eax = get(m, c.esp, 24)?;
    low16(&mut c.ecx, get16(m, c.eax, 36)?);
    Ok(true)
}
fn order_distance(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = get(m, c.esp, 68)?;
    load_ss(c, 2, get(m, c.esp, 64)?);
    load_ss(c, 3, get(m, c.esp, 56)?);
    c.eax = add(c, c.eax, 20);
    c.ecx = c.ebp & 0xffff;
    while c.ecx != 0 {
        low8(&mut c.edx, get8(m, c.eax, 56)?);
        test8(c, c.edx as u8);
        if c.edx as u8 != 0 {
            x87(
                c,
                m,
                0x0025f4b7,
                &[0xd9, 0x40, 0xf8],
                Some(c.eax.wrapping_sub(8)),
            )?;

            load_ss(c, 4, m.u32(0x45dc14)?);
            x87(
                c,
                m,
                0x0025f4c2,
                &[0xd8, 0x64, 0x24, 0x28],
                Some(at(c.esp, 40)),
            )?;

            c.xmm[0] = c.xmm[4];
            x87(
                c,
                m,
                0x0025f4c9,
                &[0xd9, 0x40, 0xfc],
                Some(c.eax.wrapping_sub(4)),
            )?;
            x87(
                c,
                m,
                0x0025f4cc,
                &[0xd8, 0x64, 0x24, 0x2c],
                Some(at(c.esp, 44)),
            )?;
            x87(c, m, 0x0025f4d0, &[0xd9, 0x00], Some(c.eax))?;
            x87(
                c,
                m,
                0x0025f4d2,
                &[0xd8, 0x64, 0x24, 0x30],
                Some(at(c.esp, 48)),
            )?;
            x87(c, m, 0x0025f4d6, &[0xd9, 0xc0], None)?;
            x87(c, m, 0x0025f4d8, &[0xd8, 0xc9], None)?;
            x87(c, m, 0x0025f4da, &[0xd9, 0xc2], None)?;
            x87(c, m, 0x0025f4dc, &[0xd8, 0xcb], None)?;
            x87(c, m, 0x0025f4de, &[0xde, 0xc1], None)?;
            x87(c, m, 0x0025f4e0, &[0xd9, 0xc3], None)?;
            x87(c, m, 0x0025f4e2, &[0xd8, 0xcc], None)?;
            x87(c, m, 0x0025f4e4, &[0xde, 0xc1], None)?;
            x87(c, m, 0x0025f4e6, &[0xd9, 0xfa], None)?;
            x87(c, m, 0x0025f4e8, &[0xdd, 0xdb], None)?;
            x87(c, m, 0x0025f4ea, &[0xdd, 0xd8], None)?;
            x87(c, m, 0x0025f4ec, &[0xdd, 0xd8], None)?;
            x87(
                c,
                m,
                0x0025f4ee,
                &[0xd9, 0x54, 0x24, 0x38],
                Some(at(c.esp, 56)),
            )?;
            x87(
                c,
                m,
                0x0025f4f2,
                &[0xd9, 0x44, 0x24, 0x40],
                Some(at(c.esp, 64)),
            )?;
            x87(c, m, 0x0025f4f6, &[0xdf, 0xf1], None)?;
            x87(c, m, 0x0025f4f8, &[0xdd, 0xd8], None)?;

            if c.eflags & 0x41 != 0 {
                load_ss(c, 1, get(m, c.esp, 56)?);
                if greater(c, 0x25f502, 3, lane(c, 1))? {
                    c.xmm[0] = c.xmm[3];
                    sse(c, 0x25f50a, SubSs, 0, lane(c, 2))?;
                    sse(c, 0x25f50e, SubSs, 1, lane(c, 2))?;
                    sse(c, 0x25f512, DivSs, 1, lane(c, 0))?;
                    load_ss(c, 0, m.u32(0x45dbc0)?);
                    sse(c, 0x25f51e, SubSs, 0, lane(c, 1))?;
                    sse(c, 0x25f522, MulSs, 0, lane(c, 4))?
                }
            }
            sse(c, 0x25f526, AddSs, 0, get(m, c.eax, 64)?)?;
            put(m, c.eax, 64, lane(c, 0))?
        }
        c.eax = add(c, c.eax, CANDIDATE_STRIDE);
        c.ecx = dec(c, c.ecx)
    }
    Ok(())
}

fn update_max(c: &CpuAbi, m: &mut Guest, offset: u32) -> Fault {
    if get16(m, c.esp, offset)? as i16 <= c.eax as i16 {
        put(m, c.esp, offset, c.eax)?
    }
    Ok(())
}
/// The first two line types use separate maximum classifications. A second
/// query can test a different approach direction when the first one missed.
fn lines(c: &mut CpuAbi, m: &mut Guest, pc: u32) -> Step {
    let mut resumed = matches!(pc, 0x25f5e4 | 0x25f641);
    if resumed {
        if pc == 0x25f5e4 {
            load_ss(c, 0, get(m, c.esp, 32)?);
            load_ss(c, 1, get(m, c.esp, 64)?);
            if greater(c, 0x25f5f0, 1, lane(c, 0))? {
                put(m, c.esp, 64, lane(c, 0))?
            }
            let kind = get16(m, c.ebp, 0x27c)?;
            low16(&mut c.ebp, kind);
            match kind {
                0 => update_max(c, m, 16)?,
                1 => update_max(c, m, 68)?,
                _ => {}
            }
            if c.eax as u16 == 0 {
                c.ecx = get(m, c.esp, 60)?;
                low8(&mut c.eax, get8(m, c.ecx, 85)?);
                if c.eax as u8 != 0 {
                    push(c, m, 0)?;
                    c.edi = at(c.edx, 52);
                    c.ecx = logic(c, 0);
                    return m.call(c, 0x267a80, 0x25f641);
                }
            }
        } else {
            update_max(c, m, 20)?
        }
        load_ss(c, 1, get(m, c.esp, 64)?);
        c.edi = get(m, c.esp, 60)?;
        c.ecx = get(m, c.esp, 28)?;
        c.ebx = at(c.ebx, 1)
    } else {
        c.ebx = logic(c, 0);
        if get16(m, c.edi, 0x276)? as i16 <= 0 || c.ebp as i16 <= 0 {
            return done(c, m);
        }
        c.ecx = get(m, c.esp, 68)?;
        c.edx = c.ebp & 0xffff;
        c.ecx = add(c, c.ecx, 84);
        put(m, c.esp, 28, c.ecx)?;
        put(m, c.esp, 36, c.edx)?
    }
    loop {
        if !resumed {
            low8(&mut c.eax, m.u8(c.ecx.wrapping_sub(8))?);
            test8(c, c.eax as u8);
            c.edx = c.ecx.wrapping_sub(72);
            for off in [68, 16, 20] {
                put(m, c.esp, off, c.ebx)?
            }
        }
        if resumed || c.eax as u8 != 0 {
            if !resumed {
                load_ss(c, 1, m.u32(0x44aed4)?);
                put(m, c.esp, 64, lane(c, 1))?
            }
            while (c.ebx as i16) < get16(m, c.edi, 0x274)? as i16 {
                c.xmm[0] = [0; 16];
                c.eax = sx(c.ebx as u16).wrapping_mul(28);
                c.ebp = at(c.eax, c.edi);
                low16(&mut c.eax, get16(m, c.ebp, 0x27c)?);
                test16(c, c.eax as u16);
                put(m, c.esp, 32, 0)?;
                if c.eax as u16 == 1 {
                    cmp16(c, 1, 1)
                }
                if c.eax as u16 <= 1 {
                    c.esi = at(c.ebp, 0x280);
                    push(c, m, 0)?;
                    c.edi = at(c.ebp, 0x28c);
                    c.ecx = at(c.esp, 36);
                    return m.call(c, 0x267a80, 0x25f5e4);
                }
                c.ebx = at(c.ebx, 1)
            }
            line_score(c, m)?;
        }
        resumed = false;
        c.eax = get(m, c.esp, 36)?;
        c.ecx = add(c, c.ecx, CANDIDATE_STRIDE);
        c.eax = dec(c, c.eax);
        put(m, c.esp, 28, c.ecx)?;
        put(m, c.esp, 36, c.eax)?;
        if c.eax == 0 {
            return done(c, m);
        }
    }
}
fn done(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    finish(c, m)
}
fn line_score(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = get(m, c.esp, 68)?;
    if c.eax as i16 >= 2 {
        c.xmm[0] = [0; 16]
    } else if c.eax as i16 >= 1 {
        load_ss(c, 0, m.u32(0x43ff08)?)
    } else {
        c.eax = get(m, c.esp, 16)?;
        if c.eax as i16 >= 2 {
            load_ss(c, 0, m.u32(0x45dc10)?)
        } else {
            load_ss(c, 0, m.u32(0x45e180)?);
            if (c.eax as i16) < 1 {
                load_ss(c, 0, m.u32(0x45dc00)?)
            }
        }
    }
    c.eax = get(m, c.esp, 20)?;
    sse(c, 0x25f6b9, AddSs, 0, m.u32(c.ecx)?)?;
    c.xmm[2] = c.xmm[0];
    m.set_u32(c.ecx, lane(c, 0))?;
    if c.eax as i16 >= 2 {
        c.xmm[0] = [0; 16]
    } else {
        load_ss(c, 0, m.u32(0x45dbd4)?);
        if (c.eax as i16) < 1 {
            load_ss(c, 0, m.u32(0x45dbfc)?)
        }
    }
    low8(&mut c.eax, get8(m, c.esp, 56)?);
    test8(c, c.eax as u8);
    sse(c, 0x25f6e7, AddSs, 2, lane(c, 0))?;
    m.set_u32(c.ecx, lane(c, 2))?;
    c.ebx = 0;
    if c.eax as u8 != 0 {
        return Ok(());
    }
    // Inherit the first available actor definition along the parent chain.
    c.edx = get(m, c.esp, 24)?;
    c.eax = get(m, c.edx, 84)?;
    while c.eax != NONE {
        c.edx = m.u32(0x4e3b44)?;
        c.eax = get(m, c.edx, (c.eax & 0xffff) * 16 + 8)?;
        if get(m, c.eax, 92)? as i32 > 0 {
            c.eax = get(m, c.eax, 96)?;
            if c.eax == 0 || m.u8(c.eax)? & 4 == 0 {
                return Ok(());
            }
            load_ss(c, 0, m.u32(0x45dbf8)?);
            if greater(c, 0x25f745, 0, lane(c, 1))? {
                load_ss(c, 4, m.u32(0x45dbd4)?);
                let fade = greater(c, 0x25f752, 1, lane(c, 4))?;
                load_ss(c, 3, m.u32(0x45dc00)?);
                c.xmm[0] = c.xmm[3];
                if fade {
                    load_ss(c, 0, m.u32(0x45dbc0)?);
                    sse(c, 0x25f76a, SubSs, 1, lane(c, 4))?;
                    sse(c, 0x25f76e, MulSs, 1, m.u32(0x45dcf0)?)?;
                    sse(c, 0x25f776, SubSs, 0, lane(c, 1))?;
                    sse(c, 0x25f77a, MulSs, 0, lane(c, 3))?
                }
                sse(c, 0x25f77e, AddSs, 2, lane(c, 0))?;
                m.set_u32(c.ecx, lane(c, 2))?
            }
            break;
        }
        c.eax = get(m, c.eax, 8)?
    }
    Ok(())
}
