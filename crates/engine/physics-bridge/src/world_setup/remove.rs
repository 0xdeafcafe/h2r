//! `0x30e140`: asks the broad phase for an entity's overlaps and takes its
//! pairs out, collecting them first when the entity wants them processed.
//!
//! The call at `0x30e25f` cannot run. The `and` at `0x30e248` clears the sign
//! bit, so the `jge` at `0x30e24d` always skips to `0x30e267`. The call and
//! its continuation are kept so the body matches the retail one.

use crate::shape_math::{M, Step};

/// The collector the pairs are gathered into.
const COLLECTOR_VTABLE: u32 = 0x41_38f0;
const HANDLER: u32 = 0x37_5400;

pub(super) fn from_broad_phase(m: &mut M, pc: u32) -> Step {
    match pc {
        0x30_e140 => enter(m),
        0x30_e16e => query(m),
        0x30_e19a => dispatch(m),
        0x30_e20a => {
            m.c.esi = m.r32(pc, m.c.esi.wrapping_add(0x138))?;
            m.c.eax = m.c.esi.wrapping_add(0x100);
            m.w32(0x30_e216, m.c.esi.wrapping_add(0x24), m.c.eax)?;
            m.c.eax = m.stack(0x30_e219, 0x30)?;
            m.c.edi = 0;
            m.test(0);
            m.cmp(m.c.eax, m.c.ebx);
            if m.less_or_equal() {
                return collected(m);
            }
            next_pair(m)
        }
        0x30_e245 => {
            m.c.eax = m.r32(pc, m.c.esi.wrapping_add(8))?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            if m.sign_flag() {
                return release(m);
            }
            emptied(m)
        }
        0x30_e264 => {
            m.c.esp = m.add(m.c.esp, 0xc);
            emptied(m)
        }
        0x30_e280 => finish(m),
        0x30_e292 => finish(m),
        _ => leave(m),
    }
}

fn enter(m: &mut M) -> Step {
    m.push(0x30_e140, u32::MAX)?;
    m.push(0x30_e142, HANDLER)?;
    m.c.eax = m.r32(0x30_e147, m.c.fs_base)?;
    m.push(0x30_e14d, m.c.eax)?;
    m.w32(0x30_e14e, m.c.fs_base, m.c.esp)?;
    m.c.esp = m.sub(m.c.esp, 0x38);
    m.push(0x30_e158, m.c.ebx)?;
    m.push(0x30_e159, m.c.ebp)?;
    m.push(0x30_e15a, m.c.esi)?;
    m.c.esi = m.c.ecx;
    m.c.eax = m.r32(0x30_e15d, m.c.esi.wrapping_add(0x234))?;
    m.push(0x30_e163, m.c.edi)?;
    m.push(0x30_e164, m.c.eax)?;
    m.c.ecx = m.sp(0x14);
    m.call(0x30_e169, 0x30_d870, 0x30_e16e)
}

/// Ask the broad phase for the overlaps of the entity's collidable, if any.
fn query(m: &mut M) -> Step {
    m.c.ebp = m.stack(0x30_e16e, 0x58)?;
    m.c.eax = m.r32(0x30_e172, m.c.ebp.wrapping_add(0xc))?;
    m.c.edi = m.c.ebp.wrapping_add(0xc);
    m.c.ebx = 0;
    m.test(0);
    m.cmp(m.c.eax, m.c.ebx);
    m.w32(0x30_e17c, m.sp(0x50), m.c.ebx)?;
    if m.zero_flag() {
        return finish(m);
    }
    m.c.ecx = m.r32(0x30_e186, m.c.esi.wrapping_add(0xc4))?;
    m.c.edx = m.r32(0x30_e18c, m.c.ecx)?;
    m.c.eax = m.sp(0x10);
    m.push(0x30_e192, m.c.eax)?;
    m.c.eax = m.c.edi.wrapping_add(0x10);
    m.push(0x30_e196, m.c.eax)?;
    let target = m.r32(0x30_e197, m.c.edx.wrapping_add(0xc))?;
    m.call(0x30_e197, target, 0x30_e19a)
}

