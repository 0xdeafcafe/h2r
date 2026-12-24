use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use super::*;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

/// The image's constants, the cache and the other globals.
const GLOBALS: u32 = 0x43_0000;
const GLOBALS_LEN: u32 = 0x13_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x62_0000;
/// Deeper than the lookup by name's probed frame.
const STACK_LEN: u32 = 0x8000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x6000;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];
/// The code the callees and resumes lie in.
const CODE: u32 = 0x02_0000;
const CODE_LEN: u32 = 0x32_0000;

const IDENTIFIER: u32 = WORLD;
const CONFIG: u32 = WORLD + 0x100;
const BUFFER: u32 = WORLD + 0x200;
const OUT: u32 = WORLD + 0x300;
const OUT2: u32 = WORLD + 0x310;
const OUT3: u32 = WORLD + 0x320;
const CURSOR: u32 = WORLD + 0x330;
const RANDOM: u32 = WORLD + 0x340;
const NAME_AT: u32 = WORLD + 0x360;
const BSP: u32 = WORLD + 0x400;
const PALETTE: u32 = WORLD + 0x600;
const DEFAULT_COLOUR: u32 = WORLD + 0x700;
const PROFILE: u32 = WORLD + 0x800;
const RESULTS: u32 = WORLD + 0x1000;
const COLUMNS: u32 = WORLD + 0x1100;
const REQUESTS: u32 = WORLD + 0x2000;
const ENTRIES: u32 = WORLD + 0x3000;
const DATA: u32 = WORLD + 0x4000;

/// Records the fixtures fill; the rest stay as the image has them.
const FILLED: u32 = 8;

#[test]
fn methods_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(METHODS.len(), 29);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 5280);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for method in METHODS {
        let end = method.entry + method.len as u32;
        assert!(
            method
                .resumes
                .iter()
                .all(|&pc| pc > method.entry && pc < end),
            "{:#x}",
            method.entry
        );
    }
    assert_eq!(targets().collect::<BTreeSet<_>>().len(), CALLEES.len());
}

#[test]
fn cache_clear_commits_mov_esp_before_the_failed_pop() {
    let mut mem = Guest::new();
    mem.map_zeroed(GLOBALS, GLOBALS_LEN, Permissions::RW)
        .unwrap();
    mem.map_zeroed(STACK, STACK_LEN, Permissions::RW).unwrap();
    // Reverse STOSD clears the saved frame pointer. The final MOV ESP,EBP
    // commits zero before POP EBP tries to read the unmapped zero page.
    let mut cpu = CpuAbi {
        esp: SP,
        ebp: 0x5678,
        eflags: 0x402,
        ..Default::default()
    };
    let fault = clear(0x07_f930, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, fault.access), (0, Access::Read));
    assert_eq!((cpu.esp, cpu.ebp), (0, 0));
}

#[test]
fn a_later_pop_fault_preserves_the_first_register() {
    let mut mem = Guest::new();
    mem.map_zeroed(STACK, STACK_LEN, Permissions::RW).unwrap();
    mem.set_u32(SIZE - 4, 0x1234).unwrap();
    let mut cpu = CpuAbi {
        esp: SIZE - 4,
        ebp: 0x5678,
        ..Default::default()
    };
    let fault = by_name_restore(&mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, SIZE);
    assert_eq!((cpu.edi, cpu.ebp, cpu.esp), (0x1234, 0x5678, SIZE));
}

#[test]
fn reverse_copy_fault_keeps_the_completed_dword() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, WORLD_LEN, Permissions::RW).unwrap();
    mem.set_u32(WORLD, 0x1234_5678).unwrap();
    let mut cpu = CpuAbi {
        ecx: 2,
        esi: WORLD,
        edi: BUFFER,
        eflags: 0x402,
        ..Default::default()
    };
    let fault = movs(&mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, WORLD - 4);
    assert_eq!((cpu.esi, cpu.edi, cpu.ecx), (WORLD - 4, BUFFER - 4, 1));
    assert_eq!(mem.u32(BUFFER).unwrap(), 0x1234_5678);
}

#[test]
fn an_exhausted_walk_faults_at_its_cursor() {
    let fault = follow(&mut (0..0), 0x1234).unwrap_err();
    assert_eq!((fault.addr, fault.access), (0x1234, Access::Read));
}

