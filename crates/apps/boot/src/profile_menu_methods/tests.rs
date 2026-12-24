use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[test]
fn frame_faults_leave_the_stack_and_flags_intact() {
    let mut m = Guest::new();
    let mut c = CpuAbi {
        ebp: SP,
        esp: SP - 32,
        eflags: 0xad7,
        ..CpuAbi::default()
    };
    let before = c;
    assert_eq!(leave(&mut c, &m).unwrap_err().addr, SP);
    assert_eq!(c, before);
    m.map_zeroed(SP - 4096, 4096, Permissions::READ).unwrap();
    assert_eq!(next_row(&mut c, &mut m).unwrap_err().addr, SP - 8);
    assert_eq!(c, before);
}

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.len(), 75);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 7294);
    let mut resumes = BTreeSet::new();
    for s in &SITES {
        let end = s.entry + s.len as u32;
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < end, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    let targets: Vec<_> = targets().collect();
    assert_eq!(targets.len(), targets.iter().collect::<BTreeSet<_>>().len());
    assert!(targets.iter().all(|&t| entries().all(|e| e != t)));
}

/// What event, request and argument pointers lead to.
const PTR_CONTROLLER: u32 = 0x60_0100;
const CONTROLLER: u32 = 0x60_0110;
const PTR_INDEX: u32 = 0x60_0120;
const EVENT: u32 = 0x60_0140;
const REQUEST: u32 = 0x60_0160;
/// A list item widget, a text widget and the method table they all share.
const ITEM: u32 = 0x60_0200;
const TEXT: u32 = 0x60_0300;
const VTABLE: u32 = 0x60_0400;
/// A list, its row descriptors and a chain of child widgets.
const LIST: u32 = 0x60_0500;
const DESCRIPTORS: u32 = 0x60_0600;
const NODES: u32 = 0x60_0700;
const VARIANT: u32 = 0x60_0800;
const TAG_REFERENCE: u32 = 0x60_0900;
const TAGS: u32 = 0x60_0a00;
const NAME_TEXT: u32 = 0x60_0b00;
const OUT: u32 = 0x60_0c00;
/// The screen, what the allocator hands back and the saved profile rows.
const SCREEN: u32 = 0x60_2000;
const OBJECT: u32 = 0x60_6000;
const ROWS: u32 = 0x60_8000;
/// Room below for the 16 KiB frame of the profile list loader.
const SP: u32 = 0x61_f000;
const HEAP: (u32, u32) = (0x60_0000, 0x2_0000);
const STUBS: u32 = 0x70_0000;
const CALLBACK: u32 = STUBS + 0x400;
/// Virtual methods by table offset, the binder's callback and the handlers
/// that are called through it, with the bytes each pops.
const INDIRECT: [(u32, u32); 15] = [
    (STUBS + 0x10, 4),
    (STUBS + 0x2c * 4, 0),
    (STUBS + 0x30 * 4, 0),
    (STUBS + 0x3c * 4, 0),
    (STUBS + 0x48 * 4, 0),
    (STUBS + 0x4c * 4, 0),
    (STUBS + 0x50 * 4, 0),
    (STUBS + 0x54 * 4, 0),
    (STUBS + 0x58 * 4, 4),
    (STUBS + 0x5c * 4, 4),
    (STUBS + 0x60 * 4, 0),
    (STUBS + 0x64 * 4, 8),
    (CALLBACK, 4),
    (0x23_1db5, 4),
    (0x2b_2801, 4),
];
const CHKSTK: u32 = 0x32_0560;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const DATA: [(u32, u32); 6] = [
    (0x47_0000, 0x1000),
    (0x4e_3000, 0x2000),
    (0x4e_e000, 0x1000),
    (0x51_e000, 0x2000),
    (0x54_d000, 0x6000),
    HEAP,
];

/// Every stand-in callee and the bytes of arguments it pops.
fn callees() -> impl Iterator<Item = (u32, u32)> {
    CALLEES.into_iter().chain(INDIRECT)
}

fn row(index: u32) -> u32 {
    ROWS + 0x248 * (index % 4)
}

