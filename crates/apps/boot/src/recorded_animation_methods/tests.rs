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

/// The image's constants, the handler tables and the other globals.
const GLOBALS: u32 = 0x43_0000;
const GLOBALS_LEN: u32 = 0x13_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x2000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x1800;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];
const CODE: u32 = 0x02_0000;
const CODE_LEN: u32 = 0x39_0000;

const CONTROL: u32 = WORLD + 0x100;
const ANGLES: u32 = WORLD + 0x200;
const EVENT: u32 = WORLD + 0x300;
const CURSOR: u32 = WORLD + 0x310;
const TICKS: u32 = WORLD + 0x320;
const OUT: u32 = WORLD + 0x330;
const OBJECT: u32 = WORLD + 0x400;
const VTABLE: u32 = WORLD + 0x410;
const ARRAY: u32 = WORLD + 0x500;
const IN_USE: u32 = WORLD + 0x600;
const RECORDS: u32 = WORLD + 0x1000;
const RECORD_SIZE: u32 = 0x40;
const DATA: u32 = WORLD + 0x4000;
const DATA_LEN: u32 = 0x2000;
const HEADERS_AT: u32 = WORLD + 0x800;
const HEADERS: u32 = WORLD + 0x900;
const SCENARIO_AT: u32 = WORLD + 0x700;
const STARTER_TABLE: u32 = WORLD + 0x750;
const CLOCK: u32 = WORLD + 0x780;
const UNITS: u32 = WORLD + 0x2400;
const RECORDINGS: u32 = WORLD + 0x3000;
/// A playback thread's size, as claiming a slot indexes them.
const THREAD: u32 = 0xa0;

// Callees reached through pointers: two format 0 handlers, a format 1
// handler, the allocator's method and a version's starter.
const HANDLER_A: u32 = 0x31_0000;
const HANDLER_B: u32 = 0x31_0010;
const HANDLER_V1: u32 = 0x31_0020;
const ALLOCATE: u32 = 0x31_0030;
const STARTER: u32 = 0x31_0040;
const POINTED: [u32; 5] = [HANDLER_A, HANDLER_B, HANDLER_V1, ALLOCATE, STARTER];

#[test]
fn methods_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(METHODS.len(), 42);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 2924);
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
fn the_playback_entries_are_pinned() {
    let pinned: [(u32, usize, u64, &[u32]); 3] = [
        (
            0x1f_b360,
            344,
            0x4cb1_c688_abf6_d77d,
            &[
                0x1f_b3a1, 0x1f_b3b4, 0x1f_b3cb, 0x1f_b434, 0x1f_b43c, 0x1f_b443,
            ],
        ),
        (0x1f_b4c0, 76, 0x3521_2b91_a3eb_3ef9, &[0x1f_b4cd]),
        (0x1f_b6f0, 109, 0x1bd3_5c87_cf93_3317, &[]),
    ];
    for (entry, len, hash, resumes) in pinned {
        let method = METHODS.iter().find(|m| m.entry == entry).unwrap();
        assert_eq!(
            (method.len, method.hash, method.resumes),
            (len, hash, resumes)
        );
    }
    // The other two recording entries are the simulation's own hooks.
    assert!(entries().all(|e| e != 0x1f_b330 && e != 0x1f_b350));
}

#[test]
fn delay_dispatch_reads_the_selected_slot_before_the_payload() {
    let mut mem = Guest::new();
    mem.map_zeroed(STACK, STACK_LEN, Permissions::RW).unwrap();
    mem.map_zeroed(WORLD, WORLD_LEN, Permissions::RW).unwrap();
    mem.set_u32(SP + 12, TICKS).unwrap();
    mem.set_u32(SP + 16, CURSOR).unwrap();
    let last = WORLD + WORLD_LEN - 1;
    mem.set_u32(CURSOR, last).unwrap();
    mem.set_u8(last, 3).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ..Default::default()
    };
    let fault = apply_stream(0x29_f0c0, &mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, fault.access), (DELAY_TABLE + 12, Access::Read));
    assert_eq!((cpu.eax, cpu.ecx, cpu.esp), (last, 3, SP - 16));
}

