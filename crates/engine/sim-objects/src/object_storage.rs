//! The object pool's storage, sized from [`ObjectLimits`]: `b67c0`
//! (`objects_initialize`) and the objects' half of `1cabc0` (the cluster
//! tables) as one kernel over a [`Callout`] host
//! (docs/engine/sim-objects/object-update.md, "Object storage").
//!
//! At [`ObjectLimits::RETAIL`] the kernel makes retail's calls with
//! retail's registers and arguments, and its inline bumps of the
//! game-state block write what retail's do, so the block's image is
//! retail's. A raised pool differs in four numbers (the array's count, the
//! heap's bytes and the two cluster reference arrays' counts) and takes its
//! visit marks from the block after everything else ([`Storage::marks`]).
//! It is refused, a gap logged once, and the pool stays at retail's size,
//! when the block's free bytes cannot hold it ([`arena_bytes`]) or its
//! marks would not install ([`marks::check`]).
//!
//! | Step | Retail | Guest call |
//! |---|---|---|
//! | the object state, the types, the lights | `call d4830`, `1088e0`, `bffa0` | each |
//! | the objects array | `data_new(name 45322c, 0xc, 0)`, `eax` `0x800` at `0xb67e1`, `edi` `[510c2c]` | `16b570` |
//! | the body heap | `game_state_pool_new(name 453224)`, `eax` `0x100000` at `0xb67f5` | `123dd0` |
//! | the phase state | `0x84` bytes bumped inline, cleared, at `[4de2f4]`; `[4de2f0]` byte 0 | `163ba0` (the size) |
//! | the marks' words | `0x802` dwords from `0x4de2f8` cleared | none |
//! | the handle table | `0xa00` bytes bumped inline, at `[4de2d0]` | `163ba0` |
//! | the cluster tables | `1cabc0(4de2e0, 453210, 14)`, `1cabc0(4de2d4, 4531f8, 14)`: `0x800` bytes of heads, then two data arrays of `0x800` | `163ba0`, `11c9c0`, `296270`, `11c9c0`, `296270` each |
//!
//! `1cabc0`'s `mov ebx, 0x800` (`0x1cabdb`) sizes both its heads block and
//! its reference arrays. The heads are one word per structure cluster
//! (`bb430` indexes them by cluster; the lights' table, from the same
//! function, has `0x200` heads that `0xc0040` sets to none), so the block
//! stays `0x800` bytes; the two arrays take the pool's slot count.

use guest_layout::entry::GuestCall;
use guest_layout::{global, points};

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::limits::ObjectLimits;
use crate::marks::{self, Marks};

/// `b67c0`'s frame below `E`: `ecx`, `esi`, `edi`. The word at `E-4` is
/// the size the inline bumps feed the CRC.
pub const FRAME: u32 = 0xc;
/// `1cabc0`'s entry `ESP` is `E - CLUSTERS_ENTRY` (its three arguments
/// and return address below `b67c0`'s frame); its calls are made at
/// `E - CLUSTERS_FRAME` (`sub esp, 104`, `ebx`, `ebp`, `esi`, `edi`).
pub const CLUSTERS_ENTRY: u32 = 0x1c;
pub const CLUSTERS_FRAME: u32 = 0x130;

/// The guest callees.
pub const OBJECT_STATE_NEW: u32 = points::OBJECT_STATE_NEW.base;
pub const OBJECT_TYPES_INITIALIZE: u32 = points::OBJECT_TYPES_INITIALIZE.base;
pub const LIGHTS_INITIALIZE: u32 = points::LIGHTS_INITIALIZE.base;
pub const DATA_NEW: u32 = points::DATA_NEW.base;
pub const POOL_NEW: u32 = points::GAME_STATE_POOL_NEW.base;
pub const SIZE_CRC: u32 = points::GAME_STATE_SIZE_CRC.base;
pub const STRING_FORMAT: u32 = points::STRING_FORMAT.base;
pub const DATA_NEW_NAMED: u32 = points::DATA_NEW_NAMED.base;
/// Every fixed guest function [`initialize`] calls.
pub const GUEST_CALLS: [u32; 8] =
    [OBJECT_STATE_NEW, OBJECT_TYPES_INITIALIZE, LIGHTS_INITIALIZE, DATA_NEW, POOL_NEW, SIZE_CRC, STRING_FORMAT, DATA_NEW_NAMED];

