use super::*;

const READ: u32 = 0x2174b0;
const WRITE: u32 = 0x217520;
const PUMP: u32 = 0x125d60;
const YIELD: u32 = 0x2d2084;
const TICKET: u32 = 0x10c;

pub(super) fn reset_mapping(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x123b00 => {
            c.eax = m.u32(0x4e6080)?;
            for v in [c.esi, 4, 0x3be000, c.eax] {
                push(c, m, v)?
            }
            c.esi = c.eax;
            m.call(c, 0x2d15da, 0x123b15)
        }
        0x123b15 => {
            push(c, m, 0x404)?;
            push(c, m, 0x40000)?;
            c.esi = add(c, c.esi, 0x3be000);
            push(c, m, c.esi)?;
            m.call(c, 0x2d15da, 0x123b2b)
        }
        _ => {
            c.esi = pop(c, m)?;
            m.ret(c, 4)
        }
    }
}
pub(super) fn dispose(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x123bf0 {
        if load_al(c, m, 0x4e3b60)? {
            push(c, m, c.edi)?;
            m.set_u8(0x5020d8, 0)?;
            return m.call(c, 0x2150f0, 0x123c06);
        }
    } else {
        c.ecx = 0x950;
        c.eax = 0;
        logic_flags(c, 0);
        c.edi = 0x4e3b60;
        fill(c, m)?;
        c.edi = pop(c, m)?;
    }
    m.ret(c, 0)
}
pub(super) fn new_bsp(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(0x4e6094)?;
    half(&mut c.ecx, word(m, 0x4686c4)?);
    set_word(m, at(c.eax, 0x1248), c.ecx)?;
    m.ret(c, 0)
}
pub(super) fn terminated(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x124190 {
        c.eax = m.u32(0x51ea10)?;
        test(c, c.eax);
        if c.eax as i32 <= 0 {
            push(c, m, c.esi)?;
            c.esi = m.u32(sp(c, 8))?;
            return m.call(c, 0x12d520, 0x1241a3);
        }
    } else {
        c.esi = pop(c, m)?
    }
    m.ret(c, 8)
}
pub(super) fn read_header(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x124360 {
        for v in [c.eax, 0x3fcd78, 0, 0x1288, c.ecx] {
            push(c, m, v)?
        }
        return m.call(c, READ, 0x124373);
    }
    m.ret(c, 0)
}

pub(super) fn file_reference(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x124490 => {
            reserve(c, 0x400);
            let drive = m.u8(c.ecx)?;
            byte(&mut c.eax, drive);
            cmp8(c, drive, b'a');
            push(c, m, c.ebp)?;
            c.ebp = m.u32(sp(c, 0x408))?;
            push(c, m, c.esi)?;
            push(c, m, c.edi)?;
            m.set_u8(sp(c, 12), 0)?;
            let letter = if drive.is_ascii_lowercase() {
                cmp8(c, drive, b'z');
                true
            } else {
                cmp8(c, drive, b'A');
                if (drive as i8) < 65 {
                    false
                } else {
                    cmp8(c, drive, b'Z');
                    drive <= 90
                }
            };
            let absolute =
                letter && cmp8(c, m.u8(at(c.ecx, 1))?, b':') && cmp8(c, m.u8(at(c.ecx, 2))?, 92);
            push(c, m, c.ecx)?;
            push(c, m, if absolute { 0x4534b0 } else { 0x4534a0 })?;
            c.esi = sp(c, 20);
            return m.call(c, 0xb66c0, 0x1244da);
        }
        0x1244da => {
            c.eax = 0;
            logic_flags(c, 0);
            c.ecx = 68;
            c.edi = c.ebp;
            fill(c, m)?;
            byte(&mut c.eax, m.u8(at(c.ebp, 4))?);
            release(c, 8);
            let existing = test(c, c.eax & 1);
            m.set_u32(c.ebp, 0x66696c6f)?;
            set_word(m, at(c.ebp, 6), NONE)?;
            if existing {
                c.ecx = at(c.ebp, 8);
                return m.call(c, 0x1373c0, 0x124504);
            }
        }
        0x124510 => {
            let addr = at(c.ebp, 4);
            let v = m.u8(addr)? | 1;
            m.set_u8(addr, v)?;
            logic_flags(c, v as i8 as u32);
            c.edi = pop(c, m)?;
            c.esi = pop(c, m)?;
            c.ebp = pop(c, m)?;
            release(c, 0x400);
            return m.ret(c, 4);
        }
        _ => {}
    }
    c.esi = at(c.ebp, 8);
    c.edi = sp(c, 12);
    m.call(c, 0x137320, 0x124510)
}
pub(super) fn revert_time(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(CLOCK)?;
    c.ecx = m.u32(at(c.eax, 8))?;
    m.set_u32(0x4e6090, c.ecx)?;
    m.set_u8(at(c.eax, 1), 0)?;
    m.ret(c, 4)
}

