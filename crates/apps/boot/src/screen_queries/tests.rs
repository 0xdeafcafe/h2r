use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_bodies_are_ordered_and_resumes_follow_their_calls() {
    assert_eq!(SITES.len(), 35);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + unhex(p[0].bytes).len() as u32 <= p[1].entry)
    );
    assert_eq!(
        SITES.iter().map(|s| unhex(s.bytes).len()).sum::<usize>(),
        3289
    );
    let mut resumes = BTreeSet::new();
    for s in SITES {
        let body = unhex(s.bytes);
        for &pc in s.resumes {
            assert_eq!(body[(pc - s.entry) as usize - 5], 0xe8, "{pc:#x}");
            assert!(resumes.insert(pc));
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

const SCREENS: u32 = 0x60_0000;
const SCENARIO: u32 = 0x60_2000;
const GLOBALS: u32 = 0x60_2200;
const BLOCK: u32 = 0x60_2400;
const SHARED: u32 = 0x60_2800;
const RANGES: u32 = 0x60_2c00;
const BUFFER: u32 = 0x60_3000;
const TAGS: u32 = 0x60_3800;
const SP: u32 = 0x61_0800;
const REGIONS: [(u32, u32); 5] = [
    (0x47_f000, 0x1000),
    (0x4e_0000, 0x5000),
    (0x54_d000, 0x8000),
    (SCREENS, 0x4000),
    (0x60_f000, 0x2000),
];
/// Callees outside this module and the bytes of arguments each pops.
const STUBS: [(u32, u32); 9] = [
    (CONTROLLER_FOR_USER, 0),
    (RENDER_WINDOW, 0),
    (LOCATE_SCREEN, 4),
    (DRIVING_SCREEN, 0),
    (FIND_CAMPAIGN_MAP, 8),
    (FOCUS_WIDGET, 0),
    (SCREEN_DRIVEN, 0),
    (SCREEN_DRIVEN_BY, 4),
    (MUSIC_DONE, 0),
];

fn answer(target: u32, k: u32, cpu: &mut CpuAbi) {
    let mix = |v: u32| (v ^ k).wrapping_mul(0x9e37_79b9) >> 29;
    cpu.eax = match target {
        CONTROLLER_FOR_USER => [u32::MAX, 0, 1][k as usize % 3],
        RENDER_WINDOW => [u32::MAX, 0, 1, 4][k as usize % 4],
        LOCATE_SCREEN => [u32::MAX, 5][k as usize % 2],
        DRIVING_SCREEN | FIND_CAMPAIGN_MAP => [0, SCREENS][k as usize % 2],
        SCREEN_DRIVEN => u32::from(mix(cpu.esi) == 0 || mix(cpu.esi) == 1) * 0x80,
        SCREEN_DRIVEN_BY => u32::from(mix(cpu.ecx) < 3),
        _ => k,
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
    mem.map_zeroed(0x1_0000, 0x40_0000, Permissions::RX)
        .unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    for s in SITES {
        assert!(!graph.interior.contains_key(&s.entry), "{:#x}", s.entry);
        for k in 0..24u32 {
            for (start, len) in REGIONS {
                for at in (start..start + len).step_by(4) {
                    let mixed = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                    // Channel records hold a screen or nothing; a third of
                    // the cases leave every channel empty.
                    let value = if (0x54_d000..0x54_dc60).contains(&at) {
                        if k % 3 == 0 || mixed >> 30 == 0 {
                            0
                        } else {
                            SCREENS + 0x700 * (mixed >> 28 & 3)
                        }
                    } else {
                        mixed
                    };
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                assert!(ram.load(at, &value.to_le_bytes()));
                rt.memory().set_u32(at, value).unwrap();
            };
            for i in 0..4 {
                let screen = SCREENS + 0x700 * i;
                put(screen + 0x70, [5, 7, 8, 9, 0xf0][(i + k) as usize % 5]);
                put(screen + 0x610, k & 1);
            }
            // The scenario, its globals and the shared skill ranges.
            put(0x4e_0350, if k % 7 == 6 { 0 } else { SCENARIO });
            put(0x4e_034c, if k % 11 == 10 { 0 } else { GLOBALS });
            put(0x4e_3b44, TAGS);
            put(SCENARIO + 0x10, k % 4);
            put(GLOBALS + 0x110, u32::from(k % 5 != 4));
            put(GLOBALS + 0x114, BLOCK);
            for (i, at) in [0x84, 0x8c, 0x94].into_iter().enumerate() {
                put(BLOCK + at, if k % 6 == 5 { u32::MAX } else { i as u32 });
            }
            for i in 0..4 {
                put(TAGS + 16 * i + 8, SHARED);
            }
            put(SHARED + 4, if k % 4 == 3 { u32::MAX } else { 1 });
            put(SHARED + 0x158, k % 4);
            put(SHARED + 0x15c, RANGES);
            for i in 0..4 {
                let low = i * 5;
                put(RANGES + 4 * i, low | (low + 4) << 16);
            }
            // Screen lists, the last missing tag and a gamertag record.
            for i in 0..0x23 {
                put(0x54_dbe0 + 4 * i, if i < k { 0x100 + i } else { 0 });
            }
            put(0x47_ff54, if k % 2 == 0 { 0x1234_5678 } else { 0 });
            put(BUFFER, k % 5);
            put(0x54_e7b8, k & 1);
            let kind = k % 7;
            let window = [0, 1, 4, 3, 2][k as usize % 5];
            let argument = match s.entry {
                0x14896e => BUFFER + 0x800,
                0x148222 => [5, 7, 8, 9, 0xf0][k as usize % 5],
                0x14986f => k.wrapping_sub(2),
                0x14990f | 0x149b5a | 0x149da5 => k * 3,
                _ => window,
            };
            put(SP, HARNESS_EXIT);
            put(SP + 4, argument);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                ebp: 0x2000,
                eax: window,
                ebx: 0x5555_5555,
                ecx: kind,
                edx: SCREENS,
                esi: 0x1234_5678,
                edi: k & 1,
                xmm: [[0x55; 16]; 8],
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            match s.entry {
                CHANNEL_ACTIVE => {
                    // EAX is a channel record, not a window index.
                    cpu.eax = BUFFER;
                    put(BUFFER + 8, k & 1);
                    put(BUFFER + 12, (k >> 1) & 1);
                }
                0x148119 => cpu.ecx = 0x100 + k,
                // Both queries dereference their channels unconditionally.
                // Kinds 0, 2 and 4 exist only in the shared window.
                0x148222 | 0x148d91 if matches!(kind, 0 | 2 | 4) => cpu.eax = 4,
                0x14887e | 0x148995 => cpu.eax = [0, BUFFER][k as usize % 2],
                0x148956 => cpu.ecx = BUFFER,
                0x14896e => cpu.eax = BUFFER,
                0x148d42 => cpu.eax = k.wrapping_sub(3),
                0x149278 => cpu.ecx = [0, SCREENS, SCREENS + 0x700][k as usize % 3],
                0x149ead => cpu.edi = k,
                _ => {}
            }
            rt.edit_dispatch(|d| {
                for (target, pops) in STUBS {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        answer(target, k, c);
                        ctx.memory().ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            loop {
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || STUBS.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap();
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = STUBS.into_iter().find(|&(t, _)| t == at.eip).unwrap();
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                answer(target, k, &mut at);
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 1000,
            }
            .run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{:#x} case {k}: {result:?} {:?}",
                s.entry,
                ctx.event(result.event_id)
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
