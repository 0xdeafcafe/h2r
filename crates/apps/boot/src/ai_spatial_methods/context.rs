//! Set up target geometry, equipment constraints and firing lines shared
//! by the candidate evaluators.
use super::*;

pub(super) fn setup(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x261510 => return begin(c, m),
        0x2615a1 => {
            low16(&mut c.eax, get16(m, c.ebp, 0)?);
            let kind = c.eax as u16;
            c.ecx = u32::from(matches!(kind, 5 | 8 | 3));
            cmp16(c, kind, 4);
            put8(m, c.ebp, 83, c.ecx as u8)?;
            put8(m, c.ebp, 0x618, 0)?;
            if kind == 4 {
                put8(m, c.ebp, 0x618, 0)?
            } else {
                low8(&mut c.ecx, get8(m, c.ebp, 32)?);
                test8(c, c.ecx as u8);
                if c.ecx as u8 != 0 {
                    return explicit(c, m);
                }
                c.edi = get(m, c.ebx, if kind == 1 { 0x344 } else { 0x338 })?;
                cmp(c, c.edi, NONE);
                if c.edi != NONE {
                    c.edx = m.u32(REFS)?;
                    c.esi = get(m, c.edx, 68)?;
                    c.ebx = add(c, (c.edi & 0xffff) * 60, c.esi);
                    c.ecx = c.ebx;
                    return m.call(c, 0x25d690, 0x2616f8);
                }
            }
        }
        0x2616a3 => {
            c.ecx = m.u32(c.edi)?;
            c.edx = get(m, c.edi, 4)?;
            c.eax = at(c.ebp, 0x638);
            m.set_u32(c.eax, c.ecx)?;
            c.ecx = get(m, c.edi, 8)?;
            put(m, c.eax, 4, c.edx)?;
            put(m, c.eax, 8, c.ecx)?
        }
        0x2616f8 => {
            c.ecx = c.ebx;
            c.esi = c.eax;
            return m.call(c, 0x25d740, 0x261701);
        }
        0x261701 => {
            c.ecx = m.u32(OBJECTS)?;
            c.edx = get(m, c.ecx, 68)?;
            put(m, c.esp, 16, c.eax)?;
            c.eax = get(m, c.ebx, 32)?;
            c.eax = logic(c, c.eax & 0xffff) * 3;
            c.eax = get(m, c.edx, c.eax * 4 + 8)?;
            put(m, c.esp, 52, c.eax)?;
            c.eax = c.edi;
            return m.call(c, 0x26c2d0, 0x261728);
        }
        0x261728 => return remembered(c, m),
        0x2617cd => return choose_origin(c, m),
        0x261812 => {
            c.esi = get(m, c.ebx, 32)?;
            push(c, m, 0)?;
            push(c, m, 0)?;
            c.edx = at(c.esp, 40);
            push(c, m, c.edx)?;
            c.edi = at(c.ebp, 0x638);
            return call(c, m, &[1], 0x1e3b00, 0x26182b);
        }
        0x26182b => {
            c.ecx = m.u32(0x4e033c)?;
            c.edx = c.edi;
            c.eax = logic(c, 0);
            return m.call(c, 0x14a280, 0x26183a);
        }
        0x26183a => {
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = m.u32(0x4e0348)?;
                c.edx = get(m, c.ecx, 48)?;
                let cluster = get16(m, c.edx, c.eax.wrapping_mul(8))?;
                low16(&mut c.eax, cluster);
                put16(m, c.ebp, 0x660, cluster)?
            }
            return actor_definition(c, m);
        }
        0x26187a => {
            logic(c, c.eax);
            c.xmm[0] = [0; 16];
            put(m, c.ebp, 0x678, 0)?;
            if c.eax != 0 {
                c.ecx = get(m, c.eax, 100)?;
                put(m, c.ebp, 0x678, c.ecx)?
            }
            if get16(m, c.ebx, 36)? as i16 >= 3 {
                low8(&mut c.eax, get8(m, c.ebp, 0x668)?);
                if c.eax as u8 == 0 {
                    c.edx = get(m, c.esp, 16)?;
                    c.edx = add(c, c.edx, 0x94);
                    put8(m, c.ebp, 0x668, 1)?;
                    c.ecx = m.u32(c.edx)?;
                    c.eax = at(c.ebp, 0x66c);
                    m.set_u32(c.eax, c.ecx)?;
                    c.ecx = get(m, c.edx, 4)?;
                    put(m, c.eax, 4, c.ecx)?;
                    c.edx = get(m, c.edx, 8)?;
                    put(m, c.eax, 8, c.edx)?
                }
            }
            let mode = get16(m, c.ebp, 0)?;
            c.eax = u32::from(matches!(mode, 4 | 6));
            c.ebx = get(m, c.esp, 20)?;
            put8(m, c.ebp, 0x644, c.eax as u8)?
        }
        0x261921 | 0x261945 => return weapon(pc, c, m),
        0x261a11 | 0x261a63 => return movement(pc, c, m),
        0x261b2c | 0x261b8c => return references(pc, c, m),
        0x261c79 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                append(c, m, 0)?
            }
            if get16(m, c.ebp, 0x274)? as i16 >= 32 {
                return finish(c, m);
            }
            return members(c, m);
        }
        _ => unreachable!(),
    }
    low8(&mut c.eax, get8(m, c.ebp, 0x618)?);
    test8(c, c.eax as u8);
    if c.eax as u8 != 0 {
        low16(&mut c.eax, get16(m, c.ebp, 0)?);
        let mode = c.eax as u16;
        for k in [0, 3, 2, 6] {
            if k == 0 {
                test16(c, mode)
            } else {
                cmp16(c, mode, k)
            }
            if mode == k {
                put8(m, c.ebp, 85, 1)?;
                break;
            }
        }
    }
    c.esi = get(m, c.esp, 48)?;
    c.eax = c.esi;
    m.call(c, 0x1e1f20, 0x261921)
}
fn begin(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 28);
    c.eax = get(m, c.esp, 32)?;
    c.ecx = m.u32(ACTORS)?;
    c.eax = actor_offset(c.eax);
    push(c, m, c.ebx)?;
    c.ebx = get(m, c.ecx, 68)?;
    push(c, m, c.ebp)?;
    c.ebp = get(m, c.esp, 44)?;
    c.ebx = add(c, c.ebx, c.eax);
    let mode = get16(m, c.ebx, 0x270)?;
    cmp16(c, mode, 0);
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    put(m, c.esp, 24, c.eax)?;
    put(m, c.esp, 20, c.ebx)?;
    if mode as i16 > 0 {
        load_ss(c, 0, m.u32(0x45e310)?)
    } else {
        low8(&mut c.eax, get8(m, c.ebx, 0x229)?);
        test8(c, c.eax as u8);
        load_ss(c, 0, m.u32(0x45dcfc)?);
        if c.eax as u8 == 0 {
            load_ss(c, 0, m.u32(0x45dbf8)?)
        }
    }
    put(m, c.ebp, 24, lane(c, 0))?;
    load_ss(c, 0, get(m, c.ebp, 28)?);
    let pair = [u128::from_le_bytes(c.xmm[0]), m.u32(0x45dbd8)?.into()];
    let flags = ir::interp::sse_op(&mut c.mxcsr, SseOp::Ucomiss, &pair)
        .map_err(|_| simd_fault(0x261575))? as u32;
    // LAHF / TEST AH,44h selects ordered equality.
    if flags & 0x44 == 0x40 {
        c.edx = get(m, c.ebp, 24)?;
        put(m, c.ebp, 28, c.edx)?
    }
    c.eax = get(m, c.ebx, 0x26c)?;
    cmp(c, c.eax, NONE);
    c.esi = at(c.ebp, 0x60c);
    if c.eax == NONE {
        c.eax = get(m, c.ebx, 24)?
    }
    m.call(c, 0x1caa40, 0x2615a1)
}
fn explicit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = at(c.ebp, 0x620);
    c.ecx = at(c.ebp, 36);
    c.esi = m.u32(c.ecx)?;
    c.edx = c.eax;
    m.set_u32(c.edx, c.esi)?;
    c.esi = get(m, c.ecx, 4)?;
    c.ecx = get(m, c.ecx, 8)?;
    put(m, c.edx, 4, c.esi)?;
    put(m, c.edx, 8, c.ecx)?;
    c.edx = at(c.ebp, 48);
    c.esi = m.u32(c.edx)?;
    c.ecx = at(c.ebp, 0x650);
    m.set_u32(c.ecx, c.esi)?;
    c.esi = get(m, c.edx, 4)?;
    put(m, c.ecx, 4, c.esi)?;
    c.esi = get(m, c.edx, 8)?;
    c.edx = get(m, c.edx, 12)?;
    put(m, c.ecx, 8, c.esi)?;
    put(m, c.ecx, 12, c.edx)?;
    c.ecx = get(m, c.ebp, 64)?;
    low16(&mut c.edx, get16(m, c.ebp, 68)?);
    put(m, c.ebp, 0x64c, c.ecx)?;
    put8(m, c.ebp, 0x618, 1)?;
    put16(m, c.ebp, 0x660, c.edx as u16)?;
    x87(c, m, 0x0026163c, &[0xd9, 0x00], Some(c.eax))?;
    x87(
        c,
        m,
        0x0026163e,
        &[0xd8, 0xa3, 0x38, 0x02, 0x00, 0x00],
        Some(at(c.ebx, 0x238)),
    )?;

    c.xmm[0] = [0; 16];
    x87(c, m, 0x00261647, &[0xd9, 0x40, 0x04], Some(at(c.eax, 4)))?;

    push(c, m, 0)?;
    x87(
        c,
        m,
        0x0026164c,
        &[0xd8, 0xa3, 0x3c, 0x02, 0x00, 0x00],
        Some(at(c.ebx, 0x23c)),
    )?;

    push(c, m, 0)?;
    x87(c, m, 0x00261654, &[0xd9, 0x40, 0x08], Some(at(c.eax, 8)))?;

    c.ecx = logic(c, NONE);
    x87(
        c,
        m,
        0x0026165a,
        &[0xd8, 0xa3, 0x40, 0x02, 0x00, 0x00],
        Some(at(c.ebx, 0x240)),
    )?;

    push(c, m, c.eax)?;
    put(m, c.ebp, 0x664, NONE)?;
    put(m, c.ebp, 0x648, NONE)?;
    x87(c, m, 0x0026166d, &[0xd9, 0xc0], None)?;

    put(m, c.ebp, 0x678, 0)?;
    x87(c, m, 0x00261677, &[0xd8, 0xc9], None)?;

    c.edi = at(c.ebp, 0x62c);
    x87(c, m, 0x0026167f, &[0xd9, 0xc2], None)?;

    push(c, m, 1)?;
    x87(c, m, 0x00261683, &[0xd8, 0xcb], None)?;
    x87(c, m, 0x00261685, &[0xde, 0xc1], None)?;
    x87(c, m, 0x00261687, &[0xd9, 0xc3], None)?;
    x87(c, m, 0x00261689, &[0xd8, 0xcc], None)?;
    x87(c, m, 0x0026168b, &[0xde, 0xc1], None)?;
    x87(c, m, 0x0026168d, &[0xd9, 0xfa], None)?;
    x87(c, m, 0x0026168f, &[0xdd, 0xdb], None)?;
    x87(c, m, 0x00261691, &[0xdd, 0xd8], None)?;
    x87(c, m, 0x00261693, &[0xdd, 0xd8], None)?;
    x87(
        c,
        m,
        0x00261695,
        &[0xd9, 0x9d, 0x1c, 0x06, 0x00, 0x00],
        Some(at(c.ebp, 0x61c)),
    )?;

    c.esi = get(m, c.ebx, 24)?;
    m.call(c, 0x1e3b00, 0x2616a3)
}

