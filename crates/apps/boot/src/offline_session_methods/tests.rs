use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 3673);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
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
fn peers_are_counted_bit_by_bit() {
    let mut mem = Guest::new();
    mem.map_zeroed(STACK, 0x1000, Permissions::RW).unwrap();
    let site = SITES.last().unwrap();
    for mask in [0, 1, 0x8000_0001, 0x0001_ffff, 0x5a5a_5a5a, u32::MAX] {
        let mut cpu = CpuAbi {
            esp: STACK + 0x800,
            ecx: mask,
            ..CpuAbi::default()
        };
        count_peers(At { site, step: 0 }, &mut cpu, &mut mem).unwrap();
        assert_eq!(cpu.eax, mask.count_ones(), "{mask:#x}");
    }
}

#[test]
fn failed_session_writes_preserve_the_preceding_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(SESSION, 0x1000, Permissions::READ).unwrap();
    let mut cpu = CpuAbi {
        esi: SESSION,
        eax: 0,
        eflags: 2 | ZF,
        eflags_defined: CF,
        ..CpuAbi::default()
    };
    assert_eq!(
        inc_word(&mut cpu, &mut mem, SESSION).unwrap_err().addr,
        SESSION
    );
    assert_eq!((cpu.eflags, cpu.eflags_defined), (2 | ZF, CF));

    // CMP EAX,-1 sets carry. The zero-count shift preserves it up to OR [ESI+B8],EDX.
    let site = SITES.iter().find(|s| s.entry == 0x06_3c00).unwrap();
    let fault = run(site, 0x06_3c0c, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, SESSION + 0xb8);
    assert_eq!(cpu.edx, 1);
    assert_eq!(cpu.eflags & CF, CF);
}

#[test]
fn disconnect_exposes_the_byte_shift_on_a_player_read_fault() {
    let mut mem = Guest::new();
    mem.map_zeroed(SESSION, 0x8000, Permissions::RW).unwrap();
    mem.set_u32(SESSION + 8, 0x7000_0000).unwrap();
    let site = SITES.iter().find(|s| s.entry == 0x05_f970).unwrap();
    for (count, dl, flags, carry) in [(7, 0x80, SF, CF), (8, 0, PF | ZF, 0)] {
        mem.set_u32(SESSION + 0x10, count).unwrap();
        let mut cpu = CpuAbi {
            edi: SESSION,
            esp: SESSION + 0x400,
            eflags_defined: u32::MAX,
            ..CpuAbi::default()
        };
        let fault = run(site, site.entry, &mut cpu, &mut mem).unwrap_err();
        assert_eq!(fault.addr, 0x7000_00b1);
        assert_eq!(cpu.edx, dl);
        assert_eq!(cpu.eflags & (SF | PF | ZF), flags);
        assert_eq!(cpu.eflags_defined & STATUS, SF | PF | ZF | carry);
    }
}

/// The lift drops every entry and keeps every target.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_lift_drops_every_entry_and_keeps_the_targets() {
    let image = crate::callback_abi::image();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let replaced: BTreeSet<u32> = entries().collect();
    let called: BTreeSet<u32> = targets().collect();
    let keep = analyze::prune::keep_in(&graph, &replaced, &called);
    for entry in &replaced {
        assert!(!keep.kept.contains(entry), "{entry:#x} stays lifted");
    }
    for target in &called {
        assert!(keep.kept.contains(target), "{target:#x} is lost");
    }
}

const GLOBALS: u32 = 0x51_0000;
/// The structures, with room below each for a string method run backwards.
const ARENA: u32 = 0x60_0000;
const SESSION: u32 = 0x61_0000;
/// The session whose players `0x5f810` looks for.
const OTHER: u32 = 0x61_8000;
const IDENT: u32 = 0x62_0000;
const LIST: u32 = 0x62_1000;
const DECISION: u32 = 0x62_2000;
const ADDRESS: u32 = 0x62_3000;
const MANAGER: u32 = 0x62_4000;
const TABLE: u32 = 0x62_5000;
const PLAYERS: u32 = 0x62_6000;
const OUT: u32 = 0x62_c000;
const STACK: u32 = 0x63_0000;
const END: u32 = 0x64_0000;

/// The identifier the matching cases plant.
const KEY: [u32; 3] = [0x1111_1111, 0x2222_2222, 0x3333_3333];
const STATES: [u32; 11] = [u32::MAX, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9];

/// Small words, so counts, flags and compares take both ways.
fn noise(at: u32, round: u32) -> u32 {
    let mix = (at / 4 ^ round.wrapping_mul(0x9e37)).wrapping_mul(0x9e37_79b9);
    [0, 1, 2, u32::MAX, 0x0101_0100, 0x8000_0000, 16, 17][(mix >> 29) as usize]
}

