//! Model region data has three arrays: a byte per permutation, a byte per
//! state and eight bytes per region. Both setters preserve the old
//! permutations for the physics notification.
use super::*;

pub(super) fn region_information(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    lookup(c, m)?;
    c.edx = signed_word(m, c.eax.wrapping_add(0x118))?;
    m.set_u32(c.esi, c.edx)?;
    c.ecx = signed_word(m, c.eax.wrapping_add(0x11a))?.wrapping_add(c.eax);
    // EDX retains the high product shifted right by two, before the
    // negative quotient is corrected towards zero.
    let bytes = c.edx as i32;
    c.edx = ((i64::from(bytes) * 0x66666667) >> 34) as u32;
    c.eax = (bytes / 10) as u32;
    logic_flags(c, c.edi);
    push(c, m, c.ebp)?;
    c.ebp = arg(c, m, 8)?;
    m.set_u32(c.esi, c.eax)?;
    if c.edi != 0 {
        m.set_u32(c.edi, c.ecx)?;
    }
    logic_flags(c, c.ebx);
    if c.ebx != 0 {
        c.edx = m.u32(c.esi)?.wrapping_add(c.ecx);
        m.set_u32(c.ebx, c.edx)?;
    }
    logic_flags(c, c.ebp);
    if c.ebp != 0 {
        c.eax = m.u32(c.esi)?;
        c.ecx = c.ecx.wrapping_add(c.eax.wrapping_mul(2));
        m.set_u32(c.ebp, c.ecx)?;
    }
    c.ebp = pop(c, m)?;
    m.ret(c, 4)
}

fn begin(c: &mut CpuAbi, m: &mut Guest, locals: u32, header_slot: u32) -> Result<(), GuestFault> {
    reserve(c, locals);
    c.eax = arg(c, m, locals + 4)?;
    table(c, m)?;
    c.ecx = m.u32(TAGS)?;
    c.eax = header(c.edx, c.eax);
    m.set_u32(c.esp.wrapping_add(header_slot), c.eax)
}

fn definition(m: &Guest, tags: u32, object: u32) -> Result<u32, GuestFault> {
    let index = m.u32(object)? & 0xffff;
    m.u32(tags.wrapping_add(index * 16).wrapping_add(8))
}

fn snapshot(c: &mut CpuAbi, m: &mut Guest, count: u32) -> Result<(), GuestFault> {
    // REP MOVSD then REP MOVSB, including overlap and direction.
    let backwards = c.eflags & 0x400 != 0;
    for (width, n) in [(4u32, count >> 2), (1, count & 3)] {
        let step = if backwards {
            width.wrapping_neg()
        } else {
            width
        };
        c.ecx = n;
        if width == 1 {
            logic_flags(c, n);
        }
        while c.ecx != 0 {
            if width == 4 {
                m.set_u32(c.edi, m.u32(c.esi)?)?;
            } else {
                m.set_u8(c.edi, m.u8(c.esi)?)?;
            }
            c.esi = c.esi.wrapping_add(step);
            c.edi = c.edi.wrapping_add(step);
            c.ecx -= 1;
        }
    }
    Ok(())
}

fn needs_detach(c: &mut CpuAbi, m: &Guest, object: u32) -> Result<bool, GuestFault> {
    let index = word(m, object.wrapping_add(0x1a))?;
    sub_flags(c, index.into(), NONE, 16);
    if index == 0xffff {
        return Ok(false);
    }
    let flag = m.u8(object.wrapping_add(0x12c))? & 2;
    test_byte(c, flag);
    Ok(flag == 0)
}

pub(super) fn set_permutation(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xba410 => {
            begin(c, m, 32, 4)?;
            push(c, m, c.ebp)?;
            c.ebp = m.u32(c.eax.wrapping_add(8))?;
            c.eax = definition(m, c.ecx, c.ebp)?;
            c.ecx = m.u32(c.eax.wrapping_add(0x38))?;
            cmp(c, c.ecx, NONE);
            m.set_u32(c.esp.wrapping_add(16), c.eax)?;
            if c.ecx == NONE {
                return finish_permutation(c, m);
            }
            push(c, m, c.ebx)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = arg(c, m, 0x38)?;
            return m.call(c, 0x16d1d0, 0xba464);
        }
        0xba464 => {
            c.ecx = signed_word(m, c.ebp.wrapping_add(0x118))?;
            c.esi = signed_word(m, c.ebp.wrapping_add(0x11a))?;
            m.set_u32(c.esp.wrapping_add(0x18), c.eax)?;
            c.eax = arg(c, m, 0x14)?;
            c.ebx = ((c.ecx as i32) / 10) as u32;
            c.esi = c.esi.wrapping_add(c.ebp);
            c.edx = c.ebx;
            m.set_u32(c.esp.wrapping_add(0x10), c.esi)?;
            c.edi = c.esp.wrapping_add(0x20);
            snapshot(c, m, c.ebx)?;
            let kind = m.u8(c.eax.wrapping_add(3))?;
            sub_flags(c, kind.into(), 6, 8);
            if kind == 6 && needs_detach(c, m, c.ebp)? {
                c.eax = arg(c, m, 0x34)?;
                return m.call(c, 0x1c5710, 0xba4c4);
            }
        }
        0xba4c4 => {}
        0xba4f2 => {
            cmp(c, c.eax, NONE);
            if c.eax == NONE {
                logic_flags(c, c.edi);
            }
            if c.eax != NONE || c.edi == 0 {
                c.ecx = arg(c, m, 0x10)?;
                m.set_u8(c.ecx.wrapping_add(c.ebp), c.eax as u8)?;
                m.set_u8(c.esi.wrapping_sub(2), 0xff)?;
                m.set_u8(c.esi.wrapping_sub(1), 0)?;
                m.set_u8(c.esi, 0)?;
                m.set_u32(c.esi.wrapping_add(2), NONE)?;
            }
            advance_region(c);
            return update_regions(c, m);
        }
        0xba527 => {
            push(c, m, c.esi)?;
            c.eax = c.esp.wrapping_add(0x24);
            return m.call(c, 0x1c54b0, 0xba531);
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            return finish_permutation(c, m);
        }
    }
    c.ebp = 0;
    logic_flags(c, c.ebx);
    if c.ebx as i32 > 0 {
        c.ecx = arg(c, m, 0x10)?;
        c.esi = c.ecx.wrapping_add(c.ebx.wrapping_mul(2)).wrapping_add(2);
    }
    update_regions(c, m)
}

