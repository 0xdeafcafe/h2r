//! The resource cache's tick, `0x123430` (retail's tick phase 24,
//! `object_list_update`), a frame service ([`super`]). With the cache on (`0x510c20` and `0x510c21`), its frame counter
//! steps (renormalising the entries' ages at `0x7fffffff`), its eight age
//! bounds reset, and up to eight pending requests are started
//! (`0x1239d0`); then the global tick `0x55e720` steps.
//!
//! The system is `sim_world::cache::Cache` (docs/rewrites/sim-world/sim-world.md, "The
//! cache store"): the frame, the renormalise, the request passes and the
//! tick. This module is its import (the guest's three datum arrays as
//! `Pool`s), its scatter (the frame, the bounds, the ages, the request
//! deletes, the tick) and the seams: the cache's placement `0x123550` and
//! read `0x1235b0` (its allocator and I/O, guest calls), and the targets'
//! `+0xc` (another subsystem's memory). `C` is `[0x4e3b54]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `0x510c20` or `0x510c21` clear: return |
//! | 2 | `C+0x2c` = 0; `C+0x38` `0x7fffffff`: `0x13d230(C)` (the ages renormalise), else `C+0x38` + 1 |
//! | 3 | `C+0x44` to `C+0x60` = `0x7fffffff` |
//! | 4 | `0x1239d0`, then `[0x55e720]` + 1 |
//!
//! `0x1239d0`: `R` is the request array `[0x4e3b4c]`. Nothing when `R+0x29`
//! is clear or `[0x4e28f0]` is over `0x19`. Two passes over `R`'s live
//! entries, each stopping when 8 are started ([`Cache::next_request`]); an
//! entry whose target `[+8]` has `+0xc` other than -1 is freed
//! (`0x16ba40`) and counts; one whose target has none is placed (`eax` the
//! priority, `edi` the target): placed, it is read (`eax` the placed
//! entry, `0x7000180` and the priority on the stack), freed and counted.

use guest_layout::DatumHandle;
use guest_layout::datum::DatumArray;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_world::cache::{self, AGE_MAX, Cache, Entry, Next, Placed, Request};
use sim_world::{Handle, Pool, Record};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0012_3430;
/// The cache's switches.
pub const ON: u32 = 0x0051_0c20;
pub const LIVE: u32 = 0x0051_0c21;
/// The cache globals pointer.
pub const CACHE: u32 = 0x004e_3b54;
/// The request array pointer.
pub const REQUESTS: u32 = 0x004e_3b4c;
/// The placed-entry array pointer.
pub const PLACED: u32 = 0x004e_3b48;
/// The I/O queue depth `0x1239d0` stops above.
pub const QUEUE_DEPTH: u32 = 0x004e_28f0;
/// The global tick counter.
pub const TICKS: u32 = 0x0055_e720;
/// The cache's placement (its allocator and the placed array's `datum_new`).
pub const PLACE: u32 = 0x0012_3550;
/// The cache's read (the I/O request).
pub const READ: u32 = 0x0012_35b0;
/// The cache's allocator and its I/O: the resource cache's own, not the sim's.
pub const GUEST_CALLS: &[u32] = &[PLACE, READ];
/// The read's first argument.
const READ_FLAGS: u32 = 0x0700_0180;
/// The stack at `0x1239d0`'s calls below the driver's reserve: the phase's
/// return slot, its `esi` and `edi`, `0x1239d0`'s return slot, its
/// `0x14`-byte frame and four pushes.
const FRAME: u32 = 4 + 8 + 4 + 0x14 + 16;
/// `C+0x2c`, the per-frame count.
const STARTS: u32 = 0x2c;
/// `C+0x38`, the frame counter.
const FRAME_AT: u32 = 0x38;
/// `C+0x44`: the first of the eight age bounds.
const BOUNDS: u32 = 0x44;
/// `C+0x64`: the entry array's pointer.
const ENTRIES: u32 = 0x64;
/// An entry's age.
const AGE: u32 = 0x14;
/// The request array's accepting byte.
const ACCEPTING: u32 = 0x29;
/// The first salt a header with none valid reads as.
const SALT_FLOOR: u16 = 0x8000;

