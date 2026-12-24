//! Translations and scales: lerps between the two frames' values, and keyed
//! tracks whose frame may fall between two keys.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

type Exit = Result<TransferAbi, GuestFault>;

/// `0x28c5d0` and `0x28c880`: each body keeps its own copy of the two
/// values, at `a` and `b`.
fn lerp(c: &mut CpuAbi, m: &mut Guest, a: u32, b: u32) -> Exit {
    c.ecx = m.u32(STREAM)?;
    c.eax = m.u32(c.ecx.wrapping_add(0x18))?;
    c.edx = m.u32(c.ecx.wrapping_add(0xc))?;
    c.eax = imul(c, c.eax, m.u32(TRANSLATION_TRACK)?);
    let weight = m.u32(WEIGHT)?;
    load_ss(c, 0, weight);
    c.eax = add(c, c.eax, c.edx);
    c.eax = add(c, c.eax, c.ecx);
    c.ecx = m.u32(FRAME)?;
    c.ecx = c.ecx.wrapping_mul(3);
    c.edx = c.eax.wrapping_add(c.ecx.wrapping_mul(4));
    c.ecx = m.u32(c.edx)?;
    m.set_u32(a, c.ecx)?;
    c.ecx = m.u32(c.edx.wrapping_add(4))?;
    let value = m.u32(a)?;
    load_ss(c, 1, value);
    m.set_u32(a + 4, c.ecx)?;
    c.edx = m.u32(c.edx.wrapping_add(8))?;
    c.ecx = m.u32(NEXT_FRAME)?;
    m.set_u32(a + 8, c.edx)?;
    c.ecx = c.ecx.wrapping_mul(3);
    c.edx = c.eax.wrapping_add(c.ecx.wrapping_mul(4));
    c.eax = m.u32(c.edx)?;
    m.set_u32(b, c.eax)?;
    c.ecx = m.u32(c.edx.wrapping_add(4))?;
    let value = m.u32(b)?;
    load_ss(c, 2, value);
    c.eax = m.u32(OUT)?;
    ss(c, simd::subss, 2, low_ss(c, 1))?;
    ss(c, simd::mulss, 2, low_ss(c, 0))?;
    ss(c, simd::addss, 2, low_ss(c, 1))?;
    m.set_u32(b + 4, c.ecx)?;
    c.edx = m.u32(c.edx.wrapping_add(8))?;
    m.set_u32(b + 8, c.edx)?;
    m.set_u32(c.eax.wrapping_add(0x10), low_ss(c, 2))?;
    for axis in [4, 8] {
        let value = m.u32(a + axis)?;
        load_ss(c, 1, value);
        let value = m.u32(b + axis)?;
        load_ss(c, 2, value);
        ss(c, simd::subss, 2, low_ss(c, 1))?;
        ss(c, simd::mulss, 2, low_ss(c, 0))?;
        ss(c, simd::addss, 2, low_ss(c, 1))?;
        m.set_u32(c.eax.wrapping_add(0x10 + axis), low_ss(c, 2))?;
    }
    m.ret(c, 0)
}

pub(super) fn lerp_translation(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    lerp(c, m, 0x0055_ebdc, 0x0055_ebd0)
}

pub(super) fn lerp_translation_second(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    lerp(c, m, 0x0055_ebc4, 0x0055_ebb8)
}

/// `0x28c6b0`.
pub(super) fn lerp_scale(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    reserve(c, 8);
    c.ecx = m.u32(STREAM)?;
    c.eax = m.u32(c.ecx.wrapping_add(0x1c))?;
    c.eax = imul(c, c.eax, m.u32(SCALE_TRACK)?);
    c.eax = add(c, c.eax, m.u32(c.ecx.wrapping_add(0x10))?);
    c.eax = add(c, c.eax, c.ecx);
    c.ecx = m.u32(FRAME)?;
    c.edx = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)))?;
    c.ecx = m.u32(NEXT_FRAME)?;
    set_local(c, m, 4, c.edx)?;
    c.edx = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)))?;
    let value = local(c, m, 4)?;
    load_ss(c, 0, value);
    c.eax = m.u32(OUT)?;
    set_local(c, m, 0, c.edx)?;
    let value = local(c, m, 0)?;
    load_ss(c, 1, value);
    ss(c, simd::subss, 1, low_ss(c, 0))?;
    ss(c, simd::mulss, 1, m.u32(WEIGHT)?)?;
    ss(c, simd::addss, 1, low_ss(c, 0))?;
    m.set_u32(c.eax.wrapping_add(0x1c), low_ss(c, 1))?;
    release(c, 8);
    m.ret(c, 0)
}

