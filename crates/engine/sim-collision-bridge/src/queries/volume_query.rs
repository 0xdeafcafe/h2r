//! `0x0016a440`: the volume query over the structure's clusters and the
//! objects in them (stack: flags, a point, a radius, four more and the
//! result block; EAX the result). The frame is 0x1018 bytes behind the
//! stack probe `0x00320560`, which the body replays inline (its reads,
//! its three stores, its registers and flags). The radius is widened on
//! the x87 stack (`fld`, `fadd`, `fstp`). Each guest call is a call
//! transfer resumed at the retail site after it
//! (`guest_layout::points::COLLISION_VOLUME_QUERY`).
mod bounds;
pub(crate) mod records;

use crate::glue::{Memory, add_flags, call, logic_flags, pop, push, ret};
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_core::det::{self, X87};
use sim_objects::marks::{self, Marks};

type Out = Result<TransferAbi, GuestFault>;

const ENTRY: u32 = 0x0016_a440;
const FRAME: u32 = 0x1018;
/// The first retail instruction after the probe call.
const AFTER_PROBE: u32 = 0x0016_a44a;
/// The addend the radius is widened by.
const WIDEN: u32 = 0x0045_df78;
/// The loaded structure BSP's index (`i16`).
const ACTIVE_BSP: u32 = 0x0046_86c4;
const SEGMENT_BSP: u32 = 0x004e_0340;
const BREAKABLES: u32 = 0x004e_d280;
const STRUCTURE: u32 = 0x004e_0348;
/// The cluster marks (`+ 4 * cluster`), their counter and its flag.
const CLUSTER_MARKS: u32 = 0x004e_7418;
const CLUSTER_COUNTER: u32 = 0x004e_7414;
const CLUSTER_FLAG: u32 = 0x004e_7411;
/// The instance marks (`+ 4 * key`), their counter and its flag.
const INSTANCE_MARKS: u32 = 0x004e_7c20;
const INSTANCE_COUNTER: u32 = 0x004e_7c1c;
const INSTANCE_FLAG: u32 = 0x004e_7c18;
/// The object marks' counter and its flag; each index's mark is the
/// installed array's (`sim_objects::marks`, retail's `0x4de300 + 4 * index`).
#[cfg(test)]
const OBJECT_MARKS: u32 = Marks::RETAIL.base;
const OBJECT_COUNTER: u32 = Marks::RETAIL.generation;
const OBJECT_FLAG: u32 = Marks::RETAIL.active;
/// The object table header and the object cluster lists' table.
const OBJECT_TABLE: u32 = 0x004d_e2e4;
const OBJECT_LISTS: u32 = 0x004d_e2e0;

/// The BSP search; `eax` the BSP, `ecx` 0x100, `edx` the mask, `esi` the
/// output; stack: the widened radius and the point.
const SEARCH: u32 = 0x001d_de10;
/// The instance-geometry search over a cluster list.
const INSTANCES: u32 = 0x0024_5aa0;
/// One cluster's instance test.
const CLUSTER_TEST: u32 = 0x0016_a0a0;
/// One object's test.
const OBJECT_TEST: u32 = 0x0016_a280;

/// EBX holds flags & 1 across the search. With it clear, only the private
/// result's leaf list is live in after_instances, for cluster enumeration.
pub(crate) const AFTER_SEARCH: u32 = 0x0016_a4c3;
const AFTER_INSTANCES: u32 = 0x0016_a4eb;
const AFTER_CLUSTER_TEST: u32 = 0x0016_a62b;
const AFTER_OBJECT_TEST: u32 = 0x0016_a6fc;
pub const SITES: &[u32] = &[AFTER_SEARCH, AFTER_INSTANCES, AFTER_CLUSTER_TEST, AFTER_OBJECT_TEST];

