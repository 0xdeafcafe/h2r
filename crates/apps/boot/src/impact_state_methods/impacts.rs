//! An impact owns up to two looping sounds, two effects, and references
//! in its body's contact arrays. Release those before freeing the datum.
use super::*;

const SOUND_HANDLES: u32 = 0x4e_d28c;
const END_EFFECT: u32 = 0x17_7260;
const UPDATE_CONTACT: u32 = 0x22_77b0;
const DELETE_DATUM: u32 = 0x16_ba40;

fn change_count(c: &mut CpuAbi, m: &mut Guest, addr: u32, increase: bool) -> Fault {
    let old = word(m, addr)?;
    let (carry, defined) = (c.eflags & 1, c.eflags_defined & 1);
    let delta = if increase { u16::MAX } else { 1 };
    set_word(m, addr, old.wrapping_sub(delta))?;
    cmp16(c, old, delta);
    // Subtracting -1 produces the same signed overflow but opposite
    // auxiliary carry. Both INC and DEC preserve CF.
    if increase {
        c.eflags ^= 0x10;
    }
    c.eflags = c.eflags & !1 | carry;
    c.eflags_defined = c.eflags_defined & !1 | defined;
    Ok(())
}

pub(super) fn impact_new(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x22_64a0 => {
            c.edx = m.u32(IMPACTS)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 12)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            m.call(c, 0x16_b840, 0x22_64b3)
        }
        0x22_64b3 => {
            c.ebx = m.u32(at(c.edx, 0x44))?;
            c.edx = m.u32(OBJECTS)?;
            m.set_u32(local(c, 0x14), c.eax)?;
            c.eax = logic(c, c.eax & 0xffff);
            c.edx = m.u32(at(c.edx, 0x44))?;
            c.edi = c.eax * 5;
            c.eax = m.u32(BODIES)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            c.eax = m.u32(at(c.ebp, 4))?;
            c.eax = body_offset(c, c.eax);
            c.eax = m.u32(at(at(c.eax, c.ecx), 8))?;
            c.eax = logic(c, c.eax & 0xffff) * 3;
            c.eax = m.u32(indexed(c.edx, c.eax, 4, 8))?;
            c.eax = m.u32(c.eax)?;
            c.edi = shl(c, c.edi, 5);
            c.eax = logic(c, c.eax & 0xffff);
            c.edi = add(c, c.edi, c.ebx);
            c.ebx = m.u32(TAGS)?;
            c.eax = shl(c, c.eax, 4);
            c.esi = m.u32(at(at(c.eax, c.ebx), 8))?;
            c.eax = m.u32(at(c.ebp, 16))?;
            cmp(c, c.eax, NONE);
            if c.eax != NONE {
                c.eax = body_offset(c, c.eax);
                c.eax = m.u32(at(at(c.eax, c.ecx), 8))?;
                c.eax = logic(c, c.eax & 0xffff);
                c.ecx = c.eax * 3;
                c.edx = m.u32(indexed(c.edx, c.ecx, 4, 8))?;
                c.eax = m.u32(c.edx)?;
                c.eax = logic(c, c.eax & 0xffff);
                c.eax = shl(c, c.eax, 4);
                c.ebx = m.u32(at(at(c.eax, c.ebx), 8))?;
                set_low(&mut c.eax, m.u8(at(c.esi, 0x1a))?);
                set_low(&mut c.ecx, m.u8(at(c.ebx, 0x1a))?);
                cmp8(c, c.eax as u8, c.ecx as u8);
                if c.eax as u8 > c.ecx as u8 {
                    set_low(&mut c.eax, c.ecx as u8);
                }
                m.set_u8(at(c.edi, 11), c.eax as u8)?;
            } else {
                set_low(&mut c.ecx, m.u8(at(c.esi, 0x1a))?);
                m.set_u8(at(c.edi, 11), c.ecx as u8)?;
            }
            c.edx = stack(c, m, 0x18)?;
            c.esi = at(c.ebp, 0x1c);
            push(c, m, c.edx)?;
            c.ebx = c.esi;
            m.set_u8(at(c.edi, 2), 0)?;
            m.call(c, 0x22_a560, 0x22_6565)
        }
        0x22_6565 => {
            set_low(&mut c.eax, m.u8(at(c.esp, 0x18))?);
            m.set_u8(at(c.edi, 12), c.eax as u8)?;
            c.xmm[3] = [0; 16];
            store(c, m, at(c.edi, 4), 0)?;
            set_word(m, at(c.edi, 8), 0)?;
            m.set_u8(at(c.edi, 10), 0)?;
            c.ecx = m.u32(at(c.ebp, 4))?;
            m.set_u32(at(c.edi, 0x24), c.ecx)?;
            c.edx = m.u32(at(c.ebp, 0x10))?;
            m.set_u32(at(c.edi, 0x28), c.edx)?;
            set_low(&mut c.eax, m.u8(at(c.ebp, 0x34))?);
            m.set_u8(at(c.edi, 13), c.eax as u8)?;
            set_low(&mut c.ecx, m.u8(at(c.ebp, 0x38))?);
            m.set_u8(at(c.edi, 14), c.ecx as u8)?;
            m.set_u8(at(c.edi, 15), 0)?;
            set_low_word(&mut c.edx, word(m, at(c.ebp, 12))?);
            set_word(m, at(c.edi, 0x2c), c.edx as u16)?;
            set_low_word(&mut c.eax, word(m, at(c.ebp, 0x18))?);
            set_word(m, at(c.edi, 0x2e), c.eax as u16)?;
            c.ebx = logic(c, NONE);
            set_low(&mut c.eax, 0x7f);
            for off in [0x1c, 0x1e, 0x20] {
                m.set_u8(at(c.edi, off), 0x7f)?;
            }
            for off in [0x30, 0x34, 0x38, 0x3c] {
                m.set_u32(at(c.edi, off), NONE)?;
            }
            m.set_u8(at(c.edi, 0x1d), 0xff)?;
            m.set_u8(at(c.edi, 0x10), 0)?;
            m.set_u8(at(c.edi, 0x11), 0)?;
            store(c, m, at(c.edi, 0x14), 3)?;
            store(c, m, at(c.edi, 0x18), 3)?;
            m.set_u8(at(c.edi, 0x1f), 0xff)?;
            c.ecx = at(c.ebp, 0x28);
            c.edx = m.u32(c.ecx)?;
            c.eax = at(c.edi, 0x5c);
            m.set_u32(c.eax, c.edx)?;
            c.edx = m.u32(at(c.ecx, 4))?;
            m.set_u32(at(c.eax, 4), c.edx)?;
            c.ecx = m.u32(at(c.ecx, 8))?;
            m.set_u32(at(c.eax, 8), c.ecx)?;
            c.ecx = m.u32(0x46_87b0)?;
            m.call(c, 0x12_01a0, 0x22_6600)
        }
        0x22_6600 => {
            c.edx = m.u32(c.esi)?;
            m.set_u32(at(c.edi, 0x68), c.edx)?;
            c.eax = m.u32(at(c.esi, 4))?;
            m.set_u32(at(c.edi, 0x6c), c.eax)?;
            c.ecx = m.u32(at(c.esi, 8))?;
            m.set_u32(at(c.edi, 0x70), c.ecx)?;
            store(c, m, at(c.edi, 0x48), 3)?;
            store(c, m, at(c.edi, 0x4c), 3)?;
            m.set_u8(at(c.edi, 3), c.ebx as u8)?;
            store(c, m, at(c.edi, 0x8c), 3)?;
            m.set_u8(at(c.edi, 0x90), 0)?;
            m.set_u8(at(c.edi, 0x91), 0)?;
            c.edx = m.u32(at(c.ebp, 0x3a))?;
            m.set_u32(at(c.edi, 0x9c), c.edx)?;
            m.set_u32(at(c.edi, 0x94), c.ebx)?;
            store(c, m, at(c.edi, 0x98), 3)?;
            c.ecx = m.u32(at(c.ebp, 16))?;
            c.eax = m.u32(at(c.ebp, 4))?;
            m.call(c, 0x22_83e0, 0x22_6656)
        }
        0x22_6656 => {
            let active = test_al(c);
            let flags = m.u8(at(c.edi, 2))?;
            let flags = if active { flags | 2 } else { flags & !2 };
            set_low(&mut c.eax, flags);
            logic8(c, flags);
            m.set_u8(at(c.edi, 2), flags)?;
            let kind = m.u32(at(c.ebp, 0x34))?;
            cmp(c, kind, c.ebx);
            if kind != c.ebx {
                c.eax = stack(c, m, 0x14)?;
                restore(c, m)?;
                return m.ret(c, 8);
            }
            change_count(c, m, at(c.edi, 8), true)?;
            c.eax = m.u32(at(c.ebp, 0x14))?;
            c.ecx = m.u32(at(c.ebp, 8))?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            c.eax = c.edi;
            m.call(c, 0x22_81a0, 0x22_667e)
        }
        0x22_667e => {
            c.esi = stack(c, m, 0x14)?;
            c.eax = c.edi;
            m.call(c, UPDATE_CONTACT, 0x22_6689)
        }
        0x22_6689 => {
            c.edi = pop(c, m)?;
            c.eax = c.esi;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            c.ebx = pop(c, m)?;
            m.ret(c, 8)
        }
        _ => unreachable!(),
    }
}

