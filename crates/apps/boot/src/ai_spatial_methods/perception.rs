//! Evaluate unit, projectile and swarm relevance to a clump.
use super::clump::{clump_offset, prop_offset, restore};
use super::*;

pub(super) fn consider(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x269e60 => {
            c.esp = sub(c, c.esp, 20);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.esp, 0x24)?;
            push(c, m, c.edi)?;
            c.ebx = 0;
            push(c, m, NONE)?;
            c.eax = c.esi;
            c.ebp = logic(c, 0);
            put8(m, c.esp, 0x17, 0)?;
            return m.call(c, 0x0badc0, 0x269e7c);
        }
        0x269e7c => {
            c.ecx = get(m, c.esp, 0x34)?;
            c.edi = c.eax;
            if c.edi == 0 {
                return publish(c, m);
            }
            if c.ecx != 0 {
                c.edx = m.u32(0x4de2fc)?;
                c.eax = c.esi & 0xffff;
                let slot = 0x4de300 + c.eax * 4;
                if m.u32(slot)? == c.edx {
                    return publish(c, m);
                }
                m.set_u32(slot, c.edx)?
            }
            c.eax = get(m, c.esp, 0x30)?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = m.u32(PROPS)?;
                c.edx = get(m, c.ecx, 0x44)?;
                c.ecx = m.u32(TIME)?;
                c.eax = get(m, at(c.edx, prop_offset(c.eax)), 16)?;
                let tick = get(m, c.ecx, 8)?;
                cmp(c, c.eax, tick);
                put8(m, c.esp, 0x38, u8::from(c.eax as i32 > tick as i32))?;
            }
            c.eax = get(m, c.esp, 0x28)?;
            c.esi = at(c.esp, 24);
            return m.call(c, 0x0b9dd0, 0x269eeb);
        }
        0x269eeb => {
            c.esi = get(m, c.esp, 0x2c)?;
            for (i, pc) in [(2, 0x269ef5), (1, 0x269f00), (0, 0x269f0b)] {
                let offset = 4 * i as u32;
                load_ss(c, i, get(m, c.esp, 24 + offset)?);
                sse(c, pc, SubSs, i, get(m, c.esi, 4 + offset)?)?;
            }
            let known = get8(m, c.esp, 0x38)?;
            low8(&mut c.eax, known);
            test8(c, known);
            c.xmm[3] = c.xmm[2];
            sse(c, 0x269f19, MulSs, 3, lane(c, 2))?;
            c.xmm[2] = c.xmm[1];
            sse(c, 0x269f20, MulSs, 2, lane(c, 1))?;
            c.xmm[1] = c.xmm[0];
            sse(c, 0x269f27, AddSs, 3, lane(c, 2))?;
            sse(c, 0x269f2b, MulSs, 1, lane(c, 0))?;
            sse(c, 0x269f2f, AddSs, 3, lane(c, 1))?;
            put(m, c.esp, 20, lane(c, 3))?;
            if known == 0 {
                x87(
                    c,
                    m,
                    0x00269f3b,
                    &[0xd9, 0x44, 0x24, 0x14],
                    Some(at(c.esp, 20)),
                )?;
                x87(
                    c,
                    m,
                    0x00269f3f,
                    &[0xdd, 0x05, 0x48, 0xe1, 0x45, 0x00],
                    Some(0x45e148),
                )?;
                x87(c, m, 0x00269f45, &[0xdf, 0xf1], None)?;
                x87(c, m, 0x00269f47, &[0xdd, 0xd8], None)?;

                if c.eflags & 0x41 != 0 {
                    return publish(c, m);
                }
            }
            c.eax = get8(m, c.edi, 0xaa)? as i8 as u32;
            cmp(c, c.eax, 12);
            if c.eax <= 12 {
                c.edx = match c.eax {
                    0 => 0,
                    1 => 1,
                    5 => 2,
                    12 => 3,
                    _ => 4,
                };
            }
            match c.eax {
                1 if get(m, c.edi, 0x12c)? == NONE => {
                    c.ebp = 1;
                    c.ebx = 4
                }
                0 | 1 => return unit(c, m),
                5 => {
                    c.ecx = (m.u32(c.edi)? & 0xffff) << 4;
                    c.edx = m.u32(0x4e3b44)?;
                    c.eax = get(m, at(c.ecx, c.edx), 8)?;
                    load_ss(c, 0, get(m, c.eax, 0xd0)?);
                    if greater(c, 0x26a157, 0, m.u32(0x45dbd8)?)? {
                        let allowed = if get(m, c.edi, 20)? == NONE {
                            true
                        } else {
                            c.ecx = get(m, c.edi, 0x12c)? >> 5;
                            c.ecx & 1 != 0
                        };
                        if allowed {
                            c.ebp = 3;
                            c.ebx = 3
                        }
                    }
                }
                12 => {
                    c.eax = get(m, c.edi, 0x134)?;
                    if c.eax == 0 {
                        c.eax = sx(get16(m, c.edi, 0x13a)?);
                        let team = get16(m, c.esi, 0x12)?;
                        low16(&mut c.esi, team);
                        low16(&mut c.ecx, get16(m, c.edi, 0x12e)?);
                        c.eax = add(c, c.eax, c.edi);
                        put(m, c.esp, 24, c.eax)?;
                        return m.call(c, 0x1df560, 0x26a07c);
                    }
                }
                _ => put8(m, c.esp, 0x13, 1)?,
            }
        }
        0x26a008 => {
            c.esi = get(m, c.esp, 0x2c)?;
            return classify(c, m);
        }
        0x26a07c => {
            if c.eax as u8 != 0 {
                c.ebx = 1;
                c.ebp = 3
            } else {
                c.ebx = 2;
                c.ebp = 0
            }
            c.eax = get(m, get(m, c.esp, 24)?, 8)?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.ecx = m.u32(0x5044c8)?;
                c.edx = get(m, c.ecx, 0x44)?;
                c.eax = crate::callback_abi::imul(c, c.eax & 0xffff, 0x34);
                c.eax = get(m, at(c.eax, c.edx), 0x18)?;
                c.edx = at(c.esp, 24);
                put(m, c.esp, 28, NONE)?;
                put(m, c.esp, 24, c.eax)?;
                return m.call(c, 0x290c80, 0x26a0c9);
            }
            c.esi = get(m, c.esp, 0x2c)?;
        }
        0x26a0c9 | 0x26a0e2 => {
            logic(c, c.eax);
            if c.eax != 0 {
                c.eax = get(m, c.esp, 28)?;
                return m.call(c, 0x0bec70, 0x26a0d9);
            }
            c.esi = get(m, c.esp, 0x2c)?
        }
        0x26a0d9 => {
            c.edx = at(c.esp, 24);
            return m.call(c, 0x290c80, 0x26a0e2);
        }
        _ => {
            test8(c, c.eax as u8);
            return attenuate(c, m, c.eax as u8 != 0);
        }
    }
    range(c, m)
}

