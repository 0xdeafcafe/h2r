//! Keyed rotations: find the frame's key, blend it with the next one where
//! the frame falls between them, and normalize.

use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

use super::cpu::*;

type Exit = Result<TransferAbi, GuestFault>;

/// The int16 quaternion at `ecx` into XMM1.
fn single(c: &mut CpuAbi, m: &Guest) -> Result<(), GuestFault> {
    unpack_words(c, m, c.ecx)?;
    cvtpi2ps(c, 1, 1)?;
    cvtpi2ps(c, 2, 2)?;
    emms(c);
    movlhps(c, 1, 2);
    Ok(())
}

/// The quaternions at `ecx` and `edx`, weighted by the locals at `first` and
/// `second`, summed into XMM1.
fn blend(c: &mut CpuAbi, m: &Guest, first: u32, second: u32) -> Result<(), GuestFault> {
    unpack_words(c, m, c.ecx)?;
    cvtpi2ps(c, 1, 1)?;
    cvtpi2ps(c, 2, 2)?;
    unpack_words(c, m, c.edx)?;
    let weight = local(c, m, first)?;
    load_ss(c, 5, weight);
    let weight = local(c, m, second)?;
    load_ss(c, 6, weight);
    shufps(c, 5, 5, 0);
    shufps(c, 6, 6, 0);
    cvtpi2ps(c, 3, 1)?;
    cvtpi2ps(c, 4, 2)?;
    movlhps(c, 1, 2);
    movlhps(c, 3, 4);
    ps(c, simd::mulps, 1, 5)?;
    ps(c, simd::mulps, 3, 6)?;
    ps(c, simd::addps, 1, 3)?;
    emms(c);
    Ok(())
}

/// XMM1's squares, two shuffled pair sums and the reciprocal square root,
/// into XMM0.
fn inverse_length(c: &mut CpuAbi) -> Result<(), GuestFault> {
    movaps(c, 0, 1);
    ps(c, simd::mulps, 0, 1)?;
    movaps(c, 3, 0);
    shufps(c, 3, 3, 0x4e);
    ps(c, simd::addps, 0, 3)?;
    movaps(c, 4, 0);
    shufps(c, 4, 4, 0x11);
    ps(c, simd::addps, 0, 4)?;
    rsqrtps(c, 0, 0);
    Ok(())
}

/// `mulps xmm1, xmm0; movaps [eax], xmm1`.
fn store(c: &mut CpuAbi, m: &mut Guest) -> Result<(), GuestFault> {
    ps(c, simd::mulps, 1, 0)?;
    m.write_bytes(c.eax, &c.xmm[1], 16)
}

/// The exit of the wide and integer-frame bodies.
fn leave(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.edi = pop(c, m)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    release(c, 0x14);
    m.ret(c, 0)
}

/// `0x28c9e0`: byte key times, interpolated frame.
pub(super) fn blend_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(STREAM)?;
    c.ecx = m.u32(ROTATION_TRACK)?;
    c.ecx = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0x30))?;
    reserve(c, 0x14);
    push(c, m, c.ebx)?;
    c.edx = c.ecx;
    c.ecx = and(c, c.ecx, 0xfff);
    push(c, m, c.esi)?;
    c.esi = m.u32(c.eax.wrapping_add(0x20))?;
    c.edx = shr(c, c.edx, 12);
    push(c, m, c.edi)?;
    c.edi = c.ecx;
    c.ecx = m.u32(c.eax.wrapping_add(0x14))?;
    c.ecx = add(c, c.ecx, c.edx);
    c.ebx = c.esi.wrapping_add(c.edx.wrapping_mul(8));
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
    c.eax = c.ebx.wrapping_add(c.edx.wrapping_mul(8));
    c.ecx = add(c, c.ecx, c.edx);
    c.edx = inc(c, c.edx);
    cmp(c, c.edx, c.edi);
    let last = c.edx as i32 >= c.edi as i32;
    c.edi = pop(c, m)?;
    set_local(c, m, 8, c.esi)?;
    c.esi = pop(c, m)?;
    c.ebx = pop(c, m)?;
    set_local(c, m, 0x10, c.eax)?;
    if last {
        c.ecx = local(c, m, 0x10)?;
        c.eax = local(c, m, 0)?;
        single(c, m)?;
        inverse_length(c)?;
    } else {
        c.edx = zx8(m, c.ecx.wrapping_add(1))?;
        cvtsi2ss(c, 0, m.u32(FRAME)?)?;
        ss(c, simd::addss, 0, m.u32(WEIGHT)?)?;
        c.ecx = zx8(m, c.ecx)?;
        cvtsi2ss(c, 1, c.edx)?;
        ss(c, simd::subss, 1, low_ss(c, 0))?;
        set_local(c, m, 8, low_ss(c, 1))?;
        cvtsi2ss(c, 1, c.ecx)?;
        c.edx = c.eax.wrapping_add(8);
        ss(c, simd::subss, 0, low_ss(c, 1))?;
        set_local(c, m, 4, low_ss(c, 0))?;
        set_local(c, m, 0xc, c.edx)?;
        c.ecx = local(c, m, 0x10)?;
        c.edx = local(c, m, 0xc)?;
        c.eax = local(c, m, 0)?;
        blend(c, m, 8, 4)?;
        inverse_length(c)?;
        c.eax = local(c, m, 0)?;
    }
    store(c, m)?;
    release(c, 0x14);
    m.ret(c, 0)
}

