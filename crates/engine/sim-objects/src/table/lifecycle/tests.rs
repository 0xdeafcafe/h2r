//! The slots' kernels over a scripted host: the callout order, the
//! registers and stack arguments each call carries, and the table after.
//! The lifted comparison is `sim-bridge/src/lifecycle_objects_tests.rs`.

use std::collections::HashMap;

use guest_layout::Datum;
use guest_layout::entry::{GuestCall, Regs};

use super::*;
use crate::damage::guest::GuestMem;
use crate::table::{OBJECT_NAME, ObjectRecord};

const ENTRY: u32 = 0x0070_0800;
const ARRAY: u32 = 0x0100_0000;
const SCENE_BLOCK: u32 = 0x0100_1000;
const BODY: usize = 0x40;

/// One call as the kernel makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    target: u32,
    ebx: Option<u32>,
    esi: Option<u32>,
    edi: Option<u32>,
    args: Vec<u32>,
}

fn seen(c: &GuestCall) -> Seen {
    Seen { target: c.target, ebx: c.ebx, esi: c.esi, edi: c.edi, args: c.args.clone() }
}

struct Scripted {
    bytes: HashMap<u32, u8>,
    table: ObjectTable,
    calls: Vec<Seen>,
    scatters: u32,
    gathers: Vec<Option<u32>>,
    lights: u32,
    /// How many calls had been made at each `lights_changed`.
    lights_after: Vec<usize>,
}

impl Scripted {
    fn new() -> Self {
        let mut h = Scripted {
            bytes: HashMap::new(),
            table: ObjectTable::new(16, OBJECT_NAME),
            calls: Vec::new(),
            scatters: 0,
            gathers: Vec::new(),
            lights: 0,
            lights_after: Vec::new(),
        };
        h.write_u32(global::OBJECTS, ARRAY);
        h.write_u32(global::SCENE, SCENE_BLOCK);
        h.write_u16(global::LOADED_BSP, 5);
        h
    }

    fn object(&mut self, flags: u8, kind: u8, body_flags: u32, parent: u32) -> Handle {
        let mut body = vec![0u8; BODY];
        body[4..8].copy_from_slice(&body_flags.to_le_bytes());
        body[0x14..0x18].copy_from_slice(&parent.to_le_bytes());
        self.table
            .alloc(ObjectRecord { flags, kind, cluster: 3, body_size: BODY as u16, body_addr: 0x0200_0000, body })
            .expect("room")
    }
}

impl GuestMem for Scripted {
    fn read_u8(&self, at: u32) -> u8 {
        self.bytes.get(&at).copied().unwrap_or(0)
    }
    fn read_u16(&self, at: u32) -> u16 {
        u16::from_le_bytes([self.read_u8(at), self.read_u8(at + 1)])
    }
    fn read_u32(&self, at: u32) -> u32 {
        u32::from(self.read_u16(at)) | u32::from(self.read_u16(at + 2)) << 16
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.bytes.insert(at, v);
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.bytes.insert(at + i as u32, b);
        }
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.bytes.insert(at + i as u32, b);
        }
    }
    fn header(&self, _: Datum) -> u32 {
        unreachable!("the slots read no header through the guest")
    }
    fn definition(&self, _: u32) -> u32 {
        unreachable!("the slots read no definition")
    }
    fn info(&mut self, _: Datum) -> u32 {
        unreachable!("the slots read no damage information")
    }
    fn enter(&mut self, lowest: u32) {
        assert_eq!(lowest, ENTRY - FRAME_BYTES);
    }
}

impl Callout for Scripted {
    async fn call(&mut self, _: &'static str, c: GuestCall) -> Regs {
        self.calls.push(seen(&c));
        Regs::default()
    }
}