fn unit(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ebx = u32::from(get8(m, c.edi, 0x10a)? >> 2 & 1);
    c.eax = get(m, c.edi, 0x12c)?;
    put8(m, c.esp, 0x12, 0)?;
    if c.eax != NONE {
        c.ecx = m.u32(ACTORS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = actor_offset(c.eax);
        let team = get16(m, at(c.eax, c.edx), 0x24)?;
        low16(&mut c.eax, team)
    } else {
        c.eax = get(m, c.edi, 0x13c)?;
        if c.eax != NONE {
            c.ecx = m.u32(0x4e8c24)?;
            c.edx = get(m, c.ecx, 0x44)?;
            c.eax = (c.eax & 0xffff) * 0x21c;
            let team = get8(m, at(c.eax, c.edx), 0xc0)? as i8 as u16;
            low16(&mut c.eax, team);
            put8(m, c.esp, 0x12, 1)?
        } else {
            low16(&mut c.eax, get16(m, c.edi, 0x138)?)
        }
    }
    low16(&mut c.ecx, get16(m, c.esi, 0x12)?);
    cmp16(c, c.eax as u16, c.ecx as u16);
    if c.eax as u16 != c.ecx as u16 {
        c.esi = c.ecx;
        c.ecx = c.eax;
        return m.call(c, 0x1df560, 0x26a008);
    }
    low8(&mut c.eax, 0);
    classify(c, m)
}

fn classify(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let hostile = c.eax as u8 != 0;
    if c.ebx as u8 != 0 {
        c.ebp = 1;
        c.eax = if hostile { 6 } else { 7 };
        c.ebx = c.eax;
    } else if hostile {
        c.ebp = 3;
        c.ebx = 1
    } else {
        c.ebx = 2;
        if get8(m, c.esp, 0x12)? != 0 {
            c.ebp = 3
        }
    }
    range(c, m)
}
fn range(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let known = get8(m, c.esp, 0x38)?;
    low8(&mut c.eax, known);
    test8(c, known);
    if known != 0 {
        return publish(c, m);
    }
    test16(c, c.ebp as u16);
    if c.ebp as i16 <= 0 {
        return publish(c, m);
    }
    x87(
        c,
        m,
        0x0026a0ff,
        &[0xd9, 0x44, 0x24, 0x14],
        Some(at(c.esp, 20)),
    )?;

    c.ecx = get(m, c.esp, 0x30)?;
    cmp(c, c.ecx, NONE);
    x87(c, m, 0x0026a10a, &[0xd9, 0xfa], None)?;
    x87(
        c,
        m,
        0x0026a10c,
        &[0xd9, 0x5c, 0x24, 0x38],
        Some(at(c.esp, 0x38)),
    )?;

    if c.ecx != NONE {
        return m.call(c, 0x26add0, 0x26a117);
    }
    attenuate(c, m, false)
}
fn attenuate(c: &mut CpuAbi, m: &mut Guest, acknowledged: bool) -> Step {
    let (site, weight) = if acknowledged {
        (0x26a120, 0x45dcf8)
    } else {
        (0x26a193, 0x45dc64)
    };
    load_ss(c, 0, get(m, c.esi, 0x2c)?);
    sse(c, site, MulSs, 0, m.u32(weight)?)?;
    load_ss(c, 1, get(m, c.esp, 0x38)?);
    sse(c, site + 14, DivSs, 1, lane(c, 0))?;
    let ratio = lane(c, 1);
    let steps = ir::interp::sse_op(&mut c.mxcsr, SseOp::Cvttss2si, &[ratio.into()])
        .map_err(|_| simd_fault(site + 18))? as u32;
    if acknowledged {
        c.edx = steps
    } else {
        c.eax = steps
    }
    c.ebp = c.ebp.wrapping_sub(steps);
    if c.ebp as i16 <= 0 {
        c.ebp = 0
    }
    publish(c, m)
}
fn publish(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = get(m, c.esp, 0x34)?;
    if c.ecx != 0 {
        let skip = get8(m, c.esp, 0x13)?;
        low8(&mut c.eax, skip);
        if skip == 0 {
            c.edx = get(m, c.esp, 0x30)?;
            c.eax = get(m, c.esp, 0x28)?;
            put16(m, c.ecx, 0, c.ebx as u16)?;
            put(m, c.ecx, 12, c.edx)?;
            put(m, c.ecx, 4, c.eax)?;
            put16(m, c.ecx, 8, c.ebp as u16)?;
        }
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    low16(&mut c.eax, c.ebp as u16);
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 20);
    m.ret(c, 20)
}

/// Two histograms of the actor state. The first is cumulative and the
/// second counts exact matches. A higher-priority transition gets the
/// first opportunity to replace the current clump behavior.
pub(super) fn behavior(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26b290 => {
            c.esp = sub(c, c.esp, 0x68);
            c.ecx = m.u32(CLUMPS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 0x74)?;
            c.ebx = m.u32(ACTORS)?;
            push(c, m, c.esi)?;
            c.esi = at(clump_offset(c.ebp), c.edx);
            c.eax = 0;
            c.ecx = logic(c, 0);
            for i in 0..12 {
                put(m, c.esp, 12 + 4 * i, 0)?;
                put(m, c.esp, 0x40 + 4 * i, 0)?
            }
            push(c, m, c.edi)?;
            put(m, c.esp, 0x40, 0)?;
            put(m, c.esp, 0x74, 0)?;
            c.edi = get(m, c.esi, 0x18)?;
            while c.edi != NONE {
                c.ecx = get(m, c.ebx, 0x44)?;
                c.eax = at(actor_offset(c.edi), c.ecx);
                c.edi = get(m, c.eax, 0x80)?;
                c.ecx = sx(get16(m, c.eax, 0x328)?);
                histograms(c, m)?;
            }
            let count = get16(m, c.esi, 0x10)?;
            low16(&mut c.eax, count);
            test16(c, count);
            if count as i16 > 0 {
                for i in 0..13 {
                    let site = if i < 8 { 0x26b3f0 + i * 0x30 } else { 0x26b57a };
                    if i >= 8 {
                        c.eax = i * 4
                    }
                    for j in 0..2 {
                        let pc = site + j * 0x18;
                        let offset = if j == 0 { 0x44 } else { 0x10 } + i * 4;
                        let denominator = sx(get16(m, c.esi, 0x10)?);
                        match if i < 8 { (i * 2 + j) % 3 } else { j + 1 } {
                            0 => c.eax = denominator,
                            1 => c.ecx = denominator,
                            _ => c.edx = denominator,
                        }
                        load_ss(c, 1, get(m, c.esp, offset)?);
                        sse(c, pc, Cvtsi2ss, 0, denominator)?;
                        sse(c, pc + 4, DivSs, 1, lane(c, 0))?;
                        put(m, c.esp, offset, lane(c, 1))?;
                    }
                    if i >= 8 {
                        c.eax = at(c.eax, 4);
                        cmp(c, c.eax, 0x34)
                    }
                }
            }
            c.edi = 3;
            let priority = get16(m, c.esi, 0x26)?;
            cmp16(c, priority, c.edi as u16);
            if (priority as i16) < 3 {
                c.ebx = 0x470fd4;
                return transitions(c, m);
            }
            return current(c, m);
        }
        0x26b5cb => {
            test8(c, c.eax as u8);
            if c.eax as u8 == 0 {
                if advance_transition(c, m)? {
                    return transitions(c, m);
                }
                return current(c, m);
            }
            cmp16(c, c.edi as u16, 0xffff);
            c.eax = c.edi;
            if c.edi as u16 == 0xffff {
                return current(c, m);
            }
        }
        _ => {}
    }
    if c.eax as u16 != 0xffff && c.eax as u16 != get16(m, c.esi, 0x26)? {
        c.ecx = m.u32(TIME)?;
        c.edx = get(m, c.ecx, 8)?;
        put(m, c.esi, 0x28, c.edx)?;
        put16(m, c.esi, 0x26, c.eax as u16)?;
    }
    restore(c, m)?;
    c.esp = add(c, c.esp, 0x68);
    m.ret(c, 4)
}

