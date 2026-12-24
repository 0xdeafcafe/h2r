use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 78);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 7823);
    let mut resumes = BTreeSet::new();
    for s in &SITES {
        let end = s.entry + s.len as u32;
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < end, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
    for target in [
        0x14_750b, 0x24_abae, 0x2b_7223, 0x07_f8a0, 0x25_0fb3, 0x2b_0149, 0x2b_8536,
    ] {
        assert!(targets().any(|t| t == target), "{target:#x}");
    }
}

const SCREEN: u32 = 0x60_0000;
/// The screen's scoreboard lists.
const LISTS: [u32; 6] = [0x684, 0x1540, 0x23fc, 0x32b8, 0x4178, 0x5034];
const OWNER: u32 = 0x60_6000;
const PARENT: u32 = 0x60_6100;
const ITEMS: u32 = 0x60_6200;
const SCRATCH: u32 = 0x60_6400;
const ITEM: u32 = 0x60_6600;
const WIDGET: u32 = 0x60_7000;
const RECORD: u32 = 0x60_7400;
const VARIANT: u32 = 0x60_8100;
const EVENT: u32 = 0x60_8200;
const REQUEST: u32 = 0x60_8300;
const INPUT: u32 = 0x60_8400;
const ROW: u32 = 0x60_8420;
const SEEDS: u32 = 0x60_8500;
const TABLE: u32 = 0x60_a000;
const SP: u32 = 0x61_0800;
const HEAP: (u32, u32) = (0x60_0000, 0x1_1000);
/// Stand-ins for virtual methods and callbacks, popping 0, 4 and 8 bytes.
const VIRTUAL: [(u32, u32); 3] = [(0x44_0000, 0), (0x44_0010, 4), (0x44_0020, 8)];
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x46_0000);
const GLOBALS: [(u32, u32); 5] = [
    (0x4e_7000, 0x1000),
    (0x50_2000, 0x1000),
    (0x51_e000, 0x1000),
    (0x54_d000, 0x6000),
    (0x55_c000, 0x2000),
];

fn callees() -> impl Iterator<Item = (u32, u32)> {
    CALLEES.into_iter().chain(VIRTUAL)
}

/// A callee's result and out-parameters: `n` counts the calls of the case and
/// `args` are the dwords above its return address.
fn answer(
    target: u32,
    entry: u32,
    k: u32,
    n: u32,
    cpu: &mut CpuAbi,
    args: [u32; 2],
) -> Vec<(u32, u32)> {
    let mix = (k.wrapping_mul(31) ^ n.wrapping_mul(7) ^ target).wrapping_mul(0x9e37_79b9) >> 24;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let asked = cpu.eax;
    let none = u32::MAX;
    cpu.eax = match target {
        // `load_lobby` writes through its allocation without a test.
        0x1a_47fd if entry == 0x24_fa4c => SCREEN,
        0x1a_47fd => pick(&[0, SCREEN]),
        0x1a_480d => pick(&[0, ITEMS, ITEMS]),
        0x16_b840 => pick(&[none, 0, 5, 0x1234_0007]),
        0x22_edb8 => pick(&[0, WIDGET, WIDGET + 0x100, WIDGET + 0x200]),
        0x22_ee17 => pick(&[0, WIDGET]),
        // The team count and cycling read the variant a second time untested.
        0x6_49c0 if matches!(entry, 0x25_0d5c | 0x25_1139) => VARIANT,
        0x6_49c0 => pick(&[0, VARIANT, VARIANT]),
        0x19_aaa5 => pick(&[RECORD, RECORD + 0x100]),
        0x19_c1f0 | 0x19_c5f0 => pick(&[0, RECORD, RECORD]),
        0x19_aa17 => pick(&[none, 0, 1, 2, 3]),
        0x19_0262 if asked < 3 => asked + 1,
        0x19_0262 => none,
        0x19_989d => mix % 9,
        0x19_9f34 | 0x19_a161 => mix % 4,
        0x19_a8d0 => pick(&[none, 0, 2, 3, 4]),
        0x19_a2ce => pick(&[3, 4, 8, 9, 10, 11]),
        0x5_9500 => pick(&[0, 1, 2, 3, 4, 5, 6, 7, 0xe, 0x13, none]),
        0x6_4a10 => pick(&[0, 1, 2, 3, 4]),
        0x18_fd7c => pick(&[0, 1, 7, 100, none]),
        0x18_f911 => pick(&[0, 1, 0x1_0001]),
        0x19_ad9c => pick(&[none, 0, 3]),
        0x19_adca => pick(&[none, 0]),
        _ => pick(&[0, 1, 0x1200, 0x3401]),
    };
    let mut writes = Vec::new();
    match target {
        // Fills the callback block at ECX, which it returns in ECX.
        0x14_9f49 => writes.push((cpu.ecx + 0x1c, VIRTUAL[1].0)),
        0x19_a84e => writes.extend([(args[0], pick(&[none, 5])), (args[1], pick(&[none, 6]))]),
        _ => {}
    }
    if target != 0x14_9f49 {
        cpu.ecx = 0x4444;
    }
    cpu.edx = 0xdead;
    writes
}

