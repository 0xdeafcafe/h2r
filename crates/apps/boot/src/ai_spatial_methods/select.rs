//! Run the two distance passes, rank the candidate indices and publish a
//! selected point and its path. Every external evaluator is a guest call.
use super::*;

const ACTOR_ID: u32 = 0x8b4;
const POINTS: u32 = 0x8bc;
const COUNT: u32 = 0x8c0;
const OUTPUT: u32 = 0x8c4;
const OWNER: u32 = 0x8c8;
const PATH: u32 = 0x8cc;
const VALID: u32 = 0x8d0;

pub(super) fn select(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x260670 => begin(c, m),
        0x260769 => {
            c.ebx = add(c, c.ebx, CANDIDATE_STRIDE);
            c.esi = dec(c, c.esi);
            if c.esi != 0 {
                flying(c, m)
            } else {
                directions(c, m)
            }
        }
        0x26079c => {
            load_ss(c, 1, get(m, c.eax, 4)?);
            low8(&mut c.eax, get8(m, c.esi, 0x3e4)?);
            put8(m, c.esp, 72, c.eax as u8)?;
            c.eax = NONE;
            put(m, c.esp, 76, NONE)?;
            put(m, c.esp, 80, NONE)?;
            push(c, m, c.ebx)?;
            c.eax = at(c.ebp, 0x650);
            c.ecx = at(c.esp, 72);
            put(m, c.esp, 72, lane(c, 1))?;
            put(m, c.esp, 148, lane(c, 0))?;
            m.call(c, 0x270590, 0x2607d7)
        }
        0x2607d7 => {
            c.ecx = get(m, c.esp, ACTOR_ID)?;
            load_ss(c, 0, m.u32(0x45dc08)?);
            push(c, m, c.ecx)?;
            c.edi = at(c.esp, 152);
            put8(m, c.esp, 141, 1)?;
            put(m, c.esp, 144, lane(c, 0))?;
            m.call(c, 0x1f9240, 0x260804)
        }
        0x260804 => m.call(c, 0x1caae0, 0x260809),
        0x260809 | 0x260b0a => {
            if pc == 0x260b0a {
                c.eax = get(m, c.esp, PATH)?
            }
            push(c, m, 0)?;
            c.edx = at(c.esp, 72);
            push(c, m, c.edx)?;
            c.ebx = c.edi;
            c.ecx = logic(c, 0);
            let resume = if pc == 0x260809 {
                c.esi = c.eax;
                0x26081b
            } else {
                0x260b21
            };
            m.call(c, 0x271300, resume)
        }
        0x26081b => m.call(c, 0x2715a0, 0x260820),
        0x260820 | 0x260865 | 0x260889 => target_paths(pc, c, m),
        0x26089e => directions(c, m),
        0x26090d => {
            c.edi = add(c, c.edi, CANDIDATE_STRIDE);
            c.ebx = dec(c, c.ebx);
            if c.ebx != 0 {
                normalize(c, m)
            } else {
                directions(c, m)
            }
        }
        0x260a02 => path_parameters(c, m),
        0x260b21 => m.call(c, 0x2715a0, 0x260b26),
        0x260b26 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                c.eax = get(m, c.esp, VALID)?;
                m.set_u8(c.eax, 1)?
            }
            actor_paths(c, m, false)
        }
        0x260c6e => actor_paths(c, m, true),
        0x260f3d => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                finish(c, m)
            } else {
                publish(c, m)
            }
        }
        0x260f68 => sort(c, m),
        0x260fb1 | 0x260fe8 => baseline(pc, c, m),
        0x261073 => score(c, m),
        0x261088 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                load_ss(c, 0, get(m, c.ebx, 84)?);
                if greater(c, 0x261091, 0, get(m, c.esp, 40)?)? {
                    put(m, c.esp, 28, c.esi)?;
                    put(m, c.esp, 40, lane(c, 0))?
                }
            }
            c.eax = at(get(m, c.esp, 16)?, 1);
            let count = get16(m, c.esp, COUNT)?;
            cmp16(c, c.eax as u16, count);
            put(m, c.esp, 16, c.eax)?;
            if (c.eax as i16) < count as i16 {
                rank(c, m)
            } else {
                publish(c, m)
            }
        }
        0x26112e => lookup(c, m),
        0x2611bd => publish_path(c, m),
        _ => unreachable!(),
    }
}
fn clear_choices(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    put16(m, c.eax, 0x3fe, 3)?;
    c.eax = add(c, c.eax, 0x402);
    c.ecx = 4;
    while c.ecx != 0 {
        c.edx = m.u32(0x470fa0)?;
        m.set_u32(c.eax, c.edx)?;
        c.eax = add(c, c.eax, 6);
        c.ecx = dec(c, c.ecx)
    }
    Ok(())
}
fn begin(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x8a0);
    c.ecx = get(m, c.esp, 0x8a4)?;
    c.edx = m.u32(ACTORS)?;
    c.eax = get(m, c.edx, 68)?;
    c.xmm[0] = [0; 16];
    c.ecx = actor_offset(c.ecx);
    c.eax = add(c, c.eax, c.ecx);
    put(m, c.esp, 16, c.eax)?;
    c.eax = m.u32(0x470fa0)?;
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.esp, 0x8ac)?;
    put(m, c.esp, 12, c.eax)?;
    c.eax = get(m, c.esp, 0x8c4)?;
    push(c, m, c.esi)?;
    c.esi = get(m, c.esp, 0x8b8)?;
    test16(c, c.esi as u16);
    m.set_u8(c.eax, 0)?;
    c.eax = m.u32(AI)?;
    put(m, c.esp, 28, c.ecx)?;
    put8(m, c.esp, 14, 0)?;
    put8(m, c.esp, 15, 0)?;
    put(m, c.esp, 20, NONE)?;
    put(m, c.esp, 32, 0)?;
    put8(m, c.eax, 3, 1)?;
    if c.esi as u16 == 0 {
        c.eax = get(m, c.edx, 68)?;
        c.eax = add(c, c.eax, c.ecx);
        clear_choices(c, m)?;
        c.eax = m.u32(0x470fa0)?;
        return leave(c, m);
    }
    low8(&mut c.eax, get8(m, c.ebp, 0x618)?);
    test8(c, c.eax as u8);
    push(c, m, c.ebx)?;
    push(c, m, c.edi)?;
    if c.eax as u8 != 0 && flag(c, m, c.ebp, 83)? {
        if flag(c, m, c.ebp, 86)? {
            test16(c, c.esi as u16);
            if c.esi as i16 > 0 {
                c.ebx = get(m, c.esp, POINTS)?;
                c.esi = get16(m, c.esp, COUNT)?.into();
                return flying(c, m);
            }
        } else {
            c.ebx = get(m, c.ebp, 0x64c)?;
            cmp(c, c.ebx, NONE);
            if c.ebx != NONE {
                c.esi = get(m, c.esp, 32)?;
                c.eax = logic(c, 0);
                c.ecx = 20;
                c.edi = at(c.esp, 68);
                while c.ecx != 0 {
                    m.set_u32(c.edi, 0)?;
                    c.edi = at(c.edi, stride(c));
                    c.ecx -= 1
                }
                c.ecx = get(m, c.esi, 84)?;
                return m.call(c, 0x1e4a50, 0x26079c);
            }
        }
    } else if flag(c, m, c.ebp, 84)? {
        let count = get16(m, c.esp, COUNT)?;
        cmp16(c, count, 0);
        if count as i16 > 0 {
            c.edi = get(m, c.esp, POINTS)?;
            c.ebx = get16(m, c.esp, COUNT)?.into();
            c.edi = add(c, c.edi, 56);
            return normalize(c, m);
        }
    }
    directions(c, m)
}
fn flag(c: &mut CpuAbi, m: &Guest, base: u32, off: u32) -> Result<bool, GuestFault> {
    let value = get8(m, base, off)?;
    low8(&mut c.eax, value);
    test8(c, value);
    Ok(value != 0)
}
fn flying(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = c.ebp;
    c.eax = c.ebx;
    m.call(c, 0x260530, 0x260769)
}
fn target_paths(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x260820 {
        let count = get16(m, c.esp, COUNT)?;
        cmp16(c, count, 0);
        if count as i16 <= 0 {
            c.edx = c.esi;
            return m.call(c, 0x1cab80, 0x26089e);
        }
        c.eax = get16(m, c.esp, COUNT)?.into();
        c.ebx = get(m, c.esp, POINTS)?;
        c.ebx = add(c, c.ebx, 89);
        put(m, c.esp, 16, c.eax)?
    } else {
        c.eax = get(m, c.esp, 16)?;
        c.ebx = add(c, c.ebx, CANDIDATE_STRIDE);
        c.eax = dec(c, c.eax);
        put(m, c.esp, 16, c.eax)?;
        if c.eax == 0 {
            c.edx = c.esi;
            return m.call(c, 0x1cab80, 0x26089e);
        }
    }
    if flag(c, m, c.ebx.wrapping_sub(1), 0)? && flag(c, m, c.ebp, 90)?
        || m.u8(c.ebx)? != 0 && flag(c, m, c.ebp, 88)?
    {
        c.eax = c.ebx.wrapping_sub(89);
        c.edi = c.ebp;
        return m.call(c, 0x260530, 0x260865);
    }
    c.ecx = if flag(c, m, c.ebp, 84)? {
        c.ebx.wrapping_sub(37)
    } else {
        logic(c, 0)
    };
    c.eax = m.u32(c.ebx.wrapping_sub(89))?;
    c.edx = get(m, c.eax, 20)?;
    push(c, m, c.ecx)?;
    push(c, m, 0)?;
    c.ecx = c.ebx.wrapping_sub(49);
    push(c, m, c.ecx)?;
    c.ecx = c.esi;
    m.call(c, 0x270750, 0x260889)
}
fn normalize(c: &mut CpuAbi, m: &mut Guest) -> Step {
    load_ss(c, 0, m.u32(c.edi.wrapping_sub(0x2c))?);
    sse(c, 0x002608d5, SubSs, 0, m.u32(at(c.ebp, 0x620))?)?;
    m.set_u32(c.edi.wrapping_sub(4), lane(c, 0))?;
    load_ss(c, 0, m.u32(c.edi.wrapping_sub(0x28))?);
    sse(c, 0x002608e7, SubSs, 0, m.u32(at(c.ebp, 0x624))?)?;

    c.eax = c.edi.wrapping_sub(4);
    m.set_u32(c.edi, lane(c, 0))?;
    load_ss(c, 0, m.u32(c.edi.wrapping_sub(0x24))?);
    sse(c, 0x002608fb, SubSs, 0, m.u32(at(c.ebp, 0x628))?)?;
    m.set_u32(at(c.edi, 4), lane(c, 0))?;

    m.call(c, 0x30bf0, 0x26090d)
}
fn directions(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if flag(c, m, c.ebp, 85)? {
        c.ecx = get(m, c.esp, COUNT)?;
        test16(c, c.ecx as u16);
        if c.ecx as i16 > 0 {
            c.eax = get(m, c.esp, POINTS)?;
            c.eax = add(c, c.eax, 68);
            c.ecx &= 0xffff;
            while c.ecx != 0 {
                load_ss(c, 0, m.u32(c.eax.wrapping_sub(0x38))?);
                sse(c, 0x00260945, SubSs, 0, m.u32(at(c.ebp, 0x620))?)?;
                m.set_u32(c.eax.wrapping_sub(4), lane(c, 0))?;
                load_ss(c, 0, m.u32(c.eax.wrapping_sub(0x34))?);
                sse(c, 0x00260957, SubSs, 0, m.u32(at(c.ebp, 0x624))?)?;
                m.set_u32(c.eax, lane(c, 0))?;
                load_ss(c, 0, m.u32(c.eax.wrapping_sub(0x30))?);
                sse(c, 0x00260968, SubSs, 0, m.u32(at(c.ebp, 0x628))?)?;
                m.set_u32(at(c.eax, 4), lane(c, 0))?;

                x87(c, m, 0x00260975, &[0xd9, 0x40, 0x04], Some(at(c.eax, 4)))?;
                x87(c, m, 0x00260978, &[0xd9, 0x00], Some(c.eax))?;
                x87(
                    c,
                    m,
                    0x0026097a,
                    &[0xd9, 0x40, 0xfc],
                    Some(c.eax.wrapping_sub(4)),
                )?;
                x87(c, m, 0x0026097d, &[0xd9, 0xc0], None)?;
                x87(c, m, 0x0026097f, &[0xd8, 0xc9], None)?;
                x87(c, m, 0x00260981, &[0xd9, 0xc3], None)?;
                x87(c, m, 0x00260983, &[0xd8, 0xcc], None)?;
                x87(c, m, 0x00260985, &[0xde, 0xc1], None)?;
                x87(c, m, 0x00260987, &[0xd9, 0xc2], None)?;
                x87(c, m, 0x00260989, &[0xd8, 0xcb], None)?;
                x87(c, m, 0x0026098b, &[0xde, 0xc1], None)?;
                x87(c, m, 0x0026098d, &[0xd9, 0xfa], None)?;
                x87(c, m, 0x0026098f, &[0xdd, 0xdb], None)?;
                x87(c, m, 0x00260991, &[0xdd, 0xd8], None)?;
                x87(c, m, 0x00260993, &[0xdd, 0xd8], None)?;
                x87(
                    c,
                    m,
                    0x00260995,
                    &[0xd9, 0x54, 0x24, 0x10],
                    Some(at(c.esp, 16)),
                )?;
                x87(c, m, 0x00260999, &[0xd9, 0xe1], None)?;
                x87(
                    c,
                    m,
                    0x0026099b,
                    &[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00],
                    Some(0x45dbdc),
                )?;
                x87(c, m, 0x002609a1, &[0xdf, 0xf1], None)?;
                x87(c, m, 0x002609a3, &[0xdd, 0xd8], None)?;

                if c.eflags & 0x41 != 0 {
                    load_ss(c, 0, m.u32(0x45dbc0)?);
                    sse(c, 0x002609af, DivSs, 0, m.u32(at(c.esp, 0x10))?)?;
                    load_ss(c, 1, m.u32(c.eax.wrapping_sub(4))?);
                    sse(c, 0x002609ba, MulSs, 1, lane(c, 0))?;
                    m.set_u32(c.eax.wrapping_sub(4), lane(c, 1))?;
                    c.xmm[1] = c.xmm[0];
                    sse(c, 0x002609c6, MulSs, 1, m.u32(c.eax)?)?;
                    m.set_u32(c.eax, lane(c, 1))?;
                    load_ss(c, 1, m.u32(at(c.eax, 4))?);
                    sse(c, 0x002609d3, MulSs, 1, lane(c, 0))?;
                    m.set_u32(at(c.eax, 4), lane(c, 1))?;
                }
                c.eax = add(c, c.eax, CANDIDATE_STRIDE);
                c.ecx = dec(c, c.ecx)
            }
        }
    }
    if !flag(c, m, c.ebp, 86)? {
        c.edx = get(m, c.esp, ACTOR_ID)?;
        push(c, m, c.edx)?;
        c.ebx = at(c.esp, 72);
        return m.call(c, 0x1f90f0, 0x260a02);
    }
    c.esi = get(m, c.esp, 32)?;
    actor_paths(c, m, false)
}