/// A datum array as a `Pool`: its allocation state (salts, `next_salt`,
/// `free_scan_start`) and every live element, read with `read`. A capacity
/// under the high water, a salt counter out of range (an array never
/// initialised) and a scan start past the first free slot read as the
/// nearest consistent value; an array that still disagrees with itself is
/// a bug in the writer that left it so.
fn import_pool<T: Record>(
    m: &dyn GuestMemory,
    array: u32,
    read: impl Fn(&dyn GuestMemory, u32) -> Result<T, MemFault>,
) -> Result<Pool<T>, MemFault> {
    let a = DatumArray::at(array);
    let h = a.header(m)?;
    let mut parts = Vec::new();
    for i in 0..h.high_water.max(0) {
        let salt = a.salt_at(m, i)?;
        parts.push(if salt == 0 {
            (0, None)
        } else {
            (salt, Some(read(m, a.element_addr(m, i)?)?))
        });
    }
    while parts.last().is_some_and(|(salt, _)| *salt == 0) {
        parts.pop();
    }
    let first_free = parts
        .iter()
        .position(|(salt, _)| *salt == 0)
        .unwrap_or(parts.len()) as u32;
    let next_salt = if h.next_salt < SALT_FLOOR || h.next_salt == 0xffff {
        SALT_FLOOR
    } else {
        h.next_salt
    };
    let capacity = (h.maximum_count.max(0) as u32).max(parts.len() as u32);
    let scan = (h.free_scan_start.max(0) as u32).min(first_free);
    Ok(Pool::from_parts(capacity, next_salt, scan, parts)
        .expect("resource_cache: the guest's datum array disagrees with itself"))
}

fn read_entry(m: &dyn GuestMemory, at: u32) -> Result<Entry, MemFault> {
    Ok(Entry {
        age: m.u32(at.wrapping_add(AGE))?,
    })
}

fn read_placed(m: &dyn GuestMemory, at: u32) -> Result<Placed, MemFault> {
    Ok(Placed {
        started: m.u8(at.wrapping_add(4))? == 0,
    })
}

fn read_request(m: &dyn GuestMemory, at: u32) -> Result<Request, MemFault> {
    Ok(Request {
        priority: m.u32(at.wrapping_add(4))?,
        target: m.u32(at.wrapping_add(8))?,
    })
}

/// Whether `target` has a cache entry (`[target + 0xc]` is not -1): the
/// targets' own memory, read when a request is taken.
fn bound(m: &dyn GuestMemory, target: u32) -> Result<bool, MemFault> {
    Ok(m.u32(target.wrapping_add(0xc))? != u32::MAX)
}

/// The cache's frame state from `C`, with the entries only when the frame
/// is about to wrap (the only time the phase reads them).
fn import_frame(m: &dyn GuestMemory, c: u32) -> Result<Cache, MemFault> {
    let mut cache = Cache {
        on: m.u8(ON)? != 0,
        live: m.u8(LIVE)? != 0,
        starts: m.u32(c.wrapping_add(STARTS))?,
        frame: m.u32(c.wrapping_add(FRAME_AT))?,
        ..Cache::default()
    };
    for (i, b) in cache.bounds.iter_mut().enumerate() {
        *b = m.u32(c.wrapping_add(BOUNDS + 4 * i as u32))?;
    }
    if cache.frame == AGE_MAX {
        cache.entries = import_pool(m, m.u32(c.wrapping_add(ENTRIES))?, read_entry)?;
    }
    Ok(cache)
}

/// Steps 2 and 3's writes: the count, the frame (and the ages when it
/// wrapped), the bounds.
fn scatter_frame(
    m: &mut dyn GuestMemory,
    c: u32,
    cache: &Cache,
    wrapped: bool,
) -> Result<(), MemFault> {
    m.set_u32(c.wrapping_add(STARTS), cache.starts)?;
    m.set_u32(c.wrapping_add(FRAME_AT), cache.frame)?;
    if wrapped {
        let a = DatumArray::at(m.u32(c.wrapping_add(ENTRIES))?);
        for (h, e) in cache.entries.iter() {
            let at = a.element_addr(m, i32::from(h.index()))?;
            m.set_u32(at.wrapping_add(AGE), e.age)?;
        }
    }
    for (i, b) in cache.bounds.iter().enumerate() {
        m.set_u32(c.wrapping_add(BOUNDS + 4 * i as u32), *b)?;
    }
    Ok(())
}

/// `datum_delete` on the request's slot in the guest's array.
fn scatter_free(m: &mut dyn GuestMemory, h: Handle) -> Result<(), MemFault> {
    let r = DatumArray::at(m.u32(REQUESTS)?);
    r.delete(m, DatumHandle::new(h.salt(), u32::from(h.index())))
        .map(|_| ())
}