/// `rcpss` of `ecx` through the locals at `spill` and `spill + 4`.
fn reciprocal(c: &mut CpuAbi, m: &mut Guest, spill: u32) -> Result<(), GuestFault> {
    set_local(c, m, spill, low_ss(c, 0))?;
    let value = local(c, m, spill)?;
    rcpss(c, 0, value);
    set_local(c, m, spill + 4, low_ss(c, 0))
}

// Translations.

/// XMM0 the fraction of the way from the key at `[eax]` to the one at `from`.
fn lerp_to(c: &mut CpuAbi, m: &mut Guest, from: u32) -> Result<(), GuestFault> {
    c.edx = m.u32(from)?;
    c.ecx = m.u32(from.wrapping_add(4))?;
    set_local(c, m, 0x18, c.edx)?;
    c.edx = m.u32(from.wrapping_add(8))?;
    for axis in [0, 4, 8] {
        match axis {
            4 => set_local(c, m, 0x1c, c.ecx)?,
            8 => set_local(c, m, 0x20, c.edx)?,
            _ => {}
        }
        let next = local(c, m, 0x18 + axis)?;
        load_ss(c, 1, next);
        let at = c.eax.wrapping_add(axis);
        ss(c, simd::subss, 1, m.u32(at)?)?;
        ss(c, simd::mulss, 1, low_ss(c, 0))?;
        ss(c, simd::addss, 1, m.u32(at)?)?;
        m.set_u32(at, low_ss(c, 1))?;
    }
    Ok(())
}

fn translation_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebp = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 0x14);
    m.ret(c, 0)
}

/// The reciprocal of the span times XMM1, the frame's offset into it.
fn fraction(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    reciprocal(c, m, 0x10)?;
    let value = local(c, m, 0x14)?;
    load_ss(c, 0, value);
    ss(c, simd::mulss, 0, low_ss(c, 1))
}