fn advance_region(c: &mut CpuAbi) {
    c.ebp = c.ebp.wrapping_add(1);
    c.esi = c.esi.wrapping_add(8);
    cmp(c, c.ebp, c.ebx);
}

fn update_regions(c: &mut CpuAbi, m: &mut Guest) -> Step {
    while (c.ebp as i32) < c.ebx as i32 {
        let selected = arg(c, m, 0x18)?;
        cmp(c, c.ebp, selected);
        if c.ebp != selected {
            c.eax = arg(c, m, 0x38)?;
            logic_flags(c, c.eax);
            if c.eax != 0 {
                advance_region(c);
                continue;
            }
        }
        c.edx = arg(c, m, 0x1c)?;
        c.edi = arg(c, m, 0x3c)?;
        c.edx = m.u32(c.edx.wrapping_add(0x38))?;
        c.ecx = c.ebp;
        return m.call(c, 0x16d220, 0xba4f2);
    }
    c.esi = arg(c, m, 0x34)?;
    c.eax = c.esi;
    m.call(c, 0x17b1d0, 0xba527)
}

fn finish_permutation(c: &mut CpuAbi, m: &Guest) -> Step {
    c.ebp = pop(c, m)?;
    release(c, 32);
    m.ret(c, 12)
}

pub(super) fn set_state(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xba6f0 => {
            begin(c, m, 28, 0)?;
            push(c, m, c.ebx)?;
            c.ebx = m.u32(c.eax.wrapping_add(8))?;
            c.eax = definition(m, c.ecx, c.ebx)?;
            let model = m.u32(c.eax.wrapping_add(0x38))?;
            cmp(c, model, NONE);
            m.set_u32(c.esp.wrapping_add(12), c.eax)?;
            if model == NONE {
                return finish_state(c, m);
            }
            let bytes = signed_word(m, c.ebx.wrapping_add(0x118))? as i32;
            push(c, m, c.ebp)?;
            c.ebp = signed_word(m, c.ebx.wrapping_add(0x11a))?.wrapping_add(c.ebx);
            c.eax = (bytes / 10) as u32;
            c.edx = c.ebp.wrapping_add(c.eax.wrapping_mul(2));
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.esi = c.ebp;
            c.edi = c.esp.wrapping_add(0x1c);
            snapshot(c, m, c.eax)?;
            c.ecx = arg(c, m, 0x10)?;
            let kind = m.u8(c.ecx.wrapping_add(3))?;
            sub_flags(c, kind.into(), 6, 8);
            m.set_u32(c.esp.wrapping_add(0x14), c.edx)?;
            let detach = kind == 6 && needs_detach(c, m, c.ebx)?;
            c.esi = arg(c, m, 0x30)?;
            if detach {
                c.eax = c.esi;
                return m.call(c, 0x1c5710, 0xba799);
            }
        }
        0xba799 => {}
        0xba7ce => {
            c.eax = c.esi;
            return m.call(c, 0x17b1d0, 0xba7d5);
        }
        0xba7d5 => {
            push(c, m, c.esi)?;
            c.eax = c.esp.wrapping_add(0x20);
            return m.call(c, 0x1c54b0, 0xba7df);
        }
        0xba7df => {
            c.eax = c.esi;
            return m.call(c, 0xb7360, 0xba7e6);
        }
        _ => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            return finish_state(c, m);
        }
    }
    c.edx = arg(c, m, 0x14)?;
    c.eax = arg(c, m, 0x3c)?;
    c.ecx = arg(c, m, 0x38)?;
    push(c, m, c.edx)?;
    c.edx = arg(c, m, 0x38)?;
    push(c, m, c.ebp)?;
    push(c, m, 0)?;
    push(c, m, NONE)?;
    push(c, m, c.eax)?;
    c.eax = m.u8(c.ebx.wrapping_add(0xb1))? as i8 as u32;
    push(c, m, c.ecx)?;
    c.ecx = arg(c, m, 0x30)?;
    push(c, m, c.edx)?;
    c.edx = m.u32(c.ecx.wrapping_add(0x38))?;
    push(c, m, c.eax)?;
    push(c, m, c.edx)?;
    push(c, m, c.esi)?;
    m.call(c, 0x16d660, 0xba7ce)
}

fn finish_state(c: &mut CpuAbi, m: &Guest) -> Step {
    c.ebx = pop(c, m)?;
    release(c, 28);
    m.ret(c, 16)
}
