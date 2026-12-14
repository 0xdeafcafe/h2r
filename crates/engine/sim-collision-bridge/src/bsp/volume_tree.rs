//! `0x1ddea0`: the collision BSP's sphere walk for the volume search
//! ([`super::volume_search`], docs/engine/sim-collision/collision-queries.md,
//! "Volume search"). Stack: the search context and a 3D child word
//! (`ret 8`).
//!
//! A node (8 bytes at BSP `+4`: `i16` plane, two 24-bit child words at
//! `+2` and `+5`) the sphere straddles records its plane with bit 15 set
//! (context `+0x1c`, count `+0x18`) and recurses into the first child,
//! then records it clear and recurses into the second; a node on one side
//! recurses into that side only. A leaf (bit 23 of the child word; `-1` is
//! solid) is appended to the result's leaf list (`+0xc0c` count, `+0xc10`,
//! at most 256) and its 2D references (BSP `+0x1c`) whose plane word equals
//! a recorded entry are walked with the plane-tree walk `0x1de220`, after
//! the projection axis, the side and the centre's 2D position are stored in
//! the context (`+0x21c`, `+0x21e`, `+0x220`, `+0x224`). Leaf-only modes
//! (`+0x21f`) skip 2D references after recording the leaf index.
//!
//! The body replays retail register, stack and flag effect for effect, with
//! one change: a leaf's first 2D reference is read through
//! [`Leaf::first`], 16 bits at `+2` and bits 16 to 22 in the flags byte
//! (docs/formats/tags/collision.md, "BSP element"). Retail leaves keep
//! those bits clear, so on retail data the read is retail's `movzx ebx,
//! word [edi+2]`. The recursions and the plane-tree walk are call transfers
//! resumed at the retail site after each. SSE runs under the guest's MXCSR
//! and the `fld`/`fabs`/`fstp`/`fcomip` sequence on the guest's x87 state
//! ([`Fpu`]). Every flag consumer is a `jcc` evaluated from its operands,
//! and every exit's last flag producer is the epilogue's `add esp, 14h`.
use sim_collision::bsp::{LEAF, Leaf};
use crate::clusters::volume_walk;
use crate::preflight::CollisionMemory;
use crate::glue::{Memory, Result, add_flags, call, pop, push, ret};
use crate::queries::regs::{self, addr, addss, lo, load, low8, movaps, mulr, mulss, set_lo, subss};
use crate::replay::{Fpu, above, below, unary_op};
use runtime::{CpuAbi, GuestFault, abi};

const WHO: &str = "volume tree";
pub const ENTRY: u32 = 0x001d_dea0;
/// The plane-tree walk (`COLLISION_VOLUME_WALK`).
pub const WALK: u32 = 0x001d_e220;
/// After the straddled node's first and second recursion.
const AFTER_FIRST: u32 = 0x001d_df9f;
const AFTER_SECOND: u32 = 0x001d_dfda;
/// After the one-sided node's recursion.
const AFTER_ONE: u32 = 0x001d_e01c;
/// After a matched reference's plane-tree walk.
const AFTER_WALK: u32 = 0x001d_e1f4;
pub const SITES: &[u32] = &[AFTER_FIRST, AFTER_SECOND, AFTER_ONE, AFTER_WALK];
/// The projection edge table: `i16` pairs, six bytes a row.
const EDGES: u32 = sim_collision::layout::PROJECTION;

type Fault<T> = std::result::Result<T, GuestFault>;

fn w(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}

fn movsx16(v: u16) -> u32 {
    v as i16 as i32 as u32
}

/// The leaf at `at`: its first 2D reference and its reference count.
fn leaf(g: &impl Memory, at: u32) -> Fault<(u32, u32)> {
    let l = Leaf { flags: g.u8(at)?, ref_count: g.u8(w(at, 1))?, first_low: g.u16(w(at, 2))? };
    Ok((l.first(), u32::from(l.ref_count)))
}

