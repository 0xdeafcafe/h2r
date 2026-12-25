//! Queries against one child of a welded shape. Each builds a body on the
//! stack, `{ child shape, key, motion, parent }`, over the second argument
//! and runs the convex query with it.

use super::frame::{clear_eax, drop_stack, link, unlink};
use super::pair::Query;
use crate::shape_math::{M, R, Step};

const CLOSEST: u32 = 0x41_2970;
const PENETRATION: u32 = 0x41_2980;

/// A forwarding entry and the query it calls.
#[derive(Clone, Copy)]
pub(super) struct Wrapper {
    pub entry: u32,
    pub target: u32,
}

/// `add esp, bytes; ret pops`, from `at`.
fn leave_body(m: &mut M, at: u32, bytes: u32, pops: u32) -> Step {
    drop_stack(m, bytes);
    m.ret(at + 3, pops)
}

/// `sub esp, 10h`, then `eax = parent` from `[esp + slot]`.
fn open_body(m: &mut M, entry: u32, slot: u32) -> R {
    m.c.esp = m.sub(m.c.esp, 0x10);
    m.c.eax = m.stack(entry + 3, slot)?;
    Ok(())
}

/// Read the parent's motion and child shape through EDX, keeping ECX.
/// `from` is `+7`, after the parent is loaded.
fn body_through_edx(m: &mut M, from: u32) -> R {
    let parent = m.c.eax;
    m.c.edx = m.r32(from, parent.wrapping_add(8))?;
    m.w32(from + 3, m.sp(8), m.c.edx)?;
    m.c.edx = m.r32(from + 7, parent)?;
    m.w32(from + 9, m.sp(0xc), parent)?;
    m.c.edx = m.r32(from + 0xd, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(from + 0x10, parent.wrapping_add(4))?;
    m.w32(from + 0x13, m.sp(0), m.c.edx)
}

/// The same through ECX, ending with EDX loaded from `[esp + slot]`.
fn body_through_ecx(m: &mut M, entry: u32, slot: u32) -> R {
    let parent = m.c.eax;
    m.c.ecx = m.r32(entry + 7, parent.wrapping_add(8))?;
    m.c.edx = m.r32(entry + 0xa, parent)?;
    m.w32(entry + 0xc, m.sp(8), m.c.ecx)?;
    m.w32(entry + 0x10, m.sp(0xc), parent)?;
    m.c.ecx = m.r32(entry + 0x14, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(entry + 0x17, parent.wrapping_add(4))?;
    m.c.edx = m.stack(entry + 0x1a, slot)?;
    m.w32(entry + 0x1e, m.sp(0), m.c.ecx)
}

/// `(this, b, input, out)`, `ret 10h`.
pub(super) fn linear_method(m: &mut M, pc: u32, w: Wrapper) -> Step {
    let e = w.entry;
    if pc != e {
        return leave_body(m, e + 0x3a, 0x10, 0x10);
    }
    open_body(m, e, 0x18)?;
    body_through_edx(m, e + 7)?;
    m.c.edx = m.stack(e + 0x1d, 0x20)?;
    m.push(e + 0x21, m.c.edx)?;
    m.w32(e + 0x22, m.sp(8), m.c.eax)?;
    m.c.eax = m.stack(e + 0x26, 0x20)?;
    m.push(e + 0x2a, m.c.eax)?;
    m.c.eax = m.stack(e + 0x2b, 0x1c)?;
    m.c.edx = m.sp(8);
    m.push(e + 0x33, m.c.edx)?;
    m.push(e + 0x34, m.c.eax)?;
    m.call(e + 0x35, w.target, e + 0x3a)
}

/// Five arguments, popped here and by the query.
pub(super) fn collide_method(m: &mut M, pc: u32) -> Step {
    const E: u32 = 0x2f_9740;
    if pc != E {
        return leave_body(m, E + 0x3f, 0x10, 0x14);
    }
    open_body(m, E, 0x18)?;
    body_through_edx(m, E + 7)?;
    m.c.edx = m.stack(E + 0x1d, 0x24)?;
    m.push(E + 0x21, m.c.edx)?;
    m.c.edx = m.stack(E + 0x22, 0x20)?;
    m.w32(E + 0x26, m.sp(8), m.c.eax)?;
    m.c.eax = m.stack(E + 0x2a, 0x24)?;
    m.push(E + 0x2e, m.c.eax)?;
    m.push(E + 0x2f, m.c.edx)?;
    m.c.edx = m.stack(E + 0x30, 0x20)?;
    m.c.eax = m.sp(0xc);
    m.push(E + 0x38, m.c.eax)?;
    m.push(E + 0x39, m.c.edx)?;
    m.call(E + 0x3a, 0x2e_a530, E + 0x3f)
}

/// The static five argument query, `cdecl`.
pub(super) fn collide_static(m: &mut M, pc: u32) -> Step {
    const E: u32 = 0x2f_9790;
    if pc != E {
        return leave_body(m, E + 0x3f, 0x24, 0);
    }
    open_body(m, E, 0x18)?;
    let parent = m.c.eax;
    m.c.ecx = m.r32(E + 7, parent.wrapping_add(8))?;
    m.c.edx = m.r32(E + 0xa, parent)?;
    m.w32(E + 0xc, m.sp(8), m.c.ecx)?;
    m.w32(E + 0x10, m.sp(0xc), parent)?;
    m.c.ecx = m.r32(E + 0x14, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(E + 0x17, parent.wrapping_add(4))?;
    m.c.edx = m.stack(E + 0x1a, 0x20)?;
    m.w32(E + 0x1e, m.sp(0), m.c.ecx)?;
    m.c.ecx = m.stack(E + 0x21, 0x24)?;
    m.push(E + 0x25, m.c.ecx)?;
    m.push(E + 0x26, m.c.edx)?;
    m.c.edx = m.stack(E + 0x27, 0x1c)?;
    m.w32(E + 0x2b, m.sp(0xc), m.c.eax)?;
    m.c.eax = m.stack(E + 0x2f, 0x24)?;
    m.push(E + 0x33, m.c.eax)?;
    m.c.ecx = m.sp(0xc);
    m.push(E + 0x38, m.c.ecx)?;
    m.push(E + 0x39, m.c.edx)?;
    m.call(E + 0x3a, 0x2e_a640, E + 0x3f)
}

/// The static four argument query, `cdecl`.
pub(super) fn query_static(m: &mut M, pc: u32, w: Wrapper) -> Step {
    let e = w.entry;
    if pc != e {
        return leave_body(m, e + 0x3a, 0x20, 0);
    }
    open_body(m, e, 0x18)?;
    body_through_ecx(m, e, 0x1c)?;
    m.c.ecx = m.stack(e + 0x21, 0x20)?;
    m.push(e + 0x25, m.c.ecx)?;
    m.c.ecx = m.stack(e + 0x26, 0x18)?;
    m.w32(e + 0x2a, m.sp(8), m.c.eax)?;
    m.push(e + 0x2e, m.c.edx)?;
    m.c.eax = m.sp(8);
    m.push(e + 0x33, m.c.eax)?;
    m.push(e + 0x34, m.c.ecx)?;
    m.call(e + 0x35, w.target, e + 0x3a)
}

pub(super) enum WeldedBody {
    First,
    Second,
}

/// Build the child from the welded argument and pass the other body unchanged.
pub(super) fn penetrate_method(m: &mut M, pc: u32, w: Wrapper, welded: WeldedBody) -> Step {
    let e = w.entry;
    if pc != e {
        return leave_body(m, e + 0x35, 0x10, 0xc);
    }
    let (parent, other) = match welded {
        WeldedBody::First => (0x14, 0x18),
        WeldedBody::Second => (0x18, 0x14),
    };
    open_body(m, e, parent)?;
    body_through_edx(m, e + 7)?;
    m.c.edx = m.stack(e + 0x1d, 0x1c)?;
    m.push(e + 0x21, m.c.edx)?;
    m.c.edx = m.stack(e + 0x22, other + 4)?;
    m.w32(e + 0x26, m.sp(8), m.c.eax)?;
    m.c.eax = m.sp(4);
    m.push(e + 0x2e, m.c.eax)?;
    m.push(e + 0x2f, m.c.edx)?;
    m.call(e + 0x30, w.target, e + 0x35)
}

/// After a framed query: unlink from `[esp + slot]`, drop `bytes`, pop `pops`.
fn finish(m: &mut M, pc: u32, slot: u32, bytes: u32, pops: u32) -> Step {
    let at = unlink(m, pc, slot)?;
    leave_body(m, at, bytes, pops)
}

/// The exception frame, and room for the collector and the body.
fn open_framed(m: &mut M, q: Query) -> R {
    link(m, q.entry, q.handler)?;
    m.c.esp = m.sub(m.c.esp, 0x1c);
    Ok(())
}

fn closest_collector(m: &mut M, at: u32) -> R {
    m.c.eax = m.stack(at, 0x38)?;
    m.w32(at + 4, m.sp(4), f32::MAX.to_bits())?;
    m.w32(at + 0xc, m.sp(0), CLOSEST)?;
    m.w32(at + 0x13, m.sp(8), m.c.eax)
}

/// The welded closest point method, `ret 10h`.
pub(super) fn closest_method(m: &mut M, pc: u32, q: Query) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0x1c, 0x28, 0x10);
    }
    open_framed(m, q)?;
    closest_collector(m, e + 0x18)?;
    m.c.eax = m.stack(e + 0x2f, 0x2c)?;
    let parent = m.c.eax;
    m.c.edx = m.r32(e + 0x33, parent.wrapping_add(8))?;
    m.w32(e + 0x36, m.sp(0x14), m.c.edx)?;
    m.c.edx = m.r32(e + 0x3a, parent)?;
    m.w32(e + 0x3c, m.sp(0x18), parent)?;
    m.c.edx = m.r32(e + 0x40, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(e + 0x43, parent.wrapping_add(4))?;
    m.w32(e + 0x46, m.sp(0xc), m.c.edx)?;
    m.w32(e + 0x4a, m.sp(0x10), m.c.eax)?;
    m.c.eax = m.stack(e + 0x4e, 0x34)?;
    m.c.edx = m.sp(0);
    m.push(e + 0x55, m.c.edx)?;
    m.push(e + 0x56, m.c.eax)?;
    m.c.eax = m.stack(e + 0x57, 0x38)?;
    m.c.edx = m.sp(0x14);
    m.push(e + 0x5f, m.c.edx)?;
    m.push(e + 0x60, m.c.eax)?;
    m.w32(e + 0x61, m.sp(0x34), 0)?;
    m.call(e + 0x69, q.target, e + 0x6e)
}

/// The welded penetration method, `ret 10h`.
pub(super) fn penetrations_method(m: &mut M, pc: u32, q: Query) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0x1c, 0x28, 0x10);
    }
    open_framed(m, q)?;
    m.c.edx = m.stack(e + 0x18, 0x38)?;
    clear_eax(m);
    m.w8(e + 0x1e, m.sp(4), 0)?;
    m.w32(e + 0x22, m.sp(0), PENETRATION)?;
    m.w32(e + 0x29, m.sp(8), m.c.edx)?;
    m.w32(e + 0x2d, m.sp(0x24), m.c.eax)?;
    m.c.eax = m.stack(e + 0x31, 0x2c)?;
    let parent = m.c.eax;
    m.c.edx = m.r32(e + 0x35, parent.wrapping_add(8))?;
    m.w32(e + 0x38, m.sp(0x14), m.c.edx)?;
    m.c.edx = m.r32(e + 0x3c, parent)?;
    m.w32(e + 0x3e, m.sp(0x18), parent)?;
    m.c.edx = m.r32(e + 0x42, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(e + 0x45, parent.wrapping_add(4))?;
    m.w32(e + 0x48, m.sp(0xc), m.c.edx)?;
    m.w32(e + 0x4c, m.sp(0x10), m.c.eax)?;
    m.c.eax = m.stack(e + 0x50, 0x34)?;
    m.c.edx = m.sp(0);
    m.push(e + 0x57, m.c.edx)?;
    m.push(e + 0x58, m.c.eax)?;
    m.c.eax = m.stack(e + 0x59, 0x38)?;
    m.c.edx = m.sp(0x14);
    m.push(e + 0x61, m.c.edx)?;
    m.push(e + 0x62, m.c.eax)?;
    m.call(e + 0x63, q.target, e + 0x68)
}

