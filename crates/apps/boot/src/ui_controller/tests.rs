use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_bodies_are_ordered_and_resumes_follow_their_calls() {
    assert_eq!(SITES.len(), 28);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + unhex(p[0].bytes).len() as u32 <= p[1].entry)
    );
    assert_eq!(
        SITES.iter().map(|s| unhex(s.bytes).len()).sum::<usize>(),
        1312
    );
    let mut resumes = BTreeSet::new();
    for s in SITES {
        let body = unhex(s.bytes);
        for &pc in s.resumes {
            let at = (pc - s.entry) as usize;
            assert_eq!(body[at - 5], 0xe8, "{pc:#x}");
            assert!(resumes.insert(pc));
        }
    }
}

const OBJECT: u32 = 0x60_0000;
const OUT: u32 = 0x60_1000;
const OUT_WORD: u32 = 0x60_2000;
const SP: u32 = 0x61_0800;
/// The handle table, the last campaign level, the records, and scratch.
const REGIONS: [(u32, u32); 5] = [
    (0x4e_6000, 0x1000),
    (0x51_0000, 0x1000),
    (0x54_d000, 0x6000),
    (OBJECT, 0x3000),
    (0x60_f000, 0x2000),
];
/// Callees outside this module, which both sides answer with the same stub.
const STUBS: [u32; 4] = [VOICE_OVERRIDE, FILL_PROFILES, LAST_LEVEL, LEVEL_PATH];

fn stub(target: u32, k: u32, cpu: &mut CpuAbi, mut write: impl FnMut(u32, u32)) {
    if target == FILL_PROFILES {
        for i in 0u32..0x70 {
            // Records with and without an ID, and with every status bit.
            let value = match (i % 0x1c, k % 3) {
                (0 | 1, 0) => 0,
                (2, 1) => 0x1_0000,
                (2, 2) => 0,
                _ => i.wrapping_add(k).wrapping_mul(0x9e37_79b9),
            };
            write(cpu.ebx + 4 * i, value);
        }
    }
    cpu.eax = match target {
        VOICE_OVERRIDE => u32::from(k == 7) * 0x80,
        _ => [u32::MAX, 0, 1, 2][k as usize % 4],
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_query_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    assert_eq!(ram.base, 0);
    ram.bytes.resize(0x61_2000, 0);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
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
    // The runner checks instruction permissions on native transfers too.
    mem.map_zeroed(0x1_0000, 0x40_0000, Permissions::RX).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    for s in SITES {
        assert!(!graph.interior.contains_key(&s.entry), "{:#x}", s.entry);
        for k in 0..12u32 {
            let slot = [0, 1, 2, 3, u32::MAX][k as usize % 5];
            for (start, len) in REGIONS {
                for at in (start..start + len).step_by(4) {
                    let mut value = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                    // Sentinels the queries look for.
                    let record = at.wrapping_sub(BASE) % STRIDE;
                    let empty = k % 3 == 0 && (record == 0xc14 || record == 0xc18);
                    if empty || (at == 0x51_0840 && k % 2 == 0) {
                        value = u32::MAX;
                    }
                    if k % 4 == 3 && (record == 0x4e0 || record == 0x4e4 || start == 0x4e_6000) {
                        value = 0;
                    }
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                assert!(ram.load(at, &value.to_le_bytes()));
                rt.memory().set_u32(at, value).unwrap();
            };
            // A host whose XUID matches, and a fully signed-in set of slots.
            if k % 2 == 1 {
                for i in 0..4 {
                    for word in 0..2 {
                        put(BASE + i * STRIDE + 0x470 + 4 * word, 7 + word);
                        put(0x54_ed50 + i * STRIDE + 4 * word, 7 + word);
                    }
                    put(0x54_ed58 + i * STRIDE, k & 3);
                }
            }
            if k >= 8 {
                for i in 0..4 {
                    put(BASE + i * STRIDE, [0x10, 0x30, 0, u32::MAX][k as usize % 4]);
                }
            }
            let argument = match s.entry {
                0x18f3c1 => OUT,
                0x18fa94 => OBJECT,
                0x18fa4d => k % 2,
                0x18fc75 => rt.memory().u32(BASE + 2 * STRIDE + 0x1f8).unwrap(),
                _ => k % 4,
            };
            put(SP, HARNESS_EXIT);
            put(SP + 4, argument);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                ebp: 0x2000,
                eax: slot,
                ebx: OUT_WORD,
                ecx: slot,
                edx: OUT,
                esi: 0x1234_5678,
                edi: rt.memory().u32(BASE + STRIDE + 4).unwrap(),
                xmm: [[0x55; 16]; 8],
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            match s.entry {
                0x18f3c1 | 0x18f4f6 | 0x18f503 => cpu.ecx = OBJECT,
                0x18fc44 => cpu.eax = OUT,
                0x18ff88 | 0x18ffc3 => cpu.ecx = OUT,
                0x1906da => cpu.eax = k % 4,
                0x190262 | 0x1910b8 => cpu.eax = [u32::MAX, 0, 1, 2, 3, 4, 5][k as usize % 7],
                _ => {}
            }
            rt.edit_dispatch(|d| {
                for target in STUBS {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        let mut m = ctx.memory();
                        let mut writes = Vec::new();
                        stub(target, k, c, |at, v| writes.push((at, v)));
                        for (at, v) in writes {
                            m.set_u32(at, v)?;
                        }
                        m.ret(c, 0)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            loop {
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || STUBS.contains(&c.eip)
                })
                .unwrap();
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let target = at.eip;
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4;
                stub(target, k, &mut at, |a, v| {
                    assert!(ram.load(a, &v.to_le_bytes()))
                });
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 1000,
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
            for (start, len) in REGIONS {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                let case = format!("{:#x} case {k}", s.entry);
                crate::callback_abi::assert_memory(&rt.memory(), start, bytes, &case);
            }
        }
    }
}