fn histograms(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.edx = at(c.ecx, 1);
    c.eax = 0;
    cmp(c, c.edx, 4);
    if c.edx as i32 >= 4 {
        c.edx = c.ecx - 3;
        loop {
            let base = at(c.esp, c.eax * 4 + 16);
            x87(c, m, 0x0026b370, &[0xd9, 0x44, 0x84, 0x10], Some(base))?;

            c.eax += 4;
            cmp(c, c.eax, c.edx);
            x87(
                c,
                m,
                0x0026b379,
                &[0xdc, 0x05, 0xc0, 0xdc, 0x45, 0x00],
                Some(0x45dcc0),
            )?;
            x87(c, m, 0x0026b37f, &[0xd9, 0x1c, 0x84], Some(base))?;
            x87(
                c,
                m,
                0x0026b382,
                &[0xd9, 0x44, 0x84, 0x04],
                Some(at(base, 4)),
            )?;
            x87(
                c,
                m,
                0x0026b386,
                &[0xdc, 0x05, 0xc0, 0xdc, 0x45, 0x00],
                Some(0x45dcc0),
            )?;
            x87(
                c,
                m,
                0x0026b38c,
                &[0xd9, 0x5c, 0x84, 0x04],
                Some(at(base, 4)),
            )?;
            x87(
                c,
                m,
                0x0026b390,
                &[0xd9, 0x44, 0x84, 0x08],
                Some(at(base, 8)),
            )?;
            x87(
                c,
                m,
                0x0026b394,
                &[0xdc, 0x05, 0xc0, 0xdc, 0x45, 0x00],
                Some(0x45dcc0),
            )?;
            x87(
                c,
                m,
                0x0026b39a,
                &[0xd9, 0x5c, 0x84, 0x08],
                Some(at(base, 8)),
            )?;
            x87(
                c,
                m,
                0x0026b39e,
                &[0xd9, 0x44, 0x84, 0x0c],
                Some(at(base, 12)),
            )?;
            x87(
                c,
                m,
                0x0026b3a2,
                &[0xdc, 0x05, 0xc0, 0xdc, 0x45, 0x00],
                Some(0x45dcc0),
            )?;
            x87(
                c,
                m,
                0x0026b3a8,
                &[0xd9, 0x5c, 0x84, 0x0c],
                Some(at(base, 12)),
            )?;

            if c.eax > c.edx {
                break;
            }
        }
    }
    cmp(c, c.eax, c.ecx);
    while (c.eax as i32) <= c.ecx as i32 {
        let base = at(c.esp, c.eax * 4 + 16);
        x87(c, m, 0x0026b3b2, &[0xd9, 0x44, 0x84, 0x10], Some(base))?;

        c.eax += 1;
        cmp(c, c.eax, c.ecx);
        x87(
            c,
            m,
            0x0026b3b9,
            &[0xdc, 0x05, 0xc0, 0xdc, 0x45, 0x00],
            Some(0x45dcc0),
        )?;
        x87(c, m, 0x0026b3bf, &[0xd9, 0x5c, 0x84, 0x0c], Some(base))?;
    }
    let exact = at(c.esp, at(c.ecx.wrapping_mul(4), 0x44));
    x87(c, m, 0x0026b3c5, &[0xd9, 0x44, 0x8c, 0x44], Some(exact))?;

    c.eax = exact;
    x87(
        c,
        m,
        0x0026b3cd,
        &[0xdc, 0x05, 0xc0, 0xdc, 0x45, 0x00],
        Some(0x45dcc0),
    )?;
    x87(c, m, 0x0026b3d3, &[0xd9, 0x18], Some(exact))?;

    Ok(())
}

