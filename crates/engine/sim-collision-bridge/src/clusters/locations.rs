//! The structure-BSP location helpers beside `COLLISION_LOCATION`
//! (`0x11bed0`): small register-exact bodies, each with the guest calls it
//! makes as call transfers resumed at the retail site after each
//! (`docs/engine/sim-collision/collision-queries.md`; the points are in
//! `guest_layout::points`). Every exit leaves the registers, the final flag
//! producer and the stack writes retail leaves.
use crate::glue::{Memory, Result, add_flags, call, inc_flags, logic_flags, pop, push, ret, sub_flags};
use crate::queries::regs::{self, addr, addss, load, low8, low16, mulss, subss};
use runtime::CpuAbi;
use std::cmp::Ordering;

/// The active structure BSP index (`i16`, `-1` for none).
const BSP_INDEX: u32 = 0x0046_86c4;
const BSP_INDEX_WIDE: u32 = 0x0046_86c0;
/// The active structure (tag data).
const ACTIVE: u32 = 0x004e_0348;
/// The collision BSP pointer `COLLISION_POINT_TO_LEAF` walks.
const COLLISION_BSP: u32 = 0x004e_033c;
const WEATHER_BSP: u32 = 0x004e_0340;
const BSP_FOO: u32 = 0x004e_0344;
const RECORDS: u32 = 0x004e_034c;
const STRUCTURE: u32 = 0x004e_0350;
/// The tag data table.
const TAG_DATA: u32 = 0x004e_3b44;
const GAME_GLOBALS: u32 = 0x004e_6948;
const OBJECTS: u32 = 0x004e_0300;

fn logic8(c: &mut CpuAbi, b: u8) {
    logic_flags(c, u32::from(b) << 24 | u32::from(b));
}

fn logic16(c: &mut CpuAbi, w: u16) {
    logic_flags(c, u32::from(w) << 16 | u32::from(w & 0xff));
}

/// The flags `comiss` leaves for its order.
fn comiss_flags(c: &mut CpuAbi, order: Option<Ordering>) {
    let bits = match order {
        Some(Ordering::Greater) => 0,
        Some(Ordering::Less) => 1,
        Some(Ordering::Equal) => 0x40,
        None => 0x45,
    };
    c.eflags = (c.eflags & !0x8d5) | bits;
    c.eflags_defined |= 0x8d5;
}

fn movsx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// `0x11be50`: the guest reset `0x122af0`, then the published pointers and
/// the active index clear.
pub mod structure_reset {
    use super::*;
    pub const ENTRY: u32 = 0x0011_be50;
    pub const SITES: &[u32] = &[AFTER_RESET];
    const RESET: u32 = 0x0012_2af0;
    const AFTER_RESET: u32 = 0x0011_be55;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => call(c, g, RESET, AFTER_RESET),
            AFTER_RESET => {
                c.eax = 0;
                logic_flags(c, 0);
                c.ecx = u32::MAX;
                logic_flags(c, u32::MAX);
                g.set_u32(BSP_INDEX_WIDE, c.ecx)?;
                g.set_u32(STRUCTURE, c.eax)?;
                g.set_u32(RECORDS, c.eax)?;
                g.set_u16(BSP_INDEX, c.ecx as u16)?;
                g.set_u32(ACTIVE, c.eax)?;
                g.set_u32(BSP_FOO, c.eax)?;
                g.set_u32(WEATHER_BSP, c.eax)?;
                g.set_u32(COLLISION_BSP, c.eax)?;
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: structure_reset: entered at {pc:#x}"),
        }
    }
}

