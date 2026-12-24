use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

#[test]
fn failed_leave_preserves_both_stack_registers() {
    let mut cpu = CpuAbi {
        esp: SP,
        ebp: OBJECT,
        ..Default::default()
    };
    let fault = leave(&mut cpu, &Guest::new()).unwrap_err();
    assert_eq!(fault.addr, OBJECT);
    assert_eq!((cpu.esp, cpu.ebp), (SP, OBJECT));
}

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.len(), 42);
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 4792);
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

/// Use the image's entry boundaries and all callback owners. Raw discovery
/// retains callers that boot replaces and has no native target ownership.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_lift_drops_every_entry_and_keeps_the_targets() {
    crate::register_image_entries();
    let image = crate::callback_abi::image();
    let (analysis, _) = recomp::analyze_cached(image.xbe, None).unwrap();
    let mut plan = crate::registration::lift_replaced();
    plan.entries.retain(|entry, _| analysis.functions.contains_key(entry));
    plan.declared.retain(|entry, _| analysis.functions.contains_key(entry));
    let keep = plan.keep(image.xbe, &analysis);
    for entry in entries() {
        assert_eq!(plan.entries[&entry].feature, FEATURE);
        assert!(keep.dropped.contains_key(&entry), "{entry:#x} stays lifted: {:x?}", keep.path(entry));
    }
    for target in targets() {
        assert!(keep.kept.contains(&target) || plan.entries.contains_key(&target), "{target:#x} is lost");
    }
}

const HEAP: (u32, u32) = (0x60_0000, 0x1_0000);
/// The object the lifecycle methods build or destroy.
const OBJECT: u32 = 0x60_0000;
/// A live input state.
const PAD: u32 = 0x60_4000;
const STICK: u32 = 0x60_4100;
const BLOCK: u32 = 0x60_4200;
/// What `0x4e0350`, `0x4e6948` and `0x510c54` point at.
const SESSION: u32 = 0x60_4300;
const GAME: u32 = 0x60_4400;
const FLAGS: u32 = 0x60_4500;
/// A profile to save and a configuration to fill.
const PROFILE: u32 = 0x60_5000;
const CONFIG: u32 = 0x60_6000;
const SP: u32 = 0x60_f000;
/// The callback `0x149f49` leaves for the dialog answers.
const CALLBACK: u32 = 0x70_0000;
/// Retail's button jump table.
const TABLE: u32 = 0x19_0bf4;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
const DATA: [(u32, u32); 7] = [
    (0x4e_0000, 0x7000),
    (0x51_0000, 0x1000),
    (0x54_d000, 0x1000),
    (0x54_e000, 0x4000),
    (0x55_c000, 0x1000),
    (0x55_e000, 0x1000),
    HEAP,
];

/// Every stand-in callee for the body at `entry`, and the argument bytes it
/// pops.
fn callees(entry: u32) -> impl Iterator<Item = (u32, u32)> {
    CALLEES
        .into_iter()
        .chain([(CALLBACK, 4)])
        .filter(move |&(target, _)| target != entry)
}

fn mix(k: u32, n: u32) -> u32 {
    (k.wrapping_mul(31) ^ n.wrapping_mul(7)).wrapping_mul(0x9e37_79b9) >> 24
}

fn pick(seed: u32, values: &[u32]) -> u32 {
    values[seed as usize % values.len()]
}

/// Sets what a callee leaves in the registers, and returns what it stores.
fn answer(target: u32, k: u32, n: u32, cpu: &mut CpuAbi) -> Vec<(u32, u32)> {
    let seed = mix(k, n ^ target);
    let mut writes = Vec::new();
    cpu.eax = match target {
        // The next controller, or none.
        0x19_0262 => {
            if cpu.eax < 3 {
                cpu.eax + 1
            } else {
                u32::MAX
            }
        }
        0x12_49a0 => pick(seed, &[0, PAD, PAD, PAD]),
        0x6_b5d0 => pick(seed, &[0, 1, 2, 3, u32::MAX]),
        0x6_4cf0 => pick(seed, &[0, BLOCK, BLOCK]),
        // The count slots are in EBX.
        0xa_bd00 => {
            writes.push((cpu.ebx, seed % 2));
            1
        }
        0xa_c1b0 => {
            writes.push((cpu.ebx, seed % 4));
            1
        }
        // The profile's file index is in EBX, its level 0x5c into EAX.
        0x18_fc44 => {
            writes.push((cpu.ebx, pick(seed, &[u32::MAX, 3, 4])));
            writes.push((cpu.eax + 0x5c, seed % 3));
            cpu.eax
        }
        // The dialog's callback goes into its frame.
        0x14_9f49 => {
            writes.push((cpu.ecx + 0x1c, CALLBACK));
            cpu.eax
        }
        0x18_f911 => pick(seed, &[0, 1, 2, 0xffff]),
        _ => pick(seed, &[0, 1, 0x100, 0x1201, 5]),
    };
    // The dialog builder keeps ECX for its caller, and it and the two
    // controller helpers keep EDX, which the member loops count in.
    if target != 0x14_9f49 {
        cpu.ecx = 0x4444;
    }
    if !matches!(target, 0x14_9f49 | 0x19_00a5 | 0x19_0262) {
        cpu.edx = 0xdead;
    }
    writes
}

