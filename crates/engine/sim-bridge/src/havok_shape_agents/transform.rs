//! The transform agent: compose the pair's transform with the child shape's,
//! and run the child's query in the composed frame.

use super::cpu::{Fault, M, Step};
use super::families::POOL;

/// `hkTransform::setMul(this, a, b)`.
const COMPOSE: u32 = 0x002d_a450;
/// The dispatcher's table of agent constructors, by the two shape types.
const CONSTRUCTORS: u32 = 0x18c;

/// Compose the transform at `[body+8]` with the child's and leave the call to
/// [`COMPOSE`]: `esi` the body, `edi` its shape. A `MEMBER` query keeps `this`
/// in `ebx`.
fn compose<const MEMBER: bool>(m: &mut M, first: u32, second: u32, resume: u32) -> Step {
    m.c.esi = m.arg(8)?;
    m.c.eax = m.r32(m.c.esi.wrapping_add(8))?;
    m.at(first);
    m.load(0, m.c.eax)?;
    if MEMBER {
        m.push(m.c.edi)?;
        m.c.edi = m.r32(m.c.esi)?;
        m.c.ebx = m.c.ecx;
        m.c.ecx = m.r32(m.c.esi.wrapping_add(8))?;
    } else {
        m.c.ecx = m.r32(m.c.esi.wrapping_add(8))?;
        m.push(m.c.edi)?;
        m.c.edi = m.r32(m.c.esi)?;
    }
    m.at(first + if MEMBER { 0x0b } else { 9 });
    m.store(m.sp(0x20), 0)?;
    m.at(second);
    m.load(0, m.c.eax.wrapping_add(0x10))?;
    m.c.eax = m.c.edi.wrapping_add(0x10);
    m.c.ecx = m.add(m.c.ecx, 0x20);
    m.push(m.c.eax)?;
    m.push(m.c.ecx)?;
    m.c.ecx = m.sp(0x48);
    m.at(second + 0x10);
    m.store(m.sp(0x38), 0)?;
    m.call(COMPOSE, resume)
}

/// The composed body at `[esp+10..]`: the child shape over the pair's
/// composed transform.
fn child_body(m: &mut M) -> Fault {
    m.set_s(0x1c, m.c.esi)?;
    m.c.edx = m.sp(0x20);
    m.set_s(0x18, m.c.edx)
}

/// A member query on the child agent's `SLOT`, with `ARGS` words after the
/// pair.
pub(super) fn query<const E: u32, const SLOT: u32, const ARGS: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x74);
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            compose::<true>(m, E + 0x11, E + 0x21, E + 0x3b)
        }
        0x3b => {
            m.c.ecx = m.r32(m.c.ebx.wrapping_add(0x0c))?;
            child_body(m)?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
            m.c.edi = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.set_s(0x14, m.c.eax)?;
            for i in (0..ARGS).rev() {
                m.c.eax = m.arg(0x0c + 4 * i)?;
                m.push(m.c.eax)?;
            }
            let at = 0x10 + 4 * ARGS;
            m.c.eax = m.sp(at);
            m.set_s(at, m.c.edi)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.push(m.c.eax)?;
            let resume = E + match ARGS {
                2 => 0x6a,
                3 => 0x6e,
                _ => 0x72,
            };
            m.call_at(m.c.edx.wrapping_add(SLOT), resume)
        }
        _ => {
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.c.ebx = m.pop()?;
            m.leave(4 * ARGS + 4)
        }
    }
}

/// The static query: the pair's two shape types pick it out of the
/// dispatcher's `TABLE`. `CAST` passes the start collector too.
pub(super) fn static_query<const E: u32, const TABLE: u32, const CAST: bool>(
    m: &mut M,
    pc: u32,
) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.sub_esp(0x78);
            m.push(m.c.esi)?;
            compose::<false>(m, E + 0x10, E + 0x1e, E + 0x38)
        }
        0x38 => {
            child_body(m)?;
            m.c.ecx = m.r32(m.c.edi.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.esi.wrapping_add(4))?;
            m.set_s(0x14, m.c.eax)?;
            m.set_s(0x10, m.c.ecx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0x57)
        }
        0x57 => {
            m.c.edi = m.arg(0x0c)?;
            m.c.ecx = m.r32(m.c.edi)?;
            m.c.esi = m.c.eax;
            m.c.eax = m.r32(m.c.ecx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x63)
        }
        0x63 => {
            if CAST {
                m.c.edx = m.arg(0x18)?;
                m.push(m.c.edx)?;
                m.c.edx = m.arg(0x14)?;
            } else {
                m.c.edx = m.arg(0x14)?;
            }
            m.c.esi = m.shl(m.c.esi, 5);
            m.c.esi = m.add(m.c.esi, m.c.eax);
            m.c.eax = m.arg(0x10)?;
            m.c.ecx = m.r32(m.c.eax)?;
            m.push(m.c.edx)?;
            m.push(m.c.eax)?;
            m.c.eax = m.sp(if CAST { 0x1c } else { 0x18 });
            m.push(m.c.edi)?;
            m.push(m.c.eax)?;
            let entry = m.c.ecx.wrapping_add(m.c.esi.wrapping_mul(4));
            let resume = E + if CAST { 0x83 } else { 0x7f };
            m.call_at(entry.wrapping_add(TABLE), resume)
        }
        _ => {
            m.add_esp(if CAST { 0x14 } else { 0x10 });
            m.c.edi = m.pop()?;
            m.c.esi = m.pop()?;
            m.leave(0)
        }
    }
}

