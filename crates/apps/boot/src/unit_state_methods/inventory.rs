use super::*;

pub(super) fn starting_weapon(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0c_cd60 => {
            c.ecx = m.u32(at(c.ebx, 4))?;
            reserve(c, 0xc4);
            c.eax = logic(c, NONE);
            cmp(c, c.ecx, NONE);
            if c.ecx == NONE {
                release(c, 0xc4);
                return m.ret(c, 8);
            }
            c.eax = stack(c, m, 0xc8)?;
            for v in [c.esi, 0, c.eax, c.ecx] {
                push(c, m, v)?
            }
            c.esi = local(c, 0x10);
            return m.call(c, 0x0b_7930, 0x0c_cd8a);
        }
        0x0c_cd8a => {
            c.ecx = c.esi;
            push(c, m, c.ecx)?;
            return m.call(c, 0x0b_7b40, 0x0c_cd92);
        }
        0x0c_cd92 => {
            c.esi = c.eax;
            cmp(c, c.esi, NONE);
            if c.esi == NONE {
                c.esi = pop(c, m)?;
                release(c, 0xc4);
                return m.ret(c, 8);
            }
            c.eax = logic(c, c.eax & 0xffff);
            c.edx = c.eax * 3;
            c.eax = m.u32(OBJECTS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            c.eax = m.u32(TAGS)?;
            push(c, m, c.edi)?;
            c.edi = m.u32(header(c.ecx, c.edx))?;
            c.edx = m.u32(c.edi)?;
            c.edx = logic(c, c.edx & 0xffff);
            c.edx = shl(c, c.edx, 4);
            c.ecx = m.u32(at(at(c.edx, c.eax), 8))?;
            c.eax = m.u32(at(c.ecx, 0x2c0))?;
            logic(c, c.eax);
            if c.eax as i32 > 0 {
                set_low_word(&mut c.ecx, word(m, at(c.ebx, 8))?);
                c.edx = logic(c, 0);
                set_low_word(&mut c.edx, word(m, at(c.ebx, 0xa))?);
                c.eax = c.esi;
                push(c, m, c.edx)?;
                push(c, m, 0)?;
                return m.call(c, 0x10_1980, 0x0c_cde0);
            }
        }
        _ => {}
    }
    let mark = m.u8(local(c, 0xd4))?;
    set_low(&mut c.eax, mark);
    logic8(c, mark);
    c.eax = c.esi;
    if mark != 0 {
        let addr = at(c.edi, 0x12d);
        let flags = m.u8(addr)? | 1;
        m.set_u8(addr, flags)?;
        logic8(c, flags);
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 0xc4);
    m.ret(c, 8)
}

pub(super) fn delete_weapons(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_cff0 {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        reserve(c, 0x20);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        c.ebp = stack(c, m, 0x2c)?;
        c.eax = logic(c, c.ebp & 0xffff);
        c.eax *= 3;
        push(c, m, c.esi)?;
        c.esi = m.u32(header(c.edx, c.eax))?;
        let hand = m.u8(at(c.esi, 0x212))?;
        set_low(&mut c.eax, hand);
        set_low(&mut c.ebx, 0xff);
        cmp8(c, hand, 0xff);
        push(c, m, c.edi)?;
        m.set_u8(at(c.esi, 0x216), 0xff)?;
        if hand != 0xff {
            return drop_request(c, m, false);
        }
    }
    if pc == 0x0c_cff0 || pc == 0x0c_d05f {
        let hand = m.u8(at(c.esi, 0x213))?;
        cmp8(c, hand, c.ebx as u8);
        m.set_u8(at(c.esi, 0x217), c.ebx as u8)?;
        if hand != c.ebx as u8 {
            return drop_request(c, m, true);
        }
    }
    if pc != 0x0c_d0ae {
        c.eax = c.ebp;
        return m.call(c, 0x0c_cf20, 0x0c_d0ae);
    }
    restore(c, m)?;
    release(c, 0x20);
    m.ret(c, 4)
}

fn drop_request(c: &mut CpuAbi, m: &mut Guest, secondary: bool) -> Step {
    if secondary {
        c.ecx = logic(c, 0)
    } else {
        c.eax = logic(c, 0)
    }
    for off in (0x10..0x2c).step_by(4) {
        m.set_u32(local(c, off), 0)?
    }
    if !secondary {
        m.set_u32(local(c, 0x2c), 0)?
    }
    c.edi = local(c, 0x10);
    c.eax = c.ebp;
    if secondary {
        m.set_u32(local(c, 0x2c), 0)?
    }
    m.set_u32(local(c, 0x10), if secondary { 0x12 } else { 8 })?;
    m.set_u8(local(c, 0x14), 1)?;
    m.call(c, SUBMIT, if secondary { 0x0c_d0a7 } else { 0x0c_d05f })
}

