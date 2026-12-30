//! The physics pools' setup as typed entries: the component array
//! `0x1cec30` (docs/engine/sim-havok/havok-runtime.md, "The component
//! pool"), over `sim_objects::physics_components::initialize`, and the
//! Havok heap's reservation `0x146b30` (docs/engine/sim-havok/havok-step.md,
//! "Page limit"), each at the size [`running`] gives it; and the room check
//! `0x1c3930` ([`tag_ready`]), which compares with the array's maximum
//! where retail compares with `0x200`. The entries never run the lifted
//! bodies; `0x1c3930` calls nothing.
//!
//! | Entry | Callee | Registers in | Out |
//! |---|---|---|---|
//! | `0x1cec30` | `[[0x468758]]` (`0x11ca20`) the system allocator | `ecx` the allocator; stack: bytes | `eax` the block |
//! | `0x146b30` | `0x3312cc` `VirtualAlloc` | stack: 0, bytes, `0x101000`, 4 | `eax` the block |
//! | `0x146b30` | `0x2d1d3e` `GetLastError`, when the reservation failed | none | `eax` |
//!
//! `0x16b5f0`, which the lifted `0x1cec30` calls to lay the array out, is
//! Rust (`DatumArray::initialize_contiguous`). Both allocations are
//! `VirtualAlloc`s, outside the game-state block, so a size over retail's
//! asks for more bytes. Checkpoints, co-op joins and film start points do
//! not carry either at any size: a revert leaves them as they are and
//! rebuilds every object's bodies (docs/engine/sim-havok/havok-step.md).

use guest_layout::entry::{Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use sim_havok::heap::{BASE_GLOBAL, HEADER};
use sim_havok::mem::ClassPages;
use sim_objects::limits::{PHYSICS_LIMITS, PhysicsLimits};
use sim_objects::physics_components as pc;
use sim_objects::pool_setup::PoolHost;

pub const LABEL: &str = "pool setup: physics components 1cec30";
pub const LABEL_HEAP: &str = "pool setup: havok heap 146b30";
pub const LABEL_TAG_READY: &str = "physics components: room for a tag 1c3930";

/// The sizes the game makes its physics pools at: the heap at
/// `pool_sizes::TABLE`'s pages (retail's under `H2_POOLS=original`), the
/// component array at retail's.
pub fn running() -> PhysicsLimits {
    limits(PHYSICS_LIMITS.with_heap_pages(pool_sizes::sizes().of(pool_sizes::Pool::PhysicsPages)))
}

/// Bytes below the entry's `ESP` the component entry keeps: retail's two
/// saved registers and the allocator's argument, rounded up.
const LOCALS: u32 = 0x10;
/// The heap entry's: retail's saved `esi`.
const HEAP_LOCALS: u32 = 4;

/// `VirtualAlloc`'s allocation type and protection as `0x146b30` pushes
/// them: `MEM_COMMIT | MEM_TOP_DOWN`, `PAGE_READWRITE`.
const MEM_COMMIT_TOP_DOWN: u32 = 0x0010_1000;
const PAGE_READWRITE: u32 = 4;

/// The heap entry's guest calls.
pub const HEAP_CALLS: &[u32] = &[points::VIRTUAL_ALLOC.base, points::FREE_FAILED.base];

/// The limits the entries run with: `asked`, with each part the pools may
/// not hold put back to retail's (a gap, logged once).
pub fn limits(asked: PhysicsLimits) -> PhysicsLimits {
    let mut out = asked;
    if !asked.components_fit() {
        logging::warn_once!(
            target: "gap",
            "physics components: {} components is outside 1..={}; the array stays at retail's {}",
            asked.components,
            PhysicsLimits::MAX_COMPONENTS,
            PhysicsLimits::RETAIL.components
        );
        out.components = PhysicsLimits::RETAIL.components;
    }
    if !asked.heap_pages_fit() {
        logging::warn_once!(
            target: "gap",
            "havok heap: {:#x} pages is outside {:#x}..={:#x}; the heap stays at retail's",
            asked.heap_pages,
            PhysicsLimits::RETAIL.heap_pages,
            PhysicsLimits::MAX_HEAP_PAGES
        );
        out.heap_pages = PhysicsLimits::RETAIL.heap_pages;
    }
    out
}

/// The live host: guest memory and the allocator.
struct Host {
    cx: Cx,
}

impl PoolHost for Host {
    type Error = EntryError;

    fn mem<R>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<R, MemFault>) -> Result<R, EntryError> {
        Ok(self.cx.write(f)?)
    }

    async fn alloc(&mut self, allocator: u32, bytes: u32) -> Result<u32, EntryError> {
        let target = self.cx.read(|m| m.u32(allocator).and_then(|vtable| m.u32(vtable)))?;
        let c = GuestCall::new(target).ecx(allocator).args([bytes]).reserve(LOCALS);
        Ok(self.cx.call_as("physics components: the system allocator", c).await?.eax)
    }
}

/// `0x1cec30 ()`; `ret`, `eax` 0 (`0x16b5f0` leaves it 0, and an
/// allocator answering 0 is 0).
pub async fn components_entry(cx: Cx, limits: PhysicsLimits) -> EntryResult {
    let mut h = Host { cx };
    pc::initialize(&mut h, limits).await?;
    Ok(Ret::new(0, 0))
}

async fn reserve(cx: &Cx, bytes: u32) -> Result<u32, EntryError> {
    let c = GuestCall::new(points::VIRTUAL_ALLOC.base).args([0, bytes, MEM_COMMIT_TOP_DOWN, PAGE_READWRITE]).reserve(HEAP_LOCALS);
    Ok(cx.call_as("havok heap: VirtualAlloc 3312cc", c).await?.eax)
}

