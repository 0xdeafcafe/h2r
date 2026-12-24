use super::*;

const HOLDER: u32 = 0x0b_adc0;

pub(super) fn magnification(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_8880 {
        push(c, m, c.ecx)?;
        load(c, m, 1, ONE)?;
        push(c, m, c.esi)?;
        c.eax = logic(c, c.eax & 0xffff);
        push(c, m, c.edi)?;
        c.edi = m.u32(OBJECTS)?;
        c.ecx = m.u32(at(c.edi, 0x44))?;
        c.eax *= 3;
        c.eax = m.u32(header(c.ecx, c.eax))?;
        let slot = m.u8(at(c.eax, 0x212))? as i8 as u16;
        set_low_word(&mut c.ecx, slot);
        cmp16(c, slot, 0xffff);
        c.xmm[0] = c.xmm[1];
        if slot != 0xffff {
            c.edx = sx(c.ecx);
            c.esi = m.u32(indexed(c.eax, c.edx, 4, 0x218))?;
            cmp(c, c.esi, NONE);
            if c.esi != NONE {
                c.eax = c.esi;
                return m.call(c, CAN_ZOOM, 0x0c_88c7);
            }
        }
    } else {
        if test_al(c) {
            c.edi = pop(c, m)?;
            c.eax = c.esi;
            c.ecx = c.ebx;
            c.esi = pop(c, m)?;
            release(c, 4);
            return Ok(TransferAbi::jump(0x10_1090));
        }
        c.ecx = m.u32(at(c.edi, 0x44))?;
        c.esi = logic(c, c.esi & 0xffff);
        c.eax = c.esi * 3;
        c.edx = m.u32(header(c.ecx, c.eax))?;
        weapon_definition(c, m)?;
        let bit = m.u8(at(c.edx, 0x12e))? & 1;
        set_low(&mut c.eax, bit);
        logic8(c, bit);
        m.set_u8(local(c, 0x0b), bit)?;
        if bit != 0 {
            return zoom_result(c, m);
        }
    }
    cmp16(c, c.ebx as u16, 0xffff);
    c.ecx = m.u32(GLOBALS)?;
    c.ecx = m.u32(at(c.ecx, 0x134))?;
    if c.ebx as u16 != 0xffff {
        c.eax = m.u32(at(c.ecx, 0xb8))?;
        cmp(c, c.eax, 1);
        if c.eax != 1 {
            c.edx = sx(c.ebx);
            c.eax = dec(c, c.eax);
            scalar(c, 0x0c_892c, SseOp::Cvtsi2ss, 1, c.edx)?;
            scalar(c, 0x0c_8930, SseOp::Cvtsi2ss, 0, c.eax)?;
            scalar(c, 0x0c_8934, SseOp::DivSs, 1, low(c, 0))?;
        }
        let minimum = at(c.ecx, 0xbc);
        load(c, m, 0, at(c.ecx, 0xc0))?;
        scalar(c, 0x0c_8940, SseOp::SubSs, 0, m.u32(minimum)?)?;
        scalar(c, 0x0c_8948, SseOp::MulSs, 0, low(c, 1))?;
        scalar(c, 0x0c_894c, SseOp::AddSs, 0, m.u32(minimum)?)?;
    }
    zoom_result(c, m)
}

fn weapon_definition(c: &mut CpuAbi, m: &Guest) -> Fault {
    c.eax = m.u32(c.edx)?;
    c.ecx = m.u32(TAGS)?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = m.u32(at(at(c.eax, c.ecx), 8))?;
    Ok(())
}

fn zoom_result(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ecx = pop(c, m)?;
    m.ret(c, 0)
}

