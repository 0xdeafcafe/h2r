//! The component's contact points: 72-byte records in the `hkArray` at
//! `+0x88`, and the impacts that make room for them.

use super::*;
use crate::havok_phantom_methods::Trap;
use ir::SseOp;
use runtime::TransferAbi;
use runtime::events::GuestException;

/// The impact data array and the effect location table.
const IMPACTS: u32 = 0x51ebfc;
const OBJECT_IMPACTS: u32 = 0x51ec00;
/// Entry count of `0x502138`, the impacts started this tick.
const STARTED: u32 = 0x502138;
/// The strongest contact found so far starts here.
const CEILING: u32 = 0x44aed4;

const RESERVE_EXACT: u32 = 0x2d9160;
const DELETE_IMPACT: u32 = 0x2277b0;
const RELEASE_IMPACT: u32 = 0x2266a0;
const OLDEST_IMPACT: u32 = 0x227390;

/// `comiss xmm<r>,operand`.
fn comiss(m: &mut M, pc: u32, r: usize, operand: u128) -> Fault {
    let args = [m.x(r), operand];
    let flags = ir::interp::sse_op(&mut m.c.mxcsr, SseOp::Comiss, &args)
        .map_err(|_| Trap::Exception(pc, GuestException::SimdException))? as u32;
    m.c.eflags = m.c.eflags & !0x8d5 | flags & 0x8d5;
    m.c.eflags_defined |= 0x8d5;
    Ok(())
}

/// `jbe` taken after `comiss`.
fn not_above(m: &M) -> bool {
    m.below() || m.zf()
}

