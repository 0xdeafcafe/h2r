//! The object pool's storage, sized from [`ObjectLimits`]: `b67c0`
//! (`objects_initialize`) and the objects' half of `1cabc0` (the cluster
//! tables) as a plan and a driver over [`Operations`]
//! (docs/engine/sim-objects/object-update.md, "Object storage").
//!
//! The plan is what retail does and in what order: the subsystem arrays
//! `d4830` and its three table callbacks make ([`STATE_ARRAYS`]), the two
//! initialisers with no Rust form ([`Initialiser`]), the pool's arena
//! ([`arena_bytes`], one size function for the room check and every take),
//! its stores and its clears. The host ([`Operations`]) owns the ABI around
//! it: the stack words and registers retail passes, the guest calls kept for
//! an allocator or a name format the module does not model, and the order
//! those fallbacks are made in. [`native`] is the part every host shares,
//! what retail's callees write over the game-state block
//! ([`guest_layout::game_state`]: the allocator, the pool, the size checksum
//! with its first-use table), and the cluster tables are [`cluster::partition_new`] over a [`cluster::Table`]: the block's image is
//! retail's.
//!
//! A raised pool differs in four numbers (the array's count, the heap's
//! bytes and the two cluster reference arrays' counts) and takes its visit
//! marks from the block after everything else ([`Storage::marks`]). The
//! handle table is sized by [`ObjectLimits::names`] alone. Limits past
//! retail's are refused, a gap logged once, and everything stays at retail's
//! size, when the block's free bytes cannot hold them ([`arena_bytes`]) or a
//! raised pool's marks would not install ([`marks::check`]).
//!
//! | Step | Retail | Plan |
//! |---|---|---|
//! | the object state | `call d4830`: `0x354` bytes from `[510c2c]`'s slot 0, `16b5f0` (name `45324c`, `0x40` of `0xc`), flag 4, `[4e0320]` | [`OBJECT_STATE`] through [`Operations::array`] |
//! | the subsystems' arrays | `d4830`'s loop over the three rows at `4674a0`, stride `0x38`: `call [row]` when set (`115d10`, `116a10`, `c3a40`: the same allocate, `16b5f0` and store at another size) | [`STATE_ARRAYS`] through [`Operations::array`]; [`Operations::callback`] for any other word |
//! | the types, the lights | `call 1088e0`, `call bffa0` | [`Operations::initialise`] |
//! | the objects array | `data_new(name 45322c, 0xc, 0)`, `eax` `0x800` at `0xb67e1`, `edi` `[510c2c]` | [`Operations::array`] |
//! | the body heap | `game_state_pool_new(name 453224)`, `eax` `0x100000` at `0xb67f5` | [`Operations::heap`] |
//! | the phase state | `0x84` bytes bumped inline, cleared, at `[4de2f4]`; `[4de2f0]` byte 0 | [`Operations::take`] |
//! | the marks' words | `0x802` dwords from `0x4de2f8` cleared | none |
//! | the handle table | `0xa00` bytes (640 names) bumped inline, at `[4de2d0]` | [`Operations::take`] of [`handle_table_bytes`] |
//! | the cluster tables | `1cabc0(4de2e0, 453210, 14)`, `1cabc0(4de2d4, 4531f8, 14)`: `0x800` bytes of heads, then two data arrays | [`cluster_tables`] through [`Operations::cluster`] (`guest_layout::game_state::cluster`) |
//!
//! `1cabc0`'s `mov ebx, 0x800` (`0x1cabdb`) sizes both its heads block and
//! its reference arrays. The heads are one word per structure cluster
//! (`bb430` indexes them by cluster; the lights' table, from the same
//! function, has `0x200` heads that `0xc0040` sets to none), so the block
//! stays `0x800` bytes; the two arrays take the pool's slot count.

use std::future::Future;

use guest_layout::game_state::{self, cluster};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::{global, points};