/// `0x28cf40`: byte key times, integer frame.
pub(super) fn translation_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    reserve(c, 0x14);
    c.eax = m.u32(STREAM)?;
    c.edx = m.u32(TRANSLATION_TRACK)?;
    c.ecx = m.u32(c.eax.wrapping_add(0xc))?;
    c.ecx = c.ecx.wrapping_add(c.edx.wrapping_mul(4));
    c.ecx = m.u32(c.ecx.wrapping_add(c.eax))?;
    push(c, m, c.ebx)?;
    c.edx = c.ecx;
    c.ecx = and(c, c.ecx, 0xfff);
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.esi = c.ecx;
    c.ecx = m.u32(c.eax.wrapping_add(0x18))?;
    c.edx = shr(c, c.edx, 12);
    c.ecx = add(c, c.ecx, c.edx);
    push(c, m, c.edi)?;
    c.edi = m.u32(c.eax.wrapping_add(0x24))?;
    c.edx = c.edx.wrapping_mul(3);
    c.edi = c.edi.wrapping_add(c.edx.wrapping_mul(4));
    c.ecx = add(c, c.ecx, c.eax);
    c.edi = add(c, c.edi, c.eax);
    c.edx = zero(c);
    cmp(c, c.esi, 1);
    set_local(c, m, 0x10, c.esi)?;
    if c.esi as i32 > 1 {
        c.ebx = m.u32(FRAME)?;
        Search {
            lo: |c| &mut c.edx,
            hi: |c| &mut c.esi,
            mid: |c| &mut c.eax,
            table: |c| &mut c.ecx,
            wide: false,
            frame: Some(|c| &mut c.ebx),
        }
        .run(c, m)?;
    }
    c.eax = c.edx.wrapping_mul(3);
    c.esi = c.edi.wrapping_add(c.eax.wrapping_mul(4));
    c.eax = m.u32(OUT)?;
    c.eax = add(c, c.eax, 0x10);
    c.edi = c.esi;
    c.ebp = m.u32(c.edi)?;
    c.ebx = c.eax;
    m.set_u32(c.ebx, c.ebp)?;
    c.ebp = m.u32(c.edi.wrapping_add(4))?;
    m.set_u32(c.ebx.wrapping_add(4), c.ebp)?;
    c.edi = m.u32(c.edi.wrapping_add(8))?;
    c.ecx = add(c, c.ecx, c.edx);
    m.set_u32(c.ebx.wrapping_add(8), c.edi)?;
    c.edi = local(c, m, 0x10)?;
    c.edx = inc(c, c.edx);
    cmp(c, c.edx, c.edi);
    if (c.edx as i32) < c.edi as i32 {
        c.edx = zx8(m, c.ecx)?;
        c.edi = m.u32(FRAME)?;
        cmp(c, c.edi, c.edx);
        if c.edi != c.edx {
            c.ecx = zx8(m, c.ecx.wrapping_add(1))?;
            cvtsi2ss(c, 0, c.edx)?;
            cvtsi2ss(c, 1, c.edi)?;
            c.ecx = sub(c, c.ecx, c.edx);
            ss(c, simd::subss, 1, low_ss(c, 0))?;
            cvtsi2ss(c, 0, c.ecx)?;
            fraction(c, m)?;
            c.esi = add(c, c.esi, 0xc);
            lerp_to(c, m, c.esi)?;
        }
    }
    translation_leave(c, m)
}

/// The shared head of `0x28d320` and `0x28d6f0`: the search over word key
/// times and the key's value copied out. Whether a next key exists.
fn wide_translation(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    reserve(c, 0x14);
    c.eax = m.u32(STREAM)?;
    c.edx = m.u32(TRANSLATION_TRACK)?;
    c.ecx = m.u32(c.eax.wrapping_add(0xc))?;
    c.ecx = c.ecx.wrapping_add(c.edx.wrapping_mul(4));
    c.edx = m.u32(c.ecx.wrapping_add(c.eax))?;
    push(c, m, c.ebx)?;
    push(c, m, c.ebp)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.eax.wrapping_add(0x18))?;
    c.ecx = c.edx;
    c.ecx = shr(c, c.ecx, 12);
    c.esi = c.esi.wrapping_add(c.ecx.wrapping_mul(2));
    push(c, m, c.edi)?;
    c.edi = m.u32(c.eax.wrapping_add(0x24))?;
    c.ecx = c.ecx.wrapping_mul(3);
    c.ebx = c.edi.wrapping_add(c.ecx.wrapping_mul(4));
    c.edx = and(c, c.edx, 0xfff);
    c.esi = add(c, c.esi, c.eax);
    c.ebx = add(c, c.ebx, c.eax);
    c.ecx = zero(c);
    cmp(c, c.edx, 1);
    set_local(c, m, 0x10, c.edx)?;
    c.edi = c.edx;
    if c.edx as i32 > 1 {
        c.edx = m.u32(FRAME)?;
        Search {
            lo: |c| &mut c.ecx,
            hi: |c| &mut c.edi,
            mid: |c| &mut c.eax,
            table: |c| &mut c.esi,
            wide: true,
            frame: Some(|c| &mut c.edx),
        }
        .run(c, m)?;
    }
    c.eax = m.u32(OUT)?;
    c.edx = c.ecx.wrapping_mul(3);
    c.edi = c.ebx.wrapping_add(c.edx.wrapping_mul(4));
    c.eax = add(c, c.eax, 0x10);
    c.edx = c.edi;
    c.ebp = m.u32(c.edx)?;
    c.ebx = c.eax;
    m.set_u32(c.ebx, c.ebp)?;
    c.ebp = m.u32(c.edx.wrapping_add(4))?;
    m.set_u32(c.ebx.wrapping_add(4), c.ebp)?;
    c.edx = m.u32(c.edx.wrapping_add(8))?;
    m.set_u32(c.ebx.wrapping_add(8), c.edx)?;
    c.ebx = local(c, m, 0x10)?;
    c.edx = c.ecx.wrapping_add(1);
    cmp(c, c.edx, c.ebx);
    Ok((c.edx as i32) < c.ebx as i32)
}