/// Fill the record at EAX from the property lists at `arg2` and `arg3` and
/// the nine stacked values.
pub(super) fn contact_point(_: u32, m: &mut M) -> Step {
    m.push(m.c.ebx)?;
    m.push(m.c.ebp)?;
    m.c.ebp = m.s(0x14)?;
    m.w32(m.c.eax.wrapping_add(0x0c), m.c.edx)?;
    m.c.edx = low16(m.c.edx, m.r16(m.sp(0x2c))?);
    m.push(m.c.esi)?;
    m.c.esi = m.s(0x10)?;
    m.w16(m.c.eax, m.c.ecx)?;
    m.c.ecx = low16(m.c.ecx, m.r16(m.sp(0x2c))?);
    m.w16(m.c.eax.wrapping_add(0x12), m.c.edx)?;
    m.w32(m.c.eax.wrapping_add(4), m.c.esi)?;
    m.w32(m.c.eax.wrapping_add(8), u32::MAX)?;
    m.w16(m.c.eax.wrapping_add(0x10), m.c.ecx)?;
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(0x34))?;
    m.c.edx = m.zero();
    m.test(m.c.ecx);
    m.push(m.c.edi)?;
    let mut found = false;
    if !m.not_greater() {
        m.c.ebx = m.r32(m.c.ebp.wrapping_add(0x30))?;
        m.c.edi = m.c.ebx;
        let count = m.c.ecx;
        found = find_property(m, 0x2001, EDI, EDX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.ebx.wrapping_add(m.c.edx.wrapping_mul(8));
        m.c.edx = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.edx = m.zero();
    }
    m.cmp(m.c.esi, u32::MAX);
    m.w32(m.c.eax.wrapping_add(0x14), m.c.edx)?;
    if m.zf() {
        m.c.ecx = m.s(0x20)?;
    } else {
        m.c.ecx = m.c.esi;
        m.c.esi >>= 29;
        m.c.edx = m.or(m.c.edx, u32::MAX);
        m.c.ecx = m.and(m.c.ecx, 0xffff);
        m.cmp(m.c.esi, 3);
        let mut listed = m.zf();
        if !listed {
            m.cmp(m.c.esi, 4);
            listed = m.zf();
        }
        if listed {
            m.c.edx = m.r32(0x51_e9cc)?;
            m.c.edx = m.r32(m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(4)))?;
        }
        m.c.ecx = m.c.edx;
    }
    m.set_x(0, 0);
    m.c.esi = m.s(0x18)?;
    m.w32(m.c.eax.wrapping_add(0x38), 0)?;
    m.load_ss(0, m.sp(0x28))?;
    m.w32(m.c.eax.wrapping_add(0x18), m.c.ecx)?;
    m.c.ecx = low8(m.c.ecx, m.r8(m.sp(0x24))?);
    m.w32(m.c.eax.wrapping_add(0x3c), m.x(0) as u32)?;
    m.load_ss(0, m.sp(0x2c))?;
    m.w8(m.c.eax.wrapping_add(0x44), m.c.ecx)?;
    m.w32(m.c.eax.wrapping_add(0x40), m.x(0) as u32)?;
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x34))?;
    m.c.ecx = m.zero();
    let mut found = false;
    if m.positive(m.c.edx) {
        m.c.edi = m.r32(m.c.esi.wrapping_add(0x30))?;
        m.c.esi = m.c.edi;
        let count = m.c.edx;
        found = find_property(m, 0x2002, ESI, ECX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.edi.wrapping_add(m.c.ecx.wrapping_mul(8));
        m.c.ecx = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.ecx = m.zero();
    }
    m.w8(m.c.eax.wrapping_add(0x45), m.c.ecx)?;
    m.c.edx = m.r32(m.c.ebp.wrapping_add(0x34))?;
    m.c.ecx = m.zero();
    let mut found = false;
    if m.positive(m.c.edx) {
        m.c.edi = m.r32(m.c.ebp.wrapping_add(0x30))?;
        m.c.esi = m.c.edi;
        let count = m.c.edx;
        found = find_property(m, 0x2002, ESI, ECX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.edi.wrapping_add(m.c.ecx.wrapping_mul(8));
        m.c.ecx = m.r32(at.wrapping_add(4))?;
        m.c.edi = m.pop()?;
        m.c.esi = m.pop()?;
        m.c.ebp = m.pop()?;
        m.w8(m.c.eax.wrapping_add(0x46), m.c.ecx)?;
    } else {
        m.c.edi = m.pop()?;
        m.c.esi = m.pop()?;
        m.c.ecx = m.zero();
        m.c.ebp = m.pop()?;
        m.w8(m.c.eax.wrapping_add(0x46), m.c.ecx)?;
    }
    m.c.ebx = m.pop()?;
    m.ret(0x24)
}

/// Add a contact to the component, first dropping the weakest of a full
/// array; EAX returns its index or `-1`.
pub(super) fn add_contact_point(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d0400 => {
            m.c.eax = m.s(4)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.c.esi = m.r32(m.c.eax.wrapping_add(0x8c))?;
            m.cmp(m.c.esi, 0x1c);
            m.c.ecx = low8(m.c.ecx, m.less().into());
            m.c.ebp = m.or(m.c.ebp, u32::MAX);
            m.test8(m.c.ecx);
            m.push(m.c.edi)?;
            if !m.zf() {
                return append(m);
            }
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.edx = m.r32(OBJECTS)?;
            m.c.edx = m.r32(m.c.edx.wrapping_add(0x44))?;
            m.c.ecx = m.and(m.c.ecx, 0xffff);
            m.c.ecx = M::lea_scaled(m.c.ecx, 2);
            let kind = m.r8(m
                .c
                .edx
                .wrapping_add(m.c.ecx.wrapping_mul(4))
                .wrapping_add(3))?;
            m.c.ecx = low8(m.c.ecx, kind);
            m.c.ebx = 1;
            m.c.ebx = m.shl(m.c.ebx, m.c.ecx & 31);
            m.test8(m.c.ebx & 1);
            if m.zf() {
                return added(m);
            }
            weakest(m)?;
            m.cmp(m.c.edi, u32::MAX);
            if m.zf() {
                return added(m);
            }
            m.push(m.c.edi)?;
            m.push(m.c.eax)?;
            m.call(0x1d06c0, 0x1d04f7)
        }
        0x1d04f7 => {
            m.c.eax = m.s(0x14)?;
            append(m)
        }
        0x1d052c => {
            m.c.esp = m.add(m.c.esp, 0x0c);
            construct(m)
        }
        0x1d0578 => constructed(m),
        _ => added(m),
    }
}