pub fn run(c: &mut CpuAbi, g: &mut impl Memory, pc: u32) -> Out {
    match pc {
        ENTRY => entry(c, g),
        AFTER_SEARCH => after_search(c, g),
        AFTER_INSTANCES => after_instances(c, g),
        AFTER_CLUSTER_TEST => {
            c.edx = g.u32(INSTANCE_COUNTER)?;
            c.ebp = g.u32(OBJECT_TABLE)?;
            instance_next(c, g)
        }
        AFTER_OBJECT_TEST => {
            c.ebp = g.u32(OBJECT_TABLE)?;
            objects_next(c, g)
        }
        _ => unimplemented!("collision: volume query: entered at {pc:#x}"),
    }
}

/// `mov eax, 1018h; call _chkstk` replayed: the call's return word, the
/// probe's saved `ecx`, its page reads and the new frame.
fn probe(c: &mut CpuAbi, g: &mut impl Memory) -> Result<(), GuestFault> {
    c.eax = FRAME;
    let base = c.esp;
    g.set_u32(base.wrapping_sub(4), AFTER_PROBE)?;
    g.set_u32(base.wrapping_sub(8), c.ecx)?;
    // ecx = esp + 8; one page, then the rest of the frame.
    let page = base.wrapping_sub(0x1000);
    g.u32(page)?;
    let low = base.wrapping_sub(FRAME);
    let at_probe = base.wrapping_sub(8);
    let word = g.u32(low)?;
    logic_flags(c, word & at_probe);
    g.set_u32(low.wrapping_sub(4), AFTER_PROBE)?;
    c.ecx = g.u32(at_probe)?;
    c.eax = AFTER_PROBE;
    c.esp = low;
    Ok(())
}

fn entry(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    probe(c, g)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    c.ebp = g.u32(c.esp.wrapping_add(0x1040))?;
    c.eax = 0;
    c.ecx = c.ebp;
    g.set_u32(c.ecx, c.eax)?;
    g.set_u16(c.ecx.wrapping_add(4), c.eax as u16)?;
    c.eax = g.u32(c.esp.wrapping_add(0x1024))?;
    c.ebx = c.eax & 1;
    if c.ebx == 0 && c.eax & 0xc == 0 {
        return finish(c, g);
    }
    // The radius widened on the x87 stack, stored over its argument.
    let radius = g.u32(c.esp.wrapping_add(0x102c))?;
    c.ecx = g.u16(ACTIVE_BSP)? as i16 as i32 as u32;
    let widened = widen(c, radius, g.u32(WIDEN)?);
    c.eax = g.u32(c.esp.wrapping_add(0x1028))?;
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(SEGMENT_BSP)?;
    g.set_u32(c.esp.wrapping_add(0x1034), widened)?;
    c.edx = g.u32(c.esp.wrapping_add(0x1034))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(BREAKABLES)?;
    c.ecx <<= 5;
    push(c, g, c.eax)?;
    c.edx = c.ecx.wrapping_add(c.edx).wrapping_add(1);
    c.esi = c.esp.wrapping_add(0x20);
    c.ecx = 0x100;
    c.eax = c.edi;
    call(c, g, SEARCH, AFTER_SEARCH)
}

/// `fld dword a; fadd dword b; fstp dword`, under the guest's control
/// word. A control word or tag state off that model is a named gap.
fn widen(c: &mut CpuAbi, a: u32, b: u32) -> u32 {
    if !det::x87_env(c.x87.control, c.x87.status, c.x87.tag, 1) {
        unimplemented!(
            "collision: volume query: x87 env (control {:#x} status {:#x} tag {:#x})",
            c.x87.control,
            c.x87.status,
            c.x87.tag
        );
    }
    let x = X87::new(c.x87.control);
    let sum = x.add(x.load32(a), x.load32(b));
    let out = x.store32(sum);
    c.x87.status |= x.flags() & 0x3f;
    out
}

