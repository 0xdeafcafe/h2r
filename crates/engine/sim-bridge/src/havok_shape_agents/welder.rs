//! The convex welder agent: its constructor, and the queries it forwards to
//! the child agent with the welded shape in place of the pair's first body.

use super::cpu::{Fault, M, Step};
use super::families::{ANY_HIT, CLOSEST_HIT, FLIP_HIT, NEGATE, negated, next_contact, restore};

/// The welder's vtable.
const VTABLE: u32 = 0x0041_2988;
/// The dispatcher's table of agent constructors, by the two shape types.
const CONSTRUCTORS: u32 = 0x18c;

/// `0x2e63a0(this, pair, filter, dispatcher)`: make the child agent for the
/// shape the welder wraps.
pub(super) fn construct<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.seh(0x0037_4288)?;
            m.sub_esp(0x14);
            m.push(m.c.ebx)?;
            m.c.ebx = m.s(0x34)?;
            m.push(m.c.ebp)?;
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.push(m.c.edi)?;
            m.set_s(0x10, m.c.esi)?;
            m.w32(m.c.esi.wrapping_add(8), m.c.ebx)?;
            m.c.eax = m.s(0x34)?;
            m.c.ebp = m.s(0x3c)?;
            m.w32(m.c.esi, VTABLE)?;
            m.c.ecx = m.r32(m.c.eax.wrapping_add(8))?;
            m.c.edx = m.r32(m.c.eax)?;
            m.set_s(0x20, m.c.eax)?;
            m.set_s(0x1c, m.c.ecx)?;
            m.c.ecx = m.r32(m.c.edx.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
            m.c.edx = m.r32(m.c.ebp)?;
            m.set_s(0x18, m.c.eax)?;
            m.set_s(0x14, m.c.ecx)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.set_s(0x2c, 0)?;
            m.set_s(0x40, m.c.edx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x66)
        }
        0x66 => {
            m.c.ecx = m.s(0x38)?;
            m.c.ecx = m.r32(m.c.ecx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.edi = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x73)
        }
        0x73 => {
            m.c.ecx = m.s(0x38)?;
            m.push(m.c.ebx)?;
            m.c.edi = m.shl(m.c.edi, 5);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            m.c.eax = m.s(0x44)?;
            let entry = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
            m.c.edi = m.r32(entry.wrapping_add(CONSTRUCTORS))?;
            m.push(m.c.ebp)?;
            m.push(m.c.ecx)?;
            m.c.edx = m.sp(0x20);
            m.push(m.c.edx)?;
            m.call(m.c.edi, E + 0x91)
        }
        _ => {
            m.c.ecx = m.s(0x34)?;
            m.add_esp(0x10);
            m.w32(m.c.esi.wrapping_add(0x0c), m.c.eax)?;
            m.c.edi = m.pop()?;
            m.c.eax = m.c.esi;
            m.c.esi = m.pop()?;
            m.c.ebp = m.pop()?;
            m.c.ebx = m.pop()?;
            m.unlink()?;
            m.add_esp(0x20);
            m.ret(0x10)
        }
    }
}

/// The wrapped pair's record at `[esp+4..]`: the child shape in place of the
/// welder's, the rest of the body at `eax` as it is. `edx` ends holding the
/// child shape and `ecx` the child agent.
fn wrap(m: &mut M, at: u32) -> Fault {
    m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
    m.set_s(at + 0x0c, m.c.eax)?;
    m.set_s(at + 8, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax)?;
    m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
    m.set_s(at + 4, m.c.eax)
}

/// A query passed to the child agent's `SLOT` with `ARGS` words after the
/// pair.
pub(super) fn forwarded<const E: u32, const SLOT: u32, const ARGS: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    if pc != E {
        m.add_esp(0x10);
        return m.ret(4 * ARGS + 4);
    }
    m.sub_esp(0x10);
    m.c.eax = m.s(0x14)?;
    wrap(m, 0)?;
    for _ in 1..ARGS {
        m.c.eax = m.s(0x14 + 4 * ARGS)?;
        m.push(m.c.eax)?;
    }
    m.c.eax = m.s(0x14 + 4 * ARGS)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(4 * ARGS);
    m.set_s(4 * ARGS, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    let resume = E + if ARGS == 4 { 0x43 } else { 0x3e };
    m.call_at(m.c.edx.wrapping_add(SLOT), resume)
}