/// Sets what a callee leaves in EAX and returns what it writes. `args` is
/// the address of its first stack argument. ECX and EDX are kept, as the
/// bodies read them after callees known to preserve them.
fn answer(
    target: u32,
    k: u32,
    n: u32,
    cpu: &mut CpuAbi,
    args: u32,
    read: &dyn Fn(u32) -> u32,
) -> Vec<(u32, u32)> {
    let mix = (k.wrapping_mul(31) ^ n.wrapping_mul(7) ^ target).wrapping_mul(0x9e37_79b9) >> 24;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let mut writes = Vec::new();
    cpu.eax = match target {
        // Only moves the stack; see the pops.
        CHKSTK => return writes,
        // A failed allocation faults in retail too, so it always succeeds.
        0x1a_47fd | 0x23_2401 | 0x23_24a8 | 0x23_256c | 0x2b_28ca | 0x2b_2955 | 0x2b_7752
        | 0x2b_77e6 | 0x2b_78c5 => OBJECT,
        0x22_eeee => SCREEN,
        0x22_edb8 => pick(&[0, ITEM, ITEM, ITEM]),
        0x6_49c0 => pick(&[0, VARIANT, VARIANT]),
        0x14_82e8 => pick(&[0, TAG_REFERENCE, TAG_REFERENCE]),
        0x16_bae0 => pick(&[0, row(mix), row(mix >> 2), row(k)]),
        0x25_3c06 => TEXT,
        0x1a_2c81 => pick(&[0, 1, 2, 3, u32::MAX]),
        0x16_b840 => pick(&[0, 1, 2, 0x1_0003]),
        0x24_c447 => pick(&[0, 1, 2, 0xffff]),
        0x19_00ff => pick(&[0, 1, 0xffff]),
        0x19_9fd6 => pick(&[0, 1, 2, u32::MAX]),
        0x19_a279 => pick(&[2, 3, 3]),
        0x19_989d => pick(&[0, 1, 6]),
        0x19_c4e0 | 0x19_c440 | 0x19_c1f0 => pick(&[0, 1, u32::MAX]),
        // The row iterator fills its slot and runs out after a few rows.
        0x2b_2327 => {
            writes.push((cpu.edi, row(n)));
            u32::from(n < 2 + k % 6)
        }
        0x12_0e20 => {
            writes.push((cpu.ecx, pick(&[u32::MAX, 0, 1, 2, 3])));
            0
        }
        // Fills the profile handle count.
        0x21_5900 => {
            writes.push((read(args + 8), k % 4));
            0
        }
        // One saved game, sometimes carrying the name being looked for.
        0x6_c800 => {
            let name = if mix % 2 == 0 { *b"ab\0\0" } else { *b"ac\0\0" };
            writes.push((read(args) + 0xc, u32::from_le_bytes(name)));
            k % 3
        }
        0x1a_06f0 => {
            writes.push((read(args), mix % 5));
            0
        }
        // Fills the binder's callback slot and hands the block back in ECX.
        0x14_9f49 => {
            writes.push((cpu.ecx + 0x1c, CALLBACK));
            0
        }
        t if t == STUBS + 0x3c * 4 => TEXT,
        t if t == STUBS + 0x48 * 4 => ROWS,
        t if t == STUBS + 0x4c * 4 => pick(&[0, 1, 2, 3]),
        t if t == STUBS + 0x58 * 4 => {
            writes.push((read(args), pick(&[0, 1, 3, 4])));
            ROWS
        }
        t if t == STUBS + 0x5c * 4 => pick(&[0, TEXT, TEXT]),
        t if t == CALLBACK => pick(&[0, OBJECT]),
        _ => pick(&[0, 1, 2, 3]),
    };
    writes
}