/// `0x1239d0`.
async fn start(cx: &Cx, reserve: u32, cache: &mut Cache) -> Result<(), EntryError> {
    let r = cx.read(|m| m.u32(REQUESTS))?;
    let (accepting, depth) = cx.read(|m| -> Result<_, MemFault> {
        Ok((m.u8(r.wrapping_add(ACCEPTING))? != 0, m.i32(QUEUE_DEPTH)?))
    })?;
    cache.accepting = accepting;
    if !cache.can_start(depth) {
        return Ok(());
    }
    cache.placed = cx.read(|m| import_pool(m, m.u32(PLACED)?, read_placed))?;
    let mut count = cache.started();
    let below = reserve.wrapping_add(FRAME);
    for first in [true, false] {
        let mut from = 0;
        loop {
            // The guest's request array as the last call left it.
            let step = cx.read(|m| -> Result<_, MemFault> {
                cache.requests = import_pool(m, m.u32(REQUESTS)?, read_request)?;
                cache.next_request(first, from, count, |t| bound(m, t))
            })?;
            let handle = match step {
                Next::Stop => break,
                Next::Skip { at } => {
                    from = at + 1;
                    continue;
                }
                Next::Free { at, handle } => {
                    from = at + 1;
                    handle
                }
                Next::Place {
                    at,
                    handle,
                    priority,
                    target,
                } => {
                    from = at + 1;
                    let placed = cx
                        .call(
                            GuestCall::new(PLACE)
                                .reserve(below)
                                .eax(priority)
                                .edi(target),
                        )
                        .await?
                        .eax;
                    if placed == 0 {
                        continue;
                    }
                    cx.call(
                        GuestCall::new(READ)
                            .reserve(below)
                            .eax(placed)
                            .args([READ_FLAGS, priority]),
                    )
                    .await?;
                    handle
                }
            };
            cache
                .free_request(handle)
                .expect("resource_cache: a request freed twice");
            cx.write(|m| scatter_free(m, handle))?;
            count += 1;
        }
    }
    Ok(())
}