/// The contact with the smallest impulse below the ceiling, into EDI.
fn weakest(m: &mut M) -> Fault {
    m.load_ss(0, CEILING)?;
    m.c.edi = m.or(m.c.edi, u32::MAX);
    m.c.ecx = m.zero();
    m.cmp(m.c.esi, 4);
    if !m.less() {
        m.c.edx = m.r32(m.c.eax.wrapping_add(0x88))?;
        m.c.ebx = m.c.edx.wrapping_add(0x30);
        m.c.eax = m.c.esi.wrapping_sub(3);
        m.c.edx = m.add(m.c.edx, 0xc0);
        loop {
            let lanes = [
                (0x1d0470, m.c.ebx, 0),
                (0x1d047b, m.c.edx.wrapping_sub(0x48), 1),
                (0x1d0489, m.c.edx, 2),
                (0x1d0495, m.c.edx.wrapping_add(0x48), 3),
            ];
            for (pc, at, offset) in lanes {
                let operand = m.r32(at)?;
                comiss(m, pc, 0, operand.into())?;
                if !not_above(m) {
                    m.load_ss(0, at)?;
                    m.c.edi = m.c.ecx.wrapping_add(offset);
                }
            }
            m.c.ecx = m.add(m.c.ecx, 4);
            m.c.ebx = m.add(m.c.ebx, 0x120);
            m.c.edx = m.add(m.c.edx, 0x120);
            m.cmp(m.c.ecx, m.c.eax);
            if !m.less() {
                break;
            }
        }
        m.c.eax = m.s(0x14)?;
    }
    m.cmp(m.c.ecx, m.c.esi);
    if m.less() {
        m.c.eax = m.r32(m.c.eax.wrapping_add(0x88))?;
        m.c.edx = M::lea_scaled(m.c.ecx, 8);
        m.c.edx =
            m.c.eax
                .wrapping_add(m.c.edx.wrapping_mul(8))
                .wrapping_add(0x30);
        loop {
            let operand = m.r32(m.c.edx)?;
            comiss(m, 0x1d04d0, 0, operand.into())?;
            if !not_above(m) {
                m.load_ss(0, m.c.edx)?;
                m.c.edi = m.c.ecx;
            }
            m.c.ecx = m.inc(m.c.ecx);
            m.c.edx = m.add(m.c.edx, 0x48);
            m.cmp(m.c.ecx, m.c.esi);
            if !m.less() {
                break;
            }
        }
        m.c.eax = m.s(0x14)?;
    }
    Ok(())
}

/// Grow the array and count the new record.
fn append(m: &mut M) -> Step {
    m.c.ebp = m.r32(m.c.eax.wrapping_add(0x8c))?;
    m.c.ebx = m.r32(m.c.eax.wrapping_add(0x8c))?;
    m.c.esi = m.c.eax.wrapping_add(0x88);
    m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
    m.c.edi = m.c.ebx.wrapping_add(1);
    m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
    m.cmp(m.c.eax, m.c.edi);
    if !m.less() {
        return construct(m);
    }
    m.c.eax = m.add(m.c.eax, m.c.eax);
    m.cmp(m.c.edi, m.c.eax);
    m.push(0x48)?;
    // `cmovge`.
    if !m.less() {
        m.c.eax = m.c.edi;
    }
    m.push(m.c.eax)?;
    m.push(m.c.esi)?;
    m.call(RESERVE_EXACT, 0x1d052c)
}

fn construct(m: &mut M) -> Step {
    m.c.edx = m.r32(m.c.esi)?;
    m.c.ecx = M::lea_scaled(m.c.ebx, 8);
    m.c.eax = m.c.edx.wrapping_add(m.c.ecx.wrapping_mul(8));
    m.test(m.c.eax);
    m.w32(m.c.esi.wrapping_add(4), m.c.edi)?;
    m.c.edi = m.s(0x30)?;
    if m.zf() {
        return constructed(m);
    }
    m.c.ecx = m.s(0x44)?;
    m.c.edx = m.s(0x40)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.s(0x40)?;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x40)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.s(0x38)?;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x38)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.s(0x48)?;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x38)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.s(0x34)?;
    m.push(m.c.edi)?;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x48)?;
    m.call(0x1cf400, 0x1d0578)
}

/// Start the effect of a contact that has one.
fn constructed(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi)?;
    m.c.eax = M::lea_scaled(m.c.ebp, 8);
    let flags = m.r8(m
        .c
        .ecx
        .wrapping_add(m.c.eax.wrapping_mul(8))
        .wrapping_add(0x44))?;
    m.test8(flags & 0x20);
    if m.zf() {
        return added(m);
    }
    m.c.edx = m.r32(m.c.edi.wrapping_add(0x34))?;
    m.c.eax = m.zero();
    let mut found = false;
    if m.positive(m.c.edx) {
        m.c.esi = m.r32(m.c.edi.wrapping_add(0x30))?;
        m.c.ecx = m.c.esi;
        let count = m.c.edx;
        found = find_property(m, 0x2002, ECX, EAX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.esi.wrapping_add(m.c.eax.wrapping_mul(8));
        m.c.eax = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.eax = m.zero();
    }
    m.c.ecx = m.s(0x14)?;
    m.c.esi = m.r32(m.c.ecx.wrapping_add(0x70))?;
    m.c.edx = M::lea_scaled(m.c.eax, 2);
    m.push(m.c.ecx)?;
    m.c.edx = m.shl(m.c.edx, 5);
    m.push(m.c.eax)?;
    m.c.edx = m.add(m.c.edx, m.c.esi);
    m.push(m.c.edx)?;
    m.call(0x1d87b0, 0x1d05bc)
}

