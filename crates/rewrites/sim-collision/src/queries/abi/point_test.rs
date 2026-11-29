//! `0x00168f40`: whether a point is blocked: the structure leaf's cluster
//! and its plane or sound-surface test, the cluster's object lists and the
//! object spatial walk (stack: flags, point, two ignored handles; AL).
//! The body replays retail register for register, with each guest call a
//! call transfer resumed at the retail site after it
//! (`guest_layout::points::COLLISION_POINT_TEST`).
use super::regs::{self, low8};
use crate::glue::{Memory, add_flags, call, pop, push, ret};
use runtime::{CpuAbi, GuestFault, TransferAbi};
use std::cmp::Ordering;

type Out = Result<TransferAbi, GuestFault>;

const ENTRY: u32 = 0x0016_8f40;
/// The collision BSP.
const COLLISION_BSP: u32 = 0x004e_033c;
/// The active structure.
const STRUCTURE: u32 = 0x004e_0348;
/// The scenario's structure block (`+0x34c` the surface table).
const SCENARIO: u32 = 0x004e_0350;

/// One cluster object list's test; `eax` the item, stack: flags, `ebx` the point.
const LIST_TEST: u32 = 0x0016_8d60;
/// The flags' object-type mask in `eax`.
const TYPE_MASK: u32 = 0x0016_b500;
/// The object walk's first and next items.
const WALK_FIRST: u32 = 0x000b_8940;
const WALK_NEXT: u32 = 0x000b_89b0;
/// One object's blocking test.
const OBJECT_TEST: u32 = 0x0016_8e20;

const AFTER_LEAF: u32 = 0x0016_8f5f;
const AFTER_LIST: u32 = 0x0016_9062;
const AFTER_MASK: u32 = 0x0016_90a2;
const AFTER_FIRST: u32 = 0x0016_90be;
const AFTER_OBJECT: u32 = 0x0016_915a;
const AFTER_NEXT: u32 = 0x0016_916c;
pub const SITES: &[u32] = &[AFTER_LEAF, AFTER_LIST, AFTER_MASK, AFTER_FIRST, AFTER_OBJECT, AFTER_NEXT];

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Out {
    match pc {
        ENTRY => entry(c, g),
        AFTER_LEAF => after_leaf(c, g),
        AFTER_LIST => after_list(c, g),
        AFTER_MASK => after_mask(c, g),
        AFTER_FIRST => {
            if c.eax == u32::MAX {
                return end(c, g);
            }
            c.esi &= 0xffff;
            candidate(c, g)
        }
        AFTER_OBJECT => {
            if c.eax & 0xff != 0 {
                return found(c, g);
            }
            next(c, g)
        }
        AFTER_NEXT => {
            if c.eax != u32::MAX {
                return candidate(c, g);
            }
            end(c, g)
        }
        _ => unimplemented!("collision: point test: entered at {pc:#x}"),
    }
}

/// `add esp, 8; ret 10h`.
fn leave(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    add_flags(c, c.esp, 8);
    c.esp = c.esp.wrapping_add(8);
    ret(g, c, 0x10)
}

/// `0x169191`: the pops with AL as it stands.
fn pops(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.esi = pop(c, g)?;
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    leave(c, g)
}

/// `0x169175`: AL is the found byte.
fn end(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.eax = low8(c.eax, g.u8(c.esp.wrapping_add(0x20))?);
    pops(c, g)
}

/// `0x169183`: an object blocks the point.
fn found(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.esi = pop(c, g)?;
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.eax = low8(c.eax, 1);
    c.ebx = pop(c, g)?;
    leave(c, g)
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.esp = c.esp.wrapping_sub(8);
    c.ecx = g.u32(COLLISION_BSP)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(c.esp.wrapping_add(0x18))?;
    c.ebx = low8(c.ebx, 0);
    push(c, g, c.edi)?;
    c.edx = c.ebp;
    c.eax = 0;
    g.set_u8(c.esp.wrapping_add(0x1c), c.ebx as u8)?;
    call(c, g, guest_layout::points::COLLISION_POINT_TO_LEAF.base, AFTER_LEAF)
}

