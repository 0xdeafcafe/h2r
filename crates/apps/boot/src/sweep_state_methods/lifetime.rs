//! The broadphase's creation and destruction, and the unwind funclets that
//! destroy its three axes.

use super::{MEMORY, Op, Step};

pub(super) const CONSTRUCT: u32 = 0x2e_1d10;
/// The compiler's vector destructor iterator: `(first, size, count, each)`.
pub(super) const DESTROY_EACH: u32 = 0x32_2d01;
const AXIS_DESTRUCTOR: u32 = 0x2d_7540;

/// `push 0x2d7540; push 3; push 12; push eax; call 0x322d01` over the axes.
fn destroy_axes(s: &mut Op) -> super::Fault {
    s.push_all(&[AXIS_DESTRUCTOR, 3, 0x0c])
}

/// `2e4f70`: allocate and construct a broadphase, its marker shift the bit
/// length of the requested count less one.
pub(super) fn create(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x2e_4fb9 => {
            s.w16(s.c.eax.wrapping_add(4), 0x80)?;
            s.set_arg(0x1c, s.c.eax)?;
            s.c.ecx = s.arg(0x18)?;
            s.c.edx = s.arg(0x14)?;
            s.push_all(&[s.c.esi, s.c.ecx, s.c.edx])?;
            s.c.ecx = s.c.eax;
            s.set_arg(0x18, 0)?;
            s.call(CONSTRUCT, 0x2e_4fdd)
        }
        0x2e_4fdd => {
            s.c.ecx = s.arg(4)?;
            s.w32(s.head(), s.c.ecx)?;
            s.c.esi = s.pop()?;
            s.c.esp = s.add(s.c.esp, 0x0c);
            s.ret(0)
        }
        _ => {
            s.c.eax = s.r32(s.head())?;
            s.push_all(&[u32::MAX, 0x37_419b, s.c.eax])?;
            s.c.eax = s.arg(0x18)?;
            s.logic(s.c.eax);
            s.w32(s.head(), s.c.esp)?;
            s.push(s.c.esi)?;
            if s.zf() {
                s.c.eax = 1;
            }
            s.c.esi = s.or(s.c.esi, u32::MAX);
            s.logic(s.c.eax);
            while !s.not_greater() {
                s.c.eax = s.sar(s.c.eax, 1);
                s.c.esi = s.inc(s.c.esi);
                s.logic(s.c.eax);
            }
            s.c.ecx = s.r32(MEMORY)?;
            s.c.eax = s.r32(s.c.ecx)?;
            s.push_all(&[0x1c, 0x80])?;
            s.virtual_call(s.c.eax, 0x10, 0x2e_4fb9)
        }
    }
}

/// `2e4ff0`: the destructor.
pub(super) fn destroy(s: &mut Op, pc: u32) -> Step {
    match pc {
        0x2e_5056 => next_marker(s),
        0x2e_5072 => {
            destroy_axes(s)?;
            s.c.eax = s.c.esi.wrapping_add(0x4c);
            s.push(s.c.eax)?;
            s.w8(s.sp(0x24), 1)?;
            s.call(DESTROY_EACH, 0x2e_5089)
        }
        0x2e_5089 => {
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x48))?;
            s.logic(s.c.eax);
            s.w8(s.sp(0x14), 0)?;
            if s.sf() {
                return destroyed(s);
            }
            s.c.ecx = s.r32(MEMORY)?;
            s.c.edx = s.r32(s.c.ecx)?;
            s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
            s.push(0x12)?;
            s.c.eax = s.shl(s.c.eax, 4);
            s.push(s.c.eax)?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x40))?;
            s.push(s.c.eax)?;
            s.virtual_call(s.c.edx, 0x14, 0x2e_50af)
        }
        0x2e_50af => destroyed(s),
        _ => {
            s.link(0x37_41d9)?;
            s.push_all(&[s.c.ecx, s.c.ebx, s.c.esi])?;
            s.c.esi = s.c.ecx;
            s.set_arg(8, s.c.esi)?;
            s.w32(s.c.esi, 0x41_2600)?;
            s.c.eax = s.r32(s.c.esi.wrapping_add(0x70))?;
            s.c.ebx = s.zero();
            s.logic(s.c.eax);
            let none = s.not_greater();
            s.set_arg(0x14, 2)?;
            if none {
                return markers_done(s);
            }
            s.push_all(&[s.c.ebp, s.c.edi])?;
            s.c.edi = s.zero();
            marker(s)
        }
    }
}

/// Free marker `ebx`'s half-word array unless it is borrowed.
fn marker(s: &mut Op) -> Step {
    s.c.ecx = s.r32(s.c.esi.wrapping_add(0x78))?;
    s.c.eax = s.r32(s.c.ecx.wrapping_add(s.c.edi).wrapping_add(0x0c))?;
    s.c.ecx = s.add(s.c.ecx, s.c.edi);
    s.logic(s.c.eax);
    if s.sf() {
        return next_marker(s);
    }
    s.c.edx = s.r32(s.c.ecx.wrapping_add(4))?;
    s.c.ecx = s.r32(MEMORY)?;
    s.c.ebp = s.r32(s.c.ecx)?;
    s.c.eax = s.and(s.c.eax, 0x7fff_ffff);
    s.push(0x12)?;
    s.c.eax = s.add(s.c.eax, s.c.eax);
    s.push_all(&[s.c.eax, s.c.edx])?;
    s.virtual_call(s.c.ebp, 0x14, 0x2e_5056)
}

fn next_marker(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x70))?;
    s.c.ebx = s.inc(s.c.ebx);
    s.c.edi = s.add(s.c.edi, 0x10);
    s.cmp(s.c.ebx, s.c.eax);
    if s.less() {
        return marker(s);
    }
    s.c.edi = s.pop()?;
    s.c.ebp = s.pop()?;
    markers_done(s)
}

fn markers_done(s: &mut Op) -> Step {
    s.c.eax = s.r32(s.c.esi.wrapping_add(0x78))?;
    s.c.ecx = s.r32(MEMORY)?;
    s.c.edx = s.r32(s.c.ecx)?;
    s.push(s.c.eax)?;
    s.virtual_call(s.c.edx, 4, 0x2e_5072)
}

fn destroyed(s: &mut Op) -> Step {
    s.c.ecx = s.arg(0x0c)?;
    s.w32(s.c.esi, 0x45_2c30)?;
    s.c.esi = s.pop()?;
    s.c.ebx = s.pop()?;
    s.w32(s.head(), s.c.ecx)?;
    s.c.esp = s.add(s.c.esp, 0x10);
    s.ret(0)
}

/// The object at `[ebp - slot]`'s axes, during an unwind.
fn unwind(s: &mut Op, pc: u32, slot: u32, resume: u32) -> Step {
    if pc == resume {
        return s.ret(0);
    }
    destroy_axes(s)?;
    s.c.eax = s.r32(s.c.ebp.wrapping_sub(slot))?;
    s.c.eax = s.add(s.c.eax, 0x4c);
    s.push(s.c.eax)?;
    s.call(DESTROY_EACH, resume)
}

pub(super) fn unwind_far(s: &mut Op, pc: u32) -> Step {
    unwind(s, pc, 0x34, 0x37_40a8)
}

pub(super) fn unwind_near(s: &mut Op, pc: u32) -> Step {
    unwind(s, pc, 0x10, 0x37_41d8)
}
