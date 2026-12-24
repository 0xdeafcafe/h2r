//! The small predicates and vector helpers: feature-vertex marking, the
//! completeness test, the manifold's duplicate search and the normals.

use super::cpu::*;

/// Mark bit `index` in the mask at `[ptr]` unless its pair is already marked.
/// The mask is left in `ecx`; `scratch` receives the pair bit.
fn mark(m: &mut M, ptr: u32, scratch: fn(&mut runtime::CpuAbi) -> &mut u32) -> Fault {
    m.c.ecx = m.shl(m.c.ecx, 1);
    m.c.eax = 1;
    m.c.eax = m.shl(m.c.eax, m.c.ecx);
    m.c.ecx = m.r32(ptr)?;
    let pair = m.c.eax.wrapping_add(m.c.eax);
    *scratch(m.c) = pair;
    m.test(m.c.ecx & pair);
    if m.zf() {
        m.c.ecx = m.add(m.c.ecx, m.c.eax);
        m.w32(ptr, m.c.ecx)?;
    }
    Ok(())
}

/// `0x3056a0(eax = vertex feature, ebx = mask, edge)`.
pub(super) fn terminals_from_vertex(m: &mut M, _: u32) -> Step {
    m.c.ecx = m.r32(m.sp(4))?;
    m.c.eax = m.sar(m.c.eax, 4);
    m.push(m.c.ebp)?;
    m.push(m.c.esi)?;
    m.c.edx = m.c.eax;
    m.c.esi = m.c.eax;
    m.c.edx = m.shr(m.c.edx, 1);
    m.c.eax = m.shr(m.c.eax, 2);
    m.c.esi = !m.c.esi;
    m.c.edx = !m.c.edx;
    m.c.eax = !m.c.eax;
    m.c.esi = m.and(m.c.esi, 1);
    m.c.edx = m.and(m.c.edx, 1);
    m.c.eax = m.and(m.c.eax, 1);
    m.test(m.c.ecx);
    m.push(m.c.edi)?;
    if !m.zf() {
        m.c.ecx = m.c.edx.wrapping_add(m.c.eax.wrapping_mul(2));
        m.c.ecx = m.shl(m.c.ecx, 1);
        m.c.edi = 1;
        m.c.edi = m.shl(m.c.edi, m.c.ecx);
        m.c.ecx = m.r32(m.c.ebx)?;
        m.c.ebp = m.c.edi.wrapping_add(m.c.edi);
        m.test(m.c.ecx & m.c.ebp);
        if m.zf() {
            m.c.ecx = m.add(m.c.ecx, m.c.edi);
            m.w32(m.c.ebx, m.c.ecx)?;
        }
    }
    m.c.edi = m.r32(m.sp(0x10))?;
    m.cmp(m.c.edi, 1);
    if !m.zf() {
        m.c.ecx =
            m.c.esi
                .wrapping_add(m.c.eax.wrapping_mul(2))
                .wrapping_add(4);
        let arg0 = m.c.ebx;
        mark(m, arg0, |c| &mut c.ebp)?;
    }
    m.cmp(m.c.edi, 2);
    if !m.zf() {
        m.c.ecx =
            m.c.esi
                .wrapping_add(m.c.edx.wrapping_mul(2))
                .wrapping_add(8);
        let arg0 = m.c.ebx;
        mark(m, arg0, |c| &mut c.edx)?;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.ret(0)
}

/// `0x305730(eax = edge feature, edi = mask)`.
pub(super) fn terminals_from_edge(m: &mut M, _: u32) -> Step {
    m.push(m.c.esi)?;
    m.c.esi = m.c.eax;
    m.c.eax = m.sar(m.c.eax, 4);
    m.c.ecx = m.c.eax;
    m.c.edx = m.c.eax;
    m.c.ecx = m.shr(m.c.ecx, 1);
    m.c.eax = m.shr(m.c.eax, 2);
    m.c.edx = !m.c.edx;
    m.c.ecx = !m.c.ecx;
    m.c.eax = !m.c.eax;
    m.c.esi = m.and(m.c.esi, 0xf);
    m.c.edx = m.and(m.c.edx, 1);
    m.c.ecx = m.and(m.c.ecx, 1);
    m.c.eax = m.and(m.c.eax, 1);
    m.test(m.c.esi);
    if m.zf() {
        m.c.ecx = m.c.ecx.wrapping_add(m.c.eax.wrapping_mul(2));
    } else {
        m.cmp(m.c.esi, 1);
        m.c.ecx = if m.zf() {
            m.c.edx
                .wrapping_add(m.c.eax.wrapping_mul(2))
                .wrapping_add(4)
        } else {
            m.c.edx
                .wrapping_add(m.c.ecx.wrapping_mul(2))
                .wrapping_add(8)
        };
    }
    let arg0 = m.c.edi;
    mark(m, arg0, |c| &mut c.edx)?;
    m.c.esi = m.pop()?;
    m.ret(0)
}

const COMPLETE: u32 = 0x0030_5790;
const FROM_FACE_A: u32 = 0x0030_582b;
const FROM_FACE_B: u32 = 0x0030_5848;
const FROM_EDGE_A: u32 = 0x0030_5859;
const FROM_EDGE_B: u32 = 0x0030_5866;
pub(super) const COMPLETE_RESUMES: &[u32] = &[FROM_FACE_A, FROM_FACE_B, FROM_EDGE_A, FROM_EDGE_B];

/// `eax = sar(arg,4)` chosen into the local at `slot`.
fn edge_of(m: &mut M, from: u32, slot: u32) -> Fault {
    m.c.eax = m.r32(m.sp(from))?;
    m.c.eax = m.sar(m.c.eax, 4);
    m.test8(m.c.eax & 1);
    if m.zf() {
        let al = m.and(m.c.eax, 2) & 0xff;
        // `neg al; sbb eax,eax`.
        m.cmp8(0, al);
        let carry = u32::from(m.cf());
        m.c.eax = m.sub(0, carry);
        m.c.eax = m.add(m.c.eax, 2);
        m.w32(m.sp(slot), m.c.eax)
    } else {
        m.w32(m.sp(slot), 0)
    }
}

/// One contact of the completeness walk, up to its first call.
fn complete_contact(m: &mut M) -> Step {
    m.c.eax = m.c.eax & !0xffff | u32::from(m.r16(m.c.esi)?);
    m.cmp16(m.c.eax, 2);
    if !m.above() {
        m.c.eax = m.r32(m.sp(0x10))?;
        m.push(m.c.eax)?;
        m.c.eax = u32::from(m.r16(m.c.esi.wrapping_add(2))?);
        m.c.ebx = m.sp(0x28);
        return m.call(0x0030_56a0, FROM_FACE_A);
    }
    m.cmp16(m.c.eax, 5);
    if !m.above() {
        m.c.ecx = m.r32(m.sp(0x14))?;
        m.c.eax = u32::from(m.r16(m.c.esi.wrapping_add(2))?);
        m.push(m.c.ecx)?;
        m.c.ebx = m.sp(0x24);
        return m.call(0x0030_56a0, FROM_FACE_B);
    }
    m.c.eax &= 0xffff;
    m.c.edi = m.sp(0x20);
    m.call(0x0030_5730, FROM_EDGE_A)
}

fn complete_next(m: &mut M) -> Step {
    m.c.esi = m.add(m.c.esi, 6);
    m.c.ebp = m.dec(m.c.ebp);
    if !m.zf() {
        return complete_contact(m);
    }
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    complete_verdict(m)
}

/// Store whether every one of the box's terminals has a contact.
fn complete_verdict(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.sp(0x14))?;
    m.c.eax = 0x55_5555;
    m.test(m.c.eax & m.c.ecx);
    let mut incomplete = m.greater();
    if !incomplete {
        let other = m.r32(m.sp(0x18))?;
        m.test(other & m.c.eax);
        incomplete = m.greater();
    }
    let al = if incomplete { 1 } else { m.xor(0, 0) };
    m.c.eax = m.c.eax & !0xff | al;
    m.test8(m.c.eax);
    m.c.eax = m.c.eax & !0xff | u32::from(m.zf());
    m.w8(m.c.edi.wrapping_add(0x58), m.c.eax)?;
    complete_leave(m)
}