/// `0x11be90`: the location record at EAX from the leaf in ECX.
pub mod location_from_leaf {
    use super::*;
    pub const ENTRY: u32 = 0x0011_be90;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: location_from_leaf: entered at {pc:#x}");
        let leaf = c.ecx;
        sub_flags(c, leaf, u32::MAX, 32);
        g.set_u32(c.eax, leaf)?;
        if leaf == u32::MAX {
            c.edx = low16(c.edx, g.u16(BSP_INDEX)?);
            c.ecx = u32::MAX;
            logic_flags(c, u32::MAX);
            g.set_u16(c.eax.wrapping_add(4), c.ecx as u16)?;
            g.set_u16(c.eax.wrapping_add(6), c.edx as u16)?;
            return ret(g, c, 0);
        }
        c.edx = g.u32(ACTIVE)?;
        c.edx = g.u32(c.edx.wrapping_add(0x30))?;
        c.ecx = movsx16(g.u16(c.edx.wrapping_add(leaf.wrapping_mul(8)))?);
        g.set_u16(c.eax.wrapping_add(4), c.ecx as u16)?;
        c.ecx = low16(c.ecx, g.u16(BSP_INDEX)?);
        g.set_u16(c.eax.wrapping_add(6), c.ecx as u16)?;
        ret(g, c, 0)
    }
}

/// `0x11bf30`: bit 0 of the first byte of the tag the location's cluster
/// references.
pub mod cluster_tag_bit {
    use super::*;
    pub const ENTRY: u32 = 0x0011_bf30;
    pub const SITES: &[u32] = &[];

    fn leave(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.esi = pop(c, g)?;
        ret(g, c, 0)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: cluster_tag_bit: entered at {pc:#x}");
        c.ecx = movsx16(g.u16(c.eax.wrapping_add(4))?);
        c.edx = g.u32(ACTIVE)?;
        c.ecx = c.ecx.wrapping_mul(0xb0);
        c.ecx = c.ecx.wrapping_add(g.u32(c.edx.wrapping_add(0xa0))?);
        c.ecx = low16(c.ecx, g.u16(c.ecx.wrapping_add(0x72))?);
        c.eax = low8(c.eax, 0);
        logic_flags(c, 0);
        sub_flags(c, c.ecx & 0xffff, 0xffff, 16);
        if c.ecx & 0xffff == 0xffff {
            return ret(g, c, 0);
        }
        c.ecx = movsx16(c.ecx as u16);
        push(c, g, c.esi)?;
        let count = g.u32(c.edx.wrapping_add(0xd4))?;
        sub_flags(c, c.ecx, count, 32);
        if (c.ecx as i32) >= (count as i32) {
            return leave(c, g);
        }
        c.esi = g.u32(c.edx.wrapping_add(0xd8))?;
        c.ecx = c.ecx.wrapping_mul(0x64);
        add_flags(c, c.ecx, c.esi);
        c.ecx = c.ecx.wrapping_add(c.esi);
        c.ecx = g.u32(c.ecx.wrapping_add(0x24))?;
        sub_flags(c, c.ecx, u32::MAX, 32);
        if c.ecx == u32::MAX {
            return leave(c, g);
        }
        c.edx = g.u32(TAG_DATA)?;
        c.ecx &= 0xffff;
        logic_flags(c, c.ecx);
        c.ecx <<= 4;
        c.eax = g.u32(c.ecx.wrapping_add(c.edx).wrapping_add(8))?;
        c.eax = low8(c.eax, g.u8(c.eax)?);
        c.eax = low8(c.eax, (c.eax & 1) as u8);
        logic8(c, (c.eax & 1) as u8);
        leave(c, g)
    }
}

/// `0x11bf90`: the structure BSP walk from the point in EDX, raised by the
/// step at `0x45dc1c` per miss. Two guest calls of `COLLISION_POINT_TO_LEAF`.
pub mod point_raise {
    use super::*;
    pub const ENTRY: u32 = 0x0011_bf90;
    pub const SITES: &[u32] = &[AFTER_FIRST, AFTER_LOOP];
    const POINT_TO_LEAF: u32 = 0x0014_a280;
    const AFTER_FIRST: u32 = 0x0011_bfa3;
    const AFTER_LOOP: u32 = 0x0011_bfd1;
    const STEP: u32 = 0x0045_dc1c;
    const LIMIT: u16 = 0x96;

