//! Every port against the lifted retail body, each callee replaced by the
//! same recording stub on both sides.

use super::*;
use ir::interp::FlatMemory;
use lifted::image::Rng;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

const PAGE: u32 = 0x1000;
/// Code is mapped up to the first data page.
const CODE_END: u32 = 0x46_8000;
const PAGES: [u32; 9] =
    [0x46_8000, 0x4e_0000, 0x4e_3000, 0x4e_6000, 0x4e_7000, 0x4e_d000, 0x4f_5000, 0x51_0000, 0x51_e000];
const ARENA_START: u32 = 0x60_0000;
const ARENA_END: u32 = 0x61_0000;
/// The sound globals and the sixteen script rows of the state.
const G: u32 = 0x60_0000;
const S: u32 = 0x60_0200;
const OBJECT: u32 = 0x60_0500;
const VTABLE: u32 = 0x60_0540;
const TAG_ROWS: u32 = 0x60_0600;
const SOUNDS: u32 = 0x60_0700;
const PERMS: u32 = 0x60_0900;
const TAG_GLOBALS: u32 = 0x60_0b00;
const PITCHES: u32 = 0x60_0c00;
const PLAYBACKS: u32 = 0x60_0d00;
const LIPS: u32 = 0x60_0e00;
const LIP: u32 = 0x60_0f00;
const LIP_ROWS: u32 = 0x60_0f40;
const SCENARIO: u32 = 0x60_1800;
const CUSTOM: u32 = 0x60_1900;
const MAP: u32 = 0x60_1a00;
const UNITS: u32 = 0x60_1e00;
const UNIT_ROWS: u32 = 0x60_1f00;
const LOOPS: u32 = 0x60_2200;
const BITMAP: u32 = 0x60_2800;
const ARGUMENT: u32 = 0x60_2900;
const SOURCE: u32 = 0x60_2a00;
const OUT: u32 = 0x60_2c00;
const MISC: u32 = 0x60_2d00;
const HEAP: u32 = 0x60_3000;
/// The deterministic bits, with room below for a backward clear.
const PLAYED: u32 = 0x60_9000;
const SP: u32 = 0x60_f000;
const ROUNDS: u32 = 512;
/// The allocator's virtual method.
const ALLOCATE: u32 = 0x3_0010;

type Call = [u32; 16];

/// The bytes each callee pops.
fn popped(target: u32) -> u32 {
    match target {
        0x18_9340 => 0x18,
        0x18_c3b0 | 0x18_c720 | 0x33_12cc | 0x21_9110 => 0x10,
        0x16_b5f0 | 0x18_d4f0 | 0x0b_8d30 | 0x18_9400 | 0x18_c8c0 | 0x10_e480 | 0x33_12fa => 0xc,
        0x18_92a0 | 0x21_9430 => 8,
        ALLOCATE | 0x16_3ba0 | 0x18_89d0 | 0x18_9fe0 | 0x18_d1c0 | 0x0b_adc0 | 0x0d_0dc0 | 0x20_b100 => 4,
        0x18_90c0 => 0x10,
        _ => 0,
    }
}

/// What a callee leaves: its answer and garbage in the volatile registers
/// and flags. The slot allocator and the bit base keep `EDX`, as their
/// callers read it afterwards.
fn answer(target: u32, seed: u32, index: usize, cpu: &mut CpuAbi) {
    let mut rng = Rng(u64::from(seed) << 32 | (index as u64) << 24 | u64::from(target));
    let noise = rng.u32();
    let some = rng.below(4) != 0;
    cpu.eax = match target {
        ALLOCATE if some => HEAP,
        0x33_12cc if some => HEAP,
        ALLOCATE | 0x33_12cc => 0,
        0x33_12fa | 0x0b_adc0 => u32::from(some) * MISC,
        0x16_b840 | 0x18_d1c0 | 0x18_a600 | 0x18_a5a0 if some => rng.below(4) << 16 | rng.below(8),
        0x16_bc00 if some => rng.below(8),
        0x21_9430 if some => rng.below(0x40),
        0x16_b840 | 0x18_d1c0 | 0x18_a600 | 0x18_a5a0 | 0x16_bc00 | 0x21_9430 => u32::MAX,
        0x13_e3c0 => rng.below(40),
        0x18_9010 | 0x18_c3b0 | 0x18_d360 => noise & !0xff | u32::from(some),
        _ => noise,
    };
    cpu.ecx = noise.rotate_left(7);
    if !matches!(target, 0x16_b840 | 0x13_e3c0) {
        cpu.edx = noise.rotate_left(19);
    }
    cpu.eflags = (cpu.eflags & !0x8d5) | (noise & 0x8d5);
    cpu.eflags_defined |= 0x8d5;
}