/// The welded static closest point query, `cdecl`.
pub(super) fn closest_static(m: &mut M, pc: u32, q: Query) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0x2c, 0x38, 0);
    }
    open_framed(m, q)?;
    closest_collector(m, e + 0x18)?;
    m.c.eax = m.stack(e + 0x2f, 0x2c)?;
    let parent = m.c.eax;
    m.c.ecx = m.r32(e + 0x33, parent.wrapping_add(8))?;
    m.c.edx = m.r32(e + 0x36, parent)?;
    m.w32(e + 0x38, m.sp(0x14), m.c.ecx)?;
    m.w32(e + 0x3c, m.sp(0x18), parent)?;
    m.c.ecx = m.r32(e + 0x40, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(e + 0x43, parent.wrapping_add(4))?;
    m.c.edx = m.stack(e + 0x46, 0x34)?;
    m.w32(e + 0x4a, m.sp(0xc), m.c.ecx)?;
    m.c.ecx = m.sp(0);
    m.push(e + 0x51, m.c.ecx)?;
    m.c.ecx = m.stack(e + 0x52, 0x34)?;
    m.w32(e + 0x56, m.sp(0x14), m.c.eax)?;
    m.push(e + 0x5a, m.c.edx)?;
    m.c.eax = m.sp(0x14);
    m.push(e + 0x5f, m.c.eax)?;
    m.push(e + 0x60, m.c.ecx)?;
    m.w32(e + 0x61, m.sp(0x34), 0)?;
    m.call(e + 0x69, q.target, e + 0x6e)
}

