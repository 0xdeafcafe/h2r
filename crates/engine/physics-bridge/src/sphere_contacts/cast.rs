//! Linear casts, `(a, b, input, out, start)`. The input is copied to the
//! stack with the reversed displacement beside it, each collector starting at
//! an unhit fraction, and a second collector is set up when `start` is given.

use super::frame::{drop_stack, link, unlink};
use crate::shape_math::{M, R, Step};

const SIGNS: u32 = 0x41_24a0;
const COLLECTOR: u32 = 0x41_2978;
const UNHIT: u32 = 0x7f7f_ffff;

#[derive(Clone, Copy)]
pub(super) struct Cast {
    pub entry: u32,
    pub handler: u32,
}

/// The aligned frame, the exception frame and `locals` bytes, then the input
/// in EAX and its displacement in XMM0.
fn open(m: &mut M, cast: Cast, locals: u32) -> R {
    let e = cast.entry;
    m.frame(e)?;
    link(m, e + 6, cast.handler)?;
    m.c.esp = m.sub(m.c.esp, locals);
    m.c.eax = m.arg(e + 0x21, 0x10)?;
    m.load_ps(e + 0x24, 0, m.c.eax.wrapping_add(0x10))?;
    m.load_ps(e + 0x28, 1, SIGNS)
}

/// Shapes that are used directly, `cdecl`.
pub(super) fn convex(m: &mut M, pc: u32, cast: Cast) -> Step {
    let e = cast.entry;
    if pc != e {
        m.c.ecx = m.stack(pc, 0xa8)?;
        drop_stack(m, 0x14);
        m.w32(e + 0xef, m.c.fs_base, m.c.ecx)?;
        return m.leave(e + 0xf6, 0);
    }
    open(m, cast, 0x94)?;
    m.c.ecx = m.c.eax;
    let input = m.c.ecx;
    m.c.edx = m.r32(e + 0x31, input)?;
    m.w32(e + 0x33, m.sp(0), m.c.edx)?;
    m.c.edx = m.r32(e + 0x36, input.wrapping_add(4))?;
    m.w32(e + 0x39, m.sp(4), m.c.edx)?;
    m.c.edx = m.r32(e + 0x3d, input.wrapping_add(8))?;
    m.c.ecx = m.r32(e + 0x40, input.wrapping_add(0xc))?;
    m.w32(e + 0x43, m.sp(8), m.c.edx)?;
    m.c.edx = m.r32(e + 0x47, m.c.eax.wrapping_add(0x20))?;
    m.w32(e + 0x4a, m.sp(0xc), m.c.ecx)?;
    m.c.ecx = m.r32(e + 0x4e, m.c.eax.wrapping_add(0x24))?;
    m.w32(e + 0x51, m.sp(0x20), m.c.edx)?;
    m.c.edx = m.arg(e + 0x55, 0x14)?;
    m.w32(e + 0x58, m.sp(0x24), m.c.ecx)?;
    m.movaps(2, 0);
    m.c.ecx = COLLECTOR;
    m.set_x(2, m.x(2) ^ m.x(1));
    m.store_ps(e + 0x67, 2, m.sp(0x10))?;
    m.w32(e + 0x6c, m.sp(0x34), UNHIT)?;
    m.w32(e + 0x74, m.sp(0x30), m.c.ecx)?;
    m.store_ps(e + 0x78, 0, m.sp(0x40))?;
    m.w32(e + 0x7d, m.sp(0x50), m.c.edx)?;
    m.c.eax = m.arg(e + 0x81, 0x18)?;
    m.test(m.c.eax);
    m.w32(e + 0x86, m.sp(0x9c), 0)?;
    if m.zero_flag() {
        m.c.ecx = m.arg(e + 0xcc, 8)?;
        m.push(e + 0xcf, 0)?;
        m.c.edx = m.sp(0x34);
        m.push(e + 0xd5, m.c.edx)?;
        m.c.edx = m.arg(e + 0xd6, 0xc)?;
        m.c.eax = m.sp(8);
        m.push(e + 0xdd, m.c.eax)?;
        m.push(e + 0xde, m.c.ecx)?;
        m.push(e + 0xdf, m.c.edx)?;
    } else {
        m.w32(e + 0x93, m.sp(0x64), UNHIT)?;
        m.w32(e + 0x9b, m.sp(0x60), m.c.ecx)?;
        m.store_ps(e + 0x9f, 0, m.sp(0x70))?;
        m.w32(e + 0xa4, m.sp(0x80), m.c.eax)?;
        m.c.eax = m.sp(0x60);
        m.push(e + 0xaf, m.c.eax)?;
        m.c.eax = m.arg(e + 0xb0, 8)?;
        m.c.ecx = m.sp(0x34);
        m.push(e + 0xb7, m.c.ecx)?;
        m.c.ecx = m.arg(e + 0xb8, 0xc)?;
        m.c.edx = m.sp(8);
        m.push(e + 0xbf, m.c.edx)?;
        m.push(e + 0xc0, m.c.eax)?;
        m.w8(e + 0xc1, m.sp(0xac), 1)?;
        m.push(e + 0xc9, m.c.ecx)?;
    }
    m.call(e + 0xe0, 0x2f_e830, e + 0xe5)
}

