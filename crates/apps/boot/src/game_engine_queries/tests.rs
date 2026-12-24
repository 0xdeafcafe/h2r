use std::sync::{Arc, Mutex};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const GLOBALS: u32 = 0x45_0000;
const NOISE: u32 = 0x4c_0000;
const GLOBALS_END: u32 = 0x56_0000;
const OBJECT: u32 = 0x60_0000;
const OBJECT_LEN: u32 = 0x2_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x1000;
const SP: u32 = STACK + 0x800;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_END - GLOBALS),
    (OBJECT, OBJECT_LEN),
    (STACK, STACK_LEN),
];

// What the globals point at.
const OPTIONS_AT: u32 = OBJECT;
const ITERATED: u32 = OBJECT + 0x2000;
const STATBORG_AT: u32 = OBJECT + 0x3000;
const DATUMS: u32 = OBJECT + 0x4000;
const ENGINE_AT: u32 = OBJECT + 0x5000;
const POOL: u32 = OBJECT + 0x7000;
const DATA: u32 = OBJECT + 0x8000;
const USED: u32 = OBJECT + 0xa800;
const USERS_AT: u32 = OBJECT + 0xb000;
const NET: u32 = OBJECT + 0xc000;
const ENTITIES: u32 = OBJECT + 0xd000;
const ROWS: u32 = OBJECT + 0xe000;
const MASK: u32 = OBJECT + 0xf000;
const CLOCK: u32 = OBJECT + 0xf100;
/// Scratch for arguments.
const ARG: u32 = OBJECT + 0x1_0000;

