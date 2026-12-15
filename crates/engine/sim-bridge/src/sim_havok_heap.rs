//! The Havok heap's routes that hold retail's page limit as immediates,
//! as typed entries at the limit the heap was made at
//! (docs/engine/sim-havok/havok-step.md, "Page limit"): the class pool's
//! allocate `0x22c830` over `sim_havok::mem::class_allocate_in`; the
//! dispatcher's three frees `0x147160`, `0x147240` and `0x147320`, which
//! route a block by address to its pool's free; the pressure level
//! `0x146fd0` over `engine::havok_pressure::level`; and the class report
//! `0x22cb00`. None runs the lifted body.
//!
//! The limit is read from the heap: the usable size `0x146b30` stores
//! below the base (`mem::pages_in_effect`). A heap whose header names no
//! limit is a gap, logged once, and runs under retail's.
//!
//! | Entry | Callee | Registers in | Out |
//! |---|---|---|---|
//! | `0x147320` | the pool's `vt[+0x14]`: the class free `0x22ca00`, the directory free `0x22c320` | `ecx` the pool, `eax` its vtable, `edx` the size; stack: block, size, tag | `eax` |
//! | `0x147160`, `0x147240` | the pool's `vt[+4]` or `vt[+0xc]` (the class pool's `0x22c780`, `0x22c800`; the directory's `0x22c0c0`, `0x22c280`) | `ecx` the pool; `eax` its vtable and `edx` as entered (class), `eax` `D + 0x15030` and `edx` the vtable (directory), `eax` the vtable and `edx` its bytes (borrowed); stack: block | `eax` |
//! | all three | `0x146e30`, the overflow pool, for a block no range holds | none | `eax` the pool |
//! | all three | the overflow pool's slot | `ecx` and `eax` the pool, `edx` its vtable; the same stack | `eax` |
//!
//! `0x22c830`, `0x146fd0` and `0x22cb00` call nothing. A call the model declines (a vtable that is
//! not the class pool's, a size whose class is out of range, an unreadable
//! word) is a gap, logged once, and answers 0, retail's null: the caller
//! takes its overflow path.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use sim_havok::layout as l;
use sim_havok::mem::{self, ClassPages, Journal, Words};

pub const LABEL_ALLOCATE: &str = "havok heap: class allocate 22c830";
pub const LABEL_FREE: &str = "havok heap: dispatcher free 147320";
pub const LABEL_FREE_HEADED: &str = "havok heap: dispatcher free 147160";
pub const LABEL_FREE_ALIGNED: &str = "havok heap: dispatcher free 147240";
pub const LABEL_PRESSURE: &str = "havok heap: pressure level 146fd0";
pub const LABEL_REPORT: &str = "havok heap: class report 22cb00";

/// The free entry's frame below its `ESP`: retail's saved `esi`.
const LOCALS: u32 = 4;

/// Guest words for the model.
struct View<'a>(&'a dyn GuestMemory);

impl Words for View<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// The page limit the heap was made at, or retail's (a gap) when its
/// header names none.
pub fn pages_in_effect(m: &dyn GuestMemory) -> ClassPages {
    let view = View(m);
    let j = Journal::new(&view);
    match mem::pages_in_effect(&j) {
        Some(p) => p,
        None => {
            logging::warn_once!(
                target: "gap",
                "havok heap: the heap's header names no page limit; its pools run under retail's {:#x} pages",
                l::CLASS_PAGE_MAX
            );
            ClassPages::RETAIL
        }
    }
}

/// `0x22c830 (pool: ecx; size, tag)`; `ret 8`, `eax` the block or 0.
pub async fn class_allocate_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let pool = e.ecx;
    let size = cx.read(|m| m.u32(e.esp.wrapping_add(4)))?;
    let eax = cx.write(|m| -> Result<u32, MemFault> {
        let pages = pages_in_effect(&*m);
        let out = {
            let view = View(&*m);
            let mut j = Journal::new(&view);
            mem::class_allocate_in(&mut j, pool, size, pages).map(|eax| (eax, j.finish()))
        };
        let Some((eax, writes)) = out else {
            logging::warn_once!(
                target: "gap",
                "havok heap: the class allocate model declined pool {pool:#x} size {size:#x}; answered 0"
            );
            return Ok(0);
        };
        for (at, word) in writes {
            m.set_u32(at, word)?;
        }
        Ok(eax)
    })?;
    Ok(Ret::new(eax, 8))
}

/// Which pool the dispatcher's frees (`0x147160`, `0x147240`, `0x147320`)
/// hand a block to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The class pool at this address: retail's pages, or under a raised
    /// limit the pages past the counters.
    Class(u32),
    /// The directory pool.
    Directory(u32),
    /// The borrowed pool, and its block's bytes (`+0x1c`).
    Borrowed(u32, u32),
    /// None: the overflow pool, from `0x146e30`.
    Overflow,
}

