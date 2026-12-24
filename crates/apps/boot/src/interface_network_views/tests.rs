use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn protected_settings_keep_flags_on_a_failed_write() {
    let mut mem = Guest::new();
    mem.map_zeroed(ITEM & !0xfff, 0x1000, Permissions::RX)
        .unwrap();
    let mut cpu = CpuAbi {
        eflags: 0x8d7,
        eflags_defined: 0x41,
        ..CpuAbi::default()
    };
    for update in [clear, or_minus_one] {
        let fault = update(&mut cpu, &mut mem, ITEM).unwrap_err();
        assert_eq!(fault.reason, runtime::guest::FaultReason::Protection);
        assert_eq!((cpu.eflags, cpu.eflags_defined), (0x8d7, 0x41));
    }
}

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 71);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry - p[0].lead + p[0].len as u32 <= p[1].entry - p[1].lead)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 4780);
    let mut resumes = BTreeSet::new();
    for s in SITES {
        for &pc in s.resumes {
            let end = s.entry - s.lead + s.len as u32;
            assert!(pc > s.entry && pc < end, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

const ITEM: u32 = 0x60_0b00;
const OUT: u32 = 0x60_2c00;
const GLOBALS: u32 = 0x60_1000;
const MEMBERS: u32 = 0x60_3000;
const RECORDS: u32 = 0x60_6000;
const CONTROLLERS: u32 = 0x60_8000;
const SP: u32 = 0x61_0800;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x46_0000);
/// The jump table `session_game_mode` reads.
const MODE_TABLE: (u32, usize) = (0x19_a2a6, 40);
const REGIONS: [(u32, u32); 8] = [
    (0x4d_8000, 0x1000),
    (0x4e_6000, 0x1000),
    (0x4e_e000, 0x1000),
    (0x51_0000, 0x1000),
    (0x52_7000, 0x1000),
    (0x54_e000, 0x4000),
    (0x60_0000, 0x9000),
    (0x60_f000, 0x2000),
];

/// Fills a callee's out-parameters and result: `args` are the dwords above its
/// return address. Returns the words it writes.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi, args: [u32; 6]) -> Vec<(u32, u32)> {
    let mix = (cpu.eax ^ cpu.ecx.rotate_left(7) ^ cpu.esi.rotate_left(13) ^ target ^ k)
        .wrapping_mul(0x9e37_79b9)
        >> 27;
    let pick = |values: &[u32]| values[mix as usize % values.len()];
    let on_stack = |at: u32| (0x60_f000..0x61_1000).contains(&at);
    let mut writes = Vec::new();
    let asked = cpu.eax;
    cpu.eax = match target {
        0x5_8d70 | 0x5_96d0 | 0x6_4bc0 => pick(&[0, 1, 1, 1]),
        0x5_9670 | 0x5_96a0 => pick(&[0, 1, 1, 1]),
        0x5_a680 => MEMBERS,
        0x5_92d0 => mix % 10,
        0x5_94f0 => mix % 6,
        0x5_9570 => mix % 8,
        0x6_87e0 => mix % 16,
        0x6_4c40 => pick(&[u32::MAX, 0, 1, 2, 3]),
        0x6_4160 => pick(&[0, 1, 2]),
        0x6_49c0 => pick(&[0, ITEM, ITEM, ITEM]),
        0x6_42d0 | 0xb_35e0 | 0x19_2e60 | 0x19_c270 => pick(&[0, ITEM, ITEM]),
        0x6_4a60 | 0x6_41f0 => pick(&[u32::MAX, 0, 1, 100]),
        0x6_4ab0 => pick(&[0, 1, 2]),
        0x19_0262 if asked < 2 => asked + 1,
        0x19_0262 => u32::MAX,
        0x19_a2ce => pick(&[8, 9, 10, 11]),
        0x12_0e70 => pick(&[u32::MAX, 0]),
        0x19_10d9 => pick(&[0, 0x69, 0x80]),
        _ => pick(&[0, 1, 0x1200, 0x3401]),
    };
    match target {
        // Retail hands back the membership, which `0x19ad39` reads through.
        // Null keeps that callee's empty path reachable from its callers.
        0x5_9670 | 0x5_96a0 => writes.push((cpu.edx, pick(&[0, MEMBERS, MEMBERS]))),
        0x5_96d0 => writes.push((cpu.edi, k % 3)),
        0x5_97d0 => writes.push((cpu.esi, MEMBERS)),
        0x6_4970 => writes.push((args[0], if k % 3 == 0 { u32::MAX } else { k % 5 })),
        0x6_4bc0 => writes.extend([(args[0], k % 2), (args[0] + 4, 0)]),
        0x6_56e0 => {
            // The last argument is the records, the one before it the mask;
            // the others, when on the stack, a machine or an index.
            writes.push((args[5], RECORDS));
            writes.push((args[4], (k / 2).wrapping_mul(0x1005)));
            if on_stack(args[0]) {
                writes.push((args[0], k % 3));
            }
            if on_stack(args[2]) {
                writes.push((args[2], CONTROLLERS));
            }
            for register in [cpu.edi, cpu.esi] {
                if on_stack(register) {
                    writes.push((register, k % 3));
                }
            }
        }
        _ => {}
    }
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    writes
}

/// The words the bodies follow or count by, over noise.
fn world(k: u32, put: &mut impl FnMut(u32, u32)) {
    let bit = |n: u32| (k >> n) & 1;
    put(SQUADS, bit(0) | (bit(3) << 8));
    put(SIGNED_IN_STATE, bit(1));
    put(0x4d_8f14, k % 5);
    put(0x4e_6948, GLOBALS);
    put(GLOBALS + 8, 2 + bit(2));
    put(0x52_74fc, k % 20);
    put(0x51_098c, if k % 3 == 0 { u32::MAX } else { 7 });
    for row in 0..3 {
        put(SESSIONS + row * SESSION, ((k >> row) & 1) << 4);
        put(
            SESSIONS + row * SESSION + 4,
            if (k + row) % 4 == 0 { u32::MAX } else { row },
        );
    }
    // The noted session: flag, id and number.
    put(NOTED, bit(4) | ((k % 2) << 8));
    put(NOTED + 5, 0);
    put(NOTED + 9, (k % 3) << 16);
    put(ITEM, if k % 3 == 0 { 5 } else { 4 });
    put(ITEM + 4, ITEM);
    put(ITEM + 0x44, k % 11);
    put(ITEM + 0x12c, [0, 1, 16, 17, 0xffff][(k % 5) as usize]);
    put(MEMBERS + 0x10cc, k % 17);
    put(MEMBERS + 0x10d0, k.wrapping_mul(0x1111));
    put(MEMBERS + 0x111c, (k / 2).wrapping_mul(0x1005));
    for i in 0..16 {
        let at = RECORDS + i * PLAYER;
        put(
            at + 8,
            [0x10, 0x11, 0xbad0_0000, 0x20][((i + k) % 4) as usize],
        );
        put(at + 0xc, (i + k / 4) % 3);
        put(at + 0x14, (i + k) % 5);
    }
    for i in 0..3 {
        for j in 0..4 {
            put(
                CONTROLLERS + i * 0x10c + 0xfc + 4 * j,
                if (j + k) % 3 == 0 { u32::MAX } else { j },
            );
        }
    }
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 3] {
    let mut stack = [k % 3, k % 5, 0];
    match entry {
        0x19_997f => cpu.eax = k % 6,
        0x19_999e | 0x19_99bf => stack[0] = k % 5,
        0x19_9b6a => cpu.eax = (k % 5).wrapping_sub(1),
        0x19_9bef => {
            cpu.ecx = if k % 4 < 2 { 0 } else { ITEM };
            stack[0] = ITEM;
        }
        0x19_a02d => {
            cpu.esi = OUT;
            stack[0] = OUT + 4;
        }
        0x19_a1d4 => cpu.esi = k % 16,
        // Both are places the retail callee writes through.
        0x19_a84e => stack = [OUT, OUT + 4, 0],
        0x19_a50f => cpu.ecx = k % 32,
        0x19_a5fd => stack[0] = k % 0x1c,
        0x19_a78e | 0x19_a7e9 => cpu.eax = k % 3,
        0x19_a9b4 => cpu.eax = if k % 7 == 0 { u32::MAX } else { k % 20 },
        0x19_aaa5 | 0x19_ab0e | 0x19_ab77 | 0x19_abe4 => cpu.eax = k % 16,
        0x19_ad39 => {
            cpu.eax = if k % 7 == 0 { 0 } else { MEMBERS };
            stack[0] = k % 4;
        }
        0x19_b0e1 => cpu.eax = k,
        _ => {}
    }
    stack
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_networking_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(0x60_0000..0x61_1000);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RW)
        .unwrap();
    let table = image.xbe.bytes_at(MODE_TABLE.0, MODE_TABLE.1).unwrap();
    for (i, word) in (0..).zip(table.chunks_exact(4)) {
        let word = u32::from_le_bytes(word.try_into().unwrap());
        mem.set_u32(MODE_TABLE.0 + 4 * i, word).unwrap();
    }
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
    for s in SITES {
        assert!(graph.functions.contains_key(&s.entry), "{:#x}", s.entry);
        assert!(
            graph.interior.get(&s.entry).is_none_or(|&o| o == s.entry),
            "{:#x}",
            s.entry
        );
        let cases = if s.entry == 0x19_b0e1 { 256 } else { 64u32 };
        for k in 0..cases {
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
                ecx: ITEM,
                edx: 0x2222,
                esi: 0x3333,
                edi: 0x4444,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            if matches!(s.entry, 0x19987f | 0x19b304) && k & 2 != 0 {
                cpu.eflags |= 0x400;
            }
            let stack = arguments(s.entry, k, &mut cpu);
            put(SP, HARNESS_EXIT);
            for (i, argument) in (1..).zip(stack) {
                put(SP + 4 * i, argument);
            }
            rt.edit_dispatch(|d| {
                for (target, pops) in CALLEES {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        let mut memory = ctx.memory();
                        let mut args = [0; 6];
                        for (i, argument) in (1..).zip(&mut args) {
                            *argument = memory.u32(c.esp + 4 * i)?;
                        }
                        for (at, value) in answer(target, k, c, args) {
                            memory.set_u32(at, value)?;
                        }
                        memory.ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut steps = 0;
            loop {
                steps += 1;
                assert!(steps <= 1024, "{:#x} case {k} did not return", s.entry);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || CALLEES.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{:#x} case {k}: {error}", s.entry));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *CALLEES.iter().find(|&&(t, _)| t == at.eip).unwrap();
                let args =
                    std::array::from_fn(|i| ram.read_u32(at.esp + 4 + 4 * i as u32).unwrap());
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                for (to, value) in answer(target, k, &mut at, args) {
                    assert!(ram.load(to, &value.to_le_bytes()));
                }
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