/// `0x146b30 ()`; `ret`. The heap reserved at `pages.reservation()` bytes,
/// its base rounded up past the block's first page to a page boundary,
/// the usable size at `base - 8` and the base's offset at `base - 4`, the
/// base at `[0x479888]`; `eax` the block. A raised reservation that fails
/// is a gap, logged once, and the heap is reserved at retail's size. No
/// block at all: `[0x479888]` is 0 and `eax` is `GetLastError`'s, as
/// retail leaves them.
pub async fn heap_entry(cx: Cx, pages: ClassPages) -> EntryResult {
    let mut pages = pages;
    let mut block = reserve(&cx, pages.reservation()).await?;
    if block == 0 && !pages.is_retail() {
        logging::warn_once!(
            target: "gap",
            "havok heap: no {:#x} bytes for {:#x} pages; the heap stays at retail's {:#x}",
            pages.reservation(),
            pages.max,
            ClassPages::RETAIL.max
        );
        pages = ClassPages::RETAIL;
        block = reserve(&cx, pages.reservation()).await?;
    }
    if block == 0 {
        let c = GuestCall::new(points::FREE_FAILED.base).reserve(HEAP_LOCALS);
        let eax = cx.call_as("havok heap: GetLastError 2d1d3e", c).await?.eax;
        cx.write(|m| m.set_u32(BASE_GLOBAL, 0))?;
        return Ok(Ret::new(eax, 0));
    }
    let base = block.wrapping_add(0x1000) & !0xfff;
    cx.write(|m| {
        m.set_u32(base.wrapping_sub(HEADER), pages.heap_bytes())?;
        m.set_u32(base.wrapping_sub(4), base.wrapping_sub(block))?;
        m.set_u32(BASE_GLOBAL, base)
    })?;
    Ok(Ret::new(block, 0))
}

/// `0x1c3930`'s tag table `[0x4e3b44]` (16-byte entries, the record at
/// `+8`, its first byte the tag's group).
const TAG_TABLE: u32 = 0x004e_3b44;
/// The groups whose objects take a component: bits 0, 1, 7, 11 and 12.
const PHYSICS_GROUPS: u32 = 0x1883;
/// Set while the world's components are live (`[0x47f058]`).
const COMPONENTS_LIVE: u32 = 0x0047_f058;
/// The count of objects marked for a component, `[[0x51e9a0]]`.
const MARKED: u32 = 0x0051_e9a0;
/// The datum array's maximum and live count.
const ARRAY_MAX: u32 = 0x20;
const ARRAY_COUNT: u32 = 0x3c;

/// `0x1c3930 (tag: ecx) -> al`: whether one more object of `tag` can
/// have a component. A tag outside the physics groups always can (`al` 1,
/// the rest of `eax` as entered). While the components are live, the
/// array's count is below its maximum (`eax` the array). Before, the
/// marked count `[[0x51e9a0]]` is below the array's maximum, where retail
/// compares it with `0x200` (`0x1c3964`); with no array yet, below
/// `components` (`eax` the counter's pointer). Signed compares, as
/// `setl`.
pub fn tag_ready(m: &dyn GuestMemory, eax: u32, tag: u32, components: u32) -> Result<u32, MemFault> {
    let table = m.u32(TAG_TABLE)?;
    let record = m.u32(((tag & 0xffff) << 4).wrapping_add(table).wrapping_add(8))?;
    let group = m.u8(record)?;
    let low = |word: u32, yes: bool| (word & !0xff) | u32::from(yes);
    if (1u32 << (group & 31)) & PHYSICS_GROUPS == 0 {
        return Ok(low(eax, true));
    }
    let array = m.u32(pc::ARRAY)?;
    if m.u8(COMPONENTS_LIVE)? != 0 {
        let count = m.u32(array.wrapping_add(ARRAY_COUNT))? as i32;
        return Ok(low(array, count < m.u32(array.wrapping_add(ARRAY_MAX))? as i32));
    }
    let max = if array == 0 { components } else { m.u32(array.wrapping_add(ARRAY_MAX))? };
    let counter = m.u32(MARKED)?;
    Ok(low(counter, (m.u32(counter)? as i32) < max as i32))
}

/// `0x1c3930 (tag: ecx)`; `ret`, `al` the answer.
pub async fn tag_ready_entry(cx: Cx, components: u32) -> EntryResult {
    let e = cx.entry();
    let eax = cx.read(|m| tag_ready(m, e.eax, e.ecx, components))?;
    Ok(Ret::new(eax, 0))
}

/// The registry row: no table body is replaced; the entries' guest calls
/// are declared before they install.
pub const TYPED: crate::typed_entries::TypedEntries =
    crate::typed_entries::TypedEntries { entries: &[], calls: &[pc::GUEST_CALLS, HEAP_CALLS], install };

pub(crate) fn install(b: &mut Builder) {
    let limits = running();
    let pages = ClassPages::new(limits.heap_pages);
    b.raw()
        .implement_async(&points::PHYSICS_COMPONENTS_INITIALIZE, LABEL, move |cx| -> EntryFuture {
            Box::pin(components_entry(cx, limits))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::HAVOK_HEAP_RESERVE, LABEL_HEAP, move |cx| -> EntryFuture { Box::pin(heap_entry(cx, pages)) })
        .replaces_guest();
    let components = limits.components;
    b.raw()
        .implement_async(&points::OBJECT_NEW_TAG_READY, LABEL_TAG_READY, move |cx| -> EntryFuture {
            Box::pin(tag_ready_entry(cx, components))
        })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