fn added(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.eax = m.c.ebp;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.ret(0x34)
}

/// Find the contact matching both property lists and the key at `[arg1]`,
/// and tail into the removal by index.
pub(super) fn remove_contact_point(_: u32, m: &mut M) -> Step {
    m.push(m.c.ecx)?;
    m.push(m.c.ebx)?;
    m.push(m.c.ebp)?;
    m.c.ebx = m.c.eax;
    m.push(m.c.esi)?;
    m.c.esi = m.r32(m.c.ebx.wrapping_add(0x34))?;
    m.c.eax = m.zero();
    m.test(m.c.esi);
    m.push(m.c.edi)?;
    m.c.edi = m.c.ecx;
    let mut found = false;
    if !m.not_greater() {
        m.c.edx = m.r32(m.c.ebx.wrapping_add(0x30))?;
        m.c.ecx = m.c.edx;
        let count = m.c.esi;
        found = find_property(m, 0x2001, ECX, EAX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.edx.wrapping_add(m.c.eax.wrapping_mul(8));
        m.c.ebp = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.ebp = m.zero();
    }
    m.c.edx = m.r32(m.c.edi.wrapping_add(0x34))?;
    m.c.eax = m.zero();
    let mut found = false;
    if m.positive(m.c.edx) {
        m.c.edi = m.r32(m.c.edi.wrapping_add(0x30))?;
        m.c.ecx = m.c.edi;
        let count = m.c.edx;
        found = find_property(m, 0x2002, ECX, EAX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.edi.wrapping_add(m.c.eax.wrapping_mul(8));
        m.c.eax = m.r32(at.wrapping_add(4))?;
        m.set_s(0x10, m.c.eax)?;
    } else {
        m.set_s(0x10, 0)?;
    }
    m.c.eax = m.zero();
    let mut found = false;
    if m.positive(m.c.esi) {
        m.c.edx = m.r32(m.c.ebx.wrapping_add(0x30))?;
        m.c.ecx = m.c.edx;
        let count = m.c.esi;
        found = find_property(m, 0x2002, ECX, EAX, |_| Ok(count))?;
    }
    if found {
        let at = m.c.edx.wrapping_add(m.c.eax.wrapping_mul(8));
        m.c.ebx = m.r32(at.wrapping_add(4))?;
    } else {
        m.c.ebx = m.zero();
    }
    m.c.eax = m.s(0x18)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x8c))?;
    m.c.ecx = m.zero();
    if m.positive(m.c.edx) {
        m.c.esi = m.s(0x1c)?;
        m.c.esi = low16(m.c.esi, m.r16(m.c.esi)?);
        m.c.eax = m.r32(m.c.eax.wrapping_add(0x88))?;
        loop {
            if matches(m)? {
                m.c.edi = m.pop()?;
                m.c.esi = m.pop()?;
                m.c.ebp = m.pop()?;
                m.c.ebx = m.pop()?;
                m.c.esp = m.add(m.c.esp, 4);
                m.set_s(8, m.c.ecx)?;
                return Ok(TransferAbi::jump(0x1d06c0));
            }
            m.c.ecx = m.inc(m.c.ecx);
            m.c.eax = m.add(m.c.eax, 0x48);
            m.cmp(m.c.ecx, m.c.edx);
            if !m.less() {
                break;
            }
        }
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(8)
}

/// Whether the record at EAX has the key SI, the owner EBP and both
/// property values.
fn matches(m: &mut M) -> Fault<bool> {
    let key = m.r16(m.c.eax)?;
    m.cmp16(key, m.c.esi);
    if !m.zf() {
        return Ok(false);
    }
    let owner = m.r32(m.c.eax.wrapping_add(0x14))?;
    m.cmp(owner, m.c.ebp);
    if !m.zf() {
        return Ok(false);
    }
    m.c.edi = m.r8s(m.c.eax.wrapping_add(0x45))?;
    let first = m.s(0x10)?;
    m.cmp(first, m.c.edi);
    if !m.zf() {
        return Ok(false);
    }
    m.c.edi = m.r8s(m.c.eax.wrapping_add(0x46))?;
    m.cmp(m.c.ebx, m.c.edi);
    Ok(m.zf())
}

/// Delete the contact at `arg1`, moving the last record into its place.
pub(super) fn remove_contact_point_at(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d06c0 => {
            m.c.eax = m.s(4)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.c.ebp = m.s(0x10)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.r32(m.c.eax.wrapping_add(0x88))?;
            m.c.ebp = M::lea_scaled(m.c.ebp, 8);
            m.c.ebp = m.shl(m.c.ebp, 3);
            let record = m.c.edi.wrapping_add(m.c.ebp);
            m.c.ebx = low8(m.c.ebx, m.r8(record.wrapping_add(0x44))?);
            m.c.edx = m.r8s(record.wrapping_add(0x45))?;
            m.c.esi = m.r32(record.wrapping_add(8))?;
            m.c.edi = m.add(m.c.edi, m.c.ebp);
            m.c.ebx = low8(m.c.ebx, (m.c.ebx & 0xff) >> 5 & 1);
            m.cmp(m.c.esi, u32::MAX);
            m.set_s(0x18, m.c.edx)?;
            if m.zf() {
                return drop_record(m);
            }
            m.c.ecx = m.r32(IMPACTS)?;
            m.c.edx = m.r32(m.c.ecx.wrapping_add(0x44))?;
            m.c.eax = m.c.esi;
            m.c.eax = m.and(m.c.eax, 0xffff);
            m.c.eax = M::lea_scaled(m.c.eax, 4);
            m.c.eax = m.shl(m.c.eax, 5);
            m.c.eax = m.add(m.c.eax, m.c.edx);
            m.call(DELETE_IMPACT, 0x1d0714)
        }
        0x1d0714 => {
            m.c.edx = m.s(0x18)?;
            m.c.eax = m.s(0x14)?;
            m.w32(m.c.edi.wrapping_add(8), u32::MAX)?;
            drop_record(m)
        }
        _ => m.ret(8),
    }
}

