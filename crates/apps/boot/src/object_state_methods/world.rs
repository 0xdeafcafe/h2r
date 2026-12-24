//! Activation, removal, visibility and callbacks over the object table.
use super::*;

pub(super) fn activate(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xb7290 {
        table(c, m)?;
        c.eax = header(c.edx, c.edi);
        let flags = m.u8(c.eax.wrapping_add(2))?;
        low(&mut c.ecx, flags);
        test_byte(c, flags & 1);
        if flags & 1 != 0 {
            return m.ret(c, 0);
        }
        c.edx = NONE;
        let cluster = word(m, c.eax.wrapping_add(4))?;
        sub_flags(c, cluster.into(), NONE, 16);
        if cluster == 0xffff {
            return m.ret(c, 0);
        }
        push(c, m, c.esi)?;
        c.esi = m.u32(c.eax.wrapping_add(8))?;
        let parent = m.u32(c.esi.wrapping_add(0x14))?;
        cmp(c, parent, NONE);
        if parent != NONE {
            c.esi = pop(c, m)?;
            return m.ret(c, 0);
        }
        low(&mut c.ecx, flags | 1);
        test_byte(c, flags | 1);
        m.set_u8(c.eax.wrapping_add(2), flags | 1)?;
        low(&mut c.ecx, m.u8(c.eax.wrapping_add(3))?);
        c.edx = 1u32.wrapping_shl(c.ecx);
        logic_flags(c, c.edx & 0x1883);
        if c.edx & 0x1883 != 0 {
            c.ecx = c.edi;
            return m.call(c, 0x1c3850, 0xb72e0);
        }
    }
    c.eax = m.u32(c.esi.wrapping_add(4))? >> 14;
    logic_flags(c, c.eax & 1);
    if c.eax & 1 != 0 {
        c.eax = m.u32(GLOBALS)?;
        let at = c.eax.wrapping_add(4);
        let old = word(m, at)?;
        let next = old.wrapping_add(1);
        // INC preserves CF, already cleared by TEST.
        logic_flags(c, next as i16 as u32);
        c.eflags |= u32::from((old ^ next) & 0x10) | (u32::from(old == 0x7fff) << 11);
        c.eflags_defined |= 0x10;
        m.write(at, next.to_le_bytes())?;
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn disconnect_map(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xb87b0 => {
            table(c, m)?;
            push(c, m, c.ebx)?;
            push(c, m, c.ebp)?;
            c.ebp = arg(c, m, 12)?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            push(c, m, 0)?;
            push(c, m, 0)?;
            c.eax = c.ebp & 0xffff;
            logic_flags(c, c.eax);
            push(c, m, 0)?;
            c.eax *= 3;
            c.esi = body(m, c.edx, c.ebp)?;
            push(c, m, 1)?;
            c.ebx = header(c.edx, c.ebp);
            push(c, m, c.ebp)?;
            m.call(c, 0xbef30, 0xb87e0)
        }
        0xb87e0 => {
            c.eax = m.u32(c.esi.wrapping_add(4))? >> 9;
            logic_flags(c, c.eax & 1);
            c.edi = if c.eax & 1 != 0 { 0x4de2e0 } else { 0x4de2d4 };
            c.ecx = c.esi.wrapping_add(0x60);
            push(c, m, c.ecx)?;
            push(c, m, c.ebp)?;
            m.call(c, 0x1cae40, 0xb87fe)
        }
        _ => {
            let flags = c.esi.wrapping_add(4);
            let next = m.u32(flags)? & !0x100;
            logic_flags(c, next);
            m.set_u32(flags, next)?;
            low(&mut c.eax, m.u8(c.ebx.wrapping_add(2))?);
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.eax &= !0x40;
            test_byte(c, c.eax as u8);
            c.ebp = pop(c, m)?;
            m.set_u8(c.ebx.wrapping_add(2), c.eax as u8)?;
            c.ebx = pop(c, m)?;
            m.ret(c, 4)
        }
    }
}

pub(super) fn disconnect_physics(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xb8840 {
        table(c, m)?;
        c.eax &= 0xffff;
        logic_flags(c, c.eax);
        push(c, m, c.esi)?;
        c.esi = body(m, c.edx, c.eax)?;
        c.eax = m.u32(c.esi.wrapping_add(0xb4))?;
        cmp(c, c.eax, NONE);
        if c.eax != NONE {
            c.ecx = (c.eax & 0xffff) * 160;
            c.eax = m.u32(PHYSICS)?;
            c.edx = m.u32(c.eax.wrapping_add(0x44))?;
            add_flags(c, c.ecx, c.edx);
            c.ecx = c.ecx.wrapping_add(c.edx);
            return m.call(c, 0x1d1260, 0xb887b);
        }
    }
    let at = c.esi.wrapping_add(0xc0);
    let next = m.u8(at)? & !0x40;
    test_byte(c, next);
    m.set_u8(at, next)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn cluster_payload(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xb88e0 {
        c.ecx = c.edx & 0xffff;
        logic_flags(c, c.ecx);
        c.eax = c.ecx * 3;
        c.ecx = m.u32(OBJECTS)?;
        c.ecx = m.u32(c.ecx.wrapping_add(0x44))?;
        push(c, m, c.esi)?;
        c.esi = body(m, c.ecx, c.edx)?;
        c.ecx = m.u32(c.esi.wrapping_add(4))? >> 9;
        c.eax = 0;
        logic_flags(c, c.ecx & 1);
        if c.ecx & 1 != 0 {
            c.eax = c.edx;
            return m.call(c, 0x16b430, 0xb890d);
        }
    }
    let kind = m.u8(c.esi.wrapping_add(0xaa))? as i8 as i16;
    m.write(c.edi.wrapping_add(2), (c.eax as u16).to_le_bytes())?;
    m.write(c.edi, kind.to_le_bytes())?;
    c.eax = c.esi.wrapping_add(0x40);
    c.edx = m.u32(c.eax)?;
    c.ecx = c.edi.wrapping_add(4);
    m.set_u32(c.ecx, c.edx)?;
    c.edx = m.u32(c.eax.wrapping_add(4))?;
    m.set_u32(c.ecx.wrapping_add(4), c.edx)?;
    c.eax = m.u32(c.eax.wrapping_add(8))?;
    m.set_u32(c.ecx.wrapping_add(8), c.eax)?;
    c.ecx = m.u32(c.esi.wrapping_add(0x4c))?;
    m.set_u32(c.edi.wrapping_add(16), c.ecx)?;
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

pub(super) fn set_hidden(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xb9c60 => {
            table(c, m)?;
            push(c, m, c.esi)?;
            c.esi = c.eax;
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.eax *= 3;
            push(c, m, c.edi)?;
            c.edi = body(m, c.edx, c.esi)?;
            let hide = m.u8(c.esp.wrapping_add(12))? != 0;
            let at = c.edi.wrapping_add(4);
            low(&mut c.eax, m.u8(at)?);
            logic_flags(c, c.eax & 1);
            if hide != (c.eax & 1 != 0) {
                // Showing clears the bit before checking the root. Hiding
                // waits until the old attachments have been disconnected.
                if !hide {
                    c.edx = m.u32(at)? & !1;
                    logic_flags(c, c.edx);
                    m.set_u32(at, c.edx)?;
                }
                c.eax = c.esi;
                return m.call(c, 0xb9d20, if hide { 0xb9c8f } else { 0xb9cc3 });
            }
        }
        0xb9c8f | 0xb9cc3 | 0xb9ca1 | 0xb9cd5 => {
            let hide = matches!(pc, 0xb9c8f | 0xb9ca1);
            if matches!(pc, 0xb9c8f | 0xb9cc3) {
                test_byte(c, c.eax as u8);
                if c.eax as u8 != 0 {
                    push(c, m, 0)?;
                    push(c, m, 0)?;
                    push(c, m, u32::from(!hide))?;
                    push(c, m, u32::from(hide))?;
                    push(c, m, c.esi)?;
                    return m.call(c, 0xbef30, if hide { 0xb9ca1 } else { 0xb9cd5 });
                }
            }
            if hide {
                let at = c.edi.wrapping_add(4);
                let next = m.u32(at)? | 1;
                logic_flags(c, next);
                m.set_u32(at, next)?;
            }
            return m.call(c, 0xb8b70, if hide { 0xb9caa } else { 0xb9cda });
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn cinematic_collision(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbc100 {
        push(c, m, c.esi)?;
        c.esi = c.eax;
        cmp(c, c.esi, NONE);
        if c.esi != NONE {
            table(c, m)?;
            let enable = m.u8(c.esp.wrapping_add(8))? != 0;
            c.eax = body(m, c.edx, c.esi)?.wrapping_add(4);
            c.ecx = m.u32(c.eax)?;
            if enable {
                c.ecx |= 1 << 20;
            } else {
                c.ecx &= !(1 << 20);
            }
            logic_flags(c, c.ecx);
            m.set_u32(c.eax, c.ecx)?;
            return m.call(c, 0xb8b70, if enable { 0xbc137 } else { 0xbc148 });
        }
    }
    c.esi = pop(c, m)?;
    m.ret(c, 4)
}

pub(super) fn make_noise(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbfc30 {
        push(c, m, c.ecx)?;
        push(c, m, c.ebx)?;
        push(c, m, c.edi)?;
        c.edi = c.ecx;
        c.ebx = c.eax;
        if c.edi != NONE {
            table(c, m)?;
            c.eax = (c.edi & 0xffff) * 3;
            c.ecx = 1;
            m.set_u32(c.esp.wrapping_add(8), 1)?;
            low(&mut c.ecx, m.u8(header(c.edx, c.edi).wrapping_add(3))?);
            c.eax = arg(c, m, 8)?.wrapping_shl(c.ecx);
            logic_flags(c, c.eax & 3);
            if c.eax & 3 != 0 {
                c.edx = arg(c, m, 16)?;
                return m.call(c, 0x1ca130, 0xbfc6f);
            }
        }
    }
    c.edi = pop(c, m)?;
    cmp(c, c.ebx, 2);
    let loud = c.ebx == 2;
    c.ebx = pop(c, m)?;
    if loud {
        c.ecx = m.u32(0x510c54)?;
        c.edx = m.u32(c.ecx.wrapping_add(8))?;
        c.eax = m.u32(GLOBALS)?;
        m.set_u32(c.eax.wrapping_add(0x14), c.edx)?;
    }
    c.ecx = pop(c, m)?;
    m.ret(c, 4)
}

// All object types, no required flags. The two walks keep the iterator
// above their respective result slots.
fn begin_walk(c: &mut CpuAbi, m: &mut Guest, deletion: bool) -> Step {
    reserve(c, 20);
    c.eax = NONE;
    logic_flags(c, NONE);
    if deletion {
        push(c, m, c.ebx)?;
    }
    let cursor = c.esp.wrapping_add(if deletion { 8 } else { 4 });
    m.set_u32(cursor, NONE)?;
    m.set_u32(cursor.wrapping_add(8), NONE)?;
    c.eax = cursor;
    if deletion {
        c.ebx = 0;
        logic_flags(c, 0);
    }
    push(c, m, c.eax)?;
    m.set_u32(cursor.wrapping_add(12), 0x86868686)?;
    m.set_u8(cursor.wrapping_add(4), 0)?;
    m.write(cursor.wrapping_add(6), [0; 2])?;
    m.call(c, 0xbaeb0, if deletion { 0xbb8ac } else { 0xbfcec })
}

pub(super) fn deleted_object(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    match pc {
        0xbb880 => return begin_walk(c, m, true),
        0xbb8ca => {
            c.ecx = c.esp.wrapping_add(12);
            push(c, m, c.ecx)?;
            return m.call(c, 0xbaeb0, 0xbb8d4);
        }
        0xbb8ac => {
            cmp(c, c.eax, c.ebx);
            m.set_u32(c.esp.wrapping_add(4), c.eax)?;
            if c.eax != c.ebx {
                push(c, m, c.esi)?;
                c.esi = arg(c, m, 32)?;
                c.ebx = arg(c, m, 20)?;
                push(c, m, c.esi)?;
                return m.call(c, 0x108ef0, 0xbb8ca);
            }
        }
        _ => {
            logic_flags(c, c.eax);
            m.set_u32(c.esp.wrapping_add(8), c.eax)?;
            if c.eax != 0 {
                c.ebx = arg(c, m, 20)?;
                push(c, m, c.esi)?;
                return m.call(c, 0x108ef0, 0xbb8ca);
            }
            c.esi = pop(c, m)?;
        }
    }
    c.ebx = pop(c, m)?;
    release(c, 20);
    m.ret(c, 4)
}

pub(super) fn setup_lightprobes(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Step {
    if pc == 0xbfcc0 {
        return begin_walk(c, m, false);
    }
    if pc == 0xbfcfc {
        c.ecx = c.esp.wrapping_add(4);
        push(c, m, c.ecx)?;
        return m.call(c, 0xbaeb0, 0xbfd06);
    }
    logic_flags(c, c.eax);
    m.set_u32(c.esp, c.eax)?;
    if c.eax != 0 {
        c.eax = arg(c, m, 12)?;
        return m.call(c, 0xbfd20, 0xbfcfc);
    }
    release(c, 20);
    m.ret(c, 0)
}
