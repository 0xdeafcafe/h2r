//! The lights initialiser `0xbffa0` (docs/engine/sim-effects/effects-parts.md,
//! "Pool setup"): the lights array at a [`LightLimits`] count
//! ([`crate::pool_setup::make`]), then what retail does after it:
//!
//! | Step | Retail |
//! |---|---|
//! | the lights globals: `0xc` bytes from the game-state block, inline (no rounding), their size stored in the frame and fed to the block's checksum `[0x4e608c]` by `0x163ba0` (`eax` the word, `edi` 4): `game_state::allocate_record` | `0xbffd7` to `0xc0009` |
//! | `[0x5107e8]` the globals, their byte `+8` set | `0xc0012`, `0xc0018` |
//! | with an array: the cluster table `0x1cabc0(0x4e0310, "light", 0)`, [`cluster::partition_new`] on the frame the call makes | `0xc002b` |
//!
//! `eax` is the last call's: `0x1cabc0`'s with an array, else the checksum `0x163ba0` leaves in `[0x4e608c]`. The lights array's bytes come from the allocator through [`PoolHost::alloc`]. The cluster table's callees (`0x11c9c0`, `0x296270`) are guest calls only for another allocator or a format [`game_state`] does not model ([`GUEST_CALLS`]).

use std::future::Future;

use guest_layout::entry::GuestCall;
use guest_layout::game_state::{self, cluster};
use guest_layout::global::GAME_STATE_CRC;
use guest_layout::memory::{GuestMemory, MemFault};

use super::LightLimits;
use crate::pool_setup::{self, Array, Place, PoolHost};

/// `[0x4e030c]`, `"lights"` (`0x45323c`), `0x110` bytes, 350 in retail.
pub const LIGHTS: Array = Array { pool: pool_sizes::Pool::Lights, global: 0x004e_030c, name: 0x0045_323c, size: super::STRIDE, retail: LightLimits::RETAIL.lights };

/// The lights globals' pointer and their size.
pub const GLOBALS: u32 = 0x0051_07e8;
pub const GLOBALS_SIZE: u32 = 0xc;
/// The byte of the globals set to 1.
pub const GLOBALS_ON: u32 = 8;
/// The cluster table's record (`0x1cabc0`'s first argument) and name.
pub const CLUSTERS: u32 = 0x004e_0310;
pub const CLUSTERS_NAME: u32 = 0x0045_3234;

/// The bytes between the entry `ESP` and `0x1cabc0`'s own: the saved `ecx` (the
/// size slot), its three arguments and the return address.
pub const CLUSTERS_ENTRY_BELOW: u32 = 0x14;
/// What `0x1cabc0` returns to: the `pop ecx` after the call.
pub const CLUSTERS_RETURN: u32 = 0x000c_0030;

/// The guest functions the initialiser may call: the allocator, the size
/// checksum and the cluster table run in Rust ([`guest_layout::game_state`]),
/// leaving `0x11c9c0` and `0x296270` for what Rust does not model.
pub const GUEST_CALLS: &[u32] = &cluster::GUEST_CALLS;

/// The light initialiser's frame and the guest calls beyond the allocator.
pub trait LightSetupHost: PoolHost {
    /// The entry `ESP`: the return address is there, the `push ecx` slot the
    /// globals' size is stored in (`0xc0001`) below it.
    fn entry_esp(&self) -> u32;
    /// A guest call the cluster table makes (`what` names it), with `ESP`
    /// at `esp`; `eax`.
    fn call(&mut self, what: &'static str, call: GuestCall, esp: u32) -> impl Future<Output = Result<u32, Self::Error>> + Send;
}

/// The host as [`cluster::ClusterHost`]: its memory and calls, unchanged.
struct Clusters<'a, H>(&'a mut H);

impl<H: LightSetupHost + Send> cluster::ClusterHost for Clusters<'_, H> {
    type Error = H::Error;

    fn mem<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> Result<T, H::Error> {
        self.0.mem(f)
    }

    fn call(&mut self, what: &'static str, call: GuestCall, esp: u32) -> impl Future<Output = Result<u32, H::Error>> + Send {
        self.0.call(what, call, esp)
    }
}

/// The cluster table's arguments: the lights' record and name, the element
/// 0 and retail's count.
const TABLE: cluster::Table = cluster::Table { out: CLUSTERS, name: CLUSTERS_NAME, element: 0, count: cluster::LIST_COUNT };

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
    let entry = h.entry_esp();
    let slot = entry.wrapping_sub(4);
    let globals = h.mem(|m| game_state::allocate_record(m, GLOBALS_SIZE, slot))?;
    h.mem(|m| {
        m.set_u32(GLOBALS, globals)?;
        m.set_u8(globals.wrapping_add(GLOBALS_ON), 1)
    })?;
    if array == 0 {
        // `0x163ba0`'s `eax`: the checksum it left in the register.
        return h.mem(|m| m.u32(GAME_STATE_CRC.base));
    }
    let frame = cluster::Frame::at(entry.wrapping_sub(CLUSTERS_ENTRY_BELOW));
    h.mem(|m| frame.enter(m, CLUSTERS_RETURN, &TABLE))?;
    cluster::partition_new(&mut Clusters(h), frame, TABLE).await
}