/// `0x28d6f0`: word key times, integer frame.
pub(super) fn wide_translation_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if wide_translation(c, m)? {
        let times = c.esi.wrapping_add(c.ecx.wrapping_mul(2));
        c.edx = zx16(m, times)?;
        c.ebx = m.u32(FRAME)?;
        cmp(c, c.ebx, c.edx);
        if c.ebx != c.edx {
            c.ecx = zx16(m, times.wrapping_add(2))?;
            cvtsi2ss(c, 0, c.edx)?;
            cvtsi2ss(c, 1, c.ebx)?;
            c.ecx = sub(c, c.ecx, c.edx);
            ss(c, simd::subss, 1, low_ss(c, 0))?;
            cvtsi2ss(c, 0, c.ecx)?;
            fraction(c, m)?;
            c.edi = add(c, c.edi, 0xc);
            lerp_to(c, m, c.edi)?;
        }
    }
    translation_leave(c, m)
}

/// `0x28d320`: word key times, interpolated frame.
pub(super) fn blend_wide_translation_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if wide_translation(c, m)? {
        let times = c.esi.wrapping_add(c.ecx.wrapping_mul(2));
        c.edx = zx16(m, times)?;
        c.ecx = zx16(m, times.wrapping_add(2))?;
        cvtsi2ss(c, 1, m.u32(FRAME)?)?;
        ss(c, simd::addss, 1, m.u32(WEIGHT)?)?;
        cvtsi2ss(c, 0, c.edx)?;
        c.ecx = sub(c, c.ecx, c.edx);
        ss(c, simd::subss, 1, low_ss(c, 0))?;
        cvtsi2ss(c, 0, c.ecx)?;
        fraction(c, m)?;
        c.edi = add(c, c.edi, 0xc);
        lerp_to(c, m, c.edi)?;
    }
    translation_leave(c, m)
}

// Scales.

/// The head of `0x28ccc0` and `0x28d090`: byte key times. `eax` the key's
/// value, `ecx` its time, `esi` the output. Whether a next key exists.
fn narrow_scale(c: &mut CpuAbi, m: &mut Guest) -> Result<bool, GuestFault> {
    c.eax = m.u32(STREAM)?;
    c.edx = m.u32(SCALE_TRACK)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x10))?;
    c.ecx = c.ecx.wrapping_add(c.edx.wrapping_mul(4));
    c.ecx = m.u32(c.ecx.wrapping_add(c.eax))?;
    reserve(c, 8);
    push(c, m, c.ebx)?;
    c.edx = c.ecx;
    c.ecx = and(c, c.ecx, 0xfff);
    push(c, m, c.esi)?;
    c.esi = m.u32(c.eax.wrapping_add(0x28))?;
    c.edx = shr(c, c.edx, 12);
    push(c, m, c.edi)?;
    c.edi = c.ecx;
    c.ecx = m.u32(c.eax.wrapping_add(0x1c))?;
    c.ecx = add(c, c.ecx, c.edx);
    c.ebx = c.esi.wrapping_add(c.edx.wrapping_mul(4));
    c.ecx = add(c, c.ecx, c.eax);
    c.ebx = add(c, c.ebx, c.eax);
    c.edx = zero(c);
    cmp(c, c.edi, 1);
    c.esi = c.edi;
    if c.edi as i32 > 1 {
        push(c, m, c.ebp)?;
        Search {
            lo: |c| &mut c.edx,
            hi: |c| &mut c.esi,
            mid: |c| &mut c.eax,
            table: |c| &mut c.ecx,
            wide: false,
            frame: None,
        }
        .run(c, m)?;
        c.ebp = pop(c, m)?;
    }
    c.esi = m.u32(OUT)?;
    c.eax = c.ebx.wrapping_add(c.edx.wrapping_mul(4));
    c.ebx = m.u32(c.eax)?;
    c.ecx = add(c, c.ecx, c.edx);
    c.edx = inc(c, c.edx);
    cmp(c, c.edx, c.edi);
    let next = (c.edx as i32) < c.edi as i32;
    m.set_u32(c.esi.wrapping_add(0x1c), c.ebx)?;
    Ok(next)
}