fn release_sounds(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    c.eax = m.u32(at(c.ebx, 0x30))?;
    c.ecx = m.u32(SOUND_HANDLES)?;
    c.edx = logic(c, NONE);
    for off in [0x30, 0x34] {
        if off == 0x34 {
            c.eax = m.u32(at(c.ebx, off))?;
        }
        cmp(c, c.eax, c.edx);
        if c.eax == c.edx {
            continue;
        }
        let base = m.u32(at(c.ecx, 0x44))?;
        if off == 0x30 {
            c.edi = base;
        } else {
            c.ecx = base;
        }
        c.eax = logic(c, c.eax & 0xffff) * 3;
        let addr = indexed(base, c.eax, 8, 4);
        let flags = m.u8(addr)? | 2;
        m.set_u8(addr, flags)?;
        logic8(c, flags);
        c.eax = addr;
        m.set_u32(at(c.ebx, off), c.edx)?;
    }
    Ok(())
}

pub(super) fn impact_delete(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x22_66a0 => {
            reserve(c, 12);
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            push(c, m, c.esi)?;
            c.esi = stack(c, m, 0x1c)?;
            c.eax = logic(c, c.esi & 0xffff);
            c.ebx = c.eax * 5;
            c.eax = m.u32(IMPACTS)?;
            c.ecx = m.u32(at(c.eax, 0x44))?;
            c.ebx = shl(c, c.ebx, 5);
            c.eax = m.u32(at(at(c.ebx, c.ecx), 0x24))?;
            c.ebx = add(c, c.ebx, c.ecx);
            c.ecx = m.u32(BODIES)?;
            c.edx = m.u32(at(c.ecx, 0x44))?;
            c.eax = logic(c, c.eax & 0xffff);
            c.ebp = c.eax * 5;
            set_low(&mut c.eax, m.u8(at(c.ebx, 3))?);
            c.ebp = shl(c, c.ebp, 5);
            c.ebp = add(c, c.ebp, c.edx);
            cmp8(c, c.eax as u8, 0xff);
            push(c, m, c.edi)?;
            if c.eax as u8 != 0xff {
                c.edx = c.eax as i8 as u32;
                m.set_u32(indexed(SOUND_SLOTS, c.edx, 4, 0), NONE)?;
            }
            release_sounds(c, m)?;
            c.edi = m.u32(at(c.ebx, 0x38))?;
            cmp(c, c.edi, c.edx);
            if c.edi != c.edx {
                push(c, m, 1)?;
                return m.call(c, END_EFFECT, 0x22_6744);
            }
        }
        0x22_6744 => m.set_u32(at(c.ebx, 0x38), NONE)?,
        0x22_675a => {
            m.set_u32(at(c.ebx, 0x3c), NONE)?;
            return remove_contacts(c, m);
        }
        0x22_677a => return unlink(c, m),
        0x22_67ab => {
            m.set_u32(at(c.edi, 8), NONE)?;
            return scan_contacts(c, m, true);
        }
        0x22_681c => {
            load(c, m, 0, at(c.ebx, 0x14))?;
            c.ecx = c.ebx;
            return m.call(c, 0x22_9430, 0x22_6828);
        }
        0x22_6828 => {
            c.eax = stack(c, m, 0x10)?;
            c.ecx = stack(c, m, 0x18)?;
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            push(c, m, c.esi)?;
            return m.call(c, 0x22_94a0, 0x22_6838);
        }
        0x22_6838 => {
            clear_pair(c, m)?;
            return scan_pairs(c, m, true);
        }
        0x22_68bf => {
            m.set_u32(at(c.ebp, 0x20), NONE)?;
            return free_impact(c, m);
        }
        0x22_68d3 => {
            restore(c, m)?;
            release(c, 12);
            return m.ret(c, 4);
        }
        _ => unreachable!(),
    }
    c.edi = m.u32(at(c.ebx, 0x3c))?;
    cmp(c, c.edi, NONE);
    if c.edi != NONE {
        push(c, m, 1)?;
        return m.call(c, END_EFFECT, 0x22_675a);
    }
    remove_contacts(c, m)
}