/// The dispatcher frees' ranges, signed as retail's `jl`/`jg` compare: the
/// class pages `[P + 0x4340, P + 0xf0340]`, then under a raised limit the
/// pages past the counters `[page(0x76), page(max))`, the directory
/// `[D + 0x30, D + 0x15030]`, the borrowed block `[base, base + bytes]`.
/// The limit is read only when the first range misses.
pub fn route(m: &dyn GuestMemory, ptr: u32) -> Result<Route, MemFault> {
    let at = ptr as i32;
    let classes = m.u32(l::CLASS_POOL)?;
    if classes.wrapping_add(l::CLASS_PAGES) as i32 <= at && at <= classes.wrapping_add(l::CLASS_PAGE_COUNT) as i32 {
        return Ok(Route::Class(classes));
    }
    let pages = pages_in_effect(m);
    if !pages.is_retail()
        && pages.page(classes, l::CLASS_PAGE_MAX) as i32 <= at
        && at < pages.page(classes, pages.max) as i32
    {
        return Ok(Route::Class(classes));
    }
    let directory = m.u32(l::DIRECTORY_POOL)?;
    if directory.wrapping_add(DIRECTORY_FIRST) as i32 <= at && at <= directory.wrapping_add(DIRECTORY_LAST) as i32 {
        return Ok(Route::Directory(directory));
    }
    let borrowed = m.u32(l::BORROWED_POOL)?;
    let base = m.u32(borrowed.wrapping_add(l::DIR_BASE))?;
    if base as i32 <= at {
        let bytes = m.u32(borrowed.wrapping_add(l::DIR_BYTES))?;
        if at <= base.wrapping_add(bytes) as i32 {
            return Ok(Route::Borrowed(borrowed, bytes));
        }
    }
    Ok(Route::Overflow)
}

/// The directory pool's range, from the pool.
const DIRECTORY_FIRST: u32 = 0x30;
const DIRECTORY_LAST: u32 = 0x15030;

/// One of the dispatcher's frees: the pool's slot it forwards to and its
/// stack arguments (the block first).
#[derive(Clone, Copy)]
struct Free {
    slot: u32,
    args: u32,
}

/// `0x147160`: a block with its size in a header, to the pool's
/// `vt[+4]` (the class pool's `0x22c780`).
const FREE_HEADED: Free = Free { slot: 0x4, args: 1 };
/// `0x147240`: an aligned block, to the pool's `vt[+0xc]` (the class
/// pool's `0x22c800`).
const FREE_ALIGNED: Free = Free { slot: 0xc, args: 1 };
/// `0x147320`: block, size, tag, to the pool's `vt[+0x14]` (the class
/// pool's `0x22ca00`).
const FREE_SIZED: Free = Free { slot: 0x14, args: 3 };

/// A dispatcher free: `ecx` the dispatcher, stack the block and `free.args
/// - 1` more; `ret 4 * args`, `eax` the pool free's (the entry's own for a
/// null block). The registers each route leaves for the pool's free are
/// retail's: the three-argument free's shared tail loads `eax` the vtable
/// and `edx` the size; the one-argument frees leave the class route `edx`
/// as entered, the directory's `eax` its range's end and `edx` its vtable,
/// the borrowed one's `edx` its bytes.
async fn dispatcher_free(cx: Cx, free: Free) -> EntryResult {
    let e = cx.entry();
    let pop = (4 * free.args) as u16;
    let args = cx.read(|m| -> Result<Vec<u32>, MemFault> {
        (0..free.args).map(|i| m.u32(e.esp.wrapping_add(4 + 4 * i))).collect()
    })?;
    let ptr = args[0];
    if ptr == 0 {
        return Ok(Ret::new(e.eax, pop));
    }
    let route = cx.read(|m| route(m, ptr))?;
    let pool = match route {
        Route::Class(p) | Route::Directory(p) | Route::Borrowed(p, _) => p,
        Route::Overflow => {
            let c = GuestCall::new(points::HAVOK_OVERFLOW_POOL.base).reserve(LOCALS);
            cx.call_as("havok heap: overflow pool 146e30", c).await?.eax
        }
    };
    let vt = cx.read(|m| m.u32(pool))?;
    let target = cx.read(|m| m.u32(vt.wrapping_add(free.slot)))?;
    let (eax, edx) = match (route, free.args) {
        (Route::Overflow, _) => (pool, vt),
        (_, 3) => (vt, args[1]),
        (Route::Directory(d), _) => (d.wrapping_add(DIRECTORY_LAST), vt),
        (Route::Borrowed(_, bytes), _) => (vt, bytes),
        (Route::Class(_), _) => (vt, e.edx),
    };
    let call = GuestCall::new(target).ecx(pool).eax(eax).edx(edx).args(args).reserve(LOCALS);
    let r = cx.call_as("havok heap: a pool's free", call).await?;
    Ok(Ret::new(r.eax, pop))
}

/// `0x147160 (dispatcher: ecx; block)`; `ret 4`.
pub async fn dispatcher_free_headed_entry(cx: Cx) -> EntryResult {
    dispatcher_free(cx, FREE_HEADED).await
}

