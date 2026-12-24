//! Dynamic firing sets and the plane projection their points use.

use runtime::{CpuAbi, Guest, TransferAbi};

use crate::behavior_math::cpu::*;

const ACTORS: u32 = 0x4f_55f0;
const SETS: u32 = 0x51_eca4;
/// Retail's smallest usable denominator, a double.
const PARALLEL: u32 = 0x45_ddb0;

/// `0x26d370(plane in ecx, direction in edx, point in esi, out t) -> al`:
/// where the line meets the plane; `ret 4`.
pub(super) fn vector_plane(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    push(c, g, c.ecx)?;
    let (normal, dir) = (c.ecx, c.edx);
    fld32(c, g, 0x26_d371, 0x142, at(dir, 8))?;
    set_low8(&mut c.eax, 1);
    fmul32(c, g, 0x26_d376, 0x049, at(normal, 8))?;
    fld32(c, g, 0x26_d379, 0x142, at(dir, 4))?;
    fmul32(c, g, 0x26_d37c, 0x049, at(normal, 4))?;
    faddp(c, 0x26_d37f, 0x6c1)?;
    fld32(c, g, 0x26_d381, 0x102, dir)?;
    fmul32(c, g, 0x26_d383, 0x009, normal)?;
    faddp(c, 0x26_d385, 0x6c1)?;
    fst32(c, g, 0x26_d387, 0x114, c.esp)?;
    fabs(c, 0x26_d38a, 0x1e1)?;
    fld64(c, g, 0x26_d38c, 0x505, PARALLEL)?;
    fxch(c, 0x26_d392, 0x1c9)?;
    fcomip(c, 0x26_d394, 0x7f1)?;
    fstp_st(c, 0x26_d396, 0x5d8, 0)?;
    if below_or_equal(c) {
        set_low8(&mut c.eax, 0);
        logic_flags(c, 0);
    } else {
        load_ss(c, 0, g.u32(at(c.esi, 8))?);
        let n = g.u32(at(c.ecx, 8))?;
        mulss(c, 0x26_d39f, 0, n)?;
        load_ss(c, 1, g.u32(at(c.esi, 4))?);
        let n = g.u32(at(c.ecx, 4))?;
        mulss(c, 0x26_d3a9, 1, n)?;
        let term = low_ss(c, 1);
        addss(c, 0x26_d3ae, 0, term)?;
        load_ss(c, 1, g.u32(c.esi)?);
        let n = g.u32(c.ecx)?;
        mulss(c, 0x26_d3b6, 1, n)?;
        let term = low_ss(c, 1);
        addss(c, 0x26_d3ba, 0, term)?;
        let d = g.u32(at(c.ecx, 0xc))?;
        subss(c, 0x26_d3be, 0, d)?;
        let denominator = g.u32(c.esp)?;
        divss(c, 0x26_d3c3, 0, denominator)?;
        c.xmm[1] = [0; 16];
        c.ecx = g.u32(at(c.esp, 8))?;
        let term = low_ss(c, 0);
        subss(c, 0x26_d3cf, 1, term)?;
        g.set_u32(c.ecx, low_ss(c, 1))?;
    }
    c.ecx = pop(c, g)?;
    Ok(g.ret(c, 4)?)
}

/// `ecx`, then `eax` = the word and bit of set `index` in the allocation map.
fn used(c: &mut CpuAbi, g: &Guest, index: u32, bits: u32, mask: &mut u32) -> Fault<bool> {
    c.ecx = index;
    c.ecx = and(c, c.ecx, 0x1f);
    *mask = 1 << c.ecx;
    c.ecx = index;
    c.ecx = sar(c, c.ecx, 5);
    let word = g.u32(at(bits, c.ecx.wrapping_mul(4)))?;
    logic_flags(c, word & *mask);
    Ok(!equal(c))
}

