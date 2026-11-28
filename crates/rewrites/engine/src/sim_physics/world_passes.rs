//! The collide phase's world passes (docs/engine/havok-collide.md, "The
//! world passes"): the pending island merges `0x0030f6b0`, the two
//! removal lists `0x0030fc30` (entities) and `0x0030cda0` (constraints), and the two
//! listener walks `0x003188c0` (per island) and `0x003187a0` (per step).
//! Frame replays: the walks, the reference counts and the listener array
//! compaction run here; the merge, its lock and unlock, the removals, the
//! keep test and every virtual stay guest calls, resumed in this frame
//! with retail's registers and stack.
use super::*;
use crate::sim_objects::alu::cmp16;

pub const GUEST_CALLS: &[u32] = &[MERGE, UNLOCK, LOCK, KEEP, ENTITIES.remove, CONSTRAINTS.remove];

pub(super) const MERGE_SITES: &[u32] = &[0x30f6dd, 0x30f6e9, 0x30f6ef];
pub(super) const ENTITY_RELEASE_SITES: &[u32] = &[0x30fc5f, 0x30fc79, 0x30fc90];
pub(super) const CONSTRAINT_RELEASE_SITES: &[u32] = &[0x30cdd2, 0x30cdec, 0x30ce03];
pub(super) const ISLAND_LISTENER_SITES: &[u32] = &[0x3188f4];
pub(super) const STEP_LISTENER_SITES: &[u32] = &[0x3187c8];

const LOCK: u32 = 0x278eb0;
const UNLOCK: u32 = 0x278ed0;
const MERGE: u32 = 0x30f030;
/// Whether a released object is still referenced elsewhere (cdecl, `al`).
const KEEP: u32 = 0x279740;

/// `inc` keeps the carry flag.
fn inc(c: &mut CpuAbi, x: u32) -> u32 {
    keep_carry(c, |c| arithmetic(c, x, 1, false))
}

/// `dec` keeps the carry flag.
fn dec(c: &mut CpuAbi, x: u32) -> u32 {
    keep_carry(c, |c| arithmetic(c, x, 1, true))
}

fn keep_carry(c: &mut CpuAbi, f: impl FnOnce(&mut CpuAbi) -> u32) -> u32 {
    let carry = (c.eflags & 1, c.eflags_defined & 1);
    let out = f(c);
    c.eflags = (c.eflags & !1) | carry.0;
    c.eflags_defined = (c.eflags_defined & !1) | carry.1;
    out
}

/// `dec word ptr [a]`: CF kept.
fn dec16(c: &mut CpuAbi, g: &mut Guest, a: u32) -> Result<u32> {
    let v = u32::from(g.u16(a)?);
    let r = v.wrapping_sub(1) & 0xffff;
    g.set_u16(a, r as u16)?;
    let of = u32::from(v == 0x8000) << 11;
    let flags = status(r, 0x8000) | ((v ^ 1 ^ r) & 0x10) | of;
    c.eflags = (c.eflags & (1 | !ARITH)) | flags;
    c.eflags_defined |= ARITH & !1;
    Ok(r)
}

// --- 0x0030f6b0: the pending merges ------------------------------------

/// World `+0x20` the pending pairs of entities (8 bytes each), `+0x24`
/// the count. A pair whose islands (`entity+0x44`) differ merges them,
/// under the first island's lock.
pub(super) fn merges(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    match pc {
        0x30f6b0 => {
            push(c, g, c.ebp)?;
            push(c, g, c.edi)?;
            c.edi = c.ecx;
            c.eax = g.u32(c.edi.wrapping_add(0x24))?;
            c.ebp = 0;
            arithmetic(c, c.eax, 0, true);
            if (c.eax as i32) <= 0 {
                g.set_u32(c.edi.wrapping_add(0x24), c.ebp)?;
                c.edi = pop(c, g)?;
                c.ebp = pop(c, g)?;
                return g.ret(c, 0);
            }
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            merge_pair(c, g)
        }
        0x30f6dd => {
            c.esp = arithmetic(c, c.esp, 4, false);
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            c.ecx = c.edi;
            g.call(c, MERGE, MERGE_SITES[1])
        }
        0x30f6e9 => {
            push(c, g, c.esi)?;
            g.call(c, UNLOCK, MERGE_SITES[2])
        }
        0x30f6ef => {
            c.esp = arithmetic(c, c.esp, 4, false);
            merge_next(c, g)
        }
        _ => unreachable!(),
    }
}

/// `0x0030f6c0`: pair `ebp`.
fn merge_pair(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.edi.wrapping_add(0x20))?;
    let pair = c.eax.wrapping_add(c.ebp.wrapping_mul(8));
    c.ecx = g.u32(pair)?;
    c.edx = g.u32(pair.wrapping_add(4))?;
    c.esi = g.u32(c.ecx.wrapping_add(0x44))?;
    c.ebx = g.u32(c.edx.wrapping_add(0x44))?;
    arithmetic(c, c.esi, c.ebx, true);
    c.eax = pair;
    if c.esi == c.ebx {
        return merge_next(c, g);
    }
    push(c, g, c.esi)?;
    g.call(c, LOCK, MERGE_SITES[0])
}