/// `updateShapeCollectionFilter` on the child agent.
pub(super) fn filter<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        m.add_esp(0x10);
        return m.ret(0x0c);
    }
    m.sub_esp(0x10);
    m.c.eax = m.s(0x14)?;
    wrap(m, 0)?;
    m.c.eax = m.s(0x1c)?;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x1c)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(8);
    m.set_s(8, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x1c), E + 0x39)
}

/// The filter update with the welder as the pair's second body.
pub(super) fn filter_flipped<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        m.add_esp(0x10);
        return m.ret(0x0c);
    }
    m.sub_esp(0x10);
    m.c.eax = m.s(0x18)?;
    wrap(m, 0)?;
    m.c.eax = m.s(0x1c)?;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x18)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(8);
    m.set_s(8, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x1c), E + 0x39)
}

/// The child's collector query with the welder as the second body: the tail
/// shared by the flipped penetrations and closest points.
fn collect_flipped(m: &mut M) -> Fault {
    m.c.eax = m.s(0x30)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
    m.set_s(0x18, m.c.eax)?;
    m.set_s(0x14, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax)?;
    m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
    m.set_s(0x10, m.c.eax)?;
    m.c.eax = m.c.esp;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x38)?;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x34)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x18);
    m.set_s(0x18, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)
}

fn collected(m: &mut M) -> Step {
    restore(m, 0x1c)?;
    m.add_esp(0x28);
    m.ret(0x10)
}

pub(super) fn penetrations_flipped<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        return collected(m);
    }
    m.seh(0x0037_4308)?;
    m.sub_esp(0x1c);
    m.c.edx = m.s(0x38)?;
    m.c.eax = m.xor(m.c.eax, m.c.eax);
    m.w8(m.sp(4), m.c.eax as u8)?;
    m.set_s(0, ANY_HIT)?;
    m.set_s(8, m.c.edx)?;
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
    m.set_s(0x24, m.c.eax)?;
    collect_flipped(m)?;
    m.call_at(m.c.edx.wrapping_add(4), E + 0x6b)
}

pub(super) fn closest_flipped<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        return collected(m);
    }
    m.seh(0x0037_4328)?;
    m.sub_esp(0x1c);
    m.c.eax = m.s(0x38)?;
    m.set_s(4, 0x7f7f_ffff)?;
    m.set_s(0, CLOSEST_HIT)?;
    m.set_s(8, m.c.eax)?;
    // The record's words are read before the child agent here.
    m.c.eax = m.s(0x30)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
    m.set_s(0x18, m.c.eax)?;
    m.set_s(0x14, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax)?;
    m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
    m.set_s(0x10, m.c.eax)?;
    m.c.eax = m.c.esp;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x38)?;
    m.push(m.c.eax)?;
    m.c.eax = m.s(0x34)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x18);
    m.set_s(0x18, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.set_s(0x34, 0)?;
    m.call_at(m.c.edx.wrapping_add(8), E + 0x71)
}

/// The child's `processCollision` with the welder as the second body, the
/// appended normals negated after it.
pub(super) fn collide_flipped<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc == E {
        m.align_frame()?;
        m.sub_esp(0x18);
        m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
        m.push(m.c.esi)?;
        m.push(m.c.edi)?;
        m.c.edi = m.arg(0x14)?;
        m.c.eax = m.r32(m.c.edi)?;
        m.c.esi = m.r32(m.c.eax.wrapping_add(4))?;
        m.c.eax = m.arg(0x0c)?;
        m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
        m.set_s(0x1c, m.c.eax)?;
        m.set_s(0x18, m.c.edx)?;
        m.c.edx = m.r32(m.c.eax)?;
        m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
        m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
        m.set_s(0x14, m.c.eax)?;
        m.c.eax = m.arg(0x10)?;
        m.push(m.c.edi)?;
        m.push(m.c.eax)?;
        m.c.eax = m.arg(8)?;
        m.push(m.c.eax)?;
        m.c.eax = m.sp(0x1c);
        m.set_s(0x1c, m.c.edx)?;
        m.c.edx = m.r32(m.c.ecx)?;
        m.push(m.c.eax)?;
        return m.call_at(m.c.edx.wrapping_add(0x10), E + 0x47);
    }
    m.c.eax = m.r32(m.c.edi)?;
    m.cmp(m.c.esi, m.r32(m.c.eax.wrapping_add(4))?);
    if m.less() {
        m.c.ecx = m.c.esi.wrapping_add(m.c.esi.wrapping_mul(2));
        m.c.ecx = m.shl(m.c.ecx, 4);
        loop {
            m.c.edx = m.r32(m.c.eax)?;
            let normal = m.c.edx.wrapping_add(m.c.ecx).wrapping_add(0x10);
            m.at(E + 0x62);
            m.load(1, normal)?;
            m.load(0, NEGATE)?;
            m.c.eax = normal;
            if !next_contact(m, normal)? {
                break;
            }
        }
    }
    negated(m)
}

