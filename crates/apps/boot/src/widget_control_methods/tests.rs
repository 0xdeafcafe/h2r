use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.len(), 60);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 4684);
    let mut resumes = BTreeSet::new();
    for s in &SITES {
        let end = s.entry + s.len as u32;
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < end, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
fn cyclic_parents_fault_without_reading_past_the_chain() {
    let site = SITES.iter().find(|s| s.entry == 0x22_eeee).unwrap();
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1, Permissions::RW).unwrap();
    mem.set_u32(widget(0) + 0x10, widget(1)).unwrap();
    mem.set_u32(widget(1) + 0x10, widget(0)).unwrap();
    let mut cpu = CpuAbi {
        edx: widget(0),
        ..Default::default()
    };
    let fault = run(site, site.entry, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, widget(0) + 0x10);
    assert_eq!(fault.reason, runtime::guest::FaultReason::InvalidOperation);
}

#[test]
fn list_event_preserves_direction_and_forwards_a_blocked_press() {
    let site = SITES.iter().find(|s| s.entry == 0x24_c024).unwrap();
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1, Permissions::RW).unwrap();
    mem.set_u32(SP + 4, EVENT).unwrap();
    for (kind, direction) in [(1, u32::MAX), (3, 1)] {
        let mut cpu = CpuAbi {
            esp: SP,
            ecx: widget(0),
            ..Default::default()
        };
        mem.set_u32(EVENT, kind).unwrap();
        let transfer = run(site, site.entry, &mut cpu, &mut mem).unwrap();
        assert_eq!(transfer, TransferAbi::call(0x24_c1c5, 0x24_c085));
        assert_eq!(mem.u32(cpu.esp + 4).unwrap(), direction);
    }

    let mut cpu = CpuAbi {
        esp: SP - 12,
        ebp: SP - 4,
        edi: widget(0),
        eax: 1,
        ..Default::default()
    };
    let transfer = run(site, 0x24_c04e, &mut cpu, &mut mem).unwrap();
    assert_eq!(transfer, TransferAbi::call(0x22_ec73, 0x24_c098));
    assert_eq!(mem.u32(cpu.esp + 4).unwrap(), EVENT);
    assert_eq!(cpu.ecx, widget(0));
}

#[test]
fn the_count_excludes_only_kind_two_children_without_a_row() {
    let site = SITES.iter().find(|s| s.entry == 0x24_c187).unwrap();
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1, Permissions::RW).unwrap();
    mem.set_u32(SP, HARNESS_EXIT).unwrap();
    mem.set_u32(widget(0) + 0x14, widget(1)).unwrap();
    for (kind, row, count) in [(2, u32::MAX, 0), (2, 0, 1), (1, u32::MAX, 1)] {
        let mut cpu = CpuAbi {
            esp: SP,
            ecx: widget(0),
            ..Default::default()
        };
        mem.set_u32(widget(1) + 4, kind).unwrap();
        mem.set_u32(widget(1) + 0x70, row).unwrap();
        assert_eq!(
            run(site, site.entry, &mut cpu, &mut mem).unwrap(),
            TransferAbi::ret(HARNESS_EXIT)
        );
        assert_eq!(cpu.eax, count);
    }
}

#[test]
fn button_press_and_navigation_reach_the_same_notification() {
    let site = SITES.iter().find(|s| s.entry == 0x25_40e8).unwrap();
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1, Permissions::RW).unwrap();
    mem.set_u32(widget(0), VTABLE).unwrap();
    for (slot, resume) in [(0x20, 0x25_414a), (0x24, 0x25_4167)] {
        let mut cpu = CpuAbi {
            esp: SP,
            ecx: widget(0),
            ..Default::default()
        };
        mem.set_u32(SP + 4, EVENT).unwrap();
        mem.set_u32(EVENT, if slot == 0x20 { 3 } else { 1 })
            .unwrap();
        mem.set_u32(VTABLE + slot, VIRTUAL).unwrap();
        let transfer = run(site, site.entry, &mut cpu, &mut mem).unwrap();
        assert_eq!(transfer, TransferAbi::call(VIRTUAL, resume));
    }
    for (resume, pressed) in [(0x25_4117, 1), (0x25_414a, 0), (0x25_4167, 0)] {
        let mut cpu = CpuAbi {
            esp: SP - 4,
            eax: u32::MAX,
            ..Default::default()
        };
        let transfer = run(site, resume, &mut cpu, &mut mem).unwrap();
        assert_eq!(transfer, TransferAbi::call(0x23_6299, 0x25_4151));
        assert_eq!(cpu.eax, pressed);
    }
}