fn transitions(c: &mut CpuAbi, m: &mut Guest) -> Step {
    loop {
        c.eax = logic(c, m.u32(c.ebx)?);
        if c.eax != 0 {
            c.ecx = at(c.esp, 16);
            push(c, m, c.ecx)?;
            c.edx = at(c.esp, 0x48);
            return call(c, m, &[c.edx, c.ebp], c.eax, 0x26b5cb);
        }
        if !advance_transition(c, m)? {
            return current(c, m);
        }
    }
}

// Missing and rejected callbacks share the same priority check.
// Its flags reach the current behavior's callback unchanged.
fn advance_transition(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = sx(get16(m, c.esi, 0x26)?);
    c.edi = c.edi.wrapping_sub(1);
    c.ebx = c.ebx.wrapping_sub(12);
    cmp(c, c.edi, c.eax);
    Ok(c.edi as i32 > c.eax as i32)
}

fn current(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = sx(get16(m, c.esi, 0x26)?);
    c.edx = at(c.esp, 16);
    c.ecx = c.eax.wrapping_mul(3);
    push(c, m, c.edx)?;
    c.eax = at(c.esp, 0x48);
    push(c, m, c.eax)?;
    push(c, m, c.ebp)?;
    let callback = get(m, 0x470fb4, c.ecx.wrapping_mul(4))?;
    m.call(c, callback, 0x26b5fe)
}

