//! The pose callees on synthetic guest memory: the values each leaves, read
//! from the disassembly, and declines that leave the CPU and memory as
//! they were. `tests/sim_native_differential.rs` holds every port to the
//! lifted original byte for byte.
use super::*;
use runtime::Guest;
use runtime::guest::Permissions;

const RAM: u32 = 0x0080_0000;
const STACK: u32 = 0x0070_0000;
const CALLER: u32 = 0x0001_2345;
const HEADER: u32 = 0x0060_0000;
const SLOTS: u32 = 0x0060_1000;
const BODY: u32 = 0x0060_4000;
const DEF: u32 = 0x0061_0000;
const NODES: u32 = 0x0061_1000;
const OUT: u32 = 0x0062_0000;
const TIME: u32 = 0x0063_0000;
const STATE: u32 = 0x0063_1000;
const RECORDS: u32 = 0x0063_2000;
const TAGS: u32 = 0x0064_0000;
const GRAPH: u32 = 0x0064_1000;
const PARENT: u32 = 0x0064_2000;
const ELEMENTS: u32 = 0x0064_3000;
const PARENT_ELEMENTS: u32 = 0x0064_4000;
const SLOT_TABLE: u32 = 0x0064_5000;
const CHANNEL: u32 = 0x0064_6000;
const COMPONENT: u32 = 0x0064_7000;
const HANDLE: u32 = 0x1234_0003;

fn word(g: &mut Guest, a: u32, v: u32) {
    g.set_u32(a, v).unwrap();
}

fn world() -> Guest {
    let mut g = Guest::new();
    g.map_zeroed(0, RAM, Permissions::RW).unwrap();
    word(&mut g, OBJECTS.base, HEADER);
    word(&mut g, HEADER + 0x44, SLOTS);
    word(&mut g, SLOTS + 12 * 3 + 8, BODY);
    word(&mut g, ONE, 1.0f32.to_bits());
    word(&mut g, FADE_RATE, 2.0f32.to_bits());
    word(&mut g, SCALE_FACTOR, 0.5f32.to_bits());
    word(&mut g, STACK, CALLER);
    g
}

fn cpu() -> CpuAbi {
    let mut c = CpuAbi {
        eax: 0x1111_1111,
        ecx: 0x2222_2222,
        edx: 0x3333_3333,
        ebx: 0x4444_4444,
        ebp: 0x5555_5555,
        esi: 0x6666_6666,
        edi: 0x7777_7777,
        esp: STACK,
        mxcsr: 0x1f80,
        ..CpuAbi::default()
    };
    c.xmm = std::array::from_fn(|i| [0x40 + i as u8; 16]);
    c
}

fn snapshot(g: &Guest) -> Vec<u8> {
    let mut bytes = vec![0; RAM as usize];
    Memory::read_bytes(g, 0, &mut bytes, 1).unwrap();
    bytes
}

fn lane(c: &CpuAbi, i: usize) -> u32 {
    u32::from_le_bytes(c.xmm[i][..4].try_into().unwrap())
}

/// The callee-saved registers and the return: `ret pop`.
fn returned(c: &CpuAbi, t: TransferAbi, pop: u32) {
    assert_eq!(t, TransferAbi::ret(CALLER));
    assert_eq!(c.esp, STACK + 4 + pop);
    assert_eq!((c.ebx, c.ebp, c.esi, c.edi), (0x4444_4444, 0x5555_5555, 0x6666_6666, 0x7777_7777));
}

#[test]
fn the_default_orientations_fill_every_record_with_a_unit_scale() {
    let mut g = world();
    word(&mut g, DEF + 0x48, 3);
    word(&mut g, DEF + 0x4c, NODES);
    for i in 0..3u32 * 0x60 / 4 {
        word(&mut g, NODES + 4 * i, 0x100 + i);
    }
    word(&mut g, STACK + 4, DEF);
    word(&mut g, STACK + 8, OUT);
    let mut c = cpu();
    let t = seed_orientations(&mut c, &mut g).unwrap();
    returned(&c, t, 8);
    for n in 0..3u32 {
        let (node, record) = (NODES + 0x60 * n, OUT + 0x20 * n);
        for i in 0..4 {
            assert_eq!(g.u32(record + 4 * i).unwrap(), g.u32(node + 0x18 + 4 * i).unwrap());
        }
        for i in 0..3 {
            assert_eq!(g.u32(record + 0x10 + 4 * i).unwrap(), g.u32(node + 0xc + 4 * i).unwrap());
        }
        assert_eq!(g.u32(record + 0x1c).unwrap(), 1.0f32.to_bits());
    }
    assert_eq!((c.eax, c.ecx, c.edx), (DEF, OUT + 0x1c + 0x60, 0x120));
    assert_eq!(c.xmm[0], u128::from(1.0f32.to_bits()).to_le_bytes());
    // `cmp esi, edi` at 3, 3.
    assert_eq!(c.eflags & 0x8d5, 0x44);

    // No nodes: `test ecx, ecx` and the return; XMM0 and EDX untouched.
    word(&mut g, DEF + 0x48, 0);
    let mut c = cpu();
    let t = seed_orientations(&mut c, &mut g).unwrap();
    returned(&c, t, 8);
    assert_eq!((c.eax, c.ecx, c.edx), (DEF, 0, 0x3333_3333));
    assert_eq!(c.xmm[0], cpu().xmm[0]);
}

