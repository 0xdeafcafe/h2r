//! `0x001691a0`: the placement test of one instanced-geometry placement
//! (`eax` the key, `ebx` the result record; stack: flags, filter, start,
//! delta). It filters the definition (`0x001689b0`), tests the placement's
//! sphere (`0x0011e5e0`), builds the inverse transform (`0x00141590`),
//! moves the segment into the definition's frame, runs the definition's
//! BSP vector test (`0x001de630`) and records the hit (`0x00168b40`). The
//! body replays retail register for register, every spill included, with
//! each guest call a call transfer resumed at the retail site after it
//! (`guest_layout::points::COLLISION_PLACEMENT_TEST`). The same placement
//! in Rust, for the batched trace, is [`super::instance::placement`].
use super::regs::{self, low16, movaps};
use crate::glue::{Memory, add_flags, call, pop, push, ret};
use runtime::{CpuAbi, GuestFault, TransferAbi};
use std::cmp::Ordering;

type Out = Result<TransferAbi, GuestFault>;

const ENTRY: u32 = 0x0016_91a0;
/// The active structure.
const STRUCTURE: u32 = 0x004e_0348;
/// 1.0.
const ONE: u32 = 0x0045_dbc0;
/// The material of a surface with none.
const DEFAULT_MATERIAL: u32 = 0x0047_d8e0;
const FRAME: u32 = 0x468;

/// The definition's surface filter; `edx` the definition, stack: flags.
const FILTER: u32 = 0x0016_89b0;
/// The placement's inverse transform; `eax` the output, `ecx` the placement.
const MATRIX: u32 = 0x0014_1590;
/// The breakable mask of a start and delta; `eax` the key.
const MASK: u32 = 0x0018_3fc0;
/// The hit's record; `eax` the result, `ecx` the placement, `edx` the vector.
const RECORD: u32 = 0x0016_8b40;

const AFTER_FILTER: u32 = 0x0016_91df;
const AFTER_SPHERE: u32 = 0x0016_9201;
const AFTER_MATRIX: u32 = 0x0016_9214;
const AFTER_MASK: u32 = 0x0016_93aa;
const AFTER_VECTOR_TEST: u32 = 0x0016_93c5;
const AFTER_RECORD: u32 = 0x0016_9412;
pub const SITES: &[u32] = &[
    AFTER_FILTER,
    AFTER_SPHERE,
    AFTER_MATRIX,
    AFTER_MASK,
    AFTER_VECTOR_TEST,
    AFTER_RECORD,
];

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Out {
    match pc {
        ENTRY => entry(c, g),
        AFTER_FILTER => after_filter(c, g),
        AFTER_SPHERE => after_sphere(c, g),
        AFTER_MATRIX => after_matrix(c, g),
        AFTER_MASK => after_mask(c, g),
        AFTER_VECTOR_TEST => after_vector_test(c, g),
        AFTER_RECORD => {
            c.edi = pop(c, g)?;
            c.esi = pop(c, g)?;
            c.eax = regs::low8(c.eax, 1);
            leave(c, g)
        }
        _ => unimplemented!("collision: placement test: entered at {pc:#x}"),
    }
}

/// `pop ebp; add esp, 468h; ret 10h` (the callers' `pop edi; pop esi`
/// come first).
fn leave(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.ebp = pop(c, g)?;
    add_flags(c, c.esp, FRAME);
    c.esp = c.esp.wrapping_add(FRAME);
    ret(g, c, 0x10)
}

/// `0x169420`: the placement does not hit.
fn miss(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.eax = regs::low8(c.eax, 0);
    leave(c, g)
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.esp = c.esp.wrapping_sub(FRAME);
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.esi = c.eax;
    c.eax = g.u32(STRUCTURE)?;
    c.edx = g.u32(c.eax.wrapping_add(0x144))?;
    c.ecx = g.u32(c.eax.wrapping_add(0x13c))?;
    c.eax = g.u32(c.esp.wrapping_add(0x478))?;
    c.edi = c.esi.wrapping_mul(0x58);
    c.ebp = g.u16(c.edi.wrapping_add(c.edx).wrapping_add(0x34))? as i16 as i32 as u32;
    c.edi = c.edi.wrapping_add(c.edx);
    c.ebp = c.ebp.wrapping_mul(0xc8).wrapping_add(c.ecx);
    push(c, g, c.eax)?;
    c.edx = c.ebp;
    call(c, g, FILTER, AFTER_FILTER)
}