#[test]
fn the_bodies_are_ordered_apart() {
    assert_eq!(BODIES.len(), 32);
    assert!(
        BODIES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    // Fingerprints include eight and three bytes of alignment padding
    // skipped by discovery at 0x157a80 and 0x15d770 respectively.
    assert_eq!(BODIES.iter().map(|b| b.len).sum::<u32>(), 4208);
}

#[test]
fn stack_faults_keep_completed_pushes_and_pops() {
    let mut mem = Guest::new();
    mem.map_zeroed(STACK, STACK_LEN, Permissions::RW).unwrap();
    mem.map_zeroed(ENGINE & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.set_u32(ENGINE, ENGINE_AT).unwrap();
    let mut cpu = CpuAbi {
        esp: STACK + 4,
        ebx: 0x1234,
        esi: 0x5678,
        ..CpuAbi::default()
    };
    // PUSH EBX succeeds, but PUSH EBP crosses the bottom of the stack.
    assert!(team_designator(&mut cpu, &mut mem).is_err());
    assert_eq!(cpu.esp, STACK);
    assert_eq!(mem.u32(STACK).unwrap(), 0x1234);

    // The engine index is read between PUSH ESI and PUSH EDI.
    cpu.esp = SP;
    assert!(player_score(&mut cpu, &mut mem).is_err());
    assert_eq!(cpu.esp, SP - 4);
    assert_eq!(mem.u32(SP - 4).unwrap(), 0x5678);

    // The lookup of the implementation follows both pushes.
    mem.map_zeroed(ENGINE_AT, 0x1000, Permissions::RW).unwrap();
    cpu.esp = SP;
    assert!(player_score(&mut cpu, &mut mem).is_err());
    assert_eq!(cpu.esp, SP - 8);

    // The optional score read follows both pops.
    mem.map_zeroed(ENGINES & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.set_u32(ENGINES, 1).unwrap();
    cpu.esp = SP;
    cpu.esi = 0x5678;
    cpu.ecx = 0x100;
    assert!(player_score(&mut cpu, &mut mem).is_err());
    assert_eq!((cpu.esp, cpu.esi), (SP, 0x5678));
}

#[test]
fn team_score_dispatches_activity_before_statborg() {
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    mem.set_u32(ENGINE, ENGINE_AT).unwrap();
    mem.set_u32(ENGINES, 1).unwrap();
    mem.set_u32(OPTIONS, OPTIONS_AT).unwrap();
    mem.set_u8(OPTIONS_AT + 0x184, 1).unwrap();
    mem.set_u32(SP, HARNESS_EXIT).unwrap();
    for active in [false, true] {
        let mut cpu = CpuAbi {
            esp: SP,
            edi: 3,
            esi: 7,
            ecx: 0xabcdef01,
            ..CpuAbi::default()
        };
        write16(&mut mem, ENGINE_AT + 0xe, if active { 8 } else { 0 }).unwrap();
        assert_eq!(
            team_score(&mut cpu, &mut mem).unwrap(),
            TransferAbi::call(0x161e60, 0x15882d)
        );
        assert_eq!((cpu.ecx, cpu.esp), (3, SP - 12));
        assert_eq!(
            team_is_ever_active(&mut cpu, &mut mem).unwrap(),
            TransferAbi::ret(0x15882d)
        );
        let mut transfer = team_score_resume(0x15882d, &mut cpu, &mut mem).unwrap();
        if active {
            assert_eq!(transfer, TransferAbi::call(STATBORG, 0x158836));
            cpu.eax = STATBORG_AT;
            write16(&mut mem, STATBORG_AT + 0x1c4 + 3 * 18, 0xfffe).unwrap();
            assert_eq!(mem.ret(&mut cpu, 0).unwrap(), TransferAbi::ret(0x158836));
            transfer = team_score_resume(0x158836, &mut cpu, &mut mem).unwrap();
        }
        assert_eq!(transfer, TransferAbi::ret(HARNESS_EXIT));
        assert_eq!(cpu.eax, if active { 0xffff_fffe } else { u32::MAX });
        assert_eq!((cpu.esp, cpu.esi, cpu.ecx), (SP + 4, 7, 0x01cd_ef01));
    }
}

/// A callee, the same on both sides: the words it writes, and its registers.
fn callee(target: u32, cpu: &mut CpuAbi, load: impl Fn(u32) -> u32) -> Vec<(u32, u32)> {
    let mut writes = vec![];
    let out = cpu.eax;
    cpu.eax = out.wrapping_mul(7) & 0x3f;
    match target {
        // Five players, then none.
        NEXT_PLAYER => {
            let next = load(cpu.esi + 0xc).wrapping_add(1);
            if (next as i32) < 5 {
                writes = vec![
                    (cpu.esi, ITERATED + next * 0x200),
                    (cpu.esi + 8, 0x00e0_0000 | next),
                    (cpu.esi + 0xc, next),
                ];
                cpu.eax = 1;
            } else {
                cpu.eax = 0;
            }
        }
        OUT_OF_LIVES => cpu.eax = cpu.ecx & 1,
        // Fills and answers its out pointer.
        TEAM_COLOR => {
            cpu.eax = out;
            writes = vec![(out, 0x1111), (out + 4, 0x2222), (out + 8, 0x3333)];
        }
        STATBORG => cpu.eax = STATBORG_AT,
        PLAYER_DATUM => {
            let at = load(cpu.edi + 0x1b0) & 7;
            cpu.eax = if at == 0 { 0 } else { DATUMS + at * 0x100 };
        }
        _ => {}
    }
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    writes
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        QUEUE_ENTITY | SET_COLORS => 8,
        TEAM_COLOR => 4,
        _ => 0,
    }
}

/// Values around every bound the bodies test.
fn small(rng: &mut Rng) -> u32 {
    [u32::MAX, 0, 1, 2, 3, 7, 8, 15][rng.below(8) as usize]
}

fn pick<const N: usize>(rng: &mut Rng, from: [u32; N]) -> u32 {
    from[rng.below(N as u32) as usize]
}

/// The words every body's globals need to be followable.
fn world(rng: &mut Rng) -> Vec<(u32, u32)> {
    let index = rng.below(4);
    let mut words = vec![
        (OPTIONS, OPTIONS_AT),
        (ENGINE, ENGINE_AT),
        (PLAYERS, POOL),
        (USERS, USERS_AT),
        (NETWORK, NET),
        (0x51_0c9c, MASK),
        (0x51_0c54, CLOCK),
        (OPTIONS_AT + 0x180, pick(rng, [0, 1, 3, 7, 9])),
        (OPTIONS_AT + 0x190, rng.below(2)),
        (OPTIONS_AT + 0x1b4, small(rng)),
        (OPTIONS_AT + 0x1c4, small(rng)),
        (OPTIONS_AT + 0x1f0, rng.below(9)),
        (ENGINE_AT + 0x24, small(rng)),
        (ENGINE_AT + 0xc14, index),
        (ENGINE_AT + 0xc18, rng.below(5)),
        (POOL + 0x24, PLAYER_SIZE),
        (POOL + 0x38, rng.below(16)),
        (POOL + 0x44, DATA),
        (POOL + 0x48, USED),
        (NET + 4, ENTITIES),
        (NET + 8, pick(rng, [3, 4, 4, 5])),
        (ENTITIES + 0x20a4, ROWS),
    ];
    for slot in 0..4 {
        words.push((ENGINES + slot * 4, rng.below(3)));
        words.push((ENGINE_AT + 0xc20 + slot * 0x10, small(rng)));
    }
    for user in 0..16 {
        words.push((USERS_AT + 0xc + user * 4, pick(rng, [u32::MAX, 0, 1, 15])));
    }
    for player in 0..16 {
        let at = DATA + player * PLAYER_SIZE;
        let team = rng.below(10).wrapping_sub(1) & 0xff;
        words.extend([
            (at + 0x2c, pick(rng, [u32::MAX, u32::MAX, 5])),
            (at + 0xc0, team | (rng.below(4) << 16)),
            (at + 0x1b0, small(rng)),
            (at + 0x1b4, rng.below(4)),
        ]);
    }
    for player in 0..5 {
        let at = ITERATED + player * 0x200;
        words.extend([
            (at + 0x2c, pick(rng, [u32::MAX, 5])),
            (at + 0xc0, rng.below(3)),
            (at + 0x1b4, rng.below(4)),
        ]);
    }
    for user in 1..8 {
        let at = DATUMS + user * 0x100;
        words.extend([
            (at + 0x28, pick(rng, [0xffff, 0xffff, 1])),
            (at + 0xc4, rng.below(4)),
        ]);
    }
    words
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    assert_eq!(ram.base, 0);
    ram.bytes.resize((STACK + STACK_LEN) as usize, 0);
    let mut rng = Rng(0x157790);
    // A quarter of the noise is zero, so unset words occur.
    for (start, len) in [
        (NOISE, GLOBALS_END - NOISE),
        (OBJECT, OBJECT_LEN),
        (STACK, STACK_LEN),
    ] {
        for at in start as usize..(start + len) as usize {
            let n = rng.next_u64();
            ram.bytes[at] = if n & 3 == 0 { 0 } else { (n >> 8) as u8 };
        }
    }
    let pristine = ram.bytes.clone();
    let mut mem = Guest::new();
    mem.map_zeroed(0x07_0000, 0x2c_0000, Permissions::RX)
        .unwrap();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    for target in targets().filter(|&target| target != TEAM_EVER_ACTIVE) {
        let calls = calls.clone();
        dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
            let mut at_entry = *cpu;
            at_entry.eip = target;
            calls.lock().unwrap().push(at_entry);
            let mut memory = ctx.memory();
            let writes = callee(target, cpu, |at| memory.u32(at).unwrap());
            for (at, value) in writes {
                memory.set_u32(at, value)?;
            }
            memory.ret(cpu, pop_bytes(target))
        });
    }
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);

    for body in BODIES {
        let entry = body.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        for round in 0..256 {
            ram.bytes.copy_from_slice(&pristine);
            calls.lock().unwrap().clear();
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: small(&mut rng),
                ecx: small(&mut rng),
                edx: small(&mut rng),
                ebx: small(&mut rng),
                esi: small(&mut rng),
                edi: small(&mut rng),
                ebp: 0x6666,
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut args = [small(&mut rng), small(&mut rng), rng.below(256)];
            let mut words = world(&mut rng);
            match entry {
                0x157790 => {
                    for slot in 0..16 {
                        let team = rng.below(10).wrapping_sub(1) & 0xff;
                        words.push((OPTIONS_AT + 0x374 + slot * 0xe4, team));
                    }
                }
                0x1587b0 => cpu.ecx &= 0xf,
                0x1587f0 if round < 2 => {
                    cpu.edi = 3;
                    words.extend([
                        (ENGINE_AT + 0xc14, 0),
                        (ENGINES, 1),
                        (OPTIONS_AT + 0x184, 1),
                        (ENGINE_AT + 0xe, if round == 0 { 0 } else { 8 }),
                    ]);
                }
                0x158850 => (cpu.eax, cpu.ecx) = (ARG, ARG + 4),
                0x158990 => {
                    for slot in 0..9 {
                        words.push((ENGINE_AT + 0x10 + slot * 2, small(&mut rng) & 0xf));
                    }
                }
                0x15a090 => {
                    cpu.edi = ARG;
                    cpu.edx = pick(&mut rng, [0, 1, 2, 9, 12, 13, 14]);
                    args[0] = rng.below(7);
                    for slot in 0..4 {
                        let low = pick(&mut rng, [0, 1, 2, 9, 12, 13, 14]);
                        let high = pick(&mut rng, [0, 1, 2, 9, 12, 13, 14]);
                        words.push((ARG + slot * 4, low | (high << 16)));
                    }
                }
                0x15d770 => cpu.eax &= 0xf,
                0x15f330 => cpu.eax = ARG,
                0x15fe20 => cpu.esi = ARG,
                0x162bf0 => cpu.ecx &= 0xf,
                0x162c50 => {
                    cpu.eax &= 0xf;
                    args[0] = ARG;
                }
                0x162fd0 => {
                    cpu.eax &= 3;
                    for slot in 0..32 {
                        words.push((0x4e_9b38 + slot * 4, rng.below(8) | (rng.below(8) << 16)));
                    }
                }
                0x1630b0 => cpu.ecx = ARG,
                0x163140..=0x163350 => {
                    cpu.edx = ARG;
                    cpu.esi = ARG + 0x100;
                    cpu.ecx = ARG + 0x200;
                    cpu.eax = ARG + 0x220;
                    args = [ARG + 0x300, 1 + rng.below(8), rng.below(256)];
                }
                _ => {}
            }
            words.extend([
                (SP, HARNESS_EXIT),
                (SP + 4, args[0]),
                (SP + 8, args[1]),
                (SP + 12, args[2]),
            ]);
            for (at, value) in words {
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            for (start, len) in REGIONS {
                rt.memory()
                    .write_bytes(start, &ram.bytes[start as usize..(start + len) as usize], 1)
                    .unwrap();
            }

            let mut state = cpu;
            let mut expected = vec![];
            loop {
                let mut oracle = lifted::cpu::to_interp(&state);
                let transfer =
                    lifted::code::segment(&mut code, &mut oracle, &mut ram, 10_000).unwrap();
                // This leaf is installed in the family. Run its original on
                // the oracle side and stub only external calls.
                if transfer == TransferAbi::call(TEAM_EVER_ACTIVE, 0x15882d) {
                    assert_eq!(
                        lifted::code::segment(&mut code, &mut oracle, &mut ram, 100).unwrap(),
                        TransferAbi::ret(0x15882d)
                    );
                    state = lifted::cpu::from_interp(&oracle);
                    continue;
                }
                state = lifted::cpu::from_interp(&oracle);
                if transfer == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                // A call: apply the callee and go on at the return site.
                let (target, resume) = (transfer.target_pc, ram.read_u32(state.esp).unwrap());
                assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                state.eip = target;
                expected.push(state);
                let writes = callee(target, &mut state, |at| ram.read_u32(at).unwrap());
                for (at, value) in writes {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                state.esp += 4 + pop_bytes(target);
                state.eip = resume;
            }

            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} round {round}: {result:?}"
            );
            assert_eq!(*calls.lock().unwrap(), expected, "{entry:#x} round {round}");
            assert_eq!(cpu, state, "{entry:#x} round {round}");
            for (start, len) in REGIONS {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                let label = format!("{entry:#x} round {round}");
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &label);
            }
        }
    }
}
