//! Effect creation records. The engine passes pointers to the records and
//! their marker arrays on the guest stack, including the default colors.
use super::*;

const NEW_EFFECT: u32 = 0x17_5fa0;
const BUILD_RECORD: u32 = 0x17_6a50;
const LOCATIONS: u32 = 0x17_6330;
const NEUTRAL: u32 = 0xff80_8080;

fn clear_record(c: &mut CpuAbi, m: &mut Guest, offset: u32) -> Fault {
    c.ecx = 24;
    c.edi = local(c, offset);
    let stride = if c.eflags & 0x400 == 0 {
        4
    } else {
        (-4i32) as u32
    };
    while c.ecx != 0 {
        m.set_u32(c.edi, c.eax)?;
        c.edi = at(c.edi, stride);
        c.ecx -= 1;
    }
    Ok(())
}

pub(super) fn spawn_at_point(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_65e0 => {
            reserve(c, 0x124);
            push(c, m, c.ebp)?;
            c.ebp = stack(c, m, 0x12c)?;
            cmp(c, c.ebp, NONE);
            if c.ebp != NONE && logic(c, c.esi) != 0 {
                push(c, m, c.edi)?;
                push(c, m, c.eax)?;
                c.eax = local(c, 12);
                c.edx = c.ebx;
                c.ecx = c.esi;
                c.edi = 6;
                return m.call(c, 0x17_63a0, 0x17_6613);
            }
        }
        0x17_6613 => {
            let mode = stack(c, m, 0x134)?;
            cmp(c, mode, 1);
            if mode == 1 {
                c.ecx = m.u32(c.esi)?;
                c.edx = m.u32(at(c.esi, 4))?;
                c.eax = m.u32(at(c.esi, 8))?;
                m.set_u32(local(c, 0xb0), c.ecx)?;
                c.ecx = m.u32(c.ebx)?;
                m.set_u32(local(c, 0xb4), c.edx)?;
                c.edx = m.u32(at(c.ebx, 4))?;
                m.set_u32(local(c, 0xb8), c.eax)?;
                c.eax = m.u32(at(c.ebx, 8))?;
                m.set_u32(local(c, 0xbc), c.ecx)?;
                m.set_u32(local(c, 0xc0), c.edx)?;
                m.set_u32(local(c, 0xc4), c.eax)?;
                m.set_u32(local(c, 0xc8), 0x0300_00d9)?;
                c.edi = 7;
            }
            c.ecx = stack(c, m, 0x138)?;
            push(c, m, c.ecx)?;
            c.edx = local(c, 12);
            push(c, m, c.edx)?;
            push(c, m, c.edi)?;
            push(c, m, c.ebp)?;
            c.edx = local(c, 0xdc);
            m.set_u32(c.edx, 0)?;
            return m.call(c, BUILD_RECORD, 0x17_668d);
        }
        0x17_668d => {
            c.eax = c.edx;
            push(c, m, c.eax)?;
            return m.call(c, NEW_EFFECT, 0x17_6695);
        }
        0x17_6695 => c.edi = pop(c, m)?,
        _ => unreachable!(),
    }
    c.eax = logic(c, NONE);
    c.ebp = pop(c, m)?;
    release(c, 0x124);
    m.ret(c, 12)
}

pub(super) fn spawn_on_object(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_66b0 => {
            reserve(c, 0xa4);
            load(c, m, 0, 0x45_dbc0)?;
            push(c, m, c.esi)?;
            c.eax = logic(c, 0);
            push(c, m, c.edi)?;
            clear_record(c, m, 8)?;
            c.esi = stack(c, m, 8)?;
            c.eax = logic(c, NONE);
            set_word(m, local(c, 0x20), 0xffff)?;
            m.set_u32(local(c, 0x18), NONE)?;
            m.set_u32(local(c, 0x14), NONE)?;
            set_word(m, local(c, 0x1c), 0xffff)?;
            c.ecx = logic(c, 0);
            c.eax = NEUTRAL;
            m.set_u32(local(c, 0x5c), c.eax)?;
            m.set_u32(local(c, 0x60), c.eax)?;
            c.eax = stack(c, m, 0xb0)?;
            m.set_u32(local(c, 0x38), 0)?;
            m.set_u32(local(c, 0x64), 0)?;
            c.ecx = stack(c, m, 0xb4)?;
            m.set_u32(local(c, 12), c.eax)?;
            c.eax = stack(c, m, 0xb8)?;
            c.esi = logic(c, c.esi | 7);
            m.set_u32(local(c, 0x3c), c.ecx)?;
            set_low_word(&mut c.ecx, word(m, at(c.esp, 0xbc))?);
            m.set_u32(local(c, 8), c.esi)?;
            m.set_u32(local(c, 0x40), c.eax)?;
            c.esi = local(c, 0x68);
            c.eax = c.edx;
            store(c, m, local(c, 0x48), 0)?;
            store(c, m, local(c, 0x4c), 0)?;
            m.set_u32(local(c, 0x10), c.edx)?;
            set_word(m, local(c, 0x44), c.ecx as u16)?;
            m.call(c, 0x0b_9dd0, 0x17_674d)
        }
        0x17_674d => {
            c.eax = local(c, 0x74);
            c.ecx = c.esi;
            m.call(c, LOCATIONS, 0x17_6758)
        }
        0x17_6758 => {
            c.edx = c.eax;
            c.eax = local(c, 8);
            push(c, m, c.eax)?;
            m.set_u32(local(c, 0x28), c.edx)?;
            m.set_u32(local(c, 0x2c), 2)?;
            m.call(c, NEW_EFFECT, 0x17_6770)
        }
        0x17_6770 => {
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            release(c, 0xa4);
            m.ret(c, 16)
        }
        _ => unreachable!(),
    }
}

