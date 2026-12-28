//! Decal init `0x17d220` (`DECALS_INITIALIZE`, lifecycle slot 37) as a
//! typed entry (docs/engine/sim-effects/decal-builder-port.md, "The entry
//! and its hooks"):
//!
//! | Step | Retail |
//! |---|---|
//! | the record array: `0x100cc` bytes from `[[0x510c2c]]`, `0x16b5f0` at `0x400` records of `0x40`, the contiguous flag, `[0x4ea950]` | `0x17d220..0x17d263` (`sim_objects::pool_setup::make`) |
//! | the group block: `0x3c2c` bytes off the game-state arena, inline, then that size fed to the arena's CRC (`0x163ba0`, `eax` a word holding `0x3c2c`, `edi` 4; `0x4e608c`) | `0x17d258..0x17d28c` (`guest_layout::game_state::allocate_record`) |
//! | `[0x4ea94c]` the group block | `0x17d291` |
//! | the vertex pool: `0x43890` (`render_bridge::front_end`'s entry, or lifted) | `0x17d297` |
//!
//! The record array's allocator is the game-state one unless
//! `[[0x510c2c]]`'s vtable names another function in slot 0
//! (`game_state::is_game_state_allocator`): then the guest function is
//! called, as retail calls it. The group block is not the allocator's: retail
//! takes it inline, so `allocate_record` takes the size as it is, stores it
//! in the scratch slot at `ESP - 4` and feeds the CRC. `eax` is `0x43890`'s. The store keeps retail's
//! counts: the arena's gather refuses any other ([`super::arena`]).
//! Dispose `0x17d2a0` is `engine::native_cache_flush`'s
//! `TARGET_HOLD_RELEASE`.

use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Ret};
use guest_layout::game_state;
use guest_layout::memory::{GuestMemory, MemFault};
use sim_effects::decals::{DecalLimits, RECORD_SIZE};
use sim_objects::pool_setup::{self, Array, Place, PoolHost};

use super::{DECALS, GROUPS};

/// `"decals"` (`0x453b68`), `0x40` bytes, `0x400` records.
pub(crate) const RECORDS: Array =
    Array { pool: pool_sizes::Pool::Decals, global: DECALS, name: 0x0045_3b68, size: RECORD_SIZE as u32, retail: DecalLimits::RETAIL.records as u32 };

/// `0x43890`, the vertex pool's maker.
pub(crate) const POOL_MAKE: u32 = 0x0004_3890;

/// The guest functions init calls by name. The record array's allocator
/// other than the game-state one is whatever its vtable names.
pub const GUEST_CALLS: &[u32] = &[POOL_MAKE];

/// Bytes below the entry's `ESP` each call's caller holds before its
/// pushes: `push ecx; push esi; push edi`.
const DEPTH: u32 = 0xc;

struct Host {
    cx: Cx,
}

impl PoolHost for Host {
    type Error = EntryError;

    fn mem<R>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<R, MemFault>) -> Result<R, EntryError> {
        Ok(self.cx.write(f)?)
    }

    /// `0x17d232`: `call [eax]`, `eax` the vtable, `ecx` and `edi` the
    /// allocator. The game-state allocator is taken in Rust; any other
    /// keeps its own code.
    async fn alloc(&mut self, allocator: u32, bytes: u32) -> Result<u32, EntryError> {
        let taken = self.cx.write(|m: &mut dyn GuestMemory| -> Result<Option<u32>, MemFault> {
            if game_state::is_game_state_allocator(m, allocator)? { game_state::allocate(m, bytes).map(Some) } else { Ok(None) }
        })?;
        if let Some(at) = taken {
            return Ok(at);
        }
        let vtable = self.cx.read(|m| m.u32(allocator))?;
        let target = self.cx.read(|m| m.u32(vtable))?;
        let c = GuestCall::new(target).eax(vtable).ecx(allocator).edi(allocator).args([bytes]).reserve(DEPTH);
        Ok(self.cx.call_as("decal init: the allocator", c).await?.eax)
    }
}

/// `0x17d220 ()`; `ret`, `eax` `0x43890`'s.
pub(crate) async fn initialize(cx: Cx) -> EntryResult {
    let limits = DecalLimits::RETAIL;
    let place = Place { count: RECORDS.retail, outside: None };
    let mut h = Host { cx };
    pool_setup::make(&mut h, &RECORDS, place).await?;
    let cx = h.cx;
    let groups_bytes = limits.groups_bytes() as u32;
    // `0x17d258`: the block is taken inline (the size as it is, no rounding),
    // the size word stored in the scratch slot below the entry's `ESP`, and
    // that word fed to the checksum.
    let slot = cx.entry().esp.wrapping_sub(4);
    let groups = cx.write(|m: &mut dyn GuestMemory| game_state::allocate_record(m, groups_bytes, slot))?;
    cx.write(|m: &mut dyn GuestMemory| m.set_u32(GROUPS, groups))?;
    let made = cx.call_as("decal init: the vertex pool 43890", GuestCall::new(POOL_MAKE).reserve(DEPTH)).await?;
    Ok(Ret::new(made.eax, 0))
}