/// `0x28d180`: word key times, interpolated frame.
pub(super) fn blend_wide_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(STREAM)?;
    c.ecx = m.u32(ROTATION_TRACK)?;
    c.ecx = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0x30))?;
    reserve(c, 0x14);
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.eax.wrapping_add(0x14))?;
    c.edx = c.ecx;
    c.edx = shr(c, c.edx, 12);
    push(c, m, c.edi)?;
    c.edi = m.u32(c.eax.wrapping_add(0x20))?;
    c.ebx = c.edi.wrapping_add(c.edx.wrapping_mul(8));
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
    c.edi = m.u32(OUT)?;
    set_local(c, m, 0xc, c.edi)?;
    c.eax = c.ebx.wrapping_add(c.edx.wrapping_mul(8));
    c.edi = c.edx.wrapping_add(1);
    cmp(c, c.edi, c.ecx);
    let last = c.edi as i32 >= c.ecx as i32;
    set_local(c, m, 0x1c, c.eax)?;
    if last {
        c.ecx = local(c, m, 0x1c)?;
        c.eax = local(c, m, 0xc)?;
        single(c, m)?;
        inverse_length(c)?;
    } else {
        let times = c.esi.wrapping_add(c.edx.wrapping_mul(2));
        c.ecx = zx16(m, times.wrapping_add(2))?;
        cvtsi2ss(c, 0, m.u32(FRAME)?)?;
        ss(c, simd::addss, 0, m.u32(WEIGHT)?)?;
        c.edx = zx16(m, times)?;
        cvtsi2ss(c, 1, c.ecx)?;
        ss(c, simd::subss, 1, low_ss(c, 0))?;
        set_local(c, m, 0x14, low_ss(c, 1))?;
        cvtsi2ss(c, 1, c.edx)?;
        c.ecx = c.eax.wrapping_add(8);
        ss(c, simd::subss, 0, low_ss(c, 1))?;
        set_local(c, m, 0x10, low_ss(c, 0))?;
        set_local(c, m, 0x18, c.ecx)?;
        c.ecx = local(c, m, 0x1c)?;
        c.edx = local(c, m, 0x18)?;
        c.eax = local(c, m, 0xc)?;
        blend(c, m, 0x14, 0x10)?;
        inverse_length(c)?;
        c.eax = local(c, m, 0xc)?;
    }
    store(c, m)?;
    leave(c, m)
}

/// The integer-frame bodies' `[esp+14]`, the output, and `[esp+c]`, the next
/// key's weight from XMM0.
fn weigh(c: &mut CpuAbi, m: &mut Guest, out: u32) -> Result<(), GuestFault> {
    set_local(c, m, 0x14, out)?;
    set_local(c, m, 0xc, low_ss(c, 0))
}

fn blend_between(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = local(c, m, 0x1c)?;
    c.edx = local(c, m, 0x18)?;
    c.eax = local(c, m, 0x14)?;
    blend(c, m, 0x10, 0xc)?;
    inverse_length(c)?;
    c.eax = local(c, m, 0x14)?;
    store(c, m)?;
    leave(c, m)
}

/// The key the frame lands on: `[esp+18]` the key, `[esp+1c]` the output.
fn exact(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = local(c, m, 0x18)?;
    c.eax = local(c, m, 0x1c)?;
    single(c, m)?;
    inverse_length(c)?;
    store(c, m)?;
    leave(c, m)
}

