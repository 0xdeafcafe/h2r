//! Base-pose sampling wrapper. The graph and resource lookups can change
//! the resource or element before the stream arguments are assembled.

use super::*;
use crate::sim_native::sub_flags;
use crate::sim_objects::sse;
use crate::sim_physics::{arithmetic, logic};

pub const GUEST_CALLS: &[u32] = &[0x1daea0, 0x1ddb40, crate::sim_anim::STREAM];

pub(super) const BODIES: &[Body] = &[
    body!(
        0x279d80,
        0x279e3c,
        &[0x279d94, 0x279db5, 0x279e33],
        sample_frames
    ),
    body!(
        0x27a060,
        0x27a0f7,
        &[0x27a075, 0x27a094, 0x27a0ed],
        sample_fraction
    ),
];

struct PoseSample {
    output: u32,
    mask: u32,
    interpolation: u32,
    remap: u32,
    cap: u32,
    element: u32,
}

fn prefetch_bounds(c: &mut CpuAbi, g: &impl Memory, view: u32) -> Result<(), GuestFault> {
    let sizes = g.u32(at(view, 4))?;
    let mut size =
        (g.u16(at(sizes, 6))? as i16 as u32).wrapping_add(g.u16(at(sizes, 4))? as i16 as u32);
    size = size.wrapping_add(g.u16(at(sizes, 2))? as i16 as u32);
    size = size.wrapping_add(g.u8(at(sizes, 1))? as i8 as u32);
    size = size.wrapping_add(g.u32(at(sizes, 12))?);
    c.edi = g.u32(at(sizes, 8))?;
    size = size.wrapping_add(c.edi);
    size = size.wrapping_add(g.u8(sizes)? as i8 as u32);
    let data = g.u32(view)?;
    let limit = at(data, (size as i32).min(1024) as u32);

    // Prefetch does not access guest memory. Only the closing comparison
    // survives to the stream call, even when the range is empty.
    let last = if data < limit {
        let steps = u64::from(limit - data).div_ceil(32);
        u32::try_from(u64::from(data) + steps * 32).map_err(|_| bad(0x279df2))?
    } else {
        data
    };
    sub_flags(c, last, limit, 32);
    Ok(())
}

fn sample_frames(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x279d80 => {
            c.esp = arithmetic(c, c.esp, 12, true);
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.edi = g.u32(at(c.esp, 28))?;
            c.esi = c.eax;
            push(c, g, c.edi)?;
            c.edx = c.esi;
            return g.call(c, 0x1daea0, 0x279d94);
        }
        0x279d94 => {
            c.ebx = 0;
            logic(c, 0, 1 << 31);
            push(c, g, c.edi)?;
            push(c, g, c.esi)?;
            c.edi = at(c.esp, 20);
            g.set_u32(at(c.esp, 36), c.eax)?;
            g.set_u32(c.edi, 0)?;
            g.set_u32(at(c.edi, 4), 0)?;
            g.set_u8(at(c.edi, 8), 0)?;
            g.set_u8(at(c.edi, 9), 0)?;
            return g.call(c, 0x1ddb40, 0x279db5);
        }
        0x279db5 => {
            let view = at(c.esp, 12);
            prefetch_bounds(c, g, view)?;
            c.ecx = g.u32(at(c.esp, 56))?;
            c.edx = g.u32(at(c.esp, 52))?;
            c.eax = g.u32(at(c.esp, 48))?;
            sse::load(c, 4, g.u32(at(c.esp, 40))?);
            sse::load(c, 1, g.u32(at(c.esp, 36))?);

            // Read the remaining arguments after the preceding pushes.
            // The local view and argument slots may alias through guest RAM.
            let mut sample = PoseSample {
                interpolation: c.ecx,
                output: c.edx,
                mask: c.eax,
                remap: 0,
                cap: 0,
                element: 0,
            };
            for value in [c.ebx, c.ebx, c.ebx, sample.interpolation] {
                push(c, g, value)?;
            }
            sample.remap = g.u32(at(c.esp, 60))?;
            push(c, g, sample.output)?;
            sample.cap = g.u32(at(c.esp, 52))?;
            push(c, g, sample.mask)?;
            sample.element = g.u32(at(c.esp, 52))?;
            for value in [sample.remap, sample.cap, sample.element, c.esi] {
                push(c, g, value)?;
            }
            (c.eax, c.ecx, c.edx) = (sample.element, sample.remap, sample.cap);
            c.esi = view;
            return g.call(c, crate::sim_anim::STREAM, 0x279e33);
        }
        0x279e33 => {}
        _ => return Err(bad(pc)),
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 12, false);
    g.ret(c, 32)
}

/// Convert normalised clip position to a frame and sample with interpolation.
fn sample_fraction(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    use sse::Ss;

    match pc {
        0x27a060 => {
            c.esp = arithmetic(c, c.esp, 12, true);
            for saved in [c.ebx, c.ebp, c.esi, c.edi] {
                push(c, g, saved)?;
            }
            c.edi = g.u32(at(c.esp, 32))?;
            c.esi = c.eax;
            push(c, g, c.edi)?;
            c.edx = c.esi;
            return g.call(c, 0x1daea0, 0x27a075);
        }
        0x27a075 => {
            c.ebx = 0;
            logic(c, 0, 1 << 31);
            push(c, g, c.edi)?;
            push(c, g, c.esi)?;
            c.edi = at(c.esp, 24);
            c.ebp = c.eax;
            g.set_u32(c.edi, 0)?;
            g.set_u32(at(c.edi, 4), 0)?;
            g.set_u8(at(c.edi, 8), 0)?;
            g.set_u8(at(c.edi, 9), 0)?;
            return g.call(c, 0x1ddb40, 0x27a094);
        }
        0x27a094 => {
            let frames = g.u16(at(c.ebp, 20))? as i16;
            c.eax = (i32::from(frames) - 1) as u32;
            sse::zero(c, 2);
            sse::cvtsi2ss(c, 0, c.eax);
            let end = sse::ss(c, Ss::Add, 0, g.u32(crate::function_eval::constant::SMALL)?);
            sse::movaps(c, 1, 0);
            let frame = sse::ss(c, Ss::Mul, 1, g.u32(at(c.esp, 40))?);
            if sse::comiss(c, 0, frame) == 0 {
                sse::movaps(c, 1, 2);
            } else if sse::comiss(c, frame, end) == 0 {
                sse::movaps(c, 1, 0);
            }

            let view = at(c.esp, 16);
            let mut sample = PoseSample {
                output: g.u32(at(c.esp, 56))?,
                mask: g.u32(at(c.esp, 52))?,
                remap: g.u32(at(c.esp, 48))?,
                interpolation: 1,
                cap: 0,
                element: c.ebp,
            };
            sse::load(c, 4, g.u32(at(c.esp, 44))?);
            for value in [c.ebx, c.ebx, c.ebx, sample.interpolation, sample.output] {
                push(c, g, value)?;
            }
            sample.cap = g.u32(at(c.esp, 56))?;
            for value in [sample.mask, sample.remap, sample.cap, sample.element, c.esi] {
                push(c, g, value)?;
            }
            (c.eax, c.ecx, c.edx) = (sample.remap, sample.cap, sample.mask);
            c.esi = view;
            return g.call(c, crate::sim_anim::STREAM, 0x27a0ed);
        }
        0x27a0ed => {}
        _ => return Err(bad(pc)),
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 12, false);
    g.ret(c, 28)
}