/// `0x0030f6f2`.
fn merge_next(c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.edi.wrapping_add(0x24))?;
    c.ebp = inc(c, c.ebp);
    arithmetic(c, c.ebp, c.eax, true);
    if (c.ebp as i32) < (c.eax as i32) {
        return merge_pair(c, g);
    }
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.set_u32(c.edi.wrapping_add(0x24), 0)?;
    c.edi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    g.ret(c, 0)
}

// --- 0x0030fc30 / 0x0030cda0: the released objects ---------------------

/// The two release passes differ in their list, the island test and the
/// register the destructor's vtable passes through.
struct Release {
    list: u32,
    count: u32,
    /// The object's `+0x0c` holds the entity (constraints), else the object
    /// is the entity.
    via_entity: bool,
    remove: u32,
    sites: &'static [u32],
    /// `0x30fc30` reads the vtable into eax, `0x30cda0` into edx.
    vtable_in_edx: bool,
}

const ENTITIES: Release = Release {
    list: 0xf0, count: 0xf4, via_entity: false, remove: 0x30f800, sites: ENTITY_RELEASE_SITES, vtable_in_edx: false,
};
const CONSTRAINTS: Release = Release {
    list: 0xfc, count: 0x100, via_entity: true, remove: 0x30ca30, sites: CONSTRAINT_RELEASE_SITES, vtable_in_edx: true,
};

pub(super) fn entity_release(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    release(&ENTITIES, c, g, pc)
}

pub(super) fn constraint_release(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    release(&CONSTRAINTS, c, g, pc)
}

/// World `+list` the released objects, `+count` their count. An object
/// still in an island leaves it (`remove(&scratch, object)`); then its
/// reference count `+6` drops, and at zero it is kept (count 1) when
/// `KEEP` says so, else its destructor `vt[0](1)` runs.
fn release(r: &Release, c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    if pc == r.sites[0] {
        return release_count(r, c, g);
    }
    if pc == r.sites[1] {
        c.esp = arithmetic(c, c.esp, 4, false);
        logic(c, c.eax & 0xff, 0x80);
        if c.eax & 0xff != 0 {
            g.set_u16(c.esi.wrapping_add(6), 1)?;
            return release_next(r, c, g);
        }
        let vt = g.u32(c.esi)?;
        if r.vtable_in_edx {
            c.edx = vt;
        } else {
            c.eax = vt;
        }
        push(c, g, 1)?;
        c.ecx = c.esi;
        let f = g.u32(vt)?;
        return g.call(c, f, r.sites[2]);
    }
    if pc == r.sites[2] {
        return release_next(r, c, g);
    }
    // Entry.
    push(c, g, c.ecx)?;
    push(c, g, c.ebx)?;
    push(c, g, c.edi)?;
    c.edi = c.ecx;
    c.eax = g.u32(c.edi.wrapping_add(r.count))?;
    c.ebx = 0;
    logic(c, c.eax, 1 << 31);
    if (c.eax as i32) <= 0 {
        return release_leave(r, c, g);
    }
    push(c, g, c.esi)?;
    release_object(r, c, g)
}

/// `0x0030fc42` / `0x0030cdb2`: object `ebx`.
fn release_object(r: &Release, c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.edi.wrapping_add(r.list))?;
    c.eax = g.u32(c.eax.wrapping_add(c.ebx.wrapping_mul(4)))?;
    let island = if r.via_entity {
        c.ecx = g.u32(c.eax.wrapping_add(0xc))?;
        c.edx = g.u32(c.ecx.wrapping_add(0x44))?;
        c.edx
    } else {
        c.ecx = g.u32(c.eax.wrapping_add(0x44))?;
        c.ecx
    };
    logic(c, island, 1 << 31);
    if island == 0 {
        return release_count(r, c, g);
    }
    push(c, g, c.eax)?;
    let scratch = c.esp.wrapping_add(0x13);
    if r.via_entity {
        c.edx = scratch;
    } else {
        c.ecx = scratch;
    }
    push(c, g, scratch)?;
    c.ecx = c.edi;
    g.call(c, r.remove, r.sites[0])
}

/// `0x0030fc5f` / `0x0030cdd2`: the reference count.
fn release_count(r: &Release, c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    let list = g.u32(c.edi.wrapping_add(r.list))?;
    if r.via_entity {
        c.eax = list;
    } else {
        c.edx = list;
    }
    c.esi = g.u32(list.wrapping_add(c.ebx.wrapping_mul(4)))?;
    let at = c.esi.wrapping_add(6);
    let left = dec16(c, g, at)?;
    cmp16(c, left, 0);
    if left != 0 {
        return release_next(r, c, g);
    }
    push(c, g, c.esi)?;
    g.call(c, KEEP, r.sites[1])
}