/// `0x28cdb0`: byte key times, integer frame.
pub(super) fn keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.ecx = m.u32(STREAM)?;
    c.eax = m.u32(ROTATION_TRACK)?;
    c.edx = m.u32(c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(0x30))?;
    c.eax = m.u32(c.ecx.wrapping_add(0x14))?;
    reserve(c, 0x14);
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = c.edx;
    c.esi = shr(c, c.esi, 12);
    push(c, m, c.edi)?;
    c.edi = m.u32(c.ecx.wrapping_add(0x20))?;
    c.eax = add(c, c.eax, c.esi);
    c.ebx = c.edi.wrapping_add(c.esi.wrapping_mul(8));
    c.edi = m.u32(FRAME)?;
    c.edx = and(c, c.edx, 0xfff);
    c.eax = add(c, c.eax, c.ecx);
    c.ebx = add(c, c.ebx, c.ecx);
    c.esi = zero(c);
    cmp(c, c.edx, 1);
    if c.edx as i32 > 1 {
        push(c, m, c.ebp)?;
        Search {
            lo: |c| &mut c.esi,
            hi: |c| &mut c.edx,
            mid: |c| &mut c.ecx,
            table: |c| &mut c.eax,
            wide: false,
            frame: Some(|c| &mut c.edi),
        }
        .run(c, m)?;
        c.ebp = pop(c, m)?;
    }
    c.edx = zx8(m, c.eax.wrapping_add(c.esi))?;
    c.eax = add(c, c.eax, c.esi);
    cmp(c, c.edi, c.edx);
    c.ecx = c.ebx.wrapping_add(c.esi.wrapping_mul(8));
    if c.edi == c.edx {
        c.eax = m.u32(OUT)?;
        set_local(c, m, 0x1c, c.eax)?;
        set_local(c, m, 0x18, c.ecx)?;
        return exact(c, m);
    }
    c.eax = zx8(m, c.eax.wrapping_add(1))?;
    c.esi = m.u32(OUT)?;
    c.eax = sub(c, c.eax, c.edi);
    cvtsi2ss(c, 0, c.eax)?;
    c.edi = sub(c, c.edi, c.edx);
    set_local(c, m, 0x10, low_ss(c, 0))?;
    c.edx = c.ecx.wrapping_add(8);
    cvtsi2ss(c, 0, c.edi)?;
    weigh(c, m, c.esi)?;
    set_local(c, m, 0x18, c.edx)?;
    set_local(c, m, 0x1c, c.ecx)?;
    blend_between(c, m)
}

/// `0x28d560`: word key times, integer frame.
pub(super) fn wide_keys(c: &mut CpuAbi, m: &mut Guest) -> Exit {
    c.eax = m.u32(STREAM)?;
    c.ecx = m.u32(ROTATION_TRACK)?;
    c.edx = m.u32(c.eax.wrapping_add(c.ecx.wrapping_mul(4)).wrapping_add(0x30))?;
    reserve(c, 0x14);
    push(c, m, c.ebx)?;
    push(c, m, c.esi)?;
    c.esi = m.u32(c.eax.wrapping_add(0x14))?;
    c.ecx = c.edx;
    c.ecx = shr(c, c.ecx, 12);
    push(c, m, c.edi)?;
    c.edi = m.u32(c.eax.wrapping_add(0x20))?;
    c.ebx = c.edi.wrapping_add(c.ecx.wrapping_mul(8));
    c.edi = m.u32(FRAME)?;
    c.esi = c.esi.wrapping_add(c.ecx.wrapping_mul(2));
    c.edx = and(c, c.edx, 0xfff);
    c.esi = add(c, c.esi, c.eax);
    c.ebx = add(c, c.ebx, c.eax);
    c.ecx = zero(c);
    cmp(c, c.edx, 1);
    if c.edx as i32 > 1 {
        push(c, m, c.ebp)?;
        Search {
            lo: |c| &mut c.ecx,
            hi: |c| &mut c.edx,
            mid: |c| &mut c.eax,
            table: |c| &mut c.esi,
            wide: true,
            frame: Some(|c| &mut c.edi),
        }
        .run(c, m)?;
        c.ebp = pop(c, m)?;
    }
    let times = c.esi.wrapping_add(c.ecx.wrapping_mul(2));
    c.edx = zx16(m, times)?;
    cmp(c, c.edi, c.edx);
    c.eax = c.ebx.wrapping_add(c.ecx.wrapping_mul(8));
    if c.edi == c.edx {
        c.ecx = m.u32(OUT)?;
        set_local(c, m, 0x1c, c.ecx)?;
        set_local(c, m, 0x18, c.eax)?;
        return exact(c, m);
    }
    c.ecx = zx16(m, times.wrapping_add(2))?;
    c.ebx = m.u32(OUT)?;
    c.ecx = sub(c, c.ecx, c.edi);
    cvtsi2ss(c, 0, c.ecx)?;
    c.edi = sub(c, c.edi, c.edx);
    set_local(c, m, 0x10, low_ss(c, 0))?;
    c.edx = c.eax.wrapping_add(8);
    cvtsi2ss(c, 0, c.edi)?;
    weigh(c, m, c.ebx)?;
    set_local(c, m, 0x18, c.edx)?;
    set_local(c, m, 0x1c, c.eax)?;
    blend_between(c, m)
}
