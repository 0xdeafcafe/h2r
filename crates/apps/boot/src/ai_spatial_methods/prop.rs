//! Maintain clump perception records and the actor's linked prop references.
use super::clump::{clump_offset, prop_offset, restore};
use super::*;

pub(super) fn refresh(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x26a210 {
        c.ecx = m.u32(CLUMPS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.eax = clump_offset(c.eax);
        c.ebp = get(m, at(c.eax, c.edx), 0x14)?;
        push(c, m, c.edi)?;
    }
    loop {
        cmp(c, c.ebp, NONE);
        if c.ebp == NONE {
            restore(c, m)?;
            return m.ret(c, 0);
        }
        c.ecx = m.u32(PROPS)?;
        c.edx = get(m, c.ecx, 0x44)?;
        c.eax = at(prop_offset(c.ebp), c.edx);
        c.esi = get(m, c.eax, 8)?;
        c.ebp = get(m, c.eax, 0x14)?;
        c.edi = 0;
        if c.esi != NONE {
            c.ebx = m.u32(OBJECTS)?;
            c.ecx = get(m, c.ebx, 0x38)?;
            c.edx = c.esi & 0xffff;
            if (c.edx as i32) < c.ecx as i32 {
                c.ecx = at(
                    get(m, c.ebx, 0x24)?.wrapping_mul(c.edx),
                    get(m, c.ebx, 0x44)?,
                );
                let salt = get16(m, c.ecx, 0)?;
                if salt != 0 {
                    c.ebx = sx((c.esi >> 16) as u16);
                    if sx(salt) == c.ebx {
                        c.edi = c.ecx
                    }
                }
            }
        }
        if c.edi != 0 {
            let kind = get8(m, c.edi, 3)?;
            low8(&mut c.ecx, kind);
            if kind & 31 < 2 {
                c.ecx = get(m, c.edi, 8)?;
                if c.ecx != 0 {
                    let flags = get(m, c.ecx, 0x134)?;
                    put8(m, c.eax, 0x26, ((flags >> 7) & 1) as u8)?;
                    if get8(m, c.eax, 0x23)? != 0 {
                        c.ecx = get(m, c.ecx, 0x134)? >> 8;
                        c.ecx &= 0xffffff01;
                        put8(m, c.eax, 0xbf, c.ecx as u8)?;
                    }
                }
            }
        }
        c.edx = sx(get16(m, c.eax, 2)?) << 4;
        if get16(m, c.edx, 0x470f16)? == 0 && get16(m, c.eax, 4)? == 1 {
            push(c, m, NONE)?;
            push(c, m, c.esi)?;
            c.eax = at(c.eax, 0x58);
            push(c, m, c.eax)?;
            c.edx = logic(c, 0);
            return m.call(c, 0x25ccd0, 0x26a304);
        }
    }
}

pub(super) fn init(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26a310 => {
            put16(m, c.edi, 2, c.ecx as u16)?;
            push(c, m, c.ebx)?;
            put(m, c.edi, 8, c.eax)?;
            c.ecx = sx(c.ecx as u16) << 4;
            push(c, m, c.ebp)?;
            c.ebx = NONE;
            put(m, c.edi, 0x14, NONE)?;
            push(c, m, c.esi)?;
            low16(&mut c.esi, get16(m, c.esp, 16)?);
            put16(m, c.edi, 12, c.esi as u16)?;
            put(m, c.esp, 16, c.edx)?;
            c.edx = u32::from(get16(m, c.ecx, 0x470f14)? == 0);
            c.ecx = m.u32(OBJECTS)?;
            c.eax = (c.eax & 0xffff) * 3;
            put(m, c.edi, 0x10, NONE)?;
            put(m, c.edi, 0x18, NONE)?;
            put16(m, c.edi, 4, c.edx as u16)?;
            c.ecx = get(m, c.ecx, 0x44)?;
            c.ebp = get(m, at(c.ecx, c.eax * 4), 8)?;
            let flags = get8(m, c.ebp, 0xb2)?;
            c.edx = get(m, c.esp, 16)?;
            put8(m, c.ebp, 0xb2, flags | 2)?;
            let kind = get8(m, c.ebp, 0xaa)?;
            low8(&mut c.ecx, kind);
            c.eax = 1u32 << (kind & 31);
            if c.eax & 3 != 0 {
                c.eax = get(m, c.ebp, 0x12c)?;
                put(m, c.edi, 0x1c, c.eax)?;
                c.esi = logic(c, 0);
                c.esi = get16(m, c.ebp, 0x138)?.into();
                put16(m, c.edi, 0x20, c.esi as u16)?;
                low16(&mut c.ecx, get16(m, c.edx, 0x12)?);
                return m.call(c, 0x1df560, 0x26a3a0);
            }
            test8(c, ((c.eax >> 8) & 16) as u8);
            if c.eax & 0x1000 != 0 {
                c.eax = sub(c, get(m, c.ebp, 0x134)?, 0);
                if c.eax == 0 {
                    c.ebx = sx(get16(m, c.ebp, 0x13a)?);
                    c.eax = get(m, at(c.ebx, c.ebp), 4)?;
                    c.ebx = add(c, c.ebx, c.ebp);
                    put(m, c.edi, 0x1c, c.eax)?;
                    c.ebp = sx(get16(m, c.ebp, 0x12e)?);
                    put16(m, c.edi, 0x20, c.ebp as u16)?;
                    low16(&mut c.ecx, get16(m, c.edx, 0x12)?);
                    c.esi = c.ebp;
                    return m.call(c, 0x1df560, 0x26a453);
                }
                c.eax = dec(c, c.eax);
                if c.eax != 0 {
                    return clear_location(c, m);
                }
            }
            put(m, c.edi, 0x1c, NONE)?;
            put16(m, c.edi, 0x20, 0xffff)?;
            for off in [0x23, 0x24, 0x25, 0x22] {
                put8(m, c.edi, off, 0)?
            }
        }
        0x26a3a0 | 0x26a453 => {
            let friendly = c.eax as u8;
            low8(&mut c.ecx, u8::from(friendly == 0));
            put8(m, c.edi, 0x23, friendly)?;
            put8(m, c.edi, 0x24, c.ecx as u8)?;
            if pc == 0x26a3a0 {
                let owner = get(m, c.ebp, 0x13c)?;
                cmp(c, owner, c.ebx);
                low8(&mut c.edx, u8::from(owner != c.ebx));
                put8(m, c.edi, 0x25, c.edx as u8)?;
                put8(m, c.edi, 0x22, 0)?;
            } else {
                put8(m, c.edi, 0x25, 0)?;
                low8(&mut c.edx, u8::from(get(m, c.ebx, 8)? != NONE));
                put8(m, c.edi, 0x22, c.edx as u8)?;
                c.ebx = logic(c, NONE)
            }
        }
        _ => {
            c.xmm[0] = [0; 16];
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            put16(m, c.edi, 0x54, c.ebx as u16)?;
            put16(m, c.edi, 0x56, c.ebx as u16)?;
            put(m, c.edi, 0x38, c.ebx)?;
            put(m, c.edi, 0x2c, 0)?;
            put(m, c.edi, 0x28, 0)?;
            for off in [0x36, 0x53, 0x52, 0x3c, 0x30, 0x32, 0x33, 0x34, 0x35] {
                put8(m, c.edi, off, 0)?
            }
            c.ebx = pop(c, m)?;
            return m.ret(c, 4);
        }
    }
    clear_location(c, m)
}
fn clear_location(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = at(c.edi, 0x58);
    m.call(c, 0x25c3e0, 0x26a3eb)
}