/// The welded static penetration query, `cdecl`.
pub(super) fn penetrations_static(m: &mut M, pc: u32, q: Query) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0x2c, 0x38, 0);
    }
    open_framed(m, q)?;
    m.c.ecx = m.stack(e + 0x18, 0x38)?;
    clear_eax(m);
    m.w8(e + 0x1e, m.sp(4), 0)?;
    m.w32(e + 0x22, m.sp(0), PENETRATION)?;
    m.w32(e + 0x29, m.sp(8), m.c.ecx)?;
    m.w32(e + 0x2d, m.sp(0x24), m.c.eax)?;
    m.c.eax = m.stack(e + 0x31, 0x2c)?;
    let parent = m.c.eax;
    m.c.edx = m.r32(e + 0x35, parent.wrapping_add(8))?;
    m.c.ecx = m.r32(e + 0x38, parent)?;
    m.w32(e + 0x3a, m.sp(0x18), parent)?;
    m.w32(e + 0x3e, m.sp(0x14), m.c.edx)?;
    m.c.edx = m.r32(e + 0x42, parent.wrapping_add(4))?;
    m.c.ecx = m.r32(e + 0x45, m.c.ecx.wrapping_add(0xc))?;
    m.c.eax = m.sp(0);
    m.push(e + 0x4b, m.c.eax)?;
    m.c.eax = m.stack(e + 0x4c, 0x34)?;
    m.w32(e + 0x50, m.sp(0x10), m.c.ecx)?;
    m.c.ecx = m.stack(e + 0x54, 0x38)?;
    m.w32(e + 0x58, m.sp(0x14), m.c.edx)?;
    m.push(e + 0x5c, m.c.ecx)?;
    m.c.edx = m.sp(0x14);
    m.push(e + 0x61, m.c.edx)?;
    m.push(e + 0x62, m.c.eax)?;
    m.call(e + 0x63, q.target, e + 0x68)
}