fn complete_leave(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esp = m.add(m.c.esp, 8);
    m.ret(0xc)
}

/// `0x305790(manifold, feature a, feature b)`.
pub(super) fn check_completeness(m: &mut M, pc: u32) -> Step {
    match pc {
        COMPLETE => {
            m.c.esp = m.sub(m.c.esp, 8);
            m.push(m.c.edi)?;
            m.c.edi = m.r32(m.sp(0x10))?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(0x54))?;
            m.cmp(m.c.ecx, 3);
            if m.less() {
                return complete_leave(m);
            }
            let found = m.r32(m.c.edi.wrapping_add(0x50))?;
            m.cmp(found, 4);
            if !m.less() {
                m.w8(m.c.edi.wrapping_add(0x58), 1)?;
                return complete_leave(m);
            }
            edge_of(m, 0x14, 8)?;
            edge_of(m, 0x18, 4)?;
            m.c.eax = m.xor(m.c.eax, m.c.eax);
            m.cmp(m.c.ecx, m.c.eax);
            let none = !m.greater();
            m.w32(m.sp(0x14), m.c.eax)?;
            m.w32(m.sp(0x18), m.c.eax)?;
            if none {
                return complete_verdict(m);
            }
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.c.ebp = m.r32(m.c.edi.wrapping_add(0x54))?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.edi.wrapping_add(0x20);
            complete_contact(m)
        }
        FROM_FACE_A | FROM_FACE_B => {
            m.c.esp = m.add(m.c.esp, 4);
            complete_next(m)
        }
        FROM_EDGE_A => {
            m.c.eax = u32::from(m.r16(m.c.esi.wrapping_add(2))?);
            m.c.edi = m.sp(0x24);
            m.call(0x0030_5730, FROM_EDGE_B)
        }
        _ => {
            m.c.edi = m.r32(m.sp(0x1c))?;
            complete_next(m)
        }
    }
}