/// `0x1de20b`: pop the saved registers, drop the frame, `ret 8`.
fn exit(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    add_flags(c, c.esp, 0x14);
    c.esp = w(c.esp, 0x14);
    ret(g, c, 8)
}

/// A single runner invocation of the sphere walk. Keep the recursive
/// calls' retail return words on the guest stack. Only the number of
/// frames owned here survives an external plane-tree call.
#[derive(Default)]
pub struct Batch {
    depth: u8,
}

impl Batch {
    /// Consume a matched reference and its plane walk without leaving this
    /// batch. A front-child recursion, trapped access or oversized batch
    /// still yields at a genuine call. The guest stack owns the plane frame.
    pub fn advance_native(&mut self, c: &mut CpuAbi, g: &mut impl CollisionMemory, mut pc: u32) -> Result {
        let mut walks = 0;
        loop {
            let in_walk = pc == WALK || volume_walk::NATIVE_SITES.contains(&pc);
            let t = if in_walk {
                volume_walk::advance(c, g, pc)?
            } else {
                self.advance(c, g, pc)?
            };
            match (t.kind, t.target_pc) {
                (abi::CALL, WALK) if !in_walk && walks < 128 && !g.trapped() => walks += 1,
                (abi::RETURN, AFTER_WALK) if in_walk => {}
                _ => return Ok(t),
            }
            pc = t.target_pc;
            c.eip = pc;
        }
    }

    /// Run the same segments as [`run`] without a runner continuation
    /// per node. Hand a long traversal back to the runner at a real call
    /// boundary, so even a malformed cycle cannot monopolise dispatch.
    pub fn advance(&mut self, c: &mut CpuAbi, g: &mut impl Memory, mut pc: u32) -> Result {
        const LIMIT: u8 = 128;
        let mut calls = 0;
        loop {
            let transfer = run(c, g, pc)?;
            match (transfer.kind, transfer.target_pc) {
                (abi::CALL, ENTRY) if self.depth < LIMIT && calls < LIMIT => {
                    self.depth += 1;
                    calls += 1;
                }
                (abi::RETURN, AFTER_FIRST | AFTER_SECOND | AFTER_ONE) if self.depth != 0 => {
                    self.depth -= 1;
                }
                _ => return Ok(transfer),
            }
            pc = transfer.target_pc;
            c.eip = pc;
        }
    }
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    match pc {
        ENTRY => entry(c, g),
        AFTER_FIRST => after_first(c, g),
        AFTER_SECOND => after_second(c, g),
        AFTER_ONE => exit(c, g),
        AFTER_WALK => {
            if next(c, g)? {
                return refs(c, g, c.eax);
            }
            exit(c, g)
        }
        _ => unimplemented!("collision: {WHO}: entered at {pc:#x}"),
    }
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax = g.u32(w(c.esp, 8))?;
    c.esp = c.esp.wrapping_sub(0x14);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(w(c.esp, 0x24))?;
    c.edx = g.u32(c.esi)?;
    push(c, g, c.edi)?;
    if c.eax & LEAF != 0 {
        return leaf_refs(c, g);
    }
    node(c, g)
}

