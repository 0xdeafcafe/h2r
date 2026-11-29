//! The animation resource cache's request and get paths as native bodies
//! over the guest's cache state (docs/engine/animation-manager.md, "Graph
//! lookup"). `0x1236f0(eax record, cl priority)` refreshes a held entry's
//! age or enqueues a request and tail-jumps into the starter; `0x1239d0`
//! starts pending requests in two passes; `0x1237e0(eax record, stack
//! name)` drops the pending request, waits for the entry's data and
//! returns its address; `0x1237a0(edi placed)` is the wait; `0x123680(ebx
//! record)` finds the pending request. The cache's own allocator and I/O
//! stay guest calls at retail's boundaries: the datum services
//! `0x16b840`/`0x16b910`/`0x16ba40`/`0x16bc00`, the started count
//! `0x123970`, the placement `0x123550`, the read `0x1235b0`, the blocking
//! load `0x1234a0`, the clock `0x3314b0` and the wait's sleep and yield.
//! The frame service owns the same cache's tick
//! ([`crate::frame_services::resource_cache`]).
use super::*;
mod state;
pub use state::ResourceState;
use state::View;
use crate::sim_native::sub_flags;
use crate::sim_physics::{ARITH, arithmetic, byte, logic, status};

pub const GUEST_CALLS: &[u32] = &[
    DATUM_NEW, DATUM_TRY, DATUM_DELETE, NEXT_INDEX, STARTED, TIME, PLACE, READ, ENSURE, SLEEP, YIELD,
];

/// `0x123680(ebx record) -> eax`: the pending request for the record, or -1.
const FIND: u32 = 0x123680;
const DATUM_NEW: u32 = 0x16b840;
const DATUM_TRY: u32 = 0x16b910;
const DATUM_DELETE: u32 = 0x16ba40;
const NEXT_INDEX: u32 = 0x16bc00;
/// `0x123970`: the placed entries whose read has started.
const STARTED: u32 = 0x123970;
/// `0x3314b0`: the clock the full-request warning throttles on.
const TIME: u32 = 0x3314b0;
/// `0x123550(eax priority, edi target)`: the cache's placement.
const PLACE: u32 = 0x123550;
/// `0x1235b0(eax placed, stack flags, priority)`: the cache's read.
const READ: u32 = 0x1235b0;
/// `0x1234a0(stack record, 1)`: the blocking load coordinator.
const ENSURE: u32 = 0x1234a0;
/// `0x120ce0(stack ms)`: the wait's sleep.
const SLEEP: u32 = 0x120ce0;
/// `0x2d2084`: the wait's yield.
const YIELD: u32 = 0x2d2084;

/// `0x510c21`: the cache is live.
const LIVE: u32 = 0x0051_0c21;
/// `[0x4e3b54]`: the cache's globals.
const CACHE: u32 = 0x004e_3b54;
/// `[0x4e3b4c]`: the request array.
const REQUESTS: u32 = 0x004e_3b4c;
/// `[0x4e3b48]`: the placed-entry array.
const PLACED: u32 = 0x004e_3b48;
/// `[0x4e3b50]`: the cache's data base.
const DATA: u32 = 0x004e_3b50;
/// The per-priority age cost, three dwords apart: `0x468814 + priority * 12`.
const COSTS: u32 = 0x0046_8814;
/// `[0x55e71c]`: the next allowed full-request warning.
const WARN: u32 = 0x0055_e71c;
/// The warning interval.
const WARN_SPAN: u32 = 0x7530;
/// The I/O queue depth the starter stops above.
const QUEUE: u32 = 0x004e_28f0;
/// The starter's read flags.
const READ_FLAGS: u32 = 0x0700_0180;
/// The starter's per-pass start limit.
const LIMIT: u32 = 8;

pub(super) const BODIES: &[Body] = &[
    body!(0x123680, 0x1236e8, &[], find),
    body!(0x1236f0, 0x12379e, REQUEST_SITES, request),
    body!(0x1237a0, 0x1237e0, &[0x1237b9, 0x1237cc], finish),
    body!(0x1237e0, 0x1238a7, GET_SITES, get),
    body!(0x1239d0, 0x123af8, START_SITES, start),
];

