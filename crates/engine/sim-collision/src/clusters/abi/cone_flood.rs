//! `0x0014a6d0`: the cluster flood for a cone (a point, a direction, a
//! range and a scale in `xmm5`): from a start cluster in `dx` it visits the
//! structure's portals, keeping each unvisited neighbouring cluster whose
//! portal lies inside the cone, and lists the visited clusters. The cousin
//! of the sphere flood `0x14a5b0`: the same epoch marks (`0x4e7418`,
//! stamped from the counter at `0x4e7414`), the same portal and cluster
//! records, a different portal test.
//!
//! Stack: point, direction, range, scale, capacity (`i16`), the output
//! array, an optional count pointer; `ret 0x1c`; the count in `ax`, clamped
//! to the capacity. The body replays retail register, spill and flag
//! producer for each exit, with its 0x410-byte frame
//! (`guest_layout::points::COLLISION_CONE_FLOOD`).
use crate::glue::{Memory, Result, add_flags, pop, push, ret};
use crate::queries::abi::regs::{self, addr, movaps, mulr, mulss};
use crate::replay;
use runtime::{CpuAbi, GuestFault};
use sim_core::det::Fp;

pub const SITES: &[u32] = &[];

/// The visit counter and the per-cluster marks it stamps.
const EPOCH: u32 = 0x004e_7414;
const MARKS: u32 = 0x004e_7418;
/// The byte that says a flood is active.
const ACTIVE: u32 = 0x004e_7411;
/// The active structure; `+0x60` its portals (36 bytes each), `+0xa0` its
/// clusters (176 bytes each).
const STRUCTURE: u32 = 0x004e_0348;
const PORTALS: u32 = 0x60;
const CLUSTERS: u32 = 0xa0;
const CLUSTER_PORTALS: u32 = 0x8c;
const CLUSTER_INDEX: u32 = 0x90;
/// The factor the cone's width scales by.
const WIDTH: u32 = 0x0045_dc0c;
const FRAME: u32 = 0x410;

fn sx(v: u32) -> u32 {
    v as u16 as i16 as i32 as u32
}

fn at(base: u32, k: u32) -> u32 {
    base.wrapping_add(k)
}

fn subr(c: &mut CpuAbi, fp: &mut Fp, d: usize, s: usize) {
    regs::subss(c, fp, d, regs::lo(c, s));
}

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Result {
    assert_eq!(pc, guest_layout::points::COLLISION_CONE_FLOOD.base, "cone flood: entered at {pc:#x}");
    let mut fp = regs::begin(c, "cone flood");
    c.esp = c.esp.wrapping_sub(FRAME);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(EPOCH)?.wrapping_add(1);
    c.eax = 0;
    c.ecx = sx(c.edx);
    c.ebx = 1;
    push(c, g, c.edi)?;
    g.set_u32(EPOCH, c.esi)?;
    g.set_u8(ACTIVE, 1)?;
    let start = MARKS.wrapping_add(c.ecx.wrapping_mul(4));
    if g.u32(start)? != c.esi {
        g.set_u32(start, c.esi)?;
    }
    let sp = c.esp;
    g.set_u16(at(sp, 0x20), c.edx as u16)?;
    loop {
        c.edx = g.u32(STRUCTURE)?;
        c.ebp = g.u32(at(c.edx, CLUSTERS))?;
        c.ebx = c.ebx.wrapping_sub(1);
        c.ecx = sx(c.ebx);
        let listed = g.u16(at(sp, c.ecx.wrapping_mul(2).wrapping_add(0x20)))?;
        c.edi = regs::low16(c.edi, listed);
        c.ecx = sx(c.edi).wrapping_mul(0xb0).wrapping_add(c.ebp);
        // cmp ax, [capacity]; jge: the output has room while ax < capacity.
        if (c.eax as u16 as i16) < g.u16(at(sp, 0x434))? as i16 {
            c.ebp = g.u32(at(sp, 0x438))?;
            c.esi = sx(c.eax);
            g.set_u16(at(c.ebp, c.esi.wrapping_mul(2)), c.edi as u16)?;
        }
        c.esi = g.u32(at(c.ecx, CLUSTER_PORTALS))?;
        c.eax = c.eax.wrapping_add(1);
        g.set_u32(at(sp, 0x18), c.eax)?;
        g.set_u32(at(sp, 0x10), 0)?;
        g.set_u32(at(sp, 0x14), c.esi)?;
        if (c.esi as i32) > 0 {
            c.edx = g.u32(at(c.edx, PORTALS))?;
            c.ebp = g.u32(at(c.ecx, CLUSTER_INDEX))?;
            c.ecx = 0;
            g.set_u32(at(sp, 0x1c), c.edx)?;
            loop {
                portal(c, g, &mut fp, sp)?;
                c.eax = g.u32(at(sp, 0x10))?.wrapping_add(1);
                c.ecx = sx(c.eax);
                g.set_u32(at(sp, 0x10), c.eax)?;
                if (c.ecx as i32) >= g.u32(at(sp, 0x14))? as i32 {
                    break;
                }
            }
            c.eax = g.u32(at(sp, 0x18))?;
        }
        if (c.ebx as u16 as i16) <= 0 {
            break;
        }
    }
    c.ecx = g.u32(at(sp, 0x43c))?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.set_u8(ACTIVE, 0)?;
    c.ebx = pop(c, g)?;
    if c.ecx != 0 {
        g.set_u16(c.ecx, c.eax as u16)?;
    }
    c.ecx = g.u32(at(c.esp, 0x424))?;
    if (c.eax as u16 as i16) > c.ecx as u16 as i16 {
        c.eax = regs::low16(c.eax, c.ecx as u16);
    }
    regs::end(c, &fp, "cone flood");
    add_flags(c, c.esp, FRAME);
    c.esp = c.esp.wrapping_add(FRAME);
    ret(g, c, 0x1c)
}

