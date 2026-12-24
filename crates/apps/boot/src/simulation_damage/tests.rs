use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// Stand-ins for the two virtual methods, with the bytes each pops.
const VIRTUAL: u32 = 0x70_0000;
const METHODS: [(u32, u32); 2] = [(VIRTUAL + 0x1c, 0xc), (VIRTUAL + 0x5c, 0x10)];
const SCRATCH: (u32, u32) = (0x61_0000, 0x62_0000);
/// The image's pages the bodies read or write, and the scratch.
const REGIONS: [(u32, u32); 8] = [
    (0x44_0000, 0x1000),
    (0x44_a000, 0x1000),
    (0x45_d000, 0x2000),
    (0x46_8000, 0x1000),
    (0x4c_e000, 0x2000),
    (0x4e_0000, 0x9000),
    (0x4e_c000, 0x2000),
    (SCRATCH.0, SCRATCH.1 - SCRATCH.0),
];

const SP: u32 = 0x61_f000;
const OBJ: u32 = 0x61_5000;
const ESI_AT: u32 = 0x61_5400;
const EDI_AT: u32 = 0x61_5800;
const EAX_AT: u32 = 0x61_5c00;
const VECTOR: u32 = 0x61_6000;
const SCEN: u32 = 0x61_6100;
const ELEMENTS: u32 = 0x61_6600;
const FLAG: u32 = 0x61_6800;
const PLAYER_TABLE: u32 = 0x61_6900;
const RECORDS: u32 = 0x61_6a00;
const VTABLE: u32 = 0x61_6c00;
const TABLE: u32 = 0x61_7000;
const HEADERS: u32 = 0x61_7100;
const TAGDATA: u32 = 0x61_7400;
const DEFINITION: u32 = 0x61_7600;
const MODEL: u32 = 0x61_7700;
const MODEL_DATA: u32 = 0x61_7800;
const SECTIONS: u32 = 0x61_7900;
const PERMUTATIONS: u32 = 0x61_7c00;
const OBJECT: u32 = 0x61_8000;
const BITS: u32 = 0x61_9000;
const BUFFER: u32 = 0x61_9400;
/// The handle the object lookup answers with.
const HANDLE: u32 = 0x0001_0001;

/// The pointer in stack argument `i`.
const fn arg(i: u32) -> u32 {
    0x61_1000 + 0x400 * i
}

/// Every stand-in callee and the bytes of arguments it pops.
fn stubs() -> Vec<(u32, u32)> {
    CALLEES.into_iter().chain(METHODS).collect()
}