fn drop_record(m: &mut M) -> Step {
    m.c.esi = m.r32(m.c.eax.wrapping_add(0x8c))?;
    m.c.edi = m.r32(m.c.eax.wrapping_add(0x88))?;
    m.c.esi = m.dec(m.c.esi);
    m.c.ecx = m.c.esi;
    m.c.ecx = M::lea_scaled(m.c.ecx, 8);
    m.w32(m.c.eax.wrapping_add(0x8c), m.c.esi)?;
    m.c.esi = m.c.edi.wrapping_add(m.c.ecx.wrapping_mul(8));
    m.c.edi = m.add(m.c.edi, m.c.ebp);
    m.c.ecx = 0x12;
    // `rep movsd`, in the direction DF gives.
    let step = if m.c.eflags & 0x400 != 0 {
        4u32.wrapping_neg()
    } else {
        4
    };
    while m.c.ecx != 0 {
        let value = m.r32(m.c.esi)?;
        m.w32(m.c.edi, value)?;
        m.c.esi = m.c.esi.wrapping_add(step);
        m.c.edi = m.c.edi.wrapping_add(step);
        m.c.ecx -= 1;
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.test8(m.c.ebx);
    m.c.ebx = m.pop()?;
    if m.zf() {
        return m.ret(8);
    }
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x70))?;
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.c.edx = M::lea_scaled(m.c.edx, 2);
    m.c.edx = m.shl(m.c.edx, 5);
    m.c.edx = m.add(m.c.edx, m.c.ecx);
    m.push(m.c.edx)?;
    m.call(0x1d87b0, 0x1d0762)
}

/// Pass every contact of each shape key on to `0x1cf520`.
pub(super) fn process_contact_point(pc: u32, m: &mut M) -> Step {
    if pc == 0x1d0770 {
        m.c.esp = m.sub(m.c.esp, 0x10);
        m.c.eax = m.r32(m.c.esi.wrapping_add(0x0c))?;
        m.c.eax = m.r32(m.c.eax)?;
        m.c.ecx = m.r32(m.c.eax.wrapping_add(4))?;
        m.push(m.c.ebx)?;
        m.c.ebx = m.zero();
        m.cmp(m.c.ecx, m.c.ebx);
        m.push(m.c.ebp)?;
        m.c.ebp = m.s(0x1c)?;
        m.set_s(0x0c, m.c.ebx)?;
        if m.not_greater() {
            return processed(m);
        }
        m.set_s(0x1c, m.c.ebx)?;
        m.push(m.c.edi)?;
        return contacts_of_key(m);
    }
    if next_contact(m)? {
        return matching_contact(m);
    }
    keys_done(m)
}