/// The head of `0x28d470` and `0x28d840`: word key times.
fn wide_scale(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    c.eax = m.u32(STREAM)?;
    c.edx = m.u32(SCALE_TRACK)?;
    c.ecx = m.u32(c.eax.wrapping_add(0x10))?;
    reserve(c, 8);
    c.ecx = c.ecx.wrapping_add(c.edx.wrapping_mul(4));
    c.ecx = m.u32(c.ecx.wrapping_add(c.eax))?;
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.eax.wrapping_add(0x1c))?;
    c.edx = c.ecx;
    c.edx = shr(c, c.edx, 12);
    push(c, m, c.edi)?;
    c.edi = m.u32(c.eax.wrapping_add(0x28))?;
    c.ebx = c.edi.wrapping_add(c.edx.wrapping_mul(4));
    c.esi = c.esi.wrapping_add(c.edx.wrapping_mul(2));
    c.ecx = and(c, c.ecx, 0xfff);
    c.esi = add(c, c.esi, c.eax);
    c.ebx = add(c, c.ebx, c.eax);
    c.edx = zero(c);
    cmp(c, c.ecx, 1);
    c.edi = c.ecx;
    if c.ecx as i32 > 1 {
        push(c, m, c.ebp)?;
        Search {
            lo: |c| &mut c.edx,
            hi: |c| &mut c.edi,
            mid: |c| &mut c.eax,
            table: |c| &mut c.esi,
            wide: true,
            frame: None,
        }
        .run(c, m)?;
        c.ebp = pop(c, m)?;
    }
    Ok(())
}

/// The scale at `out + 1c` moved towards `next` (the value one key on) by
/// XMM1 frames of the span whose reciprocal is at `[esp+10]`.
fn scale_to(c: &mut CpuAbi, m: &mut Guest, out: u32, next: u32) -> Result<(), GuestFault> {
    let at = out.wrapping_add(0x1c);
    let value = m.u32(at)?;
    load_ss(c, 0, value);
    let value = local(c, m, 0x10)?;
    load_ss(c, 3, value);
    set_local(c, m, 0xc, next)?;
    let value = local(c, m, 0xc)?;
    load_ss(c, 2, value);
    ss(c, simd::subss, 2, low_ss(c, 0))?;
    ss(c, simd::mulss, 3, low_ss(c, 1))?;
    ss(c, simd::mulss, 2, low_ss(c, 3))?;
    ss(c, simd::addss, 2, low_ss(c, 0))?;
    m.set_u32(at, low_ss(c, 2))
}

fn scale_leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 8);
    m.ret(c, 0)
}

/// `0x28d090`: byte key times, integer frame.
pub(super) fn scale_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if narrow_scale(c, m)? {
        c.edx = zx8(m, c.ecx)?;
        c.edi = m.u32(FRAME)?;
        cmp(c, c.edi, c.edx);
        if c.edi != c.edx {
            c.ecx = zx8(m, c.ecx.wrapping_add(1))?;
            cvtsi2ss(c, 0, c.edx)?;
            cvtsi2ss(c, 1, c.edi)?;
            c.ecx = sub(c, c.ecx, c.edx);
            ss(c, simd::subss, 1, low_ss(c, 0))?;
            cvtsi2ss(c, 0, c.ecx)?;
            reciprocal(c, m, 0xc)?;
            c.edx = m.u32(c.eax.wrapping_add(4))?;
            scale_to(c, m, c.esi, c.edx)?;
        }
    }
    scale_leave(c, m)
}

