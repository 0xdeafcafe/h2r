//! `0x0014a8e0`: an object's hit on a render model with lighting blocks
//! resolved to the triangle under it. Stack: the object record, the render
//! model's tag handle, the hit block it fills; `ret 12`, `al` the answer.
//! The hit's fields start at -1; the record's model and region pick a
//! lighting section of the render model; the section's triangles are
//! tested with `0x0011e800` after their vertices are fetched, and the
//! first that holds the record's point fills the hit's region, triangle,
//! weights and node.
//!
//! The body replays retail register, spill and flag producer for each exit
//! with its 0x58-byte frame. Its guest callees (the chain test `0x12de70`,
//! the matrix multiply `0x142700` twice, the model lookups `0x1efb40` and
//! `0x1efd80`, the vertex fetch `0x23ac30` three times and the triangle
//! test) are call transfers resumed at the retail site after each
//! (`guest_layout::points::COLLISION_MODEL_HIT`).
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use crate::queries::abi::regs::low8;
use runtime::{CpuAbi, GuestFault};

pub const SITES: &[u32] = &[
    AFTER_CHAIN,
    AFTER_MATRIX_A,
    AFTER_MATRIX_B,
    AFTER_MODEL,
    AFTER_PARTS,
    AFTER_VERTEX,
    AFTER_TRIANGLE,
];
const AFTER_CHAIN: u32 = 0x0014_a9a3;
const AFTER_MATRIX_A: u32 = 0x0014_aa0c;
const AFTER_MATRIX_B: u32 = 0x0014_aa24;
const AFTER_MODEL: u32 = 0x0014_aa31;
const AFTER_PARTS: u32 = 0x0014_aa45;
const AFTER_VERTEX: u32 = 0x0014_ab6d;
const AFTER_TRIANGLE: u32 = 0x0014_ab93;

/// The guest functions the body calls.
pub const CHAIN: u32 = 0x0012_de70;
pub const MATRIX: u32 = 0x0014_2700;
pub const MODEL: u32 = 0x001e_fb40;
pub const PARTS: u32 = 0x001e_fd80;
pub const VERTEX: u32 = 0x0023_ac30;
pub const TRIANGLE: u32 = 0x0011_e800;

/// The tag data table and the object table header.
const TAGS: u32 = 0x004e_3b44;
const OBJECTS: u32 = 0x004e_0300;
const FRAME: u32 = 0x58;

type Fault<T> = std::result::Result<T, GuestFault>;

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

/// `movsx r32, r/m16`.
fn sx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

fn signed(v: u32) -> i32 {
    v as i32
}

/// The entry and every resume site.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        p if p == guest_layout::points::COLLISION_MODEL_HIT.base => entry(c, g),
        AFTER_CHAIN => after_chain(c, g),
        AFTER_MATRIX_A => after_matrix_a(c, g),
        AFTER_MATRIX_B => after_matrix_b(c, g),
        AFTER_MODEL => after_model(c, g),
        AFTER_PARTS => after_parts(c, g),
        AFTER_VERTEX => after_vertex(c, g),
        AFTER_TRIANGLE => after_triangle(c, g),
        _ => unimplemented!("collision: model hit: entered at {pc:#x}"),
    }
}

/// `0x14ac48`: the byte in the third argument's slot is the answer.
fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let answer = g.u8(at(c.esp, 0x74))?;
    c.eax = low8(c.eax, answer);
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    add_flags(c, c.esp, FRAME);
    c.esp = c.esp.wrapping_add(FRAME);
    ret(g, c, 0xc)
}