/// The outer loop's head.
fn contacts_of_key(m: &mut M) -> Step {
    loop {
        m.c.edi = m.r32(m.c.eax)?;
        m.c.ecx = m.s(0x20)?;
        m.c.eax = m.r32(m.c.ebp.wrapping_add(0x8c))?;
        m.c.edi = m.add(m.c.edi, m.c.ecx);
        m.cmp(m.c.eax, m.c.ebx);
        m.set_s(0x0c, m.c.ebx)?;
        if !m.not_greater() {
            return matching_contact(m);
        }
        if !next_key(m)? {
            break;
        }
    }
    m.c.edi = m.pop()?;
    processed(m)
}

/// The inner loop from the record at `[ebp+88h]+ebx`, up to its next call.
fn matching_contact(m: &mut M) -> Step {
    loop {
        if wanted(m)? {
            m.c.eax = m.s(0x2c)?;
            m.push(m.c.eax)?;
            m.c.eax = m.s(0x1c)?;
            m.set_s(0x18, m.c.edx)?;
            m.c.edx = m.s(0x28)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.r32(m.c.esi)?;
            m.push(0)?;
            return m.call(0x1cf520, 0x1d0822);
        }
        if !next_contact(m)? {
            return keys_done(m);
        }
    }
}

/// After a key's last contact: the next key, or the epilogue.
fn keys_done(m: &mut M) -> Step {
    m.c.ebx = m.zero();
    if next_key(m)? {
        return contacts_of_key(m);
    }
    m.c.edi = m.pop()?;
    processed(m)
}

fn next_contact(m: &mut M) -> Fault<bool> {
    m.c.eax = m.s(0x0c)?;
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(0x8c))?;
    m.c.eax = m.inc(m.c.eax);
    m.c.ebx = m.add(m.c.ebx, 0x48);
    m.cmp(m.c.eax, m.c.ecx);
    m.set_s(0x0c, m.c.eax)?;
    Ok(m.less())
}

fn next_key(m: &mut M) -> Fault<bool> {
    m.c.edx = m.r32(m.c.esi.wrapping_add(0x0c))?;
    m.c.ecx = m.s(0x10)?;
    m.c.edi = m.s(0x20)?;
    m.c.eax = m.r32(m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(4))?;
    m.c.ecx = m.inc(m.c.ecx);
    m.c.edi = m.add(m.c.edi, 0x30);
    m.cmp(m.c.ecx, m.c.edx);
    m.set_s(0x10, m.c.ecx)?;
    m.set_s(0x20, m.c.edi)?;
    Ok(m.less())
}

/// Whether the record matches the key's shape; EDX is left the body's owner.
fn wanted(m: &mut M) -> Fault<bool> {
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(0x88))?;
    m.c.edx = low16(m.c.edx, m.r16(m.c.ecx.wrapping_add(m.c.ebx))?);
    m.c.ecx = m.add(m.c.ecx, m.c.ebx);
    let key = m.r16(m.c.edi.wrapping_add(0x20))?;
    m.cmp16(m.c.edx, key);
    if !m.zf() {
        return Ok(false);
    }
    m.c.eax = m.s(0x28)?;
    let owner = m.r32(m.c.ecx.wrapping_add(0x14))?;
    m.cmp(owner, m.c.eax);
    if !m.zf() {
        return Ok(false);
    }
    m.c.edx = m.r8s(m.c.ecx.wrapping_add(0x45))?;
    let first = m.s(0x2c)?;
    m.cmp(first, m.c.edx);
    if !m.zf() {
        return Ok(false);
    }
    m.c.eax = m.r8s(m.c.ecx.wrapping_add(0x46))?;
    let second = m.s(0x30)?;
    m.cmp(second, m.c.eax);
    if !m.zf() {
        return Ok(false);
    }
    m.c.edx = m.r32(m.c.esi.wrapping_add(4))?;
    let kind = m.r32(m.c.edx.wrapping_add(0x18))?;
    m.cmp(kind, 1);
    if !m.zf() {
        return Ok(false);
    }
    m.c.eax = m.r32(m.c.edx.wrapping_add(0x20))?;
    m.test(m.c.eax);
    if m.zf() {
        return Ok(false);
    }
    let body = m.r32(m.c.esi.wrapping_add(0x10))?;
    m.cmp(m.c.eax, body);
    m.c.eax = low8(m.c.eax, (!m.zf()).into());
    m.test8(m.c.eax);
    m.w8(m.sp(0x18), m.c.eax)?;
    if m.zf() {
        m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
        m.c.edx = m.r32(m.c.eax)?;
    } else {
        m.c.edx = m.r32(m.c.edx)?;
    }
    Ok(true)
}