// Both marker forms initialize a damage owner and two neutral colors.
// Their local frames have different saved registers before the record.
fn marker_defaults(c: &mut CpuAbi, m: &mut Guest, base: u32) -> Fault {
    m.set_u32(local(c, base + 0x10), NONE)?;
    m.set_u32(local(c, base + 12), NONE)?;
    set_word(m, local(c, base + 0x14), 0xffff)?;
    c.ecx = NEUTRAL;
    m.set_u32(local(c, base + 0x54), NEUTRAL)?;
    m.set_u32(local(c, base + 0x58), NEUTRAL)?;
    Ok(())
}

pub(super) fn spawn_at_marker(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_6870 => {
            reserve(c, 0x108);
            push(c, m, c.ebx)?;
            push(c, m, c.edi)?;
            c.ebx = c.eax;
            c.eax = logic(c, 0);
            clear_record(c, m, 8)?;
            c.edi = stack(c, m, 8)?;
            c.ecx = logic(c, NONE);
            marker_defaults(c, m, 8)?;
            c.ecx = stack(c, m, 0x114)?;
            c.edi = logic(c, c.edi | 5);
            cmp(c, c.edx, 0);
            m.set_u32(local(c, 0x3c), 0)?;
            m.set_u32(local(c, 0x40), 0)?;
            set_word(m, local(c, 0x44), 0)?;
            m.set_u32(local(c, 0x64), 0)?;
            m.set_u32(local(c, 8), c.edi)?;
            m.set_u32(local(c, 12), c.ecx)?;
            if c.edx != 0 {
                c.eax = m.u32(c.edx)?;
                c.ecx = m.u32(at(c.edx, 4))?;
                c.edx = m.u32(at(c.edx, 8))?;
                m.set_u32(local(c, 0x14), c.eax)?;
                m.set_u32(local(c, 0x18), c.ecx)?;
                m.set_u32(local(c, 0x1c), c.edx)?;
            }
            c.ecx = stack(c, m, 0x120)?;
            set_low_word(&mut c.eax, word(m, at(c.esp, 0x118))?);
            c.edx = stack(c, m, 0x124)?;
            push(c, m, 1)?;
            push(c, m, c.esi)?;
            m.set_u32(local(c, 0x18), c.ebx)?;
            store(c, m, local(c, 0x50), 0)?;
            load(c, m, 0, local(c, 0x124))?;
            m.set_u32(local(c, 0x58), c.ecx)?;
            push(c, m, c.ebx)?;
            clear_low(c, |c| &mut c.ecx);
            c.ebx = local(c, 0xac);
            set_word(m, local(c, 0x2c), c.eax as u16)?;
            m.set_u32(local(c, 0x44), c.esi)?;
            store(c, m, local(c, 0x58), 0)?;
            m.set_u32(local(c, 0x60), c.edx)?;
            m.call(c, 0x0b_8d30, 0x17_6935)
        }
        0x17_6935 => {
            c.eax = local(c, 0x68);
            c.ecx = local(c, 0x100);
            m.call(c, LOCATIONS, 0x17_6945)
        }
        0x17_6945 => {
            c.ecx = local(c, 8);
            push(c, m, c.ecx)?;
            m.set_u32(local(c, 0x28), c.eax)?;
            m.set_u32(local(c, 0x2c), 2)?;
            m.call(c, NEW_EFFECT, 0x17_695b)
        }
        0x17_695b => {
            c.edi = pop(c, m)?;
            c.ebx = pop(c, m)?;
            release(c, 0x108);
            m.ret(c, 20)
        }
        _ => unreachable!(),
    }
}

