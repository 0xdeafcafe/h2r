//! Resolve the best available weapon range, then score attack positions.
use super::*;

fn finish(c: &mut CpuAbi, m: &Guest) -> Step {
    clump::restore(c, m)?;
    c.esp = add(c, c.esp, 28);
    m.ret(c, 16)
}
fn next_weapon(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = at(c.esp, 20);
    m.call(c, 0xd0690, 0x25efa2)
}
pub(super) fn evaluate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x25eea0 => {
            c.esp = sub(c, c.esp, 28);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 40)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.eax = c.ebp;
            c.esi = logic(c, 0);
            return m.call(c, 0x1e1f20, 0x25eeb4);
        }
        0x25eeb4 | 0x25eed8 => {
            if pc == 0x25eeb4 {
                cmp(c, c.eax, NONE);
                c.edi = m.u32(OBJECTS)?;
                if c.eax != NONE {
                    c.ecx = get(m, c.edi, 68)?;
                    c.eax = logic(c, c.eax & 0xffff) * 3;
                    c.edx = get(m, c.ecx, c.eax * 4 + 8)?;
                    c.eax = m.u32(c.edx)?;
                    push(c, m, c.eax)?;
                    c.ecx = c.ebp;
                    return m.call(c, 0x1e5280, 0x25eed8);
                }
            } else {
                c.esi = c.eax
            }
            logic(c, c.esi);
            c.ebx = c.esi;
            put(m, c.esp, 48, c.ebx)?;
            if c.esi == 0 {
                c.ecx = m.u32(ACTORS)?;
                c.edx = get(m, c.ecx, 68)?;
                c.eax = add(c, actor_offset(c.ebp), c.edx);
                c.eax = get(m, c.eax, 0x26c)?;
                cmp(c, c.eax, NONE);
                if c.eax == NONE {
                    return finish(c, m);
                }
                c.ebx = at(c.esp, 20);
                return m.call(c, 0xd0620, 0x25ef18);
            }
        }
        0x25ef18 => {
            c.edx = c.ebx;
            return m.call(c, 0xd0690, 0x25ef1f);
        }
        0x25ef1f | 0x25efa2 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.ebx = get(m, c.esp, 36)?;
                c.edx = (c.ebx & 0xffff) * 3;
                c.eax = get(m, c.edi, 68)?;
                c.esi = get(m, c.eax, c.edx * 4 + 8)?;
                low8(&mut c.eax, get8(m, c.esi, 0xaa)?);
                test8(c, c.eax as u8);
                return if c.eax as u8 == 0 {
                    m.call(c, 0xe5280, 0x25ef54)
                } else {
                    next_weapon(c, m)
                };
            }
            if pc == 0x25ef1f {
                return finish(c, m);
            }
            c.eax = get(m, c.esp, 48)?;
            logic(c, c.eax);
            if c.eax == 0 {
                return finish(c, m);
            }
            c.ebx = c.eax
        }
        0x25ef54 => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                return next_weapon(c, m);
            }
            c.edx = get(m, c.edi, 68)?;
            c.esi = get(m, c.esi, 0x12c)?;
            c.ecx = (c.eax & 0xffff) * 3;
            c.eax = get(m, c.edx, c.ecx * 4 + 8)?;
            c.eax = m.u32(c.eax)?;
            cmp(c, c.esi, NONE);
            c.ecx = if c.esi == NONE { c.ebp } else { c.esi };
            return call(c, m, &[c.eax], 0x1e5280, 0x25ef7e);
        }
        0x25ef7e => {
            logic(c, c.eax);
            if c.eax != 0 {
                c.ecx = get(m, c.esp, 48)?;
                logic(c, c.ecx);
                let better = if c.ecx == 0 {
                    true
                } else {
                    load_ss(c, 0, get(m, c.ecx, 12)?);
                    greater(c, 0x25ef8f, 0, get(m, c.eax, 12)?)?
                };
                if better {
                    put(m, c.esp, 48, c.eax)?
                }
            }
            return next_weapon(c, m);
        }
        0x25efbb => return score(c, m),
        _ => unreachable!(),
    }
    c.ecx = c.ebp;
    m.call(c, 0x272a00, 0x25efbb)
}
fn range(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Fault {
    load_ss(c, 0, get(m, c.ebx, offset + 4)?);
    put(m, c.esp, 16, lane(c, 0))?;
    load_ss(c, 0, get(m, c.ebx, offset)?);
    put(m, c.esp, 48, lane(c, 0))
}
fn score(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.eax);
    range(c, m, 20)?;
    if c.eax != 0 {
        low8(&mut c.ecx, get8(m, c.eax, 49)?);
        test8(c, c.ecx as u8);
        let mode = if c.ecx as i8 > 0 {
            u32::from(c.ecx as u8) - 1
        } else {
            sx(get16(m, c.eax, 36)?)
        };
        c.eax = dec(c, mode);
        if c.eax == 0 {
            range(c, m, 36)?
        } else {
            c.eax = dec(c, c.eax);
            if c.eax == 0 {
                range(c, m, 44)?
            }
        }
    }
    low16(&mut c.eax, get16(m, c.esp, 56)?);
    test16(c, c.eax as u16);
    if c.eax as i16 <= 0 {
        return finish(c, m);
    }
    c.ecx = get(m, c.esp, 60)?;
    c.esi = get(m, c.esp, 52)?;
    c.xmm[7] = [0; 16];
    load_ss(c, 3, get(m, c.esp, 16)?);
    load_ss(c, 2, get(m, c.esp, 48)?);
    c.ecx = add(c, c.ecx, 84);
    c.edi = c.eax & 0xffff;
    c.ebp = 2;
    while c.edi != 0 {
        low8(&mut c.eax, m.u8(c.ecx.wrapping_sub(8))?);
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            low8(&mut c.eax, get8(m, c.esi, 0x618)?);
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                target_distance(c, m)?
            }
            if get16(m, c.esi, 0x278)? as i16 > 0 {
                line_distance(c, m)?
            }
        }
        c.ecx = add(c, c.ecx, CANDIDATE_STRIDE);
        c.edi = dec(c, c.edi)
    }
    finish(c, m)
}
fn target_distance(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    x87(
        c,
        m,
        0x0025f069,
        &[0xd9, 0x41, 0xdc],
        Some(c.ecx.wrapping_sub(36)),
    )?;

    load_ss(c, 0, get(m, c.ebx, 12)?);
    let positive = greater(c, 0x25f071, 0, 0)?;
    x87(c, m, 0x0025f074, &[0xd9, 0xfa], None)?;
    x87(
        c,
        m,
        0x0025f076,
        &[0xd9, 0x5c, 0x24, 0x3c],
        Some(at(c.esp, 60)),
    )?;

    load_ss(c, 1, get(m, c.esp, 60)?);
    if positive {
        sse(c, 0x25f082, MulSs, 0, m.u32(0x44ae88)?)?;
        if greater(c, 0x25f08a, 0, lane(c, 1))? {
            load_ss(c, 0, m.u32(0x45dc00)?)
        } else {
            sse(c, 0x25f099, DivSs, 0, lane(c, 1))?;
            sse(c, 0x25f09d, MulSs, 0, m.u32(0x45dc00)?)?
        }
        load_ss(c, 4, m.u32(c.ecx)?);
        sse(c, 0x25f0a9, AddSs, 4, lane(c, 0))?;
        m.set_u32(c.ecx, lane(c, 4))?
    }
    if greater(c, 0x25f0b1, 3, 0)? && greater(c, 0x25f0b6, 3, lane(c, 1))? {
        if !greater(c, 0x25f0bb, 2, get(m, c.esi, 0x678)?)? {
            load_ss(c, 0, get(m, c.esi, 0x678)?);
            put(m, c.esp, 48, lane(c, 0))?
        }
        load_ss(c, 2, get(m, c.esp, 48)?);
        let lower = greater(c, 0x25f0d8, 2, 0)?;
        c.xmm[0] = c.xmm[3];
        sse(c, 0x25f0de, SubSs, 0, lane(c, 1))?;
        if lower {
            sse(c, 0x25f0e4, SubSs, 1, lane(c, 2))?;
            if greater(c, 0x25f0e8, 0, lane(c, 1))? {
                c.xmm[0] = c.xmm[1]
            }
        }
        let cap = greater(c, 0x25f0f0, 0, m.u32(0x45dc0c)?)?;
        c.xmm[1] = c.xmm[7];
        if cap {
            load_ss(c, 1, m.u32(0x45dc00)?)
        } else if greater(c, 0x25f106, 0, 0)? {
            sse(c, 0x25f10b, MulSs, 0, m.u32(0x45dbbc)?)?;
            sse(c, 0x25f113, MulSs, 0, m.u32(0x45dc00)?)?;
            c.xmm[1] = c.xmm[0]
        }
        load_ss(c, 0, m.u32(c.ecx)?);
        sse(c, 0x25f122, AddSs, 0, lane(c, 1))?;
        m.set_u32(c.ecx, lane(c, 0))?
    }
    c.edx = m.u32(c.ecx.wrapping_sub(84))?;
    low16(&mut c.eax, get16(m, c.edx, 12)?);
    if c.eax as u16 == get16(m, c.esi, 0x65c)? {
        load_ss(c, 0, m.u32(c.ecx)?);
        sse(c, 0x25f13e, AddSs, 0, m.u32(0x45dc08)?)?;
        m.set_u32(c.ecx, lane(c, 0))?
    }
    Ok(())
}
/// Minimum distance to the forward half of a type-2 firing line.
fn line_distance(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    low16(&mut c.edx, get16(m, c.esi, 0x274)?);
    test16(c, c.edx as u16);
    load_ss(c, 6, m.u32(0x44aed4)?);
    put(m, c.esp, 56, lane(c, 6))?;
    if c.edx as i16 > 0 {
        c.eax = at(c.esi, 0x290);
        c.edx &= 0xffff;
        while c.edx != 0 {
            if get16(m, c.eax.wrapping_sub(20), 0)? == 2 {
                project(c, m)?
            }
            c.eax = add(c, c.eax, 28);
            c.edx = dec(c, c.edx)
        }
        load_ss(c, 3, get(m, c.esp, 16)?);
        load_ss(c, 2, get(m, c.esp, 48)?);
        put(m, c.esp, 56, lane(c, 6))?
    }
    load_ss(c, 1, m.u32(0x45e184)?);
    let near = greater(c, 0x25f240, 1, lane(c, 6))?;
    load_ss(c, 0, m.u32(0x45dbfc)?);
    if near {
        x87(
            c,
            m,
            0x0025f24d,
            &[0xd9, 0x44, 0x24, 0x38],
            Some(at(c.esp, 56)),
        )?;
        x87(c, m, 0x0025f251, &[0xd9, 0xfa], None)?;
        x87(
            c,
            m,
            0x0025f253,
            &[0xd8, 0x0d, 0x20, 0xdc, 0x45, 0x00],
            Some(0x45dc20),
        )?;
        x87(
            c,
            m,
            0x0025f259,
            &[0xd9, 0x5c, 0x24, 0x3c],
            Some(at(c.esp, 60)),
        )?;

        load_ss(c, 0, get(m, c.esp, 60)?)
    }
    load_ss(c, 1, m.u32(c.ecx)?);
    sse(c, 0x25f267, AddSs, 1, lane(c, 0))?;
    m.set_u32(c.ecx, lane(c, 1))
}
fn project(c: &mut CpuAbi, m: &Guest) -> Fault {
    let point = c.ecx.wrapping_sub(72);
    let origin = c.eax.wrapping_sub(16);
    load_ss(c, 1, m.u32(point)?);
    load_ss(c, 5, get(m, point, 8)?);
    sse(c, 0x25f194, SubSs, 1, m.u32(origin)?)?;
    sse(c, 0x25f199, SubSs, 5, get(m, origin, 8)?)?;
    load_ss(c, 0, get(m, c.eax, 4)?);
    load_ss(c, 2, get(m, origin, 12)?);
    load_ss(c, 4, get(m, point, 4)?);
    sse(c, 0x25f1ad, SubSs, 4, get(m, origin, 4)?)?;
    sse(c, 0x25f1b2, MulSs, 2, lane(c, 1))?;
    sse(c, 0x25f1b6, MulSs, 0, lane(c, 5))?;
    sse(c, 0x25f1ba, AddSs, 0, lane(c, 2))?;
    c.xmm[2] = c.xmm[4];
    sse(c, 0x25f1c1, MulSs, 2, m.u32(c.eax)?)?;
    sse(c, 0x25f1c5, AddSs, 0, lane(c, 2))?;
    if !greater(c, 0x25f1c9, 0, 0)? {
        return Ok(());
    }
    load_ss(c, 3, get(m, origin, 12)?);
    c.xmm[2] = c.xmm[7];
    sse(c, 0x25f1d6, SubSs, 2, lane(c, 0))?;
    sse(c, 0x25f1da, MulSs, 3, lane(c, 2))?;
    sse(c, 0x25f1de, AddSs, 3, lane(c, 1))?;
    load_ss(c, 1, get(m, c.eax, 4)?);
    sse(c, 0x25f1e7, MulSs, 1, lane(c, 2))?;
    c.xmm[0] = c.xmm[2];
    sse(c, 0x25f1ee, MulSs, 0, m.u32(c.eax)?)?;
    sse(c, 0x25f1f2, AddSs, 0, lane(c, 4))?;
    c.xmm[2] = c.xmm[0];
    sse(c, 0x25f1f9, AddSs, 1, lane(c, 5))?;
    sse(c, 0x25f1fd, MulSs, 2, lane(c, 0))?;
    sse(c, 0x25f201, MulSs, 1, lane(c, 1))?;
    c.xmm[0] = c.xmm[3];
    sse(c, 0x25f208, AddSs, 1, lane(c, 2))?;
    sse(c, 0x25f20c, MulSs, 0, lane(c, 3))?;
    sse(c, 0x25f210, AddSs, 1, lane(c, 0))?;
    if greater(c, 0x25f214, 6, lane(c, 1))? {
        c.xmm[6] = c.xmm[1]
    }
    Ok(())
}
