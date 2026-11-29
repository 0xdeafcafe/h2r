//! Base-pose sampling wrapper. The graph and resource lookups can change
//! the resource or element before the stream arguments are assembled.

use super::*;
use crate::function_eval::constant::SMALL;
use crate::light_constants::X87;
use crate::sim_native::sub_flags;
use crate::sim_objects::sse;
use crate::sim_objects::sse::Ss;
use crate::sim_physics::spatial::{finish_fpu, fp_error, load_fpu};
use crate::sim_physics::{arithmetic, logic};

pub const GUEST_CALLS: &[u32] = &[
    0x1daea0,
    0x1ddb40,
    crate::sim_anim::STREAM,
    0x321099,
    0x320fc6,
];

pub(super) const BODIES: &[Body] = &[
    body!(
        0x279d80,
        0x279e3c,
        &[0x279d94, 0x279db5, 0x279e33],
        sample_frames
    ),
    body!(
        0x279e40,
        0x27a05d,
        &[0x279e59, 0x279e78, 0x279f4c, 0x279f5c, 0x27a053],
        sample_position,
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

fn signed_count(g: &impl Memory, addr: u32) -> Result<u32, GuestFault> {
    Ok(g.u16(addr)? as i16 as u32)
}

fn compare(c: &mut CpuAbi, left: usize, right: usize) -> bool {
    sse::comiss(c, sse::lane0(c, left), sse::lane0(c, right)) == 0
}

/// Divide position by the distance to the corresponding endpoint, with
/// the same dead zone on each axis.
fn normalise_axis(
    c: &mut CpuAbi,
    g: &impl Memory,
    scale_at: u32,
    negative: bool,
) -> Result<(), GuestFault> {
    sse::load(c, 1, g.u32(at(scale_at, if negative { 0 } else { 4 }))?);
    if compare(c, 3, 1) {
        sse::movaps(c, 0, 2);
    } else {
        sse::ss_reg(c, Ss::Div, 0, 1);
    }
    Ok(())
}

fn clamp_axis(c: &mut CpuAbi, lower: u32, upper: u32) -> bool {
    sse::cvtsi2ss(c, 1, lower);
    if compare(c, 1, 0) {
        return true;
    }
    sse::cvtsi2ss(c, 1, upper);
    compare(c, 0, 1)
}

fn store_f64(g: &mut impl Memory, x: &mut X87, address: u32) -> Result<(), GuestFault> {
    let (code, store) = x87::abi::st_f64(&x.0, 0);
    X87::ok(code).map_err(fp_error)?;
    g.set_u64(address, store.value)?;
    x87::abi::store_commit(&mut x.0, store.status, true);
    Ok(())
}

fn split_position(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    let axis = c.esi;
    c.ecx = signed_count(g, at(axis, 10))?;
    c.eax = signed_count(g, at(axis, 8))?;
    sse::load(c, 0, g.u32(at(c.esp, 52))?);
    sse::zero(c, 2);
    let negative_x = compare(c, 2, 0);
    c.edi = signed_count(g, at(axis, 22))?;
    c.edx = at(at(c.eax, c.ecx), 1);
    g.set_u32(at(c.esp, 16), c.edx)?;
    c.edx = signed_count(g, at(axis, 20))?;
    g.set_u32(at(c.esp, 44), c.edx)?;

    // The two normalisations share the same image epsilon.
    let x_scale = g.u32(at(axis, if negative_x { 0 } else { 4 }))?;
    sse::load(c, 1, x_scale);
    sse::load(c, 3, g.u32(SMALL)?);
    if compare(c, 3, 1) {
        sse::movaps(c, 0, 2);
    } else {
        sse::ss_reg(c, Ss::Div, 0, 1);
    }
    c.edx = arithmetic(c, 0, c.eax, true);
    if clamp_axis(c, c.edx, c.ecx) {
        sse::movaps(c, 0, 1);
    }
    sse::cvtsi2ss(c, 1, c.eax);
    sse::ss_reg(c, Ss::Add, 1, 0);

    sse::load(c, 0, g.u32(at(c.esp, 56))?);
    let negative_y = compare(c, 2, 0);
    g.set_u32(at(c.esp, 20), sse::lane0(c, 1))?;
    normalise_axis(c, g, at(axis, 12), negative_y)?;
    c.esi = g.u32(at(c.esp, 44))?;
    c.eax = arithmetic(c, 0, c.esi, true);
    let clamp = clamp_axis(c, c.eax, c.edi);
    g.set_u32(at(c.esp, 40), sse::lane0(c, if clamp { 1 } else { 0 }))?;

    let mut x = load_fpu(c);
    x.fild(g.u32(at(c.esp, 44))? as i32).map_err(fp_error)?;
    c.esp = arithmetic(c, c.esp, 8, true);
    let position = at(c.esp, 48);
    x.fadd_m(g.u32(position)?).map_err(fp_error)?;
    g.set_u32(position, x.fst_m32().map_err(fp_error)?)?;
    store_f64(g, &mut x, c.esp)?;
    finish_fpu(c, g, x, 0x279f44, c.esp)?;
    g.call(c, 0x321099, 0x279f4c)
}

fn position_stream(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    let mut x = load_fpu(c);
    g.set_u32(at(c.esp, 60), x.fstp_m32().map_err(fp_error)?)?;
    x.fld(g.u32(at(c.esp, 52))?).map_err(fp_error)?;
    c.esp = arithmetic(c, c.esp, 8, false);
    const ZERO: u32 = 0x45dbd8;
    x.fld(g.u32(ZERO)?).map_err(fp_error)?;
    let negative = x.fcomip(1).map_err(fp_error)? == 0;
    x.fstp_st(0).map_err(fp_error)?;
    finish_fpu(c, g, x, 0x279f6f, ZERO)?;
    if negative {
        sse::zero(c, 4);
    } else {
        sse::load(c, 4, g.u32(at(c.esp, 44))?);
        c.ecx = at(c.esi, c.edi);
        sse::cvtsi2ss(c, 0, c.ecx);
        if compare(c, 4, 0) {
            sse::movaps(c, 4, 0);
        }
    }
    sse::load(c, 3, g.u32(at(c.esp, 52))?);
    sse::zero(c, 0);
    if compare(c, 0, 3) {
        sse::movaps(c, 3, 0);
    } else {
        c.esi = arithmetic(c, c.esi, c.edi, false);
        sse::cvtsi2ss(c, 0, c.esi);
        if compare(c, 3, 0) {
            sse::movaps(c, 3, 0);
        }
    }
    sse::cvtsi2ss(c, 0, g.u32(at(c.esp, 16))?);
    sse::load(c, 2, g.u32(at(c.esp, 20))?);
    sse::load(c, 5, g.u32(at(c.esp, 40))?);
    sse::movaps(c, 1, 0);
    sse::ss_reg(c, Ss::Mul, 1, 4);
    sse::ss_reg(c, Ss::Add, 1, 2);
    sse::ss_reg(c, Ss::Mul, 0, 3);
    sse::ss_reg(c, Ss::Add, 0, 2);
    sse::movaps(c, 2, 5);
    sse::ss_reg(c, Ss::Sub, 2, 4);
    sse::load(c, 4, g.u32(SMALL)?);
    let at_first = compare(c, 4, 2);
    g.set_u32(at(c.esp, 44), sse::lane0(c, 0))?;
    g.set_u32(at(c.esp, 40), sse::lane0(c, 2))?;

    if at_first {
        c.edx = g.u32(at(c.esp, 72))?;
        c.eax = g.u32(at(c.esp, 68))?;
        c.ecx = g.u32(at(c.esp, 64))?;
        for value in [0, 0, 0, 1, c.edx] {
            push(c, g, value)?;
        }
        c.edx = g.u32(at(c.esp, 68))?;
        for value in [c.eax, c.ecx, c.edx] {
            push(c, g, value)?;
        }
    } else {
        c.eax = g.u32(at(c.esp, 72))?;
        sse::ss_reg(c, Ss::Sub, 3, 5);
        if compare(c, 4, 3) {
            for value in [0, 0, 0] {
                push(c, g, value)?;
            }
            sse::movaps(c, 1, 0);
        } else {
            c.ecx = g.u32(at(c.esp, 40))?;
            c.edx = g.u32(at(c.esp, 44))?;
            for value in [c.ecx, c.edx, 1] {
                push(c, g, value)?;
            }
        }
        c.ecx = g.u32(at(c.esp, 80))?;
        c.edx = g.u32(at(c.esp, 76))?;
        push(c, g, 1)?;
        push(c, g, c.eax)?;
        c.eax = g.u32(at(c.esp, 68))?;
        for value in [c.ecx, c.edx, c.eax] {
            push(c, g, value)?;
        }
    }
    sse::load(c, 4, g.u32(at(c.esp, 92))?);
    push(c, g, c.ebx)?;
    c.esi = at(c.esp, 60);
    push(c, g, c.ebp)?;
    g.call(c, crate::sim_anim::STREAM, 0x27a053)
}

fn sample_position(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x279e40 => {
            c.esp = arithmetic(c, c.esp, 20, true);
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            c.ebp = g.u32(at(c.esp, 32))?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.edi = g.u32(at(c.esp, 44))?;
            push(c, g, c.edi)?;
            c.edx = c.ebp;
            c.esi = c.eax;
            return g.call(c, 0x1daea0, 0x279e59);
        }
        0x279e59 => {
            push(c, g, c.edi)?;
            c.ebx = c.eax;
            c.eax = 0;
            logic(c, 0, 1 << 31);
            push(c, g, c.ebp)?;
            c.edi = at(c.esp, 32);
            g.set_u32(c.edi, 0)?;
            g.set_u32(at(c.edi, 4), 0)?;
            g.set_u8(at(c.edi, 8), 0)?;
            g.set_u8(at(c.edi, 9), 0)?;
            return g.call(c, 0x1ddb40, 0x279e78);
        }
        0x279e78 => return split_position(c, g),
        0x279f4c => {
            let mut x = load_fpu(c);
            g.set_u32(at(c.esp, 52), x.fstp_m32().map_err(fp_error)?)?;
            x.fld(g.u32(at(c.esp, 48))?).map_err(fp_error)?;
            store_f64(g, &mut x, c.esp)?;
            finish_fpu(c, g, x, 0x279f54, c.esp)?;
            return g.call(c, 0x320fc6, 0x279f5c);
        }
        0x279f5c => return position_stream(c, g),
        0x27a053 => {}
        _ => return Err(bad(pc)),
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 20, false);
    g.ret(c, 36)
}
