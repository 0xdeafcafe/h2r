//! The typed overlay selects against the lifted `1086e0` and `1087c0` on
//! one memory and one set of stub callees (`crate::lifted_diff`).

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::{EntryFn, Regs};

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEFINITION: u32 = 0x0060_2800;
const OBJECT: u32 = 0xe200_0001;

#[test]
fn path_link_passes_the_validated_data_and_object_in_their_registers() {
    use guest_layout::entry::{EntryFuture, testing};
    use guest_layout::testing::FakeGuest;

    const PATH_DATA: u32 = 0x0060_8000;
    let entry = |cx: Cx| -> EntryFuture {
        Box::pin(async move {
            SlotCalls::new(cx).path_link(OBJECT, PATH_DATA).await;
            Ok(Ret::new(0, 0))
        })
    };
    let mut guest = FakeGuest::new();
    guest.map(0x8000, 0x1000);
    let run = testing::run(&entry, guest, Regs { esp: 0x8800, ..Default::default() }, |call, _| {
        assert_eq!(call.target, PATH_LINK);
        assert_eq!(call.eax, Some(PATH_DATA));
        assert_eq!(call.edx, Some(OBJECT));
        assert!(call.args.is_empty());
        Regs::default()
    });
    assert!(run.result.is_ok());
    assert_eq!(run.calls.len(), 1);
}

const NONE: u32 = u32::MAX;
const GRAPH: u32 = 0x0abc_0005;
/// The animation block, at the manager word's offset from the body.
const MANAGER: u16 = 0x40;
const ANIM: u32 = BODY + MANAGER as u32;

struct Scene {
    object: u32,
    manager: u16,
    graph: u32,
    held: u32,
    /// What the find writes to the slot.
    found: u32,
    /// The find also drops the graph.
    drops_graph: bool,
    started: u32,
}

impl Scene {
    fn new() -> Self {
        Scene { object: OBJECT, manager: MANAGER, graph: GRAPH, held: 0x1100, found: 0x0007_0003, drops_graph: false, started: 0x2201 }
    }
}

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn writes(s: &Scene) -> Vec<(u32, Vec<u8>)> {
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (BODY + 0x12a, s.manager.to_le_bytes().to_vec()),
        (ANIM + 0x68, le(s.graph)),
        (ANIM + 0x70, le(0x0070_0070)),
        (ANIM + 0x74, le(0x0074_0074)),
        (ANIM + 0x78, le(0x0078_0078)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + 8, le(DEFINITION)),
        (TAGS + ((GRAPH & 0xffff) << 4) + 8, le(DEFINITION)),
        (TAGS + 0x8000 * 16 + 8, le(DEFINITION)),
    ]
}

fn stubs(s: &Scene) -> Vec<Stub> {
    vec![
        Stub::new(OVERLAY_HELD, 2, 8, s.held),
        Stub {
            effect: Some((STACK - 4, s.found)),
            second: s.drops_graph.then_some((ANIM + 0x68, NONE)),
            ..Stub::new(OVERLAY_FIND, 8, 32, 0x3333_3333)
        },
        Stub::new(OVERLAY_START, 5, 20, s.started),
        Stub::new(MARK_CHAIN, 0, 0, 0x5555_5500),
    ]
}

fn position(cx: Cx) -> EntryFuture {
    Box::pin(overlay_position_entry(cx))
}

fn power(cx: Cx) -> EntryFuture {
    Box::pin(overlay_power_entry(cx))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene::new;
    vec![
        ("no object", Scene { object: NONE, ..base() }),
        ("no animation block", Scene { manager: 0xffff, ..base() }),
        ("the channel holds the name", Scene { held: 0x1101, ..base() }),
        ("found and started", base()),
        ("slot zero", Scene { graph: 0, ..base() }),
        ("unsigned graph slot, stale salt", Scene { graph: 0x3333_8000, ..base() }),
        ("found, not started", Scene { started: 0x2200, ..base() }),
        ("nothing found", Scene { found: 0xffff_0003, ..base() }),
        ("found, the graph dropped", Scene { drops_graph: true, ..base() }),
        ("no graph", Scene { graph: NONE, ..base() }),
        ("a negative manager offset", Scene { manager: 0xfff0, ..base() }),
    ]
}

#[test]
fn the_typed_overlay_selects_match_the_lifted_ones() {
    for (name, s) in scenes() {
        let mut w = writes(&s);
        if s.manager == 0xfff0 {
            // The block lies under the body: the same fields there.
            let anim = BODY - 0x10;
            for (at, v) in [(0x68, s.graph), (0x70, 0x0070_0070), (0x74, 0x0074_0074), (0x78, 0x0078_0078)] {
                w.push((anim + at, le(v)));
            }
        }
        let st = stubs(&s);
        let both: [(u32, &EntryFn, u32); 2] = [
            (points::DEVICE_OVERLAY_POSITION.base, &position, OVERLAY_A),
            (points::DEVICE_OVERLAY_POWER.base, &power, OVERLAY_B),
        ];
        for (point, entry, name_word) in both {
            let case = Case {
                point,
                writes: &w,
                regs: Regs { eax: name_word, ecx: 0x1111_2222, edx: 0x3333, ebx: 0x4444_5555, esi: 0x66, edi: 0x77, ..Default::default() },
                stack: &[s.object],
                stubs: &st,
                watch: &[],
            };
            if !check(name, &case, entry) {
                return;
            }
        }
    }
}
