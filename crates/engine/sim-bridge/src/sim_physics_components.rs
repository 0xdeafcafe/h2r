//! The physics pools' setup as typed entries: the component array
//! `0x1cec30` (docs/engine/sim-havok/havok-runtime.md, "The component
//! pool"), over `sim_objects::physics_components::initialize`, and the
//! Havok heap's reservation `0x146b30` (docs/engine/sim-havok/havok-step.md,
//! "Page limit"), each at the size [`LIMITS`] gives it. The entries never
//! run the lifted bodies.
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

/// The sizes the game makes its physics pools at: retail's.
pub const LIMITS: PhysicsLimits = PHYSICS_LIMITS;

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

/// The registry row: no table body is replaced; the entries' guest calls
/// are declared before they install.
pub const TYPED: crate::typed_entries::TypedEntries =
    crate::typed_entries::TypedEntries { entries: &[], calls: &[pc::GUEST_CALLS, HEAP_CALLS], install };

pub(crate) fn install(b: &mut Builder) {
    let limits = limits(LIMITS);
    let pages = ClassPages::new(limits.heap_pages);
    b.raw()
        .implement_async(&points::PHYSICS_COMPONENTS_INITIALIZE, LABEL, move |cx| -> EntryFuture {
            Box::pin(components_entry(cx, limits))
        })
        .replaces_guest();
    b.raw()
        .implement_async(&points::HAVOK_HEAP_RESERVE, LABEL_HEAP, move |cx| -> EntryFuture { Box::pin(heap_entry(cx, pages)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