fn after_search(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if c.eax & 0xff != 0 && c.ebx != 0 {
        if let Some((bsp, topology)) = sim_collision::wide_level::named_edges(c.edi) {
            // A wide structure BSP: its records come from its own arrays,
            // as `0x245aa0` would leave them (`records`).
            let a = records::Args {
                matrix: 0,
                height: g.u32(c.esp.wrapping_add(0x1038))?,
                value: g.u32(c.esp.wrapping_add(0x103c))?,
                first: u32::MAX,
                second: u32::MAX,
                block: c.ebp,
            };
            let [surfaces, edges, vertices] = records::read_lists(g, c.esi)?;
            let lists = records::Lists { surfaces: &surfaces, edges: &edges, vertices: &vertices };
            c.ebx = c.ebp;
            c.edi = c.esi;
            records::write(c, g, &bsp, &topology, &lists, c.esi, &a)?;
            return after_instances(c, g);
        }
        c.eax = g.u32(c.esp.wrapping_add(0x103c))?;
        c.ecx = g.u32(c.esp.wrapping_add(0x1038))?;
        push(c, g, u32::MAX)?;
        push(c, g, u32::MAX)?;
        push(c, g, c.eax)?;
        push(c, g, c.ecx)?;
        push(c, g, c.edi)?;
        c.ebx = c.ebp;
        c.eax = 0;
        c.edi = c.esi;
        return call(c, g, INSTANCES, AFTER_INSTANCES);
    }
    after_instances(c, g)
}

/// `0x16a4eb`: the search's cluster count and the marks' start.
fn after_instances(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.ecx = g.u32(c.esp.wrapping_add(0xc24))?;
    c.ebx = g.u32(c.esp.wrapping_add(0x102c))?;
    let some = (c.ecx as i32) > 0;
    if !(some && c.ebx & 4 != 0) && c.ebx & 8 == 0 {
        return pop_finish(c, g);
    }
    c.edx = g.u32(CLUSTER_COUNTER)?.wrapping_add(1);
    g.set_u32(CLUSTER_COUNTER, c.edx)?;
    g.set_u8(CLUSTER_FLAG, 1)?;
    if c.ebx & 4 != 0 {
        let n = g.u32(INSTANCE_COUNTER)?.wrapping_add(1);
        g.set_u32(INSTANCE_COUNTER, n)?;
        g.set_u8(INSTANCE_FLAG, 1)?;
    }
    if c.ebx & 8 != 0 {
        c.esi = g.u32(OBJECT_COUNTER)?.wrapping_add(1);
        g.set_u32(OBJECT_COUNTER, c.esi)?;
        g.set_u8(OBJECT_FLAG, 1)?;
        if c.ebx & 0x1fff0 == 0 {
            c.ebx |= 0x1fff0;
        }
    }
    c.eax = 0;
    g.set_u32(c.esp.wrapping_add(0x10), c.eax)?;
    if (c.ecx as i32) <= 0 {
        return cleanup(c, g);
    }
    c.ebp = g.u32(OBJECT_TABLE)?;
    cluster(c, g)
}

/// `0x16a574`: the cluster `[esp + 10h]` of the search's list. `edx` is
/// the cluster counter.
fn cluster(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    let index = g.u32(c.esp.wrapping_add(0x10))?;
    c.eax = g.u32(c.esp.wrapping_add(index.wrapping_mul(4)).wrapping_add(0xc28))?;
    if c.eax != u32::MAX {
        c.ecx = g.u32(STRUCTURE)?;
        c.ecx = g.u32(c.ecx.wrapping_add(0x30))?;
        c.eax = g.u16(c.ecx.wrapping_add(c.eax.wrapping_mul(8)))? as i16 as i32 as u32;
    } else {
        c.eax = u32::MAX;
    }
    c.ecx = (c.eax as u16 as i16 as i32 as u32) << 2;
    let mark = g.u32(c.ecx.wrapping_add(CLUSTER_MARKS))?;
    g.set_u32(c.esp.wrapping_add(0x14), c.ecx)?;
    if mark == c.edx {
        return cluster_next(c, g);
    }
    g.set_u32(c.ecx.wrapping_add(CLUSTER_MARKS), c.edx)?;
    if c.ebx & 4 != 0 {
        c.edx = g.u32(STRUCTURE)?;
        c.eax = c.eax.wrapping_mul(0xb0).wrapping_add(g.u32(c.edx.wrapping_add(0xa0))?);
        c.esi = c.eax;
        c.eax = g.u32(c.esi.wrapping_add(0x98))?;
        c.edi = 0;
        if (c.eax as i32) > 0 {
            c.edx = g.u32(INSTANCE_COUNTER)?;
            return instance(c, g);
        }
    }
    objects(c, g)
}