fn pick(seed: u32, values: &[u32]) -> u32 {
    values[seed as usize % values.len()]
}

/// The words that steer the methods, over the noise. `v` counts the passes
/// through the states.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) {
    let v = k / 11;
    let matching = v % 4 != 3;
    let count = pick(v, &[0, 3, 16, 3, u32::MAX]);
    put(GLOBALS + 0x548, v & 1);
    put(GLOBALS + 0x54c, 0x1000);

    for (session, state) in [
        (SESSION, STATES[k as usize % 11]),
        (OTHER, pick(k / 3, &STATES)),
    ] {
        let mut at = |offset: u32, value: u32| put(session + offset, value);
        at(STATE, state);
        at(0x24, v % 3);
        at(0x40, v % 16);
        at(0x4c, if v % 5 == 4 { u32::MAX } else { 7 });
        at(0x50, v % 2);
        at(0x54, count);
        at(0x111c, pick(v, &[0, 1, 0xffff, 0x8005]));
        at(UPDATES, k);
        at(0x49a8, v % 3 % 2);
        at(0x49ac, pick(v / 2, &[0x800, 0x1000]));
        at(0x49b0, v / 3 % 3);
        at(0x49b4, pick(v / 4, &[0x1000, 0x2000, u32::MAX]));
        at(0x49fc, (v % 2) << 8);
        at(0x72d8, (v + 3) % 16);
        at(0x742c, if v % 3 == 0 { v % 16 } else { u32::MAX });
        at(0x765c, v / 2 % 2);
        // Peer slots: in use, marked, and which player each holds.
        for i in 0..16 {
            let slot = 0x72dc + 20 * i;
            let flags = pick(v + i, &[0, 0x0101, 0x0001_0101, 0x0001_0100, 1]);
            at(slot, flags);
            at(slot + 4, pick(v + i, &[u32::MAX, i, 15 - i]));
        }
        // Reservations: in use, then their start and duration.
        for i in 0..16 {
            let slot = 0x7668 + 0x24 * i;
            at(slot, (v + i) % 3 % 2);
            at(slot + 0x1c, pick(i + v, &[0, 0xf00, 0x1000]));
            at(
                slot + 0x20,
                pick(i + v / 2, &[u32::MAX, 0, 0x80, 0x10_0000]),
            );
        }
    }

    // The twelve bytes a method looks for, and where they are found.
    for i in 0..3 {
        let word = KEY[i as usize];
        put(IDENT + 4 * i, word);
        put(ADDRESS + 0xa + 4 * i, word);
        if matching {
            let at = v % 3;
            put(SESSION + 0x62 + 0x10c * at + 4 * i, word);
            put(SESSION + 0x1120 + 0x13c * at + 4 * i, word);
            put(OTHER + 0x1120 + 0x13c * (at + 1) + 4 * i, word);
            put(SESSION + 0x7668 + 0x24 * at + 0xa + 4 * i, word);
            put(LIST + 0x188 + 0xc * at + 4 * i, word);
            put(LIST + 0x84 + 0xc * at + 4 * i, word);
            put(DECISION + 0x58 + 6 * at + 4 * i, word);
        }
    }
    if matching {
        // The reservation's machine, eight bytes from its third.
        for i in 0..2 {
            put(SESSION + 0x7668 + 0x24 * 5 + 2 + 4 * i, KEY[i as usize]);
        }
    }
    put(LIST, count);
    put(LIST + 0x184, count);
    put(DECISION + 0x54, pick(v, &[0, 3, 15, 16, u32::MAX]));

    // Join data against the session's own identifier.
    for i in 0..2 {
        put(SESSION + 0x1c + 4 * i, KEY[i as usize]);
        if entry == 0x05_c190 {
            put(IDENT + 4 + 4 * i, KEY[i as usize] ^ u32::from(!matching));
        }
    }
    // Pending identifiers: the bytes, then their length at `+0x12`.
    let length = pick(v / 2, &[0, 4, 8, 0xffff]);
    put(IDENT + 0x10, length << 16);
    if matches!(entry, 0x05_c8f0 | 0x05_c940 | 0x05_c990) {
        // The two session layouts overlap. Only seed the one this entry reads.
        let held = if entry == 0x05_c8f0 { 0x7448 } else { 0x7444 };
        put(SESSION + held + 0x10, length << 16);
        for i in 0..2 {
            let other = u32::from(!matching && i == 1);
            put(
                SESSION + held + 4 * i,
                if i == 0 { KEY[0] } else { KEY[1] ^ other },
            );
        }
    }

    // The connectivity update's decision holds the list in EDX, the
    // candidate's or neither.
    for i in 0..9 {
        let held = noise(i, v);
        let other = u32::from(v % 3 == 2 && i == 4);
        put(OUT + 0x100 + 4 * i, held);
        put(OUT + 0x200 + 4 * i, held ^ other ^ (v % 2));
        put(DECISION + 0x24 + 4 * i, held ^ other);
    }
    put(SESSION + 8, PLAYERS);
    put(SESSION + 0x10, v % 10);
}

