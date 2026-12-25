//! `hkMonitorStream`: one buffer for timer records, with its start, head, end
//! and padded end in globals.

use super::*;

const VTABLE: u32 = 0x41_1e00;
const DESTROY_HANDLER: u32 = 0x37_3d08;
const START: u32 = 0x48_0150;
const HEAD: u32 = 0x48_0154;
const LIMIT: u32 = 0x48_0158;
const END: u32 = 0x48_015c;
/// The head of the list of registered types.
const REGISTRY: u32 = 0x48_0174;

pub(super) fn rewind(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.r32(pc, START)?;
    m.w32(0x2d_8895, HEAD, m.c.eax)?;
    m.ret(0x2d_889a, 0)
}

pub(super) fn destroy(m: &mut M, pc: u32) -> Step {
    if pc != 0x2d_88a0 {
        m.c.ecx = m.stack(pc, 0xc)?;
        m.w32(0x2d_88e0, START, m.c.edi)?;
        m.w32(0x2d_88e6, END, m.c.edi)?;
        m.w32(0x2d_88ec, HEAD, m.c.edi)?;
        m.w32(0x2d_88f2, LIMIT, m.c.edi)?;
        m.w32(0x2d_88f8, m.c.esi, DESTROYED_VTABLE)?;
        m.c.edi = m.pop(0x2d_88fe)?;
        m.c.esi = m.pop(0x2d_88ff)?;
        m.w32(0x2d_8900, m.c.fs_base, m.c.ecx)?;
        m.c.esp = m.add(m.c.esp, 0x10);
        return m.ret(0x2d_890a, 0);
    }
    m.link_unwind(pc, DESTROY_HANDLER)?;
    m.push(0x2d_88b5, m.c.ecx)?;
    m.push(0x2d_88b6, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.push(0x2d_88b9, m.c.edi)?;
    m.w32(0x2d_88ba, m.sp(8), m.c.esi)?;
    m.w32(0x2d_88be, m.c.esi, VTABLE)?;
    m.c.ecx = m.r32(0x2d_88c4, MEMORY)?;
    m.c.edx = m.r32(0x2d_88ca, START)?;
    m.c.eax = m.r32(0x2d_88d0, m.c.ecx)?;
    m.c.edi = 0;
    m.test(0);
    m.push(0x2d_88d4, m.c.edx)?;
    m.w32(0x2d_88d5, m.sp(0x18), 0)?;
    m.call_slot(0x2d_88d9, m.c.eax, 4, 0x2d_88dc)
}

/// `reserve(bytes)`, cdecl: reallocate the buffer when its size differs.
pub(super) fn reserve(m: &mut M, pc: u32) -> Step {
    match pc {
        0x2d_8910 => {
            m.c.ecx = m.r32(pc, END)?;
            m.c.eax = m.r32(0x2d_8916, START)?;
            m.push(0x2d_891b, m.c.esi)?;
            m.c.esi = m.stack(0x2d_891c, 8)?;
            m.c.ecx = m.sub(m.c.ecx, m.c.eax);
            m.cmp(m.c.esi, m.c.ecx);
            if m.zero_flag() {
                return reserved(m);
            }
            m.c.ecx = m.r32(0x2d_8926, MEMORY)?;
            m.c.edx = m.r32(0x2d_892c, m.c.ecx)?;
            m.push(0x2d_892e, m.c.eax)?;
            m.call_slot(0x2d_892f, m.c.edx, 4, 0x2d_8932)
        }
        0x2d_8932 => {
            m.c.ecx = m.r32(pc, MEMORY)?;
            m.c.eax = m.r32(0x2d_8938, m.c.ecx)?;
            m.push(0x2d_893a, 0x16)?;
            m.push(0x2d_893c, m.c.esi)?;
            m.call_slot(0x2d_893d, m.c.eax, 0, 0x2d_893f)
        }
        _ => {
            m.w32(pc, START, m.c.eax)?;
            m.w32(0x2d_8944, HEAD, m.c.eax)?;
            m.c.eax = m.add(m.c.eax, m.c.esi);
            m.w32(0x2d_894b, END, m.c.eax)?;
            m.c.eax = m.add(m.c.eax, 0xffff_fff0);
            m.w32(0x2d_8953, LIMIT, m.c.eax)?;
            reserved(m)
        }
    }
}

fn reserved(m: &mut M) -> Step {
    m.c.esi = m.pop(0x2d_8958)?;
    m.ret(0x2d_8959, 0)
}

/// Allocate the stream object and clear the globals.
pub(super) fn create(m: &mut M, pc: u32) -> Step {
    if pc == 0x2d_8990 {
        m.c.ecx = m.r32(pc, MEMORY)?;
        m.c.eax = m.r32(0x2d_8996, m.c.ecx)?;
        m.push(0x2d_8998, 0x16)?;
        m.push(0x2d_899a, 8)?;
        return m.call_slot(0x2d_899c, m.c.eax, 0x10, 0x2d_899f);
    }
    m.c.ecx = 0;
    m.test(0);
    m.w16(0x2d_89a1, m.c.eax.wrapping_add(4), 8)?;
    m.w16(0x2d_89a7, m.c.eax.wrapping_add(6), 1)?;
    m.w32(0x2d_89ad, m.c.eax, VTABLE)?;
    m.w32(0x2d_89b3, START, 0)?;
    m.w32(0x2d_89b9, END, 0)?;
    m.w32(0x2d_89bf, HEAD, 0)?;
    m.w32(0x2d_89c5, LIMIT, 0)?;
    m.ret(0x2d_89cb, 0)
}

/// Link the type's record at the head of the registry.
pub(super) fn register(m: &mut M, pc: u32) -> Step {
    m.c.eax = m.r32(pc, REGISTRY)?;
    m.w32(0x37_8b15, 0x46_1e08, m.c.eax)?;
    m.w32(0x37_8b1a, REGISTRY, 0x46_1e04)?;
    m.ret(0x37_8b24, 0)
}