fn remembered(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put8(m, c.ebp, 0x618, 1)?;
    c.ecx = at(c.esi, 4);
    c.eax = m.u32(c.ecx)?;
    c.edx = at(c.ebp, 0x620);
    m.set_u32(c.edx, c.eax)?;
    c.eax = get(m, c.ecx, 4)?;
    put(m, c.edx, 4, c.eax)?;
    c.ecx = get(m, c.ecx, 8)?;
    put(m, c.edx, 8, c.ecx)?;
    c.edx = at(c.esi, 72);
    c.ecx = m.u32(c.edx)?;
    c.eax = at(c.ebp, 0x650);
    m.set_u32(c.eax, c.ecx)?;
    for off in [4, 8] {
        c.ecx = get(m, c.edx, off)?;
        put(m, c.eax, off, c.ecx)?
    }
    c.edx = get(m, c.edx, 12)?;
    put(m, c.eax, 12, c.edx)?;
    c.eax = get(m, c.esi, 68)?;
    put(m, c.ebp, 0x64c, c.eax)?;
    low16(&mut c.ecx, get16(m, c.esi, 44)?);
    put16(m, c.ebp, 0x660, c.ecx as u16)?;
    c.edx = get(m, c.ebx, 40)?;
    put(m, c.ebp, 0x61c, c.edx)?;
    put(m, c.ebp, 0x664, c.edi)?;
    c.eax = at(c.esi, 48);
    c.edx = m.u32(c.eax)?;
    c.ecx = at(c.ebp, 0x62c);
    m.set_u32(c.ecx, c.edx)?;
    c.edx = get(m, c.eax, 4)?;
    put(m, c.ecx, 4, c.edx)?;
    c.eax = get(m, c.eax, 8)?;
    put(m, c.ecx, 8, c.eax)?;
    c.ecx = get(m, c.esp, 52)?;
    put(m, c.ebp, 0x648, NONE)?;
    low8(&mut c.eax, get8(m, c.ecx, 0xaa)?);
    test8(c, c.eax as u8);
    if c.eax as u8 == 0 {
        c.edx = c.ecx;
        c.ecx = get(m, c.edx, 20)?;
        cmp(c, c.ecx, NONE)
    }
    if c.eax as u8 != 0 || c.ecx == NONE {
        c.ecx = get(m, c.ebx, 32)?
    }
    m.call(c, 0xbaf80, 0x2617cd)
}
fn choose_origin(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let kind = get16(m, c.ebp, 0)?;
    put(m, c.ebp, 0x648, c.eax)?;
    if kind == 2 {
        c.ecx = get(m, c.esp, 52)?;
        let class = get8(m, c.ecx, 0xaa)?;
        low8(&mut c.ecx, class);
        c.eax = 1u32.wrapping_shl(class.into());
        if c.eax & 3 != 0 && (get8(m, c.ebx, 39)? as i8) < 1 {
            c.eax = get(m, c.esp, 16)?;
            if c.eax != 0 {
                c.ecx = get(m, c.eax, 16)?;
                if c.ecx as i32 >= 0 {
                    c.esi = add(c, c.eax, 24);
                    c.eax = at(c.esp, 32);
                    return m.call(c, 0x210850, 0x261812);
                }
            }
        }
    }
    c.esi = add(c, c.esi, 16);
    c.edx = m.u32(c.esi)?;
    c.ecx = at(c.ebp, 0x638);
    m.set_u32(c.ecx, c.edx)?;
    c.eax = get(m, c.esi, 4)?;
    put(m, c.ecx, 4, c.eax)?;
    c.edx = get(m, c.esi, 8)?;
    put(m, c.ecx, 8, c.edx)?;
    actor_definition(c, m)
}
fn actor_definition(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.esp, 20)?;
    c.ecx = get(m, c.eax, 84)?;
    m.call(c, 0x1e4a10, 0x26187a)
}
fn weapon(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    let mut has_offset = false;
    if pc == 0x261921 {
        cmp(c, c.eax, NONE);
        c.edi = m.u32(OBJECTS)?;
        if c.eax != NONE {
            c.ecx = get(m, c.edi, 68)?;
            c.eax = logic(c, c.eax & 0xffff) * 3;
            c.edx = get(m, c.ecx, c.eax * 4 + 8)?;
            c.eax = m.u32(c.edx)?;
            push(c, m, c.eax)?;
            c.ecx = c.esi;
            return m.call(c, 0x1e5280, 0x261945);
        }
    } else if c.eax != 0 {
        load_ss(c, 2, m.u32(at(c.eax, 0x60))?);
        load_ss(c, 1, m.u32(at(c.eax, 0x64))?);
        load_ss(c, 0, m.u32(at(c.eax, 0x68))?);

        c.eax = add(c, c.eax, 96);
        c.xmm[3] = c.xmm[2];
        sse(c, 0x0026195e, MulSs, 3, lane(c, 2))?;
        c.xmm[2] = c.xmm[1];
        sse(c, 0x00261965, MulSs, 2, lane(c, 1))?;
        c.xmm[1] = c.xmm[0];
        sse(c, 0x0026196c, AddSs, 3, lane(c, 2))?;
        sse(c, 0x00261970, MulSs, 1, lane(c, 0))?;
        sse(c, 0x00261974, AddSs, 3, lane(c, 1))?;

        has_offset = greater(c, 0x261978, 3, m.u32(0x45dbdc)?)?
    }
    put8(m, c.ebp, 0x5fc, has_offset as u8)?;
    if has_offset {
        c.edx = m.u32(c.eax)?;
        c.ecx = at(c.ebp, 0x600);
        m.set_u32(c.ecx, c.edx)?;
        c.edx = get(m, c.eax, 4)?;
        put(m, c.ecx, 4, c.edx)?;
        c.eax = get(m, c.eax, 8)?;
        put(m, c.ecx, 8, c.eax)?
    }
    if get16(m, c.ebx, 0x358)? as i16 > 0 {
        c.ecx = get(m, c.ebx, 0x368)?;
        c.edx = m.u32(REFS)?;
        c.eax = get(m, c.edx, 68)?;
        c.ecx = (c.ecx & 0xffff) * 60;
        if get16(m, at(c.ecx, c.eax), 36)? as i16 >= 1 {
            load_ss(c, 0, m.u32(at(c.ebx, 0x39c))?);
            sse(c, 0x002619d9, AddSs, 0, m.u32(0x45dbd4)?)?;

            if greater(c, 0x2619e1, 0, get(m, c.ebx, 0x394)?)? {
                put8(m, c.ebp, 81, 1)?
            }
        }
    }
    if get16(m, c.ebx, 0x270)? == 4 {
        put8(m, c.ebp, 91, 1)?;
        put8(m, c.ebp, 92, 1)?
    }
    low8(&mut c.ecx, get8(m, c.ebx, 0x229)?);
    let flying = get8(m, c.ebp, 86)? | c.ecx as u8;
    test8(c, flying);
    put8(m, c.ebp, 86, flying)?;
    c.ecx = get(m, c.ebx, 84)?;
    m.call(c, 0x1e4a50, 0x261a11)
}
fn movement(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x261a11 {
        c.esi = c.eax;
        if c.esi != 0 {
            c.eax = m.u32(c.esi)?;
            if c.eax & 32 != 0 {
                let enabled = get8(m, c.ebp, 89)? & ((c.eax >> 4) as u8 & 1);
                put8(m, c.ebp, 89, enabled)?;
                if enabled != 0 {
                    put8(m, c.ebp, 90, 1)?
                }
                put8(m, c.ebp, 88, 1)?
            } else {
                put8(m, c.ebp, 89, 0)?
            }
            c.eax = get(m, c.ebx, 24)?;
            c.edx = (c.eax & 0xffff) * 3;
            c.eax = get(m, c.edi, 68)?;
            c.eax = get(m, c.eax, c.edx * 4 + 8)?;
            c.ecx = sx(get16(m, c.eax, 0x346)?);
            let state = get16(m, at(c.ecx, c.eax), 54)?;
            cmp16(c, state, 5);
            if state == 5 {
                c.ecx = get(m, c.ebx, 84)?;
                return m.call(c, 0x1e4990, 0x261a63);
            }
        } else {
            for off in [89, 88, 90] {
                put8(m, c.ebp, off, 0)?
            }
        }
    } else if c.eax != 0 && m.u8(c.eax)? & 2 == 0 && m.u8(c.esi)? & 32 != 0 {
        put8(m, c.ebp, 86, 1)?
    }
    c.eax = logic(c, 0);
    for off in [0x274, 0x276, 0x278] {
        put16(m, c.ebp, off, 0)?
    }
    low8(&mut c.ecx, 0);
    if get16(m, c.ebx, 0x86)? as i16 >= 5 {
        c.eax = get(m, c.ebx, 124)?;
        if c.eax != NONE {
            c.edx = clump::clump_offset(c.eax);
            c.eax = m.u32(CLUMPS)?;
            c.eax = get(m, c.eax, 68)?;
            if get16(m, at(c.edx, c.eax), 16)? as i16 > 1 {
                low8(&mut c.ecx, 1)
            }
        }
    }
    // The seven-entry switch at 261d14 sends modes 0, 2, 3 and 6 to line collection.
    c.eax = sx(get16(m, c.ebp, 0)?);
    if c.eax <= 6 {
        c.edx = u32::from(!matches!(c.eax, 0 | 2 | 3 | 6))
    }
    if c.eax > 6 || c.edx != 0 || c.ecx as u8 == 0 {
        return finish(c, m);
    }
    c.eax = m.u32(ACTORS)?;
    c.ecx = get(m, c.eax, 68)?;
    c.edx = get(m, c.esp, 24)?;
    c.edi = get(m, at(c.edx, c.ecx), 88)?;
    next_reference(c, m)
}