fn mix(round: u32, call: usize) -> u32 {
    let mut x = (u64::from(round) << 32 | call as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as u32
}

fn pick<const N: usize>(rng: &mut Rng, from: [u32; N]) -> u32 {
    from[rng.below(N as u32) as usize]
}

#[derive(Default)]
struct Writes(Vec<(u32, Vec<u8>)>);

impl Writes {
    fn d(&mut self, at: u32, value: u32) {
        self.0.push((at, value.to_le_bytes().into()));
    }
    fn h(&mut self, at: u32, value: u32) {
        self.0.push((at, (value as u16).to_le_bytes().into()));
    }
    fn b(&mut self, at: u32, value: u32) {
        self.0.push((at, vec![value as u8]));
    }
}

/// The bytes of arguments `target` pops. The probe lowers ESP by EAX.
fn pop_bytes(target: u32, eax: u32) -> u32 {
    if target == STACK_PROBE {
        return eax.wrapping_neg();
    }
    CALLEES.iter().find(|&&(t, _)| t == target).unwrap().1
}

/// A callee, the same on both sides: the bytes it writes, and EAX.
fn callee(
    target: u32,
    cpu: &mut CpuAbi,
    round: u32,
    call: usize,
    load: impl Fn(u32) -> u32,
) -> Writes {
    let choice = mix(round, call);
    let part = choice >> 8;
    let esp = cpu.esp;
    let arg = |n: u32| load(esp + 4 * n);
    let either = |a: u32, b: u32| if choice % 3 == 0 { a } else { b };
    let mut w = Writes::default();
    cpu.eax = match target {
        // Entered with EAX the frame size, which its own pop reads.
        STACK_PROBE => return w,
        FIND => {
            w.d(arg(2), part % FILLED);
            either(u32::MAX, part % FILLED)
        }
        // A record's index, which the caller turns into its address.
        INSERT | RETRIEVE => either(u32::MAX, part % FILLED),
        // Sometimes what the previous record holds already.
        EXTRACT => {
            let previous = arg(1);
            for i in 0..0x16 {
                let kept = load(previous + i * 4);
                let changed = choice % 2 == 0 && i == part % 0x16;
                w.d(cpu.edx + i * 4, kept ^ u32::from(changed));
            }
            part
        }
        0x15_37f0 => {
            for i in 0..0x16 {
                w.d(cpu.edx + i * 4, mix(part, i as usize));
            }
            part
        }
        SYSTEM_TIME => {
            w.d(arg(1), part);
            w.d(arg(1) + 4, choice);
            part
        }
        // The stored time, or one near it.
        DIVIDE => {
            let records = RECORDS..RECORDS + CAPACITY * RECORD_SIZE;
            if choice % 3 == 0 && records.contains(&cpu.ebp) {
                load(cpu.ebp + 0x64)
            } else {
                part % 200
            }
        }
        0x19_c1f0 => either(0, 1),
        0x33_14b0 => part % 40_000,
        0x21_5c00 => either(u32::MAX, part),
        0x21_5900 => {
            w.h(arg(3), part % 4);
            for i in 0..4 {
                w.d(
                    arg(4) + i * 4,
                    if mix(part, i as usize) % 3 == 0 {
                        u32::MAX
                    } else {
                        i
                    },
                );
            }
            part
        }
        0x21_61d0 => {
            for i in 0..0x78 {
                w.d(cpu.ebx + i * 4, mix(part, i as usize));
            }
            either(0, part | 1)
        }
        DEFAULT_PROFILE => {
            w.d(cpu.esi, part);
            part
        }
        0x32_0e4c => either(0, part | 1),
        _ => either(part & !0xff, part | 1),
    };
    w
}

/// An identifier from a small alphabet, so searches match.
fn identifier(w: &mut Writes, rng: &mut Rng, at: u32) {
    let odd = rng.below(16);
    for i in 0..12 {
        w.b(at + i, if i == odd { rng.below(3) } else { 1 });
    }
    if rng.below(6) == 0 {
        w.d(at, 0);
        w.d(at + 4, 0);
    }
    if rng.below(6) == 0 {
        w.h(at + 6, 0xfefe);
    }
}

/// An index or -1.
fn link(rng: &mut Rng) -> u32 {
    pick(rng, [u32::MAX, 0, 1, 2, 3, 4, 5, 6, 7])
}

/// The cache, the profiles' inputs and the transfer arrays.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::default();
    w.d(COUNT, rng.below(FILLED + 1));
    for head in [0x4c_f97c, 0x4c_f980, 0x4c_f984, 0x4c_f988] {
        w.d(head, link(rng));
    }
    w.b(DIRTY, rng.below(2));
    w.b(0x51_0554, pick(rng, [0, 1, 1]));
    w.d(0x51_0558, rng.below(30_000));
    w.d(0x4e_7408, RANDOM);
    w.d(RANDOM + 4, rng.next_u64() as u32);
    w.d(0x4e_0350, pick(rng, [0, 1, 1, 1]));
    w.d(0x4e_034c, BSP);
    w.d(0x46_8710, DEFAULT_COLOUR);
    w.d(BSP + 0x160, rng.below(4));
    w.d(BSP + 0x164, PALETTE);
    for i in 0..FILLED {
        let record = RECORDS + i * RECORD_SIZE;
        identifier(&mut w, rng, record);
        w.b(record + 8, pick(rng, [0, 0, 1, 4]));
        w.h(record + 0xc, rng.below(2));
        // Update links only go forward, so the recent walk ends.
        let next = if i + 1 < FILLED && rng.below(4) != 0 {
            i + 1 + rng.below(FILLED - i - 1)
        } else {
            u32::MAX
        };
        w.h(record + 0x5a, next);
        w.h(record + 0x58, link(rng));
        w.h(record + 0x5c, link(rng));
        w.h(record + 0x5e, link(rng));
        w.d(record + 0x60, rng.below(32));
        w.d(record + 0x64, rng.below(200));
    }
    identifier(&mut w, rng, IDENTIFIER);
    for i in 0..0x20 {
        w.d(CONFIG + i * 4, rng.next_u64() as u32);
    }
    w.b(CONFIG + 0x7f, pick(rng, [0, 0xff]));
    for i in 0..12 {
        w.d(RESULTS + i * 4, rng.next_u64() as u32);
    }
    w.d(CURSOR, link(rng));
    w.h(NAME_AT, rng.below(2));
    for i in 0..4 {
        let result = RESULTS + i * 0x18;
        identifier(&mut w, rng, result);
        let data = COLUMNS + i * 0x40;
        w.d(result + 0xc, pick(rng, [0x61, 0x61, 0x61, 0x60]));
        w.d(result + 0x10, pick(rng, [4, 4, 4, 3]));
        w.d(result + 0x14, data);
        w.d(data + 4, pick(rng, [0, 4, 4, 1]));
        w.d(data + 8, pick(rng, [0, NAME_AT]));
        for column in [0x14, 0x24, 0x34] {
            w.d(data + column, pick(rng, [0, 1, 1, 1, 2]));
            w.d(data + column + 4, rng.next_u64() as u32);
        }
    }
    w.d(PROFILE + 4, rng.next_u64() as u32);
    w.b(PROFILE + 0x151, rng.below(6));
    for i in 0..4 {
        w.d(
            PROFILE + 0xec + i * 4,
            pick(rng, [u32::MAX, 1, 2, 3, 0x8000_0000]),
        );
    }
    w
}