/// `0x168f5f`: the leaf is in EAX.
fn after_leaf(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.edi = u32::MAX;
    if c.eax == c.edi {
        c.edi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        c.eax = low8(c.eax, 1);
        c.ebx = pop(c, g)?;
        return leave(c, g);
    }
    c.ecx = g.u32(c.esp.wrapping_add(0x18))?;
    push(c, g, c.esi)?;
    c.esi = c.ecx & 2;
    if c.esi == 0 && c.ecx & 0xc == 0 {
        c.eax = low8(c.eax, c.ebx as u8);
        return pops(c, g);
    }
    c.edx = g.u32(STRUCTURE)?;
    c.ebx = g.u32(c.edx.wrapping_add(0x30))?;
    c.ebx = g.u16(c.ebx.wrapping_add(c.eax.wrapping_mul(8)))? as i16 as i32 as u32;
    g.set_u32(c.esp.wrapping_add(0x10), c.ebx)?;
    if c.esi != 0 {
        c.esi = g.u32(c.edx.wrapping_add(0xa0))?;
        c.eax = c.ebx.wrapping_mul(0xb0).wrapping_add(c.esi);
        c.eax = g.u8(c.eax.wrapping_add(0x70))? as i8 as i32 as u32;
        if c.eax & 0xff != 0xff {
            if (c.eax as u8 as i8) < 0 {
                // A plane of the structure's table.
                c.esi = g.u32(c.edx.wrapping_add(0x68))?;
                c.eax &= 0x7f;
                c.eax = c.eax.wrapping_add(c.eax.wrapping_mul(2));
                let row = c.esi.wrapping_add(c.eax.wrapping_mul(8));
                let word = g.u16(row.wrapping_add(2))?;
                c.eax = row;
                if word != c.edi as u16 && behind_plane(c, g)? {
                    g.set_u8(c.esp.wrapping_add(0x20), 1)?;
                }
            } else {
                // A surface of the scenario's table.
                c.esi = g.u32(SCENARIO)?;
                c.esi = g.u32(c.esi.wrapping_add(0x34c))?;
                c.eax &= 0x7f;
                c.eax <<= 4;
                if g.u16(c.eax.wrapping_add(c.esi).wrapping_add(0xc))? != c.edi as u16 {
                    g.set_u8(c.esp.wrapping_add(0x20), 1)?;
                }
            }
        }
    }
    after_planes(c, g)
}

/// `0x168fce`: `dot(plane, point) - d` below zero.
fn behind_plane(c: &mut CpuAbi, g: &mut impl Memory) -> Result<bool, GuestFault> {
    let mut fp = regs::begin(c, "point test");
    let at = |base: u32, off: u32| base.wrapping_add(off);
    regs::load(c, 0, g.u32(at(c.eax, 0xc))?);
    regs::mulss(c, &mut fp, 0, g.u32(at(c.ebp, 8))?);
    regs::load(c, 1, g.u32(at(c.eax, 8))?);
    regs::mulss(c, &mut fp, 1, g.u32(at(c.ebp, 4))?);
    regs::addr(c, &mut fp, 0, 1);
    regs::load(c, 1, g.u32(at(c.eax, 4))?);
    regs::mulss(c, &mut fp, 1, g.u32(c.ebp)?);
    regs::addr(c, &mut fp, 0, 1);
    regs::subss(c, &mut fp, 0, g.u32(at(c.eax, 0x10))?);
    c.xmm[1] = [0; 16];
    let behind = fp.comiss(0, regs::lo(c, 0)) == Some(Ordering::Greater);
    regs::end(c, &fp, "point test");
    Ok(behind)
}

/// `0x169021`: the cluster's object lists.
fn after_planes(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if c.ecx & 4 != 0 {
        let found = g.u8(c.esp.wrapping_add(0x20))?;
        c.eax = low8(c.eax, found);
        if found == 0 {
            c.edi = g.u32(c.edx.wrapping_add(0xa0))?;
            c.esi = c.ebx.wrapping_mul(0xb0);
            c.eax = g.u32(c.esi.wrapping_add(c.edi).wrapping_add(0x98))?;
            c.esi = c.esi.wrapping_add(c.edi);
            c.edi = 0;
            if (c.eax as i32) > 0 {
                return list_call(c, g);
            }
        }
    }
    objects(c, g)
}

/// `0x169050`: one list item's test.
fn list_call(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.edx = g.u32(c.esi.wrapping_add(0x9c))?;
    c.eax = g.u16(c.edx.wrapping_add(c.edi.wrapping_mul(2)))? as i16 as i32 as u32;
    push(c, g, c.ecx)?;
    c.ebx = c.ebp;
    call(c, g, LIST_TEST, AFTER_LIST)
}