fn next_reference(c: &mut CpuAbi, m: &mut Guest) -> Step {
    if c.edi == NONE {
        return clump_lines(c, m);
    }
    c.eax = m.u32(REFS)?;
    c.edx = get(m, c.eax, 68)?;
    c.esi = add(c, (c.edi & 0xffff) * 60, c.edx);
    put(m, c.esp, 24, c.edi)?;
    c.edi = get(m, c.esi, 44)?;
    c.ecx = c.esi;
    m.call(c, 0x25d690, 0x261b2c)
}
fn references(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x261b2c {
        c.ecx = m.u32(PROPS)?;
        c.edx = get(m, c.ecx, 68)?;
        put(m, c.esp, 52, c.eax)?;
        c.eax = get(m, c.esi, 8)?;
        c.eax = add(c, clump::prop_offset(c.eax), c.edx);
        if get16(m, c.esi, 36)? as i16 >= 1 {
            c.esi = get(m, c.esp, 52)?;
            if get8(m, c.esi, 94)? == 0 && get8(m, c.eax, 35)? == 0 {
                low8(&mut c.ecx, get8(m, c.eax, 37)?);
                test8(c, c.ecx as u8);
                if c.ecx as u8 != 0 {
                    c.eax = get(m, c.esp, 48)?;
                    c.edx = at(c.esp, 32);
                    push(c, m, c.edx)?;
                    push(c, m, c.eax)?;
                    c.eax = get(m, c.esp, 32)?;
                    return m.call(c, 0x267840, 0x261b8c);
                }
            }
        }
    } else if c.eax as u8 != 0 {
        append(c, m, 1)?
    }
    if (get16(m, c.ebp, 0x274)? as i16) < 32 {
        next_reference(c, m)
    } else {
        clump_lines(c, m)
    }
}
fn clump_lines(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = get(m, c.ebx, 124)?;
    if c.eax == NONE {
        return finish(c, m);
    }
    c.edx = clump::clump_offset(c.eax);
    c.eax = m.u32(CLUMPS)?;
    c.ecx = get(m, c.eax, 68)?;
    let count = get16(m, c.ebp, 0x274)?;
    c.edi = get(m, at(c.edx, c.ecx), 24)?;
    if count as i16 >= 32 {
        return finish(c, m);
    }
    members(c, m)
}
fn members(c: &mut CpuAbi, m: &mut Guest) -> Step {
    while c.edi != NONE {
        c.edx = m.u32(ACTORS)?;
        c.eax = get(m, c.edx, 68)?;
        c.esi = add(c, actor_offset(c.edi), c.eax);
        cmp(c, c.esi, c.ebx);
        c.eax = c.edi;
        c.edi = get(m, c.esi, 128)?;
        if c.esi != c.ebx {
            c.ecx = at(c.esp, 32);
            return call(c, m, &[c.ecx, c.eax], 0x1e1e50, 0x261c79);
        }
        if get16(m, c.ebp, 0x274)? as i16 >= 32 {
            break;
        }
    }
    finish(c, m)
}
fn line_offset(c: &CpuAbi, m: &Guest) -> Result<u32, GuestFault> {
    Ok(sx(get16(m, c.ebp, 0x274)?).wrapping_mul(28))
}
/// Type 0 lines originate from another actor. Type 1 lines originate
/// from a known prop. The next handle is already in EDI across each call.
fn append(c: &mut CpuAbi, m: &mut Guest, kind: u16) -> Fault {
    let offset = line_offset(c, m)?;
    put16(m, at(c.ebp, offset), 0x27c, kind)?;
    let offset = line_offset(c, m)?;
    c.esi = add(c, c.esi, if kind == 1 { 4 } else { 0x238 });
    let origin = at(at(c.ebp, offset), 0x280);
    for off in [0, 4, 8] {
        put(m, origin, off, get(m, c.esi, off)?)?
    }
    let offset = line_offset(c, m)?;
    let direction = at(at(c.ebp, offset), 0x28c);
    let x = get(m, c.esp, 32)?;
    let y = get(m, c.esp, 36)?;
    m.set_u32(direction, x)?;
    let z = get(m, c.esp, 40)?;
    put(m, direction, 4, y)?;
    put(m, direction, 8, z)?;
    if kind == 1 {
        c.eax = direction;
        c.edx = y;
        c.ecx = z
    } else {
        c.ecx = direction;
        c.eax = y;
        c.edx = z
    }
    for off in [0x274, 0x276] {
        put16(m, c.ebp, off, get16(m, c.ebp, off)?.wrapping_add(1))?
    }
    Ok(())
}
fn finish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    put16(m, c.ebp, 0x754, 0)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 28);
    m.ret(c, 8)
}
