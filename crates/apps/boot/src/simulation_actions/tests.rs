use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// The stand-in for the engine's virtual method `+0x9c`.
const VIRTUAL: u32 = 0x70_0000;
const SCRATCH: (u32, u32) = (0x61_0000, 0x63_0000);
/// The image's pages the bodies read or write, and the scratch.
const REGIONS: [(u32, u32); 8] = [
    (0x46_8000, 0x1000),
    (0x4c_e000, 0x2000),
    (0x4e_0000, 0x1000),
    (0x4e_3000, 0x1000),
    (0x4e_6000, 0x5000),
    (0x4e_c000, 0x2000),
    (0x55_e000, 0x1000),
    (SCRATCH.0, SCRATCH.1 - SCRATCH.0),
];

const SP: u32 = 0x61_f000;
const OPTIONS: u32 = 0x61_5000;
const GLOBALS: u32 = 0x61_5100;
const ENGINE: u32 = 0x61_6000;
const VTABLE: u32 = 0x61_6100;
const TABLE: u32 = 0x61_6300;
const HEADERS: u32 = 0x61_6400;
const TAGDATA: u32 = 0x61_6500;
const DEFINITIONS: u32 = 0x61_6600;
const POOL_ROOT_AT: u32 = 0x61_6700;
const VECTOR: u32 = 0x61_6800;
const OBJECT: u32 = 0x61_8000;
const NONE: u32 = u32::MAX;

/// The record stack argument or register `i` points to.
const fn record(i: u32) -> u32 {
    0x61_1000 + 0x400 * i
}

fn stubs() -> Vec<(u32, u32)> {
    CALLEES.into_iter().chain([(VIRTUAL + 0x9c, 0)]).collect()
}