/// `0x28ccc0`: byte key times, interpolated frame.
pub(super) fn blend_scale_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    if narrow_scale(c, m)? {
        c.edx = zx8(m, c.ecx)?;
        c.ecx = zx8(m, c.ecx.wrapping_add(1))?;
        cvtsi2ss(c, 1, m.u32(FRAME)?)?;
        ss(c, simd::addss, 1, m.u32(WEIGHT)?)?;
        cvtsi2ss(c, 0, c.edx)?;
        c.ecx = sub(c, c.ecx, c.edx);
        ss(c, simd::subss, 1, low_ss(c, 0))?;
        cvtsi2ss(c, 0, c.ecx)?;
        reciprocal(c, m, 0xc)?;
        c.edx = m.u32(c.eax.wrapping_add(4))?;
        scale_to(c, m, c.esi, c.edx)?;
    }
    scale_leave(c, m)
}

/// `0x28d840`: word key times, integer frame.
pub(super) fn wide_scale_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    wide_scale(c, m)?;
    c.eax = m.u32(c.ebx.wrapping_add(c.edx.wrapping_mul(4)))?;
    c.edi = c.ebx.wrapping_add(c.edx.wrapping_mul(4));
    c.ebx = m.u32(OUT)?;
    m.set_u32(c.ebx.wrapping_add(0x1c), c.eax)?;
    c.eax = c.edx.wrapping_add(1);
    cmp(c, c.eax, c.ecx);
    if (c.eax as i32) < c.ecx as i32 {
        let times = c.esi.wrapping_add(c.edx.wrapping_mul(2));
        c.eax = zx16(m, times)?;
        c.ecx = m.u32(FRAME)?;
        cmp(c, c.ecx, c.eax);
        if c.ecx != c.eax {
            cvtsi2ss(c, 1, c.ecx)?;
            c.ecx = zx16(m, times.wrapping_add(2))?;
            cvtsi2ss(c, 0, c.eax)?;
            c.ecx = sub(c, c.ecx, c.eax);
            ss(c, simd::subss, 1, low_ss(c, 0))?;
            cvtsi2ss(c, 0, c.ecx)?;
            reciprocal(c, m, 0xc)?;
            c.edx = m.u32(c.edi.wrapping_add(4))?;
            scale_to(c, m, c.ebx, c.edx)?;
        }
    }
    scale_leave(c, m)
}

/// `0x28d470`: word key times, interpolated frame.
pub(super) fn blend_wide_scale_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    wide_scale(c, m)?;
    c.edi = m.u32(OUT)?;
    c.eax = c.ebx.wrapping_add(c.edx.wrapping_mul(4));
    c.ebx = m.u32(c.eax)?;
    m.set_u32(c.edi.wrapping_add(0x1c), c.ebx)?;
    c.ebx = c.edx.wrapping_add(1);
    cmp(c, c.ebx, c.ecx);
    if (c.ebx as i32) < c.ecx as i32 {
        let times = c.esi.wrapping_add(c.edx.wrapping_mul(2));
        c.ecx = zx16(m, times)?;
        c.edx = zx16(m, times.wrapping_add(2))?;
        cvtsi2ss(c, 1, m.u32(FRAME)?)?;
        ss(c, simd::addss, 1, m.u32(WEIGHT)?)?;
        cvtsi2ss(c, 0, c.ecx)?;
        c.edx = sub(c, c.edx, c.ecx);
        ss(c, simd::subss, 1, low_ss(c, 0))?;
        cvtsi2ss(c, 0, c.edx)?;
        reciprocal(c, m, 0xc)?;
        c.eax = m.u32(c.eax.wrapping_add(4))?;
        scale_to(c, m, c.edi, c.eax)?;
    }
    scale_leave(c, m)
}