fn remove_contacts(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = logic(c, 0);
    let count = word(m, at(c.ebx, 8))?;
    cmp16(c, count, 0);
    if count == 0 {
        return unlink(c, m);
    }
    let kind = m.u8(at(c.ebx, 13))?;
    cmp8(c, kind, 0xff);
    if kind != 0xff {
        c.eax = c.ebx;
        return m.call(c, UPDATE_CONTACT, 0x22_677a);
    }
    let count = m.u32(at(c.ebp, 0x8c))?;
    cmp(c, count, 0);
    m.set_u32(local(c, 0x14), 0)?;
    if count as i32 > 0 {
        m.set_u32(local(c, 0x10), 0)?;
        scan_contacts(c, m, false)
    } else {
        begin_pairs(c, m)
    }
}

fn scan_contacts(c: &mut CpuAbi, m: &mut Guest, mut advance: bool) -> Step {
    loop {
        if advance {
            c.eax = stack(c, m, 0x14)?;
            c.edx = stack(c, m, 0x10)?;
            c.ecx = m.u32(at(c.ebp, 0x8c))?;
            c.eax = inc(c, c.eax);
            c.edx = add(c, c.edx, 0x48);
            cmp(c, c.eax, c.ecx);
            m.set_u32(local(c, 0x14), c.eax)?;
            m.set_u32(local(c, 0x10), c.edx)?;
            if c.eax as i32 >= c.ecx as i32 {
                return begin_pairs(c, m);
            }
        }
        c.edi = m.u32(at(c.ebp, 0x88))?;
        c.ecx = stack(c, m, 0x10)?;
        c.eax = m.u32(at(at(c.edi, c.ecx), 8))?;
        c.edi = add(c, c.edi, c.ecx);
        cmp(c, c.eax, c.esi);
        if c.eax == c.esi {
            c.eax = c.ebx;
            return m.call(c, UPDATE_CONTACT, 0x22_67ab);
        }
        advance = true;
    }
}

