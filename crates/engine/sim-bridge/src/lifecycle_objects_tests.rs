//! The object system's four lifecycle slots (`0xb69d0`, `0xb6ab0`, `0xb6bb0`,
//! `0xb6c50`; docs/engine/engine/world-teardown.md, lane L3) against the lifted
//! originals on one memory (`crate::lifted_diff`): the callout log (target,
//! registers, stack arguments), the bytes popped and the memory the slots
//! write. Every callee is a stub that writes nothing, so the objects the
//! slots work on are the ones the case wrote. Needs the base XBE (`H2_XBE`);
//! without it the cases pass untested.

use std::sync::Mutex;

use engine::lifecycle::NativeFuture;
use guest_layout::entry::{Cx, EntryFn, EntryFuture, Ret};
use sim_objects::store::{OBJECT_TABLE, lock_objects};
use sim_objects::table::ObjectTable;
use sim_objects::table::lifecycle::addr;

use crate::lifted_diff::{Case, Rng, Stub, Writes, check_masked, put};

/// The process's object table is shared: one case at a time.
static TABLE: Mutex<()> = Mutex::new(());

const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_1000;
const BITMAP: u32 = 0x0060_2000;
const BODIES: u32 = 0x0060_3000;
const BODY: u32 = 0x40;
const CAPACITY: u32 = 16;
/// The other arrays the slots clear, one block each from here.
const ARRAYS: u32 = 0x0061_0000;
const TABLES: u32 = 0x0062_0000;
const LIGHT_RECORD: u32 = 0x0063_0000;
const SCENE: u32 = 0x0063_1000;
const NODES: u32 = 0x0064_0000;
const CALLBACKS: u32 = 0x0050_0000;

const BSP: u32 = 0x0046_86c4;

/// `(global, size)` of each pointer-held table the slots fill.
const TABLE_GLOBALS: [(u32, u32); 4] = [(0x004e_0310, 0x800), (0x004d_e2d0, 0xa00), (0x004d_e2e0, 0x800), (0x004d_e2d4, 0x800)];
/// The pointer-held arrays: lights, `[4e0314]`, `[4e0318]`, `[4e0320]`, then `[4de2d8..4de2e8]`.
const ARRAY_GLOBALS: [u32; 8] =
    [0x004e_030c, 0x004e_0314, 0x004e_0318, 0x004e_0320, 0x004d_e2d8, 0x004d_e2dc, 0x004d_e2e4, 0x004d_e2e8];