fn path_parameters(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let enabled = flag(c, m, c.ebp, 70)?;
    load_ss(c, 0, get(m, c.ebp, 28)?);
    low8(&mut c.edx, 1);
    put8(m, c.esp, 137, 1)?;
    put(m, c.esp, 140, lane(c, 0))?;
    if enabled && flag(c, m, c.ebp, 0x618)? {
        c.eax = get(m, c.ebp, 0x664)?;
        c.ecx = NONE;
        if c.eax != NONE {
            c.ecx = m.u32(REFS)?;
            c.ecx = get(m, c.ecx, 68)?;
            c.eax = (c.eax & 0xffff) * 60;
            c.ecx = get(m, at(c.eax, c.ecx), 32)?
        }
        load_ss(c, 0, get(m, c.ebp, 76)?);
        c.esi = get(m, c.esp, 32)?;
        put8(m, c.esp, 108, c.edx as u8)?;
        c.edx = at(c.ebp, 0x620);
        c.eax = m.u32(c.edx)?;
        put(m, c.esp, 112, c.eax)?;
        c.eax = get(m, c.edx, 4)?;
        c.edx = get(m, c.edx, 8)?;
        put(m, c.esp, 116, c.eax)?;
        let invert = !flag(c, m, c.ebp, 80)?;
        low8(&mut c.eax, invert as u8);
        put(m, c.esp, 128, lane(c, 0))?;
        load_ss(c, 0, get(m, c.ebp, 72)?);
        put(m, c.esp, 120, c.edx)?;
        put(m, c.esp, 124, c.ecx)?;
        put8(m, c.esp, 136, c.eax as u8)?;
        put(m, c.esp, 132, lane(c, 0))?
    } else {
        c.esi = get(m, c.esp, 32)?;
        let available = get16(m, c.esi, 0x358)?;
        cmp16(c, available, 0);
        if available as i16 > 0 {
            load_ss(c, 0, get(m, c.esi, 0x36c)?);
            c.ecx = at(c.esi, 0x370);
            c.eax = m.u32(c.ecx)?;
            put(m, c.esp, 112, c.eax)?;
            c.eax = get(m, c.ecx, 4)?;
            c.ecx = get(m, c.ecx, 8)?;
            put(m, c.esp, 116, c.eax)?;
            c.eax = get(m, c.esi, 0x360)?;
            put(m, c.esp, 128, lane(c, 0))?;
            load_ss(c, 0, m.u32(0x45dc00)?);
            put8(m, c.esp, 108, c.edx as u8)?;
            put(m, c.esp, 120, c.ecx)?;
            put(m, c.esp, 124, c.eax)?;
            put8(m, c.esp, 136, c.edx as u8)?;
            put(m, c.esp, 132, lane(c, 0))?
        }
    }
    c.ecx = get(m, c.esp, ACTOR_ID)?;
    push(c, m, c.ecx)?;
    c.edi = at(c.esp, 152);
    m.call(c, 0x1f9240, 0x260b0a)
}
/// Fill in path distances for ground points and use direct projections for
/// flying points. Flags 16h and 17h record the two distance thresholds.
fn actor_paths(c: &mut CpuAbi, m: &mut Guest, mut resumed: bool) -> Step {
    if !resumed {
        c.ebx = get(m, c.esp, COUNT)?;
        test16(c, c.ebx as u16);
        if c.ebx as i16 <= 0 {
            return plan(c, m, false);
        }
        c.edi = get(m, c.esp, POINTS)?;
        c.ecx = c.ebx & 0xffff;
        c.edi = add(c, c.edi, 20);
        put(m, c.esp, 60, c.ecx)?
    }
    loop {
        if !resumed {
            if flag(c, m, c.ebp, 0x618)? {
                load_ss(c, 0, m.u32(c.edi.wrapping_sub(8))?);
                sse(c, 0x00260b6f, SubSs, 0, m.u32(at(c.ebp, 0x620))?)?;
                load_ss(c, 2, m.u32(c.edi)?);
                sse(c, 0x00260b7b, SubSs, 2, m.u32(at(c.ebp, 0x628))?)?;
                load_ss(c, 1, m.u32(c.edi.wrapping_sub(4))?);
                sse(c, 0x00260b88, SubSs, 1, m.u32(at(c.ebp, 0x624))?)?;
                c.xmm[3] = c.xmm[0];
                sse(c, 0x00260b93, MulSs, 3, lane(c, 0))?;
                c.xmm[0] = c.xmm[2];
                sse(c, 0x00260b9a, MulSs, 0, lane(c, 2))?;
                sse(c, 0x00260b9e, AddSs, 3, lane(c, 0))?;
                c.xmm[0] = c.xmm[1];
                sse(c, 0x00260ba5, MulSs, 0, lane(c, 1))?;
                sse(c, 0x00260ba9, AddSs, 3, lane(c, 0))?;
                m.set_u32(at(c.edi, 0x1c), lane(c, 3))?;
            }
            load_ss(c, 6, m.u32(c.edi.wrapping_sub(8))?);
            sse(c, 0x00260bb7, SubSs, 6, m.u32(at(c.esi, 0x238))?)?;
            load_ss(c, 5, m.u32(c.edi)?);
            sse(c, 0x00260bc3, SubSs, 5, m.u32(at(c.esi, 0x240))?)?;
            load_ss(c, 4, m.u32(c.edi.wrapping_sub(4))?);
            sse(c, 0x00260bd0, SubSs, 4, m.u32(at(c.esi, 0x23c))?)?;
            c.xmm[0] = c.xmm[6];
            sse(c, 0x00260bdb, MulSs, 0, lane(c, 6))?;
            c.xmm[1] = c.xmm[5];
            sse(c, 0x00260be2, MulSs, 1, lane(c, 5))?;
            sse(c, 0x00260be6, AddSs, 0, lane(c, 1))?;
            c.xmm[1] = c.xmm[4];
            sse(c, 0x00260bed, MulSs, 1, lane(c, 4))?;
            sse(c, 0x00260bf1, AddSs, 0, lane(c, 1))?;
            load_ss(c, 1, m.u32(at(c.ebp, 0x1c))?);
            c.xmm[2] = c.xmm[1];
            sse(c, 0x00260bfd, MulSs, 2, lane(c, 1))?;

            let close = greater(c, 0x260c01, 2, lane(c, 0))?;
            m.set_u32(at(c.esp, 0x30), lane(c, 6))?;
            m.set_u32(at(c.esp, 0x34), lane(c, 4))?;
            m.set_u32(at(c.esp, 0x38), lane(c, 5))?;
            m.set_u32(at(c.esp, 0x2c), lane(c, 0))?;

            if close {
                if flag(c, m, c.ebp, 86)?
                    || flag(c, m, c.edi, 68)? && flag(c, m, c.ebp, 90)?
                    || flag(c, m, c.edi, 69)? && flag(c, m, c.ebp, 88)?
                {
                    project(c, m)?
                } else {
                    c.ecx = if flag(c, m, c.ebp, 81)? {
                        at(c.edi, 8)
                    } else {
                        logic(c, 0)
                    };
                    c.eax = m.u32(c.edi.wrapping_sub(20))?;
                    push(c, m, c.ecx)?;
                    c.edx = at(c.edi, 24);
                    push(c, m, c.edx)?;
                    c.edx = get(m, c.eax, 20)?;
                    c.ecx = at(c.edi, 4);
                    push(c, m, c.ecx)?;
                    c.ecx = get(m, c.esp, PATH + 12)?;
                    return m.call(c, 0x270750, 0x260c6e);
                }
            }
        }
        resumed = false;
        load_ss(c, 0, get(m, c.ebp, 28)?);
        if greater(c, 0x260e0c, 0, get(m, c.edi, 4)?)? {
            put8(m, c.esp, 22, 1)?
        } else {
            load_ss(c, 0, m.u32(0x44aed4)?);
            let finite = greater(c, 0x260e21, 0, get(m, c.edi, 4)?)?;
            put8(m, c.edi, 56, 0)?;
            if finite {
                put8(m, c.esp, 23, 1)?
            }
        }
        c.eax = get(m, c.esp, 60)?;
        c.edi = add(c, c.edi, CANDIDATE_STRIDE);
        c.eax = dec(c, c.eax);
        put(m, c.esp, 60, c.eax)?;
        if c.eax == 0 {
            let any = flag(c, m, c.esp, 22)? || flag(c, m, c.esp, 23)?;
            return plan(c, m, any);
        }
    }
}
fn project(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    if greater(c, 0x260c73, 0, m.u32(0x45dbdc)?)? {
        load_ss(c, 3, m.u32(at(c.ebp, 0x624))?);
        load_ss(c, 7, m.u32(at(c.ebp, 0x628))?);
        sse(c, 0x00260c90, SubSs, 3, m.u32(at(c.esi, 0x23c))?)?;
        sse(c, 0x00260c98, SubSs, 7, m.u32(at(c.esi, 0x240))?)?;
        load_ss(c, 2, m.u32(at(c.ebp, 0x620))?);
        sse(c, 0x00260ca8, SubSs, 2, m.u32(at(c.esi, 0x238))?)?;
        c.xmm[0] = c.xmm[7];
        sse(c, 0x00260cb3, MulSs, 0, lane(c, 5))?;
        c.xmm[1] = c.xmm[3];
        sse(c, 0x00260cba, MulSs, 1, lane(c, 4))?;
        sse(c, 0x00260cbe, AddSs, 0, lane(c, 1))?;
        c.xmm[1] = c.xmm[2];
        sse(c, 0x00260cc5, MulSs, 1, lane(c, 6))?;
        sse(c, 0x00260cc9, AddSs, 0, lane(c, 1))?;
        sse(c, 0x00260ccd, DivSs, 0, m.u32(at(c.esp, 0x2c))?)?;
        c.xmm[1] = [0; 16];

        // Clamp to the segment before computing the distance from the target.
        if !greater(c, 0x260cd6, 1, lane(c, 0))? {
            load_ss(c, 1, m.u32(0x45dbc0)?);
            if !greater(c, 0x260ce3, 0, lane(c, 1))? {
                c.xmm[1] = c.xmm[0]
            }
        }
        c.xmm[0] = [0; 16];
        sse(c, 0x00260cee, SubSs, 0, lane(c, 1))?;
        c.xmm[1] = c.xmm[0];
        sse(c, 0x00260cf5, MulSs, 1, lane(c, 6))?;
        sse(c, 0x00260cf9, AddSs, 1, lane(c, 2))?;
        c.xmm[2] = c.xmm[4];
        sse(c, 0x00260d00, MulSs, 2, lane(c, 0))?;
        sse(c, 0x00260d04, AddSs, 2, lane(c, 3))?;
        c.xmm[3] = c.xmm[5];
        sse(c, 0x00260d0b, MulSs, 3, lane(c, 0))?;
        sse(c, 0x00260d0f, AddSs, 3, lane(c, 7))?;
        c.xmm[0] = c.xmm[3];
        sse(c, 0x00260d16, MulSs, 0, lane(c, 3))?;
        c.xmm[3] = c.xmm[2];
        sse(c, 0x00260d1d, MulSs, 3, lane(c, 2))?;
        c.xmm[2] = c.xmm[1];
        sse(c, 0x00260d24, AddSs, 0, lane(c, 3))?;
        sse(c, 0x00260d28, MulSs, 2, lane(c, 1))?;
        sse(c, 0x00260d2c, AddSs, 0, lane(c, 2))?;
        m.set_u32(at(c.esp, 0x10), lane(c, 0))?;
    } else {
        load_ss(c, 2, m.u32(at(c.esi, 0x240))?);
        sse(c, 0x00260d40, SubSs, 2, m.u32(at(c.ebp, 0x628))?)?;
        load_ss(c, 1, m.u32(at(c.esi, 0x23c))?);
        sse(c, 0x00260d50, SubSs, 1, m.u32(at(c.ebp, 0x624))?)?;
        load_ss(c, 0, m.u32(at(c.esi, 0x238))?);
        sse(c, 0x00260d60, SubSs, 0, m.u32(at(c.ebp, 0x620))?)?;
        c.xmm[3] = c.xmm[2];
        sse(c, 0x00260d6b, MulSs, 3, lane(c, 2))?;
        c.xmm[2] = c.xmm[1];
        sse(c, 0x00260d72, MulSs, 2, lane(c, 1))?;
        c.xmm[1] = c.xmm[0];
        sse(c, 0x00260d79, AddSs, 3, lane(c, 2))?;
        sse(c, 0x00260d7d, MulSs, 1, lane(c, 0))?;
        sse(c, 0x00260d81, AddSs, 3, lane(c, 1))?;
        m.set_u32(at(c.esp, 0x10), lane(c, 3))?;
    }
    x87(
        c,
        m,
        0x00260d8b,
        &[0xd9, 0x44, 0x24, 0x10],
        Some(at(c.esp, 16)),
    )?;
    x87(c, m, 0x00260d8f, &[0xd9, 0xfa], None)?;
    x87(c, m, 0x00260d91, &[0xd9, 0x5f, 0x18], Some(at(c.edi, 24)))?;
    x87(
        c,
        m,
        0x00260d94,
        &[0xd9, 0x44, 0x24, 0x2c],
        Some(at(c.esp, 44)),
    )?;
    x87(c, m, 0x00260d98, &[0xd9, 0xfa], None)?;
    x87(
        c,
        m,
        0x00260d9a,
        &[0xd9, 0x54, 0x24, 0x40],
        Some(at(c.esp, 64)),
    )?;
    x87(c, m, 0x00260d9e, &[0xd9, 0xe1], None)?;
    x87(
        c,
        m,
        0x00260da0,
        &[0xd9, 0x05, 0xdc, 0xdb, 0x45, 0x00],
        Some(0x45dbdc),
    )?;
    x87(c, m, 0x00260da6, &[0xdf, 0xf1], None)?;
    x87(c, m, 0x00260da8, &[0xdd, 0xd8], None)?;

    if c.eflags & 0x41 != 0 {
        load_ss(c, 0, m.u32(0x45dbc0)?);
        load_ss(c, 1, m.u32(at(c.esp, 0x40))?);
        sse(c, 0x00260dba, DivSs, 0, lane(c, 1))?;
        c.xmm[2] = c.xmm[0];
        sse(c, 0x00260dc1, MulSs, 2, lane(c, 6))?;
        sse(c, 0x00260dc5, MulSs, 4, lane(c, 0))?;
        sse(c, 0x00260dc9, MulSs, 5, lane(c, 0))?;
        m.set_u32(at(c.esp, 0x30), lane(c, 2))?;
        m.set_u32(at(c.esp, 0x34), lane(c, 4))?;
        m.set_u32(at(c.esp, 0x38), lane(c, 5))?;
    } else {
        c.xmm[1] = [0; 16]
    }
    put(m, c.edi, 4, lane(c, 1))?;
    if flag(c, m, c.ebp, 81)? {
        c.eax = get(m, c.esp, 48)?;
        c.ecx = get(m, c.esp, 52)?;
        c.edx = at(c.edi, 8);
        m.set_u32(c.edx, c.eax)?;
        c.eax = get(m, c.esp, 56)?;
        put(m, c.edx, 4, c.ecx)?;
        put(m, c.edx, 8, c.eax)?
    }
    Ok(())
}
fn plan(c: &mut CpuAbi, m: &mut Guest, any: bool) -> Step {
    let mut retry = false;
    if !any && !flag(c, m, c.ebp, 86)? && !flag(c, m, c.esi, 0x264)? {
        if get(m, c.esi, 0x28c)? == NONE {
            retry = true
        } else {
            c.ecx = get(m, c.esp, VALID)?;
            if m.u8(c.ecx)? != 0 && c.ebx as i16 > 0 {
                c.edx = get(m, c.esp, PATH)?;
                retry = (get16(m, c.edx, 0xae)? as i16) < 8
            }
        }
    }
    let retries = if retry {
        get16(m, c.esi, 0x5e8)?.wrapping_add(1)
    } else {
        0
    };
    put16(m, c.esi, 0x5e8, retries)?;
    if flag(c, m, c.ebp, 21)? && !flag(c, m, c.esp, 22)? {
        // Draw one index from the engine PRNG, leaving the updated seed visible.
        c.ecx = m.u32(0x4e7408)?;
        c.eax = m.u32(c.ecx)?.wrapping_mul(0x19660d);
        c.edx = get(m, c.esp, VALID)?;
        c.eax = add(c, c.eax, 0x3c6ef35f);
        m.set_u32(c.ecx, c.eax)?;
        c.eax = (c.eax >> 16).wrapping_mul(sx(c.ebx as u16)) >> 16;
        c.ecx = get(m, c.esp, 36)?;
        put(m, c.esp, 28, c.eax)?;
        c.eax = m.u32(ACTORS)?;
        m.set_u8(c.edx, 0)?;
        c.eax = get(m, c.eax, 68)?;
        c.eax = add(c, c.eax, c.ecx);
        clear_choices(c, m)?;
        c.eax = sx(get16(m, c.esp, 28)?);
        c.edx = get(m, c.esp, POINTS)?;
        c.eax = c.eax.wrapping_mul(CANDIDATE_STRIDE);
        c.esi = get(m, c.esp, ACTOR_ID)?;
        c.eax = add(c, c.eax, c.edx);
        c.ecx = c.ebp;
        return m.call(c, 0x260160, 0x260f3d);
    }
    c.esi = get(m, c.esp, COUNT)?;
    c.eax = get(m, c.esp, ACTOR_ID)?;
    c.ebx = get(m, c.esp, POINTS)?;
    push(c, m, c.esi)?;
    push(c, m, c.eax)?;
    c.edi = c.ebp;
    m.call(c, 0x260060, 0x260f68)
}