/// The registers and stack arguments the body at `entry` is given.
fn arguments(entry: u32, k: u32, cpu: &mut CpuAbi) -> [u32; 4] {
    let v = k / 11;
    let small = |shift: u32| {
        let values = [
            u32::MAX,
            0x8000_0000,
            0,
            5,
            0xf,
            0x10,
            0x3f,
            0x40,
            0x3ff,
            0x400,
        ];
        pick(k + shift, &values)
    };
    match entry {
        0x05_99f0 | 0x05_9ab0 => (cpu.eax, cpu.edx) = (OUT, small(0)),
        0x05_9a30 => {
            (cpu.edx, cpu.esi, cpu.edi, cpu.ebx) = (small(0), small(3), small(5), small(7));
            return [OUT, 0, 0, 0];
        }
        0x05_9ad0 => {
            (cpu.eax, cpu.ecx, cpu.edx) = (TABLE, MANAGER, SESSION);
            return [v % 16, 0x1234, 0x5678, 0x9abc];
        }
        0x05_a2e0 | 0x05_b080 => cpu.edx = SESSION,
        0x05_a600 | 0x05_bec0 | 0x06_3ca0 => {
            cpu.ecx = if entry == 0x06_3ca0 {
                k.wrapping_mul(0x9e37_79b9)
            } else {
                SESSION
            };
        }
        0x05_a6a0 => (cpu.eax, cpu.edx) = (SESSION, pick(v, &[u32::MAX, 0, 1, 15, 3])),
        0x05_af50 | 0x06_2de0 => cpu.eax = SESSION,
        0x05_c190 => (cpu.edx, cpu.eax) = (SESSION, if v % 5 == 0 { 0 } else { IDENT }),
        0x05_c490 => {
            cpu.edx = SESSION;
            return [k, 0, 0, 0];
        }
        0x05_c8f0 | 0x05_c940 => (cpu.ecx, cpu.eax) = (SESSION, IDENT),
        0x05_c990 => (cpu.eax, cpu.ecx) = (SESSION, IDENT),
        0x05_df30 => {
            cpu.ecx = SESSION;
            cpu.eax = pick(v / 2, &[0x800, 0x1000]);
            cpu.edx = v / 5 % 2;
            cpu.edi = v % 3;
            return [v / 2 % 2, IDENT, 0, 0];
        }
        0x05_f6f0 | 0x05_f890 => {
            cpu.ecx = SESSION;
            return [IDENT, 0, 0, 0];
        }
        0x05_f810 => {
            cpu.ecx = SESSION;
            return [OTHER, 0, 0, 0];
        }
        0x05_f900 => {
            (cpu.edx, cpu.ecx, cpu.eax) = (SESSION, v % 16, v % 2);
            return [k, 0, 0, 0];
        }
        0x05_f970 => (cpu.edi, cpu.edx) = (SESSION, v % 16),
        0x06_01e0 => (cpu.ecx, cpu.eax) = (SESSION, k),
        0x06_0fa0 => {
            cpu.edx = SESSION;
            return [v % 2, 0, 0, 0];
        }
        0x06_16b0 => {
            cpu.esi = SESSION;
            return [k, 0, 0, 0];
        }
        0x06_16e0 => return [SESSION, 0, 0, 0],
        0x06_1950 => (cpu.esi, cpu.ecx) = (SESSION, v % 16),
        0x06_2b70 => (cpu.edx, cpu.ebx) = (SESSION, OUT),
        0x06_2c20 => {
            cpu.edx = OUT + 0x100;
            // Only a decision holding EDX's list leaves the candidate unread.
            let candidate = match v % 4 {
                _ if v % 3 == 2 => OUT + 0x200,
                1 => 0,
                _ => ADDRESS,
            };
            return [DECISION, candidate, 0, 0];
        }
        0x06_2ca0 => {
            (cpu.eax, cpu.edi) = (DECISION, ADDRESS);
            return [v % 2, 0, 0, 0];
        }
        0x06_2f40 => {
            cpu.edx = SESSION;
            return [IDENT, if v % 3 == 0 { 0 } else { OUT }, 0, 0];
        }
        0x06_2fa0 => {
            cpu.edx = SESSION;
            return [IDENT, 0, 0, 0];
        }
        0x06_3190 | 0x06_3280 => return [LIST, IDENT, 0, 0],
        0x06_3510 => {
            cpu.eax = IDENT;
            return [LIST, pick(v, &[0, 1, 3, u32::MAX]), 0, 0];
        }
        0x06_3ba0 => (cpu.ecx, cpu.edx) = (DECISION, ADDRESS),
        0x06_3c00 | 0x06_3c50 => (cpu.eax, cpu.esi) = (ADDRESS, DECISION),
        _ => panic!("no arguments for {entry:#x}"),
    }
    [0; 4]
}