    fn finish(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.eax = 0;
        logic_flags(c, 0);
        logic16(c, c.esi as u16);
        c.edi = pop(c, g)?;
        c.eax = low8(c.eax, u8::from(c.esi as u16 == 0));
        c.esi = pop(c, g)?;
        ret(g, c, 0)
    }

    /// `0x11bfb0`: one raise, then the next walk.
    fn raise(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.eax = low16(c.eax, c.esi as u16);
        let before = c.esi;
        c.esi = c.esi.wrapping_add(1);
        inc_flags(c, before);
        sub_flags(c, c.eax & 0xffff, u32::from(LIMIT), 16);
        if (c.eax as u16 as i16) >= LIMIT as i16 {
            return finish(c, g);
        }
        let mut fp = regs::begin(c, "point_raise");
        let z = g.u32(c.edx.wrapping_add(8))?;
        load(c, 0, z);
        let step = regs::lo(c, 3);
        addss(c, &mut fp, 0, step);
        regs::end(c, &fp, "point_raise");
        c.eax = 0;
        logic_flags(c, 0);
        c.ecx = c.edi;
        g.set_u32(c.edx.wrapping_add(8), regs::lo(c, 0))?;
        call(c, g, POINT_TO_LEAF, AFTER_LOOP)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.esi)?;
                push(c, g, c.edi)?;
                c.edi = g.u32(COLLISION_BSP)?;
                c.eax = 0;
                logic_flags(c, 0);
                c.ecx = c.edi;
                c.esi = 0;
                logic_flags(c, 0);
                call(c, g, POINT_TO_LEAF, AFTER_FIRST)
            }
            AFTER_FIRST => {
                sub_flags(c, c.eax, u32::MAX, 32);
                if c.eax != u32::MAX {
                    return finish(c, g);
                }
                load(c, 3, g.u32(STEP)?);
                raise(c, g)
            }
            AFTER_LOOP => {
                sub_flags(c, c.eax, u32::MAX, 32);
                if c.eax == u32::MAX {
                    return raise(c, g);
                }
                finish(c, g)
            }
            _ => unimplemented!("collision: point_raise: entered at {pc:#x}"),
        }
    }
}

/// `0x11bff0`: the cluster word of the leaf in EAX.
pub mod leaf_cluster {
    use super::*;
    pub const ENTRY: u32 = 0x0011_bff0;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: leaf_cluster: entered at {pc:#x}");
        sub_flags(c, c.eax, u32::MAX, 32);
        if c.eax == u32::MAX {
            c.eax = u32::MAX;
            logic_flags(c, u32::MAX);
            return ret(g, c, 0);
        }
        c.ecx = g.u32(ACTIVE)?;
        c.edx = g.u32(c.ecx.wrapping_add(0x30))?;
        c.eax = movsx16(g.u16(c.edx.wrapping_add(c.eax.wrapping_mul(8)))?);
        ret(g, c, 0)
    }
}

/// The `neg; sbb; neg` of a masked bit: EAX 0 or 1, the flags the last
/// `neg` leaves.
fn bit_result(c: &mut CpuAbi, masked: u32) {
    let borrowed = if masked != 0 { u32::MAX } else { 0 };
    sub_flags(c, 0, borrowed, 32);
    c.eax = borrowed.wrapping_neg();
}