fn after_list(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.ecx = g.u32(c.esp.wrapping_add(0x1c))?;
    if c.eax & 0xff != 0 {
        g.set_u8(c.esp.wrapping_add(0x20), 1)?;
    } else {
        c.eax = g.u32(c.esi.wrapping_add(0x98))?;
        c.edi = c.edi.wrapping_add(1);
        if (c.edi as i32) < (c.eax as i32) {
            return list_call(c, g);
        }
    }
    c.ebx = g.u32(c.esp.wrapping_add(0x10))?;
    objects(c, g)
}

/// `0x169080`: the object walk when the flags ask for objects and nothing
/// blocks yet.
fn objects(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    let found = g.u8(c.esp.wrapping_add(0x20))?;
    c.eax = low8(c.eax, found);
    if c.ecx & 8 == 0 || found != 0 {
        return pops(c, g);
    }
    g.set_u32(c.esp.wrapping_add(0x10), 0)?;
    call(c, g, TYPE_MASK, AFTER_MASK)
}

fn after_mask(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.esi = (c.ecx >> 4) & 0x1fff;
    c.edi = c.eax;
    c.eax = c.esp.wrapping_add(0x10);
    push(c, g, c.eax)?;
    push(c, g, c.ebx)?;
    c.ebx = c.esp.wrapping_add(0x1c);
    call(c, g, WALK_FIRST, AFTER_FIRST)
}

/// `0x1690d0`: one object of the walk, in EAX with its record at
/// `[esp + 10h]`.
fn candidate(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.edx = g.u32(c.esp.wrapping_add(0x10))?;
    let shift = g.u8(c.edx)?;
    c.ecx = low8(c.ecx, shift);
    c.ebx = 1u32 << (shift & 31);
    if c.esi & c.ebx == 0 {
        return next(c, g);
    }
    c.ecx = u32::from(g.u16(c.edx.wrapping_add(2))?);
    c.ecx &= c.edi;
    if c.ecx & 0xffff != 0 {
        return next(c, g);
    }
    let mut fp = regs::begin(c, "point test");
    let at = |base: u32, off: u32| base.wrapping_add(off);
    regs::load(c, 0, g.u32(at(c.edx, 4))?);
    regs::subss(c, &mut fp, 0, g.u32(c.ebp)?);
    regs::load(c, 1, g.u32(at(c.edx, 8))?);
    regs::subss(c, &mut fp, 1, g.u32(at(c.ebp, 4))?);
    regs::load(c, 2, g.u32(at(c.edx, 0xc))?);
    regs::subss(c, &mut fp, 2, g.u32(at(c.ebp, 8))?);
    regs::load(c, 3, g.u32(at(c.edx, 0x10))?);
    regs::movaps(c, 4, 0);
    regs::mulr(c, &mut fp, 4, 0);
    regs::movaps(c, 0, 1);
    regs::mulr(c, &mut fp, 0, 1);
    regs::addr(c, &mut fp, 4, 0);
    regs::movaps(c, 0, 2);
    regs::mulr(c, &mut fp, 0, 2);
    regs::addr(c, &mut fp, 4, 0);
    regs::movaps(c, 0, 3);
    regs::mulr(c, &mut fp, 0, 3);
    // comiss xmm0, xmm4; jb: the radius squared below the distance squared
    // (or unordered) is a miss.
    let within = matches!(fp.comiss(regs::lo(c, 0), regs::lo(c, 4)), Some(Ordering::Greater | Ordering::Equal));
    regs::end(c, &fp, "point test");
    if !within {
        return next(c, g);
    }
    c.edx = g.u32(c.esp.wrapping_add(0x24))?;
    if c.eax == c.edx {
        return next(c, g);
    }
    c.ecx = g.u32(c.esp.wrapping_add(0x28))?;
    if c.eax == c.ecx {
        return next(c, g);
    }
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    c.edx = g.u32(c.esp.wrapping_add(0x24))?;
    push(c, g, c.ebp)?;
    push(c, g, c.edx)?;
    push(c, g, 1)?;
    push(c, g, c.eax)?;
    call(c, g, OBJECT_TEST, AFTER_OBJECT)
}

/// `0x16915e`: the walk's next item.
fn next(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.eax = c.esp.wrapping_add(0x10);
    push(c, g, c.eax)?;
    c.ebx = c.esp.wrapping_add(0x18);
    call(c, g, WALK_NEXT, AFTER_NEXT)
}