#[test]
fn circular_previous_reuses_the_next_cursor_return() {
    let site = SITES.iter().find(|s| s.entry == 0x24_c6e2).unwrap();
    let mut mem = Guest::new();
    mem.map_zeroed(HEAP.0, HEAP.1, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        eax: 7,
        ..Default::default()
    };
    let transfer = run(site, 0x24_c709, &mut cpu, &mut mem).unwrap();
    assert_eq!(transfer, TransferAbi::call(0x16_bbc0, 0x24_c709));
    assert_eq!(cpu.edi, 7);
    assert_eq!(mem.u32(SP - 4).unwrap(), 0x24_c709);
}

/// Widget `i`: 0 the screen or list, 1 to 3 its children, 4 the first
/// child's child, 5 a lone widget, 6 an object to construct, 7 four
/// embedded list items of 0x80 bytes.
const fn widget(i: u32) -> u32 {
    0x60_0000 + 0x800 * i
}
const LONE: u32 = widget(5);
const OBJECT: u32 = widget(6);
const ITEMS: u32 = widget(7);
const VTABLE: u32 = 0x60_4000;
const TEXT: u32 = 0x60_4100;
const TEXT_VTABLE: u32 = 0x60_4200;
const DATUMS: u32 = 0x60_4300;
/// The definition every tag resolves to, and the table that says so.
const DEFINITION: u32 = 0x60_4400;
const TAG_TABLE: u32 = 0x60_4500;
const ROWS: u32 = 0x60_4600;
const PANE_LIST: u32 = 0x60_4700;
const PANE: u32 = 0x60_4740;
/// What a pane list holds for `0x24bbf3` to return.
const LIST_DEFINITION: u32 = 0x60_4780;
/// Four button definitions of 0x3c bytes.
const BUTTONS: u32 = 0x60_4800;
const SKIN: u32 = 0x60_4900;
const GLOBALS: u32 = 0x60_5000;
const LIST_ROW: u32 = 0x60_5300;
const REQUEST: u32 = 0x60_5320;
const EVENT: u32 = 0x60_5340;
const BLOCK: u32 = 0x60_5360;
const TABLE: u32 = 0x60_5380;
const SP: u32 = 0x60_f000;
const HEAP: (u32, u32) = (0x60_0000, 0x1_0000);

/// The widget vtable's slots and the bytes each pops.
const SLOTS: [(u32, u32); 14] = [
    (0, 4),
    (4, 0),
    (8, 0),
    (0xc, 0),
    (0x14, 4),
    (0x1c, 4),
    (0x20, 0),
    (0x24, 0),
    (0x28, 4),
    (0x3c, 0),
    (0x44, 0),
    (0x48, 0),
    (0x4c, 0),
    (0x54, 4),
];
const VIRTUAL: u32 = 0x70_0000;
/// The text widget's two methods.
const TEXT_SET: u32 = 0x70_1000;
const TEXT_DRAW: u32 = 0x70_1010;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const DATA: [(u32, u32); 5] = [
    (0x45_d000, 0x1000),
    (0x48_5000, 0x1000),
    (0x4e_3000, 0x1000),
    (0x54_d000, 0x1000),
    HEAP,
];

/// Every stand-in callee and the bytes of arguments it pops.
fn callees() -> impl Iterator<Item = (u32, u32)> {
    CALLEES
        .into_iter()
        .chain([(TEXT_SET, 4), (TEXT_DRAW, 0)])
        .chain(
            SLOTS
                .into_iter()
                .map(|(slot, pops)| (VIRTUAL + slot * 4, pops)),
        )
}