/// `0x11c010`: one bit of the structure's cluster matrix, column CX, row
/// the stack word (`ret 4`).
pub mod cluster_matrix_bit {
    use super::*;
    pub const ENTRY: u32 = 0x0011_c010;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: cluster_matrix_bit: entered at {pc:#x}");
        c.eax = g.u32(ACTIVE)?;
        c.edx = g.u32(c.eax.wrapping_add(0x9c))?;
        c.eax = g.u32(c.eax.wrapping_add(0x58))?;
        push(c, g, c.esi)?;
        c.esi = movsx16(g.u16(c.esp.wrapping_add(8))?);
        c.edx = c.edx.wrapping_add(0x1f);
        c.edx = ((c.edx as i32) >> 5) as u32;
        c.edx = c.edx.wrapping_mul(c.esi);
        c.ecx = movsx16(c.ecx as u16);
        c.esi = ((c.ecx as i32) >> 5) as u32;
        c.edx = c.edx.wrapping_add(c.esi);
        c.eax = g.u32(c.eax.wrapping_add(c.edx.wrapping_mul(4)))?;
        c.ecx &= 0x1f;
        c.esi = 1 << c.ecx;
        bit_result(c, c.eax & c.esi);
        c.esi = pop(c, g)?;
        ret(g, c, 4)
    }
}

fn location_bit(c: &mut CpuAbi, g: &mut impl Memory, offset: u32) -> Result {
    c.edx = movsx16(g.u16(c.eax.wrapping_add(4))?);
    c.ecx = c.edx & 0x1f;
    c.eax = 1 << c.ecx;
    c.ecx = g.u32(GAME_GLOBALS)?;
    c.edx = ((c.edx as i32) >> 5) as u32;
    let word = g.u32(c.ecx.wrapping_add(c.edx.wrapping_mul(4)).wrapping_add(offset))?;
    bit_result(c, c.eax & word);
    ret(g, c, 0)
}

/// `0x11c050`: the location's cluster in the game globals' bit set `+0x1178`.
pub mod location_bit_a {
    use super::*;
    pub const ENTRY: u32 = 0x0011_c050;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: location_bit_a: entered at {pc:#x}");
        location_bit(c, g, 0x1178)
    }
}

/// `0x11c080`: the same over the bit set `+0x1138`.
pub mod location_bit_b {
    use super::*;
    pub const ENTRY: u32 = 0x0011_c080;
    pub const SITES: &[u32] = &[];

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: location_bit_b: entered at {pc:#x}");
        location_bit(c, g, 0x1138)
    }
}

/// `0x11c0b0`: the index of the 36-byte record at `[ecx+0x4c]` (count at
/// `[ecx+0x48]`) whose name equals the string on the stack, or `-1`.
pub mod name_index {
    use super::*;
    pub const ENTRY: u32 = 0x0011_c0b0;
    pub const SITES: &[u32] = &[];

    fn missing(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        c.eax = low16(c.eax, 0xffff);
        logic_flags(c, u32::MAX);
        c.ebx = pop(c, g)?;
        ret(g, c, 4)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: name_index: entered at {pc:#x}");
        let block = c.ecx;
        c.eax = g.u32(block.wrapping_add(0x48))?;
        push(c, g, c.ebx)?;
        push(c, g, c.ebp)?;
        push(c, g, c.esi)?;
        push(c, g, c.edi)?;
        c.edi = 0;
        logic_flags(c, c.eax);
        if (c.eax as i32) <= 0 {
            return missing(c, g);
        }
        c.ebp = g.u32(block.wrapping_add(0x4c))?;
        c.ecx = 0;
        loop {
            c.esi = g.u32(c.esp.wrapping_add(0x14))?;
            c.ecx = c.ecx.wrapping_add(c.ecx.wrapping_mul(8));
            c.ecx = c.ebp.wrapping_add(c.ecx.wrapping_mul(4));
            let differs = loop {
                let a = g.u8(c.ecx)?;
                c.ebx = low8(c.ebx, a);
                c.edx = low8(c.edx, a);
                let b = g.u8(c.esi)?;
                if a != b {
                    break Some(a < b);
                }
                if a == 0 {
                    break None;
                }
                let a = g.u8(c.ecx.wrapping_add(1))?;
                c.ebx = low8(c.ebx, a);
                c.edx = low8(c.edx, a);
                let b = g.u8(c.esi.wrapping_add(1))?;
                if a != b {
                    break Some(a < b);
                }
                c.ecx = c.ecx.wrapping_add(2);
                c.esi = c.esi.wrapping_add(2);
                if a == 0 {
                    break None;
                }
            };
            let Some(below) = differs else {
                c.ecx = 0;
                logic_flags(c, 0);
                c.eax = low16(c.eax, c.edi as u16);
                c.edi = pop(c, g)?;
                c.esi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                c.ebx = pop(c, g)?;
                return ret(g, c, 4);
            };
            // `sbb ecx, ecx; sbb ecx, -1`: -1 below, 1 above.
            c.ecx = if below { u32::MAX } else { 1 };
            logic_flags(c, c.ecx);
            c.edi = c.edi.wrapping_add(1);
            c.ecx = movsx16(c.edi as u16);
            if (c.ecx as i32) >= (c.eax as i32) {
                sub_flags(c, c.ecx, c.eax, 32);
                return missing(c, g);
            }
        }
    }
}

/// `0x11c120`: whether the point in EDI lies behind the plane of the
/// location's cluster (`+0x4`); the plane's second word goes to the stack
/// pointer argument when it does.
pub mod plane_test {
    use super::*;
    pub const ENTRY: u32 = 0x0011_c120;
    pub const SITES: &[u32] = &[];