/// `0x1ddebc`: the 3D node EAX; EDX the BSP, ESI the context.
fn node(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let mut fp = regs::begin(c, WHO);
    c.ebp = g.u32(w(c.edx, 4))?;
    let at = w(c.ebp, c.eax.wrapping_mul(8));
    c.ecx = (g.u32(w(at, 1))? as i32 >> 8) as u32;
    c.edi = (g.u32(w(at, 4))? as i32 >> 8) as u32;
    c.ebx = at;
    // The children's addresses, for the prefetches only.
    if c.ecx & LEAF == 0 {
        c.ebp = w(c.ebp, c.ecx.wrapping_mul(8));
    } else if c.ecx != u32::MAX {
        c.ebp = g.u32(w(c.edx, 0x14))?;
        c.eax = w(c.ebp, (c.ecx & 0x7f_ffff) * 4);
    }
    if c.edi & LEAF == 0 {
        c.eax = w(g.u32(w(c.edx, 4))?, c.edi.wrapping_mul(8));
    } else if c.edi != u32::MAX {
        c.ebp = g.u32(w(c.edx, 0x14))?;
        c.eax = w(c.ebp, (c.edi & 0x7f_ffff) * 4);
    }
    c.ebp = movsx16(g.u16(c.ebx)?);
    c.eax = w(c.ebp << 4, g.u32(w(c.edx, 0xc))?);
    c.edx = g.u32(w(c.esi, 0xc))?;
    load(c, 0, g.u32(w(c.edx, 8))?);
    mulss(c, &mut fp, 0, g.u32(w(c.eax, 8))?);
    load(c, 1, g.u32(w(c.edx, 4))?);
    mulss(c, &mut fp, 1, g.u32(w(c.eax, 4))?);
    addr(c, &mut fp, 0, 1);
    load(c, 1, g.u32(c.eax)?);
    mulss(c, &mut fp, 1, g.u32(c.edx)?);
    addr(c, &mut fp, 0, 1);
    subss(c, &mut fp, 0, g.u32(w(c.eax, 0xc))?);
    load(c, 1, g.u32(w(c.esi, 0x10))?);
    // comiss xmm1, xmm0; jbe: DL says the radius exceeds the distance.
    let dl = above(fp.comiss(lo(c, 1), lo(c, 0)));
    c.edx = low8(c.edx, u8::from(dl));
    c.xmm[1] = [0; 16];
    subss(c, &mut fp, 1, g.u32(w(c.esi, 0x10))?);
    let past_back = above(fp.comiss(lo(c, 0), lo(c, 1)));
    regs::end(c, &fp, WHO);
    if !past_back {
        c.eax = low8(c.eax, 0);
        return one_side(c, g);
    }
    c.eax = low8(c.eax, 1);
    if !dl {
        return one_side(c, g);
    }
    // Both sides: the plane flipped, then the child at `+2`.
    c.edx = g.u32(w(c.esi, 0x18))?;
    c.ebp |= 0xffff_8000;
    g.set_u32(w(c.esi, w(c.edx.wrapping_mul(4), 0x1c)), c.ebp)?;
    c.ebp = g.u32(w(c.esi, 0x18))?;
    push(c, g, c.ecx)?;
    c.ebp = w(c.ebp, 1);
    push(c, g, c.esi)?;
    g.set_u32(w(c.esi, 0x18), c.ebp)?;
    call(c, g, ENTRY, AFTER_FIRST)
}

/// Only the object locator can stop after listing the first leaf. The
/// cluster lookup needs every leaf, including duplicates, in walk order.
fn stopped(c: &mut CpuAbi, g: &impl Memory, second: bool) -> Fault<bool> {
    let mode = g.u8(w(c.esi, 0x21f))?;
    c.eax = low8(c.eax, mode);
    if mode == 0 || mode == super::volume_search::ALL_LEAVES_ONLY {
        return Ok(false);
    }
    let count = if second {
        c.edx = g.u32(w(c.esi, 0x14))?;
        c.eax = g.u32(w(c.edx, 0xc0c))?;
        c.eax
    } else {
        c.eax = g.u32(w(c.esi, 0x14))?;
        c.ecx = g.u32(w(c.eax, 0xc0c))?;
        c.ecx
    };
    Ok(count as i32 > 0)
}

/// `0x1ddf9f`: the first side is done; record the plane unflipped and
/// recurse into the child at `+5`.
fn after_first(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if stopped(c, g, false)? {
        return exit(c, g);
    }
    c.eax = g.u32(w(c.esi, 0x18))?.wrapping_sub(1);
    g.set_u32(w(c.esi, 0x18), c.eax)?;
    c.ecx = u32::from(g.u16(c.ebx)?);
    push(c, g, c.edi)?;
    push(c, g, c.esi)?;
    c.ecx &= 0x7fff;
    g.set_u32(w(c.esi, w(c.eax.wrapping_mul(4), 0x1c)), c.ecx)?;
    let n = g.u32(w(c.esi, 0x18))?;
    g.set_u32(w(c.esi, 0x18), w(n, 1))?;
    call(c, g, ENTRY, AFTER_SECOND)
}

