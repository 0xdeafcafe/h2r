//! The VM's world queries answered from invented guest memory.
use super::*;
use guest_layout::testing::FakeGuest;

const TIME: u32 = 0x0052_0000;
const SEEDS: u32 = 0x0052_1000;
const GAME: u32 = 0x0052_2000;
const NAMES: u32 = 0x0053_0000;
const VARS: u32 = 0x0052_4000;
const DESCRIPTORS: u32 = 0x0052_5000;
const L: u32 = 0x0060_0000;
const L_BITS: u32 = 0x0060_0800;
const L_DATA: u32 = 0x0060_1000;
const N: u32 = 0x0061_0000;
const N_BITS: u32 = 0x0061_0800;
const N_DATA: u32 = 0x0061_1000;
const O: u32 = 0x0062_0000;
const O_BITS: u32 = 0x0062_0800;
const O_DATA: u32 = 0x0062_1000;
const BODIES: u32 = 0x0063_0000;
const NODE: u32 = 0x10;

fn pool(g: &mut FakeGuest, at: u32, bits: u32, data: u32, size: u32, live: u32) {
    g.map(at, 0x1000).map(data, 0x1000);
    g.put_u32(at + layout::MAXIMUM_COUNT, 32)
        .put_u32(at + layout::ELEMENT_SIZE, size)
        .put_u32(at + layout::HIGH_WATER, live)
        .put_u32(at + layout::ACTIVE_COUNT, live)
        .put_u32(at + layout::DATA, data)
        .put_u32(at + layout::BITMAP, bits)
        .put_u32(at + layout::NEXT_SALT, 0x8000 + live);
    if live > 0 {
        g.put_u32(bits, (1u32 << live) - 1);
    }
    for i in 0..live {
        g.put_u16(data + size * i, 0x8000 + i as u16);
    }
}

#[test]
fn store_hook_results_reach_the_vm_before_the_next_expression() {
    let mut guest = FakeGuest::new();
    guest.map(VARS, 0x1000);
    let first_value = VARS + 12;
    let mut scenario = [Cell(0xffff_0000), Cell::ZERO, Cell::NONE];
    let mut memory = StoreMemory { guest: &mut guest, first_value, scenario: &mut scenario };
    // Command status, actor handle and a one-byte flag. A write to an
    // external, a datum header or the adjacent pool must stay guest-only.
    memory.set_u16(first_value, 3).unwrap();
    memory.set_u32(first_value + 8, 0xe45c_01e9).unwrap();
    memory.set_u8(first_value + 16, 0).unwrap();
    memory.set_u32(first_value - 8, 5).unwrap();
    memory.set_u32(first_value + 4, 9).unwrap();
    memory.set_u32(first_value + 24, 11).unwrap();
    assert_eq!(memory.u16(first_value).unwrap(), 3);
    assert_eq!(memory.u32(first_value + 24).unwrap(), 11);
    assert_eq!(scenario, [Cell(0xffff_0003), Cell(0xe45c_01e9), Cell(0xffff_ff00)]);
}

fn guest() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(0x004f_5000, 0x1000)
        .map(0x004d_e000, 0x1000)
        .map(0x004e_0000, 0x10000)
        .map(0x0051_0000, 0x1000)
        .map(0x0047_3000, 0x1000)
        .map(TIME, 0x1000)
        .map(SEEDS, 0x1000)
        .map(GAME, 0x2000)
        .map(NAMES, 0x2000)
        .map(VARS, 0x1000)
        .map(DESCRIPTORS, 0x1000)
        .map(BODIES, 0x1000);
    g.put_u32(points::GAME_TIME.base, TIME).put_u32(TIME + 8, 77).put_u16(TIME + 2, 60);
    g.put_u32(points::RANDOM_SEEDS.base, SEEDS).put_u32(SEEDS, 5);
    g.put_u32(GAME_GLOBALS, GAME).put_u8(GAME + SLEEP_GATE, 1);
    g.put_u32(OBJECT_NAMES, NAMES).put_u32(NAMES + 4 * 3, 0x1234_5678);
    g.put_u32(LISTS, L).put_u32(NODES, N).put_u32(OBJECTS, O);
    pool(&mut g, L, L_BITS, L_DATA, LIST, 0);
    pool(&mut g, N, N_BITS, N_DATA, NODE, 0);
    // Two objects: slot 0 a biped (type 0), slot 1 a vehicle (type 1).
    pool(&mut g, O, O_BITS, O_DATA, 12, 2);
    for (slot, ty) in [(0u32, 0u8), (1, 1)] {
        let body = BODIES + slot * 0x200;
        g.put_u32(O_DATA + slot * 12 + 8, body).put_u8(body + TYPE, ty);
    }
    g
}

fn engine(g: &mut FakeGuest) -> GuestEngine<'_> {
    GuestEngine::new(g).unwrap()
}