/// The game-state block's size (`0x123b30` carves `0x3fe000` bytes).
pub const GAME_STATE_SIZE: u32 = 0x003f_e000;

/// The names and formats retail passes (`.rdata`).
const ARRAY_NAME: u32 = 0x0045_322c;
const HEAP_NAME: u32 = 0x0045_3224;
const COLLIDEABLE_NAME: u32 = 0x0045_3210;
const OTHER_NAME: u32 = 0x0045_31f8;
/// `"cluster %s"` and `"%s cluster"`.
const CLUSTER_FORMAT: u32 = 0x0045_592c;
const REFERENCE_FORMAT: u32 = 0x0045_5920;
/// The array's element, the cluster table's element argument.
const HEADER_BYTES: u32 = 0xc;
const CLUSTER_ELEMENT: u32 = 0x14;
/// Fixed-size pieces: the phase state, the handle table and the cluster
/// heads.
const PHASE_BYTES: u32 = 0x84;
const HANDLE_TABLE_BYTES: u32 = 0xa00;
const CLUSTER_HEADS_BYTES: u32 = 0x800;
/// `11c9c0`'s capacity, `edi`.
const FORMAT_CAPACITY: u32 = 0x100;
/// The return addresses `b67c0`'s two `1cabc0` calls leave.
const CLUSTERS_RETURNS: [u32; 2] = [0x000b_68a5, 0x000b_68b6];