/// `0x1ddfda`: both sides are done; drop the recorded plane.
fn after_second(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if stopped(c, g, true)? {
        return exit(c, g);
    }
    c.eax = g.u32(w(c.esi, 0x18))?.wrapping_sub(1);
    g.set_u32(w(c.esi, 0x18), c.eax)?;
    exit(c, g)
}

/// `0x1de008`: one side, AL 0 for the child at `+2`, 1 for `+5`.
fn one_side(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    c.eax &= 0xff;
    c.ecx = w(c.ebx, c.eax * 2);
    c.edx = (g.u32(w(w(c.eax, c.ecx), 1))? as i32 >> 8) as u32;
    push(c, g, c.edx)?;
    push(c, g, c.esi)?;
    call(c, g, ENTRY, AFTER_ONE)
}

/// `0x1de026`: the leaf child word EAX; EDX the BSP, ESI the context.
fn leaf_refs(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    if c.eax == u32::MAX {
        return exit(c, g);
    }
    c.ecx = g.u32(w(c.edx, 0x14))?;
    c.eax &= 0x7f_ffff;
    c.edi = w(c.ecx, c.eax * 4);
    c.ecx = g.u32(w(c.esi, 0x14))?;
    c.edx = g.u32(w(c.ecx, 0xc0c))?;
    g.set_u32(w(c.esp, 0x14), c.edi)?;
    if (c.edx as i32) < 0x100 {
        g.set_u32(w(c.ecx, w(c.edx.wrapping_mul(4), 0xc10)), c.eax)?;
        c.eax = g.u32(w(c.esi, 0x14))?;
        let n = g.u32(w(c.eax, 0xc0c))?;
        g.set_u32(w(c.eax, 0xc0c), w(n, 1))?;
    }
    c.eax = low8(c.eax, g.u8(w(c.esi, 0x21f))?);
    if c.eax & 0xff != 0 {
        return exit(c, g);
    }
    // Retail: `movzx ebx, word [edi+2]`; the first reference is wide here.
    let (first, count) = leaf(g, c.edi)?;
    c.ebx = first;
    c.edx = w(count, c.ebx);
    if c.ebx as i32 >= c.edx as i32 {
        return exit(c, g);
    }
    refs(c, g, count)
}

/// `0x1de1f4`: the next reference; false past the leaf's last.
fn next(c: &mut CpuAbi, g: &impl Memory) -> Fault<bool> {
    c.eax = g.u32(w(c.esp, 0x14))?;
    let (first, count) = leaf(g, c.eax)?;
    c.edx = first;
    c.eax = count;
    c.ebx = w(c.ebx, 1);
    c.edx = w(c.edx, c.eax);
    Ok((c.ebx as i32) < (c.edx as i32))
}

/// `0x1de080`: the references from EBX on; the first whose plane word is
/// recorded is walked.
fn refs(c: &mut CpuAbi, g: &mut impl Memory, count: u32) -> Result {
    // Nothing writes guest memory until matched() or exit(). Snapshot
    // exactly the recorded planes for this scan, never across a callback.
    // A trap, an invalid span or a nonstandard count keeps scalar ordering.
    if g.physical_read(c.esi, 0x1c).is_none() {
        return refs_scalar(c, g);
    }
    let bsp = g.u32(c.esi)?;
    let refs = g.u32(w(bsp, 0x1c))?;
    let n = g.u32(w(c.esi, 0x18))?;
    let mut planes = [0u8; 0x200];
    let len = (n as usize).saturating_mul(4);
    let start = w(c.esi, 0x1c);
    if len > planes.len()
        || (n != 0 && (g.physical_read(start, len).is_none()
            || g.read_bytes(start, &mut planes[..len], 1).is_err()))
    {
        return refs_scalar(c, g);
    }
    c.edi = bsp;
    if n != 0 {
        while c.ebx < c.edx {
            c.ebp = w(refs, c.ebx << 2);
            c.eax = movsx16(g.u16(c.ebp)?);
            let word = c.eax.to_le_bytes();
            if planes[..len].chunks_exact(4).any(|p| p == word) {
                return matched(c, g);
            }
            c.ebx += 1;
        }
        c.ecx = n;
    }
    // Last unsuccessful next(): EDX is still first + count, EAX the
    // leaf's byte count. With no recorded planes ECX stays untouched.
    c.eax = count;
    exit(c, g)
}

