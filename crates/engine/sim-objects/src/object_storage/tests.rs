//! The plan over a fake host: the stack words are fixed addresses, the natives are the real
//! [`native`] and [`cluster`] ones over a block of guest memory, and a fallback the host would make
//! in the guest is recorded and answered by a bump of the same size. The ABI around them (the
//! registers, the frames, the guest calls) is the bridge's
//! (`sim_bridge::sim_object_callouts::storage`) and its differential against `b67c0`.

use super::*;
use crate::damage::guest::fake::{Mem, delegate_guest_mem};
use crate::lights::block_on;
use guest_layout::datum::layout::{FLAGS, MAXIMUM_COUNT};
use guest_layout::entry::GuestCall;
use guest_layout::memory::{GuestMemory, MemFault};

const BLOCK: u32 = 0x0100_0000;
const ALLOCATOR: u32 = 0x0051_0000;
const VTABLE: u32 = 0x0045_3498;
/// The `push ecx` slot the inline takes leave their sizes at.
const WORD: u32 = 0x0007_07fc;
/// The entry `ESP` of the `which`th `1cabc0`.
const FRAMES: [u32; 2] = [0x0007_0400, 0x0007_0200];

/// What the plan asked of the guest.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Call {
    Initialise(Initialiser),
    Callback(Callback),
    Array(Array),
    /// A guest call the cluster table made: its target and `eax` or `esi`, the name or the buffer.
    Cluster(u32),
}

struct Host {
    mem: Mem,
    calls: Vec<Call>,
}

delegate_guest_mem!(Host, mem);

impl Host {
    /// The block's cursor taken on by `bytes`, as the guest allocators the fallbacks stand for.
    fn bump(&mut self, bytes: u32) -> u32 {
        let base = self.mem.read_u32(global::GAME_STATE_BASE.base);
        let used = self.mem.read_u32(global::GAME_STATE_USED.base);
        self.mem.write_u32(global::GAME_STATE_USED.base, used.wrapping_add(bytes));
        base.wrapping_add(used)
    }
}

/// The cluster table's host: guest memory, and the guest calls recorded and answered.
struct Clusters<'a>(&'a mut Host);

impl cluster::ClusterHost for Clusters<'_> {
    type Error = MemFault;

    fn mem<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> Result<T, MemFault> {
        f(&mut GuestBytes(&mut self.0.mem))
    }

    async fn call(&mut self, _: &'static str, call: GuestCall, _: u32) -> Result<u32, MemFault> {
        self.0.calls.push(Call::Cluster(call.target));
        Ok(match call.target {
            cluster::STRING_FORMAT => call.esi.expect("the buffer"),
            _ => self.0.bump(game_state::named_array_bytes(call.ebx.expect("the count") as i32, call.args[0] as i32)),
        })
    }
}

impl Operations for Host {
    fn word(&self, at: u32) -> u32 {
        self.mem.read_u32(at)
    }
    fn set_word(&mut self, at: u32, v: u32) {
        self.mem.write_u32(at, v);
    }
    fn set_byte(&mut self, at: u32, v: u8) {
        self.mem.write_u8(at, v);
    }
    async fn initialise(&mut self, which: Initialiser) {
        self.calls.push(Call::Initialise(which));
    }
    async fn callback(&mut self, row: Callback) {
        self.calls.push(Call::Callback(row));
    }
    async fn array(&mut self, array: Array) -> u32 {
        let allocator = self.mem.read_u32(global::GAME_STATE_ALLOCATOR.base);
        match native::array(self, array, allocator) {
            Some(made) => made,
            None => {
                self.calls.push(Call::Array(array));
                self.bump(array.bytes())
            }
        }
    }
    fn heap(&mut self, bytes: u32) -> u32 {
        native::heap(self, bytes)
    }
    fn take(&mut self, bytes: u32) -> u32 {
        native::record(self, bytes, WORD)
    }
    async fn cluster(&mut self, which: usize, table: cluster::Table) -> u32 {
        cluster::partition_new(&mut Clusters(self), cluster::Frame::at(FRAMES[which]), table).await.expect("the fake faults nowhere")
    }
}

fn host(used: u32, top: u32) -> Host {
    let mut mem = Mem::new();
    mem.write_u32(global::GAME_STATE_BASE.base, BLOCK);
    mem.write_u32(global::GAME_STATE_USED.base, used);
    mem.write_u32(global::GAME_STATE_TOP.base, top);
    mem.write_u32(global::GAME_STATE_ALLOCATOR.base, ALLOCATOR);
    mem.write_u32(ALLOCATOR, VTABLE);
    mem.write_u32(VTABLE, game_state::ALLOCATE_ENTRY);
    let mut texts = vec![
        (ARRAY_NAME, "object"),
        (HEAP_NAME, "objects"),
        (COLLIDEABLE_NAME, "this thing"),
        (OTHER_NAME, "other thing"),
        (cluster::CLUSTER_FORMAT, "cluster %s"),
        (cluster::REFERENCE_FORMAT, "%s cluster"),
        (game_state::REFERENCE_FORMAT, "%s reference"),
    ];
    texts.extend(states().map(|s| (s.array.name, "state")));
    for (at, text) in texts {
        for (k, b) in text.bytes().chain([0]).enumerate() {
            mem.write_u8(at + k as u32, b);
        }
    }
    Host { mem, calls: Vec::new() }
}