/// One portal of the cluster's list (`0x14a780` to `0x14a886`): the
/// neighbour is listed and marked when its portal's distance along the
/// direction is inside the cone.
fn portal(c: &mut CpuAbi, g: &mut impl Memory, fp: &mut Fp, sp: u32) -> std::result::Result<(), GuestFault> {
    c.ecx = sx(u32::from(g.u16(at(c.ebp, c.ecx.wrapping_mul(2)))?));
    c.eax = c.ecx.wrapping_mul(9);
    c.ecx = g.u32(at(sp, 0x1c))?;
    c.edx = regs::low16(c.edx, g.u16(at(c.ecx, c.eax.wrapping_mul(4)))?);
    c.ecx = at(c.ecx, c.eax.wrapping_mul(4));
    if c.edx as u16 == c.edi as u16 {
        c.edx = regs::low16(c.edx, g.u16(at(c.ecx, 2))?);
    }
    c.eax = g.u32(EPOCH)?;
    c.esi = sx(c.edx);
    let mark = MARKS.wrapping_add(c.esi.wrapping_mul(4));
    if g.u32(mark)? == c.eax {
        return Ok(());
    }
    c.eax = g.u32(at(sp, 0x424))?;
    regs::load(c, 2, g.u32(at(c.ecx, 8))?);
    regs::subss(c, fp, 2, g.u32(c.eax)?);
    regs::load(c, 3, g.u32(at(c.ecx, 0xc))?);
    regs::subss(c, fp, 3, g.u32(at(c.eax, 4))?);
    regs::load(c, 4, g.u32(at(c.ecx, 0x10))?);
    regs::subss(c, fp, 4, g.u32(at(c.eax, 8))?);
    c.eax = g.u32(at(sp, 0x428))?;
    regs::load(c, 0, g.u32(at(c.eax, 4))?);
    regs::load(c, 6, g.u32(at(c.eax, 8))?);
    regs::load(c, 1, g.u32(at(c.ecx, 0x14))?);
    mulr(c, fp, 6, 4);
    mulr(c, fp, 0, 3);
    addr(c, fp, 0, 6);
    regs::load(c, 6, g.u32(c.eax)?);
    mulr(c, fp, 6, 2);
    addr(c, fp, 0, 6);
    c.xmm[6] = [0; 16];
    subr(c, fp, 6, 1);
    if replay::below(fp.comiss(regs::lo(c, 0), regs::lo(c, 6))) {
        return Ok(());
    }
    movaps(c, 6, 1);
    regs::addss(c, fp, 6, g.u32(at(sp, 0x42c))?);
    if replay::below(fp.comiss(regs::lo(c, 6), regs::lo(c, 0))) {
        return Ok(());
    }
    movaps(c, 6, 1);
    mulss(c, fp, 6, g.u32(at(sp, 0x430))?);
    mulss(c, fp, 6, g.u32(WIDTH)?);
    addr(c, fp, 6, 0);
    mulr(c, fp, 6, 0);
    movaps(c, 0, 1);
    mulr(c, fp, 0, 1);
    addr(c, fp, 6, 0);
    movaps(c, 0, 2);
    mulr(c, fp, 0, 2);
    movaps(c, 1, 3);
    mulr(c, fp, 1, 3);
    addr(c, fp, 0, 1);
    movaps(c, 1, 4);
    mulr(c, fp, 1, 4);
    addr(c, fp, 0, 1);
    mulr(c, fp, 0, 5);
    mulr(c, fp, 0, 5);
    if replay::below(fp.comiss(regs::lo(c, 6), regs::lo(c, 0))) {
        return Ok(());
    }
    c.ecx = g.u32(EPOCH)?;
    c.eax = sx(c.ebx);
    g.set_u32(mark, c.ecx)?;
    g.set_u16(at(sp, c.eax.wrapping_mul(2).wrapping_add(0x20)), c.edx as u16)?;
    c.ebx = c.ebx.wrapping_add(1);
    Ok(())
}