/// The controller records, input states and globals, over noise.
fn world(k: u32, put: &mut impl FnMut(u32, u32)) {
    for i in 0..4 {
        let record = BASE + STRIDE * i;
        let seed = mix(k, i);
        put(record, (k.wrapping_add(i * 5).wrapping_mul(0x13)) & 0x7f);
        put(record + 4, pick(seed, &[u32::MAX, 0, 3, 4]));
        put(record + 0x1f8, pick(seed >> 1, &[u32::MAX, 5]));
        put(
            record + 0x1fc,
            pick(seed >> 2, &[u32::MAX, 0x8000_0000, 3, 0x20]),
        );
        let live = if (k + i) % 3 == 0 { 0 } else { seed };
        put(record + 0x4e0, live);
        put(record + 0x4e4, 0);
        put(record + 0xc14, pick(seed >> 3, &[u32::MAX, 7]));
        put(record + 0xc18, pick(seed >> 4, &[u32::MAX, 9]));
        put(record + 0xc5c, k % 3);
        put(record + 0xc60, pick(seed, &[0, 1, 2, 8, 0x10]));
        put(record + 0xc64, (k + i) & 0x101);
        if k % 4 == 0 {
            // The voice block already matches what `0x64cf0` answers.
            put(record + 0xc64, 0x0007_0001);
            put(record + 0xc68, 0x0009_0000);
            put(record + 0xc6c, 0);
        }
        put(PADS + 4 * i, (k >> i) & 1);
        put(
            0x55_e758 + 4 * i,
            pick(seed, &[0, 0x7fff, 0x8001, 0x0064_0000, 0x7fff_0000]),
        );
        put(
            0x55_e768 + 4 * i,
            0x1000 - pick(seed >> 1, &[0, 0x10, 0x200]),
        );
    }
    put(BLOCK, 7);
    put(BLOCK + 4, 9);
    put(0x55_e778, k.wrapping_mul(0x0101_0101) & 0x0100_0100);
    put(0x55_1aa0, k % 3);
    put(0x55_1ae0, pick(k, &[0, 1, 0x100, 0x1_0000, 0x0100_0000]));
    put(0x55_1ae4, k / 3 % 2);
    put(0x54_d5b8, 0x1000);
    put(0x4e_0350, if k % 3 == 0 { 0 } else { SESSION });
    put(SESSION + 0x10, k / 3 % 2);
    put(0x4e_6948, GAME);
    put(GAME + 8, pick(k / 2, &[0, 1, 3]));
    put(0x51_0c54, FLAGS);

    for at in (0x10..0x20).step_by(4) {
        put(PAD + at, 0);
    }
    // One button down, or none.
    if k % 3 == 0 {
        let button = 0x10 + k / 3 % 16;
        put(PAD + (button & !3), 1 << (8 * (button & 3)));
    }
    let axes = [0, 0x64, 0x7fff, 0x8001, 0x7332, 0x8cce, 0x7331];
    let stick = pick(k / 2, &axes) | pick(k / 14, &axes) << 16;
    put(PAD + 0x40, stick);
    put(STICK, stick);
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 5] {
    let index = k % 4;
    match entry {
        0x18_f35e | 0x18_f564 => {
            cpu.ecx = OBJECT;
            [0; 5]
        }
        0x18_f372 => {
            cpu.eax = OBJECT;
            [k, 0, 0, 0, 0]
        }
        0x18_f3f0 => {
            cpu.eax = if k % 5 == 0 { 0xffff_ff70 } else { OBJECT };
            [0; 5]
        }
        0x18_f40e => {
            cpu.esi = OBJECT;
            [0; 5]
        }
        0x18_f4bb => {
            cpu.esi = OBJECT;
            [1, 2, 3, 0, 0]
        }
        0x18_f533 => {
            cpu.edi = OBJECT;
            [0; 5]
        }
        0x18_f548 => [OBJECT, 0, 0, 0, 0],
        0x18_fcc4 | 0x18_fd20 => {
            let profile = if k % 3 == 0 {
                BASE + STRIDE * index + 0x18
            } else {
                PROFILE
            };
            [index, profile, if k % 5 == 0 { u32::MAX } else { 5 }, 0, 0]
        }
        0x18_fd94 => {
            cpu.ecx = index;
            cpu.eax = if k % 3 == 0 { 0 } else { PROFILE };
            [if k % 7 == 0 { 0 } else { CONFIG }, 0, 0, 0, 0]
        }
        0x18_fe9e => {
            cpu.edi = index;
            [0; 5]
        }
        0x19_0001 => [index, PROFILE, 0, 0, 0],
        0x19_034d => {
            cpu.eax = index;
            [1, 2, 3, k % 2, 5]
        }
        0x19_03c2 => {
            cpu.esi = pick(k, &[u32::MAX, 0, 1, 2]);
            [index, 0, 0, 0, 0]
        }
        0x19_052c => {
            (cpu.esi, cpu.edi) = (PROFILE, CONFIG);
            cpu.ecx = index;
            [0; 5]
        }
        0x19_0728 | 0x19_0eb3 | 0x19_0f9b => [index, 0, 0, 0, 0],
        0x19_07bf => [k % 3, pick(k / 3, &[0, 0xf9, 0xfa, 0xffff]), 0, 0, 0],
        0x19_07d6 => [0x1000, 0, 0, 0, 0],
        0x19_0a3d => {
            cpu.ecx = index;
            [STICK, 0x1000, 0xb, 0, 0]
        }
        0x19_0b65 => {
            cpu.ecx = index;
            let id = pick(k, &[0, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15]);
            [id, 0, 0, 0, 0]
        }
        0x19_0d0a => {
            cpu.eax = index;
            [0; 5]
        }
        0x19_1234 => {
            cpu.esi = index;
            [0; 5]
        }
        _ => [k, 0, 0, 0, 0],
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_controller_and_dialog_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP.0..HEAP.0 + HEAP.1);
    let table = image.xbe.bytes_at(TABLE, 0x40).unwrap().to_vec();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    for s in &SITES {
        let entry = s.entry;
        assert!(graph.functions.contains_key(&entry), "{entry:#x}");
        assert!(
            graph.interior.get(&entry).is_none_or(|&o| o == entry),
            "{entry:#x}"
        );
        let body = image.xbe.bytes_at(entry, s.len).unwrap();
        let returns: Vec<_> =
            iced_x86::Decoder::with_ip(32, body, entry.into(), iced_x86::DecoderOptions::NONE)
                .into_iter()
                .filter(|ins| ins.mnemonic() == iced_x86::Mnemonic::Call)
                .map(|ins| ins.next_ip32())
                .collect();
        assert_eq!(returns.as_slice(), s.resumes, "{entry:#x}");

        // Some bodies call others here, so each gets its own dispatch.
        let mut mem = Guest::new();
        for (start, len) in DATA {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RW)
            .unwrap();
        mem.write_bytes(TABLE, &table, 1).unwrap();
        mem.protect(CODE.0, Permissions::RX).unwrap();
        mem.map_zeroed(CALLBACK, 0x1000, Permissions::RX).unwrap();
        let roots = [Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);

        for k in 0..192u32 {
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
            world(k, &mut put);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: SP + 0x100,
                eax: k,
                ebx: 0x1111,
                ecx: k % 4,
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
            if entry == 0x18_f35e && k % 2 != 0 {
                cpu.ecx = PROFILE;
                cpu.eflags |= 0x400;
            }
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
                for (target, pops) in callees(entry) {
                    let calls = calls.clone();
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        let mut memory = ctx.memory();
                        let mut trace = calls.lock().unwrap();
                        let n = trace.len() as u32;
                        trace.push((target, memory.u32(c.esp)?, *c));
                        for (at, value) in answer(target, k, n, c) {
                            memory.set_u32(at, value)?;
                        }
                        memory.ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected = Vec::new();
            loop {
                let n = expected.len() as u32;
                assert!(n <= 512, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || callees(entry).any(|(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = callees(entry)
                    .find(|&(t, _)| t == at.eip)
                    .unwrap_or_else(|| panic!("{case}: stopped at {:#x}", at.eip));
                let resume = ram.read_u32(at.esp).unwrap();
                expected.push((target, resume, at));
                for (to, value) in answer(target, k, n, &mut at) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
                at.eip = resume;
                at.esp = at.esp.wrapping_add(4).wrapping_add(pops);
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 4_000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?} {:?}",
                ctx.event(result.event_id)
            );
            assert_eq!(*calls.lock().unwrap(), expected, "{case} calls");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, bytes) in &regions {
                let retail = &ram.bytes[*start as usize..*start as usize + bytes.len()];
                crate::callback_abi::assert_memory(&rt.memory(), *start, retail, &case);
            }
        }
    }
}