/// `0x3058b0(this, out, id)`: whether the manifold holds contact `id`.
pub(super) fn find_in_manifold(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x54))?;
    m.c.eax = m.dec(m.c.eax);
    m.push(m.c.esi)?;
    m.push(m.c.edi)?;
    let mut found = 0;
    if m.c.eax >> 31 == 0 {
        m.c.edx = m.r32(m.sp(0x10))?;
        m.c.esi = m.c.esi & !0xffff | u32::from(m.r16(m.c.edx)?);
        m.c.edi = m.c.eax.wrapping_mul(3);
        m.c.ecx =
            m.c.ecx
                .wrapping_add(m.c.edi.wrapping_mul(2))
                .wrapping_add(0x22);
        loop {
            let first = m.r16(m.c.ecx.wrapping_sub(2))?;
            m.cmp16(u32::from(first), m.c.esi);
            if m.zf() {
                m.c.edi = m.c.edi & !0xffff | u32::from(m.r16(m.c.ecx)?);
                let second = m.r16(m.c.edx.wrapping_add(2))?;
                m.cmp16(m.c.edi, u32::from(second));
                if m.zf() {
                    found = 1;
                    break;
                }
            }
            m.c.eax = m.dec(m.c.eax);
            m.c.ecx = m.sub(m.c.ecx, 6);
            m.test(m.c.eax);
            if m.less() {
                break;
            }
        }
    }
    m.c.eax = m.r32(m.sp(0xc))?;
    m.c.edi = m.pop()?;
    m.w8(m.c.eax, found)?;
    m.c.esi = m.pop()?;
    m.ret(8)
}

/// `0x305900(vector, bound, mask)`: the lanes above the bound.
pub(super) fn all_above(m: &mut M, _: u32) -> Step {
    m.frame(0x10)?;
    m.c.eax = m.arg(0xc)?;
    m.c.ecx = m.r32(m.c.eax)?;
    m.c.edx = m.arg(8)?;
    m.w32(m.sp(0xc), m.c.ecx)?;
    m.load_ss(0, m.sp(0xc))?;
    m.c.ecx = m.arg(0x10)?;
    m.spread(1, 0, 0);
    m.at(0x0030_5925);
    m.load(0, m.c.edx)?;
    m.cmpltps(0x305928, 1, 0)?;
    m.c.eax = m.movmskps(1);
    m.c.eax = m.and(m.c.eax, 7);
    m.w32(m.c.ecx, m.c.eax)?;
    m.leave(0)
}