/// `linearCast` with the welder as the second body: the cast reverses as in
/// the other agents, over the child agent's virtual.
pub(super) fn cast_flipped<const E: u32>(m: &mut M, pc: u32) -> Step {
    if pc != E {
        restore(m, 0xb4)?;
        m.c.esi = m.pop()?;
        return m.leave(0x14);
    }
    m.align_frame()?;
    m.seh(0x0037_4350)?;
    m.sub_esp(0xb0);
    m.c.eax = m.arg(0x10)?;
    m.at(E + 0x24);
    m.load(0, m.c.eax.wrapping_add(0x10))?;
    m.load(1, NEGATE)?;
    m.push(m.c.esi)?;
    m.c.edx = m.c.eax;
    for i in 0..3 {
        m.c.esi = m.r32(m.c.edx.wrapping_add(4 * i))?;
        if i < 2 {
            m.set_s(0x20 + 4 * i, m.c.esi)?;
        }
    }
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
    m.set_s(0x2c, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x20))?;
    m.set_s(0x40, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(0x24))?;
    m.c.eax = m.arg(0x14)?;
    m.set_s(0x44, m.c.edx)?;
    m.mov(2, 0);
    m.c.edx = FLIP_HIT;
    m.xorps(2, 1);
    m.set_s(0x28, m.c.esi)?;
    m.at(E + 0x69);
    m.store(m.sp(0x30), 2)?;
    m.set_s(0x54, 0x7f7f_ffff)?;
    m.set_s(0x50, m.c.edx)?;
    m.at(E + 0x7a);
    m.store(m.sp(0x60), 0)?;
    m.set_s(0x70, m.c.eax)?;
    m.c.eax = m.arg(0x18)?;
    m.test(m.c.eax);
    m.set_s(0xbc, 0)?;
    let start = !m.zf();
    if start {
        m.set_s(0x84, 0x7f7f_ffff)?;
        m.set_s(0x80, m.c.edx)?;
        m.at(E + 0xa7);
        m.store(m.sp(0x90), 0)?;
        m.set_s(0xa0, m.c.eax)?;
    }
    m.c.eax = m.arg(0x0c)?;
    m.c.edx = m.r32(m.c.eax.wrapping_add(8))?;
    m.set_s(0x18, m.c.edx)?;
    m.c.edx = m.r32(m.c.eax)?;
    m.set_s(0x1c, m.c.eax)?;
    m.c.eax = m.r32(m.c.eax.wrapping_add(4))?;
    m.c.edx = m.r32(m.c.edx.wrapping_add(0x0c))?;
    m.set_s(0x14, m.c.eax)?;
    if start {
        m.c.eax = m.sp(0x80);
        m.w8(m.sp(0xbc), 1)?;
        m.push(m.c.eax)?;
    } else {
        m.push(0)?;
    }
    m.c.ecx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
    m.c.eax = m.sp(0x54);
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x28);
    m.push(m.c.eax)?;
    m.c.eax = m.arg(8)?;
    m.push(m.c.eax)?;
    m.c.eax = m.sp(0x20);
    m.set_s(0x20, m.c.edx)?;
    m.c.edx = m.r32(m.c.ecx)?;
    m.push(m.c.eax)?;
    m.call_at(m.c.edx.wrapping_add(0x0c), E + 0x11d)
}