pub(super) fn run_with(
    body: &Body, c: &mut CpuAbi, g: &mut Guest, pc: u32, state: &mut ResourceState,
) -> Result<Option<TransferAbi>, GuestFault> {
    segment::<128, _>(c, g, pc, body.entry..body.end, body.sites, |c, g, pc| {
        g.allow_large_segment();
        let mut view = View(Some(state));
        match body.entry {
            FIND => find_with(c, g, pc, &mut view),
            0x1236f0 => request_with(c, g, pc, &mut view),
            0x1237e0 => get_with(c, g, pc, &mut view),
            _ => Err(bad(pc)),
        }
    })
}

const REQUEST_SITES: &[u32] = &[0x123718, 0x123728, 0x12374d, 0x12375a];
const GET_SITES: &[u32] = &[0x1237ec, 0x1237fc, 0x12380e, 0x12381b, 0x123845, 0x123860];
const START_SITES: &[u32] = &[
    0x1239f8, 0x123a0b, 0x123a52, 0x123a62, 0x123a6f, 0x123a8c, 0x123ace, 0x123add, 0x123aea,
];

/// `inc`: the arithmetic flags without the carry, which the instruction
/// keeps. A bare `inc` before a boundary leaves the caller's carry in place.
fn step(c: &mut CpuAbi, value: u32) -> u32 {
    let result = value.wrapping_add(1);
    let overflow = !(value ^ 1) & (value ^ result) & (1 << 31);
    let flags = status(result, 1 << 31) | ((value ^ 1 ^ result) & 0x10) | ((overflow >> 20) & 0x800);
    let keep = ARITH & !1;
    c.eflags = (c.eflags & !keep) | flags;
    c.eflags_defined |= keep;
    result
}

/// A datum element's salt-tagged handle, as the guest packs it.
fn packed(salt: u16, index: u32) -> u32 {
    (u32::from(salt) << 16) | index
}

/// The element `index` of the array `header`: `[header + 0x44] + index *
/// [header + 0x24]`.
fn element(g: &Bus<'_>, header: u32, index: u32) -> Result<(u32, u16), GuestFault> {
    let size = g.u32(at(header, 0x24))?;
    let base = g.u32(at(header, 0x44))?;
    let at = base.wrapping_add(size.wrapping_mul(index));
    Ok((at, g.u16(at)?))
}

/// `0x123680`: the first live request whose target is the record. The scan
/// reads the array's own allocation bitmap, so a concurrent free is the
/// guest's to order.
fn find(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    find_with(c, g, pc, &mut View(None))
}

