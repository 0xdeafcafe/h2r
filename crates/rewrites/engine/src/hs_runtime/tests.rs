//! The VM's world queries answered from invented guest memory.
use super::*;
use guest_layout::testing::FakeGuest;

const TIME: u32 = 0x0052_0000;
const SEEDS: u32 = 0x0052_1000;
const GAME: u32 = 0x0052_2000;
const NAMES: u32 = 0x0052_3000;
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
        .map(NAMES, 0x1000)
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
fn object_names_and_types_read_the_guest_tables() {
    let mut g = guest();
    let mut e = engine(&mut g);
    assert_eq!(e.object_from_name(3), 0x1234_5678);
    assert_eq!(e.object_from_name(-1), u32::MAX);
    assert_eq!(e.object_from_name(0x280), u32::MAX);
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
