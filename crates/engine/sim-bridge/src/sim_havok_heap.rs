//! The Havok heap's routes that hold retail's page limit as immediates, as
//! typed entries at the limit the heap was made at
//! (docs/engine/sim-havok/havok-step.md, "Page limit"): the class pool's
//! allocate `0x22c830` over `sim_havok::mem::class_allocate_in`. It never
//! runs the lifted body.
//!
//! The limit is read from the heap: the usable size `0x146b30` stores
//! below the base (`mem::pages_in_effect`). A heap whose header names no
//! limit is a gap, logged once, and runs under retail's.
//!
//! `0x22c830` calls nothing. A call the model declines (a vtable that is
//! not the class pool's, a size whose class is out of range, an unreadable
//! word) is a gap, logged once, and answers 0, retail's null: the caller
//! takes its overflow path.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use sim_havok::layout as l;
use sim_havok::mem::{self, ClassPages, Journal, Words};

pub const LABEL_ALLOCATE: &str = "havok heap: class allocate 22c830";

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

/// The registry row: no table body is replaced, and the entry calls
/// nothing.
pub const TYPED: crate::typed_entries::TypedEntries =
    crate::typed_entries::TypedEntries { entries: &[], calls: &[], install };

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::HAVOK_CLASS_ALLOC, LABEL_ALLOCATE, |cx| -> EntryFuture { Box::pin(class_allocate_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