fn zeros(w: &mut Writes, at: u32, len: u32) {
    w.push((at, vec![0; len as usize]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

/// What a case starts both sides from.
struct Fixture {
    writes: Writes,
    watch: Vec<(u32, u32)>,
    stubs: Vec<Stub>,
}

/// A memory with the objects array of `count` random live objects and every
/// other array and table the slots touch, the callbacks pointing at stubs.
fn fixture(seed: u32, valid: bool) -> Fixture {
    let mut r = Rng::new(seed);
    let count = 1 + r.next() % 6;
    let mut w: Writes = Vec::new();
    let mut watch = Vec::new();

    // The objects array.
    zeros(&mut w, ARRAY, 0x50);
    put(&mut w, 0x004e_0300, ARRAY);
    put(&mut w, ARRAY + 0x20, CAPACITY);
    put(&mut w, ARRAY + 0x24, 12);
    w.push((ARRAY + 0x29, vec![u8::from(valid)]));
    put(&mut w, ARRAY + 0x34, count);
    put(&mut w, ARRAY + 0x38, count);
    put(&mut w, ARRAY + 0x3c, count);
    put16(&mut w, ARRAY + 0x40, 0x8000 | (0x6f + count as u16));
    put(&mut w, ARRAY + 0x44, DATA);
    put(&mut w, ARRAY + 0x48, BITMAP);
    zeros(&mut w, DATA, CAPACITY * 12);
    zeros(&mut w, BITMAP, 4);
    put(&mut w, BITMAP, (1u32 << count) - 1);
    for slot in 0..count {
        let header = DATA + slot * 12;
        let salt = 0x8000 | (0x20 + slot as u16);
        put16(&mut w, header, salt);
        w.push((header + 2, vec![(r.next() & 0xff) as u8]));
        w.push((header + 3, vec![(r.next() % 14) as u8]));
        put16(&mut w, header + 4, (r.next() & 0xffff) as u16);
        put16(&mut w, header + 6, BODY as u16);
        let body = BODIES + slot * BODY;
        put(&mut w, header + 8, body);
        zeros(&mut w, body, BODY);
        // Body +4: the entered, body and scene-counted bits at random.
        let bits = (r.next() & 1) << 7 | (r.next() & 1) << 8 | (r.next() & 1) << 14;
        put(&mut w, body + 4, bits);
        let parent = if r.next() % 3 == 0 { 0x8020 << 16 } else { u32::MAX };
        put(&mut w, body + 0x14, parent);
    }
    watch.extend([(ARRAY, 0x50), (DATA, CAPACITY * 12), (BITMAP, 4), (BODIES, count * BODY)]);

    // The other arrays and tables, each a block the slots write only a valid
    // byte or a fill into.
    for (i, g) in ARRAY_GLOBALS.into_iter().enumerate() {
        let block = ARRAYS + 0x100 * i as u32;
        zeros(&mut w, block, 0x50);
        w.push((block + 0x29, vec![r.next() as u8 & 1]));
        if g == 0x004e_030c {
            // The lights array is an empty one of light elements: the slots
            // read the lights table back from it after `0xc0040`, `0xc00a0`
            // and `0xc0110` (`Host::lights_changed`).
            put(&mut w, block + 0x24, 0x110);
            put16(&mut w, block + 0x40, 0x8000);
        }
        put(&mut w, g, block);
        watch.push((block, 0x50));
    }
    for (i, (g, size)) in TABLE_GLOBALS.into_iter().enumerate() {
        let block = TABLES + 0x1000 * i as u32;
        w.push((block, (0..size).map(|j| (j as u8) ^ seed as u8).collect()));
        put(&mut w, g, block);
        watch.push((block, size));
    }
    zeros(&mut w, LIGHT_RECORD, 0x10);
    put(&mut w, 0x0051_07e8, LIGHT_RECORD);
    watch.push((LIGHT_RECORD, 0x10));
    zeros(&mut w, SCENE, 0x100);
    put(&mut w, 0x004d_e2f4, SCENE);
    // The scene's count word is in play: the deactivate decrements it.
    put16(&mut w, SCENE + 4, 6);
    w.push((SCENE + 0x80, vec![(r.next() & 0xff) as u8, (r.next() & 0xff) as u8]));
    watch.push((SCENE, 0x100));
    put16(&mut w, BSP, (r.next() & 0xffff) as u16);

    // The callbacks: the table's three entries (new `+0`, dispose `+4`) and
    // a list of two nodes (`+0x18`, `+0x1c`, next `+0xc4`), each a stub.
    let mut stubs = vec![
        // The objects array's own `delete_all` is the table's (`ObjectTable::delete_all`).
        Stub { ported_esi: Some(ARRAY), ..Stub::new(addr::DELETE_ALL, 0, 0, 0) },
        Stub::new(addr::LIGHTS_PASS_FIRST, 0, 0, 0),
        Stub::new(addr::LIGHTS_PASS_LAST, 0, 0, 0),
        Stub::new(addr::PHYSICS_LEAVE, 1, 4, 0),
        Stub::new(addr::BODY_LEAVE, 1, 4, 0),
        Stub::new(addr::CLUSTER_LEAVE, 0, 0, 0),
        Stub::new(addr::LOCATE, 1, 4, 0),
        Stub::new(addr::ENTER, 2, 8, 0),
        Stub::new(addr::CLUSTER_ENTER, 0, 0, 0),
        Stub::new(addr::AFTER_ENTER, 0, 0, 0),
        Stub::new(addr::DISPOSE_OBJECT, 1, 4, 0),
    ];
    let mut cb = CALLBACKS;
    let mut callback = |stubs: &mut Vec<Stub>| {
        let at = cb;
        cb += 0x10;
        stubs.push(Stub::new(at, 0, 0, 0));
        at
    };
    for i in 0..3 {
        let entry = 0x0046_74a4 + 0x38 * i;
        // One entry in three has no callback of either kind.
        let (new, dispose) = if r.next() % 3 == 0 { (0, 0) } else { (callback(&mut stubs), callback(&mut stubs)) };
        put(&mut w, entry, new);
        put(&mut w, entry + 4, dispose);
    }
    let (first, second) = (NODES, NODES + 0x100);
    put(&mut w, 0x004e_0330, first);
    for (node, next) in [(first, second), (second, 0)] {
        zeros(&mut w, node, 0xc8);
        let (new, dispose) = (callback(&mut stubs), callback(&mut stubs));
        put(&mut w, node + 0x18, new);
        put(&mut w, node + 0x1c, dispose);
        put(&mut w, node + 0xc4, next);
    }
    Fixture { writes: w, watch, stubs }
}

/// A slot as the typed entry the harness calls: the process's table is the
/// case's array read in, as the driver finds it.
fn entry(run: fn(Cx) -> NativeFuture) -> Box<EntryFn> {
    Box::new(move |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            let table = cx
                .read(|m| ObjectTable::import(m))
                .unwrap_or_else(|e| panic!("the case's array does not import: {e:?}"))
                .expect("the case holds an array");
            *lock_objects(&OBJECT_TABLE) = table;
            run(cx).await;
            Ok(Ret::new(0, 0))
        })
    })
}