fn sort(c: &mut CpuAbi, m: &mut Guest) -> Step {
    test16(c, c.esi as u16);
    if c.esi as i16 > 0 {
        c.eax = logic(c, 0);
        c.ecx = at(c.esp, 176);
        c.edx = c.esi & 0xffff;
        while c.edx != 0 {
            m.set_u32(c.ecx, c.eax)?;
            c.eax = at(c.eax, 1);
            c.ecx = add(c, c.ecx, 4);
            c.edx = dec(c, c.edx)
        }
    }
    push(c, m, 0)?;
    push(c, m, 0x2600e0)?;
    c.ecx = at(c.esp, 44);
    c.eax = sx(c.esi as u16);
    push(c, m, c.ecx)?;
    c.ecx = at(c.esp, 188);
    put16(m, 0x51ec9c, 0, c.esi as u16)?;
    m.set_u32(0x51eca0, c.ebx)?;
    m.call(c, 0x13de30, 0x260fb1)
}
/// The mode mask and function pointer pairs are guest data. Stop at
/// the first failed post-evaluator or the terminating null entry.
fn baseline(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x260fb1 {
        c.xmm[0] = [0; 16];
        low8(&mut c.eax, 1);
        put(m, c.ebp, 0x680, 0)?;
        c.edi = 0x44adf4
    } else {
        c.edi = add(c, c.edi, 8);
        test8(c, c.eax as u8)
    }
    while c.eax as u8 != 0 {
        c.edx = m.u32(c.edi)?;
        logic(c, c.edx);
        if c.edx == 0 {
            break;
        }
        low8(&mut c.ecx, m.u8(c.ebp)?);
        c.esi = sx(get16(m, c.edi.wrapping_sub(4), 0)?);
        c.ebx = 1u32.wrapping_shl(c.ecx);
        if logic(c, c.ebx & c.esi) != 0 {
            c.eax = get(m, c.esp, ACTOR_ID)?;
            return call(c, m, &[0, c.ebp, c.eax], c.edx, 0x260fe8);
        }
        c.edi = add(c, c.edi, 8);
        test8(c, c.eax as u8)
    }
    let count = get16(m, c.esp, COUNT)?;
    cmp16(c, count, 0);
    put8(m, c.ebp, 0x67c, c.eax as u8)?;
    put(m, c.esp, 16, 0)?;
    if count as i16 <= 0 {
        return finish(c, m);
    }
    rank(c, m)
}
fn rank(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = sx(get16(m, c.esp, 16)?);
    low16(&mut c.esi, get16(m, c.esp, at(176, c.ecx.wrapping_mul(4)))?);
    c.ecx = get(m, c.esp, POINTS)?;
    c.ebx = sx(c.esi as u16).wrapping_mul(CANDIDATE_STRIDE);
    low8(&mut c.eax, get8(m, at(c.ebx, c.ecx), 76)?);
    c.ebx = add(c, c.ebx, c.ecx);
    test8(c, c.eax as u8);
    if c.eax as u8 == 0 {
        return publish(c, m);
    }
    if flag(c, m, c.ebp, 0x67c)? {
        load_ss(c, 0, get(m, c.ebx, 84)?);
        sse(c, 0x261047, AddSs, 0, get(m, c.ebp, 0x680)?)?;
        load_ss(c, 1, get(m, c.esp, 40)?);
        greater(c, 0x261055, 1, lane(c, 0))?;
        if c.eflags & 1 == 0 {
            return publish(c, m);
        }
    }
    if flag(c, m, c.ebp, 0x618)? {
        c.edx = get(m, c.esp, ACTOR_ID)?;
        return call(c, m, &[c.ebx, c.ebp, c.edx], 0x25f7b0, 0x261073);
    }
    score(c, m)
}
fn score(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, ACTOR_ID)?;
    c.eax = get(m, c.ebx, 84)?;
    push(c, m, c.ecx)?;
    c.edi = c.ebp;
    put(m, c.ebx, 80, c.eax)?;
    m.call(c, 0x2600a0, 0x261088)
}
fn copy_words(c: &mut CpuAbi, m: &mut Guest, count: u32) -> Fault {
    c.ecx = count;
    while c.ecx != 0 {
        m.set_u32(c.edi, m.u32(c.esi)?)?;
        c.edi = at(c.edi, stride(c));
        c.esi = at(c.esi, stride(c));
        c.ecx -= 1
    }
    Ok(())
}
fn publish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if get16(m, c.esp, 28)? == 0xffff {
        return finish(c, m);
    }
    c.eax = get(m, c.esp, OUTPUT)?;
    logic(c, c.eax);
    if c.eax != 0 {
        c.esi = sx(get16(m, c.esp, 28)?);
        c.eax = get(m, c.esp, POINTS)?;
        c.esi = c.esi.wrapping_mul(CANDIDATE_STRIDE);
        c.edi = get(m, c.esp, OUTPUT)?;
        c.esi = add(c, c.esi, c.eax);
        copy_words(c, m, 30)?
    }
    c.edx = sx(get16(m, c.esp, 28)?);
    c.eax = get(m, c.esp, POINTS)?;
    c.edx = c.edx.wrapping_mul(CANDIDATE_STRIDE);
    c.ecx = get(m, at(c.eax, c.edx), 4)?;
    c.eax = add(c, c.eax, c.edx);
    put(m, c.esp, 36, c.eax)?;
    c.eax = get(m, c.esp, OWNER)?;
    logic(c, c.eax);
    put(m, c.esp, 24, c.ecx)?;
    if c.eax != 0 {
        c.edi = m.u32(0x557c6c)?;
        c.edx = c.ecx;
        c.esi = logic(c, NONE);
        push(c, m, c.edx)?;
        put(m, c.esp, 20, c.esi)?;
        c.ebx = c.edi;
        return m.call(c, 0x13e2d0, 0x26112e);
    }
    selected(c, m)
}
fn lookup(c: &mut CpuAbi, m: &mut Guest) -> Step {
    logic(c, c.eax);
    if c.eax != 0 {
        c.ecx = at(c.esp, 16);
        if c.ecx != 0 {
            c.ecx = get(m, c.ebx, 40)?;
            c.edx = c.ecx;
            c.esi = at(c.eax, 12);
            c.edi = at(c.esp, 16);
            copy_words(c, m, c.ecx >> 2)?;
            c.ecx = logic(c, c.edx & 3);
            while c.ecx != 0 {
                m.set_u8(c.edi, m.u8(c.esi)?)?;
                let delta = if c.eflags & 0x400 == 0 { 1 } else { NONE };
                c.edi = at(c.edi, delta);
                c.esi = at(c.esi, delta);
                c.ecx -= 1
            }
            c.esi = get(m, c.esp, 16)?
        }
    }
    if c.esi != get(m, c.esp, ACTOR_ID)? {
        c.eax = get(m, c.esp, OWNER)?;
        m.set_u32(c.eax, c.esi)?
    } else {
        c.ecx = get(m, c.esp, OWNER)?;
        m.set_u32(c.ecx, NONE)?
    }
    selected(c, m)
}
fn selected(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 32)?;
    low8(&mut c.ecx, get8(m, c.eax, 0x3f2)?);
    if c.ecx as u8 != 0 {
        low8(&mut c.ecx, get8(m, c.eax, 0x220)?);
        if c.ecx as u8 == 0 {
            c.edx = get(m, c.esp, 36)?;
            low8(&mut c.ecx, get8(m, c.edx, 91)?);
            if c.ecx as u8 == 0 {
                put8(m, c.eax, 0x3f2, 0)?
            }
        }
    }
    if !flag(c, m, c.ebp, 86)? {
        return finish(c, m);
    }
    c.eax = get(m, c.esp, ACTOR_ID)?;
    push(c, m, c.eax)?;
    c.ebx = at(c.esp, 72);
    m.call(c, 0x1f90f0, 0x2611bd)
}
fn publish_path(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, PATH)?;
    c.edx = logic(c, 0);
    put8(m, c.eax, 84, 0)?;
    put16(m, c.eax, 144, 0xffff)?;
    for off in [0xae, 0x110b0, 112, 114] {
        put16(m, c.eax, off, 0)?
    }
    c.eax = m.u32(0x4e0348)?;
    c.esi = get(m, c.eax, 0xc4)?;
    c.ecx = 0;
    cmp(c, c.esi, c.edx);
    if c.esi as i32 > 0 {
        c.ecx = get(m, c.eax, 0xc8)?
    }
    c.eax = get(m, c.esp, PATH)?;
    put(m, c.eax, 140, c.ecx)?;
    put(m, c.eax, 80, c.edx)?;
    put8(m, c.eax, 172, 0)?;
    c.esi = at(c.esp, 68);
    c.edi = c.eax;
    copy_words(c, m, 20)?;
    c.ecx = logic(c, 0);
    c.esi = at(c.eax, 0x140b8);
    for i in 0..7 {
        put(m, c.esi, i * 4, 0)?
    }
    put16(m, c.eax, 0x14188, 0)?;
    c.edx = get(m, c.esp, VALID)?;
    c.esi = at(c.ebp, 0x6a0);
    c.edi = at(c.eax, 0x140d4);
    copy_words(c, m, 45)?;
    put16(m, c.edi, 0, get16(m, c.esi, 0)?)?;
    let step = if c.eflags & 0x400 == 0 {
        2
    } else {
        0u32.wrapping_sub(2)
    };
    c.edi = at(c.edi, step);
    c.esi = at(c.esi, step);
    m.set_u8(c.edx, 1)?;
    finish(c, m)
}
fn finish(c: &mut CpuAbi, m: &Guest) -> Step {
    c.eax = get(m, c.esp, 24)?;
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    leave(c, m)
}
fn leave(c: &mut CpuAbi, m: &Guest) -> Step {
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.esp = add(c, c.esp, 0x8a0);
    m.ret(c, 32)
}
