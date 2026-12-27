//! The object system's four lifecycle slots over the Rust-owned objects
//! table (docs/engine/engine/world-teardown.md, lane L3, row 27 of the table):
//! new map `0xb69d0`, dispose map `0xb6ab0`, activate BSP `0xb6bb0` and
//! deactivate BSP `0xb6c50`. Written from `h2 disasm`; the order of every
//! call and store is retail's.
//!
//! | Slot | Steps, in order |
//! |---|---|
//! | `0xb69d0` | `0xd4890` (the `[4e0320]` array made valid and cleared, the three `+0` callbacks of the `0x4674a4` table), the `[4e0330]` list's `+0x18` callbacks, `0xc0040` (the lights array and its two siblings), the objects array made valid and cleared, the five `[4de2d0..4de2e8]` tables, the scene block's seven stores |
//! | `0xb6ab0` | `0xd48d0` (the `+4` callbacks, then `[4e0320]` invalid), the list's `+0x1c` callbacks, the lights, `[4e0318]` and `[4e0314]` arrays invalid, every live object `0xbc300`, the objects array invalid, the four `[4de2xx]` arrays invalid |
//! | `0xb6bb0` | scene byte `+0` = 1; every object: a root not yet marked `0xbf510` then `0xb8600`, then `0x108960`; then `0xbfcc0`, `0xc00a0` (each world light linked: `0xc2d00` on every light with no owner and no marker parent), and the lights table read again ([`Host::lights_changed`]) |
//! | `0xb6c50` | `0xc0110` (each linked light out of the lists), the lights table read again; every object: when active the flag cleared and `0x1c38a0` for a unit-like or device type, the scene count down for a body bit, `0xb87b0` for a body bit, `0x1089d0`, the cluster and three body words reset; scene byte `+0` = 0 |
//!
//! The objects array is the [`ObjectTable`] ([`Host::objects`]); every other
//! array a slot touches is the guest's own and is changed through guest
//! memory (its `delete_all` `0x16b7a0` is a guest call). The object walk is
//! `0xbaeb0` with the mask -1 and class 0, over the pool in slot order: it
//! reads the high water again at each step, so a callout that frees or
//! allocates is seen, as in retail. Each callout that reads or writes
//! objects is bracketed by the host's seam ([`Host::scatter`] before,
//! [`Host::gather`] after), so the guest callee sees the pool and the pool
//! sees the callee's writes.
//!
//! Headroom (docs/engine/sim-rewrite.md section 1): the walk's cursor is a
//! `u32` over the pool's own high water, not retail's 16-bit word; the
//! capacity comes from the table; no object count appears here.
//!
//! The differential is `sim-bridge/src/lifecycle_objects_tests.rs`: the lifted
//! slots beside these kernels, every callee a stub.

use guest_layout::entry::{GuestCall, Regs};
use sim_world::{Handle, Lifecycle};

use super::{ObjectRecord, ObjectTable};
use crate::callout::Callout;

/// The slot entries.
pub mod addr {
    pub const NEW_MAP: u32 = 0x000b_69d0;
    pub const DISPOSE_MAP: u32 = 0x000b_6ab0;
    pub const ACTIVATE_BSP: u32 = 0x000b_6bb0;
    pub const DEACTIVATE_BSP: u32 = 0x000b_6c50;
    /// `data_delete_all`, `esi` the array.
    pub const DELETE_ALL: u32 = 0x0016_b7a0;
    /// The deactivate pass's first callout: a pass over the lights array.
    pub const LIGHTS_PASS_FIRST: u32 = 0x000c_0110;
    /// The activate pass's last callout: a pass over the lights array.
    pub const LIGHTS_PASS_LAST: u32 = 0x000c_00a0;
    /// `(handle)`, `ret 4`: a unit-like or device object's physics leaves
    /// the BSP.
    pub const PHYSICS_LEAVE: u32 = 0x001c_38a0;
    /// `(handle)`, `ret 4`.
    pub const BODY_LEAVE: u32 = 0x000b_87b0;
    /// `ebx` the handle.
    pub const CLUSTER_LEAVE: u32 = 0x0010_89d0;
    /// `edi` the output (a location, six bytes), `(handle)`, `ret 4`.
    pub const LOCATE: u32 = 0x000b_f510;
    /// `(handle, location)`, `ret 8`.
    pub const ENTER: u32 = 0x000b_8600;
    /// `ebx` the handle.
    pub const CLUSTER_ENTER: u32 = 0x0010_8960;
    pub const AFTER_ENTER: u32 = 0x000b_fcc0;
    /// `(handle)`, `ret 4`: the object's delete for a map's end.
    pub const DISPOSE_OBJECT: u32 = 0x000b_c300;
}
use addr::*;