/// What a callee leaves in the registers on call `n` of case `k`.
fn answer(target: u32, k: u32, n: u32, cpu: &mut CpuAbi) {
    const VALUES: [u32; 15] = [
        0, 1, 2, 3, 5, 0x1e, 0x1f, 0x20, 0x3e, 0x3f, 0x40, 0x7e, 0x7f, 0x80, 0x100,
    ];
    cpu.eax = match target {
        0x0a_58d0 if (k + n) % 3 == 0 => u32::MAX,
        0x0a_58d0 => HANDLE,
        0x12_2c10 => u32::from((k + n) % 5 != 0),
        0x18_3fc0 => BITS,
        _ => VALUES[((k * 7 + n * 3) % 15) as usize],
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x246;
}

fn pick(values: &[u32], k: u32) -> u32 {
    values[k as usize % values.len()]
}

fn floats(values: &[f32], k: u32) -> u32 {
    values[k as usize % values.len()].to_bits()
}

/// The records, globals and stack arguments case `k` of `entry` reads.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) -> [u32; 8] {
    let mut args: [u32; 8] = std::array::from_fn(|i| arg(i as u32));

    put(0x46_87a4, VECTOR);
    put(0x46_87b0, VECTOR);
    put(SCENARIO, if k % 7 == 6 { 0 } else { SCEN });
    put(SCEN + 0x3d8, k % 4);
    put(SCEN + 0x3dc, ELEMENTS);
    put(SIMULATION, FLAG);
    put(FLAG, u32::from(k % 3 != 0));
    for i in 0..8 {
        let followed = if i % 3 == 0 { u32::MAX } else { i << 16 | 5 };
        put(SURFACES + 4 * i, followed);
    }
    for i in 0..256 {
        let pair = SURFACE_HANDLES + 8 * i;
        put(pair, if i % 3 == 0 { u32::MAX } else { i << 16 });
        put(pair + 4, if i % 3 == 0 { u32::MAX } else { i * 7 % 0x200 });
    }

    put(PLAYERS, PLAYER_TABLE);
    put(PLAYER_TABLE + 0x24, 0x40);
    put(PLAYER_TABLE + 0x38, 4);
    put(PLAYER_TABLE + 0x44, RECORDS);
    for i in 0..4 {
        put(RECORDS + 0x40 * i, (k + i) % 3);
    }

    put(OBJECTS, TABLE);
    put(TABLE + 0x44, HEADERS);
    put(HEADERS + 12, (k / 2 % 2) << 24);
    put(HEADERS + 12 + 8, OBJECT);
    put(TAGS, TAGDATA);
    put(OBJECT, 1);
    put(OBJECT + 0x120, 0x0200_0020);
    for i in 0..4 {
        put(OBJECT + 0x200 + 8 * i, (k / 3 + i) % 8);
    }
    put(TAGDATA + 16 + 8, DEFINITION);
    put(DEFINITION + 0x38, if k % 11 == 10 { u32::MAX } else { 2 });
    put(TAGDATA + 32 + 8, MODEL);
    put(MODEL + 0x60, u32::from(k % 13 != 12));
    put(MODEL + 0x64, MODEL_DATA);
    put(MODEL_DATA + 0xc0, SECTIONS);
    for i in 0..4 {
        put(SECTIONS + 0x38 * i + 0xc, 3);
        put(SECTIONS + 0x38 * i + 0x10, PERMUTATIONS);
    }
    for i in 0..3 {
        put(
            PERMUTATIONS + 0x50 * i + 0x34,
            if i == 1 { u32::MAX } else { 5 },
        );
    }
    for i in 0..8 {
        put(
            EFFECTS + 0x4c * i,
            floats(&[-1.0, 0.0, 0.5, 2.0], k / 2 + i),
        );
    }

    let stream = |put: &mut dyn FnMut(u32, u32), at: u32| {
        put(at, BUFFER);
        put(at + 4, 0x40);
        put(
            at + 0x10,
            pick(&[0, 1, 7, 8, 0x1f8, 0x1ff, 0x200, 0x205], k),
        );
    };
    match entry {
        0x09_bef0 | 0x09_c7f0 | 0x09_d0e0 => {
            put(OBJ, VTABLE);
            put(VTABLE + 0x1c, VIRTUAL + 0x1c);
            put(VTABLE + 0x5c, VIRTUAL + 0x5c);
            if entry == 0x09_d0e0 && k % 3 == 0 {
                args[3] = 0;
            }
        }
        0x09_bf30 => {
            let event = args[1];
            put(event + 8, pick(&[0, 5, 0x1e, 0x1f, 0x20, 0xffff], k));
            put(event + 0xa, k / 2 % 2);
            let values = [0.0, 0.5, 1.0, -1.0, 31.0, 1e30, f32::NAN];
            for (i, field) in (0..).zip([0x18, 0x1c, 0x24, 0x28]) {
                put(event + field, floats(&values, k + 3 * i));
            }
            put(event + 0x20, k.wrapping_mul(0x9e37_79b9));
            let team = pick(&[0, 3, 0xe, 0xf], k);
            let section = pick(&[0, 9, 0xfe, 0xff], k / 2);
            put(event + 0x2c, team | section << 16);
            put(event + 0x30, pick(&[0, 7, 8], k / 3));
            put(event + 0x34, k);
            stream(put, args[2]);
        }
        0x09_c350 | 0x09_c8e0 | 0x09_cbc0 => stream(put, args[2]),
        0x09_c610 => {
            let event = args[3];
            put(event, 1);
            let damager = pick(&[0xffff, 0, 1, 2, 3, 4, 0xfffe], k);
            put(event + 8, damager | (k % 2) << 16);
            for (i, field) in (0..).zip([0x18, 0x1c, 0x24, 0x28]) {
                put(event + field, floats(&[0.0, 1.0, -2.5], k + i));
            }
            put(event + 0x20, pick(&[0, 2, 0x80, 0x82], k / 3));
        }
        0x09_c830 => {
            let event = args[1];
            put(event, k % 20);
            put(event + 4, k / 2 % 20);
            put(event + 8, k % 3);
            stream(put, args[2]);
        }
        0x09_c910 => {
            let event = args[3];
            put(event, pick(&[0, 1, 3, 4, u32::MAX], k));
            put(event + 4, pick(&[0, 1, 2, 3, u32::MAX], k / 2));
            put(event + 8, pick(&[0, 1, 2, u32::MAX], k / 3));
        }
        0x09_ca90 => {
            let event = args[1];
            put(event, pick(&[0, 0x3fe, 0x3ff], k));
            put(event + 4, pick(&[1, 0xfe, 0xff], k / 3));
            put(event + 8, pick(&[7, 0x1_fffe, 0x1_ffff], k / 9));
            put(event + 0x14, k % 2);
            stream(put, args[2]);
        }
        0x09_cca0 => put(args[3] + 0x30, if k % 4 == 3 { u32::MAX } else { k }),
        0x09_cdb0 => put(args[0] + 4, k % 8),
        0x09_ceb0 => {
            put(args[1], pick(&[0, 7, 0xffff], k));
            put(args[2] + 4, 4);
            put(args[2] + 0x10, k % 40);
        }
        0x09_cef0 => {
            put(args[6] + 4, 8);
            put(args[6] + 0x10, k % 70);
            args[7] = k % 40;
        }
        0x09_d000 => {
            put(args[0] + 8, k % 9);
            put(args[1], k % 4);
            put(args[3], k.wrapping_mul(0x9e37_79b9));
        }
        0x09_d0a0 | 0x09_d1b0 | 0x09_d1c0 => {
            put(args[0], pick(&[5, 0x3_0005, 9], k));
            put(args[0] + 8, (k % 11).wrapping_sub(1));
        }
        0x09_d110 => {
            put(args[0] + 8, k % 9);
            put(args[3], k.wrapping_mul(0x9e37_79b9));
        }
        0x0a_74c0 => {
            let axes = [
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [2.0, 0.0, 0.0],
                [0.6, 0.8, 0.0],
                [f32::NAN, 0.0, 0.0],
            ];
            for (at, choice) in [(ESI_AT, k % 5), (EDI_AT, k / 5 % 5)] {
                for (i, value) in (0..).zip(axes[choice as usize]) {
                    put(at + 4 * i, f32::to_bits(value));
                }
            }
        }
        0x0a_7570 | 0x0a_75d0 => {
            for i in 0..3 {
                let values: &[f32] = if entry == 0x0a_7570 {
                    &[1.0, -3.0, f32::INFINITY, f32::NAN, 0.0]
                } else {
                    &[1.0, -3.0, 0.0, 0.25, 40.0]
                };
                put(EAX_AT + 4 * i, floats(values, k / (1 + i) + i));
            }
            if entry == 0x0a_75d0 {
                args[0] = floats(&[0.5, 10.0, 0.0, 100.0], k);
            }
        }
        _ => {}
    }
    args
}