/// `0x16a5e0`: the cluster's instance keys from `edi`; `edx` is the
/// instance counter.
fn instance(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    // Mark every first visit before culling, as the retail loop does.
    let query = bounds::Query::read(c, g);
    loop {
        c.eax = g.u32(c.esi.wrapping_add(0x9c))?;
        c.ecx = g.u16(c.eax.wrapping_add(c.edi.wrapping_mul(2)))? as i16 as i32 as u32;
        c.eax = c.ecx as u16 as i16 as i32 as u32;
        let mark = INSTANCE_MARKS.wrapping_add(c.eax.wrapping_mul(4));
        if g.u32(mark)? != c.edx {
            g.set_u32(mark, c.edx)?;
            if !query.as_ref().is_some_and(|q| q.instance_disjoint(g, c.eax)) {
                break;
            }
        }
        if !next_key(c, g)? {
            return objects(c, g);
        }
    }
    // The frame's arguments again, six of them: flags, a1, a2, a3, a4, a7.
    c.edx = g.u32(c.esp.wrapping_add(0x1048))?;
    c.eax = g.u32(c.esp.wrapping_add(0x103c))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(c.esp.wrapping_add(0x103c))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(c.esp.wrapping_add(0x103c))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(c.esp.wrapping_add(0x103c))?;
    push(c, g, c.eax)?;
    push(c, g, c.edx)?;
    push(c, g, c.ebx)?;
    call(c, g, CLUSTER_TEST, AFTER_CLUSTER_TEST)
}

/// `0x16a637`: the next instance key, or the cluster's objects.
fn instance_next(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if next_key(c, g)? {
        return instance(c, g);
    }
    objects(c, g)
}

/// Advance `edi`; past the last key, `ecx` takes the cluster's mark offset
/// back.
fn next_key(c: &mut CpuAbi, g: &mut impl Memory) -> Result<bool, GuestFault> {
    c.eax = g.u32(c.esi.wrapping_add(0x98))?;
    c.edi = c.edi.wrapping_add(1);
    if (c.edi as i32) < (c.eax as i32) {
        return Ok(true);
    }
    c.ecx = g.u32(c.esp.wrapping_add(0x14))?;
    Ok(false)
}

/// `0x16a646`: the cluster's object list, when the flags ask for objects.
fn objects(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if c.ebx & 8 == 0 {
        return cluster_next(c, g);
    }
    c.eax = g.u32(OBJECT_LISTS)?;
    c.esi = g.u32(c.ecx.wrapping_add(c.eax))?;
    advance(c, g)?;
    if c.ecx == u32::MAX {
        return cluster_next(c, g);
    }
    object(c, g)
}

/// The object list's next link: `esi` the current link (`-1` for none),
/// `ecx` the object it names or `-1`, `edi` its record, `esi` the link
/// after it. The prefetch of the next record has no effect.
fn advance(c: &mut CpuAbi, g: &mut impl Memory) -> Result<(), GuestFault> {
    if c.esi == u32::MAX {
        c.ecx = u32::MAX;
        return Ok(());
    }
    c.ecx = g.u32(c.ebp.wrapping_add(0x24))?;
    c.edx = g.u32(c.ebp.wrapping_add(0x44))?;
    c.esi &= 0xffff;
    c.esi = c.esi.wrapping_mul(c.ecx).wrapping_add(c.edx);
    c.edi = c.esi;
    c.esi = g.u32(c.edi.wrapping_add(8))?;
    if c.esi != u32::MAX {
        c.eax = (c.esi & 0xffff).wrapping_mul(c.ecx).wrapping_add(c.edx);
    }
    c.ecx = g.u32(c.edi.wrapping_add(4))?;
    Ok(())
}