use crate::damage::guest::GuestMem;
use crate::limits::ObjectLimits;
use crate::marks::{self, Marks};

#[cfg(test)]
mod tests;

/// The game-state block's size (`0x123b30` carves `0x3fe000` bytes).
pub const GAME_STATE_SIZE: u32 = 0x003f_e000;

/// The initialisers that have no Rust form: each a guest function with its
/// own callees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Initialiser {
    /// `1088e0`: the object types' list and their `+0x10` callbacks.
    Types,
    /// `bffa0`: the lights.
    Lights,
}

impl Initialiser {
    /// The guest function.
    pub const fn entry(self) -> u32 {
        match self {
            Initialiser::Types => points::OBJECT_TYPES_INITIALIZE.base,
            Initialiser::Lights => points::LIGHTS_INITIALIZE.base,
        }
    }

    /// What a host names the call.
    pub const fn label(self) -> &'static str {
        match self {
            Initialiser::Types => "objects initialize 1088e0",
            Initialiser::Lights => "objects initialize bffa0",
        }
    }
}

/// A datum array's identity: what `data_new` (`16b570`) is given. Its flags
/// are 0 (no alignment).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Array {
    /// The `.rdata` name.
    pub name: u32,
    pub count: u32,
    pub element: u32,
}

impl Array {
    /// The bytes the game-state allocator (`0x124700`) takes for it.
    pub fn bytes(&self) -> u32 {
        game_state::data_new_bytes(self.count as i32, self.element as i32, 0)
    }
}

/// A subsystem's array made at initialisation: retail's `<subsystem>_new`
/// allocates it, runs `16b5f0`, sets flag 4 and stores it at `global`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateArray {
    /// The function, as the table at [`STATE_TABLE`] names it.
    pub entry: u32,
    pub array: Array,
    /// Where the array's pointer is kept, null when the allocator answered none.
    pub global: u32,
}

/// The object state (`d4830`'s own array).
pub const OBJECT_STATE: StateArray = StateArray {
    entry: points::OBJECT_STATE_NEW.base,
    array: Array { name: 0x0045_324c, count: 0x40, element: 0xc },
    global: 0x004e_0320,
};

/// The three subsystems the table at [`STATE_TABLE`] names, each what
/// `d4830`'s loop calls: `115d10`, `116a10` and `c3a40`. Their sizes are
/// `allocation_size(count, element, 0)`: `0x2120`, `0x9310` and `0x4454`.
pub const STATE_ARRAYS: [StateArray; 3] = [
    StateArray { entry: 0x0011_5d10, array: Array { name: 0x0045_32f0, count: 0xc, element: 0x2bc }, global: 0x004e_0334 },
    StateArray { entry: 0x0011_6a10, array: Array { name: 0x0045_32f8, count: 8, element: 0x1258 }, global: 0x004e_0338 },
    StateArray { entry: 0x000c_3a40, array: Array { name: 0x0045_3244, count: 0x40, element: 0x110 }, global: 0x004e_031c },
];

/// `d4830`'s table: [`STATE_ROWS`] rows of [`STATE_STRIDE`] bytes whose first
/// word is the function to call.
pub const STATE_TABLE: u32 = 0x0046_74a0;
pub const STATE_ROWS: u32 = 3;
pub const STATE_STRIDE: u32 = 0x38;

/// A table row's function that has no Rust form, for [`Operations::callback`]:
/// retail's `call eax` with `esi` the row and `edi` the rows left (this one's
/// included).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Callback {
    pub target: u32,
    pub row: u32,
    pub remaining: u32,
}

/// What the plan asks of the host: the guest and its stack, which the plan
/// does not model. Every memory access is through the host's words, which
/// fault by panicking as the guest's would.
pub trait Operations {
    fn word(&self, at: u32) -> u32;
    fn set_word(&mut self, at: u32, v: u32);
    fn set_byte(&mut self, at: u32, v: u8);

