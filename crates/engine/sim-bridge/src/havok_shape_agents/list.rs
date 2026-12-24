//! The list agent: one child agent per shape of a list, queried in turn and
//! recreated as the collision filter changes.

use super::cpu::{M, Step};
use super::families::restore;

/// The agent standing for a filtered-out child.
const NULL_AGENT: u32 = 0x0030_1a40;
/// `hkArray`'s reserve.
const RESERVE: u32 = 0x002d_9160;
const VTABLE: u32 = 0x0041_2c08;
/// The dispatcher's table of agent constructors, by the two shape types.
const CONSTRUCTORS: u32 = 0x18c;

/// Clean up each child, then delete this agent.
pub(super) fn cleanup<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.c.edi = m.c.ecx;
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.esi = m.xor(m.c.esi, m.c.esi);
            m.test(m.c.eax);
            if m.less_or_equal() {
                delete::<E>(m)
            } else {
                clean_child::<E>(m)
            }
        }
        0x1b => {
            m.c.eax = m.r32(m.c.edi.wrapping_add(0x10))?;
            m.c.esi = m.inc(m.c.esi);
            m.cmp(m.c.esi, m.c.eax);
            if m.less() {
                clean_child::<E>(m)
            } else {
                delete::<E>(m)
            }
        }
        _ => {
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.ret(0)
        }
    }
}

fn clean_child<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi.wrapping_add(0x0c))?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(m.c.esi.wrapping_mul(4)))?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.call_at(m.c.edx.wrapping_add(0x14), E + 0x1b)
}

fn delete<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.edi)?;
    m.push(1)?;
    m.c.ecx = m.c.edi;
    m.call_at(m.c.eax, E + 0x2b)
}

/// Run each child's query at `SLOT`, with `ARGS` words after the pair.
pub(super) fn query<const E: u32, const SLOT: u32, const ARGS: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.sub_esp(0x10);
        m.c.eax = m.s(0x14)?;
        m.push(m.c.ebx)?;
        m.c.ebx = m.r32(m.c.ecx.wrapping_add(0x10))?;
        m.push(m.c.ebp)?;
        m.c.ebp = m.r32(m.c.eax)?;
        m.push(m.c.esi)?;
        m.set_s(0x18, m.c.eax)?;
        m.c.eax = m.r32(m.c.eax.wrapping_add(8))?;
        m.c.esi = m.xor(m.c.esi, m.c.esi);
        m.test(m.c.ebx);
        m.push(m.c.edi)?;
        m.c.edi = m.r32(m.c.ecx.wrapping_add(0x0c))?;
        m.set_s(0x18, m.c.eax)?;
        if !m.less_or_equal() {
            return one::<E, SLOT, ARGS>(m);
        }
    } else {
        m.c.edi = m.add(m.c.edi, 4);
        m.c.esi = m.inc(m.c.esi);
        m.cmp(m.c.esi, m.c.ebx);
        if m.less() {
            return one::<E, SLOT, ARGS>(m);
        }
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.add_esp(0x10);
    m.ret(4 * ARGS + 4)
}

fn one<const E: u32, const SLOT: u32, const ARGS: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(0x0c))?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(8)))?;
    m.set_s(0x10, m.c.edx)?;
    let from = 0x24 + 4 * ARGS;
    let index = 0x14 + 4 * (ARGS - 1);
    for _ in 1..ARGS {
        m.c.edx = m.s(from)?;
        m.push(m.c.edx)?;
    }
    m.c.edx = m.s(from)?;
    m.set_s(index, m.c.esi)?;
    m.c.ecx = m.r32(m.c.edi)?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.push(m.c.edx)?;
    m.c.edx = m.sp(index);
    m.push(m.c.edx)?;
    let resume = E + if ARGS == 4 { 0x52 } else { 0x4d };
    m.call_at(m.c.eax.wrapping_add(SLOT), resume)
}