/// The words the bodies follow or count by, over noise.
fn world(k: u32, put: &mut impl FnMut(u32, u32)) {
    let bit = |n: u32| (k >> n) & 1;
    put(SCREEN, TABLE);
    put(SCREEN + 0x10, OWNER);
    put(SCREEN + 0x40, (k % 3) << 16);
    put(SCREEN + 0x70, ITEMS);
    for list in LISTS {
        put(SCREEN + list, TABLE);
    }
    let focus = (k % 8) as usize;
    let focused = match focus {
        0..6 => SCREEN + LISTS[focus],
        6 => OWNER,
        _ => 0,
    };
    put(SCREEN + 0x680, focused);
    put(SCREEN + 0x694, bit(1));
    put(
        SCREEN + 0x810,
        bit(0) | (bit(1) << 8) | (bit(2) << 16) | (bit(3) << 24),
    );
    for user in 0..4 {
        put(
            SCREEN + 0x814 + 4 * user,
            ((k >> user) & 1) | ((k % 5) << 16),
        );
    }
    put(SCREEN + 0x8a0, bit(2));
    put(SCREEN + 0x8a4, k % 6);
    put(SCREEN + 0x8a8, bit(3));
    put(SCREEN + 0x8ac, bit(4));
    put(SCREEN + 0x1424, [u32::MAX, 0, 2, 3][(k % 4) as usize]);
    put(SCREEN + 0x142c, (k % 4) | (bit(2) << 16));
    put(SCREEN + 0x1470, if k % 3 == 0 { 0x100 + k } else { 0 });
    put(SCREEN + 0x5ef0, bit(5));

    put(OWNER + 0x10, PARENT);
    put(PARENT + 0x10, SCREEN);
    put(ITEMS + 0x44, SCRATCH);
    // Counted apart from `SCREEN + 0x8a4`, so rows fall on both sides of it.
    put(ITEM + 0x70, if k % 7 == 0 { 0x1_0005 } else { (k / 8) % 6 });
    for i in 0..2 {
        put(
            RECORD + 0x7c + 0x100 * i,
            (k / (i + 1)).wrapping_mul(0x35) & 0xff,
        );
    }
    for at in (RECORD + 0xc54..RECORD + 0xc64).step_by(4) {
        put(at, (k % 4).wrapping_mul(0x0101_0101));
    }
    put(VARIANT + 0x44, k % 11);
    put(VARIANT + 0x48, k % 64);
    put(VARIANT + 0xb4, [0, 2, 8][(k % 3) as usize]);
    put(EVENT, if k % 3 == 0 { 5 } else { 1 });
    put(EVENT + 4, k % 4);
    put(EVENT + 8, [1, 0xd, 2][(k % 3) as usize]);
    put(INPUT, INPUT + 0x10);
    put(INPUT + 0x14, k % 4);
    put(ROW, if k % 9 == 0 { u32::MAX } else { k % 5 });
    put(SEEDS + 4, k.wrapping_mul(0x1234_5677));
    for (slot, stub) in [(0x1c, 1), (0x44, 0), (0x48, 1), (0x58, 2), (0x5c, 0)] {
        put(TABLE + slot, VIRTUAL[stub].0);
    }

    put(0x4e_7408, SEEDS);
    put(0x50_224c, k % 11);
    put(0x51_ec08, k % 5);
    put(0x51_ec0c, (k % 6).wrapping_sub(1));
    put(0x51_ec98, bit(1) | (bit(2) << 8));
    put(0x54_d5b8, k.wrapping_mul(0x333));
    for user in 0..4 {
        let profile = if (k + user) % 3 == 0 { u32::MAX } else { user };
        put(0x54_e8e4 + 0xc70 * user, profile);
    }
    for player in 0..16 {
        put(0x55_cbf8 + 0x114 * player, u32::from(k % 5 == 0));
    }
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 4] {
    let mut stack = [k % 3, k % 5, k % 2, 1];
    match entry {
        0x23_2d54 | 0x23_2d67 | 0x24_fa12 => cpu.ecx = WIDGET,
        0x23_31a2 => {
            cpu.eax = SCREEN;
            cpu.ebx = if k % 2 == 0 { 0xb9 } else { 0x10 };
        }
        0x23_32bc | 0x23_3319 | 0x23_4169 | 0x23_469d | 0x24_fa23 | 0x24_fa88 => cpu.eax = SCREEN,
        0x23_42ac | 0x23_44cc | 0x23_47ef | 0x23_4a5a => cpu.eax = SCREEN,
        0x23_37e9 | 0x23_3892 | 0x23_3a41 | 0x23_3b44 | 0x23_3bf8 | 0x23_3cac => {
            cpu.eax = SCREEN;
            stack[0] = if k % 2 == 0 { 0xb9 } else { k };
        }
        0x23_334f | 0x23_3395 | 0x24_fa4c => stack[0] = REQUEST,
        0x23_36ef => stack[0] = EVENT,
        0x23_3792 => {
            cpu.edi = SCREEN;
            cpu.esi = EVENT;
        }
        0x23_3dcd => {
            cpu.eax = (k % 6).wrapping_sub(1);
            cpu.esi = SCREEN;
        }
        0x23_3ea9 => stack[0] = ITEM,
        0x23_3f0f | 0x23_3fd5 => cpu.eax = k % 16,
        0x23_403c | 0x23_46c8 => stack = [INPUT, ROW, 0, 0],
        0x24_fba2 | 0x25_0dae => cpu.edi = SCREEN,
        0x24_fbea | 0x25_0332 | 0x25_03c0 => stack[0] = SCREEN,
        0x24_fc53 => stack[0] = ROW,
        0x24_fd41 => stack = [ROW, INPUT + 0x14, 0, 0],
        0x24_ff0a | 0x25_0804 | 0x25_0eb7 => cpu.ebx = SCREEN,
        0x24_ff61 => {
            cpu.eax = k % 2;
            stack[0] = if k % 3 == 0 { 0 } else { VARIANT };
        }
        0x25_0a8b => cpu.esi = SCREEN,
        0x25_0cda => {
            cpu.eax = k % 4;
            cpu.esi = SCREEN;
        }
        0x25_0d5c => {
            cpu.eax = k % 4;
            stack[0] = if k % 2 == 0 { 1 } else { u32::MAX };
        }
        0x25_0f3a => {
            cpu.eax = SCREEN;
            cpu.ebx = if k % 5 == 0 { 0 } else { VARIANT };
        }
        0x25_10aa | 0x25_12f8 => cpu.ecx = k % 5,
        0x25_1188 => cpu.ecx = k % 0x1c,
        0x25_1364 => cpu.eax = if k % 3 == 0 { 0 } else { VARIANT },
        _ => {}
    }
    stack
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_lobby_screen_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1);
    let mut mem = Guest::new();
    for (start, len) in GLOBALS.into_iter().chain([HEAP]) {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RW)
        .unwrap();
    // The white the name plate falls back to is read from the image.
    let white = image.xbe.bytes_at(0x44_ae90, 4).unwrap();
    mem.write_bytes(0x44_ae90, white, 1).unwrap();
    mem.protect(CODE.0, Permissions::RX).unwrap();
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
        let entry = s.entry;
        for k in 0..128u32 {
            let case = format!("{entry:#x} case {k}");
            let mut regions: Vec<(u32, Vec<u8>)> = GLOBALS
                .into_iter()
                .chain([HEAP])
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
            world(k, &mut put);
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
            // The name plate's copies also run downwards.
            if entry == 0x23_3f0f && k & 4 != 0 {
                cpu.eflags |= 0x400;
            }
            let stack = arguments(entry, k, &mut cpu);
            put(SP, HARNESS_EXIT);
            for (i, argument) in (1..).zip(stack) {
                put(SP + 4 * i, argument);
            }
            for (start, bytes) in &regions {
                assert!(ram.load(*start, bytes));
                rt.memory().write_bytes(*start, bytes, 1).unwrap();
            }
            let calls = Arc::new(AtomicU32::new(0));
            rt.edit_dispatch(|d| {
                for (target, pops) in callees() {
                    let calls = calls.clone();
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        let mut memory = ctx.memory();
                        let mut args = [0; 2];
                        for (i, argument) in (1..).zip(&mut args) {
                            *argument = memory.u32(c.esp + 4 * i)?;
                        }
                        let n = calls.fetch_add(1, Ordering::Relaxed);
                        for (at, value) in answer(target, entry, k, n, c, args) {
                            memory.set_u32(at, value)?;
                        }
                        memory.ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut n = 0;
            loop {
                assert!(n <= 1024, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || callees().any(|(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = callees().find(|&(t, _)| t == at.eip).unwrap();
                let args =
                    std::array::from_fn(|i| ram.read_u32(at.esp + 4 + 4 * i as u32).unwrap());
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                for (to, value) in answer(target, entry, k, n, &mut at, args) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
                n += 1;
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 10_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?}"
            );
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                crate::callback_abi::assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
    }
}
