use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 66);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 4894);
    let mut resumes = BTreeSet::new();
    for s in SITES {
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < s.entry + s.len as u32, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
fn focus_clears_or_accepts_either_screen_and_rejects_an_unrelated_child() {
    let mut mem = Guest::new();
    mem.map_zeroed(WIDGETS, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(CHANNEL + 8, widget(2)).unwrap();
    mem.set_u32(CHANNEL + 12, widget(3)).unwrap();
    let sp = CHANNEL + 0x100;
    mem.set_u32(sp, HARNESS_EXIT).unwrap();
    for (child, screen, kind, expected) in [
        (0, 0, 1, 0),
        (widget(1), widget(2), 1, widget(1)),
        (widget(1), widget(3), 1, widget(1)),
        (widget(1), widget(4), 1, widget(5)),
        (widget(1), 0, 0, widget(1)),
    ] {
        mem.set_u32(CHANNEL + 0x34, widget(5)).unwrap();
        mem.set_u32(widget(1) + 4, kind).unwrap();
        let pc = if child == 0 { 0x23_536a } else { 0x23_5373 };
        let mut cpu = CpuAbi {
            esi: CHANNEL,
            edx: child,
            eax: screen,
            esp: sp,
            eip: pc,
            ..CpuAbi::default()
        };
        let next = set_focused_widget(pc, &mut cpu, &mut mem).unwrap();
        assert_eq!(next, TransferAbi::ret(HARNESS_EXIT));
        assert_eq!(mem.u32(CHANNEL + 0x34).unwrap(), expected);
    }
}

// Widgets: 0 parents the siblings 1 to 4, and 1 parents 5 to 7.
const WIDGETS: u32 = 0x60_0000;
const CHANNEL: u32 = 0x60_0800;
const HISTORY: u32 = 0x60_0900;
const REQUEST: u32 = 0x60_0a00;
const ITEM: u32 = 0x60_0b00;
const ITEM2: u32 = 0x60_0c00;
const GLOBALS: u32 = 0x60_1000;
const GROUPS: u32 = 0x60_1200;
const DEF: u32 = 0x60_1400;
const PANE_DEFS: u32 = 0x60_1500;
const PLAYERS: u32 = 0x60_1700;
const PANES: u32 = 0x60_1800;
const SHAPES: u32 = 0x60_1900;
const LIST: u32 = 0x60_1a00;
const COUNT: u32 = 0x60_2600;
const BLOCK: u32 = 0x60_2700;
const TAGS: u32 = 0x60_2800;
const TAG: u32 = 0x60_2900;
const IMAGES: u32 = 0x60_2a00;
const OUT: u32 = 0x60_2c00;
const STATE: u32 = 0x60_2d00;
const VTABLE: u32 = 0x60_2e00;
const SCREEN: u32 = 0x60_3000;
const STRINGS: u32 = 0x60_3700;
const EVENT: u32 = 0x60_3800;
const TEXT: u32 = 0x60_3900;
const SP: u32 = 0x61_0800;
/// Stand-ins for the virtual methods, by slot, with the bytes each pops.
const VIRTUAL: u32 = 0x70_0000;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const SLOTS: [(u32, u32); 19] = [
    (0x00, 4),
    (0x04, 4),
    (0x08, 0),
    (0x0c, 0),
    (0x18, 8),
    (0x1c, 4),
    (0x28, 4),
    (0x2c, 4),
    (0x3c, 0),
    (0x40, 0),
    (0x44, 0),
    (0x48, 4),
    (0x4c, 0),
    (0x50, 0),
    (0x54, 0),
    (0x60, 4),
    (0x64, 4),
    (0x68, 0),
    (0x6c, 0),
];
/// The loader a channel's load request names.
const LOADER: u32 = VIRTUAL + 0x70;
const REGIONS: [(u32, u32); 6] = [
    (0x45_d000, 0x1000),
    (0x4e_3000, 0x1000),
    (0x4e_6000, 0x1000),
    (0x54_d000, 0x1000),
    (WIDGETS, 0x4000),
    (0x60_f000, 0x2000),
];

fn widget(i: u32) -> u32 {
    WIDGETS + 0x100 * i
}

/// Every stand-in callee and the bytes of arguments it pops.
fn stubs() -> Vec<(u32, u32)> {
    CALLEES
        .into_iter()
        .chain(SLOTS.map(|(slot, pops)| (VIRTUAL + slot, pops)))
        .chain([(LOADER, 4)])
        .collect()
}

/// What a callee leaves in the registers.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) {
    let mix = (cpu.eax ^ cpu.ecx.rotate_left(7) ^ cpu.esi.rotate_left(13) ^ target ^ k)
        .wrapping_mul(0x9e37_79b9)
        >> 27;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    cpu.eax = match target {
        // Both keep EAX, the child that was added or removed.
        0x22_eb18 | 0x22_eb43 => cpu.eax,
        0x22_eeee => pick(&[0, widget(2), widget(3), widget(2)]),
        0x14_8350 => pick(&[0, GLOBALS, GLOBALS, GLOBALS]),
        0x22_f871 => pick(&[0, DEF, DEF, DEF, DEF]),
        0x1a_47fd | 0x2a_fd97 | 0x2b_0b5e | 0x22_fa30 | 0x2b_af38 | 0x22_f9bf | 0x22_eeb5 => {
            pick(&[0, ITEM, ITEM, ITEM])
        }
        0x13_7550 => pick(&[0, IMAGES]),
        t if t == VIRTUAL + 0x3c => TEXT,
        t if t == VIRTUAL + 0x50 => mix % 8,
        t if t == VIRTUAL + 0x40 => u32::from(mix % 4 != 0),
        t if t == VIRTUAL + 0x6c || t == 0x14_90ec => u32::from(mix % 4 == 0),
        _ => pick(&[0, 1, 0x1200, 0x3401]),
    };
    // Some callers keep reading ECX or EDX past a call that preserves it.
    if target != 0x22_cc8e {
        cpu.ecx = 0x4444;
    }
    if !matches!(target, 0x22_eeee | 0x22_e3b4 | 0x22_ee64) {
        cpu.edx = 0xdead;
    }
}

/// The words the bodies follow or count by, over noise.
fn world(k: u32, put: &mut impl FnMut(u32, u32)) {
    let bit = |n: u32| (k >> n) & 1 != 0;
    let or_null = |set: bool, at: u32| if set { at } else { 0 };
    for i in 0..8 {
        let at = widget(i);
        put(at, VTABLE);
        put(at + 4, (i + k) % 2);
        put(at + 8, (k / 3 + i) % 32);
        let parent = match i {
            0 => 0,
            1..=4 => widget(0),
            _ => widget(1),
        };
        put(at + 0x10, parent);
        let child = match i {
            0 => widget(1),
            1 if k % 5 != 4 => widget(5),
            _ => 0,
        };
        put(at + 0x14, child);
        put(
            at + 0x18,
            or_null(matches!(i, 1..=3 | 5 | 6), widget(i + 1)),
        );
        // Byte +0x42 holds the flags that forbid input or transitions.
        put(at + 0x40, ((k / 5 + i) % 4) << 16);
    }
    for (slot, _) in SLOTS {
        put(VTABLE + slot, VIRTUAL + slot);
    }
    put(TEXT, VTABLE);

    put(CHANNEL, VTABLE);
    put(CHANNEL + 8, or_null(bit(0), widget(2)));
    put(CHANNEL + 0xc, or_null(bit(1), widget(3)));
    // The load request: id and state, then its loader at +0x1c.
    put(CHANNEL + 0x10, if bit(3) { 0x7fff } else { 0x0002_0001 });
    put(CHANNEL + 0x2c, LOADER);
    put(CHANNEL + 0x30, or_null(bit(2), widget(4)));
    put(CHANNEL + 0x34, or_null(k % 7 != 0, widget(5 + k % 3)));
    let entries = k % 4;
    put(CHANNEL + 0x38, or_null(entries != 0, HISTORY));
    put(CHANNEL + 0x3c, ((k / 2) % 2) | (((k / 4) % 2) << 8));
    for i in 0..3 {
        let at = HISTORY + 0x40 * i;
        put(at, or_null(i + 1 < entries, at + 0x40));
        put(at + 0x20, LOADER);
        put(at + 0x24, 100 + i);
    }
    put(REQUEST, k % 8);
    put(REQUEST + 0x1c, LOADER);
    put(EVENT + 4, k % 4);
    put(COUNT, [0, 3, 0xff, 0x100][(k % 4) as usize]);

    put(GLOBALS + 0x114, [u32::MAX, 7][usize::from(bit(1))]);
    put(GLOBALS + 0x11c, [u32::MAX, 9][usize::from(bit(2))]);
    put(GLOBALS + 0x128, 2);
    put(GLOBALS + 0x12c, GROUPS);
    for i in 0..2 {
        let at = GROUPS + 0x18 * i;
        put(at + 8, (k / 2 + i) % 3);
        put(at + 0xc, ITEM2);
        put(at + 0x10, (k / 3 + i) % 3);
        put(at + 0x14, ITEM2);
    }

    put(DEF, k / 2 % 32);
    put(DEF + 0x1c, 0x1234);
    put(DEF + 0x20, 3);
    put(DEF + 0x24, PANE_DEFS);
    put(DEF + 0x30, 2);
    put(DEF + 0x34, STRINGS);
    put(DEF + 0x38, 2);
    put(DEF + 0x3c, ITEM2);
    for i in 0..3 {
        let at = PANE_DEFS + 0x4c * i;
        put(at, (k + i) << 16);
        // Shape, block, text, model, button and player counts.
        for (n, offset) in [4, 0xc, 0x1c, 0x24, 0x2c, 0x3c, 0x44]
            .into_iter()
            .enumerate()
        {
            put(at + offset, (k / (1 + n as u32) + i) % 3);
        }
        for offset in [0x20, 0x28, 0x30, 0x40] {
            put(at + offset, ITEM2);
        }
        put(at + 0x48, PLAYERS);
    }
    for i in 0..3 {
        put(
            PLAYERS + 0x18 * i + 0x10,
            [0, 1, 2, 0xff][((k + i) % 4) as usize] << 8,
        );
        put(STRINGS + 0xc * i + 4, (k + i) % 3);
        put(STRINGS + 0xc * i + 8, ITEM2);
    }
    for i in 0..5 {
        let at = PANES + 0x10 * i;
        put(at, ITEM2);
        put(at + 4, 3);
        put(at + 8, (k / 4 + i) % 3);
        put(at + 0xc, SHAPES);
        put(at + 0x10, u32::from((k / 8 + i) % 2 == 0));
    }
    for i in 0..4 {
        put(SHAPES + 4 * i, or_null((k + i) % 5 != 0, ITEM2));
    }

    put(0x4e_3b44, TAGS);
    put(TAGS + 0x18, TAG);
    put(TAG + 0x44, k % 4);
    put(TAG + 0x48, IMAGES);
    put(BLOCK, k % 8);
    put(BLOCK + 0x1c, 0x5678_0001);
    put(0x4e_6948, STATE);
    put(STATE + 8, 2 + k % 2);

    // The screen: a definition pane, two text blocks and its children.
    put(SCREEN, VTABLE);
    let chain = [SCREEN + 0x80, SCREEN + 0x338, ITEM2];
    put(SCREEN + 0x14, or_null(k % 6 != 5, chain[0]));
    for (i, at) in (0..).zip(chain) {
        put(at, VTABLE);
        put(at + 4, [1, 3, 6, 7, 5][((k + i) % 5) as usize]);
        put(at + 0x18, chain.get(i as usize + 1).copied().unwrap_or(0));
        put(at + 0x6c, (k / 2 + i) % 2);
    }
    put(
        SCREEN + 0x5f0,
        [0, 1, 0xffff, 2][((k / 3) % 4) as usize] | u32::from(bit(4)) << 16,
    );
}

/// 0x235661 is a store and a jump to 0x2352d3, which three vtables also name
/// but which is no function of its own: replacing 0x235661 drops that method,
/// and naming it as a target keeps the whole function lifted.
const TAIL_OWNER: u32 = 0x23_5661;
const SHARED_TAIL: u32 = 0x23_52d3;

#[test]
fn the_shared_tail_is_left_to_the_lift() {
    for address in [TAIL_OWNER, SHARED_TAIL] {
        assert!(entries().all(|e| e != address), "{address:#x}");
        assert!(targets().all(|t| t != address), "{address:#x}");
    }
}

/// The lift drops every entry and keeps every callee, and the shared tail
/// stays with its owner.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_lift_drops_every_entry_and_keeps_the_shared_tail() {
    let image = crate::callback_abi::image();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    assert_eq!(graph.interior.get(&SHARED_TAIL), Some(&TAIL_OWNER));
    assert!(!graph.functions.contains_key(&SHARED_TAIL));
    let mut replaced: BTreeSet<u32> = entries().collect();
    let mut called: BTreeSet<u32> = targets().collect();
    let keep = analyze::prune::keep_in(&graph, &replaced, &called);
    for entry in &replaced {
        assert!(!keep.kept.contains(entry), "{entry:#x} stays lifted");
    }
    for target in &called {
        assert!(keep.kept.contains(target), "{target:#x} is lost");
    }
    assert!(keep.kept.contains(&TAIL_OWNER));
    // Claiming the owner loses the tail, or keeps the body it replaces.
    replaced.insert(TAIL_OWNER);
    let without = analyze::prune::keep_in(&graph, &replaced, &called);
    assert!(!without.kept.contains(&TAIL_OWNER));
    called.insert(SHARED_TAIL);
    let with = analyze::prune::keep_in(&graph, &replaced, &called);
    assert!(with.kept.contains(&TAIL_OWNER));
}