/// `getPenetrations`: stop once the collector at `[edi]` has its hit.
pub(super) fn penetrations<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.sub_esp(0x10);
        m.c.eax = m.s(0x14)?;
        m.push(m.c.ebx)?;
        m.push(m.c.ebp)?;
        m.c.ebp = m.r32(m.c.eax)?;
        m.set_s(0x14, m.c.eax)?;
        m.c.eax = m.r32(m.c.eax.wrapping_add(8))?;
        m.c.ebx = m.c.ecx;
        m.set_s(0x10, m.c.eax)?;
        m.c.eax = m.r32(m.c.ebx.wrapping_add(0x10))?;
        m.push(m.c.esi)?;
        m.c.esi = m.xor(m.c.esi, m.c.esi);
        m.test(m.c.eax);
        if !m.less_or_equal() {
            m.push(m.c.edi)?;
            m.c.edi = m.s(0x30)?;
            return penetrate::<E>(m);
        }
    } else {
        let done = m.r8(m.c.edi.wrapping_add(4))?;
        m.c.eax = m.c.eax & !0xff | u32::from(done);
        m.test8(done);
        if m.zf() {
            m.c.eax = m.r32(m.c.ebx.wrapping_add(0x10))?;
            m.c.esi = m.inc(m.c.esi);
            m.cmp(m.c.esi, m.c.eax);
            if m.less() {
                return penetrate::<E>(m);
            }
        }
        m.c.edi = m.pop()?;
    }
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    m.add_esp(0x10);
    m.ret(0x10)
}

fn penetrate<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(0x0c))?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(8)))?;
    m.c.eax = m.r32(m.c.ebx.wrapping_add(0x0c))?;
    m.set_s(0x10, m.c.edx)?;
    m.set_s(0x14, m.c.esi)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(m.c.esi.wrapping_mul(4)))?;
    m.c.eax = m.s(0x2c)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.edi)?;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x30)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x1c);
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(4), E + 0x50)
}

/// `updateShapeCollectionFilter`: make agents for the children the filter now
/// lets through and drop the ones it no longer does.
pub(super) fn update_filter<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.sub_esp(0x1c);
            m.c.edx = m.s(0x20)?;
            m.c.eax = m.r32(m.c.edx)?;
            m.push(m.c.ebx)?;
            m.c.ebx = m.c.ecx;
            m.c.ecx = m.r32(m.c.edx.wrapping_add(8))?;
            m.set_s(0x18, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x10))?;
            m.push(m.c.esi)?;
            m.c.esi = m.xor(m.c.esi, m.c.esi);
            m.test(m.c.ecx);
            m.set_s(0x0c, m.c.eax)?;
            m.set_s(0x20, m.c.edx)?;
            m.set_s(8, m.c.esi)?;
            if m.less_or_equal() {
                return filtered(m);
            }
            m.push(m.c.ebp)?;
            m.c.ebp = m.s(0x34)?;
            m.push(m.c.edi)?;
            consider::<E>(m)
        }
        // The filter's answer.
        0x63 => {
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                m.c.eax = m.r32(m.c.ebx.wrapping_add(0x0c))?;
                m.c.edi = m.r32(m.c.eax.wrapping_add(m.c.esi.wrapping_mul(4)))?;
                return m.call(NULL_AGENT, E + 0xe9);
            }
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.edi = m.r32(m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(4)))?;
            m.call(NULL_AGENT, E + 0x73)
        }
        0x73 => {
            m.cmp(m.c.edi, m.c.eax);
            if !m.zf() {
                m.c.ecx = m.s(0x34)?;
                m.c.eax = m.r32(m.c.edi)?;
                m.push(m.c.ebp)?;
                m.push(m.c.ecx)?;
                m.c.edx = m.sp(0x24);
                m.push(m.c.edx)?;
                m.c.ecx = m.c.edi;
                return m.call_at(m.c.eax.wrapping_add(0x1c), E + 0xdc);
            }
            m.c.ecx = m.s(0x1c)?;
            m.c.edx = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.c.edi = m.r32(m.c.ebp)?;
            m.set_s(0x18, m.c.edx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x8a)
        }
        0x8a => {
            m.c.ecx = m.s(0x34)?;
            m.c.ecx = m.r32(m.c.ecx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.esi = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x97)
        }
        0x97 => {
            m.c.ecx = m.s(0x34)?;
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            let entry = m.c.edi.wrapping_add(m.c.esi.wrapping_mul(4));
            m.c.esi = m.r32(entry.wrapping_add(CONSTRUCTORS))?;
            m.c.eax = m.s(0x10)?;
            m.c.edi = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.eax = m.shl(m.c.eax, 2);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            m.c.eax = m.s(0x18)?;
            m.push(m.c.eax)?;
            m.push(m.c.ebp)?;
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x28);
            m.push(m.c.edx)?;
            m.call(m.c.esi, E + 0xc1)
        }
        0xc1 => {
            m.c.esi = m.s(0x20)?;
            m.add_esp(0x10);
            keep::<E>(m)
        }
        0xdc => next::<E>(m),
        // A filtered-out child: clean up the agent it had.
        0xe9 => {
            m.cmp(m.c.edi, m.c.eax);
            if m.zf() {
                return next::<E>(m);
            }
            m.c.edx = m.r32(m.c.edi)?;
            m.c.ecx = m.c.edi;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0xf4)
        }
        0xf4 => {
            m.c.edi = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            m.c.eax = m.c.esi.wrapping_mul(4);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            m.call(NULL_AGENT, E + 0x105)
        }
        _ => keep::<E>(m),
    }
}