/// The welded method, `ret 14h`; its query pops its own arguments.
pub(super) fn welded_method(m: &mut M, pc: u32, cast: Cast) -> Step {
    let e = cast.entry;
    if pc != e {
        unlink(m, pc, 0xb4)?;
        m.c.esi = m.pop(e + 0x13f)?;
        return m.leave(e + 0x140, 0x14);
    }
    open(m, cast, 0xb0)?;
    m.push(e + 0x2f, m.c.esi)?;
    m.c.edx = m.c.eax;
    let input = m.c.edx;
    m.c.esi = m.r32(e + 0x32, input)?;
    m.w32(e + 0x34, m.sp(0x20), m.c.esi)?;
    m.c.esi = m.r32(e + 0x38, input.wrapping_add(4))?;
    m.w32(e + 0x3b, m.sp(0x24), m.c.esi)?;
    m.c.esi = m.r32(e + 0x3f, input.wrapping_add(8))?;
    m.c.edx = m.r32(e + 0x42, input.wrapping_add(0xc))?;
    m.w32(e + 0x45, m.sp(0x2c), m.c.edx)?;
    m.c.edx = m.r32(e + 0x49, m.c.eax.wrapping_add(0x20))?;
    m.w32(e + 0x4c, m.sp(0x40), m.c.edx)?;
    m.c.edx = m.r32(e + 0x50, m.c.eax.wrapping_add(0x24))?;
    m.c.eax = m.arg(e + 0x53, 0x14)?;
    m.w32(e + 0x56, m.sp(0x44), m.c.edx)?;
    m.movaps(2, 0);
    m.c.edx = COLLECTOR;
    m.set_x(2, m.x(2) ^ m.x(1));
    m.w32(e + 0x65, m.sp(0x28), m.c.esi)?;
    m.store_ps(e + 0x69, 2, m.sp(0x30))?;
    m.w32(e + 0x6e, m.sp(0x54), UNHIT)?;
    m.w32(e + 0x76, m.sp(0x50), m.c.edx)?;
    m.store_ps(e + 0x7a, 0, m.sp(0x60))?;
    m.w32(e + 0x7f, m.sp(0x70), m.c.eax)?;
    m.c.eax = m.arg(e + 0x83, 0x18)?;
    m.test(m.c.eax);
    m.w32(e + 0x88, m.sp(0xbc), 0)?;
    if m.zero_flag() {
        welded_method_alone(m, e)?;
    } else {
        welded_method_from_start(m, e)?;
    }
    m.call(e + 0x12c, 0x2e_a530, e + 0x131)
}

