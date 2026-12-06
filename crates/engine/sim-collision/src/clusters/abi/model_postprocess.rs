//! `0x002122b0`, the collision-model tag's post-process (`docs/formats/tags/collision.md`,
//! "BSP physics"): for each region's each permutation, the callee `0x246c60`
//! builds one Havok slot per BSP physics block. The loop's indices live in
//! the frame; the body replays them in place, register, flag and stack
//! effect for effect, with each callee as a call transfer resumed at its
//! retail site (the pattern of [`super::bsp_switch`]).
use crate::glue::{Memory, Result, add_flags, call, logic_flags, pop, push, ret, sub_flags};
use runtime::CpuAbi;

pub const ENTRY: u32 = 0x0021_22b0;
pub const SITES: &[u32] = &[AFTER_BUILD];
const AFTER_BUILD: u32 = 0x0021_2326;
/// Builds one BSP physics slot (EAX the physics block, ECX the slot).
const BUILD: u32 = 0x0024_6c60;
/// The tag data table the handle indexes.
const TAG_DATA: u32 = 0x004e_3b44;

fn lt(a: u32, b: u32) -> bool {
    (a as i32) < (b as i32)
}

fn le(a: u32, b: u32) -> bool {
    (a as i32) <= (b as i32)
}

fn slot(c: &CpuAbi, at: u32) -> u32 {
    c.esp.wrapping_add(at)
}

/// `0x2122b0`: EAX is the tag handle.
fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let before = c.esp;
    c.esp = c.esp.wrapping_sub(0x18);
    sub_flags(c, before, 0x18, 32);
    c.ecx = g.u32(TAG_DATA)?;
    c.eax &= 0xffff;
    c.eax <<= 4;
    c.ecx = g.u32(c.eax.wrapping_add(c.ecx).wrapping_add(8))?;
    c.eax = g.u32(c.ecx.wrapping_add(0x1c))?;
    push(c, g, c.edi)?;
    c.edi = 0;
    sub_flags(c, c.eax, c.edi, 32);
    g.set_u32(slot(c, 0x18), c.ecx)?;
    g.set_u32(slot(c, 0x10), c.edi)?;
    if le(c.eax, c.edi) {
        return exit(c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    g.set_u32(slot(c, 0x10), c.edi)?;
    push(c, g, c.esi)?;
    region_head(c, g)
}

/// `0x2122e2`: a region; EAX its array, `[esp+0x14]` its byte offset.
fn region_head(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(c.ecx.wrapping_add(0x20))?;
    c.esi = g.u32(slot(c, 0x14))?;
    c.edx = g.u32(c.eax.wrapping_add(c.esi).wrapping_add(4))?;
    add_flags(c, c.eax, c.esi);
    c.eax = c.eax.wrapping_add(c.esi);
    sub_flags(c, c.edx, c.edi, 32);
    g.set_u32(slot(c, 0x20), c.eax)?;
    g.set_u32(slot(c, 0x18), c.edi)?;
    if le(c.edx, c.edi) {
        return region_end(c, g);
    }
    g.set_u32(slot(c, 0x10), c.edi)?;
    permutation(c, g)
}

/// `0x212300`: a permutation; `[esp+0x10]` its byte offset.
fn permutation(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.esi = g.u32(c.eax.wrapping_add(8))?;
    c.ebx = g.u32(slot(c, 0x10))?;
    c.edx = g.u32(c.esi.wrapping_add(c.ebx).wrapping_add(0xc))?;
    add_flags(c, c.esi, c.ebx);
    c.esi = c.esi.wrapping_add(c.ebx);
    sub_flags(c, c.edx, c.edi, 32);
    if le(c.edx, c.edi) {
        return permutation_end(c, g);
    }
    c.ebp = 0;
    c.ebx = 0;
    build(c, g)
}

/// `0x212315`: one BSP physics slot.
fn build(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edx = g.u32(c.esi.wrapping_add(8))?;
    c.ecx = g.u32(c.esi.wrapping_add(0x10))?;
    c.eax = c.ebx.wrapping_add(c.edx).wrapping_add(4);
    add_flags(c, c.ecx, c.ebp);
    c.ecx = c.ecx.wrapping_add(c.ebp);
    call(c, g, BUILD, AFTER_BUILD)
}

/// `0x212326`: the build returned.
fn after_build(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(c.esi.wrapping_add(0xc))?;
    c.edi = c.edi.wrapping_add(1);
    c.ebx = c.ebx.wrapping_add(0x44);
    c.ebp = c.ebp.wrapping_add(0x70);
    sub_flags(c, c.edi, c.eax, 32);
    if lt(c.edi, c.eax) {
        return build(c, g);
    }
    c.eax = g.u32(slot(c, 0x20))?;
    c.ecx = g.u32(slot(c, 0x24))?;
    c.edi = 0;
    logic_flags(c, 0);
    permutation_end(c, g)
}

/// `0x21233e`: the permutation index and offset advance.
fn permutation_end(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edx = g.u32(slot(c, 0x18))?;
    c.ebx = g.u32(slot(c, 0x10))?;
    c.esi = g.u32(c.eax.wrapping_add(4))?;
    c.edx = c.edx.wrapping_add(1);
    c.ebx = c.ebx.wrapping_add(0x14);
    sub_flags(c, c.edx, c.esi, 32);
    g.set_u32(slot(c, 0x18), c.edx)?;
    g.set_u32(slot(c, 0x10), c.ebx)?;
    if lt(c.edx, c.esi) {
        return permutation(c, g);
    }
    region_end(c, g)
}

/// `0x212359`: the region index and offset advance.
fn region_end(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(slot(c, 0x1c))?;
    c.esi = g.u32(slot(c, 0x14))?;
    c.edx = g.u32(c.ecx.wrapping_add(0x1c))?;
    c.eax = c.eax.wrapping_add(1);
    c.esi = c.esi.wrapping_add(0xc);
    sub_flags(c, c.eax, c.edx, 32);
    g.set_u32(slot(c, 0x1c), c.eax)?;
    g.set_u32(slot(c, 0x14), c.esi)?;
    if lt(c.eax, c.edx) {
        return region_head(c, g);
    }
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    exit(c, g)
}

/// `0x21237b`: `pop edi; add esp, 0x18; ret`.
fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edi = pop(c, g)?;
    add_flags(c, c.esp, 0x18);
    c.esp = c.esp.wrapping_add(0x18);
    ret(g, c, 0)
}

/// The post-process, from its entry or from its one resume site.
pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => entry(c, g),
        AFTER_BUILD => after_build(c, g),
        _ => unimplemented!("collision: model_postprocess: entered at {pc:#x}"),
    }
}