/// `0x16a6a0`: one object of the list; `ecx` its word.
fn object(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    // A cluster can hold hundreds of objects. Mark every first visit
    // before culling, exactly as the original object-list loop does.
    let query = bounds::Query::read(c, g);
    let marks = marks::current();
    loop {
        c.edx = g.u32(OBJECT_COUNTER)?;
        c.eax = c.ecx & 0xffff;
        // A slot past the marks counts as marked, with a gap.
        if let Some(mark) = marks::at_or_gap(&marks, c.ecx, "volume query 16a440")
            && g.u32(mark)? != c.edx
        {
            g.set_u32(mark, c.edx)?;
            if !query.as_ref().is_some_and(|q| q.object_disjoint(g, c.ecx)) {
                break;
            }
        }
        advance(c, g)?;
        if c.ecx == u32::MAX {
            return cluster_next(c, g);
        }
    }
    // Nine arguments: ecx, ebx, then the frame's a1..a7 and flags.
    c.edx = g.u32(c.esp.wrapping_add(0x1048))?;
    c.eax = g.u32(c.esp.wrapping_add(0x1044))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(c.esp.wrapping_add(0x1044))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(c.esp.wrapping_add(0x1044))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(c.esp.wrapping_add(0x1044))?;
    push(c, g, c.eax)?;
    c.eax = g.u32(c.esp.wrapping_add(0x1044))?;
    push(c, g, c.edx)?;
    c.edx = g.u32(c.esp.wrapping_add(0x1044))?;
    push(c, g, c.eax)?;
    push(c, g, c.edx)?;
    push(c, g, c.ebx)?;
    push(c, g, c.ecx)?;
    call(c, g, OBJECT_TEST, AFTER_OBJECT_TEST)
}

/// `0x16a702`: the next object of the list.
fn objects_next(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    advance(c, g)?;
    if c.ecx != u32::MAX {
        return object(c, g);
    }
    cluster_next(c, g)
}

/// `0x16a743`: the next cluster of the search's list.
fn cluster_next(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.eax = g.u32(c.esp.wrapping_add(0x10))?;
    c.ecx = g.u32(c.esp.wrapping_add(0xc24))?;
    c.eax = c.eax.wrapping_add(1);
    g.set_u32(c.esp.wrapping_add(0x10), c.eax)?;
    if (c.eax as i32) < (c.ecx as i32) {
        c.edx = g.u32(CLUSTER_COUNTER)?;
        return cluster(c, g);
    }
    c.ebp = g.u32(c.esp.wrapping_add(0x1048))?;
    cleanup(c, g)
}

/// `0x16a762`: the walk's flags clear.
fn cleanup(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    if c.ebx & 8 != 0 {
        g.set_u8(OBJECT_FLAG, 0)?;
    }
    if c.ebx & 4 != 0 {
        g.set_u8(INSTANCE_FLAG, 0)?;
    }
    g.set_u8(CLUSTER_FLAG, 0)?;
    pop_finish(c, g)
}

/// `0x16a781`: `pop edi; pop esi`, then [`finish`].
fn pop_finish(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    finish(c, g)
}

/// `0x16a783`: the result is 1 when any of its three words is set.
fn finish(c: &mut CpuAbi, g: &mut impl Memory) -> Out {
    let set = [0, 2, 4].into_iter().try_fold(false, |any, at| {
        Ok::<_, GuestFault>(any || g.u16(c.ebp.wrapping_add(at))? != 0)
    })?;
    c.ebp = pop(c, g)?;
    c.eax = u32::from(set);
    c.ebx = pop(c, g)?;
    add_flags(c, c.esp, FRAME);
    c.esp = c.esp.wrapping_add(FRAME);
    ret(g, c, 0x20)
}