/// `0x26db50(object, kind) -> eax`: the datum of its set, or none; `ret 8`.
pub(super) fn find_set(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0xc))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(SETS)?;
    c.edx = or(c, c.edx, u32::MAX);
    let found = loop {
        c.edx = inc(c, c.edx);
        if negative(c) {
            break false;
        }
        c.ebx = g.u32(at(c.edi, 0x38))?;
        cmp(c, c.edx, c.ebx);
        if !less(c) {
            break false;
        }
        c.esi = g.u32(at(c.edi, 0x48))?;
        let allocated = loop {
            let mut mask = 0;
            c.eax = 1;
            let allocated = used(c, g, c.edx, c.esi, &mut mask);
            c.eax = mask;
            if allocated? {
                break true;
            }
            c.edx = inc(c, c.edx);
            cmp(c, c.edx, c.ebx);
            if !less(c) {
                break false;
            }
        };
        if !allocated {
            break false;
        }
        cmp(c, c.edx, u32::MAX);
        if equal(c) {
            break false;
        }
        c.ecx = g.u32(at(c.edi, 0x24))?;
        c.esi = g.u32(at(c.edi, 0x44))?;
        c.ecx = imul(c, c.ecx, c.edx);
        c.eax = g.u32(at(c.ecx.wrapping_add(c.esi), 4))?;
        c.ecx = add(c, c.ecx, c.esi);
        c.esi = g.u16(c.ecx)? as i16 as u32;
        c.esi <<= 16;
        c.esi = or(c, c.esi, c.edx);
        cmp(c, c.eax, c.ebp);
        if !equal(c) {
            continue;
        }
        set_low16(&mut c.eax, g.u16(at(c.esp, 0x18))?.into());
        let kind = g.u16(at(c.ecx, 2))?;
        cmp16(c, kind, c.eax as u16);
        if equal(c) {
            break true;
        }
    };
    c.edi = pop(c, g)?;
    if found {
        c.eax = c.esi;
    }
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    if !found {
        c.eax = or(c, c.eax, u32::MAX);
    }
    c.ebx = pop(c, g)?;
    Ok(g.ret(c, 8)?)
}

/// `0x26e370(object in ebx)`: clear it from every set that holds it.
pub(super) fn forget_object(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(SETS)?;
    c.eax = or(c, c.eax, u32::MAX);
    'sets: loop {
        c.eax = inc(c, c.eax);
        if negative(c) {
            break;
        }
        c.esi = g.u32(at(c.edi, 0x38))?;
        cmp(c, c.eax, c.esi);
        if !less(c) {
            break;
        }
        c.edx = g.u32(at(c.edi, 0x48))?;
        loop {
            let mut mask = 0;
            c.ebp = 1;
            let allocated = used(c, g, c.eax, c.edx, &mut mask);
            c.ebp = mask;
            if allocated? {
                break;
            }
            c.eax = inc(c, c.eax);
            cmp(c, c.eax, c.esi);
            if !less(c) {
                break 'sets;
            }
        }
        cmp(c, c.eax, u32::MAX);
        if equal(c) {
            break;
        }
        c.ecx = g.u32(at(c.edi, 0x24))?;
        c.edx = g.u32(at(c.edi, 0x44))?;
        c.ecx = imul(c, c.ecx, c.eax);
        c.ecx = add(c, c.ecx, c.edx);
        if equal(c) {
            break;
        }
        let owner = g.u32(at(c.ecx, 4))?;
        cmp(c, owner, c.ebx);
        if equal(c) {
            g.set_u32(at(c.ecx, 4), u32::MAX)?;
        }
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    Ok(g.ret(c, 0)?)
}

/// `0x26dc20(actor in eax)`: drop the actor's set, freeing it at its last
/// user.
pub(super) fn discard_set(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    if pc == 0x26_dc20 {
        c.ecx = g.u32(ACTORS)?;
        push(c, g, c.ebx)?;
        push(c, g, c.esi)?;
        c.esi = c.eax;
        c.esi = and(c, c.esi, 0xffff);
        c.esi = imul(c, c.esi, 0x888);
        push(c, g, c.edi)?;
        c.esi = add(c, c.esi, g.u32(at(c.ecx, 0x44))?);
        c.edi = g.u32(at(c.esi, 0x3f4))?;
        push(c, g, c.eax)?;
        set_low8(&mut c.ebx, 1);
        return Ok(g.call(c, 0x1e_22d0, 0x26_dc48)?);
    }
    c.edx = g.u32(SETS)?;
    c.eax = c.edi;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, 0x484);
    g.set_u32(at(c.esi, 0x3f4), u32::MAX)?;
    c.eax = add(c, c.eax, g.u32(at(c.edx, 0x44))?);
    dec_word(c, g, at(c.eax, 0xa))?;
    let users = g.u16(at(c.eax, 0xa))?;
    cmp16(c, users, 0);
    let last = equal(c);
    if last {
        c.eax = c.edi;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    if last {
        Ok(TransferAbi::jump(0x16_ba40))
    } else {
        Ok(g.ret(c, 0)?)
    }
}