/// The object's model block: `[objects + 0x44] + 12 * handle`, word `+8`.
fn model_block(c: &mut CpuAbi, g: &mut impl Memory) -> Fault<u32> {
    c.eax = g.u32(at(c.edi, 0x40))? & 0xffff;
    c.edx = c.eax.wrapping_mul(3);
    c.eax = g.u32(OBJECTS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    g.u32(at(c.ecx, c.edx.wrapping_mul(4).wrapping_add(8)))
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.esp = c.esp.wrapping_sub(FRAME);
    c.ecx = g.u32(TAGS)?;
    c.eax = u32::MAX;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x6c))?;
    for k in [0x18, 8, 0x14, 0x20, 0x24, 0x28, 0xc, 0x10] {
        g.set_u32(at(c.ebp, k), c.eax)?;
    }
    c.eax = (g.u32(at(c.esp, 0x68))? & 0xffff) << 4;
    c.ebx = g.u32(at(c.eax, c.ecx).wrapping_add(8))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(at(c.esp, 0x6c))?;
    c.ecx = model_block(c, g)?;
    let sp = c.esp;
    c.eax = sx16(g.u16(at(c.ecx, 0x11a))?).wrapping_add(c.ecx);
    c.ecx = sx16(g.u16(at(c.edi, 0x44))?);
    let byte = g.u8(at(c.ecx, c.eax))?;
    g.set_u8(at(sp, 0x74), 0)?;
    if byte != 0xff {
        c.esi = sx16(g.u16(at(c.edi, 0x44))?);
        c.eax = g.u8(at(c.esi, c.eax))? as i8 as i32 as u32;
        c.edx = g.u32(at(c.ebx, 0x20))?;
        c.ecx <<= 4;
        c.ecx = g.u32(at(c.ecx, c.edx).wrapping_add(0xc))?;
        c.eax <<= 4;
        c.edx = sx16(g.u16(at(c.ecx, c.eax).wrapping_add(0xc))?);
        g.set_u32(at(c.ebp, 0x14), c.edx)?;
    } else {
        g.set_u32(at(c.ebp, 0x14), 0xff)?;
    }
    c.eax = g.u32(at(c.ebp, 0x14))?;
    if c.eax == 0xff {
        return exit(c, g);
    }
    c.edx = g.u32(at(c.ebx, 0x28))?;
    c.eax = c.eax.wrapping_mul(0x5c).wrapping_add(c.edx);
    c.ecx = g.u32(at(c.ebx, 0x18))?;
    g.set_u32(at(sp, 0x28), c.ecx)?;
    g.set_u32(at(sp, 0x14), c.eax)?;
    c.ecx = at(c.eax, 0x38);
    c.eax = 3;
    call(c, g, CHAIN, AFTER_CHAIN)
}

/// `0x14a9a3`: the chain test answered.
fn after_chain(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if c.eax & 0xff == 0 {
        return exit(c, g);
    }
    let sp = c.esp;
    c.esi = model_block(c, g)?;
    c.eax = at(c.edi, 8);
    c.edx = g.u32(c.eax)?;
    c.ecx = g.u32(at(c.eax, 4))?;
    g.set_u32(at(sp, 0x38), c.edx)?;
    c.edx = g.u32(at(c.eax, 8))?;
    g.set_u32(at(sp, 0x3c), c.ecx)?;
    c.ecx = sx16(g.u16(at(c.esi, 0x114))?);
    g.set_u32(at(sp, 0x40), c.edx)?;
    let product = u64::from(0x4ec4_ec4fu32) * u64::from(c.ecx);
    c.eax = product as u32;
    c.edx = ((product >> 32) as u32) >> 4;
    if signed(c.edx) <= 0 {
        return matrix_done(c, g);
    }
    c.ecx = sx16(g.u16(at(c.edi, 0x46))?);
    c.edx = sx16(g.u16(at(c.esi, 0x116))?);
    c.ecx = c.ecx.wrapping_mul(0x34);
    c.edx = c.edx.wrapping_add(c.esi);
    c.ecx = c.ecx.wrapping_add(c.edx);
    c.edx = at(sp, 0x38);
    c.esi = at(c.edi, 8);
    call(c, g, MATRIX, AFTER_MATRIX_A)
}

/// `0x14aa0c`: the first matrix product returned.
fn after_matrix_a(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = sx16(g.u16(at(c.edi, 0x46))?);
    c.ecx = g.u32(at(c.ebx, 0x4c))?;
    c.eax = c.eax.wrapping_mul(3) << 5;
    c.ecx = at(c.eax, c.ecx).wrapping_add(0x28);
    c.esi = c.edx;
    call(c, g, MATRIX, AFTER_MATRIX_B)
}

/// `0x14aa24`: the second matrix product returned, or none was needed.
fn after_matrix_b(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    matrix_done(c, g)
}

fn matrix_done(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(at(c.edi, 0x40))?;
    push(c, g, c.eax)?;
    c.esi = at(c.esp, 0x48);
    call(c, g, MODEL, AFTER_MODEL)
}

/// `0x14aa31`: the model lookup answered.
fn after_model(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if c.eax & 0xff == 0 {
        return exit(c, g);
    }
    c.edx = g.u32(at(c.edi, 0x48))?;
    push(c, g, c.edx)?;
    c.eax = c.esi;
    push(c, g, c.eax)?;
    call(c, g, PARTS, AFTER_PARTS)
}