#[test]
fn the_clock_the_sleep_gate_and_the_seed_come_from_the_game() {
    let mut g = guest();
    let mut e = engine(&mut g);
    assert_eq!((e.game_time(), e.tick_rate(), e.sleeps_yield()), (77, 60, true));
    *e.random_seed() = 99;
    assert_eq!(e.finish(()), Ok(()));
    assert_eq!(g.u32(SEEDS).unwrap(), 99);
    g.put_u8(GAME + SLEEP_GATE, 0);
    assert!(!engine(&mut g).sleeps_yield());
}

#[test]
fn an_object_name_is_found_up_to_the_table_end() {
    let mut g = guest();
    g.put_u32(NAMES + 4 * 1351, 0x8765_4321);
    let mut e = engine(&mut g);
    let _ours = sim_objects::object_names::at(0x800);
    assert_eq!(e.object_from_name(1351), 0x8765_4321);
    assert_eq!(e.object_from_name(0x800), u32::MAX);
    let _retail = sim_objects::object_names::at(0x280);
    assert_eq!(e.object_from_name(1351), u32::MAX);
    assert_eq!(e.object_from_name(0x280), u32::MAX);
}

#[test]
fn object_names_and_types_read_the_guest_tables() {
    let mut g = guest();
    let mut e = engine(&mut g);
    assert_eq!(e.object_from_name(3), 0x1234_5678);
    assert_eq!(e.object_from_name(-1), u32::MAX);
    assert_eq!(e.object_type(0x8001_0001), Some(1));
    assert_eq!(e.object_type(0x8000_0000), Some(0));
    assert_eq!(e.object_type(0x7fff_0001), None, "the wrong salt");
    assert_eq!(e.object_type(u32::MAX), None);
}

#[test]
fn a_new_object_list_chains_its_nodes_and_counts_references() {
    let mut g = guest();
    let mut e = engine(&mut g);
    let list = e.object_list_new(&[0x8000_0000, 0x8001_0001]);
    assert_eq!(list, 0x8000_0000);
    e.object_list_reference(list, 1);
    e.object_list_reference(list, 1);
    e.object_list_reference(list, -1);
    assert_eq!(g.u16(L_DATA + REFERENCES).unwrap(), 1);
    assert_eq!(g.u16(L_DATA + COUNT).unwrap(), 2);
    // The head is the last object put on; its next is the first.
    let head = g.u32(L_DATA + FIRST).unwrap();
    assert_eq!(head, 0x8001_0001);
    assert_eq!(g.u32(N_DATA + NODE * 1 + NODE_OBJECT).unwrap(), 0x8001_0001);
    assert_eq!(g.u32(N_DATA + NODE * 1 + NODE_NEXT).unwrap(), 0x8000_0000);
    assert_eq!(g.u32(N_DATA + NODE_OBJECT).unwrap(), 0x8000_0000);
    assert_eq!(g.u32(N_DATA + NODE_NEXT).unwrap(), u32::MAX);
}

#[test]
fn a_stored_global_marks_its_objects() {
    let mut g = guest();
    let mut e = engine(&mut g);
    e.global_stored(HsType::UNIT, Cell(0x8001_0001));
    assert_eq!(g.u32(BODIES + 0x200 + FLAGS).unwrap(), MARKED);
    assert_eq!(g.u32(BODIES + FLAGS).unwrap(), 0);
    let mut e = engine(&mut g);
    let list = e.object_list_new(&[0x8000_0000]);
    e.global_stored(HsType::OBJECT_LIST, Cell(list));
    assert_eq!(g.u32(BODIES + FLAGS).unwrap(), MARKED);
}

#[test]
fn external_globals_read_and_write_their_variables_by_width() {
    let mut g = guest();
    // External 0 a byte, 1 a word, 2 a long, 3 unbound.
    for (i, var) in [(0u32, VARS), (1, VARS + 4), (2, VARS + 8), (3, 0)] {
        g.put_u32(EXTERNAL_TABLE + 4 * i, DESCRIPTORS + 8 * i).put_u32(DESCRIPTORS + 8 * i + 4, var);
    }
    g.put_u8(VARS, 7).put_u16(VARS + 4, 0x1234).put_u32(VARS + 8, 0xdead_beef);
    let mut e = engine(&mut g);
    assert_eq!(e.external_global_read(0, HsType::BOOLEAN), Some(Cell(7)));
    assert_eq!(e.external_global_read(1, HsType::SHORT), Some(Cell(0x1234)));
    assert_eq!(e.external_global_read(2, HsType::LONG), Some(Cell(0xdead_beef)));
    assert_eq!(e.external_global_read(3, HsType::LONG), None, "a null pointer reads as the default");
    e.external_global_write(0, HsType::BOOLEAN, Cell(1));
    e.external_global_write(1, HsType::SHORT, Cell(0xffff_0042));
    e.external_global_write(2, HsType::LONG, Cell(9));
    e.external_global_write(3, HsType::LONG, Cell(9));
    assert_eq!((g.u8(VARS).unwrap(), g.u16(VARS + 4).unwrap(), g.u32(VARS + 8).unwrap()), (1, 0x42, 9));
}

