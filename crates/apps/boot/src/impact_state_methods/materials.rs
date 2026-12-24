//! Resolve sound scaling and material effects for an impact. An absent
//! second body offsets the point along the normal before locating it.
use super::*;

pub(super) fn sound_scale(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x22_73d0 => {
            cmp(c, c.ecx, NONE);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = c.edx;
            c.edx = m.u32(BODIES)?;
            push(c, m, c.edi)?;
            c.ebx = 2;
            if c.ecx == NONE {
                c.edi = m.u32(at(c.edx, 0x44))?;
                c.ecx = body_offset(c, c.eax);
                c.ecx = m.u32(at(at(c.ecx, c.edi), 8))?;
                c.edi = m.u32(OBJECTS)?;
                c.edi = m.u32(at(c.edi, 0x44))?;
                c.ecx = logic(c, c.ecx & 0xffff) * 3;
                let kind = m.u8(indexed(c.edi, c.ecx, 4, 3))?;
                set_low(&mut c.ecx, kind);
                c.ebp = shl(c, 1, c.ecx);
                if logic(c, c.ebp & 0x1001) != 0 {
                    c.ebx = logic(c, 0);
                }
            }
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                cmp(c, c.esi, NONE);
                if c.esi != NONE && both_nodes(c, m)? {
                    c.ebp = m.u32(at(c.ecx, 0x70))?;
                    c.edx = shl(c, c.eax.wrapping_mul(3), 5);
                    c.edx = m.u32(at(at(c.edx, c.ebp), 0x40))?;
                    let disabled = m.u8(at(c.edx, 0x40))?;
                    cmp8(c, disabled, 0);
                    if disabled == 0 {
                        return m.call(c, 0x1d_0c00, 0x22_74b1);
                    }
                }
            }
        }
        0x22_74b1 => {
            if !test_al(c) {
                c.ecx = m.u32(at(c.esi, 0x70))?;
                c.eax = shl(c, c.edi.wrapping_mul(3), 5);
                c.edx = m.u32(at(at(c.eax, c.ecx), 0x40))?;
                set_low(&mut c.eax, m.u8(at(c.edx, 0x40))?);
                if !test_al(c) {
                    c.eax = c.edi;
                    c.ecx = c.esi;
                    return m.call(c, 0x1d_0c00, 0x22_74d2);
                }
            }
        }
        0x22_74d2 => {
            if !test_al(c) {
                c.ebx = 1;
            }
        }
        _ => unreachable!(),
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}

fn both_nodes(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.edx = m.u32(at(c.edx, 0x44))?;
    c.eax = logic(c, c.eax & 0xffff);
    c.esi = logic(c, c.esi & 0xffff);
    c.ecx = c.eax * 5;
    c.eax = c.esi;
    c.ecx = shl(c, c.ecx, 5);
    c.esi = c.eax * 5;
    set_low(&mut c.eax, m.u8(at(at(c.ecx, c.edx), 0x18))?);
    c.ecx = add(c, c.ecx, c.edx);
    c.esi = shl(c, c.esi, 5);
    c.esi = add(c, c.esi, c.edx);
    logic8(c, c.eax as u8);
    let first = c.eax as i8;
    if first >= 0 {
        c.edi = m.u32(at(c.ecx, 0x74))?;
        c.edx = first as u32;
        cmp(c, c.edx, c.edi);
    }
    if first < 0 || first as i32 >= c.edi as i32 {
        c.eax = logic(c, NONE);
    } else {
        set_low_word(&mut c.eax, first as u16);
    }
    let second = m.u8(at(c.esi, 0x18))?;
    set_low(&mut c.edx, second);
    logic8(c, second);
    c.eax = c.eax as i16 as u32;
    if second as i8 >= 0 {
        c.ebp = m.u32(at(c.esi, 0x74))?;
        c.edi = second as u32;
        cmp(c, c.edi, c.ebp);
    }
    if (second as i8) < 0 || c.edi as i32 >= c.ebp as i32 {
        c.edx = logic(c, NONE);
    } else {
        set_low_word(&mut c.edx, second.into());
    }
    cmp(c, c.eax, NONE);
    c.edi = c.edx as i16 as u32;
    if c.eax == NONE {
        return Ok(false);
    }
    cmp(c, c.edi, NONE);
    Ok(c.edi != NONE)
}