fn find_with(c: &mut CpuAbi, g: &mut Bus<'_>, _: u32, state: &mut View<'_>) -> sim_native::Result {
    let wanted = state.binding(g, c.ebx)?.raw();
    c.ecx = wanted;
    c.edx = u32::MAX;
    sub_flags(c, wanted, u32::MAX, 32);
    c.eax = c.edx;
    if wanted != u32::MAX {
        return g.ret(c, 0);
    }
    push(c, g, c.edi)?;
    c.edi = g.u32(REQUESTS)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.edx = step(c, c.edx);
    loop {
        if (c.edx as i32) < 0 {
            break;
        }
        let high = g.u32(at(c.edi, 0x38))?;
        sub_flags(c, c.edx, high, 32);
        if (c.edx as i32) >= (high as i32) {
            break;
        }
        let bitmap = g.u32(at(c.edi, 0x48))?;
        let word = g.u32(at(bitmap, (c.edx >> 5) << 2))?;
        c.ecx = c.edx >> 5;
        let bit = 1u32 << (c.edx & 31);
        logic(c, word & bit, 1 << 31);
        if word & bit != 0 {
            sub_flags(c, c.edx, u32::MAX, 32);
            let (elem, salt) = element(g, c.edi, c.edx)?;
            let target = g.u32(at(elem, 8))?;
            c.ecx = elem;
            c.esi = packed(salt, c.edx);
            logic(c, c.esi, 1 << 31);
            sub_flags(c, c.ebx, target, 32);
            if c.ebx == target {
                c.eax = c.esi;
                break;
            }
            c.edx = step(c, c.edx);
        } else {
            let high = g.u32(at(c.edi, 0x38))?;
            c.ecx = high;
            c.edx = step(c, c.edx);
            sub_flags(c, c.edx, high, 32);
            if (c.edx as i32) >= (high as i32) {
                break;
            }
        }
    }
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.edi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x1236f0`: with the cache live, refresh a held entry's age or enqueue
/// the request, then tail-jump into the starter.
fn request(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    request_with(c, g, pc, &mut View(None))
}

fn request_with(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32, state: &mut View<'_>) -> sim_native::Result {
    match pc {
        0x1236f0 => {
            push(c, g, c.ebx)?;
            c.ebx = c.eax;
            let live = g.u8(LIVE)?;
            c.eax = byte(c.eax, live);
            logic(c, u32::from(live), 0x80);
            if live == 0 {
                c.ebx = pop(c, g)?;
                return g.ret(c, 0);
            }
            c.eax = 0;
            logic(c, c.ecx & 0xff, 0x80);
            let zero = u32::from((c.ecx as u8) == 0);
            push(c, g, c.esi)?;
            c.esi = step(c, zero);
            let entry = state.binding(g, c.ebx)?;
            c.eax = entry.raw();
            sub_flags(c, entry.raw(), u32::MAX, 32);
            if entry != sim_world::Handle::NONE {
                return refresh(c, g, entry, state);
            }
            g.call(c, FIND, 0x123718)
        }
        0x123718 => {
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax != u32::MAX {
                c.esi = pop(c, g)?;
                c.ebx = pop(c, g)?;
                return g.ret(c, 0);
            }
            c.edx = g.u32(REQUESTS)?;
            g.call(c, DATUM_NEW, 0x123728)
        }
        0x123728 => {
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax != u32::MAX {
                // datum_new keeps the array header in edx.
                let base = g.u32(at(c.edx, 0x44))?;
                let index = c.eax & 0xffff;
                logic(c, index, 1 << 31);
                c.edx = base;
                c.ecx = index * 3;
                let elem = at(base, c.ecx << 2);
                c.eax = elem;
                g.set_u32(at(elem, 4), c.esi)?;
                c.esi = pop(c, g)?;
                g.set_u32(at(elem, 8), c.ebx)?;
                c.ebx = pop(c, g)?;
                return Ok(TransferAbi::jump(0x1239d0));
            }
            g.call(c, TIME, 0x12374d)
        }
        0x12374d => {
            let until = g.u32(WARN)?;
            sub_flags(c, c.eax, until, 32);
            if c.eax <= until {
                c.esi = pop(c, g)?;
                c.ebx = pop(c, g)?;
                return g.ret(c, 0);
            }
            g.call(c, TIME, 0x12375a)
        }
        0x12375a => {
            c.eax = arithmetic(c, c.eax, WARN_SPAN, false);
            c.esi = pop(c, g)?;
            g.set_u32(WARN, c.eax)?;
            c.ebx = pop(c, g)?;
            g.ret(c, 0)
        }
        _ => Err(bad(pc)),
    }
}

/// The held-entry arm: pretend the entry was touched `cost` frames ago.
fn refresh(c: &mut CpuAbi, g: &mut Bus<'_>, entry: sim_world::Handle, state: &mut View<'_>) -> sim_native::Result {
    let index = u32::from(entry.index());
    logic(c, index, 1 << 31);
    let cost = g.u32(at(COSTS, c.esi.wrapping_mul(12)))?;
    let cache = g.u32(CACHE)?;
    let header = g.u32(at(cache, 0x64))?;
    let base = g.u32(at(header, 0x44))?;
    let frame = g.u32(at(cache, 0x38))?;
    let age_at = base.wrapping_add(index.wrapping_mul(3) << 3).wrapping_add(0x14);
    c.ecx = cost;
    c.eax = frame;
    c.edx = age_at;
    push(c, g, c.edi)?;
    let age = state.age(g, age_at)?.age;
    c.edi = age;
    c.esi = frame;
    let span = arithmetic(c, c.esi, c.edi, true);
    sub_flags(c, span, cost, 32);
    c.edi = pop(c, g)?;
    if (span as i32) > (cost as i32) {
        c.eax = arithmetic(c, frame, cost, true);
        g.set_u32(age_at, c.eax)?;
    }
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x1237a0(edi placed) -> al`: wait out the placed entry's read and
/// detach it from its block.
fn finish(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    if pc == 0x1237a0 {
        push(c, g, c.esi)?;
        c.esi = g.u32(at(c.edi, 8))?;
        c.eax = c.eax & !0xff;
        logic(c, 0, 0x80);
        sub_flags(c, c.esi, u32::MAX, 32);
        if c.esi == u32::MAX {
            c.esi = pop(c, g)?;
            return g.ret(c, 0);
        }
        let started = g.u8(at(c.edi, 4))?;
        c.ecx = byte(c.ecx, started);
        logic(c, u32::from(started), 0x80);
        if started != 0 {
            return detach(c, g);
        }
        push(c, g, 8)?;
        return g.call(c, SLEEP, 0x1237b9);
    }
    let done = g.u8(at(c.edi, 4))?;
    c.eax = byte(c.eax, done);
    logic(c, u32::from(done), 0x80);
    if done != 0 {
        c.eax = byte(c.eax, 1);
        return detach(c, g);
    }
    if pc == 0x1237b9 {
        let done = g.u8(at(c.edi, 4))?;
        c.eax = byte(c.eax, done);
        logic(c, u32::from(done), 0x80);
        if done != 0 {
            c.eax = byte(c.eax, 1);
            return detach(c, g);
        }
    }
    g.call(c, YIELD, 0x1237cc)
}

fn detach(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    g.set_u32(at(c.edi, 8), u32::MAX)?;
    c.esi = pop(c, g)?;
    g.ret(c, 0)
}

/// `0x1237e0(eax record, stack name) -> eax`: drop any pending request,
/// wait for the entry's data and return its address in the cache.
fn get(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    get_with(c, g, pc, &mut View(None))
}

fn get_with(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32, state: &mut View<'_>) -> sim_native::Result {
    match pc {
        0x1237e0 => {
            push(c, g, c.ebx)?;
            push(c, g, c.esi)?;
            c.esi = c.eax;
            push(c, g, c.edi)?;
            c.ebx = c.esi;
            g.call(c, FIND, 0x1237ec)
        }
        0x1237ec => {
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax != u32::MAX {
                c.edx = g.u32(REQUESTS)?;
                return g.call(c, DATUM_DELETE, 0x1237fc);
            }
            entry_of(c, g, state)
        }
        // The entry the record names, or the blocking load that makes one.
        0x1237fc => entry_of(c, g, state),
        0x12380e => {
            c.edx = g.u32(PLACED)?;
            c.edi = c.eax;
            g.call(c, DATUM_TRY, 0x12381b)
        }
        0x12381b => {
            c.ebx = g.u32(at(c.edx, 0x44))?;
            c.ecx = g.u32(at(c.esp, 0x10))?;
            let index = c.eax & 0xffff;
            logic(c, index, 1 << 31);
            c.eax = index << 4;
            c.eax = arithmetic(c, c.eax, c.ebx, false);
            push(c, g, 0)?;
            g.set_u32(at(c.eax, 8), u32::MAX)?;
            g.set_u8(at(c.eax, 4), 0)?;
            g.set_u32(at(c.eax, 0xc), c.esi)?;
            push(c, g, c.ecx)?;
            g.set_u32(at(c.esi, 0xc), c.edi)?;
            g.call(c, READ, 0x123845)
        }
        0x123845 | 0x123860 => touch(c, g, state),
        _ => Err(bad(pc)),
    }
}

/// The record's entry index decides the placed record to wait on.
fn entry_of(c: &mut CpuAbi, g: &mut Bus<'_>, state: &mut View<'_>) -> sim_native::Result {
    let entry = state.binding(g, c.esi)?.raw();
    c.edi = entry;
    sub_flags(c, entry, u32::MAX, 32);
    if entry == u32::MAX {
        push(c, g, 1)?;
        push(c, g, c.esi)?;
        c.ebx = 0;
        logic(c, 0, 1 << 31);
        return g.call(c, ENSURE, 0x12380e);
    }
    c.edx = g.u32(PLACED)?;
    c.eax = g.u32(at(c.edx, 0x44))?;
    let index = c.edi & 0xffff;
    logic(c, index, 1 << 31);
    c.edi = index << 4;
    c.edi = arithmetic(c, c.edi, c.eax, false);
    g.call(c, 0x1237a0, 0x123860)
}

/// The common tail: touch the entry's age and return the data address,
/// `base + (entry block << the cache's shift)`.
fn touch(c: &mut CpuAbi, g: &mut Bus<'_>, state: &mut View<'_>) -> sim_native::Result {
    let cache = g.u32(CACHE)?;
    c.eax = state.binding(g, c.esi)?.raw();
    let header = g.u32(at(cache, 0x64))?;
    c.edi = g.u32(at(cache, 0x38))?;
    let base = g.u32(at(header, 0x44))?;
    let index = c.eax & 0xffff;
    logic(c, index, 1 << 31);
    g.set_u32(at(base, index.wrapping_mul(3) << 3).wrapping_add(0x14), c.edi)?;
    c.esi = state.binding(g, c.esi)?.raw();
    let header = g.u32(at(cache, 0x64))?;
    let base = g.u32(at(header, 0x44))?;
    c.edx = base;
    c.ecx = g.u32(at(cache, 0x34))?;
    let index = c.esi & 0xffff;
    logic(c, index, 1 << 31);
    c.esi = index;
    c.eax = state.block(g, at(base, c.esi.wrapping_mul(3) << 3).wrapping_add(8))?;
    // shl eax, cl: the add below is the flag state the return shows.
    c.eax <<= c.ecx & 31;
    c.ecx = g.u32(DATA)?;
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.eax = arithmetic(c, c.eax, c.ecx, false);
    c.ebx = pop(c, g)?;
    g.ret(c, 4)
}

/// `0x1239d0`: start pending requests. The first pass takes priority-one
/// requests and places them at one; the second takes every request at its
/// own priority. Each stops when eight are started.
fn start(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x1239d0 => {
            c.esp = arithmetic(c, c.esp, 0x14, true);
            push(c, g, c.ebx)?;
            c.ebx = g.u32(REQUESTS)?;
            let accepting = g.u8(at(c.ebx, 0x29))?;
            c.eax = byte(c.eax, accepting);
            logic(c, u32::from(accepting), 0x80);
            if accepting == 0 {
                return start_out(c, g);
            }
            let depth = g.u32(QUEUE)?;
            sub_flags(c, depth, 0x19, 32);
            if (depth as i32) > 0x19 {
                return start_out(c, g);
            }
            push(c, g, c.ebp)?;
            g.call(c, STARTED, 0x1239f8)
        }
        0x1239f8 => {
            push(c, g, c.esi)?;
            c.ebp = u32::MAX;
            logic(c, c.ebp, 1 << 31);
            push(c, g, c.edi)?;
            g.set_u32(at(c.esp, 0x10), c.eax)?;
            c.edx = c.ebp.wrapping_add(1);
            c.ecx = c.ebx;
            g.call(c, NEXT_INDEX, 0x123a0b)
        }
        _ => first_pass(c, g, pc),
    }
}