fn fading(g: &mut Guest, start: i32, now: u32, seconds: f32) {
    g.set_u8(BODY + 0x34b, 1).unwrap();
    g.set_u8(BODY + 0x3dc, 3).unwrap();
    word(g, BODY + 0x3ec + 0x5c, start as u32);
    word(g, GAME_TIME.base, TIME);
    word(g, TIME + 4, seconds.to_bits());
    word(g, TIME + 8, now);
}

#[test]
fn the_root_scale_is_the_clamped_fade_times_its_factor() {
    // Not fading: zero.
    let mut g = world();
    let mut c = cpu();
    c.eax = HANDLE;
    let t = root_scale(&mut c, &mut g).unwrap();
    returned(&c, t, 0);
    assert_eq!(c.xmm[0], [0; 16]);
    assert_eq!((c.eax, c.ecx, c.edx), (BODY, HEADER, SLOTS));

    // (now - start) · seconds · rate, from one: 10 ticks of 1/32 s at 2.0
    // leave 0.375; two ticks before the start leave above one, so one;
    // 40 ticks leave below zero, so zero. Each times 0.5.
    for (start, now, want) in [(100, 110, 0.375f32), (100, 98, 1.0), (100, 140, 0.0)] {
        let mut g = world();
        fading(&mut g, start, now, 1.0 / 32.0);
        let mut c = cpu();
        c.eax = HANDLE;
        let t = root_scale(&mut c, &mut g).unwrap();
        returned(&c, t, 0);
        assert_eq!(lane(&c, 0), (want * 0.5).to_bits(), "{start} {now}");
        assert_eq!(c.eax, start as u32);
        // The fade's return address is the dead word below the entry.
        assert_eq!(g.u32(STACK - 4).unwrap(), AFTER_FADE);
    }

    // No start tick: zero, with the comparison's flags.
    let mut g = world();
    fading(&mut g, -1, 5, 1.0);
    let mut c = cpu();
    c.eax = HANDLE;
    root_scale(&mut c, &mut g).unwrap();
    assert_eq!(lane(&c, 0), 0);
    assert_eq!(c.eflags & 0x40, 0x40);
}

fn motion_world(parent: u32, moves: bool, mode: u32, motion: u32, live: u8) -> Guest {
    let mut g = world();
    word(&mut g, BODY + 0x14, parent);
    g.set_u8(BODY + 0xd8, u8::from(moves)).unwrap();
    word(&mut g, BODY + 0xd4, motion);
    word(&mut g, MOTION_STATE, STATE);
    word(&mut g, STATE + 4, RECORDS);
    word(&mut g, STATE + 8, mode);
    g.set_u8(RECORDS + ((motion & 0x3ff) << 5) + 0x20b2, live).unwrap();
    g
}

#[test]
fn the_motion_queries_are_false_until_a_live_record_and_decline_there() {
    for basis in [false, true] {
        let port = if basis { motion_basis } else { motion_position };
        // An attached object, one that does not move, a mode other than 4
        // or 5, no motion and a dead record: false, without the virtual call.
        for (parent, moves, mode, motion) in
            [(7, true, 4, 2), (u32::MAX, false, 4, 2), (u32::MAX, true, 3, 2), (u32::MAX, true, 5, u32::MAX), (u32::MAX, true, 4, 2)]
        {
            let mut g = motion_world(parent, moves, mode, motion, 0);
            let mut c = cpu();
            c.ecx = HANDLE;
            let t = port(&mut c, &mut g).unwrap().expect("ran");
            returned(&c, t, 0);
            assert_eq!(c.eax & 0xff, 0);
            assert_eq!(g.u32(STACK - 0x2c).unwrap(), 0x4444_4444, "the saved ebx");
            if parent != u32::MAX || !moves {
                assert_eq!((c.eax, c.ecx, c.edx), (BODY & !0xff, HANDLE, parent));
            } else {
                assert_eq!(c.edx, if mode == 3 || motion == u32::MAX { STATE } else { RECORDS });
                assert_eq!(g.u32(STACK - 0x34).unwrap(), if basis { AFTER_BASIS_QUERY } else { AFTER_POSITION_QUERY });
            }
        }
        // A live record: the query's virtual call; nothing written.
        let mut g = motion_world(u32::MAX, true, 5, 2, 1);
        let before = snapshot(&g);
        let mut c = cpu();
        c.ecx = HANDLE;
        assert_eq!(port(&mut c, &mut g).unwrap(), None);
        assert_eq!(c, CpuAbi { ecx: HANDLE, ..cpu() });
        assert!(snapshot(&g) == before);
    }
}