/// Every guest function the four slots call themselves, for the hooks'
/// declaration of calls (`calls_guest_slice`). The callbacks read from
/// guest tables are not listed: a callback is whatever address the table
/// holds.
pub const GUEST_CALLS: &[u32] = &[
    DELETE_ALL,
    LIGHTS_PASS_FIRST,
    LIGHTS_PASS_LAST,
    PHYSICS_LEAVE,
    BODY_LEAVE,
    CLUSTER_LEAVE,
    LOCATE,
    ENTER,
    CLUSTER_ENTER,
    AFTER_ENTER,
    DISPOSE_OBJECT,
];

/// The guest globals the slots name.
mod global {
    /// The objects array's pointer.
    pub const OBJECTS: u32 = 0x004e_0300;
    /// The lights array `0xc0040` clears.
    pub const LIGHTS: u32 = 0x004e_030c;
    /// A table of `0x200` dwords `0xc0040` fills with -1.
    pub const LIGHT_TABLE: u32 = 0x004e_0310;
    pub const ARRAY_314: u32 = 0x004e_0314;
    pub const ARRAY_318: u32 = 0x004e_0318;
    pub const ARRAY_320: u32 = 0x004e_0320;
    /// The head of the list whose nodes carry a new-map callback at `+0x18`,
    /// a dispose callback at `+0x1c` and the next node at `+0xc4`.
    pub const LIST: u32 = 0x004e_0330;
    /// `0xc0040`'s record: byte `+8` set, then bytes `+0`, dword `+4` cleared.
    pub const LIGHT_RECORD: u32 = 0x0051_07e8;
    /// The scene block's pointer.
    pub const SCENE: u32 = 0x004d_e2f4;
    pub const TABLE_2D0: u32 = 0x004d_e2d0;
    pub const TABLE_2D4: u32 = 0x004d_e2d4;
    pub const TABLE_2E0: u32 = 0x004d_e2e0;
    pub const ARRAY_2D8: u32 = 0x004d_e2d8;
    pub const ARRAY_2DC: u32 = 0x004d_e2dc;
    pub const ARRAY_2E4: u32 = 0x004d_e2e4;
    pub const ARRAY_2E8: u32 = 0x004d_e2e8;
    /// The loaded BSP index (a word).
    pub const LOADED_BSP: u32 = 0x0046_86c4;
    /// The callback table: `COUNT` entries of `STRIDE` bytes; the new-map
    /// callback is the first word, the dispose callback the second.
    pub const CALLBACKS: u32 = 0x0046_74a4;
}
use global::*;

/// Entries in the callback table, and the entry size.
const CALLBACK_COUNT: u32 = 3;
const CALLBACK_STRIDE: u32 = 0x38;
/// The dispose callback's offset in a table entry.
const DISPOSE_CALLBACK: u32 = 4;
/// The datum header's valid byte.
const VALID: u32 = 0x29;
/// Dwords `rep stosd` fills with -1 in each table.
const TABLE_2D0_DWORDS: u32 = 0x280;
const TABLE_DWORDS: u32 = 0x200;
/// A list node's callbacks and link.
const NODE_NEW: u32 = 0x18;
const NODE_DISPOSE: u32 = 0x1c;
const NODE_NEXT: u32 = 0xc4;

/// The scene block's offsets.
mod scene {
    pub const RUNNING: u32 = 0;
    pub const COUNT: u32 = 4;
    pub const FLAG_3: u32 = 3;
    pub const FIELD_8: u32 = 8;
    pub const FIELD_C: u32 = 0xc;
    pub const FIELD_10: u32 = 0x10;
    pub const FIELD_14: u32 = 0x14;
    pub const BYTE_80: u32 = 0x80;
    pub const BYTE_81: u32 = 0x81;
}

/// Header flags the slots test (`guest_layout::object::header`): bit 0 is
/// ACTIVE, bit 2 is cleared with it.
const ACTIVE: u8 = 1;
const ACTIVE_MASK: u8 = 0xfa;
/// Object types whose physics `0x1c38a0` leaves: `1 << type & 0x1883`.
const PHYSICS_TYPES: u32 = 0x1883;
/// Body `+4` bits the slots read.
const BODY_FLAGS: usize = 4;
const BODY_PARENT: usize = 0x14;
const BIT_ENTERED: u32 = 7;
const BIT_SCENE_COUNTED: u32 = 14;
const BIT_BODY: u32 = 8;
/// Body words the deactivate pass resets.
const BODY_CLUSTER: usize = 0x28;
const BODY_CLUSTER_WORD: usize = 0x2c;
const BODY_BSP: usize = 0x2e;