/// What a callee leaves in the registers it may change.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) {
    cpu.eax = if target == CLOCK {
        pick(k, &[0x800, 0x1000, 0x2000, u32::MAX])
    } else {
        k
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
}

/// Every register, flag and byte of the structures and stack against the
/// lifted original, run through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_offline_session_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(ARENA..END);
    let mut mem = Guest::new();
    for (start, len) in [(GLOBALS, 0x1000), (ARENA, END - ARENA)] {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.map_zeroed(0x1_0000, 0x40_0000, Permissions::RX)
        .unwrap();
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
    let case_number = Arc::new(AtomicU32::new(0));
    let expected = Arc::new(Mutex::new(VecDeque::<(CpuAbi, u32)>::new()));
    rt.edit_dispatch(|d| {
        for (target, pops) in CALLEES {
            let case_number = case_number.clone();
            let expected = expected.clone();
            d.register_override(target, "test callee", move |c, ctx, _| {
                let (called, resume) = expected.lock().unwrap().pop_front().expect("extra call");
                assert_eq!(c, &called, "call to {target:#x}");
                assert_eq!(ctx.memory().u32(c.esp)?, resume, "return from {target:#x}");
                answer(target, case_number.load(Ordering::Relaxed), c);
                ctx.memory().ret(c, pops)
            });
        }
    });

    let bases: Vec<Vec<u8>> = (0..8)
        .map(|round| {
            (ARENA..END)
                .step_by(4)
                .flat_map(|at| noise(at, round).to_le_bytes())
                .collect()
        })
        .collect();
    for entry in entries() {
        for k in 0..88u32 {
            case_number.store(k, Ordering::Relaxed);
            let v = k / 11;
            let case = format!("{entry:#x} case {k}");
            let mut arena = bases[v as usize].clone();
            let mut globals = vec![0; 0x1000];
            let mut put = |at: u32, value: u32| {
                let (bytes, start) = if at >= ARENA {
                    (&mut arena, ARENA)
                } else {
                    (&mut globals, GLOBALS)
                };
                let offset = (at - start) as usize;
                bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            };
            world(entry, k, &mut put);
            // Every alignment of the frame `0x616e0` rounds down.
            let esp = STACK + 0x800 + 4 * (v % 2);
            // `0x616e0` overruns its own callee's frame when run backwards.
            let backwards = entry != 0x06_16e0 && v % 8 >= 6;
            let mut cpu = CpuAbi {
                eip: entry,
                esp,
                ebp: 0x6666,
                eax: 0xabcd_ef01,
                ebx: 0x1111,
                ecx: 0x2222,
                edx: 0x3333,
                esi: 0x4444,
                edi: 0x5555,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                eflags: 0x2 | if v % 2 == 0 { 0 } else { 0x8d5 } | if backwards { DF } else { 0 },
                eflags_defined: if v / 2 % 2 == 0 { 0 } else { u32::MAX },
                ..CpuAbi::default()
            };
            cpu.x87.tag = 0xffff;
            let stack = arguments(entry, k, &mut cpu);
            put(esp, HARNESS_EXIT);
            for (i, argument) in (1..).zip(stack) {
                put(esp + 4 * i, argument);
            }
            for (start, bytes) in [(GLOBALS, &globals), (ARENA, &arena)] {
                assert!(ram.load(start, bytes));
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            for calls in 0.. {
                assert!(calls <= 64, "{case} did not return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || targets().any(|t| t == c.eip)
                })
                .unwrap_or_else(|error| panic!("{case}: {error:?}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = CALLEES
                    .into_iter()
                    .find(|&(t, _)| t == at.eip)
                    .unwrap_or_else(|| panic!("{case}: stopped at {:#x}", at.eip));
                let resume = ram.read_u32(at.esp).unwrap();
                expected.lock().unwrap().push_back((at.clone(), resume));
                at.eip = resume;
                at.esp = at.esp.wrapping_add(4 + pops);
                answer(target, k, &mut at);
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner { max_transfers: 256 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{case}: {result:?} {:?}",
                ctx.event(result.event_id)
            );
            assert!(expected.lock().unwrap().is_empty(), "{case}: missing call");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
            for (start, len) in [(GLOBALS, 0x1000), (ARENA, END - ARENA)] {
                let retail = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, retail, &case);
            }
        }
    }
}