/// Ask the filter at `[ebp+4]` about child `esi`. The first child arrives
/// with `eax` and `edx` already holding the pair's words.
fn consider<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x0c))?;
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(8)))?;
    m.push(m.c.esi)?;
    m.push(m.c.eax)?;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x40)?;
    m.push(m.c.edx)?;
    m.set_s(0x2c, m.c.ecx)?;
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(4))?;
    m.push(m.c.ebp)?;
    m.c.eax = m.sp(0x4c);
    m.set_s(0x34, m.c.esi)?;
    m.c.edi = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edi, E + 0x63)
}

fn keep<const E: u32>(m: &mut M) -> Step {
    m.w32(m.c.edi, m.c.eax)?;
    next::<E>(m)
}

fn next<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.r32(m.c.ebx.wrapping_add(0x10))?;
    m.c.esi = m.inc(m.c.esi);
    m.cmp(m.c.esi, m.c.eax);
    m.set_s(0x10, m.c.esi)?;
    if m.less() {
        m.c.eax = m.s(0x14)?;
        m.c.edx = m.s(0x30)?;
        return consider::<E>(m);
    }
    m.c.edi = m.pop()?;
    m.c.ebp = m.pop()?;
    filtered(m)
}

fn filtered(m: &mut M) -> Step {
    m.c.esi = m.pop()?;
    m.c.ebx = m.pop()?;
    m.add_esp(0x1c);
    m.ret(0x0c)
}

/// `0x2edd00(this, pair, filter, dispatcher)`: an agent per child of the
/// list shape that the filter lets through.
pub(super) fn construct<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.seh(0x0037_48b3)?;
            m.sub_esp(0x1c);
            m.c.eax = m.s(0x38)?;
            m.push(m.c.ebx)?;
            m.push(m.c.ebp)?;
            m.c.ebp = m.c.ecx;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.set_s(0x10, m.c.ebp)?;
            m.w32(m.c.ebp.wrapping_add(8), m.c.eax)?;
            m.c.ebx = m.c.ebp.wrapping_add(0x0c);
            m.c.eax = m.xor(m.c.eax, m.c.eax);
            m.w32(m.c.ebp, VTABLE)?;
            m.c.ecx = m.c.ebx.wrapping_add(0x0c);
            m.set_s(0x34, m.c.eax)?;
            m.w32(m.c.ebx, m.c.ecx)?;
            m.w32(m.c.ebx.wrapping_add(4), m.c.eax)?;
            m.w32(m.c.ebx.wrapping_add(8), 0x8000_0004)?;
            m.c.eax = m.s(0x3c)?;
            m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.esi = m.r32(m.c.eax)?;
            m.set_s(0x28, m.c.eax)?;
            m.set_s(0x24, m.c.edx)?;
            m.c.eax = m.r32(m.c.esi)?;
            m.c.ecx = m.c.esi;
            m.w8(m.sp(0x34), 1)?;
            m.set_s(0x18, m.c.esi)?;
            m.call_at(m.c.eax.wrapping_add(0x28), E + 0x69)
        }
        0x69 => {
            m.c.edi = m.c.eax;
            m.c.eax = m.r32(m.c.ebx.wrapping_add(8))?;
            m.c.eax = m.and(m.c.eax, 0x7fff_ffff);
            m.cmp(m.c.eax, m.c.edi);
            if m.less() {
                m.c.eax = m.add(m.c.eax, m.c.eax);
                m.cmp(m.c.edi, m.c.eax);
                if !m.less() {
                    m.c.eax = m.c.edi;
                }
                m.push(4)?;
                m.push(m.c.eax)?;
                m.push(m.c.ebx)?;
                return m.call(RESERVE, E + 0x88);
            }
            sized::<E>(m)
        }
        0x88 => {
            m.add_esp(0x0c);
            sized::<E>(m)
        }
        // The filter's answer for child `edi`.
        0xc7 => {
            m.cmp8(m.r8(m.c.eax)?);
            if m.zf() {
                m.c.eax = m.r32(m.c.ebx)?;
                m.c.ecx = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
                m.set_s(0x14, m.c.ecx)?;
                return m.call(NULL_AGENT, E + 0x129);
            }
            m.c.ecx = m.s(0x1c)?;
            m.c.eax = m.r32(m.c.ebp)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.set_s(0x14, m.c.eax)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0xdc)
        }
        0xdc => {
            m.c.esi = m.c.eax;
            m.c.eax = m.s(0x40)?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0xe9)
        }
        0xe9 => {
            m.c.ecx = m.r32(m.c.ebx)?;
            m.c.edx = m.s(0x48)?;
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            m.c.eax = m.s(0x14)?;
            let entry = m.c.eax.wrapping_add(m.c.esi.wrapping_mul(4));
            m.c.eax = m.r32(entry.wrapping_add(CONSTRUCTORS))?;
            m.push(m.c.edx)?;
            m.c.esi = m.c.ecx.wrapping_add(m.c.edi.wrapping_mul(4));
            m.c.ecx = m.s(0x44)?;
            m.push(m.c.ebp)?;
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x28);
            m.push(m.c.edx)?;
            m.call(m.c.eax, E + 0x110)
        }
        0x110 => {
            m.w32(m.c.esi, m.c.eax)?;
            m.c.esi = m.s(0x28)?;
            m.add_esp(0x10);
            made::<E>(m)
        }
        _ => {
            m.c.edx = m.s(0x14)?;
            m.w32(m.c.edx, m.c.eax)?;
            made::<E>(m)
        }
    }
}