/// The words the bodies follow, compare or count by, over noise.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) {
    for slot in [
        4, 0x2c, 0x30, 0x3c, 0x48, 0x4c, 0x50, 0x54, 0x58, 0x5c, 0x60, 0x64,
    ] {
        put(VTABLE + slot, STUBS + slot * 4);
    }
    put(PTR_CONTROLLER, CONTROLLER);
    put(CONTROLLER + 4, k % 4);
    put(PTR_INDEX, if k % 7 == 0 { u32::MAX } else { k / 2 % 4 });

    let (kind, button) = match entry {
        0x25_0b1e => (1 + k % 7, [0, 1, 2, 5, 0xc, 0xd, 3][(k / 7 % 7) as usize]),
        _ => (
            if k % 5 == 0 { 2 } else { 5 },
            [0xc, 0xd, 1, 0, 2][(k / 5 % 5) as usize],
        ),
    };
    put(EVENT, kind);
    put(EVENT + 4, k % 4);
    put(EVENT + 8, button);
    put(REQUEST, (k % 4) << 16);
    put(REQUEST + 4, k);
    put(REQUEST + 8, !k);

    put(ITEM, VTABLE);
    put(ITEM + 0x44, k % 11);
    put(ITEM + 0x70, if k % 5 == 0 { u32::MAX } else { k % 4 });
    put(TEXT, VTABLE);
    put(OBJECT, VTABLE);

    put(LIST + 0x3c, 1 + k % 4);
    put(LIST + 0x44, DESCRIPTORS);
    for i in 0..8 {
        put(DESCRIPTORS + 4 * i, ((k + i) % 7) << 16);
    }
    if matches!(entry, 0x24_9fcc | 0x24_a09b | 0x24_a190) {
        for i in 0..4 {
            let id = if (k + i) % 3 == 0 { u32::MAX } else { i };
            put(DESCRIPTORS + 8 * i + 4, id);
        }
    }
    for i in 0..3 {
        let node = NODES + 0x80 * i;
        put(node + 0x18, if i < k % 3 { node + 0x80 } else { 0 });
        put(node + 0x70, if (k + i) % 4 == 0 { u32::MAX } else { i });
    }
    put(VARIANT + 0x48, k);
    put(
        TAG_REFERENCE + 0x14,
        if k % 4 == 0 { u32::MAX } else { k % 4 },
    );
    for i in 0..4 {
        put(TAGS + 16 * i + 8, 0x1000 + i);
    }
    put(NAME_TEXT, u32::from_le_bytes(*b"ab\0\0"));

    for i in 0..4 {
        put(row(i), if (k + i) % 4 == 0 { u32::MAX } else { i });
        put(row(i) + 4, if (k + i) % 5 == 0 { u32::MAX } else { i });
        put(row(i) + 0x4c, (k + i) % 3);
        put(row(i) + 0x104, ((k + i) % 5) | (k / 2 % 5) << 8);
    }

    put(SCREEN, VTABLE);
    put(SCREEN + 0x14, if k % 6 == 0 { 0 } else { NODES });
    let selector = matches!(entry, 0x2b_7990 | 0x2c_8bf5);
    put(SCREEN + 0x70, if selector { k % 8 } else { LIST });
    put(
        SCREEN + 0x88,
        (k % 2) | (k / 2 % 2) << 8 | (k / 4 % 2) << 16,
    );
    put(SCREEN + 0x8c, if k % 3 == 0 { u32::MAX } else { k % 2 });
    put(SCREEN + 0x614, VTABLE);
    put(SCREEN + 0x684, LIST);
    for i in 0..4 {
        put(SCREEN + 0x814 + 4 * i, (k / 2 + i) % 2);
    }
    put(SCREEN + 0x9b4, k % 2);
    put(SCREEN + 0xa9c, k % 4);

    put(0x47_0a60, if k % 2 == 0 { u32::MAX } else { 2 });
    put(0x4e_3b44, TAGS);
    put(0x51_ea10, [0, 1, u32::MAX][(k % 3) as usize]);
    put(0x51_ec90, u32::from(k % 5 == 0));
    put(0x54_e5d4, [u32::MAX, 0, 1][(k / 2 % 3) as usize]);
    for controller in 0..4 {
        put(
            0x54_e8e0 + 0xc70 * controller,
            if (k + controller) % 2 == 0 { 0x10 } else { 0 },
        );
    }
    let first = (k % 21).wrapping_sub(1) & 0xff;
    put(
        0x54_e6f0,
        first | (k % 18) << 8 | (k % 7) << 16 | (k % 3) << 24,
    );
    put(0x54_e6f4, (k % 11) | (k % 5) << 8 | (k % 9) << 16);
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 5] {
    let id = if k % 6 == 0 { u32::MAX } else { k % 4 };
    match entry {
        0x23_26ce | 0x2b_7abe | 0x2c_87fe | 0x25_0b1e => [EVENT, 0, 0, 0, 0],
        0x23_284e | 0x2b_508c | 0x2b_7990 | 0x2c_8bf5 => [SCREEN, k, 0, 0, 0],
        0x23_28b5 | 0x2b_50d9 | 0x24_a30e => [PTR_CONTROLLER, PTR_INDEX, 0, 0, 0],
        0x23_29a7 => {
            cpu.esi = SCREEN;
            [PTR_CONTROLLER, 0, 0, 0, 0]
        }
        0x23_2aff => {
            cpu.esi = SCREEN;
            cpu.edi = PTR_CONTROLLER;
            [0; 5]
        }
        0x23_2b63 | 0x23_2bb4 | 0x23_2c05 | 0x23_2c4d => {
            cpu.esi = SCREEN;
            [PTR_CONTROLLER, 0, 0, 0, 0]
        }
        0x23_2c9e | 0x24_a2e7 => [k % 4, 0, 0, 0, 0],
        0x23_6ccf | 0x23_7379 => [OUT, OUT + 4, OUT + 8, 0, 0],
        0x24_9fcc => {
            cpu.esi = SCREEN;
            [0; 5]
        }
        0x24_a09b => [ITEM, k, 0, 0, 0],
        0x24_a150 | 0x24_a828 => {
            cpu.eax = SCREEN;
            [0; 5]
        }
        0x24_a64d => [id, 0, 0, 0, 0],
        0x24_a691 => [id, k / 2 % 2, 0, 0, 0],
        0x24_a763 | 0x24_a855 => {
            cpu.edi = SCREEN;
            [0; 5]
        }
        0x24_a7ec => {
            cpu.ecx = if k % 3 == 0 { 0 } else { ITEM };
            [k, k / 2 % 2, 0, 0, 0]
        }
        0x24_ab0c => [k % 4, OUT, NAME_TEXT, 0, 0],
        0x25_0a43 => {
            cpu.eax = ITEM;
            cpu.ecx = if k % 3 == 0 { 0 } else { OBJECT };
            [0; 5]
        }
        0x2b_505c => [k % 4, k, 0, 0, 0],
        0x2c_87be => {
            cpu.ebx = OBJECT;
            [1, 2, 3, 4, 5]
        }
        0x2c_88d5 => {
            cpu.eax = OBJECT;
            cpu.edi = k % 2;
            [1, 2, 3, 0, 0]
        }
        0x2c_8a02 | 0x2c_8acb => {
            cpu.eax = OBJECT;
            [1, 2, 3, 0, 0]
        }
        0x2c_8954 => {
            cpu.eax = REQUEST;
            cpu.esi = k % 4;
            [0; 5]
        }
        0x2c_89db => {
            cpu.ecx = k % 5;
            [0; 5]
        }
        // Loaders take a request; the rest read at most an opaque word.
        _ => [REQUEST, k, 0, 0, 0],
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_profile_menu_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1);
    let mut mem = Guest::new();
    for (start, len) in DATA {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
        .unwrap();
    mem.map_zeroed(STUBS, 0x1000, Permissions::RX).unwrap();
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
        for k in 0..96u32 {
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
                ecx: SCREEN,
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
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
                        trace.push((target, memory.u32(c.esp)?, *c));
                        let pops = if target == CHKSTK {
                            0u32.wrapping_sub(c.eax)
                        } else {
                            pops
                        };
                        let args = c.esp.wrapping_add(4);
                        let writes = answer(target, k, n, c, args, &|at| {
                            memory.u32(at).expect("callee argument")
                        });
                        for (at, value) in writes {
                            memory.set_u32(at, value)?;
                        }
                        memory.ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let mut n = 0;
            loop {
                assert!(n <= 256, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || callees().any(|(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, mut pops) = callees()
                    .find(|&(t, _)| t == at.eip)
                    .unwrap_or_else(|| panic!("{case}: stopped at {:#x}", at.eip));
                if target == CHKSTK {
                    pops = 0u32.wrapping_sub(at.eax);
                }
                let args = at.esp.wrapping_add(4);
                let resume = ram.read_u32(at.esp).unwrap();
                expected_calls.push((target, resume, at));
                at.eip = resume;
                at.esp = args.wrapping_add(pops);
                let writes = answer(target, k, n, &mut at, args, &|from| {
                    ram.read_u32(from).expect("callee argument")
                });
                for (to, value) in writes {
                    assert!(ram.load(to, &value.to_le_bytes()), "{case}: {to:#x}");
                }
                n += 1;
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 1_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?} {:?}",
                ctx.event(result.event_id)
            );
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{case}");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                crate::callback_abi::assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
    }
}