/// `0x305940(vector)`: the reciprocal square root of each of three lanes,
/// offset from zero.
pub(super) fn inverse_roots(m: &mut M, _: u32) -> Step {
    m.c.eax = m.r32(m.sp(4))?;
    for (at, load, pc) in [
        (0, 0x305944, 0x305946),
        (4, 0x305956, 0x305959),
        (8, 0x30596a, 0x30596d),
    ] {
        m.fld(
            (load, if at == 0 { 0x100 } else { 0x140 }),
            m.c.eax.wrapping_add(at),
        )?;
        m.fadd((pc, 0x005), 0x0041_36a0)?;
        m.fsqrt((pc + 6, 0x1fa))?;
        m.fdivr((pc + 8, 0x03d), 0x0045_dbc0)?;
        m.fstp(
            (pc + 14, if at == 0 { 0x118 } else { 0x158 }),
            m.c.eax.wrapping_add(at),
        )?;
    }
    m.w32(m.c.eax.wrapping_add(0xc), 0)?;
    m.ret(0)
}

/// `0x305990(result, above, below, bound)`: per lane, `above` where the
/// vector `below` exceeds the bound, else the other.
pub(super) fn select_above(m: &mut M, _: u32) -> Step {
    m.push(m.c.ebp)?;
    m.c.ebp = m.c.esp;
    m.c.eax = m.arg(0x14)?;
    m.at(0x0030_5996);
    m.load(0, m.c.eax)?;
    m.c.ecx = m.arg(0x10)?;
    m.c.eax = m.arg(8)?;
    m.at(0x0030_599f);
    m.load(2, m.c.eax)?;
    m.c.edx = m.arg(0xc)?;
    m.spread(1, 0, 0);
    m.mov(0, 1);
    m.at(0x0030_59af);
    m.load(1, m.c.ecx)?;
    m.cmpltps(0x3059b2, 0, 1)?;
    m.at(0x0030_59b6);
    m.load(1, m.c.edx)?;
    m.mov(3, 0);
    m.andnps(3, m.x(2));
    m.spread(2, 1, 0);
    m.andps(0, m.x(2));
    m.orps(0, m.x(3));
    m.c.esp = m.and(m.c.esp, !0xf);
    m.store(m.c.eax, 0)?;
    m.leave(0)
}

/// `0x3059e0(out, id, work, flip)`: the manifold normal for the feature kind.
pub(super) fn manifold_normal(m: &mut M, _: u32) -> Step {
    m.frame(0x10)?;
    m.c.eax = m.arg(0x10)?;
    m.c.edx = u32::from(m.r16(m.c.eax.wrapping_add(0x38))?);
    m.cmp(m.c.edx, 2);
    if !m.greater() {
        m.c.ecx = m.arg(0xc)?;
        m.c.edx = m.arg(8)?;
        m.c.ecx = u32::from(m.r16(m.c.ecx)?);
        m.set_x(0, 0);
        m.at(0x0030_5a01);
        m.store(m.c.edx, 0)?;
        m.fld((0x305a04, 0x140), m.c.eax.wrapping_add(0x30))?;
        m.fchs((0x305a07, 0x1e0))?;
        m.fstp(
            (0x305a09, 0x11c),
            m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(4)),
        )?;
        return m.leave(0x10);
    }
    m.cmp(m.c.edx, 5);
    if !m.greater() {
        m.fld((0x305a17, 0x140), m.c.eax.wrapping_add(0x30))?;
        m.c.edx = m.arg(0xc)?;
        m.c.eax = u32::from(m.r16(m.c.edx)?);
        m.fchs((0x305a20, 0x1e0))?;
        m.c.eax = m.add(m.c.eax, 4);
        m.fstp((0x305a25, 0x15c), m.sp(0xc))?;
        m.load_ss(0, m.sp(0xc))?;
        m.c.eax = m.shl(m.c.eax, 4);
        m.at(0x0030_5a32);
        m.load(1, m.c.eax.wrapping_add(m.c.ecx))?;
        m.c.ecx = m.arg(8)?;
        m.spread(2, 0, 0);
        m.mulps(0x305a40, 2, 1)?;
        m.at(0x0030_5a43);
        m.store(m.c.ecx, 2)?;
        return m.leave(0x10);
    }
    m.c.edx = m.arg(8)?;
    m.at(0x0030_5a4f);
    m.load(0, m.c.eax.wrapping_add(0x20))?;
    m.at(0x0030_5a53);
    m.store(m.c.edx, 0)?;
    m.leave(0x10)
}

