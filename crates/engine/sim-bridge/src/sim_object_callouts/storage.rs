//! The ABI around `sim_objects::object_storage`'s plan for `b67c0`
//! (docs/engine/sim-objects/object-update.md, "Object storage"): the stack
//! words and registers retail's calls carry, and the guest calls kept for
//! what the plan has no form for. The plan owns what is made, in what order
//! and how large; this owns where retail's frame keeps it.
//!
//! | Plan operation | Retail's call | ESP at the callee |
//! |---|---|---|
//! | `initialise` | `1088e0` (`object_types_initialize`), `bffa0` (`lights_initialize`) | `E - 0x10`: `b67c0`'s `push ecx`, `esi`, `edi` and the return address |
//! | `callback` | `call eax` in the loop of `d4830` (`widgets_initialize`), `eax` the target, `esi` the row, `edi` the rows left | `E - 0x1c`: `d4830`'s return address, `esi`, `edi` below that |
//! | `array`, another allocator | `16b570` (`data_new`), `eax` the count, `edi` the allocator, stack: name, element, 0 | `E - 0x1c`: `b67c0`'s frame, as the objects array's call makes it; the state arrays' `d4830` frame is `0xc` deeper, which only dead stack sees |
//! | `take` | `163ba0` (`crc_checksum_buffer`) inline: the size in the `push ecx` slot, `E-4` | none |
//! | `cluster` | `1cabc0` (`cluster_partition_new`)`(out, name, element)` at `E - 0x1c`; its calls `0x114` below that ([`cluster::Frame`]) | [`cluster::partition_new`] |

use std::future::Future;

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::game_state::cluster;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::{global, points};
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::limits::ObjectLimits;
use sim_objects::object_storage::{self, Array, Callback, Initialiser, Operations, Storage, native};

use super::Host;
use crate::callouts::failed;

/// `b67c0`'s frame below `E`: `ecx`, `esi`, `edi`. The word at `E-4` is
/// the size the inline takes feed the checksum.
const FRAME: u32 = 0xc;
/// `d4830`'s callbacks start `E - STATE_FRAME - 4` down: `b67c0`'s frame,
/// `d4830`'s return address, its `esi` and `edi`.
const STATE_FRAME: u32 = FRAME + 4 + 8;
/// `1cabc0`'s entry `ESP` is `E - CLUSTERS_ENTRY` (its three arguments and
/// return address below `b67c0`'s frame).
pub(super) const CLUSTERS_ENTRY: u32 = 0x1c;
/// The return addresses `b67c0`'s two `1cabc0` calls leave.
const CLUSTERS_RETURNS: [u32; 2] = [0x000b_68a5, 0x000b_68b6];
/// What a failed `1cabc0` is named.
const CLUSTERS_LABEL: &str = "objects initialize 1cabc0";

const DATA_NEW: u32 = points::DATA_NEW.base;

/// Every fixed guest function the entry may call: the two initialisers,
/// `16b570` for another allocator, and the cluster table's `11c9c0`
/// (`csnzprintf`) and `296270` (`reference_list_new`) for another
/// allocator or an unmodelled format. The callbacks of `d4830`'s table that
/// the plan has no form for are called by the address the table holds.
pub const GUEST_CALLS: [u32; 5] = [
    Initialiser::Types.entry(),
    Initialiser::Lights.entry(),
    DATA_NEW,
    cluster::STRING_FORMAT,
    cluster::DATA_NEW_NAMED,
];

/// `b67c0` entered at `entry` with `ecx`: the `push ecx` slot holds it until
/// the first take overwrites it.
pub(super) async fn initialize(host: &mut Host, limits: &ObjectLimits, entry: u32, ecx: u32) -> Storage {
    host.write_u32(entry.wrapping_sub(4), ecx);
    object_storage::initialize(&mut Abi { host, entry }, limits).await
}

/// The plan's host over the entry's context.
struct Abi<'a> {
    host: &'a mut Host,
    /// `b67c0`'s entry `ESP`, `E`.
    entry: u32,
}

impl Operations for Abi<'_> {
    fn word(&self, at: u32) -> u32 {
        self.host.read_u32(at)
    }

    fn set_word(&mut self, at: u32, v: u32) {
        self.host.write_u32(at, v);
    }

    fn set_byte(&mut self, at: u32, v: u8) {
        self.host.write_u8(at, v);
    }

    async fn initialise(&mut self, which: Initialiser) {
        self.host.call(which.label(), GuestCall::new(which.entry()).reserve(FRAME)).await;
    }

    async fn callback(&mut self, row: Callback) {
        let c = GuestCall::new(row.target).eax(row.target).esi(row.row).edi(row.remaining).reserve(STATE_FRAME);
        self.host.call("objects initialize d4830 callback", c).await;
    }

    /// The game-state allocator's `data_new` is the plan's own; another
    /// allocator is called through `16b570`, as retail's `data_new` calls it.
    async fn array(&mut self, array: Array) -> u32 {
        let allocator = self.host.read_u32(global::GAME_STATE_ALLOCATOR.base);
        match native::array(self.host, array, allocator) {
            Some(made) => made,
            None => {
                let c = GuestCall::new(DATA_NEW).eax(array.count).edi(allocator).args([array.name, array.element, 0]).reserve(FRAME);
                self.host.call("objects initialize 16b570", c).await.eax
            }
        }
    }

    fn heap(&mut self, bytes: u32) -> u32 {
        native::heap(self.host, bytes)
    }

    fn take(&mut self, bytes: u32) -> u32 {
        native::record(self.host, bytes, self.entry.wrapping_sub(4))
    }

    async fn cluster(&mut self, which: usize, table: cluster::Table) -> u32 {
        let frame = cluster::Frame::at(self.entry.wrapping_sub(CLUSTERS_ENTRY));
        let entered = self.host.cx.write(|m| frame.enter(m, CLUSTERS_RETURNS[which], &table));
        entered.unwrap_or_else(|e| failed(CLUSTERS_LABEL, e.into()));
        cluster::partition_new(&mut Clusters { host: self.host, entry: self.entry }, frame, table)
            .await
            .unwrap_or_else(|e| failed(CLUSTERS_LABEL, e))
    }
}

/// The host as [`cluster::ClusterHost`]: guest memory, and the calls
/// `1cabc0` makes, with `ESP` where its frame puts it.
struct Clusters<'a> {
    host: &'a mut Host,
    entry: u32,
}

impl cluster::ClusterHost for Clusters<'_> {
    type Error = EntryError;

    fn mem<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> Result<T, EntryError> {
        Ok(self.host.cx.write(f)?)
    }

    fn call(&mut self, what: &'static str, call: GuestCall, esp: u32) -> impl Future<Output = Result<u32, EntryError>> + Send {
        let c = call.reserve(self.entry.wrapping_sub(esp));
        let cx = self.host.cx.clone();
        async move { Ok(cx.call_as(what, c).await?.eax) }
    }
}