#[test]
fn pending_x87_and_unmasked_camera_faults_publish_the_instruction() {
    let mut memory = Guest::new();
    memory
        .map_zeroed(WORLD, WORLD_LEN, Permissions::RW)
        .unwrap();
    memory
        .map_zeroed(GLOBALS, GLOBALS_LEN, Permissions::RW)
        .unwrap();
    memory
        .map_zeroed(STACK, STACK_LEN, Permissions::RW)
        .unwrap();
    memory.set_u32(0x52_34cc, 0x7f80_0001).unwrap();
    memory.set_u32(SCALE, 1.0f32.to_bits()).unwrap();
    memory.set_u32(0x52_34d4, 0xa5a5).unwrap();
    let rt = Runtime::new(memory, Dispatch::default());
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    for (entry, fault_pc, kind) in [
        (
            DIRECTION,
            0x29_ed8b,
            GuestException::FpError { status: 0x8081 },
        ),
        (0x37_6370, 0x37_6378, GuestException::SimdException),
    ] {
        let method = METHODS.iter().find(|m| m.entry == entry).unwrap();
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            ecx: ANGLES,
            eax: OUT,
            mxcsr: 0x1f00,
            ..Default::default()
        };
        if entry == DIRECTION {
            cpu.x87.status = 0x8081;
            cpu.x87.control = 0x037e;
        }
        let transfer = execute(method, entry, &mut cpu, &mut ctx).unwrap();
        assert_eq!(cpu.eip, fault_pc);
        assert!(matches!(ctx.event(transfer.event_id),
            Some(Event::GuestException { pc, saved_eip, exception, .. })
                if (*pc, *saved_eip, *exception) == (fault_pc, fault_pc, kind)));
    }
    assert_eq!(rt.memory().u32(0x52_34d4).unwrap(), 0xa5a5);
}