const FRAME: u32 = 0x6a4;
const ACTIVE_COUNT: u32 = 0x14;
const NEXT: u32 = 0x18;
const CANDIDATES: u32 = 0x74;
fn item(c: &CpuAbi, i: u32) -> u32 {
    at(c.esp, at(CANDIDATES, sx(i as u16) << 4))
}

pub(super) fn update(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x269870 => {
            c.esp = sub(c, c.esp, FRAME);
            c.ecx = m.u32(CLUMPS)?;
            load_ss(c, 0, m.u32(0x45dc94)?);
            push(c, m, c.ebx)?;
            c.ebx = m.u32(0x4e0348)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.ecx, 0x44)?;
            c.eax = clump_offset(c.eax);
            push(c, m, c.esi)?;
            c.ebp = at(c.ebp, c.eax);
            push(c, m, c.edi)?;
            c.edi = 0;
            put(m, c.esp, 16, 0)?;
            c.esi = get(m, c.ebp, 24)?;
            put(m, c.esp, 28, c.eax)?;
            put(m, c.esp, 32, c.ebp)?;
            put(m, c.esp, NEXT, 0)?;
            put(m, c.esp, ACTIVE_COUNT, 0)?;
        }
        0x2698e2 => {
            if c.eax != c.edi {
                load_ss(c, 1, get(m, c.eax, 4)?);
                if greater(c, 0x2698eb, 1, lane(c, 0))? {
                    c.xmm[0] = c.xmm[1]
                }
            }
        }
        0x269afc | 0x269b09 => {
            if pc == 0x269afc {
                let minimum = get16(m, c.ebp, 0x24)?;
                cmp16(c, c.eax as u16, minimum);
                if (c.eax as i16) < minimum as i16 {
                    return call(c, m, &[c.edi, c.ebp], 0x26aaf0, 0x269b09);
                }
                bump(c, m, 16)?;
            }
            return existing(c, m);
        }
        0x269b3f | 0x269b7b => {
            logic(c, c.eax);
            if c.eax == 0 {
                c.ecx = sx(get16(m, c.esp, 16)?);
                push(c, m, 0x269da0)?;
                push(c, m, 16)?;
                push(c, m, c.ecx)?;
                c.edx = at(c.esp, 0x80);
                push(c, m, c.edx)?;
                m.set_u8(0x4de2f8, 0)?;
                return m.call(c, 0x321460, 0x269ba0);
            }
            c.eax = sx(get16(m, c.eax, 0x2c)?);
            c.ecx = c.eax & 31;
            c.edx = 1 << c.ecx;
            c.eax = ((c.eax as i32) >> 5) as u32;
            let visible = get(m, at(c.esp, c.eax.wrapping_mul(4)), 0x34)? & c.edx;
            logic(c, visible);
            if visible != 0 {
                c.edx = get(m, c.esp, 0x2c)?;
                c.eax = at(c.esp, 16);
                push(c, m, c.eax)?;
                c.ecx = at(c.esp, 0x78);
                return call(c, m, &[c.ecx, c.ebp, c.edx], 0x269de0, 0x269b71);
            }
            return next_object(c, m);
        }
        0x269b71 => return next_object(c, m),
        0x269ba0 => {
            c.esp = add(c, c.esp, 16);
            c.ebx = at(c.esp, CANDIDATES);
            return apply(c, m, false);
        }
        0x269be6 => {
            c.esi = c.eax;
            if c.esi != NONE {
                c.ecx = m.u32(PROPS)?;
                c.edx = get(m, c.ecx, 0x44)?;
                low16(&mut c.ecx, get16(m, c.ebx, 0)?);
                c.eax = get16(m, c.ebx, 8)?.into();
                c.edi = add(c, prop_offset(c.esi), c.edx);
                c.edx = c.ebp;
                push(c, m, c.eax)?;
                c.eax = get(m, c.ebx, 4)?;
                return m.call(c, 0x26a310, 0x269c1e);
            }
            return apply(c, m, true);
        }
        0x269c1e => {
            push(c, m, c.esi)?;
            c.eax = c.ebp;
            return m.call(c, 0x26a960, 0x269c26);
        }
        0x269c26 => {
            bump(c, m, ACTIVE_COUNT)?;
            c.edi = get(m, c.esp, NEXT)?;
            return apply(c, m, true);
        }
        0x269ce0 => {
            if sync_location(c, m)? {
                return m.call(c, 0x25ccd0, 0x269d07);
            }
            return switched(c, m);
        }
        0x269d07 => return switched(c, m),
        _ => {
            c.edi = at(c.edi, 1);
            c.ebx = item(c, c.edi);
            return discard(c, m);
        }
    }
    if c.esi != NONE {
        c.edx = m.u32(ACTORS)?;
        c.eax = get(m, c.edx, 0x44)?;
        c.ecx = add(c, actor_offset(c.esi), c.eax);
        c.eax = c.esi;
        c.esi = get(m, c.ecx, 0x80)?;
        return m.call(c, 0x1e51a0, 0x2698e2);
    }
    visibility_union(c, m)?;
    mark_members(c, m)?;
    c.eax = m.u32(CLUMPS)?;
    c.ecx = get(m, c.eax, 0x44)?;
    c.edx = get(m, c.esp, 28)?;
    c.esi = get(m, at(c.edx, c.ecx), 20)?;
    existing(c, m)
}