#[test]
fn reverse_fill_preserves_progress_on_fault() {
    let mut mem = Guest::new();
    mem.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        eflags: 0x402,
        edi: SP + 4,
        eax: 7,
        ecx: 3,
        ..CpuAbi::default()
    };
    assert_eq!(fill(&mut cpu, &mut mem).unwrap_err().addr, SP - 4);
    assert_eq!((cpu.edi, cpu.ecx, cpu.eflags), (SP - 4, 1, 0x402));
    assert_eq!((mem.u32(SP).unwrap(), mem.u32(SP + 4).unwrap()), (7, 7));
}

#[test]
fn creation_failure_dispatches_the_shared_return() {
    let mut mem = Guest::new();
    mem.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(SP + 0x10, 1).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ebx: SP,
        ..CpuAbi::default()
    };
    assert_eq!(
        decode_creation(0x09_cec2, &mut cpu, &mut mem).unwrap(),
        TransferAbi::jump(0x09_cee0)
    );
    assert_eq!(cpu.esp, SP + 8);
    assert!(targets().any(|t| t == CREATION_FAILURE));
}

#[test]
fn zero_damage_skips_scale_reads_and_pending_x87_precedes_operand_load() {
    let mut mem = Guest::new();
    let mut cpu = CpuAbi::default();
    dequantize(&mut cpu, &mem, 0x7f, true).unwrap();
    cpu.x87.status = 0x8081;
    assert!(matches!(
        constant_priority(0x0a_51e0, &mut cpu, &mut mem),
        Err(Trap::Exception(
            0x0a_51e0,
            GuestException::FpError { status: 0x8081 }
        ))
    ));
}

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 30);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 4888);
    let mut resumes = BTreeSet::new();
    for s in SITES {
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < s.entry + s.len as u32, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_simulation_damage_body_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SCRATCH.0..SCRATCH.1);
    let pristine = ram.bytes.clone();
    let stubs = stubs();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect();
    let mut reached = BTreeSet::new();
    // Each case's scratch starts as noise, built once for every site.
    let noise: Vec<Vec<u8>> = (0..96u32)
        .map(|k| {
            (SCRATCH.0..SCRATCH.1)
                .step_by(4)
                .flat_map(|at| {
                    (at ^ k)
                        .wrapping_mul(0x9e37_79b9)
                        .rotate_left(k)
                        .to_le_bytes()
                })
                .collect()
        })
        .collect();
    for s in SITES {
        for k in 0..96u32 {
            let label = format!("{:#x} case {k}", s.entry);
            ram.bytes.copy_from_slice(&pristine);
            let mut mem = Guest::new();
            mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
                .unwrap();
            mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
            for (start, len) in REGIONS {
                mem.map_zeroed(start, len, Permissions::RW).unwrap();
                if start == SCRATCH.0 {
                    assert!(ram.load(start, &noise[k as usize]));
                }
                let range = start as usize..(start + len) as usize;
                mem.write_bytes(start, &ram.bytes[range], 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            };
            let args = world(s.entry, k, &mut put);
            put(SP, HARNESS_EXIT);
            for (i, value) in (1..).zip(args) {
                put(SP + 4 * i, value);
            }

            let mut dispatch = Dispatch::default();
            install(&mut dispatch, image.xbe, &roots).unwrap();
            dispatch.register_override(CREATION_FAILURE, "shared ret 0xc", |cpu, ctx, _| {
                ctx.memory().ret(cpu, 0xc)
            });
            let seen = Arc::new(Mutex::new(Vec::new()));
            for &(target, pops) in &stubs {
                let seen = seen.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let n = {
                        let mut seen = seen.lock().unwrap();
                        seen.push(CpuAbi { eip: target, ..*c });
                        seen.len() as u32 - 1
                    };
                    answer(target, k, n, c);
                    ctx.memory().ret(c, pops)
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: EAX_AT,
                ecx: OBJ,
                edx: 0x3333,
                ebx: 0x4444,
                ebp: 0x6666,
                esi: ESI_AT,
                edi: EDI_AT,
                eflags: 0xad7,
                mxcsr: 0x1f80,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            cpu.x87.control = 0x37f;
            cpu.x87.tag = 0xffff;

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_seen = Vec::new();
            loop {
                assert!(expected_seen.len() < 500, "{label}: no return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                let n = expected_seen.len() as u32;
                expected_seen.push(at);
                reached.insert(target);
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                answer(target, k, n, &mut at);
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner {
                max_transfers: 2000,
            }
            .run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            assert_eq!(*seen.lock().unwrap(), expected_seen, "{label}: calls");
            let mut expected = lifted::cpu::from_interp(&oracle);
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{label}");
            let m = rt.memory();
            for (start, len) in REGIONS {
                let expected = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&m, start, expected, &label);
            }
        }
    }
    assert_eq!(
        reached,
        stubs.iter().map(|&(t, _)| t).collect(),
        "every callee"
    );
}