    /// The guest `1088e0` or `bffa0`.
    fn initialise(&mut self, which: Initialiser) -> impl Future<Output = ()> + Send;
    /// A table row's function the plan has no form for.
    fn callback(&mut self, row: Callback) -> impl Future<Output = ()> + Send;
    /// The datum array: [`native::array`] over the game-state allocator, the
    /// guest's `data_new` for another. Its address, 0 when the allocator
    /// answered none.
    fn array(&mut self, array: Array) -> impl Future<Output = u32> + Send;
    /// The body heap's pool, `bytes` large ([`native::heap`]).
    fn heap(&mut self, bytes: u32) -> u32;
    /// `bytes` taken inline ([`native::record`]), their size left in the
    /// entry's `push ecx` slot (`E-4`); where they start.
    fn take(&mut self, bytes: u32) -> u32;
    /// `1cabc0`, the `which`th call of `b67c0`'s two:
    /// [`cluster::partition_new`] on the frame that call makes.
    fn cluster(&mut self, which: usize, table: cluster::Table) -> impl Future<Output = u32> + Send;
}

/// The names retail passes (`.rdata`).
const ARRAY_NAME: u32 = 0x0045_322c;
const HEAP_NAME: u32 = 0x0045_3224;
const COLLIDEABLE_NAME: u32 = 0x0045_3210;
pub const OTHER_NAME: u32 = 0x0045_31f8;
/// The array's element.
const HEADER_BYTES: u32 = 0xc;
/// The phase state, of fixed size.
const PHASE_BYTES: u32 = 0x84;

/// Why limits past retail's were refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The game-state block's free bytes (`size - used - top`) are fewer
    /// than the storage takes.
    NoRoom { needed: u32, free: i64 },
    /// The marks at the block's cursor would not install.
    Marks(marks::Refusal),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoRoom { needed, free } => {
                write!(f, "the game-state block has {free:#x} bytes free and the objects take {needed:#x}")
            }
            Refusal::Marks(r) => write!(f, "its marks would not install ({r:?})"),
        }
    }
}

/// What [`initialize`] made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Storage {
    /// Retail's `eax`: the last `296270`'s.
    pub eax: u32,
    /// The limits the pool has: the ones asked for, or retail's after a
    /// refusal.
    pub limits: ObjectLimits,
    /// A raised pool's marks, cleared, for the entry to install; none at
    /// retail's size.
    pub marks: Option<Marks>,
}

/// The objects array at `limits`.
pub fn objects_array(limits: &ObjectLimits) -> Array {
    Array { name: ARRAY_NAME, count: limits.slots, element: HEADER_BYTES }
}

/// The pool's heap, as `game_state_pool_new` takes it: `bytes + 0x53`
/// rounded down to a word.
pub fn heap_bytes(limits: &ObjectLimits) -> u32 {
    limits.heap_bytes.wrapping_add(0x53) & !3
}

/// The two cluster tables `b67c0` has `1cabc0` make at `limits`, in
/// retail's order: the collideable list's and the other's. Both lists of
/// each take the pool's slot count.
pub fn cluster_tables(limits: &ObjectLimits) -> [cluster::Table; 2] {
    let table = |out: u32, name: u32| cluster::Table { out, name, element: cluster::CLUSTER_ELEMENT, count: limits.slots };
    [table(global::OBJECT_CLUSTERS_COLLIDEABLE.base, COLLIDEABLE_NAME), table(global::OBJECT_CLUSTERS_OTHER.base, OTHER_NAME)]
}

/// One cluster table's bytes: its heads and its two lists.
fn table_bytes(table: &cluster::Table) -> u32 {
    cluster::HEADS_BYTES + cluster::List::BOTH.iter().map(|list| game_state::named_array_bytes(table.count as i32, list.element(table) as i32)).sum::<u32>()
}