/// Sets what a callee leaves in the registers and memory.
fn answer(entry: u32, target: u32, k: u32, n: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mix = (k.wrapping_mul(31) ^ n.wrapping_mul(7) ^ target).wrapping_mul(0x9e37_79b9) >> 24;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let mut write = None;
    let eax = match target {
        // Unlinking keeps EAX. The clearing loop needs the child gone.
        0x22_eb43 => {
            if entry == 0x24_c166 {
                write = Some((cpu.edx + 0x14, 0));
            }
            cpu.eax
        }
        // The cursors run out after a few rows.
        0x16_bbc0 | 0x16_bcc0 | 0x16_bc40 => {
            if n % 5 == 4 || (entry == 0x24_c6e2 && target == 0x16_bcc0 && k % 2 == 0) {
                u32::MAX
            } else {
                mix % 4
            }
        }
        0x14_8350 => pick(&[0, GLOBALS]),
        0x14_837a => SKIN,
        0x14_80ff => pick(&[u32::MAX, 0, 1, 2]),
        0x16_bae0 => pick(&[0, LIST_ROW, LIST_ROW]),
        0x1a_47fd => pick(&[0, OBJECT, OBJECT]),
        0x22_f561 | 0x22_f583 => OBJECT,
        0x22_f899 => pick(&[0, PANE_LIST, PANE_LIST]),
        0x22_f8c7 => pick(&[0, PANE, PANE, PANE]),
        0x22_ee17 => pick(&[0, TEXT, TEXT]),
        t if t == VIRTUAL + 0x3c * 4 => TEXT,
        t if t == VIRTUAL + 0x48 * 4 => ITEMS,
        t if t == VIRTUAL + 0x4c * 4 => k % 4,
        _ => pick(&[0, 1, 0x1200, 0x3401]),
    };
    cpu.eax = eax;
    // The serialization id's caller keeps its widget in EDX.
    if target != 0x22_ef0f {
        cpu.edx = 0xdead;
    }
    cpu.ecx = 0x4444;
    write
}