fn run_case(name: &str, point: u32, run: fn(Cx) -> NativeFuture, valid: bool) {
    // New map resets the table in Rust and stubs the guest's `delete_all`, so
    // the objects' memory differs by design there (the unit tests check the
    // reset); the case compares every other byte and the call log.
    let objects_kept = point != addr::NEW_MAP;
    let _one = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    let mut seeded = 0;
    for seed in 1..=24u32 {
        let mut f = fixture(seed, valid);
        if !objects_kept {
            f.watch.retain(|&(at, _)| at >= ARRAYS);
        }
        let case = Case {
            point,
            writes: &f.writes,
            regs: Default::default(),
            stack: &[],
            stubs: &f.stubs,
            watch: &f.watch,
        };
        // The slots return whatever the last callee left in `eax`; no driver reads it.
        if !check_masked(&format!("{name}, seed {seed}"), &case, &*entry(run), 0) {
            return;
        }
        seeded += 1;
    }
    assert_eq!(seeded, 24);
}

#[test]
fn objects_new_map_matches_lifted() {
    let _retail = sim_objects::object_names::at(sim_objects::limits::ObjectLimits::RETAIL.names);
    run_case("0xb69d0", addr::NEW_MAP, engine::lifecycle_objects::new_map, true);
}

#[test]
fn objects_dispose_map_matches_lifted() {
    run_case("0xb6ab0, valid", addr::DISPOSE_MAP, engine::lifecycle_objects::dispose_map, true);
    run_case("0xb6ab0, invalid", addr::DISPOSE_MAP, engine::lifecycle_objects::dispose_map, false);
}

#[test]
fn objects_activate_bsp_matches_lifted() {
    run_case("0xb6bb0", addr::ACTIVATE_BSP, engine::lifecycle_objects::activate_bsp, true);
}

#[test]
fn objects_deactivate_bsp_matches_lifted() {
    run_case("0xb6c50", addr::DEACTIVATE_BSP, engine::lifecycle_objects::deactivate_bsp, true);
}
