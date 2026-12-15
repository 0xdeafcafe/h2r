//! The panes' numbering against the lifted `0x185630` on retail data
//! (`crate::lifted_diff`, which needs the base XBE): every call with its
//! registers and arguments, the number tables, the pairs, the groups and
//! the sync record. Then the same panes on a wide map, whose header is
//! empty, against the guest BSP's numbering.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, Writes, check_image, put};
use guest_layout::entry::{Regs, testing};
use guest_layout::testing::FakeGuest;

const W: u32 = 0x0068_0000;
const HEADER: u32 = W;
const SURFACES_AT: u32 = W + 0x100;
const SBSP: u32 = W + 0x400;
const CLUSTERS: u32 = W + 0x600;
const LIST: u32 = W + 0x700;
const DEFINITIONS: u32 = W + 0x800;
const PLACEMENTS: u32 = W + 0xa00;
const DEFINITION_SURFACES: u32 = W + 0xc00;
const GAME_AT: u32 = W + 0x1000;
const NETWORK_AT: u32 = W + 0x1100;
const KINDS: u32 = W + 0x1180;
const BASE: u32 = W + 0x1200;
const OBJECT: u32 = W + 0x1400;
const TABLE: u32 = W + 0x1440;
/// The sync list, and the record handle 2 names.
const SYNC_LIST: u32 = BASE + 0x2098;
const HANDLE: u32 = 0x0001_0002;
const RECORD: u32 = SYNC_LIST + (2 << 5) + 0x14;
/// The object's methods (any address: stubs).
const V48: u32 = 0x0030_3000;
const V4C: u32 = 0x0030_4000;
const V10: u32 = 0x0030_5000;
/// The tables `0x185630` writes, from the count to the pairs' end.
const TABLES: u32 = NUMBERS;
const TABLES_LEN: u32 = 0x004e_d280 - NUMBERS;

/// A surface's flags and pane.
type Surface = (u8, u8);

/// What a case varies.
#[derive(Clone)]
struct Scene {
    mode: u8,
    state: u32,
    handle: u32,
    structure: Vec<Surface>,
    /// Group 0's handle before the call, and the structure pane 3's number.
    live: Option<(u32, u8)>,
    /// Group 7's handle before the call: a pane with no number reads it.
    group7: u32,
}

fn scene(mode: u8) -> Scene {
    Scene { mode, state: 4, handle: HANDLE, structure: vec![(8, 3), (8, 3), (0, 5), (8, 4)], live: None, group7: NONE }
}

fn h(w: &mut Writes, at: u32, v: &[u16]) {
    w.push((at, v.iter().flat_map(|x| x.to_le_bytes()).collect()));
}

fn words(w: &mut Writes, at: u32, v: &[u32]) {
    w.push((at, v.iter().flat_map(|x| x.to_le_bytes()).collect()));
}

fn surfaces(w: &mut Writes, at: u32, s: &[Surface]) {
    let bytes = s.iter().flat_map(|&(flags, pane)| [0, 0, 0, 0, flags, pane, 0, 0]).collect();
    w.push((at, bytes));
}

fn writes(s: &Scene, structure_header: u32) -> Writes {
    let mut w = Writes::new();
    words(&mut w, HEADER + 0x28, &[s.structure.len() as u32, SURFACES_AT]);
    surfaces(&mut w, SURFACES_AT, &s.structure);
    // One cluster listing instances 0, 1 and 0 again.
    put(&mut w, SBSP + 0x9c, 1);
    put(&mut w, SBSP + 0xa0, CLUSTERS);
    put(&mut w, SBSP + 0x13c, DEFINITIONS);
    put(&mut w, SBSP + 0x144, PLACEMENTS);
    words(&mut w, CLUSTERS + 0x98, &[3, LIST]);
    h(&mut w, LIST, &[0, 1, 0]);
    // Placement i is definition i: definition 0 has panes 0 and 1, 1 has
    // pane 2 and an unflagged surface.
    let defs: [&[Surface]; 2] = [&[(8, 0), (8, 1)], &[(0, 6), (8, 2)]];
    for (i, d) in defs.iter().enumerate() {
        let i = i as u32;
        h(&mut w, PLACEMENTS + 0x58 * i + 0x34, &[i as u16]);
        let at = DEFINITION_SURFACES + 0x40 * i;
        words(&mut w, DEFINITIONS + 0xc8 * i + 0x98, &[d.len() as u32, at]);
        surfaces(&mut w, at, d);
    }
    w.push((GAME_AT + 0xc, vec![s.mode]));
    words(&mut w, NETWORK_AT + 4, &[BASE, s.state]);
    put(&mut w, SYNC_LIST + 0x10, KINDS);
    put(&mut w, KINDS + 4 + 4, OBJECT);
    h(&mut w, RECORD + 4, &[1]);
    words(&mut w, RECORD + 0x10, &[0x11, 0x22, 0x33, 0x44]);
    put(&mut w, OBJECT, TABLE);
    put(&mut w, TABLE + 0x10, V10);
    words(&mut w, TABLE + 0x48, &[V48, V4C]);
    // The tables as `0x185a70` leaves them, a stale count and groups made.
    let mut t = vec![0xffu8; TABLES_LEN as usize];
    t[..8].copy_from_slice(&[0x77, 0, 0, 0, 2, 0, 0, 0]);
    if let Some((handle, number)) = s.live {
        t[(GROUPS - TABLES) as usize..][..4].copy_from_slice(&handle.to_le_bytes());
        t[(STRUCTURE_NUMBERS + 3 - TABLES) as usize] = number;
    }
    t[(GROUPS + 28 - TABLES) as usize..][..4].copy_from_slice(&s.group7.to_le_bytes());
    w.push((TABLES, t));
    put(&mut w, STRUCTURE_BSP, structure_header);
    put(&mut w, STRUCTURE, SBSP);
    put(&mut w, GAME, GAME_AT);
    put(&mut w, NETWORK, NETWORK_AT);
    w
}