/// File position advances by the actual byte count, even on a short read.
pub(super) fn read_core(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x124640 => {
            reserve(c, 0x118);
            push(c, m, c.ebx)?;
            c.eax = sp(c, 12);
            push(c, m, c.eax)?;
            m.set_u8(sp(c, 11), 0)?;
            return m.call(c, 0x124490, 0x124656);
        }
        0x124656 => {
            c.ecx = sp(c, 8);
            push(c, m, c.ecx)?;
            push(c, m, 1)?;
            c.ebx = sp(c, 20);
            return m.call(c, 0x136970, 0x124666);
        }
        0x124666 => {
            if test_al(c) {
                c.eax = m.u32(sp(c, 0x120))?;
                c.ecx = m.u32(sp(c, 0x114))?;
                push(c, m, 0)?;
                c.edx = sp(c, 12);
                for v in [c.edx, c.esi, c.eax, c.ecx] {
                    push(c, m, v)?
                }
                byte(&mut c.ebx, 0);
                logic_flags(c, 0);
                return m.call(c, 0x2d2241, 0x12468d);
            }
            byte(&mut c.eax, m.u8(at(c.esp, 7))?);
        }
        0x12468d | 0x1246a2 => {
            if pc == 0x12468d && test(c, c.eax) {
                if !equal(c, m.u32(sp(c, 8))?, c.esi) {
                    push(c, m, 38)?;
                    return m.call(c, 0x2d1d66, 0x1246a2);
                }
                byte(&mut c.ebx, 1);
            }
            c.ecx = m.u32(sp(c, 0x118))?;
            c.edx = m.u32(sp(c, 8))?;
            c.ecx = add(c, c.ecx, c.edx);
            let ok = test(c, c.ebx as i8 as u32);
            m.set_u32(sp(c, 0x118), c.ecx)?;
            if !ok {
                return m.call(c, 0x2d1d3e, 0x1246bf);
            }
            return close(c, m);
        }
        0x1246bf | 0x1246dc => {
            push(c, m, 0)?;
            return m.call(
                c,
                0x2d1d66,
                if pc == 0x1246bf { 0x1246c6 } else { 0x1246e3 },
            );
        }
        0x1246c6 => return close(c, m),
        _ => {
            if pc == 0x1246d3 && !test(c, c.eax) {
                return m.call(c, 0x2d1d3e, 0x1246dc);
            }
            byte(&mut c.eax, c.ebx as u8);
        }
    }
    c.ebx = pop(c, m)?;
    release(c, 0x118);
    m.ret(c, 4)
}
fn close(c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(sp(c, 0x114))?;
    push(c, m, c.eax)?;
    m.call(c, 0x2d1f3a, 0x1246d3)
}

pub(super) fn restore_allocator(_: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    c.eax = m.u32(0x510c2c)?;
    if test(c, c.eax) {
        m.set_u32(c.eax, 0x453498)?
    }
    m.ret(c, 4)
}
pub(super) fn make_valid(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    if pc == 0x124770 {
        push(c, m, c.esi)?;
        push(c, m, c.eax)?;
        c.ecx = 0x3fe000;
        c.esi = 0x1288;
        c.eax = 0;
        logic_flags(c, 0);
        return m.call(c, 0x124840, 0x124783);
    }
    c.esi = pop(c, m)?;
    m.ret(c, 0)
}

/// The three blocking requests poll a guest completion record. A pending
/// transfer yields to both guest callbacks on every pass through the loop.
pub(super) fn blocking(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Outcome {
    match pc {
        0x124790 => {
            reserve(c, TICKET);
            push(c, m, c.ebx)?;
            c.edx = sp(c, 4);
            push(c, m, c.edx)?;
            c.eax = sub(c, c.eax, c.ecx);
            push(c, m, c.eax)?;
            c.eax = m.u32(sp(c, 0x11c))?;
            for v in [0, c.ecx, c.eax] {
                push(c, m, v)?
            }
            byte(&mut c.ebx, 0);
            logic_flags(c, 0);
            return m.call(c, READ, 0x1247b1);
        }
        0x124800 => {
            reserve(c, TICKET);
            c.eax = c.esp;
            for v in [c.eax, c.ecx, c.edx, 0, 0] {
                push(c, m, v)?
            }
            return m.call(c, READ, 0x124815);
        }
        0x124840 => {
            reserve(c, TICKET);
            push(c, m, c.ebx)?;
            byte(&mut c.ebx, 0);
            c.edx = if test(c, c.eax) {
                at(c.eax, c.esi)
            } else {
                logic_flags(c, 0);
                0
            };
            push(c, m, c.edi)?;
            c.edi = sp(c, 8);
            push(c, m, c.edi)?;
            c.edi = m.u32(sp(c, 0x11c))?;
            c.ecx = sub(c, c.ecx, c.esi);
            for v in [c.ecx, c.edx, c.esi, c.eax] {
                push(c, m, v)?
            }
            return m.call(c, WRITE, 0x12486c);
        }
        0x1247ca => return m.call(c, PUMP, 0x1247cf),
        0x12482c => return m.call(c, PUMP, 0x124831),
        0x124886 => return m.call(c, PUMP, 0x12488b),
        _ => {}
    }
    let (offset, yield_pc) = if pc < 0x124800 {
        (4, 0x1247ca)
    } else if pc < 0x124840 {
        (0, 0x12482c)
    } else {
        (4, 0x124886)
    };
    let initial = matches!(pc, 0x1247b1 | 0x124815 | 0x12486c);
    let queued = !initial || test_al(c);
    if pc == 0x12486c {
        c.edi = pop(c, m)?;
    }
    if queued {
        let ticket = sp(c, offset);
        if !load_al(c, m, ticket)? && (!initial || !load_al(c, m, ticket)?) {
            return m.call(c, YIELD, yield_pc);
        }
        if offset != 0 {
            byte(&mut c.eax, m.u8(at(ticket, 2))?)
        }
    } else if offset != 0 {
        byte(&mut c.eax, c.ebx as u8)
    }
    if offset != 0 {
        c.ebx = pop(c, m)?;
    }
    release(c, TICKET);
    m.ret(c, offset)
}