pub(super) fn set_weapon(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x0c_ea70 => {
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.ebx = c.ecx;
            push(c, m, c.edi)?;
            set_low_word(&mut c.edi, c.edx as u16);
            c.edx = stack(c, m, 0x14)?;
            c.ecx = logic(c, c.edx & 0xffff);
            c.ebp = c.ecx * 3;
            c.ecx = m.u32(OBJECTS)?;
            c.ecx = m.u32(at(c.ecx, 0x44))?;
            c.ebp = shl(c, c.ebp, 2);
            cmp(c, c.ebx, NONE);
            c.esi = m.u32(at(at(c.ecx, c.ebp), 8))?;
            if c.ebx != NONE {
                push(c, m, c.edx)?;
                c.eax = c.ebx;
                return m.call(c, 0x10_ca80, 0x0c_eaa5);
            }
            cmp(c, c.eax, 4);
            c.edi = sx(c.edi);
            let slot = indexed(c.esi, c.edi, 4, 0x218);
            c.ecx = m.u32(slot)?;
            m.set_u32(slot, NONE)?;
            if c.eax != 4 {
                c.esi = c.ecx;
                c.ebx = c.edx;
                return m.call(c, 0x0c_e470, 0x0c_eae6);
            }
        }
        0x0c_eaa5 => {
            c.eax = c.ebx;
            return m.call(c, 0x10_cd50, 0x0c_eaac);
        }
        0x0c_eaac => {
            c.edi = sx(c.edi);
            m.set_u32(indexed(c.esi, c.edi, 4, 0x218), c.ebx)?;
            m.set_u32(indexed(c.esi, c.edi, 4, 0x228), 0)?;
        }
        0x0c_eb24 => {
            restore(c, m)?;
            return m.ret(c, 4);
        }
        _ => {}
    }
    if pc != 0x0c_eb1b {
        c.edx = m.u32(OBJECTS)?;
        c.eax = m.u32(at(c.edx, 0x44))?;
        c.ebp = m.u32(at(at(c.eax, c.ebp), 8))?;
        c.eax = m.u32(at(c.ebp, 0xd4))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.ecx = at(c.edi, 0x12);
            c.edx = shl(c, 1, c.ecx);
            c.ecx = at(c.edi, 0xe);
            c.esi = shl(c, 1, c.ecx);
            c.edx = logic(c, c.edx | c.esi);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            return m.call(c, MARK_UPDATE, 0x0c_eb1b);
        }
    }
    c.eax = stack(c, m, 0x14)?;
    m.call(c, 0x0c_ea00, 0x0c_eb24)
}

pub(super) fn put_away(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x0c_d4e0 {
        c.ecx = m.u32(OBJECTS)?;
        c.edx = m.u32(at(c.ecx, 0x44))?;
        reserve(c, 0x20);
        c.eax = logic(c, c.ebx & 0xffff);
        push(c, m, c.ebp)?;
        let value = word(m, local(c, 0x28))?;
        set_low_word(&mut c.ebp, value);
        c.eax *= 3;
        push(c, m, c.esi)?;
        c.esi = m.u32(header(c.edx, c.eax))?;
        c.eax = sx(c.ebp);
        let slot = m.u8(indexed(c.esi, c.eax, 1, 0x212))?;
        set_low(&mut c.edx, slot);
        c.eax = add(c, c.eax, c.esi);
        clear_low(c, |c| &mut c.ecx);
        cmp8(c, slot, 0xff);
        if slot != 0xff {
            let pending = m.u8(at(c.eax, 0x216))?;
            cmp8(c, pending, 0xff);
            if pending != 0xff {
                return holster_request(c, m);
            }
        }
        return holstered(c, m, None);
    }
    if pc == 0x0c_d574 {
        let accepted = test_al(c);
        c.edi = pop(c, m)?;
        if !accepted {
            return holstered(c, m, Some(false));
        }
        logic(c, sx(c.ebp));
        if c.ebp as u16 != 0 {
            c.eax = c.ebx;
            return m.call(c, 0x0c_ea00, 0x0c_d585);
        }
    }
    if pc != 0x0c_d595 {
        c.eax = m.u32(at(c.esi, 0x13c))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            return m.call(c, 0x15_20f0, 0x0c_d595);
        }
    }
    holstered(c, m, Some(true))
}

fn holstered(c: &mut CpuAbi, m: &Guest, result: Option<bool>) -> Step {
    c.esi = pop(c, m)?;
    match result {
        Some(true) => set_low(&mut c.eax, 1),
        Some(false) => clear_low(c, |c| &mut c.eax),
        None => set_low(&mut c.eax, c.ecx as u8),
    }
    c.ebp = pop(c, m)?;
    release(c, 0x20);
    m.ret(c, 8)
}

fn holster_request(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.ecx = logic(c, 0);
    m.set_u32(local(c, 8), 0)?;
    m.set_u32(local(c, 0xc), 0)?;
    let hand = c.ebp as u16;
    set_low_word(&mut c.edx, hand.wrapping_neg());
    cmp16(c, 0, hand);
    for off in [0x10, 0x14, 0x18] {
        m.set_u32(local(c, off), 0)?
    }
    m.set_u8(at(c.eax, 0x216), 0xff)?;
    let value = m.u8(local(c, 0x30))?;
    set_low(&mut c.eax, value);
    m.set_u32(local(c, 0x1c), 0)?;
    c.edx = logic(c, if hand == 0 { 0 } else { 10 });
    push(c, m, c.edi)?;
    m.set_u32(local(c, 0x24), 0)?;
    c.edx = add(c, c.edx, 8);
    m.set_u8(local(c, 0x10), c.eax as u8)?;
    c.edi = local(c, 0xc);
    c.eax = c.ebx;
    m.set_u32(local(c, 0x28), 0)?;
    m.set_u32(local(c, 0xc), c.edx)?;
    m.call(c, SUBMIT, 0x0c_d574)
}