pub(super) fn new_prop(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26a860 => {
            push(c, m, c.ebp)?;
            c.ebp = c.esp;
            c.esp = sub(c, c.esp & !7, 0xc8);
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax = sx(get16(m, c.eax, 12)?);
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            c.ecx = 0x31;
            c.edi = at(c.esp, 12);
            push(c, m, c.ebx)?;
            while c.ecx != 0 {
                let word = m.u32(c.esi)?;
                m.set_u32(c.edi, word)?;
                c.esi = at(c.esi, stride(c));
                c.edi = at(c.edi, stride(c));
                c.ecx -= 1;
            }
            return m.call(c, 0x26a4f0, 0x26a886);
        }
        0x26a886 => {
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                c.ecx = m.u32(PROPS)?;
                c.edx = get(m, c.ecx, 0x44)?;
                c.eax = get(m, c.esp, 16)?;
                c.ecx = get(m, c.esp, 10)?;
                c.edi = add(c, prop_offset(c.esi), c.edx);
                c.edx = get(m, c.esp, 20)?;
                push(c, m, c.edx)?;
                c.edx = c.ebx;
                return m.call(c, 0x26a310, 0x26a8ba);
            }
        }
        0x26a8ba => {
            c.eax = at(c.esp, 8);
            c.edx = c.edi;
            return m.call(c, 0x26a7d0, 0x26a8c5);
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    c.esp = c.ebp;
    c.ebp = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn add_reference(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x26aa40 {
        c.esp = sub(c, c.esp, 12);
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        push(c, m, c.edi)?;
        c.esi = c.eax;
        c.eax = m.u32(ACTORS)?;
        c.ecx = get(m, c.eax, 0x44)?;
        c.edi = at(actor_offset(c.esi), c.ecx);
        c.eax = get(m, c.edi, 0x58)?;
        c.ecx = get(m, m.u32(REFS)?, 0x44)?;
        c.ebx = at((c.edx & 0xffff) * 0x3c, c.ecx);
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.eax = crate::callback_abi::imul(c, c.eax & 0xffff, 0x3c);
            put(m, at(c.eax, c.ecx), 0x30, c.edx)?;
        }
        c.eax = get(m, c.edi, 0x58)?;
        put(m, c.ebx, 0x2c, c.eax)?;
        put(m, c.edi, 0x58, c.edx)?;
        c.eax = get(m, c.ebx, 0x20)?;
        put(m, c.ebx, 4, c.esi)?;
        c.esi = at(c.esp, 12);
        return m.call(c, 0x0b9dd0, 0x26aaa3);
    }
    // Distance to the observed object. Retain the intermediate differences
    // on the x87 stack until the square root has been rounded.
    x87(
        c,
        m,
        0x0026aaa3,
        &[0xd9, 0x87, 0x38, 0x02, 0x00, 0x00],
        Some(at(c.edi, 0x238)),
    )?;
    x87(
        c,
        m,
        0x0026aaa9,
        &[0xd8, 0x64, 0x24, 0x0c],
        Some(at(c.esp, 12)),
    )?;
    x87(
        c,
        m,
        0x0026aaad,
        &[0xd9, 0x87, 0x3c, 0x02, 0x00, 0x00],
        Some(at(c.edi, 0x23c)),
    )?;
    x87(
        c,
        m,
        0x0026aab3,
        &[0xd8, 0x64, 0x24, 0x10],
        Some(at(c.esp, 16)),
    )?;
    x87(
        c,
        m,
        0x0026aab7,
        &[0xd9, 0x87, 0x40, 0x02, 0x00, 0x00],
        Some(at(c.edi, 0x240)),
    )?;

    c.edi = pop(c, m)?;
    x87(
        c,
        m,
        0x0026aabe,
        &[0xd8, 0x64, 0x24, 0x10],
        Some(at(c.esp, 16)),
    )?;

    c.esi = pop(c, m)?;
    x87(c, m, 0x0026aac3, &[0xd9, 0xc0], None)?;
    x87(c, m, 0x0026aac5, &[0xd8, 0xc9], None)?;
    x87(c, m, 0x0026aac7, &[0xd9, 0xc3], None)?;
    x87(c, m, 0x0026aac9, &[0xd8, 0xcc], None)?;
    x87(c, m, 0x0026aacb, &[0xde, 0xc1], None)?;
    x87(c, m, 0x0026aacd, &[0xd9, 0xc2], None)?;
    x87(c, m, 0x0026aacf, &[0xd8, 0xcb], None)?;
    x87(c, m, 0x0026aad1, &[0xde, 0xc1], None)?;
    x87(c, m, 0x0026aad3, &[0xd9, 0xfa], None)?;
    x87(c, m, 0x0026aad5, &[0xdd, 0xdb], None)?;
    x87(c, m, 0x0026aad7, &[0xdd, 0xd8], None)?;
    x87(c, m, 0x0026aad9, &[0xdd, 0xd8], None)?;
    x87(c, m, 0x0026aadb, &[0xd9, 0x5b, 0x28], Some(at(c.ebx, 0x28)))?;

    c.ebx = pop(c, m)?;
    c.esp = add(c, c.esp, 12);
    m.ret(c, 0)
}

