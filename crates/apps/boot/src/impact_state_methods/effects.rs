//! Effect lifetime, attachment traversal and particle-system removal.
use super::*;

pub(super) fn start_effect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_7310 => {
            c.eax = m.u32(EFFECTS)?;
            push(c, m, c.ebx)?;
            c.edx = m.u32(TAGS)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 12)?;
            c.ebx = logic(c, c.ebp & 0xffff);
            c.ebx = imul(c, c.ebx, 400);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(at(c.eax, 0x44))?;
            c.ecx = m.u32(at(at(c.ebx, c.edi), 4))?;
            c.ebx = add(c, c.ebx, c.edi);
            c.ecx = logic(c, c.ecx & 0xffff);
            c.ecx = shl(c, c.ecx, 4);
            c.esi = m.u32(at(at(c.ecx, c.edx), 8))?;
            let flags = m.u8(at(c.ebx, 2))? & !4;
            m.set_u8(at(c.ebx, 2), flags)?;
            logic8(c, flags);
            c.edi = logic(c, 0);
            c.edx = c.ebp;
            return m.call(c, 0x17_82a0, 0x17_7354);
        }
        0x17_7354 => {
            c.eax = m.u32(at(c.esi, 0x20))?;
            c.ecx = logic(c, NONE);
            cmp(c, c.eax, c.ecx);
            if c.eax != NONE {
                set_low_word(&mut c.eax, word(m, at(c.esi, 0x24))?);
                cmp16(c, c.eax as u16, c.ecx as u16);
                if c.eax as u16 != 0xffff {
                    let sound = m.u32(at(c.ebx, 8))?;
                    cmp(c, sound, c.ecx);
                    if sound == NONE {
                        c.eax = c.eax as i16 as u32;
                        c.ecx = m.u32(indexed(c.ebx, c.eax, 4, 0x7c))?;
                        push(c, m, 3)?;
                        c.edx = local(c, 0x18);
                        push(c, m, c.edx)?;
                        push(c, m, c.ebx)?;
                        m.set_u32(local(c, 0x20), c.ecx)?;
                        return m.call(c, 0x17_ae50, 0x17_7384);
                    }
                }
            }
        }
        0x17_7384 => {
            if logic(c, c.eax) != 0 {
                c.esi = m.u32(at(c.esi, 0x20))?;
                push(c, m, c.ebp)?;
                return m.call(c, 0x18_a750, 0x17_7391);
            }
        }
        0x17_7391 => m.set_u32(at(c.ebx, 8), c.eax)?,
        _ => unreachable!(),
    }
    restore(c, m)?;
    m.ret(c, 4)
}

pub(super) fn update_effect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_9850 => {
            push(c, m, c.ebx)?;
            c.ebx = c.eax;
            push(c, m, c.ebx)?;
            return m.call(c, 0x17_94e0, 0x17_9859);
        }
        0x17_9859 => {
            if !test_al(c) {
                return m.call(c, 0x17_9730, 0x17_9862);
            }
        }
        0x17_9862 => {
            if !test_al(c) {
                c.eax = c.ebx;
                return m.call(c, 0x17_9810, 0x17_986d);
            }
        }
        0x17_986d => {
            if !test_al(c) {
                c.eax = stack(c, m, 8)?;
                push(c, m, c.eax)?;
                push(c, m, c.ebx)?;
                return m.call(c, 0x17_92b0, 0x17_987c);
            }
        }
        0x17_987c => {}
        _ => unreachable!(),
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

// Advance the caller's cursor before filtering. The recursive call goes
// through dispatch so every skipped location keeps its return address.
pub(super) fn next_location(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x17_ae50 {
        push(c, m, c.esi)?;
        c.esi = stack(c, m, 12)?;
        c.ecx = m.u32(c.esi)?;
        c.eax = logic(c, 0);
        cmp(c, c.ecx, NONE);
        if c.ecx == NONE {
            c.esi = pop(c, m)?;
            return m.ret(c, 12);
        }
        c.eax = m.u32(0x4e_a938)?;
        c.ecx = logic(c, c.ecx & 0xffff);
        c.ecx = imul(c, c.ecx, 60);
        push(c, m, c.ebx)?;
        push(c, m, c.edi)?;
        c.ecx = add(c, c.ecx, m.u32(at(c.eax, 0x44))?);
        c.eax = c.ecx;
        c.ecx = m.u32(at(c.eax, 4))?;
        m.set_u32(c.esi, c.ecx)?;
        set_low_word(&mut c.ecx, word(m, at(c.eax, 2))?);
        cmp16(c, c.ecx as u16, 0xffff);
        if c.ecx as u16 != 0xffff {
            logic8(c, (c.ecx >> 8) as u8);
        }
        if c.ecx as u16 != 0xffff && c.ecx & 0x8000 != 0 {
            set_low(&mut c.ebx, 1);
        } else {
            clear_low(c, |c| &mut c.ebx);
        }
        c.edi = stack(c, m, 0x18)?;
        c.ecx = c.edi as i16 as u32;
        clear_low(c, |c| &mut c.edx);
        c.ecx = dec(c, c.ecx);
        if c.ecx == 0 {
            set_low(&mut c.edx, 1);
        } else {
            cmp(c, c.ecx, 2);
            c.ecx = c.ecx.wrapping_sub(2);
        }
        if c.edi as u16 != 3 {
            cmp8(c, c.ebx as u8, c.edx as u8);
            if c.ebx as u8 != c.edx as u8 {
                c.edx = stack(c, m, 0x10)?;
                push(c, m, c.edi)?;
                push(c, m, c.esi)?;
                push(c, m, c.edx)?;
                return m.call(c, 0x17_ae50, 0x17_aeb1);
            }
        }
    }
    c.edi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 12)
}

