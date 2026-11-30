//! The light cluster lists `0x1cac60` (add), `0x1cadf0` (walk) and
//! `0x1cae40` (remove). A list record (`edi`, or the first stack word of
//! the add) holds three pointers: the cluster head table (`+0`, one handle
//! per cluster), the element array (`+4`, datum array of `{ _, light,
//! next }` cells) and the light array (`+8`, each element's `+4` word is
//! the cluster index it was added under, `+8` its next element).
//!
//! These are not collision queries: they keep which clusters a light
//! touches. The cluster queries they call (`0x14a550`, `0x14a5b0`) are the
//! flood's entries, so the bodies live beside it
//! (`docs/rewrites/sim-collision/collision-queries.md`, "Light cluster lists").
//!
//! Each body replays retail register, flag and stack effect for effect; its
//! guest calls (the datum array's allocate and free, the cluster queries,
//! the walk's visitor) are call transfers resumed at the retail site after
//! each (the pattern of [`super::bsp_switch`]).
use crate::glue::{Memory, Result, add_flags, call, inc_flags, logic_flags, pop, push, ret, sub_flags};
use runtime::{CpuAbi, GuestFault};
use sim_core::det::Fp;
use std::cmp::Ordering;

type Fault<T> = std::result::Result<T, GuestFault>;

const NONE: u32 = u32::MAX;

/// The guest functions the bodies call.
pub const ARRAY_ALLOCATE: u32 = 0x0016_b840;
pub const ARRAY_FREE: u32 = 0x0016_ba40;
pub const CLUSTERS_OF_SET: u32 = 0x0014_a550;
pub const CLUSTERS_OF_SPHERE: u32 = 0x0014_a5b0;
pub const LIST_VISIT: u32 = 0x0029_62e0;

/// The sphere flood's call counter and "in flood" byte, and the radius
/// below which a sphere is answered by its own cluster.
const FLOOD_CALLS: u32 = 0x004e_7414;
const IN_FLOOD: u32 = 0x004e_7411;
const MIN_RADIUS: u32 = 0x0045_dbd8;

/// The status-flag helpers the bodies need beyond [`crate::glue`]'s.
mod fl {
    use super::*;

    const STATUS: u32 = 0x8d5;
    const CF: u32 = 0x1;
    const PF: u32 = 0x4;
    const ZF: u32 = 0x40;
    const SF: u32 = 0x80;
    const OF: u32 = 0x800;
    const AF: u32 = 0x10;

    fn set(c: &mut CpuAbi, touched: u32, value: u32, valid: u32) {
        c.eflags = (c.eflags & !touched) | value;
        c.eflags_defined = (c.eflags_defined & !touched) | valid;
    }

    fn szp(v: u32, width: u32) -> u32 {
        let sign = 1 << (width - 1);
        let mask = u32::MAX >> (32 - width);
        (u32::from(v & sign != 0) << 7) | (u32::from(v & mask == 0) << 6) | (u32::from((v as u8).count_ones() % 2 == 0) << 2)
    }

    /// `test r16, r16`: the flags of a word result.
    pub fn logic16(c: &mut CpuAbi, v: u32) {
        logic_flags(c, v & 0xffff);
        c.eflags = (c.eflags & !SF) | (v & 0x8000 != 0).then_some(SF).unwrap_or(0);
    }

    /// `dec r32`: CF is kept.
    pub fn dec(c: &mut CpuAbi, a: u32) -> u32 {
        let r = a.wrapping_sub(1);
        set(c, STATUS & !CF, szp(r, 32) | ((a ^ 1 ^ r) & AF) | (u32::from(a == 0x8000_0000) << 11), STATUS & !CF);
        r
    }

    /// `imul r32, r/m32`: the truncated product; CF and OF say it did not
    /// fit, the rest are undefined.
    pub fn imul(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
        let p = i64::from(a as i32) * i64::from(b as i32);
        let r = p as i32;
        let over = u32::from(i64::from(r) != p);
        set(c, STATUS, over | (over << 11), CF | OF);
        r as u32
    }

    /// `shr r32, 2`: CF the last bit out, SF, ZF and PF of the result; OF
    /// and AF undefined.
    pub fn shr2(c: &mut CpuAbi, a: u32) -> u32 {
        let r = a >> 2;
        set(c, STATUS, u32::from(a & 2 != 0) | szp(r, 32), CF | SF | ZF | PF);
        r
    }