/// Stack reserved by the map slots and BSP deactivation. Activation has
/// an aligned frame whose location address is passed to two callouts.
pub const FRAME_BYTES: u32 = 0x20;

/// What the slots need of the guest and of the table's seam.
pub trait Host: Callout {
    /// The objects table, for one access that never spans an await.
    fn objects<R>(&mut self, f: impl FnOnce(&mut ObjectTable) -> R) -> R;
    /// Writes the table's changed slots to the guest's array, before a
    /// callout that reads it.
    fn scatter(&mut self);
    /// Reads the table back from the guest after a callout: the tree of
    /// `object` when the callout worked on one object, the whole array when
    /// it did not (`None`).
    fn gather(&mut self, object: Option<u32>);
    /// The guest's lights array was changed: the lights table reads it again.
    fn lights_changed(&mut self);
}

/// One callout that may read or write objects, inside the seam.
async fn seamed<H: Host>(h: &mut H, what: &'static str, object: Option<u32>, call: GuestCall) -> Regs {
    h.scatter();
    let regs = h.call(what, call).await;
    h.gather(object);
    regs
}

fn set_valid<H: Host>(h: &mut H, pointer: u32, valid: bool) {
    let array = h.read_u32(pointer);
    h.write_u8(array.wrapping_add(VALID), u8::from(valid));
}

/// `data_delete_all` on a guest-resident array.
async fn delete_all<H: Host>(h: &mut H, pointer: u32) {
    let array = h.read_u32(pointer);
    h.call("lifecycle delete_all 16b7a0", GuestCall::new(DELETE_ALL).esi(array)).await;
}

/// `rep stosd` of -1 over `dwords` dwords.
fn fill_none<H: Host>(h: &mut H, pointer: u32, dwords: u32) {
    let table = h.read_u32(pointer);
    for i in 0..dwords {
        h.write_u32(table.wrapping_add(4 * i), u32::MAX);
    }
}

/// `0xbaeb0` over the whole table: the next live slot at or after
/// `*cursor`, the cursor left one past it. The high water is read at each
/// step.
fn next_object(t: &ObjectTable, cursor: &mut u32) -> Option<Handle> {
    while *cursor < t.high_water() {
        let slot = *cursor;
        *cursor += 1;
        if let Some(h) = t.pool.handle_at(slot as u16) {
            return Some(h);
        }
    }
    None
}

fn next<H: Host>(h: &mut H, cursor: &mut u32) -> Option<Handle> {
    h.objects(|t| next_object(t, cursor))
}

/// The record in `handle`'s slot, whatever its salt now: retail reads the
/// slot by `handle & 0xffff` after a callout. A slot a callout freed is a
/// bug in the callout's order, named here.
fn record(t: &ObjectTable, handle: Handle) -> &ObjectRecord {
    t.at_slot_of(handle.raw()).map(|(_, r)| r).unwrap_or_else(|| {
        panic!("object lifecycle: slot {} was freed under its own walk", handle.index())
    })
}

fn record_mut(t: &mut ObjectTable, handle: Handle) -> &mut ObjectRecord {
    let h = t.pool.handle_at(handle.index()).unwrap_or_else(|| {
        panic!("object lifecycle: slot {} was freed under its own walk", handle.index())
    });
    t.pool.get_mut(h).expect("a live handle")
}

fn bit(word: u32, n: u32) -> bool {
    (word >> n) & 1 != 0
}

/// A callback read from a guest table: called with no arguments when set.
async fn callback<H: Host>(h: &mut H, at: u32) {
    let target = h.read_u32(at);
    if target != 0 {
        seamed(h, "lifecycle callback", None, GuestCall::new(target)).await;
    }
}

/// `0xd4890`.
async fn tables_new<H: Host>(h: &mut H) {
    set_valid(h, ARRAY_320, true);
    delete_all(h, ARRAY_320).await;
    for i in 0..CALLBACK_COUNT {
        callback(h, CALLBACKS + CALLBACK_STRIDE * i).await;
    }
}

/// `0xd48d0`.
async fn tables_dispose<H: Host>(h: &mut H) {
    for i in 0..CALLBACK_COUNT {
        callback(h, CALLBACKS + DISPOSE_CALLBACK + CALLBACK_STRIDE * i).await;
    }
    set_valid(h, ARRAY_320, false);
}