/// `0x2ecc60`: clean up the child agent, then delete this one.
pub(super) fn cleanup<const E: u32>(m: &mut M, pc: u32) -> Step {
    match pc - E {
        0 => {
            m.push(m.c.esi)?;
            m.c.esi = m.c.ecx;
            m.c.ecx = m.r32(m.c.esi.wrapping_add(0x0c))?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0x0b)
        }
        0x0b => {
            m.c.edx = m.r32(m.c.esi)?;
            m.push(1)?;
            m.c.ecx = m.c.esi;
            m.call_at(m.c.edx, E + 0x13)
        }
        _ => {
            m.c.esi = m.pop()?;
            m.ret(0)
        }
    }
}

/// The constructors: allocate the agent, compose the transform, and make the
/// child agent. `WRAPPED` and `OTHER` are the argument slots of the body with
/// the transform shape and of the other one; `FLIPPED` is the vtable the
/// reversed pair gets.
pub(super) fn construct<const E: u32, const WRAPPED: u32, const OTHER: u32, const FLIPPED: u32>(
    m: &mut M,
    pc: u32,
) -> Step {
    match pc - E {
        0 => {
            m.align_frame()?;
            m.seh(0x0037_4829)?;
            m.sub_esp(0x88);
            m.c.ecx = m.r32(POOL)?;
            m.c.eax = m.r32(m.c.ecx)?;
            m.push(m.c.ebx)?;
            m.push(m.c.esi)?;
            m.push(m.c.edi)?;
            m.push(0x1a)?;
            m.push(0x10)?;
            m.call_at(m.c.eax.wrapping_add(0x10), E + 0x33)
        }
        0x33 => {
            m.c.esi = m.c.eax;
            m.w16(m.c.esi.wrapping_add(4), 0x10)?;
            m.set_s(0x1c, m.c.esi)?;
            m.c.ecx = m.arg(0x14)?;
            m.set_s(0x9c, 0)?;
            m.w32(m.c.esi.wrapping_add(8), m.c.ecx)?;
            m.c.edi = m.arg(WRAPPED)?;
            m.w32(m.c.esi, 0x0041_2ba4)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(8))?;
            m.at(E + 0x5c);
            m.load(0, m.c.eax)?;
            m.c.ecx = m.r32(m.c.edi)?;
            m.c.ebx = m.r32(m.c.ecx.wrapping_add(0x0c))?;
            m.at(E + 0x64);
            m.store(m.sp(0x30), 0)?;
            for (from, to, load, store) in [
                (0x10, 0x40, 0x69, 0x6d),
                (0x20, 0x50, 0x72, 0x76),
                (0x30, 0x60, 0x7b, 0x7f),
            ] {
                m.at(E + load);
                m.load(0, m.c.eax.wrapping_add(from))?;
                m.at(E + store);
                m.store(m.sp(to), 0)?;
            }
            m.at(E + 0x84);
            m.load(0, m.c.eax.wrapping_add(0x40))?;
            m.c.ecx = m.add(m.c.ecx, 0x10);
            m.at(E + 0x8b);
            m.store(m.sp(0x70), 0)?;
            m.at(E + 0x90);
            m.load(0, m.c.eax.wrapping_add(0x50))?;
            m.push(m.c.ecx)?;
            m.c.eax = m.add(m.c.eax, 0x20);
            m.push(m.c.eax)?;
            m.c.ecx = m.sp(0x58);
            m.w8(m.sp(0xa4), 1)?;
            m.at(E + 0xa5);
            m.store(m.sp(0x88), 0)?;
            m.call(COMPOSE, E + 0xb2)
        }
        0xb2 => {
            m.c.ecx = m.arg(0x10)?;
            m.c.edx = m.sp(0x30);
            m.set_s(0x28, m.c.edx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.set_s(0x2c, m.c.edi)?;
            m.c.eax = m.r32(m.c.edi.wrapping_add(4))?;
            m.set_s(0x24, m.c.eax)?;
            m.set_s(0x20, m.c.ebx)?;
            m.c.eax = m.r32(m.c.ebx)?;
            m.c.ecx = m.c.ebx;
            m.set_s(0x18, m.c.edx)?;
            m.call_at(m.c.eax.wrapping_add(0x14), E + 0xd9)
        }
        0xd9 => {
            m.c.ebx = m.arg(OTHER)?;
            m.c.ecx = m.r32(m.c.ebx)?;
            m.c.edx = m.r32(m.c.ecx)?;
            m.c.edi = m.c.eax;
            m.call_at(m.c.edx.wrapping_add(0x14), E + 0xe5)
        }
        0xe5 => {
            m.c.ecx = m.arg(0x14)?;
            m.c.edx = m.arg(0x10)?;
            m.c.edi = m.shl(m.c.edi, 5);
            m.c.edi = m.add(m.c.edi, m.c.eax);
            m.c.eax = m.s(0x18)?;
            let entry = m.c.eax.wrapping_add(m.c.edi.wrapping_mul(4));
            m.c.edi = m.r32(entry.wrapping_add(CONSTRUCTORS))?;
            m.push(m.c.ecx)?;
            m.push(m.c.edx)?;
            m.c.eax = m.sp(0x28);
            m.push(m.c.ebx)?;
            m.push(m.c.eax)?;
            m.call(m.c.edi, E + 0x105)
        }
        _ => {
            m.c.ecx = m.s(0xa4)?;
            m.add_esp(0x10);
            m.w32(m.c.esi.wrapping_add(0x0c), m.c.eax)?;
            m.c.edi = m.pop()?;
            if FLIPPED != 0 {
                m.w32(m.c.esi, FLIPPED)?;
            }
            m.c.eax = m.c.esi;
            m.c.esi = m.pop()?;
            m.unlink()?;
            m.c.ebx = m.pop()?;
            m.leave(0)
        }
    }
}
