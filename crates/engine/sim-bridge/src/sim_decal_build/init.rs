//! Decal init `0x17d220` (`DECALS_INITIALIZE`, lifecycle slot 37) as a
//! typed entry (docs/engine/sim-effects/decal-builder-port.md, "The entry
//! and its hooks"):
//!
//! | Step | Retail |
//! |---|---|
//! | the record array: `0x100cc` bytes from `[[0x510c2c]]`, `0x16b5f0` at `0x400` records of `0x40`, the contiguous flag, `[0x4ea950]` | `0x17d220..0x17d263` (`sim_objects::pool_setup::make`) |
//! | the group block: `0x3c2c` bytes off the game-state arena, inline | `0x17d258..0x17d271` |
//! | that size fed to the arena's CRC: `0x163ba0` (`eax` a word holding `0x3c2c`, `edi` 4; `0x4e608c`) | `0x17d28c` |
//! | `[0x4ea94c]` the group block | `0x17d291` |
//! | the vertex pool: `0x43890` (`render_bridge::front_end`'s entry, or lifted) | `0x17d297` |
//!
//! `eax` is `0x43890`'s. The store keeps retail's counts: the arena's
//! gather refuses any other ([`super::arena`]). Dispose `0x17d2a0` is
//! `engine::native_cache_flush`'s `TARGET_HOLD_RELEASE`.

use guest_layout::entry::{Cx, EntryError, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_effects::decals::{DecalLimits, RECORD_SIZE};
use sim_objects::pool_setup::{self, Array, Place, PoolHost};

use super::{DECALS, GROUPS};

/// `"decals"` (`0x453b68`), `0x40` bytes, `0x400` records.
pub(crate) const RECORDS: Array =
    Array { global: DECALS, name: 0x0045_3b68, size: RECORD_SIZE as u32, retail: DecalLimits::RETAIL.records as u32 };

/// The game-state arena: its base, the bytes taken, the CRC register.
pub(crate) const ARENA_BASE: u32 = 0x004e_6080;
pub(crate) const ARENA_USED: u32 = 0x004e_6084;
pub(crate) const ARENA_CRC: u32 = 0x004e_608c;
/// `0x163ba0`, the arena's size checksum.
pub(crate) const SIZE_CRC: u32 = guest_layout::points::GAME_STATE_SIZE_CRC.base;
/// `0x43890`, the vertex pool's maker.
pub(crate) const POOL_MAKE: u32 = 0x0004_3890;
/// `0x124700`, retail's game-state allocator slot (`[[0x510c2c]]`).
pub(crate) const ALLOCATE: u32 = 0x0012_4700;

/// The guest functions init calls.
pub const GUEST_CALLS: &[u32] = &[ALLOCATE, SIZE_CRC, POOL_MAKE];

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
    /// allocator.
    async fn alloc(&mut self, allocator: u32, bytes: u32) -> Result<u32, EntryError> {
        let vtable = self.cx.read(|m| m.u32(allocator))?;
        let target = self.cx.read(|m| m.u32(vtable))?;
        let c = GuestCall::new(target).eax(vtable).ecx(allocator).edi(allocator).args([bytes]).reserve(DEPTH);
        Ok(self.cx.call_as("decal init: the game-state allocator", c).await?.eax)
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
    let slot = cx.entry().esp.wrapping_sub(4);
    let groups = cx.write(|m: &mut dyn GuestMemory| -> Result<u32, MemFault> {
        let used = m.u32(ARENA_USED)?;
        let g = used.wrapping_add(m.u32(ARENA_BASE)?);
        m.set_u32(ARENA_USED, used.wrapping_add(groups_bytes))?;
        m.set_u32(slot, groups_bytes)?;
        Ok(g)
    })?;
    let crc = GuestCall::new(SIZE_CRC).eax(slot).edi(4).args([ARENA_CRC]).reserve(DEPTH);
    cx.call_as("decal init: arena size crc 163ba0", crc).await?;
    cx.write(|m: &mut dyn GuestMemory| m.set_u32(GROUPS, groups))?;
    let made = cx.call_as("decal init: the vertex pool 43890", GuestCall::new(POOL_MAKE).reserve(DEPTH)).await?;
    Ok(Ret::new(made.eax, 0))
}
