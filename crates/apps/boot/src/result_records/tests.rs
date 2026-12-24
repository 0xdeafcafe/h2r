use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const GLOBALS: u32 = 0x46_0000;
const NOISE: u32 = 0x4e_0000;
const GLOBALS_END: u32 = 0x53_0000;
const OBJECT: u32 = 0x60_0000;
const OBJECT_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x61_0000;
const STACK_LEN: u32 = 0x1000;
const SP: u32 = STACK + 0x800;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_END - GLOBALS),
    (OBJECT, OBJECT_LEN),
    (STACK, STACK_LEN),
];

#[test]
fn the_bodies_are_ordered_apart_and_the_clamp_prefers_the_minimum() {
    assert_eq!(BODIES.len(), 25);
    assert!(
        BODIES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(BODIES.iter().map(|b| b.len).sum::<u32>(), 2084);
    assert_eq!(clamp(u32::MAX, 0, 9), 0);
    assert_eq!(clamp(10, 0, 9), 9);
    assert_eq!(clamp(5, 7, 3), 7);
}

#[test]
fn a_fault_during_the_appearance_copy_leaves_the_source_in_eax() {
    let mut mem = Guest::new();
    mem.map_zeroed(GLOBALS, GLOBALS_END - GLOBALS, Permissions::RW)
        .unwrap();
    mem.set_u8(FINAL_VALID, 1).unwrap();
    mem.set_u8(PLAYERS, 1).unwrap();
    mem.set_u32(PLAYERS + 0x50, 42).unwrap();
    mem.set_u32(PLAYERS + 0x54, 43).unwrap();
    let out = GLOBALS_END - 4;
    let mut cpu = CpuAbi {
        ecx: out,
        ..CpuAbi::default()
    };
    let Err(fault) = final_player_appearance(&mut cpu, &mut mem) else {
        panic!("copy crossed the end of mapped memory");
    };
    assert_eq!(fault.addr, GLOBALS_END);
    assert_eq!(mem.u32(out).unwrap(), 42);
    assert_eq!(cpu.eax, PLAYERS + 0x50);
    assert_eq!(cpu.edx, 43);
}

/// What a callee leaves, the same on both sides.
fn clobber(cpu: &mut CpuAbi) {
    cpu.eax = cpu.eax.wrapping_mul(7) & 0x3f;
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
}

fn pop(target: u32) -> u32 {
    if target == READ_BITS { 4 } else { 0 }
}

/// Indices around every bound the bodies test.
fn small(rng: &mut Rng) -> u32 {
    [u32::MAX, 0, 1, 2, 3, 7, 8, 15][rng.below(8) as usize]
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    assert_eq!(ram.base, 0);
    ram.bytes.resize((STACK + STACK_LEN) as usize, 0);
    let mut rng = Rng(0x1967d0);
    // Retail's limit tables stay; what the bodies write is noise, a quarter
    // of it zero so that unused records occur.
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
    mem.map_zeroed(0x0b_0000, 0x0f_0000, Permissions::RX)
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
    // Keep the statistic reader installed. The oracle steps through its
    // body as well, including its return to the outer reader.
    for target in targets().filter(|&t| t != GET_INTERNAL) {
        dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
            clobber(cpu);
            ctx.memory().ret(cpu, pop(target))
        });
    }
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);

    for body in BODIES {
        let entry = body.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        for round in 0..160 {
            ram.bytes.copy_from_slice(&pristine);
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
            let mut args = [small(&mut rng), small(&mut rng)];
            let mut words = vec![];
            let amount = [1, -5i32 as u32, 100_000, 3][rng.below(4) as usize];
            match entry {
                0x1967d0 => args[0] = amount,
                0x1968b0 | 0x196dd0 | 0x1970a0 => cpu.ebx = amount,
                0x196d50 => cpu.ecx = OBJECT + 0x100,
                0x197120 => {
                    cpu.edx = OBJECT + 0x200;
                    let next = if round & 1 == 0 { 999 } else { rng.below(999) };
                    words.push((EVENT_NEXT, next));
                }
                0x197590 => {
                    let (stream, data) = (OBJECT, OBJECT + 0x100);
                    cpu.eax = stream;
                    cpu.ebx = OBJECT + 0x400;
                    args = [rng.below(12).wrapping_sub(1), OBJECT + 0x800];
                    words.extend([
                        (stream, data),
                        (stream + 4, 1),
                        (stream + 0x10, rng.below(10)),
                    ]);
                }
                0x1991f0 => (cpu.edx, cpu.edi) = (OBJECT, OBJECT + 0xf000),
                0x199290 => cpu.edx = OBJECT,
                0x1994d0 => {
                    cpu.ecx &= 0xf;
                    let unit = OBJECT + 0x1000 + 0x21c * cpu.ecx;
                    args[0] = OBJECT + 0x300;
                    words.extend([
                        (DATUMS, OBJECT),
                        (OBJECT + 0x44, OBJECT + 0x1000),
                        (unit + 0x2c, small(&mut rng)),
                        (unit + 0x30, small(&mut rng)),
                    ]);
                }
                _ => {}
            }
            words.extend([(SP, HARNESS_EXIT), (SP + 4, args[0]), (SP + 8, args[1])]);
            for (at, value) in words {
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            for at in [RECORDING, RECORDING_DONE, FINAL, FINAL_VALID] {
                let set = (rng.below(4) != 0) ^ (at == RECORDING_DONE);
                assert!(ram.load(at, &[u8::from(set)]));
            }
            for (start, len) in REGIONS {
                rt.memory()
                    .write_bytes(start, &ram.bytes[start as usize..(start + len) as usize], 1)
                    .unwrap();
            }

            let mut state = cpu;
            loop {
                let mut oracle = lifted::cpu::to_interp(&state);
                let transfer =
                    lifted::code::segment(&mut code, &mut oracle, &mut ram, 1000).unwrap();
                state = lifted::cpu::from_interp(&oracle);
                if transfer == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                if transfer == TransferAbi::ret(GET_INTERNAL_RETURN) {
                    state.eip = GET_INTERNAL_RETURN;
                    continue;
                }
                // A call: apply the callee and go on at the return site.
                let (target, resume) = (transfer.target_pc, ram.read_u32(state.esp).unwrap());
                assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                state.eip = target;
                if target == GET_INTERNAL {
                    assert_eq!(resume, GET_INTERNAL_RETURN);
                    continue;
                }
                clobber(&mut state);
                state.esp += 4 + pop(target);
                state.eip = resume;
            }

            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} round {round}: {result:?}"
            );
            assert_eq!(cpu, state, "{entry:#x} round {round}");
            for (start, len) in REGIONS {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                let label = format!("{entry:#x} round {round}");
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &label);
            }
        }
    }
}