/// `0x14aa45`: the model's parts, in `eax`.
fn after_parts(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let sp = c.esp;
    c.ecx = g.u32(at(c.ebp, 0x14))?;
    c.edx = g.u32(at(c.ebx, 0x80))?;
    g.set_u32(at(sp, 0x10), c.eax)?;
    c.eax = at(c.edx, c.ecx.wrapping_mul(8));
    c.ecx = g.u32(at(sp, 0x14))?;
    c.ecx = g.u32(at(c.ecx, 0x34))?;
    c.edx = g.u32(at(c.ecx, 0x64))?;
    g.set_u32(at(sp, 0x20), c.eax)?;
    if signed(c.edx) <= 0 {
        return exit(c, g);
    }
    c.esi = g.u32(at(c.ecx, 0x68))?;
    c.ecx = 0;
    c.eax = sx16(g.u16(at(c.edi, 0x46))?);
    loop {
        c.ebx = u32::from(g.u8(at(c.ecx, c.esi))?);
        if c.ebx == c.eax {
            break;
        }
        c.ecx = c.ecx.wrapping_add(1);
        if signed(c.ecx) >= signed(c.edx) {
            return exit(c, g);
        }
    }
    if c.ecx == u32::MAX {
        return exit(c, g);
    }
    c.edx = g.u32(at(sp, 0x20))?;
    c.ebx = g.u32(at(c.edx, 4))?;
    c.eax = g.u32(at(sp, 0x10))?;
    c.esi = g.u32(at(c.eax, 0x10))?;
    c.ecx <<= 4;
    c.edx = g.u32(at(c.ecx, c.ebx))?;
    c.ecx = at(c.ecx, c.ebx);
    g.set_u32(at(sp, 0x18), c.ecx)?;
    if c.edx != c.esi {
        return exit(c, g);
    }
    c.edx = g.u32(at(c.edi, 0x4c))?;
    c.esi = g.u32(at(c.ecx, 4))?;
    c.esi = at(c.esi, c.edx.wrapping_mul(8));
    c.edx = g.u32(at(c.esi, 4))?;
    g.set_u32(at(sp, 0x2c), c.esi)?;
    c.esi = sx16(g.u16(at(c.esi, 2))?).wrapping_add(c.edx);
    g.set_u32(at(sp, 0x1c), c.edx)?;
    if signed(c.edx) >= signed(c.esi) {
        return exit(c, g);
    }
    scan(c, g)
}

/// `0x14aaf0`: the triangles of the section, one index at a time. `edx` is
/// the index, `ecx` the section record, `eax` the model's parts.
fn scan(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    loop {
        let sp = c.esp;
        if signed(c.edx) >= 0 && signed(c.edx) < signed(g.u32(at(c.ecx, 8))?) {
            c.esi = g.u32(at(c.ecx, 0xc))?;
            c.ebx = at(c.esi, c.edx.wrapping_mul(8));
            c.esi = g.u32(at(c.ebx, 4))?;
            g.set_u32(at(sp, 0x30), c.ebx)?;
            if c.esi == u32::MAX {
                return exit(c, g);
            }
            if signed(c.esi) < signed(g.u32(c.eax)?) {
                c.ecx = g.u32(at(c.edi, 0x54))?;
                c.eax = g.u32(at(c.eax, 4))?;
                c.ecx &= 0x7fff;
                if g.u16(at(c.eax, c.esi.wrapping_mul(8)))? == c.ecx as u16 {
                    c.edx = g.u32(at(sp, 0x14))?;
                    c.edx = g.u32(at(c.edx, 0x34))?;
                    c.eax = u32::from(g.u16(c.ebx)?);
                    c.ecx = g.u32(at(c.edx, 0x24))?;
                    c.eax = at(c.ecx, c.eax.wrapping_mul(2));
                    g.set_u32(at(sp, 0x20), c.edx)?;
                    g.set_u32(at(sp, 0x24), c.eax)?;
                    c.esi = 0;
                    c.ebx = at(sp, 0x44);
                    return vertex(c, g);
                }
                c.ecx = g.u32(at(sp, 0x18))?;
            }
        }
        c.eax = g.u32(at(sp, 0x2c))?;
        c.esi = sx16(g.u16(at(c.eax, 2))?);
        c.ebx = g.u32(at(c.eax, 4))?;
        c.edx = c.edx.wrapping_add(1);
        c.esi = c.esi.wrapping_add(c.ebx);
        g.set_u32(at(sp, 0x1c), c.edx)?;
        if signed(c.edx) >= signed(c.esi) {
            return exit(c, g);
        }
        c.eax = g.u32(at(sp, 0x10))?;
    }
}

