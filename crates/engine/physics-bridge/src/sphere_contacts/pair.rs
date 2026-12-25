//! The two shapes' distance and penetration queries. Each entry builds a
//! point collector on the stack, or forwards its arguments, and calls the
//! query that does the geometry.

use super::frame::{clear_eax, drop_stack, link, unlink};
use crate::shape_math::{M, R, Step};

/// The collector that keeps the closest point.
const CLOSEST: u32 = 0x41_2970;
/// The collector that notes a penetration.
const PENETRATION: u32 = 0x41_2980;

#[derive(Clone, Copy)]
pub(super) struct Query {
    pub entry: u32,
    pub handler: u32,
    pub target: u32,
}

/// After the call: unlink the frame found at `[esp + slot]`, drop `bytes` and
/// pop `pops`.
fn finish(m: &mut M, pc: u32, slot: u32, bytes: u32, pops: u32) -> Step {
    let at = unlink(m, pc, slot)?;
    drop_stack(m, bytes);
    m.ret(at + 3, pops)
}

/// The exception frame and the collector's twelve bytes.
fn open(m: &mut M, q: Query) -> R {
    link(m, q.entry, q.handler)?;
    m.c.esp = m.sub(m.c.esp, 0xc);
    Ok(())
}

/// A closest point collector with an empty distance.
fn closest_collector(m: &mut M, at: u32) -> R {
    m.c.eax = m.stack(at, 0x28)?;
    m.w32(at + 4, m.sp(4), f32::MAX.to_bits())?;
    m.w32(at + 0xc, m.sp(0), CLOSEST)?;
    m.w32(at + 0x13, m.sp(8), m.c.eax)
}

/// The static closest point query, `cdecl`.
pub(super) fn closest_static(m: &mut M, pc: u32, q: Query) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0x1c, 0x28, 0);
    }
    open(m, q)?;
    closest_collector(m, e + 0x18)?;
    m.c.edx = m.stack(e + 0x2f, 0x24)?;
    m.c.eax = m.stack(e + 0x33, 0x1c)?;
    m.c.ecx = m.sp(0);
    m.push(e + 0x3a, m.c.ecx)?;
    m.c.ecx = m.stack(e + 0x3b, 0x24)?;
    m.push(e + 0x3f, m.c.edx)?;
    m.push(e + 0x40, m.c.eax)?;
    m.push(e + 0x41, m.c.ecx)?;
    m.w32(e + 0x42, m.sp(0x24), 0)?;
    m.call(e + 0x4a, q.target, e + 0x4f)
}

/// The agent's closest point method, `ret 10h`.
pub(super) fn closest_method(m: &mut M, pc: u32, q: Query) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0xc, 0x18, 0x10);
    }
    open(m, q)?;
    closest_collector(m, e + 0x18)?;
    m.c.eax = m.stack(e + 0x2f, 0x24)?;
    m.c.edx = m.sp(0);
    m.push(e + 0x36, m.c.edx)?;
    m.c.edx = m.stack(e + 0x37, 0x20)?;
    m.push(e + 0x3b, m.c.eax)?;
    m.c.eax = m.stack(e + 0x3c, 0x28)?;
    m.push(e + 0x40, m.c.edx)?;
    m.push(e + 0x41, m.c.eax)?;
    m.w32(e + 0x42, m.sp(0x24), 0)?;
    m.call(e + 0x4a, q.target, e + 0x4f)
}

/// A penetration query through the static one, which returns with `pops`.
pub(super) fn penetrations(m: &mut M, pc: u32, q: Query, pops: u32) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0x1c, 0x28, pops);
    }
    open(m, q)?;
    m.c.ecx = m.stack(e + 0x18, 0x28)?;
    clear_eax(m);
    m.w8(e + 0x1e, m.sp(4), 0)?;
    m.w32(e + 0x22, m.sp(0), PENETRATION)?;
    m.w32(e + 0x29, m.sp(8), m.c.ecx)?;
    m.c.ecx = m.stack(e + 0x2d, 0x1c)?;
    m.c.edx = m.sp(0);
    m.push(e + 0x34, m.c.edx)?;
    m.c.edx = m.stack(e + 0x35, 0x24)?;
    m.w32(e + 0x39, m.sp(0x18), m.c.eax)?;
    m.c.eax = m.stack(e + 0x3d, 0x28)?;
    m.push(e + 0x41, m.c.eax)?;
    m.push(e + 0x42, m.c.ecx)?;
    m.push(e + 0x43, m.c.edx)?;
    m.call(e + 0x44, q.target, e + 0x49)
}

/// A penetration method that calls another method, which pops its arguments.
pub(super) fn penetrations_method(m: &mut M, pc: u32, q: Query) -> Step {
    let e = q.entry;
    if pc != e {
        return finish(m, pc, 0xc, 0x18, 0x10);
    }
    open(m, q)?;
    m.c.edx = m.stack(e + 0x18, 0x28)?;
    clear_eax(m);
    m.w8(e + 0x1e, m.sp(4), 0)?;
    m.w32(e + 0x22, m.sp(0), PENETRATION)?;
    m.w32(e + 0x29, m.sp(8), m.c.edx)?;
    m.c.edx = m.stack(e + 0x2d, 0x24)?;
    m.w32(e + 0x31, m.sp(0x14), m.c.eax)?;
    m.c.eax = m.sp(0);
    m.push(e + 0x38, m.c.eax)?;
    m.c.eax = m.stack(e + 0x39, 0x20)?;
    m.push(e + 0x3d, m.c.edx)?;
    m.c.edx = m.stack(e + 0x3e, 0x28)?;
    m.push(e + 0x42, m.c.eax)?;
    m.push(e + 0x43, m.c.edx)?;
    m.call(e + 0x44, q.target, e + 0x49)
}

/// Hand the four arguments to the static query, `ret 10h`.
pub(super) fn forward(m: &mut M, pc: u32, entry: u32, target: u32) -> Step {
    if pc != entry {
        drop_stack(m, 0x10);
        return m.ret(entry + 0x1c, 0x10);
    }
    m.c.eax = m.stack(entry, 0x10)?;
    m.c.ecx = m.stack(entry + 4, 0xc)?;
    m.c.edx = m.stack(entry + 8, 8)?;
    m.push(entry + 0xc, m.c.eax)?;
    m.c.eax = m.stack(entry + 0xd, 8)?;
    m.push(entry + 0x11, m.c.ecx)?;
    m.push(entry + 0x12, m.c.edx)?;
    m.push(entry + 0x13, m.c.eax)?;
    m.call(entry + 0x14, target, entry + 0x19)
}