fn refs_scalar(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    loop {
        c.edi = g.u32(c.esi)?;
        c.eax = g.u32(w(c.edi, 0x1c))?;
        c.ebp = w(c.eax, c.ebx.wrapping_mul(4));
        c.eax = g.u32(w(c.esi, 0x18))?;
        c.edx = 0;
        if c.eax as i32 > 0 {
            c.eax = movsx16(g.u16(c.ebp)?);
            c.ecx = 0;
            loop {
                if g.u32(w(c.esi, w(c.ecx.wrapping_mul(4), 0x1c)))? == c.eax {
                    return matched(c, g);
                }
                c.edx = w(c.edx, 1);
                c.ecx = movsx16(c.edx as u16);
                if c.ecx as i32 >= g.u32(w(c.esi, 0x18))? as i32 {
                    break;
                }
            }
        }
        if !next(c, g)? {
            return exit(c, g);
        }
    }
}

/// The projection spills at ESP+10h..30h can overlap the inputs through
/// another mapping. Forward values only on plain, physically disjoint
/// spans. Traps and uncertain spans retain every load in retail order.
fn independent_projection(g: &impl Memory, stack: u32, plane: u32, center: u32) -> bool {
    let Some(frame) = g.physical_read(w(stack, 0x10), 0x20) else {
        return false;
    };
    [plane, center].into_iter().all(|input| {
        g.physical_read(input, 12).is_some_and(|base| {
            u64::from(base) + 12 <= u64::from(frame) || u64::from(frame) + 0x20 <= u64::from(base)
        })
    })
}

#[inline]
fn reload(g: &impl Memory, independent: bool, address: u32, value: u32) -> Fault<u32> {
    if independent { Ok(value) } else { g.u32(address) }
}