#[test]
fn a_memory_fault_in_a_query_is_reported_at_the_segment_end() {
    let mut g = guest();
    g.put_u32(OBJECT_NAMES, 0x7000_0000);
    let mut e = engine(&mut g);
    assert_eq!(e.object_from_name(1), 0);
    assert!(e.finish(()).is_err());
}

// The Rust builtin bodies over invented memory. Each is checked against its
// lifted evaluator in `sim_bridge::sim_native::hs_builtin_differential`.

const PLAYER_POOL: u32 = 0x0064_0000;
const PLAYER_BITS: u32 = 0x0064_0800;
const PLAYER_DATA: u32 = 0x0064_1000;

fn builtin(g: &mut FakeGuest, evaluate: u32, arguments: &[Cell]) -> Cell {
    let call = EngineCall {
        index: 0,
        name: None,
        evaluate,
        return_type: HsType::VOID,
        parameters: &[],
        arguments,
        thread: 0,
    };
    builtins::run(g, &call).expect("a Rust body").done().expect("no fault")
}

#[test]
fn custom_animation_list_checks_each_unit_before_starting() {
    use guest_layout::entry::Regs;
    use std::task::{Context, Poll, Waker};

    let mut g = guest();
    let eval = 0x002a_36e0;
    let empty = engine(&mut g).object_list_new(&[]);
    assert_eq!(builtin(&mut g, eval, &[Cell(empty), Cell::NONE, Cell(7), Cell(1)]), Cell(1));
    // Slot zero is scenery. A stale handle and that scenery both skip
    // the graph check. A live vehicle or biped must reject a missing graph.
    g.put_u8(O_DATA + 3, 6).put_u8(O_DATA + 12 + 3, 1);
    let list = engine(&mut g).object_list_new(&[0x8000_0000, 0x9001_0001]);
    let call = EngineCall {
        index: 205,
        name: None,
        evaluate: eval,
        return_type: HsType::BOOLEAN,
        parameters: &[],
        arguments: &[Cell(list), Cell::NONE, Cell(7), Cell(1)],
        thread: 0,
    };
    let Some(Outcome::Animate(request)) = builtins::run(&mut g, &call) else {
        panic!("the whole list must reach the animation driver");
    };
    assert_eq!(
        request,
        Animation::StartList { objects: vec![0x9001_0001, 0x8000_0000], graph: u32::MAX, name: 7, boolean: 1 }
    );
    let cx = Cx::new(Mutex::new(g), Regs::default());
    let finish = |request| {
        let mut fut = std::pin::pin!(animation::run(&cx, 0, request));
        fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    };
    assert_eq!(finish(request), Poll::Ready(1));
    cx.write(|m| m.set_u8(O_DATA + 3, 0)).unwrap();
    for unit in [0x8001_0001, 0x8000_0000] {
        let start = Animation::StartList { objects: vec![unit], graph: u32::MAX, name: 7, boolean: 1 };
        assert_eq!(finish(start), Poll::Ready(0));
    }
}

#[test]
fn list_get_and_list_count_walk_the_chain_from_its_head() {
    let mut g = guest();
    let list = engine(&mut g).object_list_new(&[10, 20, 30]);
    // The head is the last object put on.
    for (index, want) in [(0, 30), (1, 20), (2, 10), (3, u32::MAX), (9, u32::MAX), (-4i16, 30)] {
        let got = builtin(&mut g, 0x002a_1010, &[Cell(list), Cell(index as u16 as u32)]);
        assert_eq!(got, Cell(want), "index {index}");
    }
    assert_eq!(builtin(&mut g, 0x002a_1060, &[Cell(list)]), Cell(3));
    assert_eq!(builtin(&mut g, 0x002a_1010, &[Cell(u32::MAX), Cell(0)]), Cell(u32::MAX));
    assert_eq!(builtin(&mut g, 0x002a_1010, &[Cell(u32::MAX), Cell(2)]), Cell(u32::MAX));
    assert_eq!(builtin(&mut g, 0x002a_1060, &[Cell(u32::MAX)]), Cell(0));
}