fn begin_pairs(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(at(c.ebp, 0x80))?;
    c.edi = logic(c, 0);
    cmp(c, c.eax, 0);
    m.set_u32(local(c, 0x14), 0)?;
    if c.eax as i32 <= 0 {
        return unlink(c, m);
    }
    scan_pairs(c, m, false)
}

fn clear_pair(c: &mut CpuAbi, m: &mut Guest) -> Fault {
    change_count(c, m, at(c.ebx, 8), false)?;
    c.edx = m.u32(at(c.ebp, 0x7c))?;
    m.set_u32(at(at(c.edi, c.edx), 4), NONE)
}

fn scan_pairs(c: &mut CpuAbi, m: &mut Guest, mut advance: bool) -> Step {
    loop {
        if advance {
            c.eax = stack(c, m, 0x14)?;
            c.ecx = m.u32(at(c.ebp, 0x80))?;
            c.eax = inc(c, c.eax);
            c.edi = add(c, c.edi, 12);
            cmp(c, c.eax, c.ecx);
            m.set_u32(local(c, 0x14), c.eax)?;
            if c.eax as i32 >= c.ecx as i32 {
                return unlink(c, m);
            }
        }
        c.edx = m.u32(at(c.ebp, 0x7c))?;
        let handle = m.u32(at(at(c.edi, c.edx), 4))?;
        cmp(c, handle, c.esi);
        if handle == c.esi {
            c.ecx = 1;
            let count = word(m, at(c.ebx, 8))?;
            cmp16(c, count, 1);
            if count == 1 {
                set_low(&mut c.eax, m.u8(at(c.ebx, 16))?);
                cmp8(c, c.eax as u8, 1);
                c.eax = c.eax as i8 as u32;
                cmp(c, c.ecx, c.eax);
                if c.eax == 1 {
                    c.ecx = local(c, 0x10);
                    push(c, m, c.ecx)?;
                    c.edx = local(c, 0x1c);
                    push(c, m, c.edx)?;
                    push(c, m, c.esi)?;
                    push(c, m, c.ebx)?;
                    return m.call(c, 0x22_7990, 0x22_681c);
                }
            }
            clear_pair(c, m)?;
        }
        advance = true;
    }
}

