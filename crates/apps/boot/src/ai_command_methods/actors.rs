//! Iterating actors, collecting participants and switching script state.

use super::*;

fn begin(c: &mut CpuAbi, m: &mut Guest, locals: u32, resume: u32) -> Exit {
    reserve(c, locals + 0x30);
    push(c, m, c.esi)?;
    c.esi = at(c.esp, locals + 4);
    m.call(c, NEW, resume)
}

fn finish(c: &mut CpuAbi, m: &mut Guest, locals: u32) -> Exit {
    c.esi = pop(c, m)?;
    c.esp = add(c, c.esp, locals + 0x30);
    m.ret(c, locals)
}

pub(super) fn queue(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x276440 => begin(c, m, 0, 0x27644d),
        0x27644d => m.call(c, NEXT, 0x276452),
        0x276463 => {
            c.esi = at(c.esp, 4);
            m.call(c, NEXT, 0x27646c)
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                return finish(c, m, 0);
            }
            c.eax = m.u32(at(c.esp, 0xc))?;
            push(c, m, NONE)?;
            c.edx = c.edi;
            m.call(c, QUEUE, 0x276463)
        }
    }
}

pub(super) fn stack(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x276480 => begin(c, m, 0, 0x27648d),
        0x27648d => m.call(c, NEXT, 0x276492),
        0x2764a6 => {
            c.esi = at(c.esp, 8);
            m.call(c, NEXT, 0x2764af)
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                if pc == 0x2764af {
                    c.ebx = pop(c, m)?;
                }
                return finish(c, m, 0);
            }
            if pc == 0x276492 {
                push(c, m, c.ebx)?;
            }
            c.eax = m.u32(at(c.esp, 0x10))?;
            push(c, m, c.eax)?;
            c.ebx = NONE;
            logic_flags(c, NONE);
            c.ecx = c.edi;
            m.call(c, STACK, 0x2764a6)
        }
    }
}

pub(super) fn attach(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x2764c0 => begin(c, m, 0, 0x2764cd),
        0x2764cd => m.call(c, NEXT, 0x2764d2),
        0x2764e4 => {
            c.esi = at(c.esp, 4);
            m.call(c, NEXT, 0x2764ed)
        }
        _ => {
            logic_flags(c, c.eax);
            if c.eax == 0 {
                return finish(c, m, 0);
            }
            c.eax = m.u32(at(c.esp, 0xc))?;
            push(c, m, c.edi)?;
            push(c, m, c.eax)?;
            c.eax = NONE;
            logic_flags(c, NONE);
            m.call(c, ATTACH, 0x2764e4)
        }
    }
}

/// The joint forms take one actor from each reference. The participant
/// array immediately precedes the iterator. No joint if any lookup fails.
pub(super) fn joint(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    let size = if pc < 0x276560 { 8 } else { 12 };
    match pc {
        0x276500 | 0x276560 => return begin(c, m, size, pc + 13),
        0x27650d | 0x276527 | 0x27656d | 0x276587 | 0x2765a1 => return m.call(c, NEXT, pc + 5),
        0x27654c | 0x2765c6 => return finish(c, m, size),
        _ => {}
    }
    logic_flags(c, c.eax);
    if c.eax == 0 {
        return finish(c, m, size);
    }
    let actor = at(c.esp, 12 + size);
    match pc {
        0x276512 | 0x276572 => {
            c.eax = m.u32(actor)?;
            c.ecx = m.u32(at(c.esp, 0x3c + size))?;
            m.set_u32(at(c.esp, 4), c.eax)?;
            m.call(c, NEW, pc + 0x15)
        }
        0x27658c => {
            c.ecx = m.u32(actor)?;
            m.set_u32(at(c.esp, 8), c.ecx)?;
            c.ecx = m.u32(at(c.esp, 0x4c))?;
            m.call(c, NEW, 0x2765a1)
        }
        0x27652c => {
            c.eax = m.u32(at(c.esp, 0x40))?;
            c.ecx = m.u32(actor)?;
            push(c, m, 2)?;
            c.edx = at(c.esp, 8);
            push(c, m, c.edx)?;
            push(c, m, c.eax)?;
            c.eax = NONE;
            logic_flags(c, NONE);
            m.set_u32(at(c.esp, 0x14), c.ecx)?;
            m.call(c, JOINT, 0x27654c)
        }
        _ => {
            c.ecx = m.u32(at(c.esp, 0x44))?;
            c.edx = m.u32(actor)?;
            push(c, m, 3)?;
            c.eax = at(c.esp, 8);
            push(c, m, c.eax)?;
            push(c, m, c.ecx)?;
            c.eax = NONE;
            logic_flags(c, NONE);
            m.set_u32(at(c.esp, 0x18), c.edx)?;
            m.call(c, JOINT, 0x2765c6)
        }
    }
}