fn start_out(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 0x14, false);
    g.ret(c, 0)
}

fn start_done(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.esp = arithmetic(c, c.esp, 0x14, false);
    g.ret(c, 0)
}

/// The first pass, its cursor in ebp.
fn first_pass(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x123a0b => {
            c.edx = u32::MAX;
            logic(c, c.edx, 1 << 31);
            sub_flags(c, c.eax, c.edx, 32);
            if c.eax == c.edx {
                return second_setup(c, g);
            }
            let (element, salt) = element(g, c.ebx, c.eax)?;
            c.esi = packed(salt, c.eax);
            logic(c, c.esi, 1 << 31);
            c.ebp = c.eax;
            c.ecx = element;
            let count = g.u32(at(c.esp, 0x10))?;
            sub_flags(c, count, LIMIT, 32);
            if (count as i32) >= LIMIT as i32 {
                return second_setup(c, g);
            }
            let priority = g.u32(at(element, 4))?;
            sub_flags(c, priority, 1, 32);
            if priority != 1 {
                return first_next(c, g);
            }
            place_first(c, g, element)
        }
        0x123a52 => {
            logic(c, c.eax, 1 << 31);
            if c.eax == 0 {
                return first_next(c, g);
            }
            push(c, g, 1)?;
            push(c, g, READ_FLAGS)?;
            g.call(c, READ, 0x123a62)
        }
        // The read's return and the already-held target share this step.
        0x123a62 => {
            c.edx = g.u32(REQUESTS)?;
            c.eax = c.esi;
            g.call(c, DATUM_DELETE, 0x123a6f)
        }
        0x123a6f => {
            let count = g.u32(at(c.esp, 0x10))?;
            c.eax = step(c, count);
            g.set_u32(at(c.esp, 0x10), c.eax)?;
            first_next(c, g)
        }
        _ => second_pass(c, g, pc),
    }
}