/// Find the controlling player, query the current weapon and clear the
/// local view state. The weapon or global zoom sound consumes our frame.
pub(super) fn unzoom(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0c_86e0 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.eax = logic(c, c.eax & 0xffff);
            c.esi = c.eax * 3;
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            c.esi = shl(c, c.esi, 2);
            c.ebp = m.u32(at(at(c.ecx, c.esi), 8))?;
            push(c, m, 3)?;
            c.eax = c.edi;
            return m.call(c, HOLDER, 0x0c_8706);
        }
        0x0c_8706 => {
            logic(c, c.eax);
            if c.eax != 0 {
                let player = m.u32(at(c.eax, 0x13c))?;
                cmp(c, player, NONE);
                if player != NONE {
                    push(c, m, 3)?;
                    c.eax = c.edi;
                    return m.call(c, HOLDER, 0x0c_8721);
                }
            }
            c.ebx = logic(c, NONE);
        }
        0x0c_8721 => {
            c.ecx = logic(c, NONE);
            logic(c, c.eax);
            if c.eax != 0 {
                c.ecx = m.u32(at(c.eax, 0x13c))?
            }
            c.edx = m.u32(0x4e_8c24)?;
            c.eax = m.u32(at(c.edx, 0x44))?;
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx = imul(c, c.ecx, 0x21c);
            c.ebx = word(m, at(at(c.ecx, c.eax), 0x28))? as i16 as u32;
        }
        _ => return reset_view(c, m),
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.esi = m.u32(at(at(c.edx, c.esi), 8))?;
    let slot = m.u8(at(c.esi, 0x212))? as i8 as u16;
    set_low_word(&mut c.eax, slot);
    c.edi = logic(c, NONE);
    cmp16(c, slot, 0xffff);
    if slot != 0xffff {
        c.eax = sx(c.eax);
        c.edi = m.u32(indexed(c.esi, c.eax, 4, 0x218))?;
        cmp(c, c.edi, NONE);
        if c.edi != NONE {
            c.eax = c.edi;
            return m.call(c, CAN_ZOOM, 0x0c_8780);
        }
    }
    clear_low(c, |c| &mut c.eax);
    reset_view(c, m)
}

fn reset_view(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let keep = m.u8(local(c, 0x14))?;
    set_low(&mut c.ecx, keep);
    clear_low(c, |c| &mut c.edx);
    logic8(c, keep);
    if keep == 0 || !test_al(c) {
        let zoom = m.u8(at(c.ebp, 0x240))?;
        set_low(&mut c.edx, zoom);
        c.xmm[0] = [0; 16];
        cmp8(c, zoom, 0xff);
        set_low(&mut c.edx, u8::from(zoom != 0xff));
        cmp(c, c.ebx, NONE);
        m.set_u8(at(c.ebp, 0x240), 0xff)?;
        m.set_u8(at(c.ebp, 0x241), 0xff)?;
        store(c, m, at(c.ebp, 0x26c), 0)?;
        if c.ebx != NONE {
            c.esi = m.u32(0x4e_d284)?;
            c.ecx = c.ebx;
            c.ecx = imul(c, c.ecx, 0x94);
            c.ecx = at(at(c.ecx, c.esi), 0x14);
            set_word(m, at(c.ecx, 0x2e), 0xffff)?;
            m.set_u8(at(c.ecx, 0x89), 0)?;
        }
    }
    cmp(c, c.ebx, NONE);
    if c.ebx != NONE {
        logic8(c, c.edx as u8);
        if c.edx as u8 != 0 {
            return play_sound(c, m);
        }
    }
    restore(c, m)?;
    m.ret(c, 4)
}

fn play_sound(c: &mut CpuAbi, m: &mut Guest) -> Step {
    let weapon_sound = if test_al(c) {
        let keep = m.u8(local(c, 0x14))?;
        set_low(&mut c.eax, keep);
        !test_al(c)
    } else {
        false
    };
    if weapon_sound {
        cmp(c, c.edi, NONE);
        if c.edi == NONE {
            restore(c, m)?;
            return m.ret(c, 4);
        }
        c.eax = m.u32(OBJECTS)?;
        c.ecx = m.u32(at(c.eax, 0x44))?;
        c.edi = logic(c, c.edi & 0xffff);
        c.edx = c.edi * 3;
        c.edx = m.u32(header(c.ecx, c.edx))?;
        weapon_definition(c, m)?;
        c.eax = m.u32(at(c.edx, 0x278))?;
    } else {
        c.eax = m.u32(GLOBALS)?;
        c.ecx = m.u32(at(c.eax, 0x134))?;
        c.eax = m.u32(at(c.ecx, 0xd0))?;
    }
    cmp(c, c.eax, NONE);
    restore(c, m)?;
    if c.eax == NONE {
        return m.ret(c, 4);
    }
    m.set_u32(local(c, 4), c.eax)?;
    load(c, m, 0, ONE)?;
    Ok(TransferAbi::jump(0x18_96c0))
}