pub(super) fn remove_system(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x17_afbe {
        c.edx = c.esi;
        c.eax = c.edi;
        c.ebx = pop(c, m)?;
        return Ok(TransferAbi::jump(0x17_8b80));
    }
    c.ecx = m.u32(EFFECTS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = logic(c, c.edi & 0xffff);
    c.eax = imul(c, c.eax, 400);
    c.ecx = logic(c, c.esi & 0xffff);
    c.ecx = imul(c, c.ecx, 84);
    c.eax = add(c, c.eax, c.edx);
    push(c, m, c.ebx)?;
    c.edx = at(c.eax, 0x100);
    c.ebx = at(c.eax, 0xfc);
    c.eax = m.u32(0x51_0c74)?;
    push(c, m, c.edx)?;
    c.ecx = add(c, c.ecx, m.u32(at(c.eax, 0x44))?);
    m.call(c, 0x17_5100, 0x17_afbe)
}

pub(super) fn ping_effect(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x17_b1bb {
        set_low(&mut c.eax, c.ebx as u8);
    } else {
        push(c, m, c.ebx)?;
        push(c, m, c.esi)?;
        c.esi = logic(c, 0);
        cmp(c, c.edi, NONE);
        if c.edi != NONE {
            c.edx = m.u32(EFFECTS)?;
            c.eax = m.u32(at(c.edx, 0x38))?;
            c.ecx = logic(c, c.edi & 0xffff);
            cmp(c, c.ecx, c.eax);
            if (c.ecx as i32) < c.eax as i32 {
                c.eax = m.u32(at(c.edx, 0x24))?;
                c.ebx = m.u32(at(c.edx, 0x44))?;
                c.eax = imul(c, c.eax, c.ecx);
                set_low_word(&mut c.ecx, word(m, at(c.eax, c.ebx))?);
                c.eax = add(c, c.eax, c.ebx);
                if logic(c, c.ecx as i16 as u32) != 0 {
                    c.ecx = c.ecx as i16 as u32;
                    c.edx = (c.edi as i32 >> 16) as u32;
                    cmp(c, c.ecx, c.edx);
                    if c.ecx == c.edx {
                        c.esi = c.eax;
                    }
                }
            }
        }
        clear_low(c, |c| &mut c.eax);
        if logic(c, c.esi) != 0 {
            c.edx = m.u32(at(c.esi, 4))?;
            let tag = stack(c, m, 12)?;
            cmp(c, c.edx, tag);
            if c.edx == tag {
                let flags = m.u8(at(c.esi, 2))? & !0x40;
                m.set_u8(at(c.esi, 2), flags)?;
                logic8(c, flags);
                push(c, m, c.edi)?;
                set_low(&mut c.ebx, 1);
                return m.call(c, 0x17_7310, 0x17_b1bb);
            }
        }
    }
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn model_changed(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x17_b260 {
        c.esi = pop(c, m)?;
        c.ebx = pop(c, m)?;
        return m.ret(c, 0);
    }
    c.ecx = m.u32(OBJECTS)?;
    c.edx = m.u32(at(c.ecx, 0x44))?;
    c.eax = logic(c, c.eax & 0xffff).wrapping_mul(3);
    c.ecx = m.u32(indexed(c.edx, c.eax, 4, 8))?;
    c.eax = word(m, at(c.ecx, 0x11c))? as i16 as u32;
    c.edx = word(m, at(c.ecx, 0x11e))? as i16 as u32;
    c.edx = add(c, c.edx, c.ecx);
    c.eax = shr(c, c.eax, 3);
    c.ecx = logic(c, 0);
    if logic(c, c.eax) == 0 {
        return m.ret(c, 0);
    }
    push(c, m, c.ebx)?;
    while c.ecx < c.eax {
        let kind = m.u8(indexed(c.edx, c.ecx, 8, 0))?;
        cmp8(c, kind, 2);
        if kind == 2 {
            c.eax = m.u32(indexed(c.edx, c.ecx, 8, 4))?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.edx = m.u32(EFFECTS)?;
                c.ecx = m.u32(at(c.edx, 0x38))?;
                push(c, m, c.esi)?;
                c.esi = logic(c, c.eax & 0xffff);
                cmp(c, c.esi, c.ecx);
                if (c.esi as i32) < c.ecx as i32 {
                    c.ecx = m.u32(at(c.edx, 0x24))?;
                    c.ebx = m.u32(at(c.edx, 0x44))?;
                    c.ecx = imul(c, c.ecx, c.esi);
                    set_low_word(&mut c.edx, word(m, at(c.ecx, c.ebx))?);
                    c.ecx = add(c, c.ecx, c.ebx);
                    if logic(c, c.edx as i16 as u32) != 0 {
                        c.edx = c.edx as i16 as u32;
                        c.esi = (c.eax as i32 >> 16) as u32;
                        cmp(c, c.edx, c.esi);
                        if c.edx == c.esi {
                            c.edx = m.u32(at(c.ecx, 0x58))?;
                            c.ecx = m.u32(at(c.ecx, 0x48))?;
                            push(c, m, 0)?;
                            push(c, m, 0)?;
                            push(c, m, c.edx)?;
                            push(c, m, c.ecx)?;
                            c.ecx = logic(c, NONE);
                            return m.call(c, 0x17_8360, 0x17_b260);
                        }
                    }
                }
                c.esi = pop(c, m)?;
            }
            break;
        }
        c.ecx = inc(c, c.ecx);
        cmp(c, c.ecx, c.eax);
    }
    c.ebx = pop(c, m)?;
    m.ret(c, 0)
}