fn record(target: u32, cpu: &CpuAbi, stack: [u32; 5]) -> Call {
    [
        target,
        cpu.eax,
        cpu.ecx,
        cpu.edx,
        cpu.ebx,
        cpu.esi,
        cpu.edi,
        cpu.ebp,
        cpu.esp,
        stack[0],
        stack[1],
        stack[2],
        stack[3],
        stack[4],
        cpu.eflags_defined,
        cpu.eflags & cpu.eflags_defined,
    ]
}

fn put(ram: &mut FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

fn byte(ram: &mut FlatMemory, at: u32, value: u8) {
    assert!(ram.load(at, &[value]));
}

fn half(ram: &mut FlatMemory, at: u32, value: u16) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

fn one_in(rng: &mut Rng, n: u32) -> bool {
    rng.below(n) == 0
}

fn or_none(rng: &mut Rng, value: u32) -> u32 {
    if one_in(rng, 6) { u32::MAX } else { value }
}

/// Globals and the structures every group shares.
fn world(ram: &mut FlatMemory, rng: &mut Rng) {
    for page in PAGES {
        assert!(ram.load(page, &[0; PAGE as usize]));
    }
    for at in (ARENA_START..ARENA_END).step_by(4) {
        put(ram, at, rng.below(4));
    }
    for (at, value) in [
        (GLOBALS, G),
        (STATE, S),
        (ARENA, rng.u32()),
        (ARENA_SIZE, rng.u32()),
        (ARENA_CHECKSUM, rng.u32()),
        (TAGS, TAG_ROWS),
        (GESTALT, TAG_GLOBALS),
        (BITS, PLAYED),
        (STORAGE, rng.u32()),
        (ALLOCATION, rng.u32()),
        (0x51_0c2c, OBJECT),
        (OBJECT, VTABLE),
        (VTABLE, ALLOCATE),
        (0x51_0c50, if one_in(rng, 4) { 0 } else { MISC }),
        (0x4e_637c, UNITS),
        (UNITS + 0x44, UNIT_ROWS),
        (0x4e_6948, MISC + 0x40),
        (MISC + 0x48, rng.below(3)),
        (0x4e_7408, MISC + 0x80),
        (0x4e_034c, SCENARIO),
        (0x4e_0350, MAP),
        (0x46_87a4, MISC + 0xc0),
        (G + 0x24, 0x18),
        (G + 0x38, rng.below(40)),
        (G + 0x44, LOOPS),
        (G + 0x48, BITMAP),
        (TAG_GLOBALS + 0x24, PITCHES),
        (TAG_GLOBALS + 0x2c, rng.u32()),
        (TAG_GLOBALS + 0x34, PLAYBACKS),
        (TAG_GLOBALS + 0x54, LIPS),
        (LIP + 4, rng.u32()),
        (LIP + 0xc, LIP_ROWS),
        (SCENARIO + 0xc0, rng.below(3)),
        (SCENARIO + 0xc4, if one_in(rng, 4) { 0 } else { CUSTOM }),
    ] {
        put(ram, at, value);
    }
    for at in [CUSTOM + 0xc, MAP + 0x324] {
        let tag = rng.below(4);
        put(ram, at, or_none(rng, tag));
    }
    byte(ram, G + 0x29, u8::from(!one_in(rng, 4)));
    byte(ram, MISC + 5, rng.below(2) as u8);
    byte(ram, 0x4f_55e1, rng.u32() as u8);
    half(ram, 0x46_86c4, rng.u32() as u16);
    for i in 0..4 {
        let sound = SOUNDS + 0x40 * i;
        let group = if one_in(rng, 4) { rng.u32() } else { SOUND_GROUP };
        put(ram, TAG_ROWS + 16 * i, group);
        put(ram, TAG_ROWS + 16 * i + 8, sound);
        byte(ram, sound, rng.u32() as u8);
        half(ram, sound + 8, rng.below(4) as u16);
        byte(ram, sound + 0xa, if one_in(rng, 4) { 2 } else { 1 });
        byte(ram, sound + 0xd, [0, 1, 2, 0xff][rng.below(4) as usize]);
        half(ram, sound + 0xe, rng.below(4) as u16);
        put(ram, sound + 0x1c, rng.below(5).wrapping_sub(1));
        put(ram, sound + 0x20, PERMS);
        put(ram, LIPS + 0x2c * i + 4, LIP);
        put(ram, LIP_ROWS + 16 * i + 0xc, rng.below(5).wrapping_sub(1));
    }
    for i in 0..8 {
        half(ram, PITCHES + 12 * i + 8, rng.u32() as u16);
        // Counts of none, one, a few and past the 32-bit mask.
        let count = [0xffff, 0, 1, 2, 5, 17, 33, 40][rng.below(8) as usize];
        half(ram, PITCHES + 12 * i + 0xa, count);
    }
    for i in 0..64 {
        let row = LOOPS + 24 * i;
        half(ram, row, rng.u32() as u16);
        byte(ram, row + 4, rng.u32() as u8);
    }
    for at in (0..0x40).step_by(4) {
        put(ram, BITMAP + at, rng.u32() & rng.u32());
    }
    for at in (0..0x40).step_by(4) {
        put(ram, PLAYED + at, rng.u32());
    }
}

/// Registers and stack arguments for one port.
fn inputs(entry: u32, rng: &mut Rng, ram: &mut FlatMemory) -> (CpuAbi, [u32; 6]) {
    let backward = matches!(entry, 0x18_95f0 | 0x18_9650 | 0x20_af90) && one_in(rng, 2);
    let mut xmm = [[0; 16]; 8];
    xmm[0][..4].copy_from_slice(&rng.u32().to_le_bytes());
    xmm[0][12] = 0xa5;
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: rng.below(4),
        ecx: rng.below(4),
        edx: rng.below(4),
        ebx: rng.below(4),
        esi: rng.below(4),
        edi: rng.below(4),
        ebp: rng.below(4),
        eflags: 2 | rng.u32() & 0x8d5 | u32::from(backward) << 10,
        eflags_defined: 0x8d5,
        xmm,
        ..CpuAbi::default()
    };
    let mut args = [0; 6].map(|_| rng.below(4));
    let tag = rng.below(4);
    let tag = or_none(rng, tag);
    match entry {
        // Only disposal runs before the globals exist.
        0x18_8940 => {
            if one_in(rng, 4) {
                put(ram, GLOBALS, 0);
            }
        }
        0x18_8f90 | 0x18_a6c0 | 0x18_a750 => {
            cpu.esi = or_none(rng, cpu.esi);
            cpu.edi = or_none(rng, cpu.edi);
        }
        0x18_9060 => args[0] = rng.u32(),
        0x18_90c0 => cpu.eax = ARGUMENT,
        0x18_9210 => cpu.edi = ARGUMENT,
        0x18_95f0 => cpu.edx = SOURCE,
        0x18_9650 => {
            cpu.eax = SOURCE;
            args[0] = ARGUMENT;
        }
        0x18_9a50 => {
            cpu.esi = or_none(rng, cpu.esi);
            args[0] = rng.u32();
        }
        0x18_a380 => {
            let row = rng.below(8);
            cpu.edx = or_none(rng, row);
        }
        0x18_a3e0 => cpu.eax = tag,
        0x18_a430 => args[0] = tag,
        0x18_a4d0 => cpu.edi = or_none(rng, cpu.edi),
        0x18_a530 => cpu.ebx = or_none(rng, cpu.ebx),
        0x18_c6a0 => {
            args = [or_none(rng, args[0]), rng.u32(), rng.below(4), rng.below(4), rng.below(2) * rng.u32(), rng.u32()];
        }
        0x18_c910 => {
            args[0] = or_none(rng, args[0]);
            args[1] = rng.below(6);
        }
        0x18_ca20 => args[2] = SOURCE,
        0x18_d090 => {
            cpu.ecx = tag;
            let kind = rng.below(4) << 30 | rng.below(4);
            cpu.edx = if one_in(rng, 3) { u32::MAX } else { kind };
        }
        0x18_d4b0 => (cpu.ecx, cpu.eax) = (rng.below(4), rng.u32()),
        0x20_afb0 => {
            cpu.ecx = tag;
            args[0] = OUT;
        }
        0x20_b050 => {
            cpu.ecx = tag;
            args[0] = rng.u32();
        }
        0x20_b140 => {
            cpu.eax = tag;
            args = [OUT, if one_in(rng, 2) { 0 } else { OUT + 8 }, args[2], args[3], 0, 0];
        }
        0x20_b5c0 => cpu.eax = tag,
        _ => {}
    }
    for at in (0..0x40).step_by(4) {
        put(ram, ARGUMENT + at, rng.below(4));
        put(ram, SOURCE + at, rng.u32());
    }
    if entry == 0x18_ca20 {
        byte(ram, SOURCE + 5, rng.below(4) as u8);
    }
    for i in 0..16 {
        put(ram, S + 0x128 + 16 * i, rng.below(8));
        put(ram, S + 0x128 + 16 * i + 8, rng.below(16));
    }
    (cpu, args)
}