pub(super) fn create_reference(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26ace0 => {
            c.ecx = m.u32(ACTORS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 12)?;
            push(c, m, c.esi)?;
            c.esi = get(m, c.ecx, 0x44)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = at(actor_offset(c.ebp), c.esi);
            c.edx = get(m, c.eax, 0x7c)?;
            c.ecx = NONE;
            cmp(c, c.edx, NONE);
            put(m, c.esp, 0x14, NONE)?;
            if c.edx == NONE {
                c.eax = NONE;
                restore(c, m)?;
                return m.ret(c, 8);
            }
            c.eax = c.edx;
            c.edx = m.u32(CLUMPS)?;
            c.ecx = get(m, c.edx, 0x44)?;
            c.esi = add(c, clump_offset(c.eax), c.ecx);
            return m.call(c, 0x26b120, 0x26ad35);
        }
        0x26ad35 => {
            c.ebx = c.eax;
            cmp(c, c.ebx, NONE);
            if c.ebx == NONE {
                c.ecx = c.edi;
                return m.call(c, 0x26a740, 0x26ad43);
            }
        }
        0x26ad43 => {
            c.ebx = c.eax;
            cmp(c, c.ebx, NONE);
            if c.ebx == NONE {
                restore(c, m)?;
                c.eax = logic(c, NONE);
                return m.ret(c, 8);
            }
            c.ecx = m.u32(PROPS)?;
            c.edx = get(m, c.ecx, 0x44)?;
            low16(&mut c.ecx, get16(m, c.esp, 0x18)?);
            c.eax = crate::callback_abi::imul(c, c.eax & 0xffff, 0xc4);
            put16(m, at(c.eax, c.edx), 12, c.ecx as u16)?;
            push(c, m, c.ebx)?;
            c.eax = c.esi;
            return m.call(c, 0x26a960, 0x26ad70);
        }
        _ => {}
    }
    c.eax = get(m, m.u32(PROPS)?, 0x44)?;
    c.edx = m.u32(REFS)?;
    c.ebx = get(m, at(prop_offset(c.ebx), c.eax), 0x18)?;
    loop {
        cmp(c, c.ebx, NONE);
        if c.ebx == NONE {
            break;
        }
        c.edi = get(m, c.edx, 0x44)?;
        c.eax = at((c.ebx & 0xffff) * 0x3c, c.edi);
        c.esi = get(m, c.eax, 4)?;
        cmp(c, c.esi, c.ebp);
        c.ecx = c.ebx;
        c.ebx = get(m, c.eax, 0x34)?;
        if c.esi == c.ebp {
            put(m, c.esp, 0x14, c.ecx)?;
            break;
        }
    }
    c.eax = get(m, c.esp, 0x14)?;
    restore(c, m)?;
    m.ret(c, 8)
}