pub(super) fn transfer(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    match pc {
        0x276860 => {
            reserve(c, 0x30);
            push(c, m, c.edi)?;
            c.edi = m.u32(CURRENT)?;
            if !missing(c, c.edi) {
                c.ecx = m.u32(SCRIPTS)?;
                c.edx = records(m, c.ecx)?;
                c.ecx = m.u32(at(c.esp, 0x38))?;
                c.eax = script_offset(c, c.edi);
                push(c, m, c.esi)?;
                c.esi = at(c.esp, 8);
                m.set_u16(at(at(c.eax, c.edx), 4), 0x17)?;
                return m.call(c, NEW, 0x27689a);
            }
        }
        0x27689a => return m.call(c, NEXT, 0x27689f),
        0x27689f => {
            logic_flags(c, c.eax);
            c.esi = pop(c, m)?;
            if c.eax != 0 {
                c.eax = m.u32(ACTOR)?;
                c.ecx = m.u32(at(c.esp, 0xc))?;
                sub_flags(c, c.eax, c.ecx, 32);
                if c.eax != c.ecx {
                    push(c, m, c.ecx)?;
                    push(c, m, c.eax)?;
                    c.eax = m.u32(at(c.esp, 0x44))?;
                    push(c, m, c.eax)?;
                    c.eax = c.edi;
                    return m.call(c, TRANSFER, 0x2768bf);
                }
            }
        }
        _ => {}
    }
    c.edi = pop(c, m)?;
    c.esp = add(c, c.esp, 0x30);
    m.ret(c, 8)
}

/// Select a state by string id in the current thread's scenario definition.
pub(super) fn switch(pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if pc == 0x2768d0 {
        c.eax = m.u32(CURRENT)?;
        if missing(c, c.eax) {
            return m.ret(c, 0);
        }
        c.ecx = m.u32(SCRIPTS)?;
        c.edx = records(m, c.ecx)?;
        c.eax = script_offset(c, c.eax);
        c.eax = add(c, c.eax, c.edx);
        push(c, m, c.edi)?;
        c.edi = m.u32(at(c.eax, 0x40))?;
        missing(c, c.edi);
        m.set_u16(at(c.eax, 4), 0x16)?;
        if c.edi == NONE {
            c.edi = pop(c, m)?;
            return m.ret(c, 0);
        }
        c.edx = m.u32(THREADS)?;
        c.eax = imul(c, c.edi & 0xffff, 0x8c);
        push(c, m, c.esi)?;
        c.eax = add(c, c.eax, records(m, c.edx)?);
        let definition = m.u16(at(c.eax, 8))?;
        c.eax = c.eax & 0xffff0000 | u32::from(definition);
        sub_flags(c, c.eax, NONE, 16);
        if definition == 0xffff {
            return finish_switch(c, m);
        }
        logic_flags(c, definition as i16 as u32);
        c.ecx = m.u32(SCENARIO)?;
        if (definition as i16) < 0 {
            return finish_switch(c, m);
        }
        c.edx = m.u32(at(c.ecx, 0x170))?;
        c.eax = u32::from(definition);
        sub_flags(c, c.eax, c.edx, 32);
        if c.eax as i32 >= c.edx as i32 {
            return finish_switch(c, m);
        }
        missing(c, c.ebx);
        c.ecx = m.u32(at(c.ecx, 0x174))?;
        c.eax *= 3;
        c.ecx = at(c.ecx, c.eax * 8);
        if c.ebx == NONE {
            return finish_switch(c, m);
        }
        c.edx = m.u32(at(c.ecx, 0x10))?;
        c.esi = 0;
        logic_flags(c, c.edx);
        if c.edx as i32 <= 0 {
            return finish_switch(c, m);
        }
        c.ecx = m.u32(at(c.ecx, 0x14))?;
        c.eax = 0;
        logic_flags(c, 0);
    }
    if pc == 0x27697f {
        return finish_switch(c, m);
    }
    for _ in 0..256 {
        let index = c.eax;
        c.eax <<= 4;
        logic_flags(c, c.eax);
        c.eflags |= index >> 28 & 1;
        c.eflags_defined &= !0x800;
        let name = m.u32(at(c.ecx, c.eax))?;
        sub_flags(c, name, c.ebx, 32);
        if name == c.ebx {
            sub_flags(c, c.esi, NONE, 16);
            if c.esi as u16 == 0xffff {
                return finish_switch(c, m);
            }
            push(c, m, c.edi)?;
            return m.call(c, SWITCH, 0x27697f);
        }
        c.esi = c.esi.wrapping_add(1);
        c.eax = c.esi as i16 as u32;
        sub_flags(c, c.eax, c.edx, 32);
        if c.eax as i32 >= c.edx as i32 {
            return finish_switch(c, m);
        }
    }
    Ok(TransferAbi::resume(0x276960))
}
fn finish_switch(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.esi = pop(c, m)?;
    c.edi = pop(c, m)?;
    m.ret(c, 0)
}