fn has_material(c: &mut CpuAbi, m: &Guest) -> Result<bool, GuestFault> {
    c.eax = body_offset(c, c.eax);
    c.eax = m.u32(at(at(c.eax, c.esi), 8))?;
    c.eax = logic(c, c.eax & 0xffff) * 3;
    c.eax = m.u32(indexed(c.edi, c.eax, 4, 8))?;
    c.eax = m.u32(c.eax)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.eax = m.u32(at(at(c.eax, c.ebx), 8))?;
    let tag = m.u32(at(c.eax, 0x58))?;
    cmp(c, tag, NONE);
    Ok(tag != NONE)
}

pub(super) fn select_material(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x22_85c4 {
        c.edi = pop(c, m)?;
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        c.ecx = pop(c, m)?;
        return m.ret(c, 40);
    }
    push(c, m, c.ecx)?;
    c.edx = m.u32(at(c.ecx, 0x28))?;
    cmp(c, c.edx, NONE);
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    push(c, m, c.edi)?;
    let mut swap = false;
    if c.edx != NONE {
        c.eax = m.u32(BODIES)?;
        c.esi = m.u32(at(c.eax, 0x44))?;
        c.eax = m.u32(OBJECTS)?;
        c.edi = m.u32(at(c.eax, 0x44))?;
        c.eax = m.u32(at(c.ecx, 0x24))?;
        c.ebx = m.u32(TAGS)?;
        if !has_material(c, m)? {
            c.eax = c.edx;
            swap = has_material(c, m)?;
        }
    }
    // Only the low words change. The guest passes the full dwords below.
    let (a, b) = if swap { (0x18, 0x1c) } else { (0x1c, 0x18) };
    set_low_word(&mut c.eax, word(m, at(c.esp, a))?);
    if !swap {
        c.esi = m.u32(at(c.ecx, 0x24))?;
    }
    set_word(m, local(c, 12), c.eax as u16)?;
    set_low_word(&mut c.eax, word(m, at(c.esp, b))?);
    set_word(m, local(c, 0x1c), c.eax as u16)?;
    if swap {
        c.esi = c.edx;
    }
    for offset in [0x38, 0x38, 0x38, 0x38, 0x38, 0x38, 0x38, 0x28, 0x3c] {
        c.eax = stack(c, m, offset)?;
        push(c, m, c.eax)?;
    }
    c.eax = stack(c, m, 0x38)?;
    cmp(c, c.edx, NONE);
    push(c, m, c.eax)?;
    c.eax = m.u8(at(c.ecx, 11))? as i8 as u32;
    let pair = c.edx != NONE;
    set_low(&mut c.edx, u8::from(pair));
    push(c, m, c.edx)?;
    push(c, m, c.eax)?;
    c.eax = at(c.ecx, 0x5c);
    c.ecx = m.u8(at(c.ecx, 13))? as i8 as u32;
    push(c, m, c.ecx)?;
    push(c, m, c.esi)?;
    m.call(c, 0x22_85d0, 0x22_85c4)
}