fn processed(m: &mut M) -> Step {
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.c.esp = m.add(m.c.esp, 0x10);
    m.ret(0x14)
}

/// Whether the object at `arg0` may start an impact of strength XMM0,
/// releasing a weaker one when the pools are full. ECX is its body index.
pub(super) fn make_space_for_impact(pc: u32, m: &mut M) -> Step {
    match pc {
        0x1d5500 => {
            m.push(m.c.ecx)?;
            m.c.eax = m.or(m.c.eax, u32::MAX);
            m.push(m.c.ebx)?;
            m.c.edx = low8(m.c.edx, m.zero());
            m.cmp(m.c.ecx, u32::MAX);
            m.push(m.c.esi)?;
            m.set_s(8, m.c.eax)?;
            if !m.zf() {
                m.c.esi = m.s(0x10)?;
                m.c.esi = m.r32(m.c.esi.wrapping_add(0x70))?;
                m.c.ecx = M::lea_scaled(m.c.ecx, 2);
                m.c.ecx = m.shl(m.c.ecx, 5);
                let flags = m.r8(m.c.ecx.wrapping_add(m.c.esi).wrapping_add(0x45))?;
                m.test8(flags & 1);
                if m.zf() {
                    m.c.esi = m.pop()?;
                    m.c.eax = low8(m.c.eax, m.c.edx);
                    m.c.ebx = m.pop()?;
                    m.c.ecx = m.pop()?;
                    return m.ret(4);
                }
            }
            if !object_limit(m)? {
                return refused(m);
            }
            m.cmp(m.c.eax, u32::MAX);
            if !m.zf() {
                return release_own(m);
            }
            m.c.edi = m.r32(IMPACTS)?;
            let live = m.r32(m.c.edi.wrapping_add(0x3c))?;
            m.cmp(live, m.c.esi);
            if !m.zf() {
                return room(m);
            }
            m.call(OLDEST_IMPACT, 0x1d5609)
        }
        0x1d5609 => {
            m.cmp(m.c.eax, u32::MAX);
            if m.zf() {
                return room(m);
            }
            m.c.edx = m.r32(m.c.edi.wrapping_add(0x44))?;
            m.c.ecx = m.c.eax;
            m.c.ecx = m.and(m.c.ecx, 0xffff);
            m.c.ecx = M::lea_scaled(m.c.ecx, 4);
            m.c.ecx = m.shl(m.c.ecx, 5);
            let at = m.c.ecx.wrapping_add(m.c.edx).wrapping_add(4);
            m.load_ss(1, at)?;
            comiss(m, 0x1d5625, 1, m.x(0))?;
            if not_above(m) {
                return room(m);
            }
            m.push(m.c.eax)?;
            m.call(RELEASE_IMPACT, 0x1d5630)
        }
        0x1d5630 => {
            m.c.eax = m.r32(STARTED)?;
            m.test(m.c.eax);
            if m.not_greater() {
                m.w32(STARTED, u32::MAX)?;
            } else {
                m.c.eax = m.dec(m.c.eax);
                m.w32(STARTED, m.c.eax)?;
            }
            room(m)
        }
        _ => room(m),
    }
}