/// The object state and the table's three arrays, in retail's order.
fn states() -> impl Iterator<Item = &'static StateArray> {
    std::iter::once(&OBJECT_STATE).chain(&STATE_ARRAYS)
}

/// Rows `targets` in the state table.
fn rows(h: &mut Host, targets: [u32; 3]) {
    for (row, target) in targets.into_iter().enumerate() {
        h.mem.write_u32(STATE_TABLE + STATE_STRIDE * row as u32, target);
    }
}

fn capacity(h: &Host, array: u32) -> u32 {
    h.mem.read_u32(array + MAXIMUM_COUNT)
}

/// The sizes the pool was made at, read back from what it built: the array's capacity, the
/// heap's bytes and the four cluster reference arrays' capacities.
fn counts(h: &Host) -> (u32, u32, Vec<u32>) {
    let array = capacity(h, h.mem.read_u32(global::OBJECTS.base));
    let heap = h.mem.read_u32(h.mem.read_u32(global::OBJECT_HEAP.base) + 0x2c);
    let refs = cluster_tables(&ObjectLimits::RETAIL)
        .into_iter()
        .flat_map(|t| cluster::List::BOTH.map(|list| capacity(h, h.mem.read_u32(t.out + list.slot()))))
        .collect();
    (array, heap, refs)
}

#[test]
fn retail_makes_retails_sizes_and_no_marks() {
    let mut h = host(0x2_0000, 0x1_4000);
    let s = block_on(initialize(&mut h, &ObjectLimits::RETAIL));
    assert_eq!(s.marks, None);
    assert_eq!(s.limits, ObjectLimits::RETAIL);
    assert_eq!(counts(&h), (0x800, 0x10_0000, vec![0x800; 4]));
    assert_eq!(h.mem.read_u32(global::GAME_STATE_USED.base), 0x2_0000 + OBJECT_STATE.array.bytes() + arena_bytes(&ObjectLimits::RETAIL), "the object state, then the pool");
    // Only the two initialisers are the guest's: the allocator, the pool, the checksum and the
    // names are the pool's own.
    assert_eq!(h.calls, [Call::Initialise(Initialiser::Types), Call::Initialise(Initialiser::Lights)]);
}

/// `d4830`'s four arrays at the sizes `0x124700` is asked for (`push 354h` and the other three
/// in the callbacks), in the object state's and then the table's order, each stored in its global.
#[test]
fn the_state_arrays_are_made_in_retails_order_and_stored() {
    let mut h = host(0x2_0000, 0x1_4000);
    rows(&mut h, [0x0011_5d10, 0x0011_6a10, 0x000c_3a40]);
    block_on(initialize(&mut h, &ObjectLimits::RETAIL));
    assert_eq!(states().map(|s| s.array.bytes()).collect::<Vec<_>>(), [0x354, 0x2120, 0x9310, 0x4454]);
    let mut at = BLOCK + 0x2_0000;
    for state in states() {
        let made = h.mem.read_u32(state.global);
        assert_eq!(made, at, "{:#x}", state.entry);
        assert_eq!(capacity(&h, made), state.array.count);
        // The contiguous flag `or byte [esi+2a], 4` sets.
        assert_eq!(h.mem.read_u8(made + FLAGS) & 4, 4);
        at += state.array.bytes();
    }
    let states_bytes: u32 = states().map(|s| s.array.bytes()).sum();
    assert_eq!(h.mem.read_u32(global::GAME_STATE_USED.base), 0x2_0000 + states_bytes + arena_bytes(&ObjectLimits::RETAIL));
    assert_eq!(h.calls, [Call::Initialise(Initialiser::Types), Call::Initialise(Initialiser::Lights)], "no callback is the guest's");
}