fn stubs(s: &Scene) -> Vec<Stub> {
    vec![
        Stub::new(GROUP_NEW, 0, 0, 0),
        Stub::new(SYNC_NEW, 2, 8, s.handle),
        Stub::new(V48, 3, 12, 0),
        Stub::new(V4C, 4, 16, 0),
        Stub::new(V10, 0, 0, 5),
    ]
}

const WATCH: &[(u32, u32)] = &[(TABLES, TABLES_LEN), (RECORD, 0x20), (SYNC_LIST + (2 << 5) + 0x1c, 4)];

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(pane_numbers_entry(cx))
}

fn case_of(name: &str, s: &Scene) -> bool {
    let w = writes(s, HEADER);
    let stubs = stubs(s);
    let case = Case { point: points::PANE_NUMBERS.base, writes: &w, regs: Regs::default(), stack: &[], stubs: &stubs, watch: WATCH };
    check_image(name, &case, &entry, 0)
}

#[test]
fn panes_are_numbered_as_retail_numbers_them() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    case_of("mode 4: a pane once, the groups cleared at the end", &scene(4));
    case_of("mode 1: each surface renumbers its pane", &scene(1));
    case_of("mode 5, state 4: no structure pane, an instance's group gets a sync record", &Scene { structure: vec![], ..scene(5) });
    case_of("mode 5, no record", &Scene { structure: vec![], handle: NONE, ..scene(5) });
    case_of("mode 5, state 3", &Scene { structure: vec![], state: 3, ..scene(5) });
    case_of("a live group keeps its pane's number", &Scene { live: Some((0x1234, 0)), ..scene(1) });
    case_of("a live group 7: no pane without a number takes one", &Scene { group7: 0x5678, ..scene(1) });
    let many: Vec<Surface> = (0..40).map(|b| (8, b)).collect();
    case_of("forty panes: a second group", &Scene { structure: many, ..scene(4) });
}

/// A typed run over the scene with the structure header `header`.
fn run_typed(s: &Scene, header: u32) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(W, 0x4000).map(STACK - 0x3000, 0x3800).map(0x004c_0000, 0x3_0000);
    for (at, bytes) in writes(s, header) {
        g.put(at, &bytes);
    }
    let stubs = stubs(s);
    let run = testing::run(&entry, g, Regs { esp: STACK, ..Regs::default() }, |c, _| {
        let stub = stubs.iter().find(|st| st.target == c.target).unwrap_or_else(|| panic!("no stub {:#x}", c.target));
        Regs { eax: stub.eax, ..Regs::default() }
    });
    run.result.expect("the numbering returns");
    run.guest
}

/// On a wide map the structure's header is empty: its panes are numbered
/// from the wide BSP, as the same surfaces on a guest BSP are.
#[test]
fn on_a_wide_map_the_structure_s_panes_are_numbered_from_the_wide_bsp() {
    let _one = crate::lifted_diff::WIDE_LEVEL.lock().unwrap_or_else(|e| e.into_inner());
    // The wide level's BSP: panes 3, 3 and 4 (`sim_glass::tests::bsp_writes`).
    let s = Scene { structure: vec![(8, 3), (8, 3), (8, 4)], ..scene(4) };
    let guest = run_typed(&s, HEADER);
    sim_collision::wide_level::install(crate::sim_glass::tests::wide_level());
    let wide = std::panic::catch_unwind(|| run_typed(&s, crate::sim_glass::tests::WIDE_HEADER));
    sim_collision::wide_level::install(sim_collision::wide_level::WideLevel::new());
    let wide = wide.unwrap_or_else(|e| std::panic::resume_unwind(e));
    for &(at, len) in WATCH {
        assert_eq!(wide.bytes(at, len as usize).unwrap(), guest.bytes(at, len as usize).unwrap(), "{at:#x}");
    }
    let byte = |at: u32| wide.bytes(at, 1).unwrap()[0];
    assert_eq!((byte(STRUCTURE_NUMBERS + 3), byte(STRUCTURE_NUMBERS + 4)), (0, 1), "panes 3 and 4 numbered");
    assert_eq!(wide.bytes(NUMBERS, 1).unwrap(), [5], "two structure panes and three of the instances");
}