/// Count the object's fifteen impacts, keeping the last one stronger than
/// XMM0 in the local; false when it is full and none is.
fn object_limit(m: &mut M) -> Fault<bool> {
    m.c.edx = m.s(0x10)?;
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x20))?;
    m.cmp(m.c.edx, u32::MAX);
    m.push(m.c.edi)?;
    if !m.zf() {
        m.c.ecx = m.r32(OBJECT_IMPACTS)?;
        m.c.ebx = m.r32(m.c.ecx.wrapping_add(0x44))?;
        m.c.esi = m.c.edx;
        m.c.esi = m.and(m.c.esi, 0xffff);
        m.c.ecx = m.c.esi;
        m.c.ecx = m.shl(m.c.ecx, 6);
        m.push(m.c.ebp)?;
        m.c.ebp = m.r16s(m.c.ecx.wrapping_add(m.c.ebx).wrapping_add(2))?;
        m.cmp(m.c.ebp, 0x0f);
        if m.zf() {
            m.c.edi = m.zero();
            loop {
                m.cmp(m.c.edi, m.c.ebp);
                if !m.less() {
                    break;
                }
                m.c.eax = m.c.esi;
                m.c.eax = m.shl(m.c.eax, 4);
                m.c.eax = m.add(m.c.eax, m.c.edi);
                let at =
                    m.c.ebx
                        .wrapping_add(m.c.eax.wrapping_mul(4))
                        .wrapping_add(4);
                m.c.ecx = m.r32(at)?;
                m.c.eax = m.r32(IMPACTS)?;
                m.c.eax = m.r32(m.c.eax.wrapping_add(0x44))?;
                m.c.ecx = m.and(m.c.ecx, 0xffff);
                m.c.ecx = M::lea_scaled(m.c.ecx, 4);
                m.c.ecx = m.shl(m.c.ecx, 5);
                let at = m.c.ecx.wrapping_add(m.c.eax).wrapping_add(4);
                m.load_ss(1, at)?;
                comiss(m, 0x1d5589, 1, m.x(0))?;
                if not_above(m) {
                    m.c.eax = m.s(0x10)?;
                } else {
                    m.c.eax = m.c.edi;
                    m.set_s(0x10, m.c.eax)?;
                }
                m.c.edi = m.inc(m.c.edi);
            }
        }
        m.c.ebp = m.pop()?;
    }
    m.cmp(m.c.edx, u32::MAX);
    m.c.esi = 0x20;
    if !m.zf() {
        m.c.edi = m.r32(OBJECT_IMPACTS)?;
        m.c.edi = m.r32(m.c.edi.wrapping_add(0x44))?;
        m.c.ecx = m.c.edx;
        m.c.ecx = m.and(m.c.ecx, 0xffff);
        m.c.ecx = m.shl(m.c.ecx, 6);
        m.c.ecx = m.r16s(m.c.ecx.wrapping_add(m.c.edi).wrapping_add(2))?;
        m.cmp(m.c.ecx, 0x0f);
        if !m.less() {
            m.cmp(m.c.eax, u32::MAX);
            return Ok(!m.zf());
        }
    }
    Ok(true)
}

/// Release the object's own impact found to be stronger.
fn release_own(m: &mut M) -> Step {
    m.c.edx = m.and(m.c.edx, 0xffff);
    m.c.edx = m.shl(m.c.edx, 4);
    m.c.edx = m.add(m.c.edx, m.c.eax);
    m.c.eax = m.r32(OBJECT_IMPACTS)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x44))?;
    let at =
        m.c.ecx
            .wrapping_add(m.c.edx.wrapping_mul(4))
            .wrapping_add(4);
    m.c.edx = m.r32(at)?;
    m.push(m.c.edx)?;
    m.call(RELEASE_IMPACT, 0x1d55f7)
}

fn refused(m: &mut M) -> Step {
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.eax = low8(m.c.eax, m.zero());
    m.c.ebx = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(4)
}

/// Accept when both the global pool and the object still have room.
fn room(m: &mut M) -> Step {
    m.c.eax = m.r32(IMPACTS)?;
    let live = m.r32(m.c.eax.wrapping_add(0x3c))?;
    m.cmp(live, m.c.esi);
    if !m.less() {
        return refused(m);
    }
    m.c.ecx = m.s(0x14)?;
    m.c.eax = m.r32(m.c.ecx.wrapping_add(0x20))?;
    m.cmp(m.c.eax, u32::MAX);
    if !m.zf() {
        m.c.edx = m.r32(OBJECT_IMPACTS)?;
        m.c.ecx = m.r32(m.c.edx.wrapping_add(0x44))?;
        m.c.eax = m.and(m.c.eax, 0xffff);
        m.c.eax = m.shl(m.c.eax, 6);
        m.c.eax = m.r16s(m.c.eax.wrapping_add(m.c.ecx).wrapping_add(2))?;
        m.cmp(m.c.eax, 0x0f);
        if !m.less() {
            return refused(m);
        }
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.eax = low8(m.c.eax, 1);
    m.c.ebx = m.pop()?;
    m.c.ecx = m.pop()?;
    m.ret(4)
}
