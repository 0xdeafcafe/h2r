//! The Havok heap's two routes that hold retail's page limit as
//! immediates, as typed entries at the limit the heap was made at
//! (docs/engine/sim-havok/havok-step.md, "Page limit"): the class pool's
//! allocate `0x22c830` over `sim_havok::mem::class_allocate_in`, and the
//! dispatcher's free `0x147320`, which routes a block by address to its
//! pool's free. Neither runs the lifted body.
//!
//! The limit is read from the heap: the usable size `0x146b30` stores
//! below the base (`mem::pages_in_effect`). A heap whose header names no
//! limit is a gap, logged once, and runs under retail's.
//!
//! | Entry | Callee | Registers in | Out |
//! |---|---|---|---|
//! | `0x147320` | the pool's `vt[+0x14]`: the class free `0x22ca00`, the directory free `0x22c320` | `ecx` the pool, `eax` its vtable, `edx` the size; stack: block, size, tag | `eax` |
//! | `0x147320` | `0x146e30`, the overflow pool, for a block no range holds | none | `eax` the pool |
//! | `0x147320` | the overflow pool's `vt[+0x14]` | `ecx` and `eax` the pool, `edx` its vtable; stack: block, size, tag | `eax` |
//!
//! `0x22c830` calls nothing. A call the model declines (a vtable that is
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

/// The free entry's frame below its `ESP`: retail's saved `esi`.
const LOCALS: u32 = 4;
/// A pool's free, its vtable slot.
const FREE_SLOT: u32 = 0x14;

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

/// Which pool `0x147320` hands a block to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// A pool whose range holds the block: the class pool, the directory
    /// pool or the borrowed pool.
    Pool(u32),
    /// None does: the overflow pool, from `0x146e30`.
    Overflow,
}

/// `0x147320`'s ranges, signed as retail's `jg`/`jge` compare: the class
/// pages `[P + 0x4340, P + 0xf0340]`, then under a raised limit the pages
/// past the counters `[page(0x76), page(max))`, the directory
/// `[D + 0x30, D + 0x15030]`, the borrowed block `[base, base + bytes]`.
/// The limit is read only when the first range misses.
pub fn route(m: &dyn GuestMemory, ptr: u32) -> Result<Route, MemFault> {
    let at = ptr as i32;
    let classes = m.u32(l::CLASS_POOL)?;
    if classes.wrapping_add(l::CLASS_PAGES) as i32 <= at && at <= classes.wrapping_add(l::CLASS_PAGE_COUNT) as i32 {
        return Ok(Route::Pool(classes));
    }
    let pages = pages_in_effect(m);
    if !pages.is_retail()
        && pages.page(classes, l::CLASS_PAGE_MAX) as i32 <= at
        && at < pages.page(classes, pages.max) as i32
    {
        return Ok(Route::Pool(classes));
    }
    let directory = m.u32(l::DIRECTORY_POOL)?;
    if directory.wrapping_add(0x30) as i32 <= at && at <= directory.wrapping_add(0x15030) as i32 {
        return Ok(Route::Pool(directory));
    }
    let borrowed = m.u32(l::BORROWED_POOL)?;
    let base = m.u32(borrowed.wrapping_add(l::DIR_BASE))?;
    if base as i32 <= at {
        let bytes = m.u32(borrowed.wrapping_add(l::DIR_BYTES))?;
        if at <= base.wrapping_add(bytes) as i32 {
            return Ok(Route::Pool(borrowed));
        }
    }
    Ok(Route::Overflow)
}

/// `0x147320 (dispatcher: ecx; block, size, tag)`; `ret 0xc`, `eax` the
/// pool free's (the entry's own for a null block).
pub async fn dispatcher_free_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let [ptr, size, tag] = cx.read(|m| -> Result<[u32; 3], MemFault> {
        Ok([m.u32(e.esp.wrapping_add(4))?, m.u32(e.esp.wrapping_add(8))?, m.u32(e.esp.wrapping_add(12))?])
    })?;
    if ptr == 0 {
        return Ok(Ret::new(e.eax, 0xc));
    }
    let call = match cx.read(|m| route(m, ptr))? {
        Route::Pool(pool) => {
            let vt = cx.read(|m| m.u32(pool))?;
            let target = cx.read(|m| m.u32(vt.wrapping_add(FREE_SLOT)))?;
            GuestCall::new(target).ecx(pool).eax(vt).edx(size)
        }
        Route::Overflow => {
            let c = GuestCall::new(points::HAVOK_OVERFLOW_POOL.base).reserve(LOCALS);
            let pool = cx.call_as("havok heap: overflow pool 146e30", c).await?.eax;
            let vt = cx.read(|m| m.u32(pool))?;
            let target = cx.read(|m| m.u32(vt.wrapping_add(FREE_SLOT)))?;
            GuestCall::new(target).ecx(pool).eax(pool).edx(vt)
        }
    };
    let r = cx.call_as("havok heap: a pool's free", call.args([ptr, size, tag]).reserve(LOCALS)).await?;
    Ok(Ret::new(r.eax, 0xc))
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
}

#[cfg(test)]
mod tests;