const CONSULT: u32 = 0x0030_5a60;

/// `0x305a60(this, out, manifold)`: whether the cached normal still agrees
/// with the boxes, turning it into world space first when it is not yet.
pub(super) fn consult_normal(m: &mut M, pc: u32) -> Step {
    if pc == CONSULT {
        m.frame(8)?;
        m.push(m.c.esi)?;
        m.c.esi = m.arg(0xc)?;
        let count = m.r32(m.c.esi.wrapping_add(0x54))?;
        m.cmp(count, 2);
        m.push(m.c.edi)?;
        m.c.edi = m.c.ecx;
        if m.less() {
            m.c.eax = m.arg(8)?;
            m.w8(m.c.esi.wrapping_add(0x59), 0)?;
            m.w8(m.c.eax, 1)?;
            return consulted(m);
        }
        m.c.eax = m.c.eax & !0xff | u32::from(m.r8(m.c.esi.wrapping_add(0x59))?);
        m.test8(m.c.eax);
        if m.zf() {
            m.push(m.c.esi)?;
            m.c.eax = m.c.edi.wrapping_add(0x70);
            m.push(m.c.eax)?;
            m.c.ecx = m.c.esi.wrapping_add(0x10);
            return m.call(0x002d_a730, 0x0030_5a9c);
        }
    } else {
        m.w8(m.c.esi.wrapping_add(0x59), 1)?;
    }
    let (t, manifold) = (m.c.edi, m.c.esi);
    m.at(0x0030_5aa0);
    m.load(0, manifold.wrapping_add(0x10))?;
    m.at(0x0030_5aa4);
    m.load(2, t.wrapping_add(0x90))?;
    m.load(3, t.wrapping_add(0x80))?;
    m.spread(1, 0, 0xaa);
    m.mulps(0x305ab9, 2, 1)?;
    m.spread(1, 0, 0x55);
    m.mulps(0x305ac3, 3, 1)?;
    m.spread(1, 0, 0);
    m.load(0, t.wrapping_add(0x70))?;
    m.mulps(0x305ad1, 0, 1)?;
    m.addps(0x305ad4, 0, 3)?;
    m.addps(0x305ad7, 0, 2)?;
    m.mov(1, 0);
    m.load(0, manifold)?;
    m.mulps(0x305ae0, 0, 1)?;
    m.spread(1, 0, 0x55);
    m.mov(2, 0);
    m.addss(0x305aed, 1, 0)?;
    m.shuf(2, 0, 0xaa);
    m.c.ecx = m.sp(0xc);
    m.addss(0x305af9, 2, 1)?;
    m.store_ss(m.c.ecx, 2)?;
    m.fld((0x305b01, 0x144), m.sp(0xc))?;
    m.fcom((0x305b05, 0x01d), 0x0041_35b0, 1)?;
    m.status(5);
    let agrees = !m.pf();
    m.c.eax = m.arg(8)?;
    if agrees {
        m.c.ecx = m.c.ecx & !0xff | 1;
        m.w8(m.c.eax, m.c.ecx)?;
        return consulted(m);
    }
    m.c.ecx &= !0xff;
    m.xor(0, 0);
    m.c.edi = m.pop()?;
    m.w8(m.c.eax, m.c.ecx)?;
    m.c.esi = m.pop()?;
    m.leave(8)
}

fn consulted(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.leave(8)
}