pub(super) fn emit_impact(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x22_85d0 => {
            reserve(c, 20);
            c.ecx = stack(c, m, 0x28)?;
            c.edx = m.u32(c.ecx)?;
            m.set_u32(local(c, 8), c.edx)?;
            c.edx = m.u32(at(c.ecx, 4))?;
            c.ecx = m.u32(at(c.ecx, 8))?;
            push(c, m, c.ebx)?;
            m.set_u32(local(c, 0x14), c.ecx)?;
            set_low(&mut c.ecx, m.u8(at(c.esp, 0x28))?);
            c.ebx = logic(c, NONE);
            logic8(c, c.ecx as u8);
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x20)?;
            m.set_u32(local(c, 0x14), c.edx)?;
            set_word(m, local(c, 0x20), c.ebx as u16)?;
            if c.ecx as u8 == 0 {
                load(c, m, 0, 0x47_f05c)?;
                for (offset, mul, sum) in [
                    (0, 0x22_860d, 0x22_8611),
                    (4, 0x22_8622, 0x22_8626),
                    (8, 0x22_8637, 0x22_863b),
                ] {
                    load(c, m, 1, at(c.eax, offset))?;
                    scalar(c, mul, SseOp::MulSs, 1, low(c, 0))?;
                    let dst = local(c, 16 + offset);
                    scalar(c, sum, SseOp::AddSs, 1, m.u32(dst)?)?;
                    store(c, m, dst, 1)?;
                }
            }
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edx = local(c, 0x18);
            c.esi = local(c, 0x10);
            m.call(c, 0x11_bed0, 0x22_8656)
        }
        0x22_8656 => {
            let cluster = word(m, local(c, 0x14))?;
            cmp16(c, cluster, c.ebx as u16);
            c.esi = m.u32(BODIES)?;
            if cluster == c.ebx as u16 {
                c.edx = m.u32(at(c.esi, 0x44))?;
                c.eax = body_offset(c, c.ebp);
                c.eax = add(c, c.eax, c.edx);
                c.eax = m.u32(at(c.eax, 8))?;
                c.eax = logic(c, c.eax & 0xffff);
                c.edx = c.eax * 3;
                c.eax = m.u32(OBJECTS)?;
                c.ecx = m.u32(at(c.eax, 0x44))?;
                c.eax = m.u32(indexed(c.ecx, c.edx, 4, 8))?;
                c.edx = m.u32(at(c.eax, 0x28))?;
                c.eax = m.u32(at(c.eax, 0x2c))?;
                m.set_u32(local(c, 16), c.edx)?;
                m.set_u32(local(c, 20), c.eax)?;
            }
            c.ecx = local(c, 0x28);
            push(c, m, c.ecx)?;
            c.edi = local(c, 0x1c);
            c.ecx = local(c, 0x14);
            m.call(c, 0x11_c120, 0x22_86ac)
        }
        0x22_86ac => {
            if test_al(c) {
                set_low_word(&mut c.edx, word(m, at(c.esp, 0x28))?);
                set_word(m, local(c, 0x40), c.edx as u16)?;
            }
            cmp(c, c.ebp, c.ebx);
            if c.ebp != c.ebx {
                let kind = stack(c, m, 0x2c)?;
                cmp(c, kind, c.ebx);
                if kind == c.ebx {
                    c.edi = m.u32(at(c.esi, 0x44))?;
                    c.ecx = m.u32(OBJECTS)?;
                    c.edx = m.u32(at(c.ecx, 0x44))?;
                    c.ecx = m.u32(TAGS)?;
                    c.ebp = logic(c, c.ebp & 0xffff);
                    c.eax = shl(c, c.ebp * 5, 5);
                    c.eax = add(c, c.eax, c.edi);
                    c.eax = m.u32(at(c.eax, 8))?;
                    c.eax = logic(c, c.eax & 0xffff) * 3;
                    c.eax = m.u32(indexed(c.edx, c.eax, 4, 8))?;
                    c.eax = m.u32(c.eax)?;
                    c.eax = logic(c, c.eax & 0xffff);
                    c.eax = shl(c, c.eax, 4);
                    c.eax = m.u32(at(at(c.eax, c.ecx), 8))?;
                    c.ebx = m.u32(at(c.eax, 0x58))?;
                }
            }
            submit_response(c, m)
        }
        0x22_8764 => {
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            release(c, 20);
            m.ret(c, 56)
        }
        _ => unreachable!(),
    }
}

fn submit_response(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = stack(c, m, 0x44)?;
    cmp(c, c.eax, 0);
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    if c.eax == 0 {
        c.eax = stack(c, m, 0x28)?;
        c.eax = add(c, c.eax, 10);
    } else {
        cmp(c, c.eax, 2);
        c.eax = if c.eax == 2 { 14 } else { 13 };
    }
    c.edx = stack(c, m, 0x54)?;
    c.ecx = stack(c, m, 0x50)?;
    for _ in 0..2 {
        push(c, m, c.edx)?;
        c.edx = stack(c, m, 0x50)?;
        push(c, m, c.ecx)?;
        c.ecx = stack(c, m, 0x50)?;
    }
    push(c, m, c.edx)?;
    c.edx = stack(c, m, 0x3c)?;
    push(c, m, c.ecx)?;
    c.ecx = stack(c, m, 0x4c)?;
    push(c, m, c.edx)?;
    c.edx = stack(c, m, 0x4c)?;
    push(c, m, c.eax)?;
    c.eax = stack(c, m, 0x58)?;
    push(c, m, c.eax)?;
    push(c, m, c.ecx)?;
    push(c, m, c.edx)?;
    push(c, m, 0)?;
    m.call(c, 0x18_83e0, 0x22_8764)
}
