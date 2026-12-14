//! Volume surface callback (0x1de2c0). The three passes over the oriented
//! edge ring are deliberately separate. Vertices and edges each have an
//! ordered, bounded result list. Even a duplicate or an overflow counts as
//! a hit for the surface, suppressing the projected inside test.
use crate::glue::{Memory, Result, add_flags, at, call, pop, push, ret};
use crate::preflight::CollisionMemory;
use crate::queries::regs::{load, set_lo};
use runtime::{CpuAbi, GuestFault};
use sim_core::det::Fp;
use std::cmp::Ordering;

pub(super) const TEST: u32 = 0x0011_e5e0;
pub(super) const AFTER_TEST: u32 = 0x001d_e478;

fn exit(c: &mut CpuAbi, g: &impl Memory, saved_ebx: bool) -> Result {
    if saved_ebx {
        c.ebx = pop(c, g)?;
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    add_flags(c, c.esp, 0x28);
    c.esp = at(c.esp, 0x28);
    ret(g, c, 4)
}

type Read<T> = std::result::Result<T, GuestFault>;

fn side(g: &impl Memory, edge: u32, frame: u32) -> Read<u32> {
    let owner = g.u16(at(edge, 10))? as i16 as i32 as u32;
    Ok(u32::from(owner == g.u32(at(frame, 0x3c))?))
}

fn vertex(g: &impl Memory, edge: u32, side: u32) -> Read<u32> {
    Ok(u32::from(g.u16(at(edge, side << 1))?))
}

fn next(g: &impl Memory, edge: u32, side: u32) -> Read<u32> {
    Ok(u32::from(g.u16(at(edge, at(4, side << 1)))?))
}

/// movss followed by movhps puts y and z in the high half of the register.
fn packed(g: &impl Memory, p: u32) -> Read<[u32; 4]> {
    let x = g.u32(p)?;
    let yz = g.u64(at(p, 4))?;
    Ok([x, 0, yz as u32, (yz >> 32) as u32])
}

// The final surface insertion leaves the count in EDX, the scan index
// (or inserted ID) in ECX and the last comparison operand in EAX.
fn insert<M: CollisionMemory>(
    c: &mut CpuAbi,
    g: &mut M,
    list: u32,
    id: impl Fn(&M) -> Read<u32>,
) -> Read<()> {
    let trapped = g.trapped();
    c.edx = g.u32(list)?;
    c.ecx = 0;
    let mut count = c.edx;
    while (c.ecx as i32) < (count as i32) {
        c.eax = g.u32(at(list, at(4, c.ecx << 2)))?;
        if c.eax == id(g)? {
            return Ok(());
        }
        if trapped {
            count = g.u32(list)?;
        }
        c.ecx += 1;
        c.eax = c.ecx;
    }
    if (c.edx as i32) < 256 {
        c.ecx = id(g)?;
        g.set_u32(at(list, at(4, c.edx << 2)), c.ecx)?;
        let old = if trapped { g.u32(list)? } else { c.edx };
        g.set_u32(list, at(old, 1))?;
    }
    Ok(())
}

pub(super) fn entry(c: &mut CpuAbi, g: &mut impl CollisionMemory) -> Result {
    // Sticky watches count repeated reads. Keep the extra loads of the
    // ring head, scratch pointers and list lengths on that path.
    let trapped = g.trapped();
    c.esp = c.esp.wrapping_sub(0x28);
    c.edx = g.u32(at(c.esp, 0x2c))?;
    let surface = c.edx;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    let bsp = g.u32(c.esi)?;
    c.ecx = g.u32(at(bsp, 0x2c))?;
    c.ebp = at(c.ecx, c.edx << 3);
    let flags = g.u8(at(c.ebp, 4))?;
    push(c, g, c.edi)?;
    g.set_u32(at(c.esp, 0x14), c.ebp)?;
    if flags & 8 != 0 {
        let index = u32::from(g.u8(at(c.ebp, 5))?);
        if (index as i16) < g.u16(at(c.esi, 4))? as i16 {
            let index = if trapped {
                u32::from(g.u8(at(c.ebp, 5))?)
            } else {
                index
            };
            c.eax = g.u32(at(c.esi, 8))?;
            c.edx = index >> 5;
            c.ecx = index & 31;
            if g.u32(at(c.eax, c.edx << 2))? & (1 << c.ecx) == 0 {
                return exit(c, g, false);
            }
        }
    }
    let mut fp = Fp::for_guest(c.mxcsr);
    let radius = g.u32(at(c.esi, 0x10))?;
    let first = u32::from(g.u16(at(c.ebp, 2))?);
    g.set_u8(at(c.esp, 0xf), 0)?;
    let radius_sq = fp.mul(radius, radius);
    super::commit(c, &fp)?;
    load(c, 3, radius_sq);
    g.set_u32(at(c.esp, 0x20), at(c.esp, 0x10))?;
    push(c, g, c.ebx)?;
    let sp = c.esp;
    let mut index = first;
    // A valid ring must close within the range of its 16-bit links.
    for _ in 0..=u16::MAX {
        let bsp = if trapped { g.u32(c.esi)? } else { bsp };
        let edge = at(g.u32(at(bsp, 0x34))?, index * 12);
        let owner = g.u16(at(edge, 10))? as i16 as i32 as u32;
        let surface = if trapped {
            g.u32(at(sp, 0x3c))?
        } else {
            surface
        };
        let mut dir = u32::from(owner == surface);
        let id = vertex(g, edge, dir)?;
        let p = at(g.u32(at(bsp, 0x3c))?, id << 4);
        let center = g.u32(at(c.esi, 0xc))?;
        g.set_u32(at(sp, 0x28), dir)?;
        g.set_u32(at(sp, 0x20), p)?;
        g.set_u32(at(sp, 0x1c), center)?;
        let out = if trapped {
            g.u32(at(sp, 0x24))?
        } else {
            at(sp, 0x14)
        };
        let point = packed(g, if trapped { g.u32(at(sp, 0x20))? } else { p })?;
        let center = packed(
            g,
            if trapped {
                g.u32(at(sp, 0x1c))?
            } else {
                center
            },
        )?;
        let delta = fp.sub4(point, center);
        let [x2, _, y2, z2] = fp.mul4(delta, delta);
        let xy = fp.add(x2, y2);
        let distance = fp.add(xy, z2);
        if !fp.exact() {
            super::commit(c, &fp)?;
        }
        g.set_u32(out, distance)?;
        let measured = if trapped {
            g.u32(at(sp, 0x14))?
        } else {
            distance
        };
        let order = fp.comiss(radius_sq, measured);
        if !fp.exact() {
            super::commit(c, &fp)?;
        }
        if matches!(order, Some(Ordering::Greater | Ordering::Equal)) {
            let list = at(g.u32(at(c.esi, 0x14))?, 0x808);
            insert(c, g, list, |_| Ok(id))?;
            if trapped {
                dir = g.u32(at(sp, 0x28))?;
                c.ebp = g.u32(at(sp, 0x18))?;
            }
            g.set_u8(at(sp, 0x13), 1)?;
        }
        index = next(g, edge, dir)?;
        let first = if trapped {
            u32::from(g.u16(at(c.ebp, 2))?)
        } else {
            first
        };
        if index == first {
            // The first segment test may be handed to the runner.
            load(c, 1, center[0]);
            c.xmm[1][8..12].copy_from_slice(&center[2].to_le_bytes());
            c.xmm[1][12..].copy_from_slice(&center[3].to_le_bytes());
            set_lo(c, 2, distance);
            super::commit(c, &fp)?;
            c.ebx = if trapped {
                u32::from(g.u16(at(c.ebp, 2))?)
            } else {
                first
            };
            return test_edge(c, g);
        }
    }
    logging::gap!(
        (),
        "collision: volume surface {surface} has a broken edge ring"
    );
    exit(c, g, true)
}

/// 0x1de400. Keep the real guest frame and return PC so a segment
/// pretest that declines can resume here with the same arguments.
fn test_edge(c: &mut CpuAbi, g: &mut impl Memory) -> Result {
    let sp = c.esp;
    let bsp = g.u32(c.esi)?;
    c.edi = at(g.u32(at(bsp, 0x34))?, c.ebx * 12);
    c.ebp = g.u32(at(bsp, 0x3c))?;
    let dir = side(g, c.edi, sp)?;
    g.set_u32(at(sp, 0x28), dir)?;
    c.ecx = at(c.ebp, vertex(g, c.edi, dir)? << 4);
    let radius = g.u32(at(c.esi, 0x10))?;
    push(c, g, radius)?;
    c.edx = at(sp, 0x2c);
    let offset = vertex(g, c.edi, dir ^ 1)? << 4;
    let p = at(c.ebp, offset);
    add_flags(c, offset, c.ebp);
    let mut fp = Fp::for_guest(c.mxcsr);
    for k in [0, 4, 8] {
        let delta = fp.sub(g.u32(at(p, k))?, g.u32(at(c.ecx, k))?);
        if !fp.exact() {
            super::commit(c, &fp)?;
        }
        load(c, 0, delta);
        if k == 8 {
            c.eax = g.u32(at(c.esi, 0xc))?;
        }
        g.set_u32(at(c.edx, k), delta)?;
    }
    super::commit(c, &fp)?;
    call(c, g, TEST, AFTER_TEST)
}

pub(super) fn after_test(c: &mut CpuAbi, g: &mut impl CollisionMemory) -> Result {
    let sp = c.esp;
    if c.eax & 0xff != 0 {
        let list = at(g.u32(at(c.esi, 0x14))?, 0x404);
        let id = c.ebx;
        insert(c, g, list, |_| Ok(id))?;
        g.set_u8(at(sp, 0x13), 1)?;
    }
    c.eax = g.u32(at(sp, 0x28))?;
    c.ecx = g.u32(at(sp, 0x18))?;
    c.ebx = next(g, c.edi, c.eax)?;
    c.edx = u32::from(g.u16(at(c.ecx, 2))?);
    if c.ebx != c.edx {
        return test_edge(c, g);
    }
    c.eax = u32::from(g.u8(at(sp, 0x13))?);
    if c.eax != 0 || inside(c, g)? {
        let list = g.u32(at(c.esi, 0x14))?;
        if g.trapped() {
            insert(c, g, list, |g| g.u32(at(sp, 0x3c)))?;
        } else {
            let id = g.u32(at(sp, 0x3c))?;
            insert(c, g, list, |_| Ok(id))?;
        }
    }
    exit(c, g, true)
}

/// 0x1de4e4. Reject a projected centre strictly outside any half-plane.
/// Preserve the final scalar registers on both the hit and miss paths.
fn inside(c: &mut CpuAbi, g: &mut impl CollisionMemory) -> Read<bool> {
    let trapped = g.trapped();
    let mut fp = Fp::for_guest(c.mxcsr);
    c.xmm[4] = [0; 16];
    let sp = c.esp;
    let bsp = g.u32(c.esi)?;
    let edges = g.u32(at(bsp, 0x34))?;
    let vertices = g.u32(at(bsp, 0x3c))?;
    let orientation = u32::from(g.u8(at(c.esi, 0x21e))?);
    let first = if trapped {
        u32::from(g.u16(at(c.ecx, 2))?)
    } else {
        c.edx
    };
    g.set_u32(at(sp, 0x28), edges)?;
    let axis = g.u16(at(c.esi, 0x21c))? as i16 as i32;
    let row = at(
        sim_collision::layout::PROJECTION,
        ((axis * 2 + orientation as i32) * 6) as u32,
    );
    c.eax = (g.u16(row)? as i16 as i32 as u32) << 2;
    c.edx = (g.u16(at(row, 2))? as i16 as i32 as u32) << 2;
    g.set_u32(at(sp, 0x18), first)?;
    g.set_u32(at(sp, 0x24), c.eax)?;
    g.set_u32(at(sp, 0x20), c.edx)?;
    let mut index = first;
    for _ in 0..=u16::MAX {
        let edges = if trapped { g.u32(at(sp, 0x28))? } else { edges };
        let edge = at(edges, index * 12);
        let dir = side(g, edge, sp)?;
        let orientation = if trapped {
            u32::from(g.u8(at(c.esi, 0x21e))?)
        } else {
            orientation
        };
        g.set_u32(at(sp, 0x1c), dir)?;
        let a = at(vertices, vertex(g, edge, dir)? << 4);
        c.ecx = at(vertices, vertex(g, edge, dir ^ 1)? << 4);
        let (ax, ay) = if trapped {
            let axis = g.u16(at(c.esi, 0x21c))? as i16 as i32;
            let row = at(
                sim_collision::layout::PROJECTION,
                ((axis * 2 + orientation as i32) * 6) as u32,
            );
            let u = (g.u16(row)? as i16 as i32 as u32) << 2;
            let v = (g.u16(at(row, 2))? as i16 as i32 as u32) << 2;
            let ay = g.u32(at(a, v))?;
            let ax = g.u32(at(a, u))?;
            c.eax = g.u32(at(sp, 0x24))?;
            c.edx = g.u32(at(sp, 0x20))?;
            (ax, ay)
        } else {
            (g.u32(at(a, c.eax))?, g.u32(at(a, c.edx))?)
        };
        let x = g.u32(at(c.esi, 0x220))?;
        let y = g.u32(at(c.esi, 0x224))?;
        let ax = fp.sub(ax, x);
        let ay = fp.sub(ay, y);
        let bx = g.u32(at(c.ecx, c.eax))?;
        let by = g.u32(at(c.ecx, c.edx))?;
        let by = fp.sub(by, if trapped { g.u32(at(c.esi, 0x224))? } else { y });
        let bx = fp.sub(bx, if trapped { g.u32(at(c.esi, 0x220))? } else { x });
        let left = fp.mul(by, ax);
        let right = fp.mul(ay, bx);
        let cross = fp.sub(left, right);
        for (r, value) in [cross, ax, right, bx].into_iter().enumerate() {
            load(c, r, value);
        }
        let order = fp.comiss(0, cross);
        if !fp.exact() || order == Some(Ordering::Greater) {
            super::commit(c, &fp)?;
            return Ok(false);
        }
        let dir = if trapped { g.u32(at(sp, 0x1c))? } else { dir };
        index = next(g, edge, dir)?;
        let first = if trapped { g.u32(at(sp, 0x18))? } else { first };
        if index == first {
            c.eax = index;
            super::commit(c, &fp)?;
            return Ok(true);
        }
    }
    let surface = g.u32(at(sp, 0x3c))?;
    logging::gap!(
        Ok(false),
        "collision: volume surface {surface} has a broken projected ring"
    )
}