/// The handle table: one handle per object name.
pub fn handle_table_bytes(limits: &ObjectLimits) -> u32 {
    4 * limits.names
}

/// What a raised pool takes beyond retail's slots: the visit marks.
fn marks_bytes(limits: &ObjectLimits) -> u32 {
    if limits.slots > ObjectLimits::RETAIL.slots { 4 * limits.slots } else { 0 }
}

/// The game-state bytes the pool takes at `limits`, from the objects array
/// on: the array, the heap, the phase state, the handle table, two cluster
/// tables, and, past retail's slots, the marks.
pub fn arena_bytes(limits: &ObjectLimits) -> u32 {
    objects_array(limits).bytes()
        + heap_bytes(limits)
        + PHASE_BYTES
        + handle_table_bytes(limits)
        + cluster_tables(limits).iter().map(table_bytes).sum::<u32>()
        + marks_bytes(limits)
}

/// The marks a raised pool would take, at the block's cursor once the
/// rest of the pool is laid out.
fn raised_marks<H: Operations>(h: &H, limits: &ObjectLimits) -> Marks {
    let used = h.word(global::GAME_STATE_USED.base);
    let base = h.word(global::GAME_STATE_BASE.base);
    let at = base.wrapping_add(used).wrapping_add(arena_bytes(limits) - marks_bytes(limits));
    Marks::sized(at, limits)
}

/// Whether the game-state block holds the storage at `limits`, read before
/// the array is made (after the initialisers' own takes).
pub fn check_room<H: Operations>(h: &H, limits: &ObjectLimits) -> Result<(), Refusal> {
    let used = h.word(global::GAME_STATE_USED.base);
    let top = h.word(global::GAME_STATE_TOP.base);
    let free = i64::from(GAME_STATE_SIZE) - i64::from(used) - i64::from(top);
    let needed = arena_bytes(limits);
    if i64::from(needed) > free {
        return Err(Refusal::NoRoom { needed, free });
    }
    if marks_bytes(limits) == 0 {
        return Ok(());
    }
    marks::check(&raised_marks(h, limits)).map_err(Refusal::Marks)
}

/// `d4830 ()`: the object state, then each row of the table, `call [row]`
/// when set. A row that is one of [`STATE_ARRAYS`] is made as retail's own
/// function makes it; any other is the host's.
async fn states<H: Operations>(h: &mut H) {
    make(h, &OBJECT_STATE).await;
    for row in 0..STATE_ROWS {
        let at = STATE_TABLE + STATE_STRIDE * row;
        let target = h.word(at);
        if target == 0 {
            continue;
        }
        match STATE_ARRAYS.iter().find(|s| s.entry == target) {
            Some(state) => make(h, state).await,
            None => h.callback(Callback { target, row: at, remaining: STATE_ROWS - row }).await,
        }
    }
}

/// A subsystem's array, kept where retail keeps it even when none was made.
async fn make<H: Operations>(h: &mut H, state: &StateArray) {
    let array = h.array(state.array).await;
    h.set_word(state.global, array);
}

