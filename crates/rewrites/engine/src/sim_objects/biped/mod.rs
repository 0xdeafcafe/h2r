//! The biped update's leaves (slice 7a of docs/rewrites/sim-objects/sim-rewrite-objects.md;
//! contracts in docs/rewrites/sim-objects/object-update.md, "Slice 7a bodies"): the
//! register-level bodies of the carrier `baf40`, the animation kind `dd300`,
//! the landing test `e4050` and the seconds-to-ticks conversion `1469f0`,
//! which other register-level trees still fuse. The update `dd360` itself is
//! typed (`sim_objects::biped::update`, entered through
//! `sim_bridge::sim_biped`), and so are the leaves' own entries
//! (`sim_bridge::sim_biped_leaves`).
//!
//! Every body is a segment over the retail frame: at each call and return
//! the eight integer registers, the arithmetic flags of the last
//! instruction that set them, the `xmm` registers, MXCSR and the x87 state
//! are retail's.

mod leaves;

pub(super) use leaves::{airborne_test, animation_kind, carrier, seconds_to_ticks};

use super::frame::{set_slot, slot};
use super::sse;
use super::{Cx, Next, Result, unowned};
use crate::sim_physics::{ARITH, arithmetic, logic, pop, push, status};
use runtime::{CpuAbi, Guest};
use x87::abi as fp;

const NONE: u32 = u32::MAX;

fn at(base: u32, off: u32) -> u32 {
    base.wrapping_add(off)
}

/// `and r32, k` / `test r32, r32`: the flags of the result.
fn and32(c: &mut CpuAbi, v: u32) -> u32 {
    logic(c, v, 1 << 31);
    v
}

/// `and r8, k` / `test r8, r8` / `or r8, r8`: the flags of a byte.
fn flags8(c: &mut CpuAbi, v: u8) -> u8 {
    logic(c, v.into(), 0x80);
    v
}

/// `cmp r8, r8` / `cmp byte ptr [m], imm`.
fn cmp8(c: &mut CpuAbi, a: u8, b: u8) {
    let v = a.wrapping_sub(b);
    let (a, b, v) = (u32::from(a), u32::from(b), u32::from(v));
    let cf = u32::from(a < b);
    let of = u32::from((a ^ b) & (a ^ v) & 0x80 != 0) << 11;
    c.eflags = (c.eflags & !ARITH) | status(v, 0x80) | cf | ((a ^ b ^ v) & 0x10) | of;
    c.eflags_defined |= ARITH;
}

const ZF: u32 = 0x40;
const SF: u32 = 0x80;
const OF: u32 = 0x800;

/// `jl`: SF not equal to OF.
fn less(c: &CpuAbi) -> bool {
    (c.eflags & SF != 0) != (c.eflags & OF != 0)
}

/// `jg`: ZF clear and SF equal to OF.
fn greater(c: &CpuAbi) -> bool {
    c.eflags & ZF == 0 && !less(c)
}

/// `movsx r32, r/m16`.
fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// `movsx r32, r/m8`.
fn sx8(v: u8) -> u32 {
    v as i8 as i32 as u32
}

/// `movss dword [addr], xmm[r]`.
fn store_ss(c: &CpuAbi, g: &mut Guest, addr: u32, r: usize) -> Result<()> {
    g.set_u32(addr, sse::lane0(c, r))
}

/// `fld dword [src]; fistp dword [dst]`, the `fistp` at `fistp_pc`, under
/// the guest's x87 control word: the stack, status and tags as the two
/// instructions leave them, and the last-instruction pointers the `fistp`
/// leaves. Returns the stored integer.
fn fld_fistp(c: &mut CpuAbi, g: &mut Guest, src: u32, dst: u32, fistp_pc: u32) -> Result<u32> {
    let mut x = fp::X87Abi {
        st: c.x87.st,
        control: c.x87.control,
        status: c.x87.status,
        tag: c.x87.tag,
        opcode: c.x87.opcode,
        instruction_pointer: c.x87.instruction_pointer,
        data_pointer: c.x87.data_pointer,
        instruction_selector: c.x87.instruction_selector,
        data_selector: c.x87.data_selector,
    };
    // `supported` masks every x87 exception with none pending, so neither
    // step can ask for delivery.
    let code = fp::ld_f32(&mut x, g.u32(src)?);
    if code & fp::status::MASK != fp::status::OK {
        return Err(unowned(fistp_pc));
    }
    let (code, store) = fp::st_i32(&x, 0);
    if code & fp::status::MASK != fp::status::OK {
        return Err(unowned(fistp_pc));
    }
    g.set_u32(dst, store.value as u32)?;
    fp::store_commit(&mut x, store.status, true);
    c.x87.st = x.st;
    c.x87.status = x.status;
    c.x87.tag = x.tag;
    c.x87.instruction_pointer = fistp_pc;
    c.x87.opcode = g.u16(fistp_pc)?.swap_bytes() & 0x7ff;
    c.x87.data_pointer = dst;
    c.x87.instruction_selector = 8;
    c.x87.data_selector = 16;
    Ok(store.value as u32)
}

#[cfg(test)]
mod tests;