/// An empty row is skipped (`test eax, eax`); one the plan does not know is the host's, with its
/// row and the rows left; the object state is made whatever the table holds.
#[test]
fn an_empty_row_is_skipped_and_an_unknown_one_is_the_hosts() {
    let mut h = host(0x2_0000, 0x1_4000);
    rows(&mut h, [0, 0x1234_5678, 0x000c_3a40]);
    block_on(initialize(&mut h, &ObjectLimits::RETAIL));
    assert_eq!(
        h.calls,
        [
            Call::Callback(Callback { target: 0x1234_5678, row: STATE_TABLE + STATE_STRIDE, remaining: 2 }),
            Call::Initialise(Initialiser::Types),
            Call::Initialise(Initialiser::Lights),
        ]
    );
    assert_ne!(h.mem.read_u32(OBJECT_STATE.global), 0);
    assert_ne!(h.mem.read_u32(STATE_ARRAYS[2].global), 0);
    assert_eq!((h.mem.read_u32(STATE_ARRAYS[0].global), h.mem.read_u32(STATE_ARRAYS[1].global)), (0, 0));
}

/// The sizes the block's checksum register is fed, in retail's order: the object state, the
/// table's arrays, the objects array, the pool, the phase state, the handle table and, for each
/// cluster table, its heads and its two arrays.
#[test]
fn the_checksum_register_folds_every_size_in_retails_order_and_the_table_is_built_once() {
    let limits = ObjectLimits::RETAIL;
    let mut h = host(0x2_0000, 0x1_4000);
    rows(&mut h, [0x0011_5d10, 0x0011_6a10, 0x000c_3a40]);
    h.mem.write_u32(global::GAME_STATE_CRC.base, 0xdead_beef);
    block_on(initialize(&mut h, &limits));
    let table = &cluster_tables(&limits)[0];
    let tables = [cluster::HEADS_BYTES, game_state::named_array_bytes(limits.slots as i32, table.element as i32), game_state::named_array_bytes(limits.slots as i32, 0)];
    let pool = [objects_array(&limits).bytes(), heap_bytes(&limits), PHASE_BYTES, 0xa00];
    let mut crc = 0xdead_beef_u32;
    for size in states().map(|s| s.array.bytes()).chain(pool).chain(tables).chain(tables) {
        for byte in size.to_le_bytes() {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
            }
        }
    }
    assert_eq!(h.mem.read_u32(global::GAME_STATE_CRC.base), crc);
    assert_eq!(h.mem.read_u8(game_state::CRC_TABLE_READY), 1);
    assert_eq!(h.mem.read_u32(game_state::CRC_TABLE + 4), 0x7707_3096);
    // The stack words the checksum read its bytes from keep the last sizes.
    assert_eq!(h.mem.read_u32(WORD), 0xa00);
    for frame in FRAMES {
        assert_eq!(h.mem.read_u32(cluster::Frame::at(frame).heads_size()), cluster::HEADS_BYTES);
    }
}

/// A different allocator keeps the guest's `data_new` for every array and `296270` for every
/// name, with the pool, the checksum and the formatted names still native.
#[test]
fn a_different_allocator_keeps_its_guest_calls() {
    let mut h = host(0x2_0000, 0x1_4000);
    h.mem.write_u32(VTABLE, 0x0012_4750);
    rows(&mut h, [0x0011_5d10, 0, 0]);
    block_on(initialize(&mut h, &ObjectLimits::RETAIL));
    let named = [Call::Cluster(cluster::DATA_NEW_NAMED); 4];
    assert_eq!(
        h.calls,
        [
            [
                Call::Array(OBJECT_STATE.array),
                Call::Array(STATE_ARRAYS[0].array),
                Call::Initialise(Initialiser::Types),
                Call::Initialise(Initialiser::Lights),
                Call::Array(objects_array(&ObjectLimits::RETAIL)),
            ]
            .as_slice(),
            named.as_slice()
        ]
        .concat()
    );
    // The names are formatted before the guest sees them: the last frame's buffer holds the last name.
    let buffer = cluster::Frame::at(FRAMES[1]).name_buffer();
    let text: Vec<u8> = (0..).map(|k| h.mem.read_u8(buffer + k)).take_while(|&b| b != 0).collect();
    assert_eq!(text, b"other thing cluster");
}

#[test]
fn at_4096_slots_the_pool_doubles_and_takes_its_marks_from_the_block() {
    let limits = ObjectLimits::scaled(0x1000, 0x20_0000);
    let used = 0x2_0000;
    let mut h = host(used, 0x1_4000);
    let s = block_on(initialize(&mut h, &limits));
    assert_eq!(s.limits, limits);
    let (array, heap, refs) = counts(&h);
    assert_eq!((array, heap), (0x1000, 0x20_0000), "header max, heap bytes");
    assert_eq!(refs, vec![0x1000; 4], "reference arrays");
    let m = s.marks.expect("a raised pool's marks");
    let end = used + OBJECT_STATE.array.bytes() + arena_bytes(&limits);
    assert_eq!(m.base, BLOCK + end - 4 * 0x1000, "the marks are the block's last take");
    assert_eq!((m.slots, m.active, m.generation), (0x1000, Marks::RETAIL.active, Marks::RETAIL.generation));
    assert_eq!(marks::check(&m), Ok(()));
    assert_eq!(h.mem.read_u32(global::GAME_STATE_USED.base), end);
    assert_eq!(h.mem.read_u32(m.base + 4 * 0xfff), 0, "cleared");
    // The heads stay one word per cluster.
    let table = &cluster_tables(&limits)[0];
    let heads = h.mem.read_u32(table.out);
    let refs = h.mem.read_u32(table.out + cluster::List::Cluster.slot());
    assert_eq!(refs - heads, cluster::HEADS_BYTES);
}