#[test]
fn the_ports_are_ordered_apart_and_name_their_resumes() {
    for pair in PORTS.windows(2) {
        assert!(pair[0].entry + pair[0].len as u32 <= pair[1].entry, "{:#x}", pair[1].entry);
    }
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        assert!(port.resumes.iter().all(|pc| body.contains(pc)), "{:#x}", port.entry);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_game_sound_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(ARENA_START..ARENA_END);
    let pristine = ram.bytes.clone();
    let regions: Vec<_> =
        PAGES.iter().map(|&page| (page, PAGE)).chain([(ARENA_START, ARENA_END - ARENA_START)]).collect();
    let mut rng = Rng(0x18_87d0);
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        assert_eq!(fnv32(image.xbe.bytes_at(entry, port.len).unwrap()), port.hash, "{entry:#x}");

        let mut mem = Guest::new();
        mem.map_zeroed(0x1_0000, CODE_END - 0x1_0000, Permissions::RX).unwrap();
        for &(start, len) in &regions {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        let root = Root { entry, feature: FEATURE.into(), point: NAME.into() };
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let stubbed: Vec<u32> = port.calls.iter().copied().chain([ALLOCATE]).collect();
        let seed = Arc::new(AtomicU32::new(0));
        let calls = Arc::new(Mutex::new(Vec::<Call>::new()));
        for &target in &stubbed {
            let (seed, calls) = (seed.clone(), calls.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mem = ctx.memory();
                let mut stack = [0; 5];
                for (i, value) in (0..).zip(&mut stack) {
                    *value = mem.u32(cpu.esp + 4 * i)?;
                }
                let mut calls = calls.lock().unwrap();
                let index = calls.len();
                calls.push(record(target, cpu, stack));
                answer(target, seed.load(Ordering::Relaxed), index, cpu);
                mem.ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumed = BTreeSet::new();

        for round in 0..ROUNDS * 16 {
            if round >= ROUNDS && port.resumes.iter().all(|pc| resumed.contains(pc)) {
                break;
            }
            let tag = format!("{entry:#x} round {round}");
            ram.bytes.copy_from_slice(&pristine);
            world(&mut ram, &mut rng);
            let (mut cpu, args) = inputs(entry, &mut rng, &mut ram);
            put(&mut ram, SP, HARNESS_EXIT);
            for (i, &value) in (1..).zip(&args) {
                put(&mut ram, SP + 4 * i, value);
            }
            for &(start, len) in &regions {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            seed.store(round, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut state = cpu;
            let mut expected_calls = Vec::new();
            loop {
                let mut oracle = lifted::cpu::to_interp(&state);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stubbed.contains(&c.eip)
                })
                .unwrap_or_else(|error| panic!("{tag}: {error:?}"));
                state = lifted::cpu::from_interp(&oracle);
                let target = state.eip;
                if target == HARNESS_EXIT {
                    break;
                }
                let stack = [0, 1, 2, 3, 4].map(|i| ram.read_u32(state.esp + 4 * i).unwrap());
                let index = expected_calls.len();
                assert!(index < 4_096, "{tag}: the body does not finish");
                expected_calls.push(record(target, &state, stack));
                answer(target, round, index, &mut state);
                state.eip = ram.read_u32(state.esp).unwrap();
                state.esp += 4 + popped(target);
                if state.eip != HARNESS_EXIT {
                    resumed.insert(state.eip);
                }
            }

            let result = Runner { max_transfers: 10_000 }.run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            assert!(matches!(&event, Some(Event::HarnessExit)), "{tag}: {event:?}");
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{tag}");
            assert_eq!(
                [cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi],
                [state.eax, state.ecx, state.edx, state.ebx, state.esp, state.ebp, state.esi, state.edi],
                "{tag}"
            );
            assert_eq!(cpu.eflags & 0x400, state.eflags & 0x400, "{tag}");
            assert_eq!(cpu.eflags_defined, state.eflags_defined, "{tag}");
            let defined = cpu.eflags_defined;
            assert_eq!(cpu.eflags & defined, state.eflags & defined, "{tag}");
            assert_eq!(cpu.xmm, state.xmm, "{tag}");
            assert_eq!(cpu.x87, state.x87, "{tag}");
            assert_eq!(cpu.mxcsr, state.mxcsr, "{tag}");
            for &(start, len) in &regions {
                let want = &ram.bytes[start as usize..(start + len) as usize];
                crate::callback_abi::assert_memory(&rt.memory(), start, want, &tag);
            }
        }
        // A body whose only calls are tail jumps resumes nowhere.
        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
    }
}