fn after_filter(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if c.eax & 0xff == 0 {
        return miss(c, g);
    }
    c.ecx = g.u32(c.edi.wrapping_add(0x48))?;
    c.edx = g.u32(c.esp.wrapping_add(0x484))?;
    push(c, g, c.ecx)?;
    c.ecx = g.u32(c.esp.wrapping_add(0x484))?;
    c.eax = c.edi.wrapping_add(0x3c);
    call(c, g, guest_layout::points::COLLISION_GEOMETRY_TEST.base, AFTER_SPHERE)
}

fn after_sphere(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if c.eax & 0xff == 0 {
        return miss(c, g);
    }
    c.eax = c.esp.wrapping_add(0xc);
    c.ecx = c.edi;
    call(c, g, MATRIX, AFTER_MATRIX)
}

/// `0x169214`: the segment into the definition's frame. `[esp + 0xc]` is
/// the scale, then the rotation rows from `+0x10` and the translation at
/// `+0x34`; the start goes to `+0x40` and the delta, without the
/// translation, to `+0x4c`. A scale of exactly 1.0 skips the scaling.
fn after_matrix(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    let sp = c.esp;
    let at = |off: u32| sp.wrapping_add(off);
    let mut fp = regs::begin(c, "placement test");
    c.eax = g.u32(at(0x480))?;
    let scale = g.u32(at(0xc))?;
    regs::load(c, 6, scale);
    let one = g.u32(ONE)?;
    let unit = fp.ucomiss(scale, one) == Some(Ordering::Equal);
    for (r, off) in [(3, 0), (4, 4), (5, 8)] {
        regs::load(c, r, g.u32(c.eax.wrapping_add(off))?);
    }
    if !unit {
        for r in [3, 4, 5] {
            movaps(c, 0, 6);
            regs::mulr(c, &mut fp, 0, r);
            movaps(c, r, 0);
        }
    }
    regs::load(c, 0, g.u32(at(0x28))?);
    regs::load(c, 2, g.u32(at(0x1c))?);
    regs::load(c, 7, g.u32(at(0x20))?);
    c.eax = g.u32(at(0x484))?;
    regs::mulr(c, &mut fp, 2, 4);
    fp.ucomiss(scale, one);
    movaps(c, 1, 0);
    regs::mulr(c, &mut fp, 1, 5);
    regs::addr(c, &mut fp, 1, 2);
    regs::load(c, 2, g.u32(at(0x10))?);
    regs::mulr(c, &mut fp, 2, 3);
    regs::addr(c, &mut fp, 1, 2);
    regs::addss(c, &mut fp, 1, g.u32(at(0x34))?);
    regs::mulr(c, &mut fp, 7, 4);
    g.set_u32(at(0x40), regs::lo(c, 1))?;
    regs::load(c, 1, g.u32(at(0x2c))?);
    movaps(c, 2, 1);
    regs::mulr(c, &mut fp, 2, 5);
    regs::addr(c, &mut fp, 2, 7);
    regs::load(c, 7, g.u32(at(0x14))?);
    regs::mulr(c, &mut fp, 7, 3);
    regs::addr(c, &mut fp, 2, 7);
    regs::addss(c, &mut fp, 2, g.u32(at(0x38))?);
    g.set_u32(at(0x44), regs::lo(c, 2))?;
    regs::load(c, 2, g.u32(at(0x30))?);
    movaps(c, 7, 2);
    regs::mulr(c, &mut fp, 7, 5);
    regs::load(c, 5, g.u32(at(0x24))?);
    regs::mulr(c, &mut fp, 5, 4);
    regs::load(c, 4, g.u32(at(0x18))?);
    regs::addr(c, &mut fp, 7, 5);
    regs::load(c, 5, g.u32(c.eax.wrapping_add(8))?);
    regs::mulr(c, &mut fp, 4, 3);
    regs::load(c, 3, g.u32(c.eax)?);
    regs::addr(c, &mut fp, 7, 4);
    regs::load(c, 4, g.u32(c.eax.wrapping_add(4))?);
    regs::addss(c, &mut fp, 7, g.u32(at(0x3c))?);
    g.set_u32(at(0x48), regs::lo(c, 7))?;
    if !unit {
        for r in [3, 4, 5] {
            regs::mulr(c, &mut fp, r, 6);
        }
    }
    regs::load(c, 6, g.u32(at(0x1c))?);
    regs::mulr(c, &mut fp, 0, 5);
    regs::mulr(c, &mut fp, 6, 4);
    regs::addr(c, &mut fp, 0, 6);
    regs::load(c, 6, g.u32(at(0x10))?);
    regs::mulr(c, &mut fp, 6, 3);
    regs::addr(c, &mut fp, 0, 6);
    g.set_u32(at(0x4c), regs::lo(c, 0))?;
    regs::load(c, 0, g.u32(at(0x20))?);
    regs::mulr(c, &mut fp, 0, 4);
    regs::mulr(c, &mut fp, 1, 5);
    regs::addr(c, &mut fp, 1, 0);
    regs::load(c, 0, g.u32(at(0x14))?);
    regs::mulr(c, &mut fp, 0, 3);
    regs::addr(c, &mut fp, 1, 0);
    regs::load(c, 0, g.u32(at(0x24))?);
    regs::mulr(c, &mut fp, 0, 4);
    c.edx = at(0x4c);
    regs::mulr(c, &mut fp, 2, 5);
    regs::addr(c, &mut fp, 2, 0);
    regs::load(c, 0, g.u32(at(0x18))?);
    push(c, g, c.edx)?;
    c.eax = c.esp.wrapping_add(0x44);
    push(c, g, c.eax)?;
    regs::mulr(c, &mut fp, 0, 3);
    regs::addr(c, &mut fp, 2, 0);
    c.eax = c.esi;
    g.set_u32(c.esp.wrapping_add(0x58), regs::lo(c, 1))?;
    g.set_u32(c.esp.wrapping_add(0x5c), regs::lo(c, 2))?;
    regs::end(c, &fp, "placement test");
    call(c, g, MASK, AFTER_MASK)
}