impl Host for Scripted {
    fn objects<R>(&mut self, f: impl FnOnce(&mut ObjectTable) -> R) -> R {
        f(&mut self.table)
    }
    fn scatter(&mut self) {
        self.scatters += 1;
    }
    fn gather(&mut self, object: Option<u32>) {
        self.gathers.push(object);
    }
    fn lights_changed(&mut self) {
        self.lights += 1;
        self.lights_after.push(self.calls.len());
    }
}

fn block_on<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match f.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(v) => v,
        std::task::Poll::Pending => panic!("a scripted host answers at once"),
    }
}

#[test]
fn deactivate_resets_each_object_in_slot_order() {
    let mut h = Scripted::new();
    // Slot 0: active, a type the physics leave takes (0), counted in the
    // scene, with the body bit. Slot 1: inactive, a type it does not take.
    let a = h.object(0x07, 0, 1 << 14 | 1 << 8, u32::MAX);
    let b = h.object(0x00, 2, 0, u32::MAX);
    h.write_u16(SCENE_BLOCK + 4, 9);
    h.write_u8(SCENE_BLOCK, 1);
    block_on(deactivate_bsp(&mut h, ENTRY));

    let want: Vec<(u32, Option<u32>, Vec<u32>)> = vec![
        (LIGHTS_PASS_FIRST, None, vec![]),
        (PHYSICS_LEAVE, None, vec![a.raw()]),
        (BODY_LEAVE, None, vec![a.raw()]),
        (CLUSTER_LEAVE, Some(a.raw()), vec![]),
        (CLUSTER_LEAVE, Some(b.raw()), vec![]),
    ];
    let got: Vec<_> = h.calls.iter().map(|c| (c.target, c.ebx, c.args.clone())).collect();
    assert_eq!(got, want);
    assert_eq!(h.read_u16(SCENE_BLOCK + 4), 8, "the counted object leaves the scene");
    assert_eq!(h.read_u8(SCENE_BLOCK), 0);
    for handle in [a, b] {
        let r = h.table.get(handle).unwrap();
        assert_eq!(r.cluster, u16::MAX);
        assert_eq!(r.body_u32(0x28), u32::MAX);
        assert_eq!(r.body_u16(0x2c), u16::MAX);
        assert_eq!(r.body_u16(0x2e), 5, "the loaded BSP");
    }
    assert_eq!(h.table.get(a).unwrap().flags, 0x07 & 0xfa);
    assert_eq!(h.table.get(b).unwrap().flags, 0, "an inactive object's flags stay");
}

#[test]
fn activate_enters_only_unentered_roots() {
    let mut h = Scripted::new();
    let root = h.object(0, 0, 0, u32::MAX);
    let child = h.object(0, 0, 0, root.raw());
    let entered = h.object(0, 0, 1 << 7, u32::MAX);
    block_on(activate_bsp(&mut h, ENTRY));

    let location = ENTRY - LOCATION;
    let call = |target, ebx, edi, args: Vec<u32>| Seen { target, ebx, esi: None, edi, args };
    let want = vec![
        call(LOCATE, None, Some(location), vec![root.raw()]),
        call(ENTER, None, None, vec![root.raw(), location]),
        call(CLUSTER_ENTER, Some(root.raw()), None, vec![]),
        call(CLUSTER_ENTER, Some(child.raw()), None, vec![]),
        call(CLUSTER_ENTER, Some(entered.raw()), None, vec![]),
        call(AFTER_ENTER, None, None, vec![]),
        call(LIGHTS_PASS_LAST, None, None, vec![]),
    ];
    assert_eq!(h.calls, want);
    assert_eq!(h.read_u8(SCENE_BLOCK), 1, "activate leaves the scene running");
    // The lights pass links the placed lights in the guest's array; the
    // table reads them back once, after it.
    assert_eq!(h.lights, 1, "the lights table is read again after 0xc00a0");
}

