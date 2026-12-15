//! The lights initialiser `0xbffa0` (docs/engine/sim-effects/effects-parts.md,
//! "Pool setup"): the lights array at a [`LightLimits`] count
//! ([`crate::pool_setup::make`]), then what retail does after it:
//!
//! | Step | Retail |
//! |---|---|
//! | the lights globals: `0xc` bytes from the arena, inline (no rounding) | `0xbffd7` to `0xbffe8` |
//! | their size fed to the arena's CRC: `0x163ba0` (`eax` a word holding `0xc`, `edi` 4; `0x4e608c`) | `0xc0009` |
//! | `[0x5107e8]` the globals, their byte `+8` set | `0xc0012`, `0xc0018` |
//! | with an array: the cluster table `0x1cabc0(0x4e0310, "light", 0)` | `0xc002b` |
//!
//! `eax` is the last call's: `0x1cabc0`'s with an array, else `0x163ba0`'s.

use std::future::Future;

use guest_layout::memory::MemFault;

use super::LightLimits;
use crate::pool_setup::{self, Array, Place, PoolHost};

/// `[0x4e030c]`, `"lights"` (`0x45323c`), `0x110` bytes, 350 in retail.
pub const LIGHTS: Array = Array { global: 0x004e_030c, name: 0x0045_323c, size: super::STRIDE, retail: LightLimits::RETAIL.lights };

/// The game-state arena: its base, the bytes taken, the CRC register.
pub const ARENA_BASE: u32 = 0x004e_6080;
pub const ARENA_USED: u32 = 0x004e_6084;
pub const ARENA_CRC: u32 = 0x004e_608c;
/// The lights globals' pointer and their size.
pub const GLOBALS: u32 = 0x0051_07e8;
pub const GLOBALS_SIZE: u32 = 0xc;
/// The byte of the globals set to 1.
pub const GLOBALS_ON: u32 = 8;
/// The cluster table's record (`0x1cabc0`'s first argument) and name.
pub const CLUSTERS: u32 = 0x004e_0310;
pub const CLUSTERS_NAME: u32 = 0x0045_3234;

/// `0x163ba0`, the arena's size checksum.
pub const SIZE_CRC: u32 = 0x0016_3ba0;
/// `0x1cabc0`, the cluster table's create.
pub const CLUSTERS_CREATE: u32 = 0x001c_abc0;
/// `0x124700`, retail's game-state allocator slot.
pub const ALLOCATE: u32 = 0x0012_4700;

/// The guest functions the initialiser calls.
pub const GUEST_CALLS: &[u32] = &[ALLOCATE, SIZE_CRC, CLUSTERS_CREATE];

/// The light initialiser's guest calls beyond the allocator.
pub trait LightSetupHost: PoolHost {
    /// `0x163ba0`: `size` stored in a word of the caller's frame, `eax`
    /// that word's address, `edi` 4, [`ARENA_CRC`] on the stack; `eax`.
    fn size_crc(&mut self, size: u32) -> impl Future<Output = Result<u32, Self::Error>> + Send;
    /// `0x1cabc0(table, name, 0)`, `ret 0xc`; `eax`.
    fn clusters(&mut self, table: u32, name: u32) -> impl Future<Output = Result<u32, Self::Error>> + Send;
}

/// The lights' place for `limits`, with `outside` the host memory
/// [`outside_bytes`] counts (none: retail's count when it is over).
pub fn place(limits: LightLimits, outside: Option<u32>) -> Place {
    pool_setup::plan(&[LIGHTS], [limits.lights], outside)[0]
}

/// The outside bytes `limits` needs.
pub fn outside_bytes(limits: LightLimits) -> u32 {
    pool_setup::outside_bytes(&[LIGHTS], [limits.lights])
}

/// `0xbffa0 ()`; `ret`. Returns `eax`.
pub async fn initialize<H: LightSetupHost + Send>(h: &mut H, place: Place) -> Result<u32, H::Error> {
    let array = pool_setup::make(h, &LIGHTS, place).await?;
    let globals = h.mem(|m| -> Result<u32, MemFault> {
        let used = m.u32(ARENA_USED)?;
        let g = used.wrapping_add(m.u32(ARENA_BASE)?);
        m.set_u32(ARENA_USED, used.wrapping_add(GLOBALS_SIZE))?;
        Ok(g)
    })?;
    let eax = h.size_crc(GLOBALS_SIZE).await?;
    h.mem(|m| {
        m.set_u32(GLOBALS, globals)?;
        m.set_u8(globals.wrapping_add(GLOBALS_ON), 1)
    })?;
    if array == 0 {
        return Ok(eax);
    }
    h.clusters(CLUSTERS, CLUSTERS_NAME).await
}