fn first_next(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.edx = c.ebp.wrapping_add(1);
    c.ecx = c.ebx;
    g.call(c, NEXT_INDEX, 0x123a0b)
}

/// The priority-one place, gated by the live switch and the held entry.
fn place_first(c: &mut CpuAbi, g: &mut Bus<'_>, element: u32) -> sim_native::Result {
    let live = g.u8(LIVE)?;
    c.eax = byte(c.eax, live);
    logic(c, u32::from(live), 0x80);
    c.ecx = g.u32(at(element, 8))?;
    if live == 0 {
        return first_next(c, g);
    }
    let entry = g.u32(at(c.ecx, 0xc))?;
    sub_flags(c, entry, u32::MAX, 32);
    if entry != u32::MAX {
        c.edx = g.u32(REQUESTS)?;
        c.eax = c.esi;
        return g.call(c, DATUM_DELETE, 0x123a6f);
    }
    c.eax = 1;
    c.edi = c.ecx;
    g.call(c, PLACE, 0x123a52)
}

/// Enter the second pass: the cursor slot starts below the first request.
fn second_setup(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.ebp = g.u32(REQUESTS)?;
    g.set_u32(at(c.esp, 0x20), c.edx)?;
    second_next(c, g)
}

fn second_next(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    let cursor = g.u32(at(c.esp, 0x20))?;
    c.edx = step(c, cursor);
    c.ecx = c.ebp;
    g.call(c, NEXT_INDEX, 0x123a8c)
}