#[test]
fn the_lights_table_is_read_again_right_after_each_lights_pass() {
    // Activate: `0xc00a0` is the last call; the table reads the array it
    // linked right after it.
    let mut h = Scripted::new();
    h.object(0, 0, 0, u32::MAX);
    block_on(activate_bsp(&mut h, ENTRY));
    assert_eq!(h.calls.last().map(|c| c.target), Some(LIGHTS_PASS_LAST));
    assert_eq!(h.lights_after, vec![h.calls.len()]);

    // Deactivate: `0xc0110` is the first call; the table reads the array
    // it unlinked before any object leaves.
    let mut h = Scripted::new();
    h.object(0x07, 0, 0, u32::MAX);
    block_on(deactivate_bsp(&mut h, ENTRY));
    assert_eq!(h.calls.first().map(|c| c.target), Some(LIGHTS_PASS_FIRST));
    assert_eq!(h.lights_after, vec![1]);
}

#[test]
fn dispose_deletes_every_live_object_then_invalidates() {
    let mut h = Scripted::new();
    let a = h.object(0, 0, 0, u32::MAX);
    let b = h.object(0, 0, 0, u32::MAX);
    let c = h.object(0, 0, 0, u32::MAX);
    h.table.delete(b).unwrap();
    h.write_u8(ARRAY + 0x29, 1);
    block_on(dispose_map(&mut h, ENTRY));
    let deletes: Vec<_> = h.calls.iter().filter(|s| s.target == DISPOSE_OBJECT).map(|s| s.args[0]).collect();
    assert_eq!(deletes, vec![a.raw(), c.raw()]);
    assert_eq!(h.read_u8(ARRAY + 0x29), 0);
    assert!(!h.table.is_valid());
}

#[test]
fn dispose_skips_the_walk_on_an_invalid_array() {
    let mut h = Scripted::new();
    h.object(0, 0, 0, u32::MAX);
    block_on(dispose_map(&mut h, ENTRY));
    assert!(h.calls.iter().all(|s| s.target != DISPOSE_OBJECT));
}

#[test]
fn new_map_clears_the_table_and_the_scene() {
    let mut h = Scripted::new();
    h.object(0, 0, 0, u32::MAX);
    h.write_u8(SCENE_BLOCK + 0x80, 7);
    block_on(new_map(&mut h, ENTRY));
    assert!(h.table.is_empty());
    assert_eq!(h.table.next_salt(), OBJECT_NAME | 0x8000);
    assert!(h.table.is_valid());
    assert_eq!(h.read_u8(ARRAY + 0x29), 1);
    assert_eq!(h.read_u8(SCENE_BLOCK + 0x80), 0);
    assert_eq!(h.read_u32(SCENE_BLOCK + 8), u32::MAX);
    assert_eq!(h.lights, 1);
    // The callback table and the list are empty here, so every call is a
    // `delete_all`: `[4e0320]`, the lights' three, then two pairs.
    assert!(h.calls.iter().all(|c| c.target == DELETE_ALL));
    assert_eq!(h.calls.len(), 1 + 3 + 2 + 2);
}

/// Every name this build holds starts a map with no object, 1,351 (the last
/// of Halo 3's `120_halo`) included, and nothing past them is written.
#[test]
fn new_map_empties_every_name() {
    const NAMES: u32 = 0x0300_0000;
    for names in [0x280, 0x800] {
        let _names = crate::object_names::at(names);
        let mut h = Scripted::new();
        h.write_u32(global::TABLE_2D0, NAMES);
        h.write_u32(NAMES + 4 * names, 0x1234);
        block_on(new_map(&mut h, ENTRY));
        assert!((0..names).all(|n| h.read_u32(NAMES + 4 * n) == u32::MAX));
        assert_eq!(h.read_u32(NAMES + 4 * names), 0x1234);
    }
}

#[test]
fn the_lifecycle_impl_resets_and_invalidates() {
    let mut t = ObjectTable::new(4, OBJECT_NAME);
    t.alloc(ObjectRecord::default()).unwrap();
    Lifecycle::new_map(&mut t);
    assert!(t.is_empty() && t.is_valid());
    Lifecycle::dispose_map(&mut t);
    assert!(!t.is_valid());
}