#[test]
fn players_lists_the_units_of_the_players_that_have_one() {
    let mut g = guest();
    pool(&mut g, PLAYER_POOL, PLAYER_BITS, PLAYER_DATA, 0x21c, 3);
    g.put_u32(crate::players_phases::PLAYERS, PLAYER_POOL);
    for (slot, unit) in [(0u32, 0x8000_0000u32), (1, u32::MAX), (2, 0x8001_0001)] {
        g.put_u32(PLAYER_DATA + 0x21c * slot + crate::players_phases::UNIT, unit);
    }
    let list = builtin(&mut g, 0x002a_0d10, &[]);
    assert_eq!(builtin(&mut g, 0x002a_1060, &[list]), Cell(2));
    assert_eq!(builtin(&mut g, 0x002a_1010, &[list, Cell(0)]), Cell(0x8001_0001));
    assert_eq!(builtin(&mut g, 0x002a_1010, &[list, Cell(1)]), Cell(0x8000_0000));
}

#[test]
fn health_and_shield_read_the_body_unless_dead_or_missing() {
    let mut g = guest();
    g.put_u32(BODIES + 0xec, 0x3f40_0000).put_u32(BODIES + 0xf0, 0x3e80_0000);
    g.put_u32(BODIES + 0x200 + 0xec, 0x4000_0000).put_u8(BODIES + 0x200 + 0x10a, 4);
    let object = |h: u32| [Cell(h)];
    assert_eq!(builtin(&mut g, 0x002a_1a20, &object(0x8000_0000)), Cell(0x3f40_0000));
    assert_eq!(builtin(&mut g, 0x002a_1a90, &object(0x8000_0000)), Cell(0x3e80_0000));
    assert_eq!(builtin(&mut g, 0x002a_1a20, &object(0x8001_0001)), Cell(0), "flag bit 2 answers zero");
    assert_eq!(builtin(&mut g, 0x002a_1a20, &object(u32::MAX)), Cell(0xbf80_0000), "no object: -1.0");
    assert_eq!(builtin(&mut g, 0x002a_1a20, &object(0x7fff_0000)), Cell(0xbf80_0000), "the wrong salt");
}

#[test]
fn device_position_reads_by_index_alone() {
    let mut g = guest();
    g.put_u32(BODIES + 0x200 + 0x140, 0x3f00_0000);
    assert_eq!(builtin(&mut g, 0x002a_4850, &[Cell(0x1234_0001)]), Cell(0x3f00_0000));
    assert_eq!(builtin(&mut g, 0x002a_4850, &[Cell(u32::MAX)]), Cell(0));
}

#[test]
fn a_unit_is_in_a_vehicle_when_its_seat_word_is_not_minus_one() {
    let mut g = guest();
    g.put_u16(BODIES + 0x1fc, 0xffff).put_u16(BODIES + 0x200 + 0x1fc, 2);
    assert_eq!(builtin(&mut g, 0x002a_3ce0, &[Cell(0x8000_0000)]), Cell(0));
    assert_eq!(builtin(&mut g, 0x002a_3ce0, &[Cell(0x8001_0001)]), Cell(1));
    assert_eq!(builtin(&mut g, 0x002a_3ce0, &[Cell(u32::MAX)]), Cell(0));
}

#[test]
fn the_game_queries_read_the_game_globals() {
    let mut g = guest();
    g.map(0x0046_8000, 0x1000).put_u16(0x0046_86c4, 5);
    assert_eq!(builtin(&mut g, 0x002a_95c0, &[]), Cell(5));
    for (mode, held, want_difficulty, want_coop) in [(1u32, 3u16, 3u32, 1u32), (1, 0, 1, 1), (2, 3, 1, 0)] {
        g.put_u32(GAME + 8, mode).put_u16(GAME + 0x132, held).put_u8(GAME + 0x134, 1);
        assert_eq!(builtin(&mut g, 0x002a_8d30, &[]), Cell(want_difficulty), "mode {mode} held {held}");
        assert_eq!(builtin(&mut g, 0x002a_9a30, &[]), Cell(want_coop), "mode {mode}");
    }
    g.put_u32(GAME + 8, 1).put_u8(GAME + 0x134, 0);
    assert_eq!(builtin(&mut g, 0x002a_9a30, &[]), Cell(0));
}

#[test]
fn the_engine_answers_a_ported_builtin_in_its_segment_and_parks_the_rest() {
    let mut g = guest();
    g.map(0x0046_8000, 0x1000).put_u16(0x0046_86c4, 9);
    let mut e = engine(&mut g);
    let call = |evaluate| EngineCall {
        index: 0,
        name: None,
        evaluate,
        return_type: HsType::SHORT,
        parameters: &[],
        arguments: &[],
        thread: 0,
    };
    assert_eq!(e.call(call(0x002a_95c0)), Ok(Cell(9)));
    // A hooked retail evaluator and one a feature bound outside the retail
    // range run in the guest; a retail one with no body is a gap, not parked.
    assert_eq!(e.call(call(0x002a_3200)), Err(EngineError::Pending));
    assert_eq!(e.call(call(0x0030_0000)), Err(EngineError::Pending));
}