/// The list's callbacks, `field` being the node's word that holds one.
async fn list<H: Host>(h: &mut H, field: u32) {
    let mut node = h.read_u32(LIST);
    while node != 0 {
        callback(h, node.wrapping_add(field)).await;
        node = h.read_u32(node.wrapping_add(NODE_NEXT));
    }
}

/// `0xc0040`: the lights array and the two arrays beside it.
async fn lights_new<H: Host>(h: &mut H) {
    set_valid(h, LIGHTS, true);
    delete_all(h, LIGHTS).await;
    let record = h.read_u32(LIGHT_RECORD);
    h.write_u8(record.wrapping_add(8), 1);
    fill_none(h, LIGHT_TABLE, TABLE_DWORDS);
    for pointer in [ARRAY_318, ARRAY_314] {
        set_valid(h, pointer, true);
        delete_all(h, pointer).await;
    }
    let record = h.read_u32(LIGHT_RECORD);
    h.write_u8(record, 0);
    h.write_u32(record.wrapping_add(4), 0);
    h.lights_changed();
}

/// `0xb69d0`; `entry` is the callee's `ESP` at its first instruction.
pub async fn new_map<H: Host>(h: &mut H, entry: u32) {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    tables_new(h).await;
    list(h, NODE_NEW).await;
    lights_new(h).await;

    // The objects array: valid, then every slot free.
    let array = h.read_u32(OBJECTS);
    h.write_u8(array.wrapping_add(VALID), 1);
    h.objects(|t| t.new_map());
    h.scatter();

    fill_none(h, TABLE_2D0, TABLE_2D0_DWORDS);
    fill_none(h, TABLE_2E0, TABLE_DWORDS);
    for pointer in [ARRAY_2E8, ARRAY_2E4] {
        set_valid(h, pointer, true);
        delete_all(h, pointer).await;
    }
    fill_none(h, TABLE_2D4, TABLE_DWORDS);
    for pointer in [ARRAY_2DC, ARRAY_2D8] {
        set_valid(h, pointer, true);
        delete_all(h, pointer).await;
    }

    let scene = h.read_u32(SCENE);
    h.write_u8(scene.wrapping_add(scene::FLAG_3), 0);
    h.write_u16(scene.wrapping_add(scene::COUNT), 0);
    h.write_u32(scene.wrapping_add(scene::FIELD_C), 0);
    h.write_u32(scene.wrapping_add(scene::FIELD_10), 0);
    h.write_u32(scene.wrapping_add(scene::FIELD_14), 0);
    h.write_u8(scene.wrapping_add(scene::BYTE_81), 0);
    h.write_u8(scene.wrapping_add(scene::BYTE_80), 0);
    h.write_u32(scene.wrapping_add(scene::FIELD_8), u32::MAX);
}

/// `0xb6ab0`.
pub async fn dispose_map<H: Host>(h: &mut H, entry: u32) {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    tables_dispose(h).await;
    list(h, NODE_DISPOSE).await;
    for pointer in [LIGHTS, ARRAY_318, ARRAY_314] {
        set_valid(h, pointer, false);
    }

    let array = h.read_u32(OBJECTS);
    if h.read_u8(array.wrapping_add(VALID)) != 0 {
        // `0x16bc00` from slot 0, then from one past each object it gave.
        let mut cursor = 0;
        while let Some(handle) = next(h, &mut cursor) {
            let raw = handle.raw();
            seamed(h, "lifecycle dispose object bc300", Some(raw), GuestCall::new(DISPOSE_OBJECT).args([raw])).await;
        }
        h.write_u8(array.wrapping_add(VALID), 0);
        h.objects(|t| t.dispose_map());
    }
    for pointer in [ARRAY_2E8, ARRAY_2E4, ARRAY_2DC, ARRAY_2D8] {
        set_valid(h, pointer, false);
    }
    h.scatter();
}