/// The service in the frame step.
pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let on = cx.read(|m| -> Result<_, MemFault> { Ok(m.u8(ON)? != 0 && m.u8(LIVE)? != 0) })?;
    if !on {
        return Ok(());
    }
    let c = cx.read(|m| m.u32(CACHE))?;
    let mut cache = cx.read(|m| import_frame(m, c))?;
    let wrapped = cache.frame == AGE_MAX;
    if cache.begin_frame() {
        cx.write(|m| scatter_frame(m, c, &cache, wrapped))?;
        start(cx, reserve, &mut cache).await?;
        cache.ticks = cx.read(|m| m.u32(TICKS))?;
        cache.end_frame();
        cx.write(|m| m.set_u32(TICKS, cache.ticks))?;
    }
    *cache::lock(&cache::CACHE) = cache;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;
    const C: u32 = 0x0063_a000;
    const ENTRIES_AT: u32 = 0x0063_b000;
    const R: u32 = 0x0063_c000;
    const P: u32 = 0x0063_d000;
    const TARGETS: u32 = 0x0063_e000;

    /// The cache off.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(ON, 2);
    }

    /// A datum array at `at` with `size`-byte elements, `live` slots live.
    fn array(g: &mut FakeGuest, at: u32, size: u32, live: &[u32]) {
        let data = at + 0x100;
        g.map(at, 0x1000);
        g.put_u32(at + 0x20, 32)
            .put_u32(at + 0x24, size)
            .put_u32(at + 0x40, 0x9000);
        g.put_u32(at + 0x44, data).put_u32(at + 0x48, at + 0x80);
        let hw = live.iter().max().map_or(0, |&i| i + 1);
        g.put_u32(at + 0x38, hw)
            .put_u32(at + 0x3c, live.len() as u32);
        for &i in live {
            let w = g.u32(at + 0x80 + 4 * (i / 32)).unwrap();
            g.put_u32(at + 0x80 + 4 * (i / 32), w | 1 << (i % 32));
            g.put_u16(data + size * i, 0x8000 + i as u16);
        }
    }

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x8000, 0x10000)
            .map(ON, 2)
            .map(TICKS, 4)
            .map(QUEUE_DEPTH, 4)
            .map(CACHE, 0xc);
        g.put_u8(ON, 1).put_u8(LIVE, 1).put_u32(TICKS, 7);
        g.map(C, 0x100)
            .put_u32(CACHE, C)
            .put_u32(C + FRAME_AT, 41)
            .put_u32(C + STARTS, 9)
            .put_u32(C + ENTRIES, ENTRIES_AT);
        array(&mut g, ENTRIES_AT, 0x20, &[]);
        array(&mut g, P, 0x10, &[]);
        g.put_u32(PLACED, P);
        g.map(TARGETS, 0x1000);
        g
    }

    /// Requests `(priority, target has an entry)`.
    fn requests(g: &mut FakeGuest, of: &[(u32, bool)]) {
        let live: Vec<u32> = (0..of.len() as u32).collect();
        array(g, R, 0x10, &live);
        g.put_u8(R + ACCEPTING, 1).put_u32(REQUESTS, R);
        for (i, &(priority, has)) in of.iter().enumerate() {
            let elem = R + 0x100 + 0x10 * i as u32;
            let target = TARGETS + 0x10 * i as u32;
            g.put_u32(elem + 4, priority).put_u32(elem + 8, target);
            g.put_u32(target + 0xc, if has { 3 } else { u32::MAX });
        }
    }

    fn tick(g: FakeGuest, placed: u32) -> entry::testing::Run {
        let f = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                run(&cx, 0x40).await?;
                Ok(Ret::new(0, 0))
            })
        };
        entry::testing::run(
            &f,
            g,
            Regs {
                esp: STACK,
                ..Default::default()
            },
            move |c, _| Regs {
                eax: if c.target == PLACE { placed } else { 0 },
                ..Default::default()
            },
        )
    }

    #[test]
    fn an_array_imports_as_a_pool_with_its_allocation_state() {
        let mut g = guest();
        array(&mut g, R, 0x10, &[0, 2]);
        g.put_u32(R + 0x40, 0x9005).put_u32(R + 0x34, 1);
        g.put_u32(R + 0x100 + 4, 5).put_u32(R + 0x100 + 8, 0x1234);
        g.put_u32(R + 0x120 + 4, 6).put_u32(R + 0x120 + 8, 0x5678);
        let p = import_pool(&g, R, read_request).unwrap();
        assert_eq!(
            (
                p.capacity(),
                p.high_water(),
                p.len(),
                p.next_salt(),
                p.free_scan_start()
            ),
            (32, 3, 2, 0x9005, 1)
        );
        let live: Vec<_> = p
            .iter()
            .map(|(h, r)| (h.raw(), r.priority, r.target))
            .collect();
        assert_eq!(live, [(0x8000_0000, 5, 0x1234), (0x8002_0002, 6, 0x5678)]);
    }

    #[test]
    fn off_does_nothing() {
        let mut g = guest();
        g.put_u8(LIVE, 0);
        let r = tick(g, 0);
        assert_eq!(r.guest.u32(TICKS).unwrap(), 7);
        assert_eq!(r.guest.u32(C + STARTS).unwrap(), 9);
    }

    #[test]
    fn the_frame_scatters_and_the_bounds_reset() {
        let mut g = guest();
        requests(&mut g, &[]);
        let r = tick(g, 0);
        let g = &r.guest;
        assert_eq!(
            (
                g.u32(C + STARTS).unwrap(),
                g.u32(C + FRAME_AT).unwrap(),
                g.u32(TICKS).unwrap()
            ),
            (0, 42, 8)
        );
        for o in (0x44..=0x60).step_by(4) {
            assert_eq!(g.u32(C + o).unwrap(), 0x7fff_ffff);
        }
    }

    #[test]
    fn the_frame_wraps_by_scattering_renormalised_ages() {
        let mut g = guest();
        array(&mut g, ENTRIES_AT, 0x20, &[0, 2]);
        g.put_u32(ENTRIES_AT + 0x100 + AGE, 0x7fff_fff0)
            .put_u32(ENTRIES_AT + 0x100 + 0x40 + AGE, 5);
        g.put_u32(C + FRAME_AT, 0x7fff_ffff);
        requests(&mut g, &[]);
        let r = tick(g, 0);
        assert_eq!(r.guest.u32(C + FRAME_AT).unwrap(), 0x101);
        assert_eq!(r.guest.u32(ENTRIES_AT + 0x100 + AGE).unwrap(), 0x100 - 0xf);
        assert_eq!(r.guest.u32(ENTRIES_AT + 0x100 + 0x40 + AGE).unwrap(), 0);
    }

    #[test]
    fn requests_free_or_place_in_two_passes() {
        let mut g = guest();
        requests(&mut g, &[(0, true), (1, false), (2, false)]);
        let r = tick(g, 0x0063_f000);
        let calls: Vec<(u32, Option<u32>, Vec<u32>)> = r
            .calls
            .iter()
            .map(|c| (c.target, c.eax, c.args.clone()))
            .collect();
        assert_eq!(
            calls,
            [
                (PLACE, Some(1), vec![]),
                (READ, Some(0x0063_f000), vec![READ_FLAGS, 1]),
                (PLACE, Some(2), vec![]),
                (READ, Some(0x0063_f000), vec![READ_FLAGS, 2]),
            ],
            "pass one places request 1; pass two frees 0 and places 2"
        );
        assert_eq!(r.guest.u32(R + 0x80).unwrap(), 0, "all three freed");
    }

    #[test]
    fn eight_started_stop_the_passes_and_a_refused_place_keeps_the_request() {
        let mut g = guest();
        array(&mut g, P, 0x10, &(0..8).collect::<Vec<_>>());
        requests(&mut g, &[(1, false)]);
        assert!(tick(g, 0).calls.is_empty());
        let mut g = guest();
        requests(&mut g, &[(1, false)]);
        let r = tick(g, 0);
        assert_eq!(
            r.calls.iter().map(|c| c.target).collect::<Vec<_>>(),
            [PLACE, PLACE]
        );
        assert_eq!(r.guest.u32(R + 0x80).unwrap(), 1, "kept");
    }
}
