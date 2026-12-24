//! The broadphase's scratch arrays, taken from and given back to the memory
//! manager's stack. One shape each, by element size: the shift is the
//! element's size as a power of two.

use super::{MEMORY, Op, Step};

/// `this` in `ecx`, the element count on the stack: `{data, size, capacity,
/// block, count}`.
fn take(s: &mut Op, pc: u32, handler: u32, shift: u32, resume: u32) -> Step {
    if pc == resume {
        return taken(s);
    }
    s.link(handler)?;
    s.push_all(&[s.c.ecx, s.c.ebx, s.c.esi])?;
    s.c.esi = s.c.ecx;
    s.c.eax = s.zero();
    s.set_arg(8, s.c.esi)?;
    s.w32(s.c.esi, s.c.eax)?;
    s.w32(s.c.esi.wrapping_add(4), s.c.eax)?;
    s.w32(s.c.esi.wrapping_add(8), 0x8000_0000)?;
    s.c.ebx = s.arg(0x1c)?;
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x0c))?;
    s.set_arg(0x14, s.c.eax)?;
    s.c.eax = (s.c.ebx << shift).wrapping_add(0x0f);
    s.c.eax = s.and(s.c.eax, 0xffff_fff0);
    s.cmp(s.c.eax, s.c.edx);
    if !s.not_greater() {
        s.c.edx = s.r32(s.c.ecx)?;
        s.push(s.c.eax)?;
        return s.virtual_call(s.c.edx, 0x24, resume);
    }
    s.push_all(&[s.c.ebp, s.c.edi])?;
    s.c.edi = s.r32(s.c.ecx.wrapping_add(8))?;
    s.c.ebp = s.c.edi.wrapping_add(s.c.eax);
    s.c.edx = s.sub(s.c.edx, s.c.eax);
    s.c.eax = s.c.edi;
    s.c.edi = s.pop()?;
    s.w32(s.c.ecx.wrapping_add(8), s.c.ebp)?;
    s.w32(s.c.ecx.wrapping_add(0x0c), s.c.edx)?;
    s.c.ebp = s.pop()?;
    taken(s)
}

fn taken(s: &mut Op) -> Step {
    s.c.ecx = s.c.ebx;
    s.w32(s.c.esi, s.c.eax)?;
    s.c.ecx = s.or(s.c.ecx, 0x8000_0000);
    s.w32(s.c.esi.wrapping_add(0x0c), s.c.eax)?;
    s.w32(s.c.esi.wrapping_add(8), s.c.ecx)?;
    s.c.ecx = s.arg(0x0c)?;
    s.w32(s.c.esi.wrapping_add(0x10), s.c.ebx)?;
    s.c.eax = s.c.esi;
    s.c.esi = s.pop()?;
    s.c.ebx = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x10);
    s.ret(4)
}

/// The block back to the stack, then the array's own storage unless it is
/// borrowed.
fn give(s: &mut Op, pc: u32, handler: u32, shift: u32, resumes: [u32; 2]) -> Step {
    let [block, storage] = resumes;
    if pc == block {
        return block_given(s, shift, storage);
    }
    if pc == storage {
        return given(s);
    }
    s.link(handler)?;
    s.push_all(&[s.c.ecx, s.c.esi])?;
    s.c.esi = s.c.ecx;
    s.push(s.c.edi)?;
    s.set_arg(8, s.c.esi)?;
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x10))?;
    s.c.edx = s.r32(s.c.esi.wrapping_add(0x0c))?;
    s.c.ecx = s.r32(MEMORY)?;
    s.c.eax = (s.c.eax << shift).wrapping_add(0x0f);
    s.c.eax = s.and(s.c.eax, 0xffff_fff0);
    s.set_arg(0x14, 0)?;
    if !s.zf() {
        s.c.edi = s.r32(s.c.ecx.wrapping_add(0x14))?;
        s.cmp(s.c.edx, s.c.edi);
        let mut own_block = s.zf();
        if !own_block {
            s.logic(s.c.edi);
            own_block = s.zf();
        }
        if own_block {
            s.c.edi = s.r32(s.c.ecx)?;
            s.push_all(&[s.c.eax, s.c.edx])?;
            return s.virtual_call(s.c.edi, 0x28, block);
        }
    }
    s.c.edi = s.r32(s.c.ecx.wrapping_add(8))?;
    s.c.edx = s.r32(s.c.ecx.wrapping_add(0x0c))?;
    s.c.edi = s.sub(s.c.edi, s.c.eax);
    s.c.edx = s.add(s.c.edx, s.c.eax);
    s.w32(s.c.ecx.wrapping_add(8), s.c.edi)?;
    s.w32(s.c.ecx.wrapping_add(0x0c), s.c.edx)?;
    block_given(s, shift, storage)
}