/// The entry's registers and stack arguments.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi, put: &mut impl FnMut(u32, u32)) -> [u32; 3] {
    let odd = k % 2 == 1;
    let mut stack = [k % 5, k % 3, k % 7];
    match entry {
        0x23_515d => (cpu.eax, cpu.edi) = (CHANNEL, EVENT),
        // Retail reads the screen without a null check.
        0x23_51d4 => put(CHANNEL + 8, widget(2 + k % 3)),
        0x23_519d => stack = [widget(2 + k % 3), REQUEST, 0],
        0x23_5246 | 0x23_5647 => cpu.esi = CHANNEL,
        0x23_52c0 => cpu.edi = CHANNEL,
        0x23_536a => {
            (cpu.esi, cpu.edx) = (CHANNEL, if k % 5 == 0 { 0 } else { widget(1 + k % 4) });
        }
        0x23_538b => cpu.eax = CHANNEL,
        0x23_546b => cpu.edx = CHANNEL,
        0x23_54aa => stack = [widget(6), REQUEST, 0],
        0x23_55bd => stack = [100 + k % 4, 0, 0],
        0x23_55ed => (cpu.ebx, stack) = (CHANNEL, [REQUEST, k, 0]),
        0x23_5626 => {
            cpu.edx = CHANNEL;
            put(CHANNEL + 0x38, HISTORY);
            stack = [OUT, 0, 0];
        }
        0x23_566a => stack = [widget(0), LIST, COUNT],
        0x22_f4db | 0x22_f561 | 0x22_f583 => cpu.esi = widget(k % 8),
        0x22_f6ab => {
            cpu.ecx = widget(1);
            put(widget(0) + 4, if odd { 5 } else { 2 });
            put(widget(0) + 0x70, widget(1 + k / 2 % 2));
        }
        0x22_f6ca => {
            (cpu.ebx, cpu.edi) = (PANES, SCREEN);
            stack = [k / 2 % 2, 0, 0];
        }
        0x22_f899 | 0x22_f8c7 | 0x23_00cf | 0x23_0265 => cpu.eax = SCREEN,
        0x22_fa7d => stack = [SCREEN, ITEM2, ITEM2],
        0x22_facd => stack = [SCREEN, [0, 1, 2, 0x20, 0xffff][(k % 5) as usize], 0],
        0x22_fba9 => cpu.edi = SCREEN,
        0x22_fc08 | 0x22_ff53 => stack = [SCREEN, 0, 0],
        0x23_0134 => {
            (cpu.eax, cpu.esi) = (SCREEN, OUT);
            cpu.ecx = if k % 3 == 0 { u32::MAX } else { k };
        }
        0x23_0154 => {
            (cpu.esi, cpu.edi) = (SCREEN, k);
            put(SCREEN + 0x5f0, u32::from(k % 3 == 0) << 16);
        }
        0x23_0172 => {
            cpu.eax = SCREEN;
            stack = [k % 3, k / 3 % 4, 0];
        }
        0x23_0195 => {
            cpu.edx = DEF;
            cpu.ecx = [0, 1, 2, u32::MAX][(k % 4) as usize];
            cpu.esi = [0, 1, 2, u32::MAX][(k / 4 % 4) as usize];
        }
        0x23_01c3 => (cpu.ecx, stack) = (SCREEN, [OUT, 0, 0]),
        0x23_021e => {
            cpu.ecx = SCREEN;
            put(REQUEST + 4, if odd { u32::MAX } else { k });
            put(REQUEST + 8, if k % 3 == 0 { k } else { u32::MAX });
            stack = [REQUEST, 0, 0];
        }
        0x23_029a => cpu.esi = SCREEN,
        0x23_620d => {
            cpu.eax = if k % 3 == 0 { u32::MAX } else { k };
            cpu.esi = OUT;
        }
        0x23_625d => cpu.eax = if k % 5 == 0 { u32::MAX } else { 0x5678_0001 },
        0x23_63d4 => {
            (cpu.eax, cpu.esi, cpu.edx) = (REQUEST, OUT, OUT + 8);
            let top = [0, 8][usize::from((k / 2) % 2 == 1)];
            let left = [0, 8][usize::from((k / 4) % 2 == 1)];
            let height = [0x140, 0x1e0][usize::from((k / 8) % 2 == 1)];
            let width = [0xf0, 0x280][usize::from((k / 16) % 2 == 1)];
            put(REQUEST, left | top << 16);
            put(REQUEST + 4, (left + width) | (top + height) << 16);
        }
        0x23_65e0 => cpu.ecx = k % 4,
        0x2b_01eb => {
            (cpu.eax, stack) = (ITEM, [BLOCK, 0, 0]);
            if k % 5 == 0 {
                put(BLOCK + 0x1c, u32::MAX);
            }
            put(BLOCK + 8, (k % 4) << 16 | 7);
        }
        0x2b_0540 | 0x2b_0a14 => {
            cpu.ecx = ITEM;
            put(
                ITEM + 0x70,
                if k % 7 == 0 && entry == 0x2b_0540 {
                    0
                } else {
                    BLOCK
                },
            );
            if k % 5 == 0 {
                put(BLOCK + 0x1c, u32::MAX);
            }
            cpu.edx = [0, 1, 3, 0xffff][(k / 2 % 4) as usize];
        }
        0x2b_0a48 | 0x2b_0a57 | 0x2b_0a68 => {
            cpu.eax = ITEM;
            put(ITEM + 0x70, if k % 7 == 0 { 0 } else { BLOCK });
        }
        0x2b_0a7b => {
            (cpu.esi, stack) = (ITEM, [if odd { IMAGES } else { 0 }, 0, 0]);
            put(ITEM + 0x70, BLOCK);
        }
        0x2b_0ad3 => {
            cpu.eax = [0, 1, 2, u32::MAX][(k % 4) as usize];
            put(ITEM + 0x70, BLOCK);
            // The image goes to the first argument, after the calls pop.
            put(SCREEN + 0x70, BLOCK);
            stack = [SCREEN, ITEM, k % 3];
        }
        0x2b_0b19 => {
            cpu.eax = ITEM;
            put(ITEM + 0x70, BLOCK);
            put(ITEM + 0x88, [0, 1, 3, 0xffff][(k % 4) as usize]);
            put(ITEM + 0x8c, if k % 3 == 0 { IMAGES } else { 0 });
        }
        _ => {}
    }
    stack
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_interface_window_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(0x60_0000..0x61_2000);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
        .unwrap();
    // The virtual and loader stand-ins.
    mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let stubs = stubs();
    for s in SITES {
        assert!(!graph.interior.contains_key(&s.entry), "{:#x}", s.entry);
        let body = image.xbe.bytes_at(s.entry, s.len).unwrap();
        for &pc in s.resumes {
            let end = (pc - s.entry) as usize;
            // `call rel32`, `call [reg + disp8]` or `call [reg]`.
            assert!(
                body[end - 5] == 0xe8 || body[end - 3] == 0xff || body[end - 2] == 0xff,
                "{pc:#x} follows no call"
            );
        }
        for k in 0..192u32 {
            for (start, len) in REGIONS {
                let bytes = &mut ram.bytes[start as usize..(start + len) as usize];
                for (offset, word) in bytes.chunks_exact_mut(4).enumerate() {
                    let at = start + 4 * offset as u32;
                    let value = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                    word.copy_from_slice(&value.to_le_bytes());
                }
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                assert!(ram.load(at, &value.to_le_bytes()));
                rt.memory().set_u32(at, value).unwrap();
            };
            world(k, &mut put);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                ebp: 0x2000,
                eax: k,
                ebx: 0x1111,
                ecx: CHANNEL,
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            if (0x22_f4fa..0x22_f56e).contains(&s.entry) {
                cpu.ecx = widget(k % 8);
            }
            let stack = arguments(s.entry, k, &mut cpu, &mut put);
            put(SP, HARNESS_EXIT);
            for (i, argument) in (1..).zip(stack) {
                put(SP + 4 * i, argument);
            }
            rt.edit_dispatch(|d| {
                for &(target, pops) in &stubs {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        answer(target, k, c);
                        ctx.memory().ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut steps = 0;
            loop {
                steps += 1;
                assert!(steps <= 1024, "{:#x} case {k} did not return", s.entry);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{:#x} case {k}: {error}", s.entry));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                answer(target, k, &mut at);
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 10_000,
            }
            .run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{:#x} case {k}: {result:?}",
                s.entry
            );
            assert_eq!(
                cpu,
                lifted::cpu::from_interp(&oracle),
                "{:#x} case {k}",
                s.entry
            );
            let label = format!("{:#x} case {k}", s.entry);
            for (start, len) in REGIONS {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, bytes, &label);
            }
        }
    }
}
