//! Named objects use signed name and placement indices. Replacement frees
//! the name first and assigns a fresh serial number to the old object.
use super::*;
use sim_objects::object_names;

const NAMES: u32 = 0x4de2d0;

pub(super) fn object_new_by_name(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbb670 {
        low_word(&mut c.eax, word(m, c.esp.wrapping_add(4))?);
        push(c, m, c.ebx)?;
        push(c, m, c.ebp)?;
        push(c, m, c.esi)?;
        c.ebp = NONE;
        let name = c.eax as i16;
        logic_flags(c, name as u32);
        push(c, m, c.edi)?;
        if name >= 0 {
            cmp16(c, name as u16, object_names::limit() as u16);
        }
        if let Some(name) = object_names::index(name) {
            c.edx = m.u32(NAMES)?;
            c.ecx = name;
            c.edi = m.u32(c.edx.wrapping_add(c.ecx * 4))?;
        } else {
            c.edi = c.ebp;
        }
        let replace = m.u8(c.esp.wrapping_add(24))?;
        low(&mut c.ecx, replace);
        cmp(c, c.edi, c.ebp);
        if c.edi != c.ebp {
            if replace == 0 {
                return finish_named(c, m);
            }
            pool(c, m)?;
            c.eax = index3(c, c.edi);
            let entry = header(c.edx, c.edi);
            c.esi = m.u32(entry.wrapping_add(8))?;
            c.ebx = m.u8(entry.wrapping_add(3))?.into();
            c.eax = entry;
            return m.call(c, 0xbf090, 0xbb6c7);
        }
    }
    if pc == 0xbb6c7 {
        c.eax = m.u32(SCENE)?;
        set_word(m, c.esi.wrapping_add(0x1a), c.ebp as u16)?;
        let serial = c.eax.wrapping_add(24);
        let old = m.u32(serial)?;
        m.set_u32(serial, old.wrapping_add(1))?;
        inc_flags(c, old);
        m.set_u8(c.esi.wrapping_add(0xaa), c.ebx as u8)?;
        m.set_u8(c.esi.wrapping_add(0xab), 2)?;
        set_word(m, c.esi.wrapping_add(0xa8), c.ebp as u16)?;
        c.eax = m.u32(serial)?;
        m.set_u32(c.esi.wrapping_add(0xa4), c.eax)?;
        low_word(&mut c.eax, word(m, c.esp.wrapping_add(0x14))?);
        m.set_u8(c.esi.wrapping_add(0xb0), 0)?;
    }
    if pc == 0xbb751 {
        c.ebp = c.eax;
        return finish_named(c, m);
    }
    // A name selects a row in the scenario's name block. The kind descriptor
    // provides the block offsets and the stride for its placement type.
    c.edx = m.u32(0x4e0350)?;
    c.eax = c.eax as i16 as u32;
    c.ecx = c.eax.wrapping_mul(9);
    c.eax = m.u32(c.edx.wrapping_add(0x4c))?;
    let row = c.eax.wrapping_add(c.ecx.wrapping_mul(4));
    low_word(&mut c.edi, word(m, row.wrapping_add(0x22))?);
    cmp16(c, c.edi as u16, c.ebp as u16);
    c.eax = row;
    if c.edi as u16 == c.ebp as u16 {
        return finish_named(c, m);
    }
    c.ecx = signed_word(m, row.wrapping_add(0x20))?;
    c.eax = m.u32(0x468630u32.wrapping_add(c.ecx.wrapping_mul(4)))?;
    c.ebx = signed_word(m, c.eax.wrapping_add(12))?;
    c.esi = c.eax;
    c.eax = signed_word(m, c.esi.wrapping_add(14))?;
    c.esi = signed_word(m, c.esi.wrapping_add(10))?;
    c.ebp = m.u32(c.esi.wrapping_add(c.edx).wrapping_add(4))?;
    c.edi = c.edi as i16 as u32;
    c.eax = imul(c, c.eax, c.edi);
    push(c, m, 0)?;
    push(c, m, 1)?;
    c.ebx = add(c, c.ebx, c.edx);
    push(c, m, c.ebx)?;
    push(c, m, c.edi)?;
    c.eax = add(c, c.eax, c.ebp);
    push(c, m, c.ecx)?;
    m.call(c, 0xbf0f0, 0xbb751)
}

fn finish_named(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.eax = c.ebp;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    m.ret(c, 8)
}

pub(super) fn object_new_from_scenario_internal(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xbf0f0 => {
            reserve(c, 0xc4);
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            c.edi = c.eax;
            c.esi = NONE;
            logic_flags(c, c.esi);
            let kind = word(m, c.edi)?;
            cmp16(c, kind, 0xffff);
            if kind == 0xffff {
                return failed(c, m);
            }
            let name = word(m, c.edi.wrapping_add(2))?;
            low_word(&mut c.eax, name);
            cmp16(c, name, 0xffff);
            if name != 0xffff {
                logic_flags(c, name as i16 as u32);
                if (name as i16) >= 0 {
                    cmp16(c, name, object_names::limit() as u16);
                }
                if let Some(name) = object_names::index(name as i16) {
                    c.ecx = m.u32(NAMES)?;
                    c.eax = name;
                    let handle = m.u32(c.ecx.wrapping_add(c.eax * 4))?;
                    cmp(c, handle, NONE);
                    if handle != NONE {
                        return failed(c, m);
                    }
                }
            }
            c.edx = arg(c, m, 0xe0)?;
            c.eax = arg(c, m, 0xd4)?;
            c.ecx = arg(c, m, 0xd0)?;
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            c.ecx = arg(c, m, 0xe4)?;
            c.eax = c.esp.wrapping_add(0x14);
            return m.call(c, 0xd5060, 0xbf157);
        }
        0xbf157 | 0xbf16f => {
            test_byte(c, c.eax as u8);
            if c.eax as u8 == 0 {
                return failed(c, m);
            }
            if pc == 0xbf157 {
                let check = m.u8(c.esp.wrapping_add(0xdc))?;
                low(&mut c.eax, check);
                test_byte(c, check);
                if check != 0 {
                    c.eax = c.esp.wrapping_add(8);
                    return m.call(c, 0xa7640, 0xbf16f);
                }
            }
            push(c, m, c.ebx)?;
            c.edx = c.esp.wrapping_add(12);
            push(c, m, c.edx)?;
            return m.call(c, 0xb7b40, 0xbf17e);
        }
        0xbf17e => {
            c.ebx = c.eax;
            cmp(c, c.ebx, NONE);
            if c.ebx != NONE {
                push(c, m, c.edi)?;
                return m.call(c, 0x108b10, 0xbf18b);
            }
        }
        0xbf18b | 0xbf19e => {
            if pc == 0xbf18b {
                c.ecx = 0;
                logic_flags(c, 0);
                c.ecx = word(m, c.edi.wrapping_add(2))?.into();
                cmp16(c, c.ecx as u16, 0xffff);
                if c.ecx != 0xffff {
                    c.edx = c.ebx;
                    return m.call(c, 0xbf050, 0xbf19e);
                }
            }
            push(c, m, c.ebx)?;
            return m.call(c, 0xa7870, 0xbf1a4);
        }
        _ => debug_assert_eq!(pc, 0xbf1a4),
    }
    c.eax = c.ebx;
    c.ebx = pop(c, m)?;
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    release(c, 0xc4);
    m.ret(c, 20)
}

fn failed(c: &mut CpuAbi, m: &Guest) -> Step {
    c.edi = pop(c, m)?;
    c.eax = c.esi;
    c.esi = pop(c, m)?;
    release(c, 0xc4);
    m.ret(c, 20)
}
