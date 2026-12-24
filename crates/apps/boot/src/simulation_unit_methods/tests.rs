use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// The stand-in for virtual method `+0x1c`.
const VIRTUAL: u32 = 0x70_0000;
const SCRATCH: (u32, u32) = (0x61_0000, 0x64_0000);
/// The image's pages the bodies read or write, and the scratch.
const REGIONS: [(u32, u32); 6] = [
    (0x45_d000, 0x2000),
    (0x4c_e000, 0x2000),
    (0x4e_0000, 0x1000),
    (0x4e_3000, 0x1000),
    (0x4e_8000, 0x1000),
    (SCRATCH.0, SCRATCH.1 - SCRATCH.0),
];

const SP: u32 = 0x61_f000;
const THIS: u32 = 0x61_5000;
const VTABLE: u32 = 0x61_5100;
const TABLE: u32 = 0x61_6000;
const HEADERS: u32 = 0x61_6100;
const TAGDATA: u32 = 0x61_6400;
const DEFINITION: u32 = 0x61_6800;
const PLAYER_TABLE: u32 = 0x61_6c00;
const PLAYER_RECORDS: u32 = 0x61_7000;
const OBJECT: u32 = 0x61_8000;
const POOL_ROOT: u32 = 0x61_a000;
/// The attachment pool, so its records start at `0x63_0014`.
const POOL: u32 = 0x63_0000 - 0x2098;
const ATTACHMENT: u32 = 0x0005_0001;

/// The record stack argument `i` points to.
const fn record(i: u32) -> u32 {
    0x61_1000 + 0x400 * i
}

fn stubs() -> Vec<(u32, u32)> {
    CALLEES.into_iter().chain([(VIRTUAL + 0x1c, 0xc)]).collect()
}

