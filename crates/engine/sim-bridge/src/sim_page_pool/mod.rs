//! The page pool's five functions as Rust entries
//! (docs/engine/sim-effects/page-pool.md): `sim_effects::page_pool` over
//! the record a caller passes, for every owner.
//!
//! | Entry | Kernel |
//! |---|---|
//! | `0x13d170` constructor | `page_pool::create`, `EAX` the stamp's ceiling |
//! | `0x13d230` renumber | `page_pool::renumber` |
//! | `0x13d2b0` release of every block | `page_pool::release_all` |
//! | `0x13d370` allocate | `page_pool::allocate` |
//! | `0x13d830` release | `page_pool::release` |
//!
//! An owner's callback is a guest call at retail's `ESP` with retail's
//! registers, except the decal store's two (`0x43820`, `0x43850`), which
//! run in Rust ([`crate::sim_decal_build::NATIVES`]). Each entry is the
//! retail function itself, so the kernel's `base` is 0.

use guest_layout::entry::{Cx, EntryResult, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points::{self, Point};
use hooks::Builder;
use sim_effects::page_pool::{self, Create};

use crate::sim_decal_build::NATIVES;
use crate::typed_entries::TypedEntries;

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "sim.native.page-pool";

/// The five entries, in address order.
pub const POINTS: [&Point; 5] = [
    &points::PAGE_POOL_NEW,
    &points::PAGE_POOL_RENUMBER,
    &points::PAGE_POOL_RELEASE_ALL,
    &points::PAGE_POOL_ALLOCATE,
    &points::PAGE_POOL_RELEASE,
];

/// The entries' row: no object body is replaced, and the guest calls are
/// the owners' callbacks, read from each record.
pub const TYPED: TypedEntries = TypedEntries { entries: &[], calls: &[], install };

fn install(b: &mut Builder) {
    b.raw().implement_async(&points::PAGE_POOL_NEW, LABEL, |cx| Box::pin(create(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_RENUMBER, LABEL, |cx| Box::pin(renumber(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_RELEASE_ALL, LABEL, |cx| Box::pin(release_all(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_ALLOCATE, LABEL, |cx| Box::pin(allocate(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_RELEASE, LABEL, |cx| Box::pin(release(cx))).replaces_guest();
}

/// `0x13d170` (`ret 0x24`): stack `(record, name, units, shift, blocks,
/// released, locked, context, heap)`.
pub(crate) async fn create(cx: Cx) -> EntryResult {
    let a: Vec<u32> = (0..9).map(|n| cx.arg(n)).collect::<Result<_, _>>()?;
    let c = Create { name: a[1], units: a[2], shift: a[3], blocks: a[4], released: a[5], locked: a[6], context: a[7], heap: a[8] };
    cx.write(|m: &mut dyn GuestMemory| page_pool::create(m, a[0], &c))?;
    Ok(Ret::new(page_pool::STAMP_MAX, 0x24))
}

/// `0x13d230` (`eax` the record).
pub(crate) async fn renumber(cx: Cx) -> EntryResult {
    let at = cx.entry().eax;
    let eax = cx.write(|m: &mut dyn GuestMemory| page_pool::renumber(m, at))?;
    Ok(Ret::new(eax, 0))
}

/// `0x13d2b0` (`eax` the record).
pub(crate) async fn release_all(cx: Cx) -> EntryResult {
    let at = cx.entry().eax;
    let eax = page_pool::release_all(&cx, NATIVES, at, 0).await?;
    Ok(Ret::new(eax, 0))
}

/// `0x13d370` (`ret 0xc`): stack `(record, bytes, priority)`.
pub(crate) async fn allocate(cx: Cx) -> EntryResult {
    let (at, bytes, priority) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let handle = page_pool::allocate(&cx, NATIVES, at, bytes, priority, 0).await?;
    Ok(Ret::new(handle, 0xc))
}

/// `0x13d830` (`ebx` the handle, `edi` the record).
pub(crate) async fn release(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let live = page_pool::release(&cx, NATIVES, e.edi, e.ebx, 0).await?;
    Ok(Ret::new(live, 0))
}