/// `0x1de0b4`: the reference at EBP lies on the recorded plane EAX. Pick
/// the plane normal's largest axis, the side, and the centre projected
/// onto the plane; walk the reference's 2D tree.
fn matched(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let mut fp = regs::begin(c, WHO);
    let mut x = Fpu::new(c, WHO, 2);
    c.ecx = g.u32(w(c.edi, 0xc))?;
    c.xmm[1] = [0; 16];
    c.eax &= 0x7fff;
    c.eax <<= 4;
    let nx = g.u32(w(c.eax, c.ecx))?;
    x.fld32(nx);
    c.eax = w(c.eax, c.ecx);
    c.ecx = g.u32(w(c.esi, 0xc))?;
    let independent = independent_projection(g, c.esp, c.eax, c.ecx);
    x.unary(unary_op::ABS);
    // xmm2: the centre's signed distance from the plane.
    let cz = g.u32(w(c.ecx, 8))?;
    load(c, 2, cz);
    let nz = g.u32(w(c.eax, 8))?;
    mulss(c, &mut fp, 2, nz);
    let cy = g.u32(w(c.ecx, 4))?;
    load(c, 0, cy);
    let ny = g.u32(w(c.eax, 4))?;
    mulss(c, &mut fp, 0, ny);
    addr(c, &mut fp, 2, 0);
    let cx = g.u32(c.ecx)?;
    load(c, 0, cx);
    mulss(c, &mut fp, 0, reload(g, independent, c.eax, nx)?);
    addr(c, &mut fp, 2, 0);
    subss(c, &mut fp, 2, g.u32(w(c.eax, 0xc))?);
    let abs_x = x.fstp32_store();
    g.set_u32(w(c.esp, 0x10), abs_x)?;
    x.fld32(reload(g, independent, w(c.eax, 4), ny)?);
    movaps(c, 0, 1);
    x.unary(unary_op::ABS);
    let neg = fp.sub(lo(c, 0), lo(c, 2));
    set_lo(c, 0, neg);
    let abs_y = x.fstp32_store();
    g.set_u32(w(c.esp, 0x2c), abs_y)?;
    x.fld32(reload(g, independent, w(c.eax, 8), nz)?);
    // The projected centre: centre - distance * normal, at [esp+18h].
    movaps(c, 2, 0);
    mulss(c, &mut fp, 2, reload(g, independent, c.eax, nx)?);
    x.unary(unary_op::ABS);
    addss(c, &mut fp, 2, reload(g, independent, c.ecx, cx)?);
    g.set_u32(w(c.esp, 0x18), lo(c, 2))?;
    movaps(c, 2, 0);
    mulss(c, &mut fp, 2, reload(g, independent, w(c.eax, 4), ny)?);
    addss(c, &mut fp, 2, reload(g, independent, w(c.ecx, 4), cy)?);
    g.set_u32(w(c.esp, 0x1c), lo(c, 2))?;
    load(c, 2, reload(g, independent, w(c.eax, 8), nz)?);
    let abs_z = x.fstp32_store();
    g.set_u32(w(c.esp, 0x28), abs_z)?;
    x.fld32(reload(g, independent, w(c.esp, 0x2c), abs_y)?);
    mulr(c, &mut fp, 2, 0);
    x.fld32(reload(g, independent, w(c.esp, 0x28), abs_z)?);
    addss(c, &mut fp, 2, reload(g, independent, w(c.ecx, 8), cz)?);
    load(c, 0, reload(g, independent, w(c.esp, 0x10), abs_x)?);
    // |z| below |y| (or unordered): CF.
    let (_, _, z_below_y) = x.fcomip_flags();
    x.pop_st0();
    x.commit(c);
    g.set_u32(w(c.esp, 0x20), lo(c, 2))?;
    let mut z = false;
    if !z_below_y {
        load(c, 2, reload(g, independent, w(c.esp, 0x28), abs_z)?);
        z = !below(fp.comiss(lo(c, 2), lo(c, 0)));
    }
    c.ecx = if z {
        2
    } else {
        load(c, 2, reload(g, independent, w(c.esp, 0x2c), abs_y)?);
        if below(fp.comiss(lo(c, 2), lo(c, 0))) { 0 } else { 1 }
    };
    g.set_u16(w(c.esi, 0x21c), c.ecx as u16)?;
    load(c, 0, g.u32(w(c.eax, c.ecx * 4))?);
    c.eax = u32::from(above(fp.comiss(lo(c, 0), lo(c, 1))));
    c.edx = (u32::from(g.u16(c.ebp)?) >> 15) & 1;
    let side = u8::from(c.eax as u8 != c.edx as u8);
    g.set_u8(w(c.esi, 0x21e), side)?;
    c.eax = w(u32::from(side), c.ecx * 2) * 6;
    c.ecx = movsx16(g.u16(w(c.eax, EDGES + 2))?);
    c.edx = movsx16(g.u16(w(c.eax, EDGES))?);
    load(c, 0, g.u32(w(c.esp, w(c.ecx.wrapping_mul(4), 0x18)))?);
    c.eax = g.u32(w(c.esp, w(c.edx.wrapping_mul(4), 0x18)))?;
    g.set_u32(w(c.esi, 0x220), c.eax)?;
    g.set_u32(w(c.esi, 0x224), lo(c, 0))?;
    regs::end(c, &fp, WHO);
    c.ecx = movsx16(g.u16(w(c.ebp, 2))?);
    push(c, g, c.ecx)?;
    push(c, g, c.esi)?;
    call(c, g, WALK, AFTER_WALK)
}