#[test]
fn word_additions_set_the_word_flags() {
    let mut c = CpuAbi::default();
    assert_eq!(add16(&mut c, 0x7fff, 1), 0x8000);
    // PF, AF, SF, OF.
    assert_eq!(c.eflags & 0x8d5, 0x894);
    assert_eq!(add16(&mut c, 0xffff, 1), 0);
    // CF, PF, AF, ZF.
    assert_eq!(c.eflags & 0x8d5, 0x55);
    assert_eq!(c.eflags_defined & 0x8d5, 0x8d5);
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

/// The bytes of arguments `target` pops.
fn pop_bytes(target: u32) -> u32 {
    match target {
        HANDLER_A | HANDLER_B => 0x10,
        HANDLER_V1 => 0xc,
        ALLOCATE => 4,
        STARTER => 0x10,
        _ => CALLEES.iter().find(|&&(t, _)| t == target).unwrap().1,
    }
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
    let esp = cpu.esp;
    let arg = |n: u32| load(esp + 4 * n);
    let mut w = Writes::default();
    let angle = |shift: u32| (choice >> shift) % 2400;
    match target {
        // Step the cursor, as a handler reading its payload does.
        HANDLER_A | HANDLER_B => w.d(arg(4), load(arg(4)) + choice % 4),
        // The format 1 walker relies on its handler to step.
        HANDLER_V1 => w.d(arg(3), load(arg(3)) + 4),
        ADD_CHAR | ADD_SHORT => {
            w.h(cpu.eax, angle(0).wrapping_sub(1200));
            w.h(cpu.eax + 2, angle(12).wrapping_sub(1200));
        }
        DIRECTION => {
            for i in 0..3 {
                w.d(cpu.eax + i * 4, mix(choice, i as usize));
            }
        }
        // A starter fills the thread's state through its pointers.
        STARTER => {
            w.d(arg(1), mix(choice, 1));
            w.d(arg(2), mix(choice, 2));
        }
        // The handle goes out only when the caller asks for it.
        THREAD_OF if arg(1) != 0 => w.d(arg(1), mix(choice, 1)),
        _ => {}
    }
    cpu.ecx = mix(choice, 7);
    // Claiming a slot keeps EDX, the array.
    if target != NEW_THREAD {
        cpu.edx = mix(choice, 8);
    }
    // A false answer in AL, or a true one.
    let answer = if choice & 1 == 0 {
        mix(choice, 9) & !0xff
    } else {
        mix(choice, 9) | 1
    };
    cpu.eax = match target {
        ALLOCATE if choice % 4 == 0 => 0,
        ALLOCATE => OUT + 0x1000,
        HAS_THREAD | BUSY_UNIT => answer,
        THREAD_OF if choice & 2 == 0 => 0,
        THREAD_OF => RECORDS + (choice >> 2) % 4 * THREAD,
        NEW_THREAD if choice % 4 == 0 => u32::MAX,
        // With no records, only slot 0 gives the null thread.
        NEW_THREAD if load(ARRAY + 0x44) == 0 => choice & 0xffff_0000,
        NEW_THREAD => choice & 0xffff_0000 | (choice >> 2) % 4,
        _ => mix(choice, 9),
    };
    w
}

/// A float that is usually a small angle, sometimes anything.
fn float(rng: &mut Rng) -> u32 {
    if rng.below(8) == 0 {
        rng.next_u64() as u32
    } else {
        ((rng.below(2000) as f32 - 1000.0) / 100.0).to_bits()
    }
}

/// Four units and the headers that find them.
fn units(rng: &mut Rng, w: &mut Writes) {
    w.d(OBJECTS, HEADERS_AT);
    w.d(HEADERS_AT + 0x44, HEADERS);
    for i in 0..4 {
        let unit = UNITS + i * 0x200;
        w.d(HEADERS + i * 12 + 8, unit);
        w.d(unit + 0x134, rng.next_u64() as u32);
    }
}

/// The registers, stack arguments and memory of one round.
fn world(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi, w: &mut Writes) -> Vec<u32> {
    let random = |rng: &mut Rng| rng.next_u64() as u32;
    for at in (DATA..DATA + DATA_LEN).step_by(4) {
        w.d(at, random(rng));
    }
    w.d(CURSOR, DATA);
    w.d(THREADS, ARRAY);
    w.d(ALLOCATOR, OBJECT);
    w.d(OBJECT, VTABLE);
    w.d(VTABLE, ALLOCATE);
    for slot in 0..64 {
        w.d(HANDLERS + slot * 4, pick(rng, [0, HANDLER_A, HANDLER_B]));
        w.d(HANDLERS_V1 + slot * 4, pick(rng, [0, HANDLER_V1]));
    }
    match entry {
        0x1f_b360 => {
            w.d(SCENARIO, SCENARIO_AT);
            let count = rng.below(10);
            w.d(SCENARIO_AT + 0x110, count);
            w.d(SCENARIO_AT + 0x114, RECORDINGS);
            for i in 0..8 {
                // Stream versions, 0 reading below the table.
                w.b(RECORDINGS + i * 0x34 + 0x20, rng.below(5));
            }
            for version in 0..6 {
                w.d(STARTERS + version * 4 - 4, STARTER_TABLE);
            }
            w.d(STARTER_TABLE, STARTER);
            w.d(ARRAY + 0x44, pick(rng, [RECORDS, RECORDS, RECORDS, 0]));
            units(rng, w);
            let unit = random(rng) & 0xffff_0000 | rng.below(4);
            cpu.eax = pick(rng, [u32::MAX, unit, unit, unit, unit, unit, unit, unit]);
            let index = random(rng) & 0xffff_0000 | rng.below(8);
            cpu.ecx = pick(rng, [index | 0xffff, index, index, index, index, index]);
            vec![random(rng)]
        }
        0x1f_b4c0 => {
            w.d(TIME, CLOCK);
            w.d(CLOCK + 4, float(rng));
            w.d(TICK_SCALE, float(rng));
            cpu.eax = rng.below(4);
            for i in 0..4 {
                let unit = pick(rng, [cpu.eax, cpu.eax, cpu.eax, 9]);
                w.d(RECORDS + i * THREAD + 4, unit);
            }
            cpu.x87.control = 0x027f;
            cpu.x87.tag = 0xffff;
            vec![]
        }
        HAS_THREAD | THREAD_OF => {
            let count = rng.below(70);
            w.d(ARRAY + 0x24, RECORD_SIZE);
            w.d(ARRAY + 0x38, count);
            w.d(ARRAY + 0x44, RECORDS);
            w.d(ARRAY + 0x48, IN_USE);
            for i in 0..3 {
                w.d(IN_USE + i * 4, random(rng) & random(rng));
            }
            for i in 0..70 {
                w.h(RECORDS + i * RECORD_SIZE, random(rng));
                w.d(RECORDS + i * RECORD_SIZE + 4, rng.below(40));
            }
            cpu.ebx = rng.below(40);
            match entry {
                HAS_THREAD => vec![rng.below(40)],
                _ => vec![pick(rng, [0, OUT])],
            }
        }
        ADD_CHAR | ADD_SHORT => {
            cpu.edx = DATA;
            cpu.eax = ANGLES;
            for i in 0..2 {
                w.h(ANGLES + i * 2, rng.below(2400).wrapping_sub(1200));
            }
            vec![]
        }
        DIRECTION => {
            cpu.ecx = DATA;
            cpu.eax = OUT;
            vec![]
        }
        0x29_edc0 | 0x29_ef20 => {
            for i in 0..6 {
                w.h(ANGLES + i * 2, rng.below(2400).wrapping_sub(1200));
            }
            w.b(EVENT, random(rng));
            vec![ANGLES, CONTROL, EVENT, CURSOR]
        }
        0x29_f080 => vec![OUT, random(rng), CURSOR, random(rng)],
        0x29_f0c0 => {
            w.d(DATA + DATA_LEN, 0x0404_0404);
            let width = rng.below(4);
            let delay = match width {
                0 => 0,
                1 => 1,
                2 => rng.below(200),
                _ => rng.below(600),
            };
            let mut ticks = rng.below(600);
            // Sometimes the stream ends at once.
            if rng.below(3) == 0 {
                w.b(DATA, 4 | width);
                if width == 2 {
                    w.b(DATA + 1, delay);
                } else if width == 3 {
                    w.h(DATA + 1, delay);
                }
                ticks = delay + rng.below(2);
            }
            w.d(TICKS, ticks);
            vec![OUT, CONTROL, TICKS, CURSOR]
        }
        0x29_f400 => {
            // Four byte events: type, then the ticks before it.
            for i in 0..24 {
                let kind = if i == 23 || rng.below(8) == 0 {
                    1
                } else {
                    2 + rng.below(30)
                };
                w.h(DATA + i * 4, kind);
                w.h(DATA + i * 4 + 2, rng.below(4));
            }
            w.d(TICKS, rng.below(30));
            vec![OUT, CONTROL, TICKS, CURSOR]
        }
        0x29_f180..=0x29_f370 => {
            let other = random(rng);
            w.h(
                EVENT,
                pick(rng, [0xc, 0xd, 0xe, 0x13, 0x14, 0x15, 2, other]),
            );
            for i in 1..4 {
                w.d(EVENT + i * 4, float(rng));
            }
            vec![CONTROL, EVENT, CURSOR]
        }
        0x29_ec30..=0x29_ecd0 => vec![random(rng), CONTROL, random(rng), CURSOR],
        0x37_6370.. => {
            for from in [
                0x52_34cc, 0x52_5908, 0x52_5924, 0x52_5940, 0x52_5950, 0x52_59a4, 0x54_76e4,
                0x54_d548, 0x54_e844, 0x55_e5dc,
            ] {
                w.d(from, float(rng));
            }
            vec![]
        }
        _ => (0..4).map(|_| random(rng)).collect(),
    }
}

// Each method runs alone, its calls (to the others too) answered by the same
// synthetic callee on both sides. The lifted original leaves at each call and
// return.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x1f_b2f0);
    for (start, len) in [(WORLD, WORLD_LEN), (STACK, STACK_LEN)] {
        for at in start as usize..(start + len) as usize {
            ram.bytes[at] = rng.next_u64() as u8;
        }
    }
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);

    // The whole group installs together: no entry or resume is claimed twice.
    let root = |entry| Root {
        entry,
        feature: FEATURE.into(),
        point: NAME.into(),
    };
    let roots: Vec<Root> = entries().map(root).collect();
    install(&mut Dispatch::default(), image.xbe, &roots).unwrap();
    // Each stream version's starter is an entry of this family, reached
    // through its table.
    for version in 0..4 {
        let table = ram.read_u32(STARTERS + 4 * version).unwrap();
        let target = ram.read_u32(table).unwrap();
        assert!(
            entries().any(|e| e == target),
            "starter {version} -> {target:#x}"
        );
    }
    // Both retail tables point at other entries of this family. Check
    // before replacing their contents with the synthetic callees.
    for table in [HANDLERS, HANDLERS_V1] {
        for i in 0..24 {
            let target = ram.read_u32(table + 4 * i).unwrap();
            assert!(
                target == 0 || entries().any(|e| e == target),
                "{table:#x}[{i}] -> {target:#x}"
            );
        }
    }

    for method in METHODS {
        let entry = method.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        // The x87 instructions are read from the method's own bytes.
        mem.map_zeroed(CODE, CODE_LEN, Permissions::RW).unwrap();
        let body = image.xbe.bytes_at(entry, method.len).unwrap();
        mem.write_bytes(entry, body, 1).unwrap();
        if entry == 0x29_f0c0 {
            mem.write_bytes(DELAY_TABLE, image.xbe.bytes_at(DELAY_TABLE, 16).unwrap(), 1)
                .unwrap();
        }
        mem.protect(CODE, Permissions::RX).unwrap();
        for (start, len) in REGIONS {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        // Only this method, so its calls into the group reach the test.
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root(entry)]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for target in targets().chain(POINTED).filter(|&target| target != entry) {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut at_entry = *cpu;
                at_entry.eip = target;
                let call = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(at_entry);
                    calls.len()
                };
                let mut memory = ctx.memory();
                let writes = callee(target, cpu, seed.load(Ordering::Relaxed), call, |at| {
                    memory.u32(at).unwrap()
                });
                let ret = TransferAbi::ret(memory.u32(cpu.esp)?);
                cpu.esp = cpu.esp.wrapping_add(4 + pop_bytes(target));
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

        for round in 0..256 {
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
            let mut words = Writes::default();
            let args = world(entry, &mut rng, &mut cpu, &mut words);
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
                let writes = callee(target, &mut state, round, expected.len(), |at| {
                    ram.read_u32(at).unwrap()
                });
                state.esp = state.esp.wrapping_add(4 + pop_bytes(target));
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