/// `0x1693aa`: the definition BSP's vector test at the result's fraction.
fn after_mask(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.ecx = g.u32(c.esp.wrapping_add(0x484))?;
    regs::load(c, 0, g.u32(c.ebx.wrapping_add(4))?);
    push(c, g, c.eax)?;
    push(c, g, 8)?;
    c.edx = c.ebp.wrapping_add(0x70);
    c.eax = c.esp.wrapping_add(0x68);
    call(c, g, guest_layout::points::COLLISION_VECTOR_TEST.base, AFTER_VECTOR_TEST)
}

/// `0x1693c5`: a hit becomes the result's record.
fn after_vector_test(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if c.eax & 0xff == 0 {
        return miss(c, g);
    }
    c.eax = low16(c.eax, g.u16(c.esp.wrapping_add(0x6e))?);
    c.ecx = u32::MAX;
    g.set_u32(c.ebx, 3)?;
    if c.eax as u16 == u16::MAX {
        c.eax = DEFAULT_MATERIAL;
    } else {
        c.eax = c.eax as u16 as i16 as i32 as u32;
        c.edx = c.eax.wrapping_add(c.eax.wrapping_mul(4));
        c.eax = g.u32(STRUCTURE)?;
        c.eax = g.u32(c.eax.wrapping_add(0x10))?;
        c.eax = c.eax.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(8);
    }
    c.edx = low16(c.edx, g.u16(c.eax)?);
    g.set_u16(c.ebx.wrapping_add(0x24), c.edx as u16)?;
    g.set_u32(c.ebx.wrapping_add(0x38), c.ecx)?;
    g.set_u32(c.ebx.wrapping_add(0x40), c.ecx)?;
    c.ecx = c.edi;
    c.edx = c.esp.wrapping_add(0x58);
    c.eax = c.ebx;
    g.set_u32(c.ebx.wrapping_add(0x3c), c.esi)?;
    call(c, g, RECORD, AFTER_RECORD)
}