/// `0xb6bb0`.
pub async fn activate_bsp<H: Host>(h: &mut H, entry: u32) {
    // 0xb6bb0 saves EBP, aligns ESP to eight, reserves 0x1c bytes and
    // pushes EBX, ESI and EDI. At 0xb6c09 the handle is already pushed
    // when LEA takes [esp+0x10] for the location shared by LOCATE and ENTER.
    let frame = (entry.wrapping_sub(4) & !7).wrapping_sub(0x1c + 12);
    h.enter(frame);
    let scene = h.read_u32(SCENE);
    h.write_u8(scene.wrapping_add(scene::RUNNING), 1);
    let location = frame.wrapping_add(0x0c);
    let mut cursor = 0;
    while let Some(handle) = next(h, &mut cursor) {
        let raw = handle.raw();
        let (root, entered) = h.objects(|t| {
            let r = record(t, handle);
            (r.body_u32(BODY_PARENT) == u32::MAX, bit(r.body_u32(BODY_FLAGS), BIT_ENTERED))
        });
        if root && !entered {
            seamed(h, "lifecycle locate bf510", Some(raw), GuestCall::new(LOCATE).edi(location).args([raw])).await;
            seamed(h, "lifecycle enter b8600", Some(raw), GuestCall::new(ENTER).args([raw, location])).await;
        }
        seamed(h, "lifecycle cluster enter 108960", Some(raw), GuestCall::new(CLUSTER_ENTER).ebx(raw)).await;
    }
    seamed(h, "lifecycle after enter bfcc0", None, GuestCall::new(AFTER_ENTER)).await;
    seamed(h, "lifecycle lights pass c00a0", None, GuestCall::new(LIGHTS_PASS_LAST)).await;
    // `0xc00a0` links every world light (no owner, no marker parent: the
    // scenario's placed lights) into the clusters the new BSP has: flags,
    // location and list cell are written in the guest's array.
    h.lights_changed();
    h.scatter();
}

/// `0xb6c50`.
pub async fn deactivate_bsp<H: Host>(h: &mut H, entry: u32) {
    h.enter(entry.wrapping_sub(FRAME_BYTES));
    seamed(h, "lifecycle lights pass c0110", None, GuestCall::new(LIGHTS_PASS_FIRST)).await;
    // `0xc0110` takes every linked light out of the old BSP's lists.
    h.lights_changed();
    let mut cursor = 0;
    while let Some(handle) = next(h, &mut cursor) {
        let raw = handle.raw();
        let (flags, kind) = h.objects(|t| {
            let r = record(t, handle);
            (r.flags, r.kind)
        });
        if flags & ACTIVE != 0 {
            h.objects(|t| record_mut(t, handle).flags = flags & ACTIVE_MASK);
            if (1u32 << (kind & 31)) & PHYSICS_TYPES != 0 {
                seamed(h, "lifecycle physics leave 1c38a0", Some(raw), GuestCall::new(PHYSICS_LEAVE).args([raw])).await;
            }
            if h.objects(|t| bit(record(t, handle).body_u32(BODY_FLAGS), BIT_SCENE_COUNTED)) {
                let scene = h.read_u32(SCENE).wrapping_add(scene::COUNT);
                let count = h.read_u16(scene);
                h.write_u16(scene, count.wrapping_sub(1));
            }
        }
        if h.objects(|t| bit(record(t, handle).body_u32(BODY_FLAGS), BIT_BODY)) {
            seamed(h, "lifecycle body leave b87b0", Some(raw), GuestCall::new(BODY_LEAVE).args([raw])).await;
        }
        seamed(h, "lifecycle cluster leave 1089d0", Some(raw), GuestCall::new(CLUSTER_LEAVE).ebx(raw)).await;
        let bsp = h.read_u16(LOADED_BSP);
        h.objects(|t| {
            let r = record_mut(t, handle);
            r.cluster = u16::MAX;
            r.set_body_u32(BODY_CLUSTER, u32::MAX);
            r.set_body_u16(BODY_CLUSTER_WORD, u16::MAX);
            r.set_body_u16(BODY_BSP, bsp);
        });
    }
    let scene = h.read_u32(SCENE);
    h.write_u8(scene.wrapping_add(scene::RUNNING), 0);
    h.scatter();
}

impl ObjectTable {
    /// `data_delete_all` on the objects array (`0x16b7a0`): every slot free,
    /// the scan start and count zero, the salt seeded again from the array's
    /// name, the valid byte set (`0xb69d0` sets it first). The object memory
    /// pool is not the array's and stays.
    pub fn delete_all(&mut self) {
        self.pool.reset(self.name);
        self.pool.set_valid(true);
    }

    /// The array's valid byte (`+0x29`), which no scatter writes.
    pub fn is_valid(&self) -> bool {
        self.pool.is_valid()
    }
}

/// The table's own part of the slots: what `0xb69d0` does to the objects
/// array and `0xb6ab0` does when it is done with it. The activate and
/// deactivate slots change objects one by one through the callouts and
/// have no store-wide step.
impl Lifecycle for ObjectTable {
    fn new_map(&mut self) {
        self.delete_all();
    }

    fn dispose_map(&mut self) {
        self.pool.set_valid(false);
    }
}

#[cfg(test)]
mod tests;