/// What a callee leaves on call `n` of case `k`.
fn answer(target: u32, k: u32, n: u32, cpu: &mut CpuAbi) {
    const VALUES: [u32; 6] = [0, 1, 2, 5, NONE, 1];
    let salt = k / 3 + n;
    cpu.eax = match target {
        0x0b_5990 if salt % 5 == 4 => NONE,
        0x0b_5990 => 0x1000 + n,
        _ => VALUES[(salt % 6) as usize],
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x246;
}

fn pick(values: &[u32], k: u32) -> u32 {
    values[k as usize % values.len()]
}

fn handle(i: u32) -> u32 {
    0x1_0000 | (i % 4)
}

/// The registers each body takes something in.
struct Inputs {
    args: [u32; 6],
    eax: u32,
    ecx: u32,
    edx: u32,
    ebx: u32,
    esi: u32,
    edi: u32,
}

/// The records and globals case `k` of `entry` reads, and what it is handed.
fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) -> Inputs {
    let mut inputs = Inputs {
        args: std::array::from_fn(|i| record(i as u32)),
        eax: record(6),
        ecx: handle(k),
        edx: handle(k + 1),
        ebx: k % 8,
        esi: record(7),
        edi: record(8),
    };
    let networked = pick(&[5, 4, 5, 3, 6, 0xff, 5], k / 4);
    put(GAME, OPTIONS);
    put(OPTIONS + 0xc, networked);
    put(ENGINE_GLOBALS, GLOBALS);
    put(GLOBALS + 0xc14, k % 2);
    put(GLOBALS + 0x24, pick(&[NONE, 9], k / 2));
    for i in 0..4 {
        put(GLOBALS + 0x2c + 4 * i, pick(&[NONE, 7], k + i));
    }
    put(ENGINES, if k % 3 == 0 { 0 } else { ENGINE });
    put(ENGINES + 4, if k % 5 == 0 { 0 } else { ENGINE });
    put(ENGINE, VTABLE);
    put(VTABLE + 0x9c, VIRTUAL + 0x9c);
    put(POOL_ROOT, POOL_ROOT_AT);
    put(0x46_87b0, VECTOR);
    put(OBJECTS, TABLE);
    put(TABLE + 0x44, HEADERS);
    put(TAGS, TAGDATA);

    let creating = matches!(entry, 0x0a_7870 | 0x0a_7970 | 0x0a_7b30);
    for i in 0..4 {
        let object = OBJECT + 0x400 * i;
        let kind = pick(&[0, 1, 2, 0], k / 2 + i);
        let marked = if (k / 9 + i) % 7 == 6 { 0x10 } else { 0 };
        put(HEADERS + 12 * i, marked << 16 | kind << 24);
        put(HEADERS + 12 * i + 8, object);
        put(TAGDATA + 16 * i + 8, DEFINITIONS + 16 * i);
        put(DEFINITIONS + 16 * i, pick(&[2, 0, 1], k / 3 + i));
        put(object, i);
        put(object + 4, pick(&[1 << 26, 1 << 26, 0], k / 7 + i));
        // Object 0 holds 1 and 2; 1 holds 3.
        let child = [handle(1), handle(3), NONE, NONE][i as usize];
        let sibling = [NONE, handle(2), NONE, NONE][i as usize];
        put(object + 0x10, child);
        put(object + 0xc, sibling);
        let parent = pick(&[NONE, 0x1_0002, 0x1_0003], k / 2 + i);
        put(object + 0x14, parent);
        put(object + 0xa8, pick(&[0, 0, 1, 2], k / 3 + i) << 16);
        let entity = if creating {
            pick(&[NONE, NONE, NONE, 0x55], k / 5 + i)
        } else {
            pick(&[0x55, 0x66, NONE], k / 5 + i)
        };
        put(object + 0xd4, entity);
        put(object + 0x13c, pick(&[i, NONE, i], k / 4 + i));
        put(object + 0x1fc, pick(&[0, 1, 0xffff], k / 3 + i));
        put(object + 0x210, pick(&[0x0302_0100, 0x00ff_0001], k / 2 + i));
        put(object + 0x214, pick(&[0x0302_0100, 0x00ff_0001], k / 4 + i));
        for slot in 0..4 {
            let weapon = pick(&[NONE, handle(slot), handle(slot + 1)], k / 3 + i + slot);
            put(object + 0x218 + 4 * slot, weapon);
        }
        put(object + 0x23c, pick(&[0, 1, 2, 0xff], k / 2 + i));
        put(object + 0x248, pick(&[NONE, handle(i + 1)], k / 2 + i));
        put(object + 0x24c, pick(&[NONE, handle(i + 1)], k / 3 + i));
    }

    let maybe = |value: u32, when: u32| if k % when == 0 { NONE } else { value };
    match entry {
        0x0a_7640 => put(inputs.eax, maybe(handle(k), 3)),
        0x0a_7700 => {
            inputs.args[0] = k / 7 % 3;
            if k % 5 == 0 {
                inputs.args[1] = 0;
            }
        }
        0x0a_7810 => inputs.args[0] = k,
        0x0a_7840 => inputs.args[0] = k % 4,
        0x0a_7870 => inputs.args[0] = handle(k / 2),
        0x0a_7970 => {
            inputs.args[0] = handle(k / 2);
            inputs.args[1] = 1;
            inputs.args[2] = pick(&[4, 4, 1, 0], k / 8);
            put(record(3), 0);
        }
        0x0a_7a30 | 0x0a_7a60 | 0x0a_8f10 => inputs.eax = handle(k),
        0x0a_7b30 | 0x0a_8040 => inputs.edi = handle(k / 2),
        0x0a_83e0 => {
            inputs.eax = handle(k);
            inputs.ecx = record(6);
            inputs.edx = maybe(3, 3);
            inputs.edi = if k % 2 == 0 { 0 } else { record(8) };
        }
        0x0a_84e0 => inputs.args[0] = handle(k),
        0x0a_85c0 => {
            inputs.eax = handle(k);
            inputs.edx = record(6);
            put(record(6), pick(&[4, 4, 1], k / 2));
            put(record(6) + 0x40, maybe(handle(k / 3), 5));
        }
        0x0a_87a0 => {
            inputs.edx = record(6);
            let unset = pick(&[0, 1, 2], k / 3);
            for i in 0..3 {
                let zero = 0x3f80_0000 * u32::from(i == 2);
                put(VECTOR + 4 * i, zero);
                let value = match unset {
                    0 => zero,
                    1 => 0,
                    _ => 0x100 + i,
                };
                put(record(6) + 0x3c + 4 * i, value);
            }
        }
        0x0a_88a0 => {
            inputs.ecx = maybe(handle(k), 7);
            inputs.esi = maybe(handle(k / 3), 11);
            inputs.edi = maybe(k, 13);
        }
        0x0a_8950 | 0x0a_89c0 | 0x0a_8a30 | 0x0a_8aa0 => {
            inputs.ecx = maybe(handle(k), 7);
            inputs.edx = maybe(k, 11);
        }
        0x0a_8c10 | 0x0a_8cf0 | 0x0a_8dd0 | 0x0a_8f80 | 0x0a_9030 => {
            inputs.args[0] = handle(k);
        }
        0x0a_91c0 => {
            inputs.args[0] = handle(k);
            inputs.ebx = record(9);
        }
        0x0a_8e90 => inputs.edi = pick(&[NONE, 0, 3, 7, 8], k),
        0x0a_90e0 | 0x0a_9180 | 0x0a_9340 | 0x0a_9390 => inputs.esi = handle(k),
        0x0a_9260 => {
            inputs.esi = record(6);
            put(record(6), maybe(handle(k / 2), 3));
            put(record(6) + 0xc, maybe(k, 2));
        }
        _ => {}
    }
    inputs
}