/// The registers and stack arguments each method takes, and any words the
/// method needs beyond [`world`].
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi, w: &mut Writes) -> [u32; 8] {
    let mut args = [0; 8];
    for arg in &mut args {
        *arg = rng.next_u64() as u32;
    }
    let maybe_out = |rng: &mut Rng, at: u32| pick(rng, [0, at, at]);
    match entry {
        0x07_f8b0 => {
            (cpu.eax, cpu.ecx, cpu.edx) = (CONFIG, IDENTIFIER, BUFFER);
            args[0] = pick(rng, [0, RECORDS]);
        }
        0x07_fc80 => (args[0], args[1]) = (IDENTIFIER, maybe_out(rng, OUT)),
        0x07_fd10 | 0x07_fd80 => cpu.edx = rng.below(FILLED),
        0x07_fdf0 | 0x07_fe40 => cpu.esi = rng.below(FILLED),
        0x07_fe90 => {
            // A full cache evicts its access tail.
            if rng.below(3) == 0 {
                w.d(COUNT, CAPACITY);
                w.d(ACCESS.tail, pick(rng, [0, 3, 7, CAPACITY - 1]));
            }
            args[0] = IDENTIFIER;
            args[1] = pick(rng, [0, 1, 3, 5, 8, CAPACITY - 1]);
            args[2] = CONFIG;
        }
        0x08_0330 => (args[0], args[1]) = (IDENTIFIER, rng.below(FILLED)),
        0x08_0440 => {
            cpu.eax = IDENTIFIER;
            args[0] = BUFFER;
        }
        0x08_0490 => {
            (cpu.eax, cpu.ecx) = (CONFIG, IDENTIFIER);
            (args[0], args[1]) = (rng.below(2), rng.below(2));
        }
        0x08_05e0 => {
            cpu.eax = pick(rng, [0, BUFFER]);
            args[0] = CURSOR;
        }
        0x08_0940 => {
            cpu.edx = REQUESTS;
            args = [
                rng.below(4),
                ENTRIES,
                pick(rng, [3, 4, 16]),
                rng.below(4),
                DATA,
                maybe_out(rng, OUT),
                maybe_out(rng, OUT2),
                maybe_out(rng, OUT3),
            ];
        }
        0x08_0bf0 => {
            cpu.edx = REQUESTS;
            args = [
                rng.below(4),
                ENTRIES,
                pick(rng, [3, 4, 16]),
                DATA,
                maybe_out(rng, OUT),
                maybe_out(rng, OUT2),
                maybe_out(rng, OUT3),
                0,
            ];
        }
        0x08_0aa0 | 0x08_0d70 => (cpu.eax, cpu.ecx) = (rng.below(5), RESULTS),
        0x08_0de0 => (cpu.eax, cpu.ecx) = (BUFFER, CONFIG),
        0x1a_03a0 => args[1] = NAME_AT,
        0x1a_0540 => (cpu.eax, cpu.edx) = (PROFILE, pick(rng, [u32::MAX, 1])),
        0x1a_0560 => {
            cpu.ebx = pick(rng, [0, PROFILE]);
            (args[0], args[1]) = (NAME_AT, maybe_out(rng, OUT));
        }
        0x1a_0660 => (cpu.eax, cpu.edx) = (pick(rng, [u32::MAX, 1]), PROFILE),
        0x1a_0680 => (cpu.eax, cpu.edx) = (PROFILE, pick(rng, [u32::MAX, 1])),
        0x1a_06a0 => (cpu.eax, cpu.ecx) = (OUT, pick(rng, [u32::MAX, 0, 1, 2, 3])),
        0x1a_06f0 => {
            cpu.ecx = PROFILE;
            (args[0], args[1]) = (OUT, OUT2);
        }
        0x1a_0750 => cpu.edx = PROFILE,
        0x1a_07b0 => {
            cpu.esi = PROFILE;
            args[0] = rng.below(3);
        }
        0x1a_0850 => args[0] = PROFILE,
        _ => {}
    }
    args
}