/// `0x147240 (dispatcher: ecx; block)`; `ret 4`.
pub async fn dispatcher_free_aligned_entry(cx: Cx) -> EntryResult {
    dispatcher_free(cx, FREE_ALIGNED).await
}

/// `0x147320 (dispatcher: ecx; block, size, tag)`; `ret 0xc`.
pub async fn dispatcher_free_entry(cx: Cx) -> EntryResult {
    dispatcher_free(cx, FREE_SIZED).await
}

/// `0x146fd0`: the pressure level, 0 to 3, in `eax`; `ret`. The heap's own
/// level scales retail's thresholds to the limit the heap was made at
/// (`engine::havok_pressure::level`, which reads the header).
pub async fn pressure_level_entry(cx: Cx) -> EntryResult {
    let level = cx.read(|m| engine::havok_pressure::level(m))?;
    Ok(Ret::new(level as u32, 0))
}

/// Retail's class pool from its base to the end of its counters, the
/// report's first word (`mov [edx], 0xf03d0` at `0x22cb00`).
const REPORT_RETAIL_BYTES: u32 = 0xf03d0;
/// The report's usage scale, 1/(118 * `0x2000`) (`[0x45dc24]`).
const USAGE_SCALE: u32 = 0x0045_dc24;
/// The report's zeroed tail: `0x40` words from `+0x18`, then `+0x118` = 0
/// and `+0x11c` = 16.
const REPORT_ZEROED: u32 = 0x18;
const REPORT_WORDS: u32 = 0x40;

/// The class report for a pool at `pages`: the words `0x22cb00` writes,
/// from `+0`, with the limit's sizes for a raised heap. Retail's at
/// retail's limit: the pool's bytes `0xf03d0`, `0x76` pages, the page
/// count, the page size, the bump page's room `limit - cursor + 1`, the
/// usage, then `0x40` zero words, 0 and 16.
pub fn class_report(m: &dyn GuestMemory, pool: u32, pages: ClassPages) -> Result<Vec<(u32, u32)>, MemFault> {
    let bytes = if pages.is_retail() { REPORT_RETAIL_BYTES } else { pages.page(0, pages.max) };
    let room = m
        .u32(pool.wrapping_add(l::CLASS_PAGE_LIMIT))?
        .wrapping_sub(m.u32(pool.wrapping_add(l::CLASS_PAGE_CURSOR))?)
        .wrapping_add(1);
    let used = engine::havok_pressure::bytes_used(m, pool)? as f32;
    let usage = used * engine::havok_pressure::scale(m.u32(USAGE_SCALE)?, pages);
    let mut out = vec![
        (0, bytes),
        (4, pages.max),
        (8, m.u32(pool.wrapping_add(l::CLASS_PAGE_COUNT))?),
        (0xc, l::CLASS_PAGE_BYTES),
        (0x10, room),
        (0x14, usage.to_bits()),
    ];
    out.extend((0..REPORT_WORDS).map(|i| (REPORT_ZEROED + 4 * i, 0)));
    out.extend([(0x118, 0), (0x11c, 0x10)]);
    Ok(out)
}

/// `0x22cb00 (pool: eax, report: edx)`; `ret`, `eax` 0 as retail's
/// `rep stosd` leaves it. The report at the limit the heap was made at.
pub async fn class_report_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (pool, report) = (e.eax, e.edx);
    cx.write(|m| -> Result<(), MemFault> {
        let pages = pages_in_effect(&*m);
        for (at, word) in class_report(&*m, pool, pages)? {
            m.set_u32(report.wrapping_add(at), word)?;
        }
        Ok(())
    })?;
    Ok(Ret::new(0, 0))
}

/// The entries' fixed guest call; the pools' frees are read from their
/// vtables.
pub const GUEST_CALLS: &[u32] = &[points::HAVOK_OVERFLOW_POOL.base];

/// The registry row: no table body is replaced; the entries' guest call is
/// declared before they install.
pub const TYPED: crate::typed_entries::TypedEntries =
    crate::typed_entries::TypedEntries { entries: &[], calls: &[GUEST_CALLS], install };

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::HAVOK_CLASS_ALLOC, LABEL_ALLOCATE, |cx| -> EntryFuture { Box::pin(class_allocate_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::HAVOK_DISPATCH_FREE, LABEL_FREE, |cx| -> EntryFuture { Box::pin(dispatcher_free_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::HAVOK_DISPATCH_FREE_HEADED, LABEL_FREE_HEADED, |cx| -> EntryFuture {
            Box::pin(dispatcher_free_headed_entry(cx))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::HAVOK_DISPATCH_FREE_ALIGNED, LABEL_FREE_ALIGNED, |cx| -> EntryFuture {
            Box::pin(dispatcher_free_aligned_entry(cx))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::HAVOK_PRESSURE_LEVEL, LABEL_PRESSURE, |cx| -> EntryFuture { Box::pin(pressure_level_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::HAVOK_CLASS_REPORT, LABEL_REPORT, |cx| -> EntryFuture { Box::pin(class_report_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
