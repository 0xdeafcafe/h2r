use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn the_bodies_are_ordered_and_resumes_follow_their_calls() {
    assert_eq!(SITES.len(), 48);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + unhex(p[0].bytes).len() as u32 <= p[1].entry)
    );
    let bytes = SITES.iter().map(|s| unhex(s.bytes).len()).sum::<usize>()
        + TAILS.iter().map(|t| unhex(t.2).len()).sum::<usize>();
    assert_eq!(bytes, 5391);
    let mut resumes = BTreeSet::new();
    for s in SITES {
        let tails = TAILS.iter().filter(|t| t.0 == s.entry).map(|t| (t.1, t.2));
        let bodies: Vec<_> = std::iter::once((s.entry, s.bytes))
            .chain(tails)
            .map(|(at, hex)| (at, unhex(hex)))
            .collect();
        for &pc in s.resumes {
            let follows_call = bodies.iter().any(|(at, body)| {
                let Some(end) = pc.checked_sub(*at).map(|n| n as usize) else {
                    return false;
                };
                let byte = |back: usize| end.checked_sub(back).and_then(|i| body.get(i)).copied();
                byte(5) == Some(0xe8) || byte(3) == Some(0xff) || byte(2) == Some(0xff)
            });
            assert!(follows_call, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

const SCREENS: u32 = 0x60_0000;
const BUFFER: u32 = 0x60_3000;
const OBJECT: u32 = 0x60_4000;
const EVENT: u32 = 0x60_6000;
const GLOBALS: u32 = 0x60_6100;
const TAGS: u32 = 0x60_6400;
const BLOCK: u32 = 0x60_6800;
const PAIRS: u32 = 0x60_6c00;
const VTABLE: u32 = 0x60_7000;
const SP: u32 = 0x61_0800;
/// Stand-ins for the virtual methods, by slot, and the screen loader.
const VIRTUAL: u32 = 0x70_0000;
const SLOTS: [u32; 6] = [0, 4, 0xc, 0x20, 0x50, 0x54];
const LOADER: u32 = 0x70_1000;
/// Entries, resumes and callees must be executable for the runner to take them,
/// and so must the stand-ins.
const CODE: [(u32, u32); 2] = [(0x1_0000, 0x45_0000), (VIRTUAL, 0x2000)];
const REGIONS: [(u32, u32); 7] = [
    (0x46_7000, 0x1000),
    (0x4e_0000, 0xf000),
    (0x51_0000, 0x1000),
    (0x54_d000, 0x8000),
    (0x55_c000, 0x1000),
    (SCREENS, 0x8000),
    (0x60_f000, 0x2000),
];
/// The channel records, each led by its vtable.
fn records() -> impl Iterator<Item = u32> {
    (0..5)
        .flat_map(|i| {
            [
                0x54_d62c + 0x40 * i,
                0x54_d76c + 0x38 * i,
                0x54_d884 + 0x38 * i,
            ]
        })
        .chain([0x54_d5c4, 0x54_d99c, 0x54_d9e0, 0x54_dba8])
}

/// Every stand-in callee and the bytes of arguments it pops.
fn stubs() -> Vec<(u32, u32)> {
    let virtuals = SLOTS.map(|s| (VIRTUAL + s, if s == 0x20 { 4 } else { 0 }));
    CALLEES
        .into_iter()
        .chain(virtuals)
        .chain([(LOADER, 0)])
        .collect()
}

/// What a callee leaves in the registers, and the dword it stores, if any.
fn answer(entry: u32, target: u32, k: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mix = (cpu.eax ^ cpu.ecx.rotate_left(7) ^ cpu.esi.rotate_left(13) ^ target ^ k)
        .wrapping_mul(0x9e37_79b9)
        >> 27;
    let mut store = None;
    let eax = match target {
        // The request the loader is read from; ECX is kept.
        0x149f49 => {
            cpu.eax = k;
            cpu.edx = 0xdead;
            return Some((cpu.ecx.wrapping_add(0x1c), LOADER));
        }
        LOADER => SCREENS,
        0x1a47fd => [0, OBJECT][k as usize % 2],
        0x147459 | 0x14756a | 0x147605 => OBJECT + 0x100,
        0x148262 if entry == 0x148241 && k % 3 == 0 => 0,
        0x148262 => BUFFER,
        0x148350 => [0, GLOBALS][usize::from(k % 5 != 0)],
        0x1482e8 => GLOBALS,
        // This caller has already tried window 4. Returning it again
        // would repeat the same offer indefinitely with this stub.
        0x1910b8 if entry == 0x147dbe => (mix % 5).wrapping_sub(1),
        0x1910b8 => (mix % 6).wrapping_sub(1),
        0x18fa4d => (mix % 7).wrapping_sub(1),
        0x6b5d0 => (mix % 5).wrapping_sub(1),
        0x199d7c => 5 + mix % 4,
        0x147f4f => 6 + mix % 5,
        0x18fc44 => {
            store = Some((cpu.ebx, [u32::MAX, 0x0020_0001, 7, k][mix as usize % 4]));
            mix
        }
        0x217300 => [7, 0x0020_0001, mix][mix as usize % 3],
        0xabd00 => {
            store = Some((cpu.ebx, mix % 3));
            mix
        }
        _ => [0, 1, 0x1200, 0x3401][mix as usize % 4],
    };
    cpu.eax = eax;
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    store
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    assert_eq!(ram.base, 0);
    ram.bytes.resize(0x61_2000, 0);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    for (start, len) in CODE {
        mem.map_zeroed(start, len, Permissions::RX).unwrap();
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
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let stubs = stubs();
    for s in SITES {
        assert!(graph.functions.contains_key(&s.entry), "{:#x}", s.entry);
        assert!(!graph.interior.contains_key(&s.entry), "{:#x}", s.entry);
        for k in 0..64u32 {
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
            for at in records() {
                put(at, VTABLE);
            }
            put(BUFFER, VTABLE);
            put(BUFFER + 8, [0, SCREENS][k as usize % 2]);
            for slot in SLOTS {
                put(VTABLE + slot, VIRTUAL + slot);
            }
            for i in 0..4 {
                let screen = SCREENS + 0x700 * i;
                put(screen, VTABLE);
                put(screen + 0x70, [0xb6, 7, 0x2f][(i + k) as usize % 3]);
                put(
                    0x54_e8e0 + 0xc70 * i,
                    if (i + k) % 3 != 0 { 0x20 } else { 0 },
                );
                put(
                    0x54_e8e4 + 0xc70 * i,
                    if (i + k) % 4 == 0 { u32::MAX } else { i },
                );
            }
            for i in 0..0x23 {
                put(0x54_dbe0 + 4 * i, [0, SCREENS][(i + k) as usize % 2]);
            }
            // The event, the variant's settings and the saved game globals.
            put(EVENT, if k % 7 == 6 { 4 } else { 5 });
            put(EVENT + 4, k % 4);
            put(EVENT + 8, [3, 0xc, 1][k as usize % 3]);
            put(GLOBALS + 0x14, if k % 5 == 4 { u32::MAX } else { 0x7_0001 });
            put(GLOBALS + 0x144, if k % 4 == 3 { u32::MAX } else { k });
            put(0x4e_3b44, TAGS);
            put(TAGS + 0x18, BLOCK);
            for t in 0..3 {
                put(BLOCK + 0x14 * t + 0x24, (k + t) % 4);
                put(BLOCK + 0x14 * t + 0x28, PAIRS);
            }
            put(0x4e_6948, OBJECT);
            put(OBJECT + 8, [3, 2][k as usize % 2]);
            put(0x51_0c54, OBJECT);
            put(0x46_70cc, if k % 8 == 7 { 0x100 } else { 0 });
            put(0x54_d5a4, k % 5);
            put(0x54_d5a8, k % 4);
            put(0x54_dc6c, k % 4);
            for at in [0x54_dce4, 0x54_dce8] {
                put(at, [u32::MAX, 5][usize::from(k % 4 != 0)]);
            }
            let handle = [u32::MAX, 7, 0x0020_0001][k as usize % 3];
            put(0x54_e49c, handle);
            put(0x54_e5d4, handle);
            put(0x54_e5d0, (k % 7).wrapping_sub(2));

            let small = k % 5;
            let argument = match s.entry {
                0x14741b | 0x14752c | 0x1475c7 => BUFFER + 0x100,
                0x148241 => [0xb6, 7, 0x2f][k as usize % 3],
                0x14917c => k % 8,
                _ => k,
            };
            put(SP, HARNESS_EXIT);
            for i in 1..5 {
                put(SP + 4 * i, argument.wrapping_add(i - 1));
            }
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                ebp: 0x2000,
                eax: small,
                ebx: 0x5555_5555,
                ecx: k % 7,
                edx: SCREENS,
                esi: 0x1234_5678,
                edi: k & 1,
                xmm: [[0x55; 16]; 8],
                eflags: 0x2 | if k % 2 == 0 { 0x8d5 } else { 0 },
                ..CpuAbi::default()
            };
            match s.entry {
                0x147645 => cpu.esi = OBJECT,
                0x147cbc => cpu.eax = BUFFER + 0x200,
                0x147dbe | 0x14954a => cpu.eax = EVENT,
                0x148148 => cpu.esi = SCREENS,
                0x1487c3 => cpu.ecx = (k % 7).wrapping_sub(1),
                0x1489b5 => cpu.eax = k % 3,
                0x148aa3 | 0x148ca8 => cpu.eax = k % 6,
                0x1494af => cpu.esi = EVENT,
                0x1496f6 => cpu.esi = (k % 27).wrapping_sub(2),
                0x14a0d7 => cpu.esi = k % 4,
                _ => {}
            }
            let entry = s.entry;
            rt.edit_dispatch(|d| {
                for &(target, pops) in &stubs {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        if let Some((at, value)) = answer(entry, target, k, c) {
                            ctx.memory().set_u32(at, value)?;
                        }
                        ctx.memory().ret(c, pops)
                    });
                }
            });

            // The flat oracle has a writable page zero. Stop at the store
            // that faults on the runner's unmapped page after a null allocation.
            let failed_store = (matches!(entry, 0x14741b | 0x14752c | 0x1475c7) && k % 2 == 0)
                .then_some(entry + 0x2e);
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut transfers = 0;
            loop {
                transfers += 1;
                assert!(
                    transfers <= 1000,
                    "{entry:#x} case {k} stalled at {:#x}",
                    oracle.eip
                );
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT
                        || Some(c.eip) == failed_store
                        || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap();
                if oracle.eip == HARNESS_EXIT || Some(oracle.eip) == failed_store {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                if let Some((address, value)) = answer(entry, target, k, &mut at) {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 1000,
            }
            .run(&mut cpu, &mut ctx, s.entry);
            let event = ctx.event(result.event_id);
            if let Some(pc) = failed_store {
                assert_eq!(oracle.eip, pc);
                assert_eq!(oracle.gpr[7], 0);
                assert!(
                    matches!(event, Some(Event::MemoryFault { fault, .. })
                        if fault.addr == 0x6c && fault.len == 1
                            && fault.access == runtime::guest::Access::Write
                            && fault.reason == runtime::guest::FaultReason::Unmapped),
                    "{entry:#x} case {k}: {event:?}"
                );
            } else {
                assert!(
                    matches!(event, Some(Event::HarnessExit)),
                    "{entry:#x} case {k}: {event:?}"
                );
            }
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