// Every register, flag and byte against the lifted original at each call and
// return.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x07_f8b0);
    // A quarter of the noise is zero, so unset words occur.
    for (start, len) in [(WORLD, WORLD_LEN), (STACK, STACK_LEN)] {
        for at in start as usize..(start + len) as usize {
            let n = rng.next_u64();
            ram.bytes[at] = if n & 3 == 0 { 0 } else { (n >> 8) as u8 };
        }
    }
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);

    // The whole group installs together: no entry or resume is claimed twice.
    let roots: Vec<Root> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    install(&mut Dispatch::default(), image.xbe, &roots).unwrap();

    for method in METHODS {
        let entry = method.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(CODE, CODE_LEN, Permissions::RX).unwrap();
        for (start, len) in REGIONS {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        // Only this method, so its calls into the group reach the test.
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for target in targets().filter(|&target| target != entry) {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut at_entry = *cpu;
                at_entry.eip = target;
                let call = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(at_entry);
                    calls.len()
                };
                let cleanup = pop_bytes(target, cpu.eax);
                let mut memory = ctx.memory();
                let writes = callee(target, cpu, seed.load(Ordering::Relaxed), call, |at| {
                    memory.u32(at).unwrap()
                });
                // The probe's return address moves with ESP.
                let ret = memory.ret(cpu, cleanup)?;
                for (at, bytes) in writes.0 {
                    for (i, byte) in bytes.into_iter().enumerate() {
                        memory.set_u8(at + i as u32, byte)?;
                    }
                }
                Ok(ret)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut returned = BTreeSet::new();
        // Clearing writes every record, so a few rounds cover it.
        let rounds = if entry == 0x07_f930 { 8 } else { 1024 };

        for round in 0..rounds {
            for (start, len) in REGIONS {
                let pages = start as usize..(start + len) as usize;
                ram.bytes[pages.clone()].copy_from_slice(&pristine[pages]);
            }
            calls.lock().unwrap().clear();
            seed.store(round, Ordering::Relaxed);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: rng.next_u64() as u32,
                ecx: rng.next_u64() as u32,
                edx: rng.next_u64() as u32,
                ebx: rng.next_u64() as u32,
                esi: rng.next_u64() as u32,
                edi: rng.next_u64() as u32,
                ebp: 0x6666,
                eflags: 0x2d7,
                xmm: [[0x55; 16]; 8],
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            let mut words = world(&mut rng);
            let mut args = arguments(entry, &mut rng, &mut cpu, &mut words);
            if round % 2 != 0 && matches!(entry, EXTRACT | FIND | 0x1a_0750) {
                cpu.eflags |= 0x400;
                if entry == FIND {
                    // The identifier needs mapped bytes on both sides.
                    args[0] = BUFFER;
                    words.d(BUFFER, 0x0101_0101);
                }
            }
            words.d(SP, HARNESS_EXIT);
            for (slot, arg) in args.into_iter().enumerate() {
                words.d(SP + 4 + slot as u32 * 4, arg);
            }
            for (at, bytes) in words.0 {
                let end = at + bytes.len() as u32;
                assert!(
                    REGIONS
                        .iter()
                        .any(|&(start, len)| start <= at && end <= start + len),
                    "{at:#x} is outside the compared regions"
                );
                assert!(ram.load(at, &bytes), "{at:#x}");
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
                // To the next call or return.
                let mut transfer = None;
                for _ in 0..1_000_000 {
                    let flow = lifted::code::step(&mut code, &mut oracle, &mut ram)
                        .unwrap_or_else(|e| panic!("{entry:#x} round {round}: {e:?}"));
                    transfer = match flow {
                        ir::interp::Flow::Return { target } => Some(TransferAbi::ret(target)),
                        ir::interp::Flow::Call {
                            target,
                            continuation,
                        } => Some(TransferAbi::call(target, continuation)),
                        _ => None,
                    };
                    if transfer.is_some() {
                        break;
                    }
                }
                let transfer = transfer.expect("the original leaves within its bound");
                state = lifted::cpu::from_interp(&oracle);
                let target = transfer.target_pc;
                if transfer == TransferAbi::ret(target) {
                    state.eip = target;
                    assert_eq!(target, HARNESS_EXIT, "{entry:#x} round {round}");
                    break;
                }
                assert!(expected.len() < 256, "{entry:#x} round {round}: runaway");
                let resume = ram.read_u32(state.esp).unwrap();
                assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                returned.insert(resume);
                state.eip = target;
                expected.push(state);
                let cleanup = pop_bytes(target, state.eax);
                let writes = callee(target, &mut state, round, expected.len(), |at| {
                    ram.read_u32(at).unwrap()
                });
                state.esp = state.esp.wrapping_add(4).wrapping_add(cleanup);
                for (at, bytes) in writes.0 {
                    assert!(ram.load(at, &bytes), "{at:#x}");
                }
                state.eip = resume;
            }

            let result = Runner { max_transfers: 256 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} round {round}: {result:?}"
            );
            assert_eq!(*calls.lock().unwrap(), expected, "{entry:#x} round {round}");
            assert_eq!(cpu, state, "{entry:#x} round {round}");
            for (start, len) in REGIONS {
                crate::callback_abi::assert_memory(
                    &rt.memory(),
                    start,
                    &ram.bytes[start as usize..(start + len) as usize],
                    &format!("{entry:#x} round {round}"),
                );
            }
        }
        // Every call site of the method was reached.
        for pc in method.resumes {
            assert!(
                returned.contains(pc),
                "{entry:#x} never returned to {pc:#x}"
            );
        }
    }
}
