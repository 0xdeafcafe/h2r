//! Candidate visibility and nearby-point queries.
use super::*;

fn finish(c: &mut CpuAbi, m: &Guest) -> Step {
    clump::restore(c, m)?;
    c.esp = add(c, c.esp, 0x80);
    m.ret(c, 12)
}
fn result(c: &mut CpuAbi, m: &mut Guest) -> Step {
    put16(m, c.edi, 8, c.eax as u16)?;
    finish(c, m)
}
/// Choose the ray origin and geometry mask before tracing from the actor.
pub(super) fn line(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x25f7b0 => {
            c.eax = m.u32(ACTORS)?;
            c.edx = get(m, c.eax, 0x44)?;
            c.esp = sub(c, c.esp, 0x80);
            push(c, m, c.ebx)?;
            c.ebx = actor_offset(get(m, c.esp, 0x88)?);
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x90)?;
            low16(&mut c.eax, get16(m, c.ebp, 0)?);
            push(c, m, c.esi)?;
            c.ebx = add(c, c.ebx, c.edx);
            cmp16(c, c.eax as u16, 5);
            push(c, m, c.edi)?;
            if c.eax as u16 == 5 {
                low8(&mut c.ecx, get8(m, c.ebp, 0x11)?);
                test8(c, c.ecx as u8);
                if c.ecx as u8 == 0 {
                    c.ebp = get(m, c.esp, 0x9c)?;
                    load_ss(c, 0, m.u32(0x45dbfc)?);
                    if !greater(c, 0x25f806, 0, get(m, c.ebp, 24)?)? {
                        c.edi = pop(c, m)?;
                        c.esi = pop(c, m)?;
                        put16(m, c.ebp, 8, 4)?;
                        c.ebp = pop(c, m)?;
                        c.ebx = pop(c, m)?;
                        c.esp = add(c, c.esp, 0x80);
                        return m.ret(c, 12);
                    }
                    c.esi = get(m, c.ebx, 24)?;
                    push(c, m, 0)?;
                    push(c, m, 0)?;
                    c.ebp = add(c, c.ebp, 12);
                    c.edi = at(c.esp, 36);
                    return call(c, m, &[c.ebp, 1], 0x1e3b00, 0x25f826);
                }
            }
            c.esi = logic(c, 0);
            put(m, c.esp, 24, 0)?;
            let kind = c.eax as u16;
            if matches!(kind, 1 | 2) {
                put(m, c.esp, 20, 2)?
            } else {
                low8(&mut c.eax, get8(m, c.ebp, 0x5fc)?);
                test8(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    c.eax = get(m, c.esp, 0x9c)?;
                    for (off, site) in [(0, 0x25f9af), (4, 0x25f9c2), (8, 0x25f9d5)] {
                        load_ss(c, 0, get(m, c.ebp, 0x62c + off)?);
                        sse(c, site, SubSs, 0, get(m, c.eax, 12 + off)?)?;
                        if off == 8 {
                            c.eax = at(c.esp, 28);
                            put(m, c.esp, 20, 3)?;
                            c.esi = at(c.ebp, 0x600);
                        }
                        put(m, c.esp, 28 + off, lane(c, 0))?
                    }
                    return m.call(c, 0x2b400, 0x25f9f7);
                }
                put(m, c.esp, 20, 1)?
            }
            c.edi = logic(c, 0);
            c.eax = get(m, c.esp, 0x94)?;
            return m.call(c, 0x1e1f20, 0x25fa36);
        }
        0x25f826 | 0x25f842 => {
            if pc == 0x25f826 {
                c.edi = get(m, c.esp, 0x9c)?;
                c.eax = m.u32(c.edi)?;
                let dynamic = get8(m, c.eax, 14)? & 8;
                test8(c, dynamic);
                if dynamic != 0 {
                    c.esi = m.u32(0x4e0348)?;
                    c.eax = c.ebp;
                    return m.call(c, 0x272af0, 0x25f842);
                }
                c.ecx = sx(get16(m, c.eax, 18)?)
            } else {
                c.ecx = sx(c.eax as u16)
            }
            c.ebp = get(m, c.ebx, 0x26c)?;
            c.esi = NONE;
            put8(m, c.esp, 16, u8::from(c.ebp != NONE))?;
            c.eax = get16(m, c.ebx, 0x254)?.into();
            c.ebx = add(c, c.ebx, 0x22c);
            if c.eax != 0xffff && c.ecx as u16 != 0xffff {
                cmp16(c, c.ecx as u16, 0xffff);
                return call(c, m, &[c.eax], 0x11c010, 0x25f87a);
            }
        }
        0x25f87a => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.eax = 4;
                return result(c, m);
            }
        }
        0x25f8de => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                c.eax = logic(c, 0);
                return result(c, m);
            }
            // The ray length is computed in extended precision, then scaled as f32.
            x87(
                c,
                m,
                0x0025f8f5,
                &[0xd9, 0x44, 0x24, 0x1c],
                Some(at(c.esp, 28)),
            )?;
            x87(c, m, 0x0025f8f9, &[0xd8, 0x23], Some(c.ebx))?;
            x87(
                c,
                m,
                0x0025f8fb,
                &[0xd9, 0x44, 0x24, 0x20],
                Some(at(c.esp, 32)),
            )?;
            x87(c, m, 0x0025f8ff, &[0xd8, 0x63, 0x04], Some(at(c.ebx, 4)))?;
            x87(
                c,
                m,
                0x0025f902,
                &[0xd9, 0x44, 0x24, 0x24],
                Some(at(c.esp, 36)),
            )?;
            x87(c, m, 0x0025f906, &[0xd8, 0x63, 0x08], Some(at(c.ebx, 8)))?;
            x87(c, m, 0x0025f909, &[0xd9, 0xc0], None)?;
            x87(c, m, 0x0025f90b, &[0xd8, 0xc9], None)?;
            x87(c, m, 0x0025f90d, &[0xd9, 0xc2], None)?;
            x87(c, m, 0x0025f90f, &[0xd8, 0xcb], None)?;
            x87(c, m, 0x0025f911, &[0xde, 0xc1], None)?;
            x87(c, m, 0x0025f913, &[0xd9, 0xc3], None)?;
            x87(c, m, 0x0025f915, &[0xd8, 0xcc], None)?;
            x87(c, m, 0x0025f917, &[0xde, 0xc1], None)?;
            x87(c, m, 0x0025f919, &[0xd9, 0xfa], None)?;
            x87(c, m, 0x0025f91b, &[0xdd, 0xdb], None)?;
            x87(c, m, 0x0025f91d, &[0xdd, 0xd8], None)?;
            x87(c, m, 0x0025f91f, &[0xdd, 0xd8], None)?;
            x87(
                c,
                m,
                0x0025f921,
                &[0xd9, 0x54, 0x24, 0x18],
                Some(at(c.esp, 24)),
            )?;
            x87(
                c,
                m,
                0x0025f925,
                &[0xd9, 0x05, 0xc0, 0xdb, 0x45, 0x00],
                Some(0x45dbc0),
            )?;
            x87(c, m, 0x0025f92b, &[0xdf, 0xf1], None)?;
            x87(c, m, 0x0025f92d, &[0xdd, 0xd8], None)?;

            if c.eflags & 0x41 != 0 {
                load_ss(c, 0, get(m, c.esp, 24)?);
                sse(c, 0x25f937, MulSs, 0, get(m, c.esp, 56)?)?;
                load_ss(c, 1, m.u32(0x45dbc0)?);
                if greater(c, 0x25f945, 1, lane(c, 0))? {
                    c.eax = 2;
                    return result(c, m);
                }
            }
            c.eax = 4;
            return result(c, m);
        }
        0x25f9f7 => {
            c.xmm[1] = c.xmm[0];
            c.xmm[0] = [0; 16];
            c.edi = if greater(c, 0x25f9fd, 1, 0)? {
                put(m, c.esp, 36, 0)?;
                at(c.esp, 28)
            } else {
                at(c.ebx, 0x290)
            };
            c.eax = get(m, c.esp, 0x94)?;
            return m.call(c, 0x1e1f20, 0x25fa36);
        }
        0x25fa36 | 0x25fa5f => {
            if pc == 0x25fa36 {
                cmp(c, c.eax, NONE);
                if c.eax != NONE {
                    c.ecx = m.u32(OBJECTS)?;
                    c.edx = get(m, c.ecx, 0x44)?;
                    c.eax = logic(c, c.eax & 0xffff) * 3;
                    c.eax = get(m, c.edx, c.eax * 4 + 8)?;
                    c.ecx = m.u32(c.eax)?;
                    push(c, m, c.ecx)?;
                    c.ecx = get(m, c.esp, 0x98)?;
                    return m.call(c, 0x1e5280, 0x25fa5f);
                }
            } else if c.eax != 0 && m.u8(c.eax)? & 2 != 0 {
                put(m, c.esp, 20, 2)?
            }
            c.edx = get(m, c.esp, 0x9c)?;
            c.eax = get(m, c.esp, 20)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.ebx, 24)?;
            push(c, m, c.edi)?;
            c.edx = add(c, c.edx, 12);
            c.edi = at(c.esp, 48);
            return call(c, m, &[c.edx, c.eax], 0x1e3b00, 0x25fa8e);
        }
        0x25fa8e | 0x25fb0f => {
            if pc == 0x25fa8e {
                let mode = get16(m, c.esp, 20)?;
                c.edi = get(m, c.esp, 0x9c)?;
                if mode == 2 && get16(m, c.edi, 0x5c)? == 3 {
                    load_ss(c, 0, get(m, c.esp, 48)?);
                    sse(c, 0x25faaa, SubSs, 0, m.u32(0x45dc68)?)?;
                    put(m, c.esp, 48, lane(c, 0))?
                }
                let kind = get16(m, c.ebp, 0)?;
                low16(&mut c.ecx, kind);
                if kind == 2 {
                    c.edx = m.u32(c.edi)?;
                    put(m, c.esp, 24, u32::from(get8(m, c.edx, 14)? & 16 == 0))?
                } else if matches!(kind, 1 | 3) {
                    put(m, c.esp, 24, 1)?
                }
                put8(m, c.esp, 20, u8::from(!matches!(kind, 1 | 2)))?;
                c.eax = m.u32(c.edi)?;
                let dynamic = get8(m, c.eax, 14)? & 8;
                test8(c, dynamic);
                if dynamic != 0 {
                    c.esi = m.u32(0x4e0348)?;
                    c.eax = at(c.esp, 40);
                    return m.call(c, 0x272af0, 0x25fb0f);
                }
                let cluster = get16(m, c.eax, 18)?;
                low16(&mut c.eax, cluster)
            }
            c.ecx = get(m, c.esp, 20)?;
            push(c, m, 0)?;
            push(c, m, c.ecx)?;
            c.ecx = get(m, c.ebx, 0x26c)?;
            c.ebx = get(m, c.ebp, 0x648)?;
            cmp(c, c.ecx, NONE);
            let valid = u8::from(c.ecx != NONE);
            c.ecx = get(m, c.esp, 32)?;
            low8(&mut c.edx, valid);
            c.esi = at(c.ebp, 0x638);
            push(c, m, c.edx)?;
            push(c, m, 1)?;
            push(c, m, c.ecx)?;
            low16(&mut c.ecx, get16(m, c.ebp, 0x660)?);
            c.edx = at(c.esp, 60);
            push(c, m, c.edx)?;
            c.edx = c.eax;
            return m.call(c, 0x1c8df0, 0x25fb4f);
        }
        0x25fb4f => return result(c, m),
        _ => unreachable!(),
    }
    low8(&mut c.ecx, get8(m, c.esp, 16)?);
    test8(c, c.ecx as u8);
    put16(m, c.esp, 88, c.esi as u16)?;
    c.eax = if c.ecx as u8 == 0 {
        0x15808c2f
    } else {
        0x15808c0f
    };
    let base = c.esp;
    for (off, site) in [(0, 0x25f89f), (4, 0x25f8b5), (8, 0x25f8cc)] {
        load_ss(c, 0, get(m, base, 28 + off)?);
        sse(c, site, SubSs, 0, get(m, c.ebx, off)?)?;
        match off {
            0 => {
                c.ecx = at(base, 52);
                push(c, m, c.ecx)?;
                push(c, m, c.esi)?
            }
            4 => {
                push(c, m, c.esi)?;
                c.edx = at(base, 40);
                push(c, m, c.edx)?
            }
            _ => {
                push(c, m, c.ebx)?;
                push(c, m, c.eax)?
            }
        }
        put(m, base, 40 + off, lane(c, 0))?
    }
    m.call(c, 0x1697c0, 0x25f8de)
}