/// The second pass, its array in ebp and cursor in the frame slot.
fn second_pass(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x123a8c => {
            sub_flags(c, c.eax, u32::MAX, 32);
            if c.eax == u32::MAX {
                return start_done(c, g);
            }
            // The base spends the count check in ebx, as retail leaves it.
            let size = g.u32(at(c.ebp, 0x24))?;
            let base = g.u32(at(c.ebp, 0x44))?;
            let offset = size.wrapping_mul(c.eax);
            let salt = g.u16(base.wrapping_add(offset))?;
            let element = base.wrapping_add(offset);
            c.ebx = base;
            c.ecx = element;
            c.esi = packed(salt, c.eax);
            logic(c, c.esi, 1 << 31);
            g.set_u32(at(c.esp, 0x20), c.eax)?;
            let count = g.u32(at(c.esp, 0x10))?;
            sub_flags(c, count, LIMIT, 32);
            if (count as i32) >= LIMIT as i32 {
                return start_done(c, g);
            }
            let live = g.u8(LIVE)?;
            c.eax = byte(c.eax, live);
            logic(c, u32::from(live), 0x80);
            c.ebx = g.u32(at(element, 4))?;
            c.ecx = g.u32(at(element, 8))?;
            if live == 0 {
                return second_next(c, g);
            }
            let entry = g.u32(at(c.ecx, 0xc))?;
            sub_flags(c, entry, u32::MAX, 32);
            if entry != u32::MAX {
                c.edx = g.u32(REQUESTS)?;
                c.eax = c.esi;
                return g.call(c, DATUM_DELETE, 0x123aea);
            }
            c.eax = c.ebx;
            c.edi = c.ecx;
            g.call(c, PLACE, 0x123ace)
        }
        0x123ace => {
            logic(c, c.eax, 1 << 31);
            if c.eax == 0 {
                return second_next(c, g);
            }
            push(c, g, c.ebx)?;
            push(c, g, READ_FLAGS)?;
            g.call(c, READ, 0x123add)
        }
        0x123add => {
            c.edx = g.u32(REQUESTS)?;
            c.eax = c.esi;
            g.call(c, DATUM_DELETE, 0x123aea)
        }
        0x123aea => {
            let count = g.u32(at(c.esp, 0x10))?;
            g.set_u32(at(c.esp, 0x10), step(c, count))?;
            second_next(c, g)
        }
        _ => Err(bad(pc)),
    }
}