/// `0x14ab55`: fetch the triangle's vertex `esi` into the buffer at `ebx`.
fn vertex(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.ecx = g.u32(at(c.esp, 0x24))?;
    c.eax = u32::from(g.u16(at(c.ecx, c.esi.wrapping_mul(2)))?);
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esp, 0x2c))?;
    c.edi = at(c.esp, 0x38);
    c.ecx = c.ebx;
    call(c, g, VERTEX, AFTER_VERTEX)
}

/// `0x14ab6d`: a vertex fetched; after the third, the triangle test.
fn after_vertex(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.esi = c.esi.wrapping_add(1);
    c.ebx = c.ebx.wrapping_add(0xc);
    if signed(c.esi) < 3 {
        c.edx = g.u32(at(c.esp, 0x20))?;
        return vertex(c, g);
    }
    c.ecx = at(c.ebp, 0x34);
    push(c, g, c.ecx)?;
    c.edx = at(c.ebp, 0x30);
    push(c, g, c.edx)?;
    c.ecx = at(c.esp, 0x64);
    c.edx = at(c.esp, 0x58);
    c.eax = at(c.esp, 0x4c);
    c.esi = at(c.esp, 0x40);
    call(c, g, TRIANGLE, AFTER_TRIANGLE)
}

/// `0x14ab93`: the triangle test answered.
fn after_triangle(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let sp = c.esp;
    if c.eax & 0xff != 0 {
        return hit(c, g);
    }
    c.edx = g.u32(at(sp, 0x1c))?;
    c.edi = g.u32(at(sp, 0x6c))?;
    c.ecx = g.u32(at(sp, 0x18))?;
    // 0x14aba3: the next triangle of the section.
    c.eax = g.u32(at(sp, 0x2c))?;
    c.esi = sx16(g.u16(at(c.eax, 2))?);
    c.ebx = g.u32(at(c.eax, 4))?;
    c.edx = c.edx.wrapping_add(1);
    c.esi = c.esi.wrapping_add(c.ebx);
    g.set_u32(at(sp, 0x1c), c.edx)?;
    if signed(c.edx) >= signed(c.esi) {
        return exit(c, g);
    }
    c.eax = g.u32(at(sp, 0x10))?;
    scan(c, g)
}

/// `0x14abcb`: the triangle holds the point: fill the hit.
fn hit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let sp = c.esp;
    c.eax = g.u32(at(sp, 0x6c))?;
    g.set_u32(at(c.ebp, 0x18), u32::MAX)?;
    c.ecx = g.u32(at(c.eax, 0x40))?;
    c.eax = g.u32(at(sp, 0x20))?;
    c.edx = 0;
    g.set_u32(at(c.ebp, 8), c.ecx)?;
    g.set_u32(at(c.ebp, 0x20), c.edx)?;
    c.esi = g.u32(c.eax)?;
    g.set_u8(at(sp, 0x74), 1)?;
    if signed(c.esi) > 0 {
        c.eax = g.u32(at(c.eax, 4))?;
        c.edi = g.u32(at(c.ebp, 0x24))?;
        c.eax = at(c.eax, 6);
        loop {
            c.ecx = u32::from(g.u16(c.eax)?);
            if signed(c.edi) >= signed(c.ecx) {
                c.ebx = u32::from(g.u16(at(c.eax, 2))?);
                c.ebx = c.ebx.wrapping_add(c.ecx);
                if signed(c.edi) < signed(c.ebx) {
                    g.set_u32(at(c.ebp, 0x20), c.edx)?;
                    break;
                }
            }
            c.edx = c.edx.wrapping_add(1);
            c.eax = at(c.eax, 0x48);
            if signed(c.edx) >= signed(c.esi) {
                break;
            }
        }
    }
    c.eax = g.u32(at(sp, 0x30))?;
    c.edx = u32::from(g.u16(c.eax)?);
    c.ecx = g.u32(at(sp, 0x70))?;
    g.set_u32(at(c.ebp, 0x24), c.edx)?;
    c.eax = u32::from(g.u16(at(c.eax, 2))?);
    c.edx = g.u32(at(sp, 0x6c))?;
    g.set_u32(at(c.ebp, 0xc), c.ecx)?;
    c.ecx = g.u32(at(sp, 0x34))?;
    g.set_u32(at(c.ebp, 0x28), c.eax)?;
    c.eax = sx16(g.u16(at(c.edx, 0x44))?);
    g.set_u32(at(c.ebp, 0x1c), c.eax)?;
    g.set_u32(at(c.ebp, 0x2c), c.ecx)?;
    exit(c, g)
}