    /// `comiss`: ZF, PF and CF from the order, OF, SF and AF clear.
    pub fn comiss(c: &mut CpuAbi, order: Option<Ordering>) {
        let value = match order {
            None => ZF | PF | CF,
            Some(Ordering::Less) => CF,
            Some(Ordering::Equal) => ZF,
            Some(Ordering::Greater) => 0,
        };
        set(c, STATUS, value, STATUS);
    }

    pub fn low8(reg: u32, v: u32) -> u32 {
        (reg & !0xff) | (v & 0xff)
    }

    pub fn low16(reg: u32, v: u32) -> u32 {
        (reg & !0xffff) | (v & 0xffff)
    }

    pub fn sext16(v: u32) -> u32 {
        i32::from(v as u16 as i16) as u32
    }
}
use fl::{imul, low8, low16, sext16};

/// `jle` after a 16-bit compare: the signed order of the low words.
fn le16(a: u32, b: u32) -> bool {
    (a as u16 as i16) <= (b as u16 as i16)
}

/// `rep movs` of `count` units of `size` bytes: ESI and EDI step by the
/// direction flag, ECX ends zero.
fn rep_movs(c: &mut CpuAbi, g: &mut impl Memory, size: u32) -> Fault<()> {
    let step = if c.eflags & 0x400 != 0 { size.wrapping_neg() } else { size };
    while c.ecx != 0 {
        match size {
            4 => {
                let v = g.u32(c.esi)?;
                g.set_u32(c.edi, v)?;
            }
            _ => {
                let v = g.u8(c.esi)?;
                g.set_u8(c.edi, v)?;
            }
        }
        c.esi = c.esi.wrapping_add(step);
        c.edi = c.edi.wrapping_add(step);
        c.ecx = c.ecx.wrapping_sub(1);
    }
    Ok(())
}

/// `0x1cae40`: `edi` the list record; stack: the light, the head cell's
/// address (`ret 8`). Removes the light's elements from its clusters.
pub mod remove {
    use super::*;
    pub const ENTRY: u32 = 0x001c_ae40;
    pub const SITES: &[u32] = &[AFTER_CELL_FREE, AFTER_ELEMENT_FREE];
    const AFTER_CELL_FREE: u32 = 0x001c_ae76;
    const AFTER_ELEMENT_FREE: u32 = 0x001c_aeb5;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                c.ecx = g.u32(c.esp.wrapping_add(8))?;
                c.eax = g.u32(c.ecx)?;
                sub_flags(c, c.eax, NONE, 32);
                push(c, g, c.ebp)?;
                c.ebp = g.u32(c.esp.wrapping_add(8))?;
                if c.eax == NONE {
                    return empty(c, g);
                }
                push(c, g, c.ebx)?;
                push(c, g, c.esi)?;
                element(c, g)
            }
            AFTER_CELL_FREE => {
                c.eax = g.u32(c.edi)?;
                c.edx = sext16(c.esi);
                c.esi = c.eax.wrapping_add(c.edx.wrapping_mul(4));
                let head = g.u32(c.esi)?;
                sub_flags(c, head, NONE, 32);
                c.edx = g.u32(c.edi.wrapping_add(4))?;
                if head == NONE {
                    return next(c, g);
                }
                c.ecx = g.u32(c.edx.wrapping_add(0x24))?;
                c.ebx = g.u32(c.edx.wrapping_add(0x44))?;
                search(c, g)
            }
            AFTER_ELEMENT_FREE => {
                g.set_u32(c.esi, c.ebx)?;
                next(c, g)
            }
            _ => unimplemented!("collision: light list remove: entered at {pc:#x}"),
        }
    }

    /// `0x1cae52`: free the light's element `eax` and read its cluster.
    fn element(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edx = g.u32(c.edi.wrapping_add(8))?;
        c.esi = g.u32(c.edx.wrapping_add(0x44))?;
        c.ecx = c.eax;
        c.ecx &= 0xffff;
        logic_flags(c, c.ecx);
        let stride = g.u32(c.edx.wrapping_add(0x24))?;
        c.ecx = imul(c, c.ecx, stride);
        let before = c.ecx;
        c.ecx = c.ecx.wrapping_add(c.esi);
        add_flags(c, before, c.esi);
        c.esi = low16(c.esi, u32::from(g.u16(c.ecx.wrapping_add(4))?));
        c.ecx = g.u32(c.ecx.wrapping_add(8))?;
        g.set_u32(c.esp.wrapping_add(0x10), c.ecx)?;
        call(c, g, ARRAY_FREE, AFTER_CELL_FREE)
    }

    /// `0x1cae90`: walk the cluster's cells for this light.
    fn search(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        loop {
            c.eax = g.u32(c.esi)?;
            c.eax &= 0xffff;
            logic_flags(c, c.eax);
            c.eax = imul(c, c.eax, c.ecx);
            let before = c.eax;
            c.eax = c.eax.wrapping_add(c.ebx);
            add_flags(c, before, c.ebx);
            let light = g.u32(c.eax.wrapping_add(4))?;
            sub_flags(c, light, c.ebp, 32);
            if light == c.ebp {
                c.ebx = g.u32(c.eax.wrapping_add(8))?;
                c.eax = g.u32(c.esi)?;
                return call(c, g, ARRAY_FREE, AFTER_ELEMENT_FREE);
            }
            c.esi = c.eax.wrapping_add(8);
            let cell = g.u32(c.esi)?;
            sub_flags(c, cell, NONE, 32);
            if cell == NONE {
                return next(c, g);
            }
        }
    }

    /// `0x1caeb7`: the next element of the light, or the end.
    fn next(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.eax = g.u32(c.esp.wrapping_add(0x10))?;
        sub_flags(c, c.eax, NONE, 32);
        if c.eax != NONE {
            return element(c, g);
        }
        c.ecx = g.u32(c.esp.wrapping_add(0x14))?;
        c.esi = pop(c, g)?;
        c.ebx = pop(c, g)?;
        empty(c, g)
    }

    /// `0x1caec6`: clear the head and return.
    fn empty(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        g.set_u32(c.ecx, NONE)?;
        c.ebp = pop(c, g)?;
        ret(g, c, 8)
    }
}