/// The widgets, definitions and words the bodies follow, over noise.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) {
    let children = match entry {
        // The pane loop steps once per pane, and removal needs an item.
        0x22_f8df => 3,
        0x24_c102 => 1 + k % 3,
        _ => k % 4,
    };
    for i in 0..7 {
        let w = widget(i);
        put(w, VTABLE);
        put(w + 4, [2, 0, 1][((k + i) % 3) as usize]);
        for link in [0x10, 0x14, 0x18, 0x1c] {
            put(w + link, 0);
        }
    }
    for i in 1..=children {
        put(widget(i) + 0x10, widget(0));
        put(
            widget(i) + 0x18,
            if i < children { widget(i + 1) } else { 0 },
        );
        put(widget(i) + 0x1c, if i > 1 { widget(i - 1) } else { 0 });
        put(
            widget(i) + 0x70,
            [u32::MAX, 0, 1, 2][((k + i) % 4) as usize],
        );
    }
    if children > 0 {
        put(widget(0) + 0x14, widget(1));
    }
    if k % 3 == 0 && children > 0 {
        put(widget(1) + 0x14, widget(4));
        put(widget(4) + 0x10, widget(1));
    }
    if matches!(entry, 0x24_c102 | 0x24_c166) {
        put(widget(0) + 0x10, LONE);
    }
    if matches!(
        entry,
        0x25_3cc8 | 0x25_3cff | 0x25_3e24 | 0x25_40d3 | 0x25_4173 | 0x25_41b2
    ) {
        put(widget(1) + 0x10, widget(0));
    }
    for i in 0..4 {
        for link in [0x10, 0x14, 0x18, 0x1c] {
            put(ITEMS + 0x80 * i + link, 0);
        }
        put(ITEMS + 0x80 * i, VTABLE);
    }
    // Widgets the header and the setup append to the screen's children.
    if matches!(entry, 0x22_f8df | 0x22_fda6) {
        for link in [0x10, 0x14, 0x18, 0x1c] {
            put(widget(0) + 0x80 + link, 0);
        }
        put(widget(0) + 0x80, VTABLE);
    }
    for (slot, _) in SLOTS {
        put(VTABLE + slot, VIRTUAL + slot * 4);
    }
    put(TEXT, TEXT_VTABLE);
    put(TEXT_VTABLE + 4, TEXT_SET);
    put(TEXT_VTABLE + 8, TEXT_DRAW);

    let list = widget(0);
    let data = if k % 5 == 4 && !matches!(entry, 0x24_c1c5 | 0x24_c461 | 0x24_c5f2) {
        0
    } else {
        DATUMS
    };
    if !matches!(entry, 0x22_f871 | 0x22_f672 | 0x22_f8df | 0x22_fda6) {
        put(list + 0x70, data);
    }
    put(DATUMS + 0x3c, k % 7);
    put(
        list + 0x7c,
        (k & 1) | (k >> 1 & 1) << 8 | (k >> 2 & 1) << 16 | (k & 1) << 24,
    );
    put(widget(1) + 0xf8, (k % 5).wrapping_sub(1) & 0xffff);

    put(0x4e_3b44, TAG_TABLE);
    for i in 0..4 {
        put(TAG_TABLE + 16 * i + 8, DEFINITION);
        put(
            ROWS + 8 * i + 4,
            if (k + i) % 3 == 0 { u32::MAX } else { i },
        );
        let button = BUTTONS + 0x3c * i;
        put(button + 0x28, if (k + i) % 3 == 0 { u32::MAX } else { i });
        put(TABLE + 8 * i, i);
    }
    put(DEFINITION, k);
    put(DEFINITION + 0x20, [0, 1, 2, 3, u32::MAX][(k % 5) as usize]);
    put(DEFINITION + 0x24, ROWS);
    put(DEFINITION + 0x38, k % 4);
    put(DEFINITION + 0x3c, ROWS);
    put(DEFINITION + 0x44, k % 4);
    put(PANE_LIST + 0xc, k % 3);
    put(PANE_LIST + 0x10, LIST_DEFINITION);
    put(PANE + 4, 3);
    put(PANE + 8, BUTTONS);
    put(LIST_ROW, (k % 5) << 16);

    put(REQUEST, if k % 3 == 0 { 0 } else { widget(0) });
    put(REQUEST + 4, if k % 2 == 0 { u32::MAX } else { 3 });
    put(BLOCK, k % 2 * 0x10);
    let (kind, button) = match entry {
        0x24_c024 => (
            [1, 3, 5, 2, 7][(k % 5) as usize],
            [0, 0xc, 1][(k / 5 % 3) as usize],
        ),
        _ => (1 + k % 6, [0, 0xc, 1][(k / 6 % 3) as usize]),
    };
    put(EVENT, kind);
    put(EVENT + 8, button);
    // Each conversion can trap independently, including after ECX was written.
    for i in 0..3 {
        put(
            widget(0) + 0x58 + 4 * i,
            if entry == 0x22_e9c6 {
                if k >= 64 && i == k % 2 {
                    f32::NAN.to_bits()
                } else {
                    ((k + i) as f32 - 5.0).to_bits()
                }
            } else {
                k + i
            },
        );
    }
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 5] {
    let list = widget(0);
    let item = widget(k % 4);
    let row = [u32::MAX, 0, 1, 2][(k / 2 % 4) as usize];
    let button = widget(1);
    match entry {
        0x22_e957 => [k % 4, 0, 0, 0, 0],
        0x22_e9c6 => {
            cpu.eax = OBJECT;
            [0; 5]
        }
        0x22_eb18 => {
            (cpu.eax, cpu.esi) = (LONE, list);
            [0; 5]
        }
        0x22_ec73 => {
            cpu.ecx = widget(k % 2);
            [EVENT, 0, 0, 0, 0]
        }
        0x22_eeee => {
            cpu.edx = [list, widget(1), widget(4)][(k % 3) as usize];
            [0; 5]
        }
        0x22_f5ca => {
            cpu.edi = OBJECT;
            [1, 2, 3, 4, 0]
        }
        0x22_f871 | 0x24_bae6 | 0x24_c447 => {
            cpu.eax = list;
            [0; 5]
        }
        0x22_f8df => {
            cpu.eax = REQUEST;
            [0; 5]
        }
        0x22_f9bf => {
            cpu.ebx = list;
            [k, BLOCK, 0, 0, 0]
        }
        0x22_fda6 => [list, 0, 0, 0, 0],
        0x23_0427 => [TABLE + 8 * (k % 4), 0, 0, 0, 0],
        0x23_0451 => {
            cpu.eax = OBJECT;
            [1, 2, 3, 4, 5]
        }
        0x24_bb00 | 0x25_3c8b => {
            cpu.eax = OBJECT;
            [k, 2, 0, 0, 0]
        }
        0x24_bbf3 | 0x24_c0b3 => {
            cpu.eax = widget(1);
            [0; 5]
        }
        0x24_bd3b => {
            cpu.eax = widget(1);
            [k % 4, 0, 0, 0, 0]
        }
        0x24_c024 => [EVENT, 0, 0, 0, 0],
        0x24_c0c4 => {
            cpu.ebx = list;
            [0; 5]
        }
        0x24_c102 => {
            cpu.eax = widget(1 + k % (1 + k % 3));
            [0; 5]
        }
        0x24_c166 => {
            cpu.esi = list;
            [0; 5]
        }
        0x24_c1c5 => {
            cpu.edi = list;
            [if k % 2 == 0 { 1 } else { u32::MAX }, 0, 0, 0, 0]
        }
        0x24_c3f8 => [if k % 5 == 0 { 0 } else { item }, 0, 0, 0, 0],
        0x24_c40b => {
            cpu.edi = list;
            [item, 0, 0, 0, 0]
        }
        0x24_c461 => {
            cpu.esi = list;
            [row, 0, 0, 0, 0]
        }
        0x24_c515 => {
            cpu.edi = list;
            [row, 0, 0, 0, 0]
        }
        0x24_c591 | 0x24_c5d0 => {
            cpu.eax = list;
            [row, 0, 0, 0, 0]
        }
        0x24_c5f2 => {
            cpu.eax = row;
            [0; 5]
        }
        0x24_c610 => {
            cpu.eax = if k % 4 == 0 { 0 } else { widget(1) };
            [list, 0, 0, 0, 0]
        }
        0x24_c63e => {
            cpu.edx = list;
            [0; 5]
        }
        0x24_c6b7 | 0x24_c6e2 | 0x24_c71e | 0x24_c73e => {
            [if k % 5 == 0 { 0 } else { DATUMS }, row, 0, 0, 0]
        }
        0x24_c75c => {
            cpu.eax = TABLE;
            if k % 7 == 0 {
                cpu.ecx = 0;
            }
            [widget(1), k % 3, k / 3 % 5, 0, 0]
        }
        0x25_3cc8 => {
            cpu.esi = button;
            [0; 5]
        }
        0x25_3cff => [button, 0, 0, 0, 0],
        0x25_3e24 | 0x25_40d3 | 0x25_4173 => {
            cpu.ecx = button;
            [0; 5]
        }
        0x25_40e8 => {
            cpu.ecx = button;
            [EVENT, 0, 0, 0, 0]
        }
        0x25_41b2 => {
            cpu.edi = button;
            [k, 0, 0, 0, 0]
        }
        _ => [k, 0, 0, 0, 0],
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_widget_control_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1);
    let mut mem = Guest::new();
    for (start, len) in DATA {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
        .unwrap();
    mem.map_zeroed(VIRTUAL, 0x2000, Permissions::RX).unwrap();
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
    for s in &SITES {
        assert!(graph.functions.contains_key(&s.entry), "{:#x}", s.entry);
        assert!(
            graph.interior.get(&s.entry).is_none_or(|&o| o == s.entry),
            "{:#x}",
            s.entry
        );
        let node = &graph.functions[&s.entry];
        for &pc in node.targets.union(&node.refs) {
            assert!(
                entries().chain(targets()).any(|target| target == pc),
                "{:#x} lost target {pc:#x}",
                s.entry
            );
        }
        let body = image.xbe.bytes_at(s.entry, s.len).unwrap();
        let returns: Vec<_> =
            iced_x86::Decoder::with_ip(32, body, s.entry.into(), iced_x86::DecoderOptions::NONE)
                .into_iter()
                .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
                .map(|ins| ins.next_ip32())
                .collect();
        assert_eq!(returns.as_slice(), s.resumes, "{:#x}", s.entry);
        let entry = s.entry;
        for k in 0..128u32 {
            let case = format!("{entry:#x} case {k}");
            let mut regions: Vec<(u32, Vec<u8>)> = DATA
                .into_iter()
                .map(|(start, len)| {
                    let noise = (start..start + len).step_by(4).flat_map(|at| {
                        (at ^ k)
                            .wrapping_mul(0x9e37_79b9)
                            .rotate_left(k)
                            .to_le_bytes()
                    });
                    (start, noise.collect())
                })
                .collect();
            let mut put = |at: u32, value: u32| {
                let (start, bytes) = regions
                    .iter_mut()
                    .find(|(start, bytes)| (*start..*start + bytes.len() as u32).contains(&at))
                    .unwrap();
                let offset = (at - *start) as usize;
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            };
            world(entry, k, &mut put);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 0x100,
                eax: k,
                ebx: 0x1111,
                ecx: widget(0),
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: if entry == 0x22_e9c6 && k >= 96 {
                    0x1f00
                } else {
                    0x1f80
                },
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            let stack = arguments(entry, k, &mut cpu);
            put(SP, HARNESS_EXIT);
            for (i, argument) in (1..).zip(stack) {
                put(SP + 4 * i, argument);
            }
            for (start, bytes) in &regions {
                assert!(ram.load(*start, bytes));
                rt.memory().write_bytes(*start, bytes, 1).unwrap();
            }
            let calls = Arc::new(Mutex::new(Vec::new()));
            rt.edit_dispatch(|d| {
                for (target, pops) in callees() {
                    let calls = calls.clone();
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        let mut memory = ctx.memory();
                        let mut trace = calls.lock().unwrap();
                        let n = trace.len() as u32;
                        trace.push((target, memory.u32(c.esp)?, c.ecx));
                        if let Some((at, value)) = answer(entry, target, k, n, c) {
                            memory.set_u32(at, value)?;
                        }
                        memory.ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let mut n = 0;
            let raised = loop {
                assert!(n <= 512, "{case} did not return");
                let run = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || callees().any(|(t, _)| t == c.eip)
                });
                match run {
                    Ok(_) if oracle.eip == HARNESS_EXIT => break None,
                    Ok(_) => {}
                    Err(lifted::code::StepError::Exit(ir::interp::Exit::Fault {
                        pc,
                        fault: ir::Fault::SimdException,
                        ..
                    })) => break Some(pc),
                    Err(error) => panic!("{case}: {error}"),
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = callees()
                    .find(|&(t, _)| t == at.eip)
                    .unwrap_or_else(|| panic!("{case}: stopped at {:#x}", at.eip));
                at.eip = ram.read_u32(at.esp).unwrap();
                expected_calls.push((target, at.eip, at.ecx));
                at.esp = at.esp.wrapping_add(4).wrapping_add(pops);
                if let Some((to, value)) = answer(entry, target, k, n, &mut at) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
                n += 1;
                oracle = lifted::cpu::to_interp(&at);
            };
            let result = Runner {
                max_transfers: 4_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            match (raised, ctx.event(result.event_id)) {
                (None, Some(Event::HarnessExit)) => {}
                (
                    Some(at),
                    Some(Event::GuestException {
                        pc,
                        saved_eip,
                        exception: runtime::events::GuestException::SimdException,
                        ..
                    }),
                ) => assert_eq!((*pc, *saved_eip), (at, at), "{case}"),
                other => panic!("{case}: {other:?} {result:?}"),
            }
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{case}");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                crate::callback_abi::assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
    }
}