fn leave_nearby(c: &mut CpuAbi, m: &Guest) -> Step {
    clump::restore(c, m)?;
    c.esp = add(c, c.esp, 0xa8);
    m.ret(c, 16)
}
fn next_area(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = at(c.esp, 0x4c);
    m.call(c, 0x205010, 0x260359)
}
fn end_query(c: &mut CpuAbi, m: &mut Guest, found: bool) -> Step {
    if found {
        put8(m, c.esp, 0x13, 1)?
    }
    c.edx = get(m, c.esp, 20)?;
    m.call(c, 0x1cab80, 0x26051d)
}
/// Compute the squared distance after transforming mismatched reference frames.
/// Keep the retail z+y+x addition order.
fn in_range(c: &mut CpuAbi, m: &Guest, transformed: bool) -> Result<bool, GuestFault> {
    let (a, b, sites) = if transformed {
        (at(c.esp, 52), at(c.esp, 64), [0x260419, 0x26041f, 0x260425])
    } else {
        (c.edi, c.ebx, [0x2603e1, 0x2603e5, 0x2603ea])
    };
    for (reg, offset) in [(1, 0), (2, 4), (0, 8)] {
        load_ss(c, reg, get(m, a, offset)?)
    }
    for ((reg, offset), pc) in [(1, 0), (2, 4), (0, 8)].into_iter().zip(sites) {
        sse(c, pc, SubSs, reg, get(m, b, offset)?)?
    }
    if transformed {
        c.esi = get(m, c.esp, 28)?
    }
    c.xmm[3] = c.xmm[2];
    sse(c, 0x260432, MulSs, 3, lane(c, 2))?;
    sse(c, 0x260436, MulSs, 0, lane(c, 0))?;
    c.xmm[2] = c.xmm[1];
    sse(c, 0x26043d, MulSs, 2, lane(c, 1))?;
    load_ss(c, 1, get(m, c.esp, 0xc4)?);
    sse(c, 0x26044a, AddSs, 0, lane(c, 3))?;
    sse(c, 0x26044e, AddSs, 0, lane(c, 2))?;
    c.xmm[2] = c.xmm[1];
    sse(c, 0x260455, MulSs, 2, lane(c, 1))?;
    greater(c, 0x260459, 2, lane(c, 0))
}
/// Iterate the actor's areas, short-circuiting on the first acceptable position.
pub(super) fn nearby(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x2601f0 => {
            c.esp = sub(c, c.esp, 0xa8);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0xb8)?;
            push(c, m, c.esi)?;
            c.ebx = c.eax;
            c.eax = m.u32(ACTORS)?;
            c.esi = actor_offset(c.ebx);
            push(c, m, c.edi)?;
            c.edi = get(m, c.eax, 0x44)?;
            c.eax = m.u32(0x4e0348)?;
            c.edx = get(m, c.eax, 0xc4)?;
            c.esi = add(c, c.esi, c.edi);
            c.ecx = 0;
            put(m, c.esp, 24, c.esi)?;
            if c.edx as i32 > 0 {
                c.ecx = get(m, c.eax, 0xc8)?
            }
            c.edx = get(m, c.esi, 0x30)?;
            low8(&mut c.eax, 0);
            cmp(c, c.edx, NONE);
            put8(m, c.esp, 19, 0)?;
            if c.edx == NONE {
                return leave_nearby(c, m);
            }
            if (c.ebp as i32) < 0 || {
                let limit = m.u32(c.ecx)?;
                cmp(c, c.ebp, limit);
                c.ebp as i32 >= limit as i32
            } {
                low8(&mut c.ecx, get8(m, c.esi, 0x229)?);
                test8(c, c.ecx as u8);
                if c.ecx as u8 == 0 {
                    return leave_nearby(c, m);
                }
            }
            return m.call(c, 0x1caae0, 0x260263);
        }
        0x260263 | 0x26032d => {
            if pc == 0x260263 {
                put(m, c.esp, 20, c.eax)?;
                low8(&mut c.eax, get8(m, c.esi, 0x229)?);
                if c.eax as u8 == 0 {
                    load_ss(c, 0, get(m, c.esp, 0xc8)?);
                    c.xmm[1] = [0; 16];
                    if greater(c, 0x260281, 0, 0)? {
                        c.eax = logic(c, 0);
                        c.ecx = 20;
                        c.edi = at(c.esp, 104);
                        while c.ecx != 0 {
                            m.set_u32(c.edi, 0)?;
                            c.edi = at(c.edi, stride(c));
                            c.ecx -= 1
                        }
                        c.ecx = get(m, c.esi, 84)?;
                        return m.call(c, 0x1e4a50, 0x26029f);
                    }
                }
            }
            c.edx = get(m, c.esi, 0x26c)?;
            c.eax = 0;
            cmp(c, c.edx, NONE);
            let valid = u32::from(c.edx != NONE);
            low16(&mut c.edx, get16(m, c.esi, 48)?);
            c.eax = valid;
            c.esi = at(c.esp, 76);
            return call(c, m, &[valid, 15], 0x204ec0, 0x26034b);
        }
        0x26029f => {
            load_ss(c, 2, get(m, c.eax, 4)?);
            c.ecx = logic(c, NONE);
            put(m, c.esp, 112, NONE)?;
            put(m, c.esp, 116, NONE)?;
            c.ecx = get(m, c.esp, 0xbc)?;
            for off in [0, 4] {
                c.edx = get(m, c.ecx, off)?;
                put(m, c.esp, 124 + off, c.edx)?
            }
            c.edx = get(m, c.ecx, 8)?;
            c.ecx = get(m, c.ecx, 12)?;
            low8(&mut c.eax, 1);
            push(c, m, c.ebx)?;
            c.edi = at(c.esp, 80);
            put(m, c.esp, 108, lane(c, 2))?;
            put8(m, c.esp, 112, 1)?;
            put(m, c.esp, 184, lane(c, 1))?;
            put8(m, c.esp, 124, 1)?;
            put(m, c.esp, 136, c.edx)?;
            put(m, c.esp, 140, c.ecx)?;
            put(m, c.esp, 144, c.ebp)?;
            put8(m, c.esp, 177, 1)?;
            put(m, c.esp, 180, lane(c, 0))?;
            return m.call(c, 0x1f9240, 0x260314);
        }
        0x260314 => {
            c.eax = get(m, c.esp, 20)?;
            push(c, m, 0)?;
            c.edx = at(c.esp, 108);
            push(c, m, c.edx)?;
            c.ebx = c.edi;
            c.ecx = logic(c, 0);
            return m.call(c, 0x271300, 0x260328);
        }
        0x260328 => return m.call(c, 0x2715a0, 0x26032d),
        0x26034b => return next_area(c, m),
        0x260359 => {
            cmp16(c, c.eax as u16, 0xffff);
            if c.eax as u16 == 0xffff {
                return end_query(c, m, false);
            }
            c.esi = u32::from(get16(m, c.esp, 82)?) * 56;
            c.ebp = sx(get16(m, c.esp, 78)?);
            c.ecx = m.u32(0x4e0350)?;
            c.ebp = c.ebp.wrapping_mul(0x88);
            c.edx = get(m, c.ecx, 0x16c)?;
            c.eax = get(m, at(c.esi, c.edx), 52)?;
            c.esi = add(c, c.esi, c.edx);
            c.edx = sx(get16(m, at(c.ebp, c.eax), 58)?);
            c.ebp = add(c, c.ebp, c.eax);
            c.ecx = get16(m, c.ebp, 56)?.into();
            c.eax = sx(c.ecx as u16);
            c.edx = add(c, c.edx, c.eax);
            cmp(c, c.eax, c.edx);
            put(m, c.esp, 28, c.esi)?;
            put(m, c.esp, 32, c.ecx)?;
            if c.eax as i32 >= c.edx as i32 {
                return next_area(c, m);
            }
        }
        0x2603fc => {
            c.eax = at(c.esp, 52);
            c.esi = c.edi;
            return m.call(c, 0x210850, 0x260407);
        }
        0x260407 => {}
        0x26047b => {
            c.edx = m.u32(0x470fa0)?;
            c.eax = get(m, c.esp, 24)?;
            load_ss(c, 0, get(m, c.esp, 48)?);
            c.ebx = get(m, c.eax, 24)?;
            sse(c, 0x26048e, AddSs, 0, m.u32(0x45dc68)?)?;
            push(c, m, 0)?;
            push(c, m, c.edx)?;
            push(c, m, c.edi)?;
            c.eax = at(c.esp, 52);
            put(m, c.esp, 60, lane(c, 0))?;
            return m.call(c, 0x29e050, 0x2604a9);
        }
        0x2604a9 => {
            test8(c, c.eax as u8);
            if c.eax as u8 != 0 {
                return end_query(c, m, true);
            }
            c.esi = get(m, c.esp, 28)?
        }
        0x2604dc => {
            load_ss(c, 0, get(m, c.esp, 0xc8)?);
            if greater(c, 0x2604e5, 0, get(m, c.esp, 36)?)? {
                return end_query(c, m, true);
            }
        }
        0x26051d => {
            low8(&mut c.eax, get8(m, c.esp, 19)?);
            return leave_nearby(c, m);
        }
        _ => unreachable!(),
    }
    let mut transformed = pc == 0x260407;
    let mut advance = matches!(pc, 0x2604a9 | 0x2604dc);
    loop {
        if advance {
            c.ecx = get(m, c.esp, 32)?;
            c.edx = sx(get16(m, c.ebp, 56)?);
            c.edi = sx(get16(m, c.ebp, 58)?);
            c.ecx = at(c.ecx, 1);
            c.eax = sx(c.ecx as u16);
            c.edx = add(c, c.edx, c.edi);
            cmp(c, c.eax, c.edx);
            put(m, c.esp, 32, c.ecx)?;
            if c.eax as i32 >= c.edx as i32 {
                return next_area(c, m);
            }
        }
        advance = true;
        if !transformed {
            if (c.ecx as i16) < 0 || c.eax as i32 >= get(m, c.esi, 40)? as i32 {
                continue;
            }
            c.edx = get(m, c.esi, 44)?;
            c.ebx = get(m, c.esp, 0xbc)?;
            c.eax = add(c, c.eax << 5, c.edx);
            c.edi = c.eax;
            low16(&mut c.eax, get16(m, c.ebx, 12)?);
            let frame = get16(m, c.edi, 12)?;
            cmp16(c, c.eax as u16, frame);
            if c.eax as u16 != frame {
                c.eax = at(c.esp, 64);
                c.esi = c.ebx;
                return m.call(c, 0x210850, 0x2603fc);
            }
        }
        let close = in_range(c, m, transformed)?;
        transformed = false;
        if !close {
            continue;
        }
        c.ecx = get(m, c.esp, 24)?;
        low8(&mut c.eax, get8(m, c.ecx, 0x229)?);
        test8(c, c.eax as u8);
        if c.eax as u8 != 0 {
            c.eax = at(c.esp, 40);
            c.esi = c.ebx;
            return m.call(c, 0x210850, 0x26047b);
        }
        load_ss(c, 0, get(m, c.esp, 0xc8)?);
        if !greater(c, 0x2604bc, 0, m.u32(0x45dbd8)?)? {
            return end_query(c, m, true);
        }
        c.edx = get(m, c.edi, 20)?;
        push(c, m, 0)?;
        push(c, m, 0)?;
        c.ecx = at(c.esp, 44);
        push(c, m, c.ecx)?;
        c.ecx = get(m, c.esp, 32)?;
        c.eax = c.edi;
        return m.call(c, 0x270750, 0x2604dc);
    }
}