/// Remove the overlaps, through a collector when the entity has the flag.
fn dispatch(m: &mut M) -> Step {
    m.c.eax = m.stack(0x30_e19a, 0x14)?;
    m.cmp(m.c.eax, m.c.ebx);
    if m.less_or_equal() {
        return finish(m);
    }
    let flag = m.r8(0x30_e1a6, m.c.ebp.wrapping_add(0x40))?;
    m.cmp8(flag, m.c.ebx as u8);
    if m.zero_flag() {
        m.c.edx = m.stack(0x30_e282, 0x10)?;
        m.c.ecx = m.r32(0x30_e286, m.c.ebp.wrapping_add(0x44))?;
        m.push(0x30_e289, m.c.eax)?;
        m.push(0x30_e28a, m.c.edx)?;
        m.push(0x30_e28b, m.c.ebx)?;
        m.push(0x30_e28c, m.c.ebx)?;
        return m.call(0x30_e28d, 0x31_73f0, 0x30_e292);
    }
    m.c.ecx = m.sp(0x38);
    m.w32(0x30_e1b3, m.sp(0x24), COLLECTOR_VTABLE)?;
    m.w32(0x30_e1bb, m.sp(0x2c), m.c.ecx)?;
    m.w32(0x30_e1bf, m.sp(0x30), m.c.ebx)?;
    m.w32(0x30_e1c3, m.sp(0x34), 0x8000_0004)?;
    m.w32(0x30_e1cb, m.sp(0x28), m.c.edi)?;
    m.c.eax = m.r32(0x30_e1cf, m.c.esi.wrapping_add(0x138))?;
    m.c.edx = m.sp(0x24);
    m.w32(0x30_e1d9, m.c.eax.wrapping_add(0x24), m.c.edx)?;
    m.c.eax = m.r32(0x30_e1dc, m.c.esi.wrapping_add(0xd0))?;
    m.cmp(m.c.eax, m.c.ebx);
    let none = m.zero_flag();
    m.w8(0x30_e1e4, m.sp(0x50), 1)?;
    if none {
        m.c.eax = 0;
        m.test(0);
    } else {
        m.c.eax = m.add(m.c.eax, 8);
    }
    m.c.ecx = m.stack(0x30_e1f2, 0x10)?;
    m.push(0x30_e1f6, m.c.eax)?;
    m.c.eax = m.stack(0x30_e1f7, 0x18)?;
    m.push(0x30_e1fb, m.c.eax)?;
    m.push(0x30_e1fc, m.c.ecx)?;
    m.c.ecx = m.r32(0x30_e1fd, m.c.esi.wrapping_add(0x138))?;
    m.push(0x30_e203, m.c.ebx)?;
    m.push(0x30_e204, m.c.ebx)?;
    m.call(0x30_e205, 0x37_28c0, 0x30_e20a)
}

/// Remove the collected pair at index EDI.
fn next_pair(m: &mut M) -> Step {
    m.c.edx = m.stack(0x30_e223, 0x2c)?;
    m.c.ecx = m.r32(0x30_e227, m.c.edx.wrapping_add(m.c.edi.wrapping_mul(4)))?;
    m.c.eax = m.r32(0x30_e22a, m.c.ecx.wrapping_add(0x90))?;
    m.push(0x30_e230, m.c.eax)?;
    m.c.eax = m.r32(0x30_e231, m.c.ecx.wrapping_add(0x8c))?;
    m.c.esi = m.c.ecx.wrapping_add(0x8c);
    m.push(0x30_e23d, m.c.eax)?;
    m.push(0x30_e23e, m.c.ebx)?;
    m.push(0x30_e23f, m.c.ebx)?;
    m.call(0x30_e240, 0x31_73f0, 0x30_e245)
}

/// Unreachable: see the module comment.
fn release(m: &mut M) -> Step {
    m.c.eax = m.add(m.c.eax, m.c.eax);
    m.c.ecx = 0;
    m.test(0);
    m.cmp(m.c.eax, m.c.ebx);
    let low = u32::from(m.less_or_equal());
    m.c.ecx = low;
    m.push(0x30_e258, 8)?;
    m.c.ecx = m.dec(m.c.ecx);
    m.c.eax = m.and(m.c.eax, m.c.ecx);
    m.push(0x30_e25d, m.c.eax)?;
    m.push(0x30_e25e, m.c.esi)?;
    m.call(0x30_e25f, 0x2d_9160, 0x30_e264)
}

/// Empty the pair's array and move on.
fn emptied(m: &mut M) -> Step {
    m.w32(0x30_e267, m.c.esi.wrapping_add(4), m.c.ebx)?;
    m.c.eax = m.stack(0x30_e26a, 0x30)?;
    m.c.edi = m.inc(m.c.edi);
    m.cmp(m.c.edi, m.c.eax);
    if m.less() {
        return next_pair(m);
    }
    collected(m)
}

fn collected(m: &mut M) -> Step {
    m.c.ecx = m.sp(0x24);
    m.w8(0x30_e277, m.sp(0x50), m.c.ebx as u8)?;
    m.call(0x30_e27b, 0x30_dc80, 0x30_e280)
}

fn finish(m: &mut M) -> Step {
    m.c.ecx = m.sp(0x10);
    m.w32(0x30_e296, m.sp(0x50), u32::MAX)?;
    m.call(0x30_e29e, 0x30_d900, 0x30_e2a3)
}

fn leave(m: &mut M) -> Step {
    m.c.ecx = m.stack(0x30_e2a3, 0x48)?;
    m.c.edi = m.pop(0x30_e2a7)?;
    m.c.esi = m.pop(0x30_e2a8)?;
    m.c.ebp = m.pop(0x30_e2a9)?;
    m.c.ebx = m.pop(0x30_e2aa)?;
    m.w32(0x30_e2ab, m.c.fs_base, m.c.ecx)?;
    m.c.esp = m.add(m.c.esp, 0x44);
    m.ret(0x30_e2b5, 4)
}