/// What a callee leaves on call `n` of case `k`: its registers, and a word it
/// writes.
fn answer(target: u32, k: u32, n: u32, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    const VALUES: [u32; 6] = [0, 1, 2, 0x100, 0x101, 3];
    let write = (target == 0x0a_6900).then(|| (cpu.edx, k * 3 % 0x50));
    cpu.eax = match target {
        0x0a_58d0 if (k + n) % 7 == 6 => NONE,
        0x0a_58d0 => 0x1_0000 | ((k / 3 + n) % 4),
        0x0b_7b40 | 0x0a_73b0 if k % 9 == 8 => NONE,
        0x0b_7b40 | 0x0a_73b0 => 0x2_0000 | (k % 4),
        _ => VALUES[((k + n * 5) % 6) as usize],
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    // create_unit resumes at the REP MOVSD path after this call.
    cpu.eflags = if target == 0x15_f330 && k & 1 != 0 {
        0x646
    } else {
        0x246
    };
    write
}

fn pick(values: &[u32], k: u32) -> u32 {
    values[k as usize % values.len()]
}

/// The records, globals and stack arguments case `k` of `entry` reads.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) -> [u32; 5] {
    let mut args: [u32; 5] = std::array::from_fn(|i| record(i as u32));

    put(THIS, VTABLE);
    put(VTABLE + 0x1c, VIRTUAL + 0x1c);
    put(OBJECTS, TABLE);
    put(TABLE + 0x44, HEADERS);
    put(TAGS, TAGDATA);
    for i in 0..4 {
        let object = OBJECT + 0x400 * i;
        let kind = pick(&[0, 1, 5, 2], k / 2 + i);
        put(HEADERS + 12 * i, kind << 24);
        put(HEADERS + 12 * i + 8, object);
        put(TAGDATA + 16 * i + 8, DEFINITION);
        put(object, i);
        let parent = if (k / 2 + i) % 3 == 0 {
            0x1_0000 | ((i + 1) % 4)
        } else {
            NONE
        };
        put(object + 0x14, parent);
        put(object + 0x1a, (k / 5) % 4);
        // The type byte at +0xaa and, at +0x10a, the dead bit.
        put(object + 0xa8, pick(&[0, 0, 1, 0], k / 3 + i) << 16);
        put(object + 0x108, pick(&[0, 0, 0, 4], k / 4 + i) << 16);
        put(object + 0x1fc, (k + i) % 3);
        put(object + 0x130, pick(&[0, 1, 2, 3, 0xffff], k));
        put(object + 0x13c, if k % 3 == 0 { NONE } else { i });
        put(object + 0xc4, if k % 2 == 0 { NONE } else { 0x1_0002 });
        let held = if k % 5 == 0 { NONE } else { 0x1_0000 | i };
        put(object + 0x144, held);
    }
    put(
        DEFINITION + 0x1b4,
        pick(&[0, 1, 2, 0xffff], k) | pick(&[3, 0xffff], k / 4) << 16,
    );
    put(DEFINITION + 0x1c8, 2);

    put(PLAYERS, PLAYER_TABLE);
    put(PLAYER_TABLE + 0x24, 0x21c);
    put(PLAYER_TABLE + 0x38, 4);
    put(PLAYER_TABLE + 0x44, PLAYER_RECORDS);
    for i in 0..4 {
        put(PLAYER_RECORDS + 0x21c * i, (k + i) % 3);
    }
    put(ATTACHMENTS, POOL_ROOT);
    put(POOL_ROOT + 4, POOL);
    put(0x63_0014 + 32, ATTACHMENT);
    put(0x63_0014 + 32 + 8, pick(&[NONE, 9, 9], k / 2));

    let handles = args[1];
    put(handles, 1);
    put(handles + 4, 2);
    let payload = args[3];
    match entry {
        0x09_d250 | 0x09_d280 | 0x09_dc90 | 0x0a_0b00 | 0x0a_0dd0 => {
            args[0] = 0x1_0000 | (k % 4);
        }
        0x09_d360 => put(args[1] + 4, if k % 3 == 0 { NONE } else { k % 4 }),
        0x09_d890 => {
            put(args[1], if k % 2 == 0 { NONE } else { 7 });
            put(args[1] + 8, k);
        }
        0x09_de20 => {
            put(args[2] + 4, 8);
            put(args[2] + 0x10, pick(&[0, 63, 64, 65], k / 2));
        }
        0x09_dea0 | 0x0a_11f0 => {
            put(args[0], k);
            put(args[0] + 8, if k % 3 == 0 { NONE } else { k % 4 });
            put(args[0] + 0x1c, record(2));
            put(args[0] + 0x14, record(2));
            let handle = pick(&[NONE, 0, 0xf000_0001, 0x7000_03ff, 0xe123_4567], k);
            put(record(2) + 0x94, handle);
            put(record(2) + 0x14, handle);
        }
        0x09_df10 => put(args[1], k.wrapping_mul(0x9e37_79b9) >> (k % 17)),
        0x09_dd00 | 0x0a_0ee0 => {
            put(args[0] + 4, k % 8);
            for i in 0..8 {
                let scale = [-1.0f32, 0.0, 0.5, 2.0][((k / 2 + i) % 4) as usize];
                put(0x4c_ef68 + 0x4c * i, scale.to_bits());
            }
        }
        0x0a_0c50 => {
            put(args[1], if k % 2 == 0 { NONE } else { 7 });
            put(args[1] + 8, k);
            put(args[1] + 0x10, pick(&[NONE, 0, 1, 2, 3, 4, 0x8000_0000], k));
            let attachment = pick(&[NONE, ATTACHMENT, 0x9_0001], k / 3);
            put(args[1] + 0x14, attachment);
            put(args[1] + 0x1c, (k % 2) | (k / 2 % 2) << 8);
        }
        0x0a_0e10 => {
            args[0] = k;
            args[1] = pick(&[0, 1, 0x400, 0x401], k);
        }
        0x0a_0e50 | 0x0a_0e90 => {
            put(args[0] + 0x14, record(2));
            for (i, field) in (0..).zip([0x10, 0x14, 0x18]) {
                put(record(2) + field, pick(&[NONE, 3], k >> i));
            }
            if entry == 0x0a_0e50 {
                put(args[1], record(3));
                put(record(3) + 4, record(4));
                put(record(4) + 8, record(4));
            }
        }
        0x09_fe40 | 0x0a_15e0 | 0x0a_1600 => {
            put(args[0] + 0x18, record(1));
            put(record(1), k % 3);
            put(record(1) + 0x1c, k % 8);
        }
        0x09_ec50 | 0x09_ee20 | 0x09_fdb0 => {
            put(payload, pick(&[0, 1, 2, 3, 4, NONE], k / 2));
        }
        0x0a_1520 => {
            put(payload, (k % 2) | pick(&[0xffff, 0, 7], k / 2) << 16);
            put(payload + 0x10, pick(&[NONE, 1], k / 3));
            put(payload + 0x14, pick(&[0xffff, 1], k / 5));
        }
        0x0a_17d0 => {
            put(payload, pick(&[NONE, 1, 2], k / 16));
            put(payload + 0x1c, k % 16);
        }
        0x0a_1a80 | 0x0a_1df0 => {
            put(payload, pick(&[NONE, 1, 2, 3], k / 7));
            let values = [0.5f32, 0.0, 1.0, -1.0, 2.0, f32::NAN, 0.25];
            put(payload + 4, values[(k % 7) as usize].to_bits());
            put(payload + 8, values[(k / 3 % 7) as usize].to_bits());
        }
        _ => {}
    }
    args
}

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 45);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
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
fn reverse_baseline_fill_keeps_progress_on_fault() {
    let mut mem = Guest::new();
    mem.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        esp: SP + 0x800,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    mem.set_u32(cpu.esp + 0x10, SP + 4).unwrap();
    mem.set_u32(SP, NONE).unwrap();
    mem.set_u32(SP + 4, NONE).unwrap();
    let fault = unit_baseline(0x09_d360, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, SP - 4);
    assert_eq!((cpu.edi, cpu.ecx), (SP - 4, 0x3c));
    assert_eq!((mem.u32(SP).unwrap(), mem.u32(SP + 4).unwrap()), (0, 0));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_simulation_unit_method_matches_retail_cpu_memory_and_calls() {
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
    for s in SITES {
        for k in 0..192u32 {
            let label = format!("{:#x} case {k}", s.entry);
            ram.bytes.copy_from_slice(&pristine);
            let mut mem = Guest::new();
            mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
                .unwrap();
            mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
            for (start, len) in REGIONS {
                mem.map_zeroed(start, len, Permissions::RW).unwrap();
                if start == SCRATCH.0 {
                    for at in (start..start + len).step_by(4) {
                        let value = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                        assert!(ram.load(at, &value.to_le_bytes()));
                    }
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
            let seen = Arc::new(Mutex::new(Vec::new()));
            for &(target, pops) in &stubs {
                let seen = seen.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let n = {
                        let mut seen = seen.lock().unwrap();
                        seen.push(CpuAbi { eip: target, ..*c });
                        seen.len() as u32 - 1
                    };
                    let mut memory = ctx.memory();
                    if let Some((at, value)) = answer(target, k, n, c) {
                        memory.set_u32(at, value)?;
                    }
                    memory.ret(c, pops)
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: 0x1111,
                ecx: THIS,
                edx: 0x3333,
                ebx: 0x4444,
                ebp: 0x6666,
                esi: 0x7777,
                edi: 0x8888,
                eflags: if s.entry == 0x09_d360 && k & 1 != 0 {
                    0xed7
                } else {
                    0xad7
                },
                mxcsr: 0x1f80,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            cpu.x87.control = 0x37f;
            cpu.x87.tag = 0xffff;

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_seen = Vec::new();
            loop {
                assert!(expected_seen.len() < 16, "{label}: no return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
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
                if let Some((address, value)) = answer(target, k, n, &mut at) {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, s.entry);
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
                let range = start as usize..(start + len) as usize;
                crate::callback_abi::assert_memory(&m, start, &ram.bytes[range], &label);
            }
        }
    }
    assert_eq!(
        reached,
        stubs.iter().map(|&(t, _)| t).collect(),
        "every callee"
    );
}
