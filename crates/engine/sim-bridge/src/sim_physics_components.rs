//! The physics component array's setup `0x1cec30` as a typed entry
//! (docs/engine/sim-havok/havok-runtime.md, "The component pool"), over
//! `sim_objects::physics_components::initialize`. The array is made at the
//! count [`LIMITS`] gives it; the entry never runs the lifted body.
//!
//! | Callee | Registers in | Out |
//! |---|---|---|
//! | `[[0x468758]]` (`0x11ca20`) the system allocator | `ecx` the allocator; stack: bytes | `eax` the block |
//!
//! `0x16b5f0`, which the lifted body calls to lay the array out, is Rust
//! (`DatumArray::initialize_contiguous`). The allocator is a
//! `VirtualAlloc`, outside the game-state block, so a count over retail's
//! asks it for more bytes. Checkpoints, co-op joins and film start points
//! do not carry the array at any count: a revert leaves it as it is and
//! rebuilds every object's bodies (docs/engine/sim-havok/havok-step.md).

use guest_layout::entry::{Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use hooks::Builder;
use sim_objects::limits::{PHYSICS_LIMITS, PhysicsLimits};
use sim_objects::physics_components as pc;
use sim_objects::pool_setup::PoolHost;

pub const LABEL: &str = "pool setup: physics components 1cec30";

/// The count the game makes its physics component array at: retail's.
pub const LIMITS: PhysicsLimits = PHYSICS_LIMITS;

/// Bytes below the entry's `ESP` the entry keeps: retail's two saved
/// registers and the allocator's argument, rounded up.
const LOCALS: u32 = 0x10;

/// The limits the entry runs with: `asked`, or retail's when `asked` is a
/// count the array may not hold (a gap, logged once).
pub fn limits(asked: PhysicsLimits) -> PhysicsLimits {
    if asked.fits() {
        return asked;
    }
    logging::warn_once!(
        target: "gap",
        "physics components: {} components is outside 1..={}; the array stays at retail's {}",
        asked.components,
        PhysicsLimits::MAX_COMPONENTS,
        PhysicsLimits::RETAIL.components
    );
    PhysicsLimits::RETAIL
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

/// The registry row: no table body is replaced; the entry's guest call is
/// declared before it installs.
pub const TYPED: crate::typed_entries::TypedEntries =
    crate::typed_entries::TypedEntries { entries: &[], calls: &[pc::GUEST_CALLS], install };

pub(crate) fn install(b: &mut Builder) {
    let limits = limits(LIMITS);
    b.raw()
        .implement_async(&points::PHYSICS_COMPONENTS_INITIALIZE, LABEL, move |cx| -> EntryFuture {
            Box::pin(components_entry(cx, limits))
        })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