fn welded_method_from_start(m: &mut M, e: u32) -> R {
    m.w32(e + 0x95, m.sp(0x84), UNHIT)?;
    m.w32(e + 0xa0, m.sp(0x80), m.c.edx)?;
    m.store_ps(e + 0xa7, 0, m.sp(0x90))?;
    m.w32(e + 0xaf, m.sp(0xa0), m.c.eax)?;
    m.c.eax = m.arg(e + 0xb6, 8)?;
    let parent = m.c.eax;
    m.c.edx = m.r32(e + 0xb9, parent.wrapping_add(8))?;
    m.w32(e + 0xbc, m.sp(0x18), m.c.edx)?;
    m.c.edx = m.r32(e + 0xc0, parent)?;
    m.w32(e + 0xc2, m.sp(0x1c), parent)?;
    m.c.edx = m.r32(e + 0xc6, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(e + 0xc9, parent.wrapping_add(4))?;
    m.w32(e + 0xcc, m.sp(0x10), m.c.edx)?;
    m.c.edx = m.sp(0x80);
    m.push(e + 0xd7, m.c.edx)?;
    m.w32(e + 0xd8, m.sp(0x18), m.c.eax)?;
    m.c.eax = m.sp(0x54);
    m.push(e + 0xe0, m.c.eax)?;
    m.c.edx = m.sp(0x28);
    m.push(e + 0xe5, m.c.edx)?;
    m.c.edx = m.arg(e + 0xe6, 0xc)?;
    m.c.eax = m.sp(0x1c);
    m.push(e + 0xed, m.c.eax)?;
    m.w8(e + 0xee, m.sp(0xcc), 1)?;
    m.push(e + 0xf6, m.c.edx)
}

fn welded_method_alone(m: &mut M, e: u32) -> R {
    m.c.eax = m.arg(e + 0xf9, 8)?;
    let parent = m.c.eax;
    m.c.edx = m.r32(e + 0xfc, parent.wrapping_add(8))?;
    m.w32(e + 0xff, m.sp(0x18), m.c.edx)?;
    m.c.edx = m.r32(e + 0x103, parent)?;
    m.w32(e + 0x105, m.sp(0x1c), parent)?;
    m.c.edx = m.r32(e + 0x109, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(e + 0x10c, parent.wrapping_add(4))?;
    m.push(e + 0x10f, 0)?;
    m.w32(e + 0x111, m.sp(0x14), m.c.edx)?;
    m.c.edx = m.sp(0x54);
    m.push(e + 0x119, m.c.edx)?;
    m.w32(e + 0x11a, m.sp(0x1c), m.c.eax)?;
    m.c.eax = m.sp(0x28);
    m.push(e + 0x122, m.c.eax)?;
    m.c.eax = m.arg(e + 0x123, 0xc)?;
    m.c.edx = m.sp(0x1c);
    m.push(e + 0x12a, m.c.edx)?;
    m.push(e + 0x12b, m.c.eax)
}

/// The welded static cast, `cdecl`.
pub(super) fn welded_static(m: &mut M, pc: u32, cast: Cast) -> Step {
    let e = cast.entry;
    if pc != e {
        m.c.ecx = m.stack(pc, 0xb8)?;
        drop_stack(m, 0x14);
        m.w32(e + 0x130, m.c.fs_base, m.c.ecx)?;
        return m.leave(e + 0x137, 0);
    }
    open(m, cast, 0xa4)?;
    m.c.ecx = m.c.eax;
    let input = m.c.ecx;
    m.c.edx = m.r32(e + 0x31, input)?;
    m.w32(e + 0x33, m.sp(0x10), m.c.edx)?;
    m.c.edx = m.r32(e + 0x37, input.wrapping_add(4))?;
    m.w32(e + 0x3a, m.sp(0x14), m.c.edx)?;
    m.c.edx = m.r32(e + 0x3e, input.wrapping_add(8))?;
    m.c.ecx = m.r32(e + 0x41, input.wrapping_add(0xc))?;
    m.w32(e + 0x44, m.sp(0x18), m.c.edx)?;
    m.c.edx = m.r32(e + 0x48, m.c.eax.wrapping_add(0x20))?;
    m.w32(e + 0x4b, m.sp(0x1c), m.c.ecx)?;
    m.c.ecx = m.r32(e + 0x4f, m.c.eax.wrapping_add(0x24))?;
    m.w32(e + 0x52, m.sp(0x30), m.c.edx)?;
    m.c.edx = m.arg(e + 0x56, 0x14)?;
    m.w32(e + 0x59, m.sp(0x34), m.c.ecx)?;
    m.movaps(2, 0);
    m.c.ecx = COLLECTOR;
    m.set_x(2, m.x(2) ^ m.x(1));
    m.store_ps(e + 0x68, 2, m.sp(0x20))?;
    m.w32(e + 0x6d, m.sp(0x44), UNHIT)?;
    m.w32(e + 0x75, m.sp(0x40), m.c.ecx)?;
    m.store_ps(e + 0x79, 0, m.sp(0x50))?;
    m.w32(e + 0x7e, m.sp(0x60), m.c.edx)?;
    m.c.eax = m.arg(e + 0x82, 0x18)?;
    m.test(m.c.eax);
    m.w32(e + 0x87, m.sp(0xac), 0)?;
    if m.zero_flag() {
        welded_static_alone(m, e)?;
    } else {
        welded_static_from_start(m, e)?;
    }
    m.call(e + 0x121, 0x2e_a640, e + 0x126)
}

fn welded_static_from_start(m: &mut M, e: u32) -> R {
    m.w32(e + 0x94, m.sp(0x74), UNHIT)?;
    m.w32(e + 0x9c, m.sp(0x70), m.c.ecx)?;
    m.store_ps(e + 0xa0, 0, m.sp(0x80))?;
    m.w32(e + 0xa8, m.sp(0x90), m.c.eax)?;
    m.c.eax = m.arg(e + 0xaf, 8)?;
    let parent = m.c.eax;
    m.c.ecx = m.r32(e + 0xb2, parent.wrapping_add(8))?;
    m.c.edx = m.r32(e + 0xb5, parent)?;
    m.w32(e + 0xb7, m.sp(8), m.c.ecx)?;
    m.w32(e + 0xbb, m.sp(0xc), parent)?;
    m.c.ecx = m.r32(e + 0xbf, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(e + 0xc2, parent.wrapping_add(4))?;
    m.w32(e + 0xc5, m.sp(0), m.c.ecx)?;
    m.c.ecx = m.sp(0x70);
    m.push(e + 0xcc, m.c.ecx)?;
    m.c.edx = m.sp(0x44);
    m.push(e + 0xd1, m.c.edx)?;
    m.c.edx = m.arg(e + 0xd2, 0xc)?;
    m.w32(e + 0xd5, m.sp(0xc), m.c.eax)?;
    m.c.eax = m.sp(0x18);
    m.push(e + 0xdd, m.c.eax)?;
    m.c.ecx = m.sp(0xc);
    m.push(e + 0xe2, m.c.ecx)?;
    m.w8(e + 0xe3, m.sp(0xbc), 1)?;
    m.push(e + 0xeb, m.c.edx)
}

fn welded_static_alone(m: &mut M, e: u32) -> R {
    m.c.eax = m.arg(e + 0xee, 8)?;
    let parent = m.c.eax;
    m.c.ecx = m.r32(e + 0xf1, parent.wrapping_add(8))?;
    m.c.edx = m.r32(e + 0xf4, parent)?;
    m.w32(e + 0xf6, m.sp(8), m.c.ecx)?;
    m.w32(e + 0xfa, m.sp(0xc), parent)?;
    m.c.ecx = m.r32(e + 0xfe, m.c.edx.wrapping_add(0xc))?;
    m.c.eax = m.r32(e + 0x101, parent.wrapping_add(4))?;
    m.push(e + 0x104, 0)?;
    m.w32(e + 0x106, m.sp(4), m.c.ecx)?;
    m.c.ecx = m.sp(0x44);
    m.push(e + 0x10e, m.c.ecx)?;
    m.c.ecx = m.arg(e + 0x10f, 0xc)?;
    m.c.edx = m.sp(0x18);
    m.w32(e + 0x116, m.sp(0xc), m.c.eax)?;
    m.push(e + 0x11a, m.c.edx)?;
    m.c.eax = m.sp(0xc);
    m.push(e + 0x11f, m.c.eax)?;
    m.push(e + 0x120, m.c.ecx)
}
