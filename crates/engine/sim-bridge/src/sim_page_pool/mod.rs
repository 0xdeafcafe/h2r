//! The page pool's six functions as Rust entries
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
//! | `0x13d8b0` resize | `page_pool::resize` |
//!
//! The vertex shader release and the decal store's two callbacks run in
//! Rust. Other owners receive the original stack and registers. Each entry is the
//! retail function itself, so the kernel's `base` is 0.

use guest_layout::entry::{Cx, EntryResult, Ret};
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{self, Point};
use hooks::Builder;
use sim_effects::page_pool::{self, Create};

use crate::sim_decal_build::NATIVES as DECAL_CALLBACKS;
use crate::typed_entries::TypedEntries;

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "sim.native.page-pool";

/// The six entries, in address order.
pub const POINTS: [&Point; 6] = [
    &points::PAGE_POOL_NEW,
    &points::PAGE_POOL_RENUMBER,
    &points::PAGE_POOL_RELEASE_ALL,
    &points::PAGE_POOL_ALLOCATE,
    &points::PAGE_POOL_RELEASE,
    &points::PAGE_POOL_RESIZE,
];

pub(crate) const SHADER_DIRECTORY: u32 = 0x0051_f0f0;

fn release_shader(m: &mut dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let eviction = sim_effects::vertex_shader_cache::release(DatumHandle(handle));
    let record = SHADER_DIRECTORY + eviction.offset;
    for offset in eviction.fields {
        m.set_u32(record + offset, eviction.invalid)?;
    }
    Ok(record)
}

const NATIVES: &[(u32, page_pool::Native)] = &[
    DECAL_CALLBACKS[0],
    DECAL_CALLBACKS[1],
    (0x0001_c7f0, release_shader),
];

/// The owners' callbacks the constructors' callers store (released,
/// locked), which the entries call through each record. Declared so the
/// lift keeps them whatever holds their address. Native callbacks need
/// no declaration. A record whose callback is not
/// here is still called; only its lift root is the holder's.
pub const GUEST_CALLS: &[u32] = &[
    0x002b_cc80, // 0x1c88a, locked
    0x0012_38f0, 0x0012_38b0, // 0x123201, the resource cache
    0x0012_d200, 0x0012_d1a0, // 0x12c177
    0x0012_e290, 0x0012_e210, // 0x12d957
    0x0014_11e0, 0x0014_1290, // 0x141163
    0x0021_89e0, 0x0021_89a0, // 0x21863f
];

/// The entries' row: no object body is replaced; the guest calls are the
/// owners' callbacks.
pub const TYPED: TypedEntries = TypedEntries { entries: &[], calls: &[GUEST_CALLS], install };

fn install(b: &mut Builder) {
    b.raw().implement_async(&points::PAGE_POOL_NEW, LABEL, |cx| Box::pin(create(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_RENUMBER, LABEL, |cx| Box::pin(renumber(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_RELEASE_ALL, LABEL, |cx| Box::pin(release_all(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_ALLOCATE, LABEL, |cx| Box::pin(allocate(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_RELEASE, LABEL, |cx| Box::pin(release(cx))).replaces_guest();
    b.raw().implement_async(&points::PAGE_POOL_RESIZE, LABEL, |cx| Box::pin(resize(cx))).replaces_guest();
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

/// `0x13d8b0` (`ret 4`): `eax` the record, stack `(units)`.
pub(crate) async fn resize(cx: Cx) -> EntryResult {
    let (at, units) = (cx.entry().eax, cx.arg(0)?);
    let eax = page_pool::resize(&cx, NATIVES, at, units, 0).await?;
    Ok(Ret::new(eax, 4))
}