pub(super) fn spawn_with_locations(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0x17_6a3d {
        release(c, 0x60);
        return m.ret(c, 36);
    }
    reserve(c, 0x60);
    c.eax = logic(c, 0);
    push(c, m, c.edi)?;
    clear_record(c, m, 4)?;
    c.ecx = logic(c, NONE);
    cmp(c, c.edx, 0);
    marker_defaults(c, m, 4)?;
    c.ecx = stack(c, m, 0x68)?;
    m.set_u32(local(c, 0x38), 0)?;
    m.set_u32(local(c, 0x3c), 0)?;
    set_word(m, local(c, 0x40), 0)?;
    m.set_u32(local(c, 0x34), 0)?;
    m.set_u32(local(c, 0x60), 0)?;
    m.set_u32(local(c, 4), 5)?;
    m.set_u32(local(c, 8), c.ecx)?;
    c.edi = pop(c, m)?;
    if c.edx != 0 {
        c.ecx = m.u32(c.edx)?;
        m.set_u32(local(c, 12), c.ecx)?;
        c.ecx = m.u32(at(c.edx, 4))?;
        c.edx = m.u32(at(c.edx, 8))?;
        m.set_u32(local(c, 0x10), c.ecx)?;
        m.set_u32(local(c, 0x14), c.edx)?;
    }
    c.ecx = stack(c, m, 0x68)?;
    set_low_word(&mut c.edx, word(m, at(c.esp, 0x6c))?);
    m.set_u32(local(c, 8), c.ecx)?;
    c.ecx = stack(c, m, 0x7c)?;
    m.set_u32(local(c, 0x48), c.ecx)?;
    c.ecx = word(m, local(c, 0x70))? as i16 as u32;
    set_word(m, local(c, 0x18), c.edx as u16)?;
    c.edx = stack(c, m, 0x80)?;
    m.set_u32(local(c, 0x20), c.ecx)?;
    let extended = m.u8(local(c, 0x84))?;
    cmp8(c, extended, 0);
    m.set_u32(local(c, 0x4c), c.edx)?;
    c.edx = stack(c, m, 0x74)?;
    store(c, m, local(c, 0x40), 0)?;
    load(c, m, 0, local(c, 0x78))?;
    store(c, m, local(c, 0x44), 0)?;
    m.set_u32(local(c, 0x1c), c.edx)?;
    if extended != 0 {
        m.set_u32(c.esp, 7)?;
    }
    c.eax = c.esp;
    push(c, m, c.eax)?;
    m.call(c, NEW_EFFECT, 0x17_6a3d)
}

fn copy_owner(c: &mut CpuAbi, m: &mut Guest, source: u32, offset: u32) -> Fault {
    if logic(c, source) != 0 {
        c.ecx = m.u32(source)?;
        c.edx = m.u32(at(source, 4))?;
        c.eax = m.u32(at(source, 8))?;
        m.set_u32(local(c, offset), c.ecx)?;
        m.set_u32(local(c, offset + 4), c.edx)?;
        m.set_u32(local(c, offset + 8), c.eax)?;
    }
    Ok(())
}

pub(super) fn spawn_with_owner(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0x17_6ad0 | 0x17_6b60 => {
            reserve(c, 0x60);
            let extended = pc == 0x17_6ad0;
            if extended {
                c.eax = stack(c, m, 0x7c)?;
            }
            push(c, m, c.eax)?;
            c.eax = stack(c, m, 0x68)?;
            push(c, m, c.ecx)?;
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            c.edx = local(c, 16);
            m.set_u32(c.edx, 0)?;
            m.call(
                c,
                BUILD_RECORD,
                if extended { 0x17_6af0 } else { 0x17_6b7c },
            )
        }
        0x17_6af0 => {
            copy_owner(c, m, c.esi, 12)?;
            copy_owner(c, m, c.edi, 0x24)?;
            c.ecx = stack(c, m, 0x74)?;
            load(c, m, 0, local(c, 0x6c))?;
            c.edx = stack(c, m, 0x78)?;
            c.eax = stack(c, m, 0x68)?;
            m.set_u32(local(c, 0x48), c.ecx)?;
            c.ecx = c.esp;
            store(c, m, local(c, 0x40), 0)?;
            load(c, m, 0, local(c, 0x70))?;
            push(c, m, c.ecx)?;
            store(c, m, local(c, 0x48), 0)?;
            m.set_u32(local(c, 0x50), c.edx)?;
            m.set_u32(local(c, 0x34), c.eax)?;
            m.call(c, NEW_EFFECT, 0x17_6b59)
        }
        0x17_6b7c => {
            copy_owner(c, m, c.esi, 12)?;
            c.ecx = c.esp;
            push(c, m, c.ecx)?;
            m.call(c, NEW_EFFECT, 0x17_6b9d)
        }
        0x17_6b59 | 0x17_6b9d => {
            release(c, 0x60);
            m.ret(c, if pc == 0x17_6b59 { 28 } else { 4 })
        }
        _ => unreachable!(),
    }
}