#[test]
fn a_block_without_room_keeps_retails_pool() {
    let limits = ObjectLimits::scaled(0x1000, 0x20_0000);
    // Room for retail's pool, not for the raised one.
    let used = GAME_STATE_SIZE - 0x1_4000 - OBJECT_STATE.array.bytes() - arena_bytes(&ObjectLimits::RETAIL) - 0x100;
    let mut h = host(used, 0x1_4000);
    assert!(matches!(check_room(&h, &limits), Err(Refusal::NoRoom { .. })));
    // The fallback is a gap, carried on from.
    let s = logging::gap::carry_on(|| block_on(initialize(&mut h, &limits)));
    assert_eq!((s.limits, s.marks), (ObjectLimits::RETAIL, None));
    assert_eq!(counts(&h), (0x800, 0x10_0000, vec![0x800; 4]));
}

/// The room is read after the state arrays and the initialisers have taken theirs, as retail's
/// `1cabc0` would find it: the arrays' bytes count against a raised pool.
#[test]
fn the_state_arrays_count_against_a_raised_pool() {
    let limits = ObjectLimits::scaled(0x1000, 0x20_0000);
    // The raised pool has 0x10 bytes to spare once the object state (always made) is in the block, and none once the table's arrays are too.
    let used = GAME_STATE_SIZE - 0x1_4000 - OBJECT_STATE.array.bytes() - arena_bytes(&limits) - 0x10;
    let mut h = host(used, 0x1_4000);
    rows(&mut h, [0x0011_5d10, 0x0011_6a10, 0x000c_3a40]);
    let s = logging::gap::carry_on(|| block_on(initialize(&mut h, &limits)));
    assert_eq!(s.limits, ObjectLimits::RETAIL);
}

#[test]
fn a_pool_past_the_handle_index_is_refused() {
    let h = host(0x2_0000, 0x1_4000);
    let limits = ObjectLimits::scaled(0x8000, 0x10_0000);
    assert!(matches!(check_room(&h, &limits), Err(Refusal::NoRoom { .. })), "0x8000 slots and 1 MiB do not fit");
    let small = ObjectLimits::scaled(0x8000, 0x1000);
    assert!(matches!(check_room(&h, &small), Err(Refusal::Marks(marks::Refusal::TooManySlots(0x8000)))));
}

/// Halo 3's `120_halo` names 1,352 objects: the table has a place for each,
/// and what comes after it starts past the last one.
#[test]
fn two_thousand_names_fit_between_the_phase_state_and_the_cluster_tables() {
    let limits = ObjectLimits::RETAIL.with_names(0x800);
    let used = 0x2_0000;
    let mut h = host(used, 0x1_4000);
    let s = block_on(initialize(&mut h, &limits));
    assert_eq!((s.limits, s.marks), (limits, None));
    assert_eq!(counts(&h), (0x800, 0x10_0000, vec![0x800; 4]), "the pool is retail's");
    let names = h.mem.read_u32(global::OBJECT_HANDLE_TABLE.base);
    assert_eq!(names, h.mem.read_u32(global::OBJECT_PHASE_STATE.base) + PHASE_BYTES);
    assert_eq!(h.mem.read_u32(global::OBJECT_CLUSTERS_COLLIDEABLE.base), names + 4 * 0x800);
    assert_eq!(arena_bytes(&limits), arena_bytes(&ObjectLimits::RETAIL) + 0x1600);
    assert_eq!(h.mem.read_u32(global::GAME_STATE_USED.base), used + OBJECT_STATE.array.bytes() + arena_bytes(&limits));
}

#[test]
fn a_block_without_room_for_the_names_keeps_640() {
    let limits = ObjectLimits::RETAIL.with_names(0x800);
    let used = GAME_STATE_SIZE - 0x1_4000 - OBJECT_STATE.array.bytes() - arena_bytes(&ObjectLimits::RETAIL) - 0x15fc;
    let mut h = host(used, 0x1_4000);
    let s = logging::gap::carry_on(|| block_on(initialize(&mut h, &limits)));
    assert_eq!(s.limits, ObjectLimits::RETAIL);
}