// Drop the list entry by moving its last handle into the vacated slot.
fn unlink(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.eax = m.u32(at(c.ebp, 0x20))?;
    c.edx = m.u32(IMPACT_LISTS)?;
    c.ebx = m.u32(at(c.edx, 0x44))?;
    c.eax = logic(c, c.eax & 0xffff);
    c.eax = shl(c, c.eax, 6);
    c.eax = add(c, c.eax, c.ebx);
    c.ebx = word(m, at(c.eax, 2))? as i16 as u32;
    c.ecx = logic(c, 0);
    if logic(c, c.ebx) as i32 > 0 {
        c.edi = at(c.eax, 4);
        loop {
            let handle = m.u32(c.edi)?;
            cmp(c, handle, c.esi);
            if handle == c.esi {
                c.edi = m.u32(indexed(c.eax, c.ebx, 4, 0))?;
                m.set_u32(indexed(c.eax, c.ecx, 4, 4), c.edi)?;
                change_count(c, m, at(c.eax, 2), false)?;
                break;
            }
            c.esi = word(m, at(c.eax, 2))? as i16 as u32;
            c.ecx = inc(c, c.ecx);
            c.edi = add(c, c.edi, 4);
            cmp(c, c.ecx, c.esi);
            let done = c.ecx as i32 >= c.esi as i32;
            c.esi = stack(c, m, 0x20)?;
            if done {
                break;
            }
        }
    }
    c.eax = m.u32(at(c.ebp, 0x20))?;
    c.edi = m.u32(at(c.edx, 0x44))?;
    c.ecx = logic(c, c.eax & 0xffff);
    c.ecx = shl(c, c.ecx, 6);
    let count = word(m, at(at(c.ecx, c.edi), 2))?;
    cmp16(c, count, 0);
    if count == 0 {
        return m.call(c, DELETE_DATUM, 0x22_68bf);
    }
    free_impact(c, m)
}

fn free_impact(c: &mut CpuAbi, m: &mut Guest) -> Step {
    c.edx = m.u32(IMPACTS)?;
    c.eax = c.esi;
    m.call(c, DELETE_DATUM, 0x22_68d3)
}