/// `0x0030fc90` / `0x0030ce03`.
fn release_next(r: &Release, c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.edi.wrapping_add(r.count))?;
    c.ebx = inc(c, c.ebx);
    arithmetic(c, c.ebx, c.eax, true);
    if (c.ebx as i32) < (c.eax as i32) {
        return release_object(r, c, g);
    }
    c.esi = pop(c, g)?;
    release_leave(r, c, g)
}

fn release_leave(r: &Release, c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    g.set_u32(c.edi.wrapping_add(r.count), 0)?;
    c.edi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ecx = pop(c, g)?;
    g.ret(c, 0)
}

// --- 0x003188c0 / 0x003187a0: the listener walks -----------------------

/// The island walk `0x003188c0(W, island, step)` calls each listener at
/// `W+0xa8` (count `+0xac`) as `vt[+4](island, step)`, last first; the
/// step walk `0x003187a0(W, step)` calls those at `W+0x90` (count
/// `+0x94`) as `vt[+4](W, step)`. Either then drops the null slots a
/// listener left, shifting the rest down.
struct Walk {
    list: u32,
    count: u32,
    island: bool,
    site: u32,
}

const ISLAND_WALK: Walk = Walk { list: 0xa8, count: 0xac, island: true, site: 0x3188f4 };
const STEP_WALK: Walk = Walk { list: 0x90, count: 0x94, island: false, site: 0x3187c8 };

pub(super) fn island_listeners(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    walk(&ISLAND_WALK, c, g, pc)
}

pub(super) fn step_listeners(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    walk(&STEP_WALK, c, g, pc)
}

fn walk(w: &Walk, c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Result<TransferAbi> {
    if pc == w.site {
        return walk_next(w, c, g);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = g.u32(c.esp.wrapping_add(0xc))?;
    push(c, g, c.edi)?;
    c.edi = g.u32(c.esi.wrapping_add(w.count))?;
    c.edi = dec(c, c.edi);
    if (c.edi as i32) < 0 {
        return compact(w, c, g);
    }
    if w.island {
        c.ebx = g.u32(c.esp.wrapping_add(0x18))?;
        push(c, g, c.ebp)?;
        c.ebp = g.u32(c.esp.wrapping_add(0x18))?;
    } else {
        c.ebx = g.u32(c.esp.wrapping_add(0x14))?;
    }
    walk_listener(w, c, g)
}

/// `0x003188e0` / `0x003187b4`: listener `edi`.
fn walk_listener(w: &Walk, c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.eax = g.u32(c.esi.wrapping_add(w.list))?;
    c.ecx = g.u32(c.eax.wrapping_add(c.edi.wrapping_mul(4)))?;
    logic(c, c.ecx, 1 << 31);
    if c.ecx == 0 {
        return walk_next(w, c, g);
    }
    c.edx = g.u32(c.ecx)?;
    push(c, g, c.ebx)?;
    push(c, g, if w.island { c.ebp } else { c.esi })?;
    let f = g.u32(c.edx.wrapping_add(4))?;
    g.call(c, f, w.site)
}

fn walk_next(w: &Walk, c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.edi = dec(c, c.edi);
    if (c.edi as i32) >= 0 {
        return walk_listener(w, c, g);
    }
    if w.island {
        c.ebp = pop(c, g)?;
    }
    compact(w, c, g)
}

/// `0x003188f8` / `0x003187cb`: the null slots out, last first.
fn compact(w: &Walk, c: &mut CpuAbi, g: &mut Guest) -> Result<TransferAbi> {
    c.edx = g.u32(c.esi.wrapping_add(w.count))?;
    c.edx = dec(c, c.edx);
    while (c.edx as i32) >= 0 {
        c.eax = g.u32(c.esi.wrapping_add(w.list))?;
        let slot = g.u32(c.eax.wrapping_add(c.edx.wrapping_mul(4)))?;
        arithmetic(c, slot, 0, true);
        if slot == 0 {
            c.ebx = g.u32(c.esi.wrapping_add(w.count))?;
            c.ebx = dec(c, c.ebx);
            c.ecx = c.ebx;
            arithmetic(c, c.edx, c.ecx, true);
            g.set_u32(c.esi.wrapping_add(w.count), c.ebx)?;
            c.eax = c.edx;
            if (c.edx as i32) < (c.ecx as i32) {
                loop {
                    c.ecx = g.u32(c.esi.wrapping_add(w.list))?;
                    c.edi = g.u32(c.ecx.wrapping_add(c.eax.wrapping_mul(4)).wrapping_add(4))?;
                    c.ecx = c.ecx.wrapping_add(c.eax.wrapping_mul(4));
                    g.set_u32(c.ecx, c.edi)?;
                    c.ecx = g.u32(c.esi.wrapping_add(w.count))?;
                    c.eax = inc(c, c.eax);
                    arithmetic(c, c.eax, c.ecx, true);
                    if (c.eax as i32) >= (c.ecx as i32) {
                        break;
                    }
                }
            }
        }
        c.edx = dec(c, c.edx);
    }
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0)
}