// The volume-test fixture: a scenario block of trigger volumes, the
// object-name table, the tag-instance table, object 0's definition and
// model (two markers, `BEEF` and `CAFE`), and its node matrices. Object 0
// stands at (10,10,10) with node 0 scaled 2 at the origin and node 1 at
// unit scale at (5,5,5); object 1 at (100,100,100).

const SCENARIO_BLOCK: u32 = 0x0052_6000;
const VOLUME_BLOCK: u32 = 0x0052_7000;
const TAG_INSTANCE: u32 = 0x0052_8000;
const MARKER_BLOCK: u32 = 0x0052_9000;
const NODE_MATRIX_BLOCK: u32 = 0x0063_7000;
const BEEF: u32 = 0x0000_beef;
const CAFE: u32 = 0x0000_cafe;

fn put3(g: &mut FakeGuest, at: u32, v: [f32; 3]) {
    g.put_u32(at, v[0].to_bits())
        .put_u32(at + 4, v[1].to_bits())
        .put_u32(at + 8, v[2].to_bits());
}

fn node_matrix(g: &mut FakeGuest, at: u32, scale: f32, position: [f32; 3]) {
    g.put_u32(at, scale.to_bits());
    put3(g, at + 0x4, [1.0, 0.0, 0.0]);
    put3(g, at + 0x10, [0.0, 1.0, 0.0]);
    put3(g, at + 0x1c, [0.0, 0.0, 1.0]);
    put3(g, at + 0x28, position);
}

fn volume(
    g: &mut FakeGuest,
    index: u32,
    name: i16,
    marker: u32,
    center: [f32; 3],
    extents: [f32; 3],
) {
    let at = VOLUME_BLOCK + index * 0x44;
    g.put_u16(at + 4, name as u16).put_u32(at + 8, marker);
    put3(g, at + 0xc, [1.0, 0.0, 0.0]);
    put3(g, at + 0x18, [0.0, 0.0, 1.0]);
    put3(g, at + 0x24, center);
    put3(g, at + 0x30, extents);
}

