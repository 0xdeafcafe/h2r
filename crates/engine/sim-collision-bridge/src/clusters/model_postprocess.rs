//! Collision-model tag postprocessing. Each permutation pairs its physics
//! slots with consecutive BSPs, including slots for empty geometry.
use crate::glue::{Memory, Result, add_flags, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault};
use sim_collision::bsp_physics::{self, Assignment, PhysicsSlot};

type Fault<T> = std::result::Result<T, GuestFault>;

pub const ENTRY: u32 = 0x0021_22b0;
pub const SITES: &[u32] = &[];
const TAG_DATA: u32 = 0x004e_3b44;

/// The tag slot's field packing and the three concrete Havok types.
pub struct Slot<'a, M>(pub &'a mut M, pub u32);

impl<M: Memory> PhysicsSlot for Slot<'_, M> {
    type Error = GuestFault;

    fn code(&mut self) -> Fault<u32> {
        self.0.u32(self.1.wrapping_add(0x68))
    }

    fn assign(&mut self, field: Assignment) -> Fault<()> {
        use Assignment::*;
        let base = self.1;
        let word = |off| base.wrapping_add(off);
        match field {
            Bsp(v) => self.0.set_u32(word(0x0c), v),
            ShapeUserData(v) => self.0.set_u32(word(8), v),
            ShapeType => self.0.set_u32(base, 0x0045_6194),
            ShapeRefs(v) => self.0.set_u16(word(6), v),
            CollectionUserData(v) => self.0.set_u32(word(0x58), v),
            Child(v) => self.0.set_u32(word(0x5c), v),
            Code(v) => self.0.set_u32(word(0x60), v),
            CollectionType => self.0.set_u32(word(0x50), 0x0045_5f58),
            CollectionRefs(v) => self.0.set_u16(word(0x56), v),
            InitialTreeRefs(v) | TreeRefs(v) => self.0.set_u16(word(0x46), v),
            InitialTreeType | TreeType => self.0.set_u32(word(0x40), 0x0045_5540),
            TreeUserData(v) => self.0.set_u32(word(0x48), v),
            Collection(v) => self.0.set_u32(word(0x4c), v),
        }
    }

    fn retain_collection(&mut self) -> Fault<()> {
        let at = self.1.wrapping_add(0x56);
        let count = self.0.u16(at)?;
        self.0.set_u16(at, count.wrapping_add(1))
    }
}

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
    loop {
        c.edx = g.u32(c.esi.wrapping_add(8))?;
        let shapes = g.u32(c.esi.wrapping_add(0x10))?;
        let bsp = c.ebx.wrapping_add(c.edx).wrapping_add(4);
        let shape = shapes.wrapping_add(c.ebp);
        // Preserve the caller's stack spill, including possible aliases.
        g.set_u32(c.esp.wrapping_sub(4), 0x0021_2326)?;
        let surfaces = g.u32(bsp.wrapping_add(0x28))? as i32;
        bsp_physics::fixup(&mut Slot(g, shape), shape, bsp, surfaces)?;

        c.eax = g.u32(c.esi.wrapping_add(0xc))?;
        c.edi = c.edi.wrapping_add(1);
        c.ebx = c.ebx.wrapping_add(0x44);
        c.ebp = c.ebp.wrapping_add(0x70);
        sub_flags(c, c.edi, c.eax, 32);
        if !lt(c.edi, c.eax) {
            break;
        }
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

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    debug_assert_eq!(pc, ENTRY);
    entry(c, g)
}