#[test]
fn cyclic_unreplicated_children_yield_at_the_next_handle() {
    let mut m = Guest::new();
    m.map_zeroed(OBJECTS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    m.map_zeroed(SCRATCH.0, SCRATCH.1 - SCRATCH.0, Permissions::RW)
        .unwrap();
    m.set_u32(OBJECTS, TABLE).unwrap();
    m.set_u32(TABLE + 0x44, HEADERS).unwrap();
    m.set_u32(HEADERS + 8, OBJECT).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    assert_eq!(
        build_entity_types(0x0a_79e2, &mut cpu, &mut m).unwrap(),
        TransferAbi::resume(0x0a_79e2)
    );
    assert_eq!((cpu.esp, cpu.ecx, cpu.edi), (SP, 0, OBJECT));
}

#[test]
fn reverse_compare_and_fill_leave_the_first_unfinished_element() {
    let mut m = Guest::new();
    m.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        eflags: 0x402,
        eax: 7,
        edi: SP + 4,
        ecx: 3,
        ..CpuAbi::default()
    };
    assert_eq!(fill(&mut cpu, &mut m).unwrap_err().addr, SP - 4);
    assert_eq!((cpu.edi, cpu.ecx), (SP - 4, 1));
    m.set_u32(SP + 12, 7).unwrap();
    cpu.esi = SP + 4;
    cpu.edi = SP + 12;
    cpu.ecx = 3;
    assert!(!equal_words(&mut cpu, &m).unwrap());
    assert_eq!((cpu.esi, cpu.edi, cpu.ecx), (SP - 4, SP + 4, 1));
    assert_eq!(cpu.eflags & 0x441, 0x400);
}

#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 37);
    assert!(!entries().any(|entry| entry == 0x0a_7c50));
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
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_simulation_action_matches_retail_cpu_memory_and_calls() {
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
        for k in 0..240u32 {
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
            let inputs = world(s.entry, k, &mut put);
            put(SP, HARNESS_EXIT);
            for (i, value) in (1..).zip(inputs.args) {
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
                    answer(target, k, n, c);
                    ctx.memory().ret(c, pops)
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: inputs.eax,
                ecx: inputs.ecx,
                edx: inputs.edx,
                ebx: inputs.ebx,
                ebp: 0x6666,
                esi: inputs.esi,
                edi: inputs.edi,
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
                assert!(expected_seen.len() < 64, "{label}: no return");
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
                answer(target, k, n, &mut at);
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner { max_transfers: 500 }.run(&mut cpu, &mut ctx, s.entry);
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