fn visibility_union(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    low16(&mut c.esi, get16(m, 0x4686c4, 0)?);
    put(m, c.ebp, 0x2c, lane(c, 0))?;
    let count = get(m, c.ebx, 0x9c)?;
    let words = ((at(count, 31) as i32) >> 5) as u32;
    c.ecx = words & 0x3fffffff;
    c.eax = 0;
    c.edi = at(c.esp, 0x34);
    while c.ecx != 0 {
        m.set_u32(c.edi, 0)?;
        c.edi = at(c.edi, stride(c));
        c.ecx -= 1;
    }
    let pool = get(m, m.u32(CLUMPS)?, 0x44)?;
    let mut member = get(m, at(pool, get(m, c.esp, 28)?), 24)?;
    while member != NONE {
        let actor = at(get(m, m.u32(ACTORS)?, 0x44)?, actor_offset(member));
        let cluster = sx(get16(m, actor, 0x254)?);
        member = get(m, actor, 0x80)?;
        if cluster as i32 >= 0 && (cluster as i32) < count as i32 {
            let row = at(
                get(m, c.ebx, 0x58)?,
                words.wrapping_mul(cluster).wrapping_mul(4),
            );
            for i in (0..words).rev() {
                let mask = get(m, row, 4 * i)?;
                let word = at(c.esp, 0x34 + 4 * i);
                let combined = m.u32(word)? | mask;
                m.set_u32(word, combined)?;
            }
        } else {
            put(m, actor, 0x250, NONE)?;
            put16(m, actor, 0x254, 0xffff)?;
            put16(m, actor, 0x256, c.esi as u16)?;
        }
    }
    Ok(())
}