/// Why a raised pool stays at retail's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The game-state block's free bytes (`size - used - top`) are fewer
    /// than the pool takes.
    NoRoom { needed: u32, free: i64 },
    /// The marks at the block's cursor would not install.
    Marks(marks::Refusal),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoRoom { needed, free } => {
                write!(f, "the game-state block has {free:#x} bytes free and the pool takes {needed:#x}")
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

fn align4(v: u32) -> u32 {
    v.wrapping_add(3) & !3
}

/// The bytes `data_new` (`16b570`) asks the game-state allocator for:
/// the elements, the bitmap, `1 << flags` and its `0x4b`-byte header,
/// which the allocator (`0x124700`) rounds to a word.
pub fn data_new_bytes(count: u32, element: u32, flags: u32) -> u32 {
    let bitmap = 4 * ((count + 0x1f) >> 5);
    align4(count * element + bitmap + (1 << flags) + 0x4b)
}

/// The bytes `296270` asks `data_new` for: its element is the argument
/// plus `0xc`, with flags 5 when that is `0x20`.
fn named_array_bytes(count: u32, element: u32) -> u32 {
    let element = element + 0xc;
    data_new_bytes(count, element, if element == 0x20 { 5 } else { 0 })
}

/// The game-state bytes the pool takes at `limits`, from the objects
/// array on: the array, the heap (`game_state_pool_new` rounds `bytes +
/// 0x53` down to a word), the phase state, the handle table, two cluster
/// tables, and, past retail's slots, the marks.
pub fn arena_bytes(limits: &ObjectLimits) -> u32 {
    let clusters = CLUSTER_HEADS_BYTES + named_array_bytes(limits.slots, CLUSTER_ELEMENT) + named_array_bytes(limits.slots, 0);
    let marks = if limits.slots > ObjectLimits::RETAIL.slots { 4 * limits.slots } else { 0 };
    data_new_bytes(limits.slots, HEADER_BYTES, 0)
        + ((limits.heap_bytes + 0x53) & !3)
        + PHASE_BYTES
        + HANDLE_TABLE_BYTES
        + 2 * clusters
        + marks
}

/// The marks a raised pool would take, at the block's cursor once the
/// rest of the pool is laid out.
fn raised_marks<H: GuestMem>(h: &H, limits: &ObjectLimits) -> Marks {
    let used = h.read_u32(global::GAME_STATE_USED.base);
    let base = h.read_u32(global::GAME_STATE_BASE.base);
    let at = base.wrapping_add(used).wrapping_add(arena_bytes(limits) - 4 * limits.slots);
    Marks::sized(at, limits)
}

/// Whether the game-state block holds a pool at `limits`, read before the
/// array is made (after `bffa0`'s own takes).
pub fn check_room<H: GuestMem>(h: &H, limits: &ObjectLimits) -> Result<(), Refusal> {
    let used = h.read_u32(global::GAME_STATE_USED.base);
    let top = h.read_u32(global::GAME_STATE_TOP.base);
    let free = i64::from(GAME_STATE_SIZE) - i64::from(used) - i64::from(top);
    let needed = arena_bytes(limits);
    if i64::from(needed) > free {
        return Err(Refusal::NoRoom { needed, free });
    }
    marks::check(&raised_marks(h, limits)).map_err(Refusal::Marks)
}

/// `b67c0 ()`; `ret`, with the pool at `asked`. `ecx` is the entry's
/// (retail's `push ecx` slot at `E-4` holds it until the first size).
pub async fn initialize<H: Callout>(h: &mut H, asked: &ObjectLimits, entry: u32, ecx: u32) -> Storage {
    let at = |k: u32| entry.wrapping_sub(k);
    h.write_u32(at(4), ecx);
    for (target, what) in [
        (OBJECT_STATE_NEW, "objects initialize d4830"),
        (OBJECT_TYPES_INITIALIZE, "objects initialize 1088e0"),
        (LIGHTS_INITIALIZE, "objects initialize bffa0"),
    ] {
        h.call(what, GuestCall::new(target).reserve(FRAME)).await;
    }
    let mut limits = *asked;
    if limits != ObjectLimits::RETAIL
        && let Err(why) = check_room(h, &limits)
    {
        logging::gap!((), "objects initialize b67c0: {why}; the pool stays at 2,048 slots and a 1 MiB heap");
        limits = ObjectLimits::RETAIL;
    }
    let allocator = h.read_u32(global::GAME_STATE_ALLOCATOR.base);
    let c = GuestCall::new(DATA_NEW).eax(limits.slots).edi(allocator).args([ARRAY_NAME, HEADER_BYTES, 0]).reserve(FRAME);
    let array = h.call("objects initialize 16b570", c).await.eax;
    h.write_u32(global::OBJECTS.base, array);
    let c = GuestCall::new(POOL_NEW).eax(limits.heap_bytes).args([HEAP_NAME]).reserve(FRAME);
    let heap = h.call("objects initialize 123dd0", c).await.eax;
    h.write_u32(global::OBJECT_HEAP.base, heap);
    let phase = bump(h, PHASE_BYTES);
    h.write_u8(global::OBJECT_PHASE_BYTE.base, 0);
    size_crc(h, at(4), PHASE_BYTES, FRAME).await;
    for k in 0..PHASE_BYTES / 4 {
        h.write_u32(phase.wrapping_add(4 * k), 0);
    }
    // `rep stosd` of `0x802` dwords: the in-use byte's word, the
    // generation and retail's 2,048 marks.
    let words = Marks::RETAIL.active;
    for k in 0..0x802 {
        h.write_u32(words.wrapping_add(4 * k), 0);
    }
    h.write_u32(global::OBJECT_PHASE_STATE.base, phase);
    let handles = bump(h, HANDLE_TABLE_BYTES);
    size_crc(h, at(4), HANDLE_TABLE_BYTES, FRAME).await;
    h.write_u32(global::OBJECT_HANDLE_TABLE.base, handles);
    cluster_table(h, entry, 0, global::OBJECT_CLUSTERS_COLLIDEABLE.base, COLLIDEABLE_NAME, limits.slots).await;
    let eax = cluster_table(h, entry, 1, global::OBJECT_CLUSTERS_OTHER.base, OTHER_NAME, limits.slots).await;
    let raised = if limits.slots > ObjectLimits::RETAIL.slots {
        let bytes = 4 * limits.slots;
        let base = bump(h, bytes);
        size_crc(h, at(4), bytes, FRAME).await;
        for k in 0..limits.slots {
            h.write_u32(base.wrapping_add(4 * k), 0);
        }
        Some(Marks::sized(base, &limits))
    } else {
        None
    };
    Storage { eax, limits, marks: raised }
}

/// An inline bump of the game-state block: the block's address at the
/// cursor, the cursor moved on by `bytes`.
fn bump<H: GuestMem>(h: &mut H, bytes: u32) -> u32 {
    let base = h.read_u32(global::GAME_STATE_BASE.base);
    let used = h.read_u32(global::GAME_STATE_USED.base);
    h.write_u32(global::GAME_STATE_USED.base, used.wrapping_add(bytes));
    base.wrapping_add(used)
}

/// `163ba0 (eax: the word at `word`, edi 4; [4e608c])` over `bytes`, the
/// call `frame` bytes below `E`.
async fn size_crc<H: Callout>(h: &mut H, word: u32, bytes: u32, frame: u32) {
    h.write_u32(word, bytes);
    let c = GuestCall::new(SIZE_CRC).eax(word).edi(4).args([global::GAME_STATE_CRC.base]).reserve(frame);
    h.call("objects initialize 163ba0", c).await;
}

/// `1cabc0 (out, name, element 14)`; `ret c`, the `which`th call (0 the
/// collideable list), with `count` references each way: the heads block
/// at `[out]`, `"cluster <name>"` (`0x20`-byte elements) at `[out+4]`,
/// `"<name> cluster"` (`0xc`) at `[out+8]`. `eax` the last `296270`'s.
async fn cluster_table<H: Callout>(h: &mut H, entry: u32, which: usize, out: u32, name: u32, count: u32) -> u32 {
    let e1 = entry.wrapping_sub(CLUSTERS_ENTRY);
    h.write_u32(e1, CLUSTERS_RETURNS[which]);
    for (k, v) in [out, name, CLUSTER_ELEMENT].into_iter().enumerate() {
        h.write_u32(e1.wrapping_add(4 + 4 * k as u32), v);
    }
    let heads = bump(h, CLUSTER_HEADS_BYTES);
    size_crc(h, e1.wrapping_sub(0x104), CLUSTER_HEADS_BYTES, CLUSTERS_FRAME).await;
    h.write_u32(out, heads);
    let buffer = e1.wrapping_sub(0x100);
    let mut eax = 0;
    for (slot, format, element) in [(4, CLUSTER_FORMAT, CLUSTER_ELEMENT), (8, REFERENCE_FORMAT, 0)] {
        // `11c9c0`'s third word is `296270`'s argument, pushed first.
        let c = GuestCall::new(STRING_FORMAT).esi(buffer).edi(FORMAT_CAPACITY).args([format, name, element]).reserve(CLUSTERS_FRAME);
        let named = h.call("objects initialize 11c9c0", c).await.eax;
        let c = GuestCall::new(DATA_NEW_NAMED).eax(named).ebx(count).args([element]).reserve(CLUSTERS_FRAME);
        eax = h.call("objects initialize 296270", c).await.eax;
        h.write_u32(out.wrapping_add(slot), eax);
    }
    eax
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::guest::fake::Mem;
    use crate::lights::block_on;
    use guest_layout::entry::Regs;

    const ENTRY: u32 = 0x0007_0800;
    const BLOCK: u32 = 0x0100_0000;

    /// The allocator calls bump the block as retail's do; every other call
    /// answers a fixed word.
    struct Host {
        mem: Mem,
        calls: Vec<GuestCall>,
    }

    crate::damage::guest::fake::delegate_guest_mem!(Host, mem);

    impl Callout for Host {
        async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
            let eax = match c.target {
                DATA_NEW => {
                    let flags = c.args[2];
                    bump(self, data_new_bytes(c.eax.unwrap(), c.args[1], flags))
                }
                POOL_NEW => bump(self, (c.eax.unwrap() + 0x53) & !3),
                DATA_NEW_NAMED => {
                    let element = c.args[0] + 0xc;
                    bump(self, data_new_bytes(c.ebx.unwrap(), element, if element == 0x20 { 5 } else { 0 }))
                }
                STRING_FORMAT => c.esi.unwrap(),
                t => 0x5151_0000 | (t & 0xffff),
            };
            self.calls.push(c);
            Regs { eax, ..Regs::default() }
        }
    }

    fn host(used: u32, top: u32) -> Host {
        let mut mem = Mem::new();
        mem.write_u32(global::GAME_STATE_BASE.base, BLOCK);
        mem.write_u32(global::GAME_STATE_USED.base, used);
        mem.write_u32(global::GAME_STATE_TOP.base, top);
        mem.write_u32(global::GAME_STATE_ALLOCATOR.base, 0x0051_0000);
        Host { mem, calls: Vec::new() }
    }

    fn counts(h: &Host) -> (u32, u32, Vec<u32>) {
        let array = h.calls.iter().find(|c| c.target == DATA_NEW).unwrap().eax.unwrap();
        let heap = h.calls.iter().find(|c| c.target == POOL_NEW).unwrap().eax.unwrap();
        let refs = h.calls.iter().filter(|c| c.target == DATA_NEW_NAMED).map(|c| c.ebx.unwrap()).collect();
        (array, heap, refs)
    }

    #[test]
    fn retail_makes_retails_sizes_and_no_marks() {
        let mut h = host(0x2_0000, 0x1_4000);
        let s = block_on(initialize(&mut h, &ObjectLimits::RETAIL, ENTRY, 0));
        assert_eq!(s.marks, None);
        assert_eq!(s.limits, ObjectLimits::RETAIL);
        assert_eq!(counts(&h), (0x800, 0x10_0000, vec![0x800; 4]));
        assert_eq!(h.mem.read_u32(global::GAME_STATE_USED.base), 0x2_0000 + arena_bytes(&ObjectLimits::RETAIL));
        let targets: Vec<u32> = h.calls.iter().map(|c| c.target).collect();
        assert_eq!(
            targets,
            [
                OBJECT_STATE_NEW,
                OBJECT_TYPES_INITIALIZE,
                LIGHTS_INITIALIZE,
                DATA_NEW,
                POOL_NEW,
                SIZE_CRC,
                SIZE_CRC,
                SIZE_CRC,
                STRING_FORMAT,
                DATA_NEW_NAMED,
                STRING_FORMAT,
                DATA_NEW_NAMED,
                SIZE_CRC,
                STRING_FORMAT,
                DATA_NEW_NAMED,
                STRING_FORMAT,
                DATA_NEW_NAMED,
            ]
        );
        assert!(h.calls.iter().all(|c| [FRAME, CLUSTERS_FRAME].contains(&c.reserve)));
    }

    #[test]
    fn at_4096_slots_the_pool_doubles_and_takes_its_marks_from_the_block() {
        let limits = ObjectLimits::scaled(0x1000, 0x20_0000);
        let used = 0x2_0000;
        let mut h = host(used, 0x1_4000);
        let s = block_on(initialize(&mut h, &limits, ENTRY, 0));
        assert_eq!(s.limits, limits);
        assert_eq!(counts(&h), (0x1000, 0x20_0000, vec![0x1000; 4]), "header max, heap bytes, reference arrays");
        let m = s.marks.expect("a raised pool's marks");
        let end = used + arena_bytes(&limits);
        assert_eq!(m.base, BLOCK + end - 4 * 0x1000, "the marks are the block's last take");
        assert_eq!((m.slots, m.active, m.generation), (0x1000, Marks::RETAIL.active, Marks::RETAIL.generation));
        assert_eq!(marks::check(&m), Ok(()));
        assert_eq!(h.mem.read_u32(global::GAME_STATE_USED.base), end);
        assert_eq!(h.mem.read_u32(m.base + 4 * 0xfff), 0, "cleared");
        // The heads stay one word per cluster.
        let heads = h.mem.read_u32(global::OBJECT_CLUSTERS_COLLIDEABLE.base);
        let refs = h.mem.read_u32(global::OBJECT_CLUSTERS_COLLIDEABLE.base + 4);
        assert_eq!(refs - heads, CLUSTER_HEADS_BYTES);
    }

    #[test]
    fn a_block_without_room_keeps_retails_pool() {
        let limits = ObjectLimits::scaled(0x1000, 0x20_0000);
        // Room for retail's pool, not for the raised one.
        let used = GAME_STATE_SIZE - 0x1_4000 - arena_bytes(&ObjectLimits::RETAIL) - 0x100;
        let mut h = host(used, 0x1_4000);
        assert!(matches!(check_room(&h, &limits), Err(Refusal::NoRoom { .. })));
        // The fallback is a gap, carried on from.
        let s = logging::gap::carry_on(|| block_on(initialize(&mut h, &limits, ENTRY, 0)));
        assert_eq!((s.limits, s.marks), (ObjectLimits::RETAIL, None));
        assert_eq!(counts(&h), (0x800, 0x10_0000, vec![0x800; 4]));
    }

    #[test]
    fn a_pool_past_the_handle_index_is_refused() {
        let h = host(0x2_0000, 0x1_4000);
        let limits = ObjectLimits::scaled(0x8000, 0x10_0000);
        assert!(matches!(check_room(&h, &limits), Err(Refusal::NoRoom { .. })), "0x8000 slots and 1 MiB do not fit");
        let small = ObjectLimits::scaled(0x8000, 0x1000);
        assert!(matches!(check_room(&h, &small), Err(Refusal::Marks(marks::Refusal::TooManySlots(0x8000)))));
    }
}