/// `b67c0 ()`; `ret`, with the storage at `asked`.
pub async fn initialize<H: Operations>(h: &mut H, asked: &ObjectLimits) -> Storage {
    states(h).await;
    h.initialise(Initialiser::Types).await;
    h.initialise(Initialiser::Lights).await;
    let mut limits = *asked;
    if limits != ObjectLimits::RETAIL
        && let Err(why) = check_room(h, &limits)
    {
        logging::gap!((), "objects initialize b67c0: {why}; the game keeps 2,048 objects in 1 MiB and 640 object names");
        limits = ObjectLimits::RETAIL;
    }
    let array = h.array(objects_array(&limits)).await;
    h.set_word(global::OBJECTS.base, array);
    let heap = h.heap(limits.heap_bytes);
    h.set_word(global::OBJECT_HEAP.base, heap);
    let phase = h.take(PHASE_BYTES);
    h.set_byte(global::OBJECT_PHASE_BYTE.base, 0);
    clear(h, phase, PHASE_BYTES / 4);
    // `rep stosd` of `0x802` dwords: the in-use byte's word, the
    // generation and retail's 2,048 marks.
    clear(h, Marks::RETAIL.active, 0x802);
    h.set_word(global::OBJECT_PHASE_STATE.base, phase);
    let handles = h.take(handle_table_bytes(&limits));
    h.set_word(global::OBJECT_HANDLE_TABLE.base, handles);
    let mut eax = 0;
    for (which, table) in cluster_tables(&limits).into_iter().enumerate() {
        eax = h.cluster(which, table).await;
    }
    let raised = (marks_bytes(&limits) != 0).then(|| {
        let base = h.take(marks_bytes(&limits));
        clear(h, base, limits.slots);
        Marks::sized(base, &limits)
    });
    Storage { eax, limits, marks: raised }
}

fn clear<H: Operations>(h: &mut H, at: u32, dwords: u32) {
    for k in 0..dwords {
        h.set_word(at.wrapping_add(4 * k), 0);
    }
}

/// What retail's callees write over the game-state block, over a host's
/// memory: [`guest_layout::game_state`] with the host's faults. The ones that
/// answer `None` met an allocator or a format the module does not model and
/// wrote nothing: the host calls the guest function instead.
pub mod native {
    use super::*;

    /// `16b570 (count: eax, allocator: edi; name, element, 0)`, or `None`
    /// when `allocator`'s slot 0 is not the game-state allocator.
    pub fn array<H: GuestMem>(h: &mut H, array: Array, allocator: u32) -> Option<u32> {
        run(h, |m| game_state::data_new(m, array.count as i32, allocator, array.name, array.element as i32, 0))
    }

    /// `game_state_pool_new (eax: bytes, name 453224)`.
    pub fn heap<H: GuestMem>(h: &mut H, bytes: u32) -> u32 {
        run(h, |m| game_state::pool_new(m, bytes, HEAP_NAME))
    }

    /// An inline take (`163ba0`'s caller in `b67c0`):
    /// [`game_state::allocate_record`], the size left at `slot`, the caller's
    /// stack word, as retail leaves it.
    pub fn record<H: GuestMem>(h: &mut H, bytes: u32, slot: u32) -> u32 {
        run(h, |m| game_state::allocate_record(m, bytes, slot))
    }

    /// Runs a [`guest_layout::game_state`] function over the host. The host
    /// panics on a bad access, so a fault here is the guest's own and stops
    /// the same way.
    fn run<H: GuestMem, T>(h: &mut H, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> T {
        f(&mut GuestBytes(h)).unwrap_or_else(|fault| panic!("objects initialize b67c0: {fault:?}"))
    }
}

/// Guest memory as the fallible byte view [`guest_layout::game_state`] and
/// the datum arrays take, over a host whose accesses are word-sized and
/// fault by panicking. Runs of 4, 2 and 1 bytes go through the host's own
/// word accessors.
pub struct GuestBytes<'a, H: GuestMem>(pub &'a mut H);

impl<H: GuestMem> GuestMemory for GuestBytes<'_, H> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let mut at = addr;
        let mut chunks = buf.chunks_exact_mut(4);
        for chunk in &mut chunks {
            chunk.copy_from_slice(&self.0.read_u32(at).to_le_bytes());
            at = at.wrapping_add(4);
        }
        for byte in chunks.into_remainder() {
            *byte = self.0.read_u8(at);
            at = at.wrapping_add(1);
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        let mut at = addr;
        let mut chunks = data.chunks_exact(4);
        for chunk in &mut chunks {
            self.0.write_u32(at, u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            at = at.wrapping_add(4);
        }
        for byte in chunks.remainder() {
            self.0.write_u8(at, *byte);
            at = at.wrapping_add(1);
        }
        Ok(())
    }
}