fn mark_members(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    let mut generation = at(m.u32(0x4de2fc)?, 1);
    c.ebx = m.u32(OBJECTS)?;
    m.set_u32(0x4de2fc, generation)?;
    m.set_u8(0x4de2f8, 1)?;
    let pool = get(m, m.u32(CLUMPS)?, 0x44)?;
    c.edi = get(m, at(pool, get(m, c.esp, 28)?), 24)?;
    while c.edi != NONE {
        let actor = at(get(m, m.u32(ACTORS)?, 0x44)?, actor_offset(c.edi));
        c.edi = get(m, actor, 0x80)?;
        if get8(m, actor, 7)? != 0 {
            let mut member = memory::swarm_head(m, get(m, actor, 28)?)?;
            while member != NONE {
                let next = memory::next_member(m, get(m, c.ebx, 0x44)?, member)?;
                memory::mark(m, member, &mut generation)?;
                member = next;
            }
        } else {
            memory::mark(m, get(m, actor, 24)?, &mut generation)?
        }
    }
    Ok(())
}

fn bump(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Fault {
    let current = get(m, c.esp, offset)?;
    put(m, c.esp, offset, at(current, 1))
}

fn existing(c: &mut CpuAbi, m: &mut Guest) -> Step {
    cmp(c, c.esi, NONE);
    if c.esi != NONE {
        c.ecx = m.u32(PROPS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = at(prop_offset(c.esi), c.edx);
        c.edx = sx(get16(m, c.esp, 16)?);
        push(c, m, 0)?;
        let bits = c.edx;
        c.edx = logic(c, bits << 4);
        c.eflags |= (bits >> 28) & 1;
        c.eflags_defined &= !0x800;
        c.ecx = at(at(c.esp, c.edx), 0x78);
        push(c, m, c.ecx)?;
        c.edi = c.esi;
        c.esi = get(m, c.eax, 20)?;
        c.eax = get(m, c.eax, 8)?;
        return call(c, m, &[c.edi, c.ebp, c.eax], 0x269e60, 0x269afc);
    }
    c.edx = at(c.esp, 0x24);
    push(c, m, c.edx)?;
    put(m, c.esp, 0x34, 0x86868686)?;
    put(m, c.esp, 0x28, 0x1023)?;
    put8(m, c.esp, 0x2c, 0)?;
    put16(m, c.esp, 0x2e, 0)?;
    put(m, c.esp, 0x30, NONE)?;
    m.call(c, 0x0baeb0, 0x269b3f)
}
fn next_object(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = at(c.esp, 0x24);
    call(c, m, &[c.eax], 0x0baeb0, 0x269b7b)
}

fn switched(c: &mut CpuAbi, m: &mut Guest) -> Step {
    low16(&mut c.edx, get16(m, c.ebx, 0)?);
    put16(m, c.ebp, 2, c.edx as u16)?;
    bump(c, m, ACTIVE_COUNT)?;
    c.ebp = get(m, c.esp, 32)?;
    c.edi = get(m, c.esp, NEXT)?;
    apply(c, m, true)
}
fn sync_location(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    put16(m, c.ebp, 4, c.esi as u16)?;
    if c.eax == 0 {
        c.eax = get(m, c.ebp, 8)?;
        push(c, m, NONE)?;
        push(c, m, c.eax)?;
        c.ecx = at(c.ebp, 0x58);
        push(c, m, c.ecx)?;
        c.edx = logic(c, 0);
        return Ok(true);
    }
    c.edi = at(c.ebp, 0x58);
    c.ecx = 27;
    c.esi = c.eax;
    while c.ecx != 0 {
        let word = m.u32(c.esi)?;
        m.set_u32(c.edi, word)?;
        c.edi = at(c.edi, stride(c));
        c.esi = at(c.esi, stride(c));
        c.ecx -= 1
    }
    Ok(false)
}

/// Keep up to fifty entries, with a tighter cap of twenty for low priorities.
fn apply(c: &mut CpuAbi, m: &mut Guest, mut advance: bool) -> Step {
    loop {
        if advance {
            c.edi = at(c.edi, 1);
            put(m, c.esp, NEXT, c.edi)?;
            c.ebx = item(c, c.edi);
            if get16(m, c.esp, ACTIVE_COUNT)? as i16 >= 50 {
                return discard(c, m);
            }
        }
        advance = true;
        c.edi = get(m, c.esp, NEXT)?;
        if c.edi as i16 >= get16(m, c.esp, 16)? as i16 {
            return end(c, m);
        }
        c.esi = get16(m, c.ebx, 8)?.into();
        if (c.esi as i16) < 3 && get16(m, c.esp, ACTIVE_COUNT)? as i16 >= 20 {
            return discard(c, m);
        }
        c.ecx = get(m, c.ebx, 12)?;
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            return call(c, m, &[c.esi, c.ebp], 0x26a4f0, 0x269be6);
        }
        c.edx = m.u32(PROPS)?;
        c.eax = c.ecx & 0xffff;
        if c.eax as i32 >= get(m, c.edx, 0x38)? as i32 {
            continue;
        }
        c.ebp = at(
            get(m, c.edx, 0x24)?.wrapping_mul(c.eax),
            get(m, c.edx, 0x44)?,
        );
        let salt = get16(m, c.ebp, 0)?;
        low16(&mut c.eax, salt);
        if salt != 0 {
            c.eax = sx(salt);
            c.ecx = sx((c.ecx >> 16) as u16);
            if c.eax == c.ecx {
                put16(m, c.ebp, 12, c.esi as u16)?;
                let kind = get16(m, c.ebx, 0)?;
                low16(&mut c.ecx, kind);
                if get16(m, c.ebp, 2)? != kind {
                    c.ecx = sx(kind) << 4;
                    let class = get16(m, c.ecx, 0x470f14)?;
                    low16(&mut c.ecx, class);
                    c.eax = 0;
                    c.esi = 1;
                    let mut sync = class == 0;
                    if class == 1 {
                        c.ecx = get(m, c.ebx, 12)?;
                        c.edx = get(m, c.edx, 0x44)?;
                        c.ecx = prop_offset(c.ecx);
                        c.edx = get(m, at(c.ecx, c.edx), 24)?;
                        while c.edx != NONE {
                            c.ecx = c.edx;
                            c.edi = get(m, m.u32(REFS)?, 0x44)?;
                            c.ecx = at(ref_offset(c.ecx), c.edi);
                            c.edx = get(m, c.ecx, 0x34)?;
                            if get16(m, c.ecx, 0x24)? as i16 >= 1 {
                                let memory = get(m, c.ecx, 20)?;
                                cmp(c, memory, NONE);
                                if memory != NONE {
                                    return m.call(c, 0x25d690, 0x269ce0);
                                }
                                sync = true;
                                break;
                            }
                        }
                    }
                    if sync && sync_location(c, m)? {
                        return m.call(c, 0x25ccd0, 0x269d07);
                    }
                    low16(&mut c.edx, get16(m, c.ebx, 0)?);
                    put16(m, c.ebp, 2, c.edx as u16)?;
                }
                bump(c, m, ACTIVE_COUNT)?;
            }
        }
        c.ebp = get(m, c.esp, 32)?;
        c.edi = get(m, c.esp, NEXT)?;
    }
}
fn ref_offset(id: u32) -> u32 {
    (id & 0xffff) * 0x3c
}

fn discard(c: &mut CpuAbi, m: &mut Guest) -> Step {
    while (c.edi as i16) < get16(m, c.esp, 16)? as i16 {
        c.ebx = get(m, c.ebx, 12)?;
        if c.ebx != NONE {
            c.edx = m.u32(PROPS)?;
            c.eax = get(m, c.edx, 0x38)?;
            c.ecx = c.ebx & 0xffff;
            if (c.ecx as i32) < c.eax as i32 {
                c.esi = get(m, c.edx, 0x44)?;
                c.eax = at(get(m, c.edx, 0x24)?.wrapping_mul(c.ecx), c.esi);
                let salt = get16(m, c.eax, 0)?;
                low16(&mut c.eax, salt);
                if salt != 0 {
                    c.edx = sx(salt);
                    c.ecx = sx((c.ebx >> 16) as u16);
                    cmp(c, c.edx, c.ecx);
                    if c.edx == c.ecx {
                        return call(c, m, &[c.ebx, c.ebp], 0x26aaf0, 0x269d83);
                    }
                }
            }
        }
        c.edi = at(c.edi, 1);
        c.ebx = item(c, c.edi);
    }
    end(c, m)
}
fn end(c: &mut CpuAbi, m: &Guest) -> Step {
    restore(c, m)?;
    c.esp = add(c, c.esp, FRAME);
    m.ret(c, 0)
}
