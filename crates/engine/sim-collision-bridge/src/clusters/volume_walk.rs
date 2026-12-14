//! `0x1de220`: the collision BSP's plane-tree walk for a volume. Stack:
//! the query context and a node word (`ret 8`). A node word with bit 15 set
//! is a leaf (`0x1de2c0` consumes its low 15 bits); otherwise it indexes a
//! 16-byte plane record (`+0` x, `+4` y, `+8` d, `+0xc` front child, `+0xe`
//! back child) in the BSP's plane array. The volume's radius (`context
//! +0x10`) decides whether either side is visited: the front side first,
//! as a guest call to the walk itself, then the back side by iteration.
//!
//! The body replays retail register, flag and stack effect for effect
//! under the guest's MXCSR. [`advance`] consumes the leaf and its segment
//! tests locally, keeping the call boundaries of [`run`] for the runner.
mod surface;

use super::lists::fl;
use crate::glue::{Memory, Result, call, logic_flags, pop, push, ret};
use crate::preflight::CollisionMemory;
use crate::queries::object_sphere_pretest;
use runtime::{CpuAbi, abi};
use sim_collision::{Entry, WORLD};
use sim_core::det::{self, Fp};
use std::cmp::Ordering;

pub const ENTRY: u32 = 0x001d_e220;
pub const SITES: &[u32] = &[AFTER_FRONT, AFTER_LEAF];
pub const NATIVE_SITES: &[u32] = &[AFTER_FRONT, AFTER_LEAF, surface::AFTER_TEST];
const AFTER_FRONT: u32 = 0x001d_e295;
const AFTER_LEAF: u32 = 0x001d_e2ae;
/// The leaf handler: EAX the context, one stack argument (`ret 4`).
pub const LEAF: u32 = 0x001d_e2c0;

fn lane(v: u32) -> [u8; 16] {
    u128::from(v).to_le_bytes()
}

fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    ret(g, c, 8)
}

/// `0x1de2a1`: a leaf; EAX the node word.
fn leaf(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax &= 0x7fff;
    logic_flags(c, c.eax);
    push(c, g, c.eax)?;
    c.eax = c.edi;
    call(c, g, LEAF, AFTER_LEAF)
}

/// `0x1de230`: a plane node; EAX the node word with bit 15 clear.
fn node(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if !det::guest_env(c.mxcsr) || !det::host_fast_env() {
        unimplemented!("collision: volume_walk: env (mxcsr {:#x})", c.mxcsr);
    }
    let mut fp = Fp::guest(c.mxcsr);
    c.ecx = g.u32(c.edi)?;
    c.edx = g.u32(c.ecx.wrapping_add(0x24))?;
    let radius = g.u32(c.edi.wrapping_add(0x10))?;
    let mut xmm1 = g.u32(c.edi.wrapping_add(0x220))?;
    c.eax &= 0x7fff;
    logic_flags(c, c.eax);
    c.eax <<= 4;
    c.eax = c.eax.wrapping_add(c.edx);
    c.esi = c.eax;
    let mut xmm0 = g.u32(c.esi.wrapping_add(4))?;
    xmm0 = fp.mul(xmm0, g.u32(c.edi.wrapping_add(0x224))?);
    xmm1 = fp.mul(xmm1, g.u32(c.esi)?);
    xmm0 = fp.add(xmm0, xmm1);
    xmm0 = fp.sub(xmm0, g.u32(c.esi.wrapping_add(8))?);
    // comiss radius, offset; jb: the front side is visited unless the
    // radius is below the offset or unordered.
    let front = matches!(fp.comiss(radius, xmm0), Some(Ordering::Greater | Ordering::Equal));
    let negated = fp.sub(0, radius);
    let back = matches!(fp.comiss(xmm0, negated), Some(Ordering::Greater | Ordering::Equal));
    if !fp.exact() {
        unimplemented!("collision: volume_walk: operand off the fast path");
    }
    c.mxcsr = fp.mxcsr().unwrap_or(c.mxcsr);
    c.xmm[0] = lane(xmm0);
    c.xmm[1] = lane(negated);
    c.eax = (c.eax & !0xff) | u32::from(front);
    c.ebx = (c.ebx & !0xff) | u32::from(back);
    fl::logic8(c, c.eax as u8);
    if front {
        c.edx = g.u16(c.esi.wrapping_add(0xc))? as i16 as i32 as u32;
        push(c, g, c.edx)?;
        push(c, g, c.edi)?;
        return call(c, g, ENTRY, AFTER_FRONT);
    }
    after_front(c, g)
}

/// `0x1de295`: the front side is done (or skipped).
fn after_front(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    fl::logic8(c, c.ebx as u8);
    if c.ebx & 0xff == 0 {
        return exit(c, g);
    }
    c.eax = g.u16(c.esi.wrapping_add(0xe))? as i16 as i32 as u32;
    fl::logic8(c, (c.eax >> 8) as u8);
    if c.eax & 0x8000 != 0 {
        return leaf(c, g);
    }
    node(c, g)
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => {
            c.eax = g.u32(c.esp.wrapping_add(8))?;
            fl::logic8(c, (c.eax >> 8) as u8);
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            push(c, g, c.edi)?;
            c.edi = g.u32(c.esp.wrapping_add(0x10))?;
            if c.eax & 0x8000 != 0 {
                return leaf(c, g);
            }
            node(c, g)
        }
        AFTER_FRONT => after_front(c, g),
        AFTER_LEAF => exit(c, g),
        _ => unimplemented!("collision: volume_walk: entered at {pc:#x}"),
    }
}

/// Run one plane walk segment and, for a terminal surface, its bounded
/// ring of segment tests. Under a memory trap expose the original calls.
/// A long ring yields at the next actual test with its frame intact.
pub fn advance(c: &mut CpuAbi, g: &mut impl CollisionMemory, pc: u32) -> Result {
    let mut t = if pc == surface::AFTER_TEST {
        surface::after_test(c, g)?
    } else {
        let t = run(c, g, pc)?;
        if t.kind != abi::CALL || t.target_pc != LEAF || g.trapped()
            || !det::guest_env(c.mxcsr) || !det::host_fast_env()
        {
            return Ok(t);
        }
        c.eip = LEAF;
        surface::entry(c, g)?
    };
    for _ in 0..128 {
        if t.kind != abi::CALL || t.target_pc != surface::TEST || g.trapped() || !crate::glue::supported(c) {
            break;
        }
        WORLD.observe_environment(Entry::ObjectSphere, c.mxcsr, c.x87.control);
        let Some(ret) = object_sphere_pretest(c, g, &WORLD)? else {
            return Ok(t);
        };
        if ret.kind != abi::RETURN || ret.target_pc != surface::AFTER_TEST {
            return Ok(ret);
        }
        c.eip = surface::AFTER_TEST;
        t = surface::after_test(c, g)?;
    }
    if t.kind == abi::RETURN && t.target_pc == AFTER_LEAF {
        c.eip = AFTER_LEAF;
        return exit(c, g);
    }
    Ok(t)
}