/// `0x1cadf0`: `edi` the list record, `eax` the first element, stack: two
/// words the visitor gets (`ret 8`).
pub mod walk {
    use super::*;
    pub const ENTRY: u32 = 0x001c_adf0;
    pub const SITES: &[u32] = &[AFTER_VISIT];
    const AFTER_VISIT: u32 = 0x001c_ae2a;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                push(c, g, c.ebp)?;
                c.ebp = g.u32(c.esp.wrapping_add(0xc))?;
                push(c, g, c.esi)?;
                c.esi = c.eax;
                sub_flags(c, c.esi, NONE, 32);
                if c.esi == NONE {
                    return exit(c, g);
                }
                visit(c, g)
            }
            AFTER_VISIT => {
                c.esi = g.u32(c.esi.wrapping_add(8))?;
                sub_flags(c, c.esi, NONE, 32);
                if c.esi != NONE {
                    return visit(c, g);
                }
                exit(c, g)
            }
            _ => unimplemented!("collision: light list walk: entered at {pc:#x}"),
        }
    }

    /// `0x1cae00`: the visitor for element `esi`.
    fn visit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.eax = g.u32(c.edi.wrapping_add(8))?;
        c.ecx = g.u32(c.eax.wrapping_add(0x44))?;
        c.edx = g.u32(c.edi.wrapping_add(4))?;
        c.esi &= 0xffff;
        logic_flags(c, c.esi);
        let stride = g.u32(c.eax.wrapping_add(0x24))?;
        c.esi = imul(c, c.esi, stride);
        c.eax = sext16(u32::from(g.u16(c.esi.wrapping_add(c.ecx).wrapping_add(4))?));
        let before = c.esi;
        c.esi = c.esi.wrapping_add(c.ecx);
        add_flags(c, before, c.ecx);
        c.ecx = g.u32(c.edi)?;
        push(c, g, c.ebx)?;
        c.eax = c.ecx.wrapping_add(c.eax.wrapping_mul(4));
        c.ecx = g.u32(c.esp.wrapping_add(0x10))?;
        push(c, g, c.ebp)?;
        call(c, g, LIST_VISIT, AFTER_VISIT)
    }

    /// `0x1cae32`.
    fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.esi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        ret(g, c, 8)
    }
}

/// `0x1cac60`: `eax` the cluster set (zero for a sphere); stack: the list
/// record, the light, the head cell's address, the sphere centre, radius
/// and its cluster record, then the record bytes' length and address, and
/// the byte the overflow flag goes to (`ret 0x24`). Adds the light to
/// each cluster the set or the sphere reaches (at most `0x100`).
pub mod add {
    use super::*;
    pub const ENTRY: u32 = 0x001c_ac60;
    pub const SITES: &[u32] = &[AFTER_SET, AFTER_SPHERE, AFTER_ELEMENT, AFTER_CELL];
    const AFTER_SET: u32 = 0x001c_ac89;
    const AFTER_SPHERE: u32 = 0x001c_ace8;
    const AFTER_ELEMENT: u32 = 0x001c_ad3b;
    const AFTER_CELL: u32 = 0x001c_ad76;
    const FRAME: u32 = 0x204;
    /// Offsets from `esp` once the prologue's four pushes are done, and
    /// from `esp` inside the loop (`esi` pushed).
    const COUNTER: u32 = 0xc;

    pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
        match pc {
            ENTRY => {
                let before = c.esp;
                c.esp = c.esp.wrapping_sub(FRAME);
                sub_flags(c, before, FRAME, 32);
                push(c, g, c.ebx)?;
                push(c, g, c.ebp)?;
                c.ebp = g.u32(c.esp.wrapping_add(0x210))?;
                c.ebx = c.eax;
                logic_flags(c, c.ebx);
                push(c, g, c.edi)?;
                if c.ebx == 0 {
                    return sphere(c, g);
                }
                c.eax = c.esp.wrapping_add(0x10);
                push(c, g, c.eax)?;
                push(c, g, 0x100)?;
                c.edi = c.esp.wrapping_add(0x14);
                call(c, g, CLUSTERS_OF_SET, AFTER_SET)
            }
            AFTER_SET => {
                c.ecx = g.u32(c.esp.wrapping_add(COUNTER))?;
                join(c, g)
            }
            AFTER_SPHERE => {
                g.set_u8(IN_FLOOD, 0)?;
                clamp(c, g)
            }
            AFTER_ELEMENT => {
                sub_flags(c, c.eax, NONE, 32);
                if c.eax != NONE {
                    let array = c.edx;
                    c.edi = g.u32(array.wrapping_add(0x44))?;
                    c.ecx = c.eax;
                    c.ecx &= 0xffff;
                    logic_flags(c, c.ecx);
                    let stride = g.u32(array.wrapping_add(0x24))?;
                    c.ecx = imul(c, c.ecx, stride);
                    c.edx = sext16(c.esi);
                    let before = c.ecx;
                    c.ecx = c.ecx.wrapping_add(c.edi);
                    add_flags(c, before, c.edi);
                    g.set_u32(c.ecx.wrapping_add(4), c.edx)?;
                    c.edx = g.u32(c.esp.wrapping_add(0x220))?;
                    c.edi = g.u32(c.edx)?;
                    g.set_u32(c.ecx.wrapping_add(8), c.edi)?;
                    g.set_u32(c.edx, c.eax)?;
                }
                cell(c, g)
            }
            AFTER_CELL => {
                sub_flags(c, c.eax, NONE, 32);
                if c.eax != NONE {
                    let array = c.edx;
                    c.ecx = c.eax;
                    c.ecx &= 0xffff;
                    logic_flags(c, c.ecx);
                    c.edi = c.ecx;
                    let stride = g.u32(array.wrapping_add(0x24))?;
                    c.edi = imul(c, c.edi, stride);
                    c.ecx = g.u32(array.wrapping_add(0x44))?;
                    c.edx = g.u32(c.esp.wrapping_add(0x21c))?;
                    let before = c.edi;
                    c.edi = c.edi.wrapping_add(c.ecx);
                    add_flags(c, before, c.ecx);
                    g.set_u32(c.edi.wrapping_add(4), c.edx)?;
                    c.ecx = g.u32(c.esi)?;
                    g.set_u32(c.edi.wrapping_add(8), c.ecx)?;
                    g.set_u32(c.esi, c.eax)?;
                    c.esi = g.u32(c.esp.wrapping_add(0x234))?;
                    logic_flags(c, c.esi);
                    if c.esi != 0 {
                        c.ecx = g.u32(c.esp.wrapping_add(0x230))?;
                        c.edx = c.ecx;
                        c.ecx = fl::shr2(c, c.ecx);
                        let before = c.edi;
                        c.edi = c.edi.wrapping_add(0xc);
                        add_flags(c, before, 0xc);
                        rep_movs(c, g, 4)?;
                        c.ecx = c.edx;
                        c.ecx &= 3;
                        logic_flags(c, c.ecx);
                        rep_movs(c, g, 1)?;
                    }
                }
                tail(c, g)
            }
            _ => unimplemented!("collision: light list add: entered at {pc:#x}"),
        }
    }

    /// `0x1cac8f`: no cluster set, so the sphere: its cluster, then the
    /// flood when the radius is above the constant.
    fn sphere(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.ecx = g.u32(c.esp.wrapping_add(0x228))?;
        c.ecx = low16(c.ecx, u32::from(g.u16(c.ecx.wrapping_add(4))?));
        c.eax = 0;
        logic_flags(c, 0);
        sub_flags(c, c.ecx, 0xffff, 16);
        if c.ecx & 0xffff == 0xffff {
            return clamp(c, g);
        }
        let radius = g.u32(c.esp.wrapping_add(0x224))?;
        c.xmm[0] = u128::from(radius).to_le_bytes();
        let limit = g.u32(MIN_RADIUS)?;
        let mut fp = Fp::guest(c.mxcsr);
        let order = fp.comiss(radius, limit);
        if !fp.exact() {
            unimplemented!("collision: light list add: an unmasked float exception");
        }
        c.mxcsr = fp.mxcsr().unwrap_or(c.mxcsr);
        fl::comiss(c, order);
        if order != Some(Ordering::Greater) {
            c.eax = 1;
            g.set_u16(c.esp.wrapping_add(0x10), c.ecx as u16)?;
            return clamp(c, g);
        }
        c.edx = g.u32(FLOOD_CALLS)?;
        c.eax = g.u32(c.esp.wrapping_add(0x224))?;
        inc_flags(c, c.edx);
        c.edx = c.edx.wrapping_add(1);
        g.set_u32(FLOOD_CALLS, c.edx)?;
        c.edx = c.esp.wrapping_add(0x10);
        push(c, g, c.edx)?;
        c.edx = g.u32(c.esp.wrapping_add(0x224))?;
        push(c, g, 0x100)?;
        push(c, g, c.eax)?;
        push(c, g, c.edx)?;
        push(c, g, c.ecx)?;
        g.set_u8(IN_FLOOD, 1)?;
        call(c, g, CLUSTERS_OF_SPHERE, AFTER_SPHERE)
    }

    /// `0x1cacfb`: cap the count at `0x100`.
    fn clamp(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        sub_flags(c, c.eax, 0x100, 16);
        c.ecx = c.eax;
        if !le16(c.eax, 0x100) {
            c.eax = 0x100;
        }
        join(c, g)
    }

    /// `0x1cad08`: the overflow byte, and the loop over the clusters.
    fn join(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edx = g.u32(c.esp.wrapping_add(0x234))?;
        sub_flags(c, c.ecx, c.eax, 16);
        let greater = (c.ecx as u16 as i16) > (c.eax as u16 as i16);
        c.ecx = low8(c.ecx, u32::from(greater));
        fl::logic16(c, c.eax);
        g.set_u8(c.edx, c.ecx as u8)?;
        if le16(c.eax, 0) {
            return exit(c, g);
        }
        c.eax &= 0xffff;
        c.ebx = c.esp.wrapping_add(0x10);
        g.set_u32(c.esp.wrapping_add(0xc), c.eax)?;
        push(c, g, c.esi)?;
        element(c, g)
    }

    /// `0x1cad30`: the cluster word at `ebx`, its element.
    fn element(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edx = g.u32(c.ebp.wrapping_add(8))?;
        c.esi = low16(c.esi, u32::from(g.u16(c.ebx)?));
        call(c, g, ARRAY_ALLOCATE, AFTER_ELEMENT)
    }

    /// `0x1cad65`: the cluster's head cell.
    fn cell(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.ecx = g.u32(c.ebp)?;
        c.edx = g.u32(c.ebp.wrapping_add(4))?;
        c.eax = sext16(c.esi);
        c.esi = c.ecx.wrapping_add(c.eax.wrapping_mul(4));
        call(c, g, ARRAY_ALLOCATE, AFTER_CELL)
    }

    /// `0x1cadc2`: the next cluster word, or the end.
    fn tail(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.eax = g.u32(c.esp.wrapping_add(0x10))?;
        let before = c.ebx;
        c.ebx = c.ebx.wrapping_add(2);
        add_flags(c, before, 2);
        let n = fl::dec(c, c.eax);
        c.eax = n;
        g.set_u32(c.esp.wrapping_add(0x10), c.eax)?;
        if c.eax != 0 {
            return element(c, g);
        }
        c.esi = pop(c, g)?;
        exit(c, g)
    }

    /// `0x1cadd5`.
    fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
        c.edi = pop(c, g)?;
        c.ebp = pop(c, g)?;
        c.ebx = pop(c, g)?;
        let before = c.esp;
        c.esp = c.esp.wrapping_add(FRAME);
        add_flags(c, before, FRAME);
        ret(g, c, 0x24)
    }
}