/// The volumes: 0 static holding (10,10,10); 1 static holding nothing;
/// 2 attached to object 0 at `BEEF` (scale 2); 3 with an unknown marker;
/// 4 whose name has no object; 5 whose name is out of range; 6 attached
/// at `CAFE` (unit scale); 7 with a negative name.
fn volumes(g: &mut FakeGuest) {
    g.map(SCENARIO_BLOCK, 0x1000)
        .map(VOLUME_BLOCK, 0x1000)
        .map(TAG_INSTANCE, 0x1000)
        .map(MARKER_BLOCK, 0x1000)
        .map(NODE_MATRIX_BLOCK, 0x1000);
    g.put_u32(0x004e_0350, SCENARIO_BLOCK)
        .put_u32(SCENARIO_BLOCK + 0x10c, VOLUME_BLOCK);
    g.put_u32(NAMES, 0x8000_0000).put_u32(NAMES + 4, u32::MAX);
    g.put_u32(0x004e_3b44, TAG_INSTANCE);
    g.put_u32(TAG_INSTANCE + 8, TAG_INSTANCE + 0x100)
        .put_u32(TAG_INSTANCE + 0x18, TAG_INSTANCE + 0x200);
    g.put_u32(TAG_INSTANCE + 0x100 + 0x38, 0x8000_0001);
    g.put_u32(TAG_INSTANCE + 0x200 + 0x78, 2)
        .put_u32(TAG_INSTANCE + 0x200 + 0x7c, MARKER_BLOCK);
    g.put_u32(MARKER_BLOCK, BEEF)
        .put_u32(MARKER_BLOCK + 0x5c, CAFE);
    g.put_u32(BODIES, 0x8000_0000)
        .put_u16(BODIES + 0x116, 0x7000);
    node_matrix(g, NODE_MATRIX_BLOCK, 2.0, [0.0, 0.0, 0.0]);
    node_matrix(g, NODE_MATRIX_BLOCK + 0x34, 1.0, [5.0, 5.0, 5.0]);
    put3(g, BODIES + 0x30, [10.0, 10.0, 10.0]);
    put3(g, BODIES + 0x200 + 0x30, [100.0, 100.0, 100.0]);
    volume(g, 0, -1, 0, [0.0, 0.0, 0.0], [100.0, 100.0, 100.0]);
    volume(g, 1, -1, 0, [5.0, 5.0, 5.0], [3.0, 3.0, 3.0]);
    volume(g, 2, 0, BEEF, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(g, 3, 0, 0x1234, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(g, 4, 1, 0, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(g, 5, 0x300, 0, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
    volume(g, 6, 0, CAFE, [1.0, 1.0, 1.0], [8.0, 8.0, 8.0]);
    volume(g, 7, -2, 0, [1.0, 1.0, 1.0], [30.0, 30.0, 30.0]);
}

#[test]
fn volume_test_object_reads_the_volumes_world_matrix() {
    let mut g = guest();
    volumes(&mut g);
    let test = |g: &mut FakeGuest, v: i16, object: u32| {
        builtin(g, 0x002a_0e40, &[Cell(v as u16 as u32), Cell(object)])
    };
    assert_eq!(test(&mut g, 0, 0x8000_0000), Cell(1), "the static volume holds it");
    assert_eq!(test(&mut g, 0, 0x8001_0001), Cell(0), "object 1 is outside");
    assert_eq!(test(&mut g, 1, 0x8000_0000), Cell(0), "past the extents");
    assert_eq!(test(&mut g, 2, 0x8000_0000), Cell(1), "the scale-2 node divides");
    assert_eq!(test(&mut g, 6, 0x8000_0000), Cell(1), "the unit-scale node does not");
    assert_eq!(test(&mut g, 3, 0x8000_0000), Cell(0), "no such marker");
    assert_eq!(test(&mut g, 4, 0x8000_0000), Cell(0), "no object for the name");
    assert_eq!(test(&mut g, 5, 0x8000_0000), Cell(0), "the name is out of range");
    assert_eq!(test(&mut g, 7, 0x8000_0000), Cell(0), "a negative name");
    assert_eq!(test(&mut g, 0, u32::MAX), Cell(0), "no object");
    assert_eq!(test(&mut g, 0, 0x1234_0000), Cell(1), "the index alone names it");
}

#[test]
fn volume_test_objects_and_objects_all_walk_the_list() {
    let mut g = guest();
    volumes(&mut g);
    let list = engine(&mut g).object_list_new(&[0x8000_0000, 0x8001_0001]);
    for (v, any, all) in [(0u16, 1u32, 0u32), (1, 0, 0), (2, 1, 0), (3, 0, 0), (6, 1, 0)] {
        let args = [Cell(v as u32), Cell(list)];
        assert_eq!(builtin(&mut g, 0x002a_0ec0, &args), Cell(any), "any, volume {v}");
        assert_eq!(builtin(&mut g, 0x002a_0f20, &args), Cell(all), "all, volume {v}");
    }
    let empty = engine(&mut g).object_list_new(&[]);
    for none in [empty, u32::MAX] {
        let args = [Cell(0), Cell(none)];
        assert_eq!(builtin(&mut g, 0x002a_0ec0, &args), Cell(0), "any over nothing");
        assert_eq!(builtin(&mut g, 0x002a_0f20, &args), Cell(1), "all over nothing");
    }
}

/// Object 0 stands at the origin; object 1 rides it at node 1 (scaled 2
/// at (5,5,5)), its local position (1,1,1) — so at (7,7,7).
fn positions(g: &mut FakeGuest) {
    const RIDER_MATRICES: u32 = 0x0063_6000;
    g.map(0x0044_a000, 0x1000)
        .put_u32(0x0044_aed4, f32::MAX.to_bits());
    g.map(0x0045_d000, 0x1000)
        .put_u32(0x0045_dbcc, (-1.0f32).to_bits());
    g.map(RIDER_MATRICES, 0x1000);
    g.put_u32(BODIES + 0x14, u32::MAX);
    put3(g, BODIES + 0x64, [0.0, 0.0, 0.0]);
    g.put_u32(BODIES + 0x200 + 0x14, 0x8000_0000);
    g.put_u8(BODIES + 0x200 + 0x18, 1);
    put3(g, BODIES + 0x200 + 0x64, [1.0, 1.0, 1.0]);
    g.put_u16(BODIES + 0x116, (RIDER_MATRICES - BODIES) as u16);
    node_matrix(g, RIDER_MATRICES, 1.0, [0.0, 0.0, 0.0]);
    node_matrix(g, RIDER_MATRICES + 0x34, 2.0, [5.0, 5.0, 5.0]);
}

#[test]
fn objects_distance_takes_the_closest_list_object() {
    let mut g = guest();
    positions(&mut g);
    let both = engine(&mut g).object_list_new(&[0x8000_0000, 0x8001_0001]);
    let origin = engine(&mut g).object_list_new(&[0x8000_0000]);
    let want = ((49.0f64 + 49.0) + 49.0).sqrt() as f32;
    let distance = |g: &mut FakeGuest, list: u32, object: u32| {
        builtin(g, 0x002a_2820, &[Cell(list), Cell(object)])
    };
    assert_eq!(distance(&mut g, both, 0x8001_0001), Cell(0), "itself in the list");
    assert_eq!(distance(&mut g, origin, 0x8001_0001), Cell(want.to_bits()), "the parented one");
    assert_eq!(distance(&mut g, origin, 0x8000_0000), Cell(0), "the same object");
    let empty = engine(&mut g).object_list_new(&[]);
    assert_eq!(distance(&mut g, empty, 0x8000_0000), Cell((-1.0f32).to_bits()), "nothing in the list");
    assert_eq!(distance(&mut g, u32::MAX, 0x8000_0000), Cell((-1.0f32).to_bits()), "no list");
    assert_eq!(distance(&mut g, origin, u32::MAX), Cell((-1.0f32).to_bits()), "no object");
}

#[test]
fn a_sound_class_gain_gets_its_string_argument_at_the_scenario_string_data() {
    use crate::tick_phases::sound_classes::{FLOOR, NAMES, ROWS};
    const SCENARIO_RECORD: u32 = 0x0065_0000;
    const BLOB: u32 = 0x0065_1000;
    const CLASS_ROWS: u32 = 0x0066_0000;
    const NAME_TEXT: u32 = 0x0066_1000;
    const SECONDS: u32 = 0x0045_dc6c;
    let mut g = guest();
    g.map(SCENARIO_RECORD, 0x1000).map(BLOB, 0x1000).map(CLASS_ROWS, 0x1000).map(NAME_TEXT, 0x1000);
    g.map(NAMES, 0x200).map(ROWS, 0x10).map(FLOOR, 0x10).map(SECONDS, 0x10).map(points::SCENARIO.base, 4);
    g.put_u32(points::SCENARIO.base, SCENARIO_RECORD).put_u32(SCENARIO_RECORD + STRINGS, BLOB);
    g.put_u32(ROWS, CLASS_ROWS).put_f32(FLOOR, -60.0).put_f32(SECONDS, 1.0 / 30.0);
    // Class 1 is `device_machinery`, the rest are empty names.
    g.put(NAME_TEXT, b"device_machinery\0");
    for class in 0..0x36 {
        g.put_u32(NAMES + class * 4, NAME_TEXT + 0x100);
    }
    g.put_u32(NAMES + 4, NAME_TEXT);
    // The script's literal is its offset in the string blob.
    g.put(BLOB + 0x43f5, b"device_machinery\0");
    let call = |g: &mut FakeGuest| {
        let arguments = [Cell(0x43f5), Cell(1.0f32.to_bits()), Cell(15)];
        let call = EngineCall {
            index: 0,
            name: None,
            evaluate: 0x002a_a2c0,
            return_type: HsType::VOID,
            parameters: &[HsType::STRING.0, HsType::REAL.0, HsType::SHORT.0],
            arguments: &arguments,
            thread: 0,
        };
        builtins::run(g, &call).expect("a Rust body").done()
    };
    call(&mut g).expect("the text is read at the string data's address, not at its offset");
    assert_eq!(g.u32(CLASS_ROWS + 0x10 + 8).unwrap(), (15.0f32 * (1.0f32 / 30.0)).to_bits(), "the matching class row fades");
    assert_eq!(g.u32(CLASS_ROWS + 8).unwrap(), 0, "another class does not");
}

#[test]
fn a_command_atom_stores_in_the_current_script_and_parks_its_thread() {
    const SCRIPTS: u32 = 0x0066_0000;
    let mut g = guest();
    g.map(0x0050_2000, 0x1000).map(SCRIPTS, 0x1000);
    g.put_u32(0x0050_2408, SCRIPTS).put_u32(SCRIPTS + 0x44, SCRIPTS + 0x100);
    g.put_u32(0x0050_240c, 4).put_u32(0x0050_2410, 2);
    let record = SCRIPTS + 0x100 + 2 * 0xd4;
    let go_to = |g: &mut FakeGuest, thread: u16| {
        let arguments = [Cell(0x0007_0003), Cell(2.5f32.to_bits())];
        let call = EngineCall {
            index: 0,
            name: None,
            evaluate: 0x002a_6f20,
            return_type: HsType::VOID,
            parameters: &[],
            arguments: &arguments,
            thread,
        };
        builtins::run(g, &call).expect("a Rust body").done().expect("no fault")
    };
    assert_eq!(go_to(&mut g, 6), Cell(0));
    assert_eq!(
        (g.u16(record + 4).unwrap(), g.u32(record + 0x28).unwrap(), g.u32(record + 8).unwrap()),
        (1, 0x0007_0003, 2.5f32.to_bits()),
        "cs_go_to: kind 1, the point, the real"
    );
    // The park is the calling thread's, taken once by the VM.
    assert!(!builtins::take_park(5));
    assert!(builtins::take_park(6));
    assert!(!builtins::take_park(6));
    // No script current: nothing stored, the thread parks all the same.
    g.put_u32(0x0050_2410, u32::MAX).put_u32(record + 0x28, 0);
    go_to(&mut g, 7);
    assert_eq!(g.u32(record + 0x28).unwrap(), 0);
    assert!(builtins::take_park(7));
}

// A map whose scripts do not read loads with scripts off (`start`).

#[test]
fn scripts_off_clears_the_thread_flag_and_closes_the_update_gate() {
    let mut g = FakeGuest::new();
    let pool = 0x0050_0000;
    g.map(0x004f_9000, 0x1000).map(pool, 0x1000);
    g.put_u32(THREADS, pool).put_u8(pool + THREADS_FLAG, 1).put_u8(crate::hs_update::ENABLED, 1);
    scripts_off(&mut g).unwrap();
    assert_eq!(g.u8(pool + THREADS_FLAG), Ok(0));
    assert_eq!(g.u8(crate::hs_update::ENABLED), Ok(0));
}

#[test]
fn the_header_summary_names_the_tables_a_failed_read_saw() {
    let mut g = FakeGuest::new();
    let scnr = 0x0900_0000;
    g.map(0x004f_5000, 0x1000).map(scnr, 0x400);
    g.put_u32(points::SCENARIO.base, scnr).put_u32(scnr + 0x238, 12).put_u32(scnr + 0x23c, 0x0900_0900);
    let text = header_summary(&g);
    assert!(text.contains("scenario at 0x09000000"), "{text}");
    assert!(text.contains("nodes 12 at 0x09000900"), "{text}");
    g.put_u32(points::SCENARIO.base, 0x7000_0000);
    assert!(header_summary(&g).contains("unreadable"));
}

#[test]
fn the_header_summary_says_where_the_loader_put_the_tags() {
    let mut g = FakeGuest::new();
    g.map(0x004e_3000, 0x1000).map(0x0054_7000, 0x2000).map(0x0055_a000, 0x1000);
    g.put_u32(LOADER_TABLE, 0x8006_15c0).put_u32(0x0055_aca8, 4);
    g.put_u32(LOADER_HEADER + 0x1c, 0x00b4_c000);
    for (i, b) in b"03a_oldmombasa\0".iter().enumerate() {
        g.put_u8(LOADER_HEADER + 0x198 + i as u32, *b);
    }
    g.put_u32(LOADER_BASE, TAG_BASE);
    let text = loader_summary(&g);
    assert!(text.contains("header 03a_oldmombasa"), "{text}");
    assert!(text.contains("loaded at 0x80061000 (at the tag base)"), "{text}");
    assert!(text.contains("tag table 0x800615c0, slot 0x4"), "{text}");
    // Another allocation below the map moves its tags; the loader does not
    // relocate them, and the line says so.
    g.put_u32(LOADER_BASE, 0x802a_b000);
    assert!(loader_summary(&g).contains("OFF the tag base"), "{}", loader_summary(&g));
}

/// The guest's thread records, cells and syntax array at their retail
/// sizes, with `cells` cells.
fn script_storage(cells: u32) -> FakeGuest {
    const THREAD_POOL: u32 = 0x0064_0000;
    const CELL_POOL: u32 = 0x0064_1000;
    const SYNTAX: u32 = 0x0064_2000;
    let mut g = FakeGuest::new();
    g.map(0x004f_9000, 0x1000).map(THREAD_POOL, 0x3000);
    g.put_u32(THREADS, THREAD_POOL).put_u32(GLOBALS, CELL_POOL).put_u32(hs_syntax::NODES, SYNTAX);
    g.put_u32(THREAD_POOL + layout::MAXIMUM_COUNT, 320)
        .put_u32(CELL_POOL + layout::MAXIMUM_COUNT, cells)
        .put_u32(SYNTAX + layout::BITMAP, SYNTAX + layout::HEADER_SIZE);
    g
}

/// One startup script and `globals` short globals sharing a root.
fn scenario_of(globals: usize) -> Scenario {
    let mut t = hs::fixture::Tables::new();
    let zero = t.value(7, 0);
    for i in 0..globals {
        t.global_definition(&format!("g{i}"), 7, zero);
    }
    let none = t.value(4, 0);
    t.script("main", 0, 4, none);
    t.scenario()
}

#[test]
fn the_guest_arrays_are_the_running_game_s_limits() {
    let retail = script_storage(3072);
    assert_eq!(guest_limits(&retail, &scenario_of(3)), Ok(VmLimits::RETAIL));

    // Past retail's cells: refused by name while the guest pool is retail's,
    // loaded once the load has sized it.
    let wide = scenario_of(2100);
    let refused = guest_limits(&retail, &wide).unwrap_err();
    assert!(refused.contains("global cells") && refused.contains("[0x4f9380]"), "{refused}");
    let sized = script_storage(EXTERNALS + 2100);
    let limits = guest_limits(&sized, &wide).unwrap();
    assert_eq!(limits.global_cells, EXTERNALS as usize + 2100);
    assert_eq!(limits.thread_slots, VmLimits::RETAIL.thread_slots);
}