/// The array has its room: take the child count and walk the children.
fn sized<const E: u32>(m: &mut M) -> Step {
    m.w32(m.c.ebx.wrapping_add(4), m.c.edi)?;
    m.c.eax = m.r32(m.c.ebp.wrapping_add(0x10))?;
    m.c.edi = m.xor(m.c.edi, m.c.edi);
    m.test(m.c.eax);
    if m.less_or_equal() {
        m.c.ecx = m.s(0x2c)?;
        m.c.edi = m.pop()?;
        m.c.esi = m.pop()?;
        m.c.eax = m.c.ebp;
        m.c.ebp = m.pop()?;
        m.c.ebx = m.pop()?;
        m.unlink()?;
        m.add_esp(0x28);
        return m.ret(0x10);
    }
    m.c.ebp = m.s(0x44)?;
    child::<E>(m)
}

fn child<const E: u32>(m: &mut M) -> Step {
    m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
    m.c.edx = m.r32(m.c.ecx.wrapping_add(m.c.edi.wrapping_mul(8)))?;
    m.c.ecx = m.r32(m.c.ebp.wrapping_add(4))?;
    m.push(m.c.edi)?;
    m.set_s(0x20, m.c.edx)?;
    m.c.edx = m.s(0x40)?;
    m.push(m.c.esi)?;
    m.push(m.c.edx)?;
    m.c.edx = m.s(0x4c)?;
    m.push(m.c.edx)?;
    m.push(m.c.ebp)?;
    m.c.edx = m.sp(0x58);
    m.set_s(0x34, m.c.edi)?;
    m.c.eax = m.r32(m.c.ecx)?;
    m.push(m.c.edx)?;
    m.call_at(m.c.eax, E + 0xc7)
}

fn made<const E: u32>(m: &mut M) -> Step {
    m.c.eax = m.s(0x10)?;
    m.c.ecx = m.r32(m.c.eax.wrapping_add(0x10))?;
    m.c.edi = m.inc(m.c.edi);
    m.cmp(m.c.edi, m.c.ecx);
    if m.less() {
        return child::<E>(m);
    }
    m.c.edi = m.pop()?;
    m.c.esi = m.pop()?;
    m.c.ebp = m.pop()?;
    m.c.ebx = m.pop()?;
    restore(m, 0x1c)?;
    m.add_esp(0x28);
    m.ret(0x10)
}