fn block_given(s: &mut Op, shift: u32, storage: u32) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(8))?;
    s.logic(s.c.eax);
    s.set_arg(0x14, u32::MAX)?;
    if s.sf() {
        return given(s);
    }
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx)?;
    // Byte arrays push the class before masking, and do not shift.
    if shift == 0 {
        s.push(0x12)?;
        s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
    } else {
        s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
        s.push(0x12)?;
        s.c.eax = s.shl(s.c.eax, shift);
    }
    s.push(s.c.eax)?;
    s.c.eax = s.r32(s.c.esi)?;
    s.push(s.c.eax)?;
    s.virtual_call(s.c.edx, 0x14, storage)
}

fn given(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x0c)?;
    s.c.edi = s.pop()?;
    s.c.esi = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x10);
    s.ret(0)
}

pub(super) fn take_halves(s: &mut Op, pc: u32) -> Step {
    take(s, pc, 0x37_4028, 1, 0x2e_189e)
}

pub(super) fn take_nodes(s: &mut Op, pc: u32) -> Step {
    take(s, pc, 0x37_4048, 4, 0x2e_19d2)
}

pub(super) fn take_words(s: &mut Op, pc: u32) -> Step {
    take(s, pc, 0x37_4008, 2, 0x2e_1b01)
}

pub(super) fn take_bytes(s: &mut Op, pc: u32) -> Step {
    take(s, pc, 0x37_4068, 0, 0x2e_1c2d)
}

pub(super) fn give_halves(s: &mut Op, pc: u32) -> Step {
    give(s, pc, 0x37_4028, 1, [0x2e_192d, 0x2e_1966])
}

pub(super) fn give_nodes(s: &mut Op, pc: u32) -> Step {
    give(s, pc, 0x37_4048, 4, [0x2e_1a5f, 0x2e_1a99])
}

pub(super) fn give_words(s: &mut Op, pc: u32) -> Step {
    give(s, pc, 0x37_4008, 2, [0x2e_1b90, 0x2e_1bca])
}

pub(super) fn give_bytes(s: &mut Op, pc: u32) -> Step {
    give(s, pc, 0x37_4068, 0, [0x2e_1cbc, 0x2e_1cf3])
}

/// `2e17d0`: free a half-word array's storage unless it is borrowed.
pub(super) fn release_halves(s: &mut Op, pc: u32) -> Step {
    if pc == 0x2e_17f2 {
        s.c.esi = s.pop()?;
        return s.ret(0);
    }
    s.c.edx = s.c.ecx;
    s.c.eax = s.r32(s.c.edx.wrapping_add(8))?;
    s.logic(s.c.eax);
    if s.sf() {
        return s.ret(0);
    }
    s.c.ecx = s.r32(MEMORY)?;
    s.push(s.c.esi)?;
    s.c.esi = s.r32(s.c.ecx)?;
    s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
    s.push(0x12)?;
    s.c.eax = s.shl(s.c.eax, 1);
    s.push(s.c.eax)?;
    s.c.eax = s.r32(s.c.edx)?;
    s.push(s.c.eax)?;
    s.virtual_call(s.c.esi, 0x14, 0x2e_17f2)
}