fn graph_world(clip: u32) -> Guest {
    let mut g = world();
    word(&mut g, TAG_ENTRIES.base, TAGS);
    word(&mut g, TAGS + 16 + 8, GRAPH);
    word(&mut g, TAGS + 32 + 8, PARENT);
    word(&mut g, CHANNEL, 0xaaaa_0001);
    word(&mut g, CHANNEL + 4, clip);
    word(&mut g, GRAPH + 0x30, ELEMENTS);
    word(&mut g, GRAPH + 0x4c, 2);
    word(&mut g, GRAPH + 0x50, SLOT_TABLE);
    word(&mut g, SLOT_TABLE + 4, u32::MAX);
    word(&mut g, SLOT_TABLE + 0x20 + 4, 0xbbbb_0002);
    word(&mut g, PARENT + 0x30, PARENT_ELEMENTS);
    g
}

#[test]
fn the_channel_element_resolves_in_the_graph_or_the_slots_parent() {
    // The graph's own element, slot 1's parent graph, and no clip.
    for (clip, want) in [(0x0003_ffff, ELEMENTS + 3 * 0x6c), (0x0005_0001, PARENT_ELEMENTS + 5 * 0x6c), (0xffff_0001, 0)] {
        let mut g = graph_world(clip);
        let mut c = cpu();
        c.ecx = CHANNEL;
        let t = animation_graph(&mut c, &mut g).unwrap().expect("ran");
        returned(&c, t, 0);
        assert_eq!(c.eax, want, "{clip:#x}");
        if want != 0 {
            assert_eq!(c.edx, GRAPH);
            assert_eq!(g.u32(STACK - 8).unwrap(), AFTER_ELEMENT);
            // The preload's return address: its gates are closed.
            assert_eq!(g.u32(STACK - 0x18).unwrap(), AFTER_PRELOAD);
        }
    }
    // One gate open: still closed. Both: the preload requests, a decline.
    let mut g = graph_world(0x0003_ffff);
    g.set_u8(PRELOAD_ON[0], 1).unwrap();
    let mut c = cpu();
    c.ecx = CHANNEL;
    assert!(animation_graph(&mut c, &mut g).unwrap().is_some());
    let mut g = graph_world(0x0003_ffff);
    g.set_u8(PRELOAD_ON[0], 1).unwrap();
    g.set_u8(PRELOAD_ON[1], 1).unwrap();
    let before = snapshot(&g);
    let mut c = cpu();
    c.ecx = CHANNEL;
    assert_eq!(animation_graph(&mut c, &mut g).unwrap(), None);
    assert_eq!(c, CpuAbi { ecx: CHANNEL, ..cpu() });
    assert!(snapshot(&g) == before);
}

#[test]
fn the_component_returns_before_its_loop_or_declines() {
    for (flags, count) in [(1 << 9, 4), (0, 0), (0, -2i32 as u32)] {
        let mut g = world();
        word(&mut g, COMPONENT + 4, flags);
        word(&mut g, COMPONENT + 0x74, count);
        word(&mut g, STACK + 4, COMPONENT);
        let mut c = cpu();
        let t = component_nodes(&mut c, &mut g).unwrap().expect("ran");
        returned(&c, t, 0xc);
        assert_eq!(c.eax, if flags != 0 { flags >> 9 } else { count });
        assert_eq!(g.u32(STACK - 4).unwrap(), 0x5555_5555, "the saved ebp");
    }
    let mut g = world();
    word(&mut g, COMPONENT + 0x74, 3);
    word(&mut g, STACK + 4, COMPONENT);
    let before = snapshot(&g);
    let mut c = cpu();
    assert_eq!(component_nodes(&mut c, &mut g).unwrap(), None);
    assert_eq!(c, cpu());
    assert!(snapshot(&g) == before);
}