    fn leave(c: &mut CpuAbi, g: &mut impl Memory, popped_esi: bool) -> Result {
        if popped_esi {
            c.esi = pop(c, g)?;
        }
        c.ebp = pop(c, g)?;
        ret(g, c, 4)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        assert_eq!(pc, ENTRY, "collision: plane_test: entered at {pc:#x}");
        c.ecx = low16(c.ecx, g.u16(c.ecx.wrapping_add(4))?);
        c.eax = low8(c.eax, 0);
        logic_flags(c, 0);
        sub_flags(c, c.ecx & 0xffff, 0xffff, 16);
        push(c, g, c.ebp)?;
        c.ebp = g.u32(c.esp.wrapping_add(8))?;
        if c.ecx as u16 == 0xffff {
            return leave(c, g, false);
        }
        c.ecx = movsx16(c.ecx as u16).wrapping_mul(0xb0);
        push(c, g, c.esi)?;
        c.esi = g.u32(ACTIVE)?;
        c.ecx = c.ecx.wrapping_add(g.u32(c.esi.wrapping_add(0xa0))?);
        let cl = g.u8(c.ecx.wrapping_add(0x70))?;
        c.ecx = low8(c.ecx, cl);
        sub_flags(c, u32::from(cl), 0xff, 8);
        if cl == 0xff {
            return leave(c, g, true);
        }
        c.esi = g.u32(c.esi.wrapping_add(0x68))?;
        c.edx = u32::from(cl) & 0x7f;
        c.edx = c.edx.wrapping_add(c.edx.wrapping_mul(2));
        c.edx = c.esi.wrapping_add(c.edx.wrapping_mul(8));
        c.esi = low16(c.esi, g.u16(c.edx.wrapping_add(2))?);
        sub_flags(c, c.esi & 0xffff, 0xffff, 16);
        if c.esi as u16 == 0xffff {
            return leave(c, g, true);
        }
        logic8(c, cl);
        if cl & 0x80 != 0 {
            let mut fp = regs::begin(c, "plane_test");
            let [a, b, d, e, f, h] = [
                g.u32(c.edx.wrapping_add(0xc))?,
                g.u32(c.edi.wrapping_add(8))?,
                g.u32(c.edx.wrapping_add(8))?,
                g.u32(c.edi.wrapping_add(4))?,
                g.u32(c.edx.wrapping_add(4))?,
                g.u32(c.edi)?,
            ];
            let plane_d = g.u32(c.edx.wrapping_add(0x10))?;
            load(c, 0, a);
            mulss(c, &mut fp, 0, b);
            load(c, 1, d);
            mulss(c, &mut fp, 1, e);
            addr(c, &mut fp, 0, 1);
            load(c, 1, f);
            mulss(c, &mut fp, 1, h);
            addr(c, &mut fp, 0, 1);
            subss(c, &mut fp, 0, plane_d);
            c.xmm[1] = 0u128.to_le_bytes();
            let order = fp.comiss(0, regs::lo(c, 0));
            regs::end(c, &fp, "plane_test");
            comiss_flags(c, order);
            if order != Some(Ordering::Greater) {
                return leave(c, g, true);
            }
        }
        logic_flags(c, c.ebp);
        c.eax = low8(c.eax, 1);
        if c.ebp != 0 {
            g.set_u16(c.ebp, c.esi as u16)?;
        }
        leave(c, g, true)
    }
}

/// `0x11c380`: apply the placement record at index EAX; two guest calls.
pub mod placement_apply {
    use super::*;
    pub const ENTRY: u32 = 0x0011_c380;
    pub const SITES: &[u32] = &[AFTER_FRAME, AFTER_COMPOSE, AFTER_FRAME_ONLY];
    const FRAME: u32 = 0x0014_20f0;
    const COMPOSE: u32 = 0x0014_2a60;
    const MODEL_REFS: u32 = 0x004d_e2d0;
    const AFTER_MARKER: u32 = 0x0011_c405;
    const AFTER_FRAME: u32 = 0x0011_c41c;
    const AFTER_COMPOSE: u32 = 0x0011_c442;
    const AFTER_FRAME_ONLY: u32 = 0x0011_c458;