/// When the prop pool is full, increase the visibility threshold of the
/// lowest-priority clump and retry allocation after its stale props leave.
pub(super) fn allocate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x26a4f0 => {
            low16(&mut c.ecx, get16(m, c.esp, 8)?);
            c.edx = get(m, c.esp, 4)?;
            c.esp = sub(c, c.esp, 0x28);
            c.eax = NONE;
            let minimum = get16(m, c.edx, 0x24)?;
            cmp16(c, c.ecx as u16, minimum);
            if (c.ecx as i16) < minimum as i16 {
                return allocation_result(c, m, false);
            }
            c.edx = m.u32(PROPS)?;
            return m.call(c, 0x16b840, 0x26a514);
        }
        0x26a514 => {
            put(m, c.esp, 16, c.eax)?;
            if c.eax != NONE {
                return allocation_result(c, m, false);
            }
            c.eax = m.u32(TIME)?;
            c.ecx = get(m, c.eax, 8)?;
            push(c, m, c.ebx)?;
            c.ebx = get(m, c.esp, 0x24)?;
            push(c, m, c.ebp)?;
            c.ebp = get(m, c.esp, 32)?;
            push(c, m, c.esi)?;
            put(m, c.esp, 24, c.ecx)?;
            put(m, c.esp, 20, 0)?;
            push(c, m, c.edi)?;
        }
        0x26a6e6 => {
            test16(c, c.eax as u16);
            put(m, c.esp, 24, c.eax)?;
            if c.eax as i16 > 0 {
                c.edx = m.u32(PROPS)?;
                return m.call(c, 0x16b840, 0x26a6fe);
            }
        }
        _ => return allocation_result(c, m, true),
    }
    c.edx = m.u32(AI)?;
    let enabled = get8(m, c.edx, 1)?;
    low8(&mut c.eax, enabled);
    c.xmm[2] = [0; 16];
    c.xmm[3] = [0; 16];
    put(m, c.esp, 20, NONE)?;
    put8(m, c.esp, 0x13, enabled)?;
    if enabled != 0 {
        c.ebp = m.u32(CLUMPS)?;
        c.ebx = NONE
    }
    loop {
        let enabled = get8(m, c.esp, 0x13)?;
        low8(&mut c.eax, enabled);
        c.edi = 0;
        if enabled == 0 {
            break;
        }
        if !clump::next_slot(
            m, c.ebp, c.ebx, &mut c.edx, &mut c.ebx, &mut c.esi, &mut c.ecx, &mut c.eax,
        )? {
            c.ebx = get(m, c.ebp, 0x20)?;
            c.esi = NONE;
            break;
        }
        c.ecx = at(
            get(m, c.ebp, 0x24)?.wrapping_mul(c.edx),
            get(m, c.ebp, 0x44)?,
        );
        c.esi = (u32::from(get16(m, c.ecx, 0)?) << 16) | c.edx;
        c.ebx = c.edx;
        c.edi = c.ecx;
        if c.edi == 0 {
            break;
        }
        let minimum = get16(m, c.edi, 0x24)?;
        low16(&mut c.ecx, minimum);
        if minimum as i16 >= 4 {
            continue;
        }
        if c.edi == get(m, c.esp, 0x3c)? {
            c.eax = sx(get16(m, c.esp, 0x40)?);
            c.edx = at(sx(minimum), 1);
            if c.eax as i32 <= c.edx as i32 {
                continue;
            }
        }
        let active = get8(m, c.edi, 0x1c)?;
        low8(&mut c.eax, active);
        if active == 0 {
            c.eax = get(m, c.edi, 0x20)?;
            c.edx = sub(c, get(m, c.esp, 28)?, c.eax);
            c.eax = m.u32(TIME)?;
            sse(c, 0x26a60e, Cvtsi2ss, 0, c.edx)?;
            sse(c, 0x26a612, MulSs, 0, get(m, c.eax, 4)?)?;
            sse(c, 0x26a617, MulSs, 0, m.u32(0x45e144)?)?;
            clamp(c, m, 0x26a61f, 0x26a631)?;
            sse(c, 0x26a639, MulSs, 0, m.u32(0x45e140)?)?;
            sse(c, 0x26a641, AddSs, 0, m.u32(0x45dc18)?)?;
        } else {
            c.edx = sx(get16(m, c.edi, 0x26)?);
            c.eax = sub(c, 3, c.edx);
            sse(c, 0x26a656, Cvtsi2ss, 0, c.eax)?;
            sse(c, 0x26a65a, MulSs, 0, m.u32(0x45dc64)?)?;
            clamp(c, m, 0x26a662, 0x26a674)?;
            sse(c, 0x26a67c, MulSs, 0, m.u32(0x45dc0c)?)?;
        }
        c.ecx = sx(minimum);
        c.xmm[1] = c.xmm[0];
        c.edx = sub(c, 3, c.ecx);
        sse(c, 0x26a691, Cvtsi2ss, 0, c.edx)?;
        sse(c, 0x26a695, MulSs, 0, m.u32(0x45dbf0)?)?;
        sse(c, 0x26a69d, AddSs, 0, lane(c, 1))?;
        if greater(c, 0x26a6a1, 0, lane(c, 3))? {
            c.xmm[3] = c.xmm[0];
            put(m, c.esp, 20, c.esi)?;
        }
    }
    c.eax = get(m, c.esp, 20)?;
    if c.eax != NONE {
        c.edx = m.u32(CLUMPS)?;
        c.edi = get(m, c.edx, 0x44)?;
        c.ecx = add(c, clump_offset(c.eax), c.edi);
        clump::increment(c, m, c.ecx, 0x24)?;
        c.ecx = sx(get16(m, c.ecx, 0x24)?);
        return call(c, m, &[c.ecx], 0x26a480, 0x26a6e6);
    }
    let freed = get16(m, c.esp, 24)?;
    cmp16(c, freed, 0);
    if freed as i16 > 0 {
        c.edx = m.u32(PROPS)?;
        return m.call(c, 0x16b840, 0x26a71b);
    }
    c.eax = get(m, c.esp, 32)?;
    allocation_result(c, m, true)
}
fn clamp(c: &mut CpuAbi, m: &Guest, min: u32, max: u32) -> Fault {
    if greater(c, min, 2, lane(c, 0))? {
        c.xmm[0] = c.xmm[2]
    } else {
        load_ss(c, 1, m.u32(0x45dbc0)?);
        if greater(c, max, 0, lane(c, 1))? {
            c.xmm[0] = c.xmm[1]
        }
    }
    Ok(())
}
fn allocation_result(c: &mut CpuAbi, m: &Guest, saved: bool) -> Step {
    if saved {
        restore(c, m)?
    }
    c.esp = add(c, c.esp, 0x28);
    m.ret(c, 8)
}