    struct PlacementNodes<'a, M> {
        cpu: &'a mut CpuAbi,
        memory: &'a mut M,
        names: u32,
    }

    impl<M: Memory> sim_anim::model_nodes::NodeNames for PlacementNodes<'_, M> {
        type Error = runtime::GuestFault;

        fn count(&mut self, index: u16) -> std::result::Result<i32, Self::Error> {
            let c = &mut *self.cpu;
            c.edx = self.memory.u32(TAG_DATA)?;
            c.ecx = self.memory.u32(guest_layout::tags::entry_layout::data_field(c.edx, index.into()))?;
            push(c, self.memory, c.esi)?;
            c.esi = self.memory.u32(c.ecx.wrapping_add(0x78))?;
            c.edx = 0;
            Ok(c.esi as i32)
        }

        fn open(&mut self) -> std::result::Result<(), Self::Error> {
            self.names = self.memory.u32(self.cpu.ecx.wrapping_add(0x7c))?;
            Ok(())
        }

        fn name(&mut self, index: u32) -> std::result::Result<u32, Self::Error> {
            self.cpu.ecx = self.names.wrapping_add(index.wrapping_mul(0x5c));
            self.cpu.edx = index;
            self.memory.u32(self.cpu.ecx)
        }
    }

    fn unmatched(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.eax = low8(c.eax, c.ecx as u8);
        c.esi = pop(c, g)?;
        ret(g, c, 0)
    }

    fn frame(c: &mut CpuAbi, g: &mut impl Memory, site: u32) -> Result {
        c.eax = c.esi.wrapping_add(0x18);
        c.ecx = c.esi.wrapping_add(0xc);
        add_flags(c, c.esi, 0x24);
        c.esi = c.esi.wrapping_add(0x24);
        c.edx = c.ebx;
        call(c, g, FRAME, site)
    }

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.esi)?;
                c.esi = c.eax;
                c.eax = g.u32(STRUCTURE)?;
                c.esi = c.esi.wrapping_mul(0x44);
                push(c, g, c.edi)?;
                c.edi = g.u32(c.eax.wrapping_add(0x10c))?;
                let word = g.u16(c.esi.wrapping_add(c.edi).wrapping_add(4))?;
                c.eax = low16(c.eax, word);
                c.esi = c.esi.wrapping_add(c.edi);
                c.ecx = low8(c.ecx, 0);
                logic_flags(c, 0);
                sub_flags(c, u32::from(word), 0xffff, 16);
                if word == 0xffff {
                    return frame(c, g, AFTER_FRAME_ONLY);
                }
                logic16(c, word);
                if (word as i16) < 0 {
                    return unmatched(c, g);
                }
                sub_flags(c, u32::from(word), 0x280, 16);
                if (word as i16) >= 0x280 {
                    return unmatched(c, g);
                }
                c.edx = movsx16(word);
                c.eax = g.u32(MODEL_REFS)?;
                c.eax = g.u32(c.eax.wrapping_add(c.edx.wrapping_mul(4)))?;
                sub_flags(c, c.eax, u32::MAX, 32);
                if c.eax == u32::MAX {
                    return unmatched(c, g);
                }
                c.ecx = g.u32(OBJECTS)?;
                c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
                c.edi = g.u32(c.esi.wrapping_add(8))?;
                c.eax &= 0xffff;
                logic_flags(c, c.eax);
                push(c, g, c.ebp)?;
                c.ebp = c.eax.wrapping_add(c.eax.wrapping_mul(2));
                c.ebp <<= 2;
                c.eax = g.u32(c.edx.wrapping_add(c.ebp).wrapping_add(8))?;
                c.ecx = g.u32(c.eax)?;
                c.edx = g.u32(TAG_DATA)?;
                c.ecx &= 0xffff;
                c.ecx <<= 4;
                c.eax = g.u32(c.ecx.wrapping_add(c.edx).wrapping_add(8))?;
                c.ecx = g.u32(c.eax.wrapping_add(0x38))?;
                // Keep the two scratch stores visible to the placement hook.
                push(c, g, AFTER_MARKER)?;
                let (model, name) = (c.ecx, c.edi);
                let mut nodes = PlacementNodes { cpu: c, memory: g, names: 0 };
                use sim_anim::model_nodes::{NodeSearch, find_node};
                let result = find_node(&mut nodes, model, name)?;
                c.eax = result.index() as u32;
                if let NodeSearch::Exhausted(count) = result {
                    c.ecx = c.ecx.wrapping_add(0x5c);
                    c.edx = count;
                }
                if result != NodeSearch::NoModel {
                    c.esi = pop(c, g)?;
                }
                let _ = pop(c, g)?;
                c.edi = c.eax;
                sub_flags(c, c.edi, u32::MAX, 32);
                if c.edi == u32::MAX {
                    c.ebp = pop(c, g)?;
                    c.edi = pop(c, g)?;
                    c.eax = low8(c.eax, 0);
                    logic_flags(c, 0);
                    c.esi = pop(c, g)?;
                    return ret(g, c, 0);
                }
                frame(c, g, AFTER_FRAME)
            }
            AFTER_FRAME => {
                c.ecx = g.u32(OBJECTS)?;
                c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
                c.ebp = g.u32(c.edx.wrapping_add(c.ebp).wrapping_add(8))?;
                c.eax = movsx16(g.u16(c.ebp.wrapping_add(0x116))?);
                c.ecx = movsx16(c.edi as u16).wrapping_mul(0x34);
                c.eax = c.eax.wrapping_add(c.ebp);
                push(c, g, c.ebx)?;
                c.ecx = c.ecx.wrapping_add(c.eax);
                c.edx = c.ebx;
                call(c, g, COMPOSE, AFTER_COMPOSE)
            }
            AFTER_COMPOSE => {
                c.ebp = pop(c, g)?;
                c.edi = pop(c, g)?;
                c.eax = low8(c.eax, 1);
                c.esi = pop(c, g)?;
                ret(g, c, 0)
            }
            AFTER_FRAME_ONLY => {
                c.edi = pop(c, g)?;
                c.eax = low8(c.eax, 1);
                c.esi = pop(c, g)?;
                ret(g, c, 0)
            }
            _ => unimplemented!("collision: placement_apply: entered at {pc:#x}"),
        }
    }
}
