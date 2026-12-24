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
const PAGES: [u32; 14] = [
    0x44_a000, 0x45_d000, 0x47_6000, 0x47_7000, 0x4c_9000, 0x4c_f000, 0x4e_0000, 0x4e_3000, 0x4e_6000, 0x4e_8000,
    0x4e_9000, 0x51_0000, 0x52_7000, 0x55_e000,
];
const ARENA: u32 = 0x60_0000;
const ARENA_END: u32 = 0x65_0000;
const SESSION: u32 = 0x60_0000;
const DATUM: u32 = 0x60_8000;
const UNITS: u32 = 0x60_9000;
const UNIT_TABLE: u32 = 0x60_a000;
const UNIT: u32 = 0x60_b000;
const OPTIONS: u32 = 0x60_c000;
const LOCALS: u32 = 0x60_d000;
const PLAYERS: u32 = 0x60_e000;
const TAGS: u32 = 0x60_f000;
const UI: u32 = 0x61_1000;
const TIME: u32 = 0x61_2000;
const VARIANT: u32 = 0x61_3000;
/// The observer, message or name buffer under test.
const BUFFER: u32 = 0x61_4000;
const ROWS: u32 = 0x62_0000;
const SP: u32 = 0x64_0800;
const ROUNDS: u32 = 512;

type Call = [u32; 13];

/// The bytes each callee pops.
fn popped(target: u32) -> u32 {
    match target {
        0x5_5520 => 16,
        0x18_e2b0 | 0x5_6380 => 12,
        0x5_53b0 | 0x33_2e93 | 0x5_64c0 | 0x5_3850 => 8,
        0x5_5130 | 0x5_3720 | 0x5_54c0 | 0x5_4b70 | 0x5_6f60 | 0x5_7080 | 0x5_7360 | 0x5_77d0 | 0x5_7960 | 0x5_6dd0
        | 0x5_74e0 | 0x5_7530 | 0x19_2950 => 4,
        _ => 0,
    }
}

/// What a callee leaves: its answer in EAX, garbage in the volatile registers
/// and flags, and any out-parameter, returned as a write.
fn answer(target: u32, seed: u32, index: usize, cpu: &mut CpuAbi) -> Option<(u32, u32)> {
    let mut rng = Rng(u64::from(seed) << 32 | (index as u64) << 24 | u64::from(target));
    let out = match target {
        0x5_3c30 => Some((cpu.edx, SESSION)),
        0x5_96d0 => Some((cpu.edi, SESSION)),
        _ => None,
    };
    let noise = rng.next_u64() as u32;
    let some = rng.below(4) != 0;
    let pointer = |at: u32| if some { at } else { 0 };
    cpu.eax = match target {
        // One answer a case: retail reads through a missing session when a
        // later call finds it again.
        0x5_3de0 if seed % 4 == 0 => 0,
        0x5_3de0 => SESSION,
        0x5_4b40 => pointer(SESSION + 0x10d4),
        0x5_4e60 => pointer(DATUM),
        0x6_49c0 => pointer(VARIANT),
        0x5_4a20 | 0x5_4b70 => rng.below(5).wrapping_sub(1),
        0x5_4d20 | 0x5_4b10 => noise & 0xffff,
        _ => noise << 8 | (noise >> 31),
    };
    (cpu.ecx, cpu.edx) = (rng.next_u64() as u32, rng.next_u64() as u32);
    cpu.eflags = (cpu.eflags & !0x8d5) | (noise & 0x8d5);
    cpu.eflags_defined |= 0x8d5;
    out
}

fn record(target: u32, cpu: &CpuAbi, stack: [u32; 2]) -> Call {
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
        cpu.eflags_defined,
        cpu.eflags & cpu.eflags_defined,
    ]
}

fn put(ram: &mut FlatMemory, at: u32, value: u32) {
    assert!(ram.load(at, &value.to_le_bytes()));
}

/// Globals and the structures they point at, with small indices and masks.
fn world(ram: &mut FlatMemory, rng: &mut Rng) {
    for &page in PAGES.iter().filter(|&&page| page >= 0x46_0000) {
        assert!(ram.load(page, &[0; PAGE as usize]));
    }
    for at in (ARENA..ARENA_END).step_by(4) {
        put(ram, at, rng.below(4));
    }
    let gate = |rng: &mut Rng| u8::from(rng.below(8) != 0);
    assert!(ram.load(ENABLED, &[gate(rng)]));
    assert!(ram.load(STARTED, &[gate(rng)]));
    let mut words = vec![
        (LIFECYCLE, rng.below(5)),
        (SESSION_KIND, rng.below(4)),
        (0x4c_9878, rng.below(5).wrapping_sub(1)),
        (0x4c_9880, rng.next_u64() as u32),
        (0x4c_9884, rng.next_u64() as u32),
        (0x4c_9964, rng.below(2) | (rng.below(0x1_0000) << 16)),
        (0x4c_995c, rng.next_u64() as u32),
        (0x4c_9960, rng.next_u64() as u32),
        (0x47_6fd8, rng.next_u64() as u32),
        (0x4e_9ae8, UI),
        (UI + 0xc14, rng.below(4)),
        (0x4e_6948, if rng.below(4) == 0 { 0 } else { OPTIONS }),
        (OPTIONS + 0x184, rng.below(4)),
        (OPTIONS + 0x1120, rng.below(2)),
        (0x4c_f77c, if rng.below(4) == 0 { 0 } else { LOCALS }),
        (PLAYER_DATA, PLAYERS),
        (PLAYERS + 0x24, 0x21c),
        (PLAYERS + 0x44, ROWS),
        (0x4e_0300, UNITS),
        (UNITS + 0x44, UNIT_TABLE),
        (UNIT + 0x2e0, rng.below(200)),
        (GAME_TIME, TIME),
        (TIME + 4, (1.0f32 / 30.0).to_bits()),
        (TIME + 8, rng.below(400)),
        (DATUM + 0x2c, rng.below(2).wrapping_sub(1)),
        (DATUM + 0x30, rng.below(4).wrapping_sub(1)),
        (VARIANT + 0x44, if rng.below(2) == 0 { 7 } else { 2 }),
        (VARIANT + 0x48, rng.below(2)),
        (0x4e_034c, TAGS),
        (TAGS + 0x16c, rng.below(4)),
        (0x4e_3b44, TAGS + 0x200),
        (TAGS + 0x40c, TAGS + 0x500),
        (TAGS + 0x590, rng.below(4)),
        (TAGS + 0x594, TAGS + 0x600),
        (OBSERVER, rng.below(2)),
        (0x52_7330, rng.below(2)),
        (0x52_7334, rng.below(12)),
        (SESSION + 0x14, 1 + rng.below(2)),
        (SESSION + 0x40, rng.below(4)),
        (SESSION + 0x4c, rng.below(3).wrapping_sub(1)),
        (SESSION + 0x72d8, rng.below(4)),
        (SESSION + 0x741c, rng.below(2)),
        (SESSION + 0x10d0, rng.below(0x1_0000)),
        (BUFFER, rng.below(2)),
    ];
    for user in 0..4 {
        words.extend([
            (MUTES + 4 * user, rng.next_u64() as u32),
            (MUTED_BY + 4 * user, rng.next_u64() as u32),
            (MAIL + 4 * user, rng.below(4)),
            (HEADSET + 4 * user, 2 + rng.below(2)),
            (0x55_e4d0 + 4 * user, rng.below(2)),
            (TAGS + 0x208 + 16 * user, TAGS + 0x400),
            (TAGS + 0x604 + 8 * user, rng.below(3).wrapping_sub(1)),
            (0x52_710c + 4 * user, rng.next_u64() as u32),
            (0x52_714c + 4 * user, rng.next_u64() as u32),
        ]);
    }
    words.extend([
        (MAIL_DEVICE, rng.next_u64() as u32 & 0x0101_0101),
        (MAIL_ACTIVE, 0x0101_0101),
    ]);
    for slot in 0..4 {
        words.push((UNIT_TABLE + 8 + 12 * slot, UNIT));
        let local = LOCALS + 0x7c + 0x88 * slot;
        words.push((local, rng.below(3).wrapping_sub(1)));
    }
    for member in 0..16 {
        let at = SESSION + 0x10d4 + MEMBER * member;
        words.extend([
            (at + 0xc, rng.below(3)),
            (at + 0x14, rng.below(4)),
            (at + 0x124, rng.below(3).wrapping_sub(1)),
        ]);
        words.push((BUFFER + 0x148 + 4 * member, rng.below(200)));
    }
    for (at, value) in words {
        put(ram, at, value);
    }
}

/// Registers and two or three stack arguments for one port.
fn inputs(entry: u32, rng: &mut Rng, ram: &mut FlatMemory) -> (CpuAbi, [u32; 3]) {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: rng.below(4),
        ecx: rng.below(4),
        edx: rng.below(4),
        ebx: rng.below(4),
        esi: rng.below(4),
        edi: rng.below(4),
        ebp: 0x6666,
        eflags: 2 | (rng.below(2) << 10) | (rng.next_u64() as u32 & 0x8d5),
        eflags_defined: 0x8d5,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut args = [rng.below(4), rng.below(2), rng.below(2)];
    match entry {
        0x5_3290 => cpu.eax = rng.below(2) * 0x40,
        0x5_32e0 => args[0] = rng.below(2) * BUFFER,
        0x5_3850 => args[1] = rng.below(4),
        0x5_38e0 => args[1] = rng.below(3).wrapping_sub(1),
        // Retail reads the options without a null check.
        0x5_3d40 => put(ram, 0x4e_6948, OPTIONS),
        0x5_3db0 => {
            cpu.ecx = BUFFER;
            cpu.edx = [0, 0x10, 0x11, 0x80, NONE][rng.below(5) as usize];
            for (offset, tag) in [(0, b"RIFF"), (8, b"WAVE"), (0xc, b"fmt ")] {
                if rng.below(8) != 0 {
                    put(ram, BUFFER + offset, u32::from_le_bytes(*tag));
                }
            }
        }
        0x5_4df0 => cpu.ecx = [0, 1, 2, 3, 16, NONE, 0x1_0002][rng.below(7) as usize],
        0x5_4e60 => cpu.esi = rng.below(5).wrapping_sub(1),
        0x5_5060 | 0x5_6b70 => cpu.esi = BUFFER,
        0x5_6bd0 => cpu.eax = BUFFER,
        0x5_6dd0 => cpu.ecx = BUFFER,
        0x5_6f60 => args[0] = BUFFER,
        0x5_7c20 => cpu.ecx = BUFFER,
        _ => {}
    }
    (cpu, args)
}

#[test]
fn the_ports_are_ordered_apart_and_name_their_resumes() {
    for pair in PORTS.windows(2) {
        assert!(
            pair[0].entry + pair[0].len as u32 <= pair[1].entry,
            "{:#x}",
            pair[1].entry
        );
    }
    for port in PORTS {
        let body = port.entry..port.entry + port.len as u32;
        assert!(port.resumes.iter().all(|pc| body.contains(pc)), "{:#x}", port.entry);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_voice_state_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut ram = image.fixture_ram(ARENA..ARENA_END);
    let pristine = ram.bytes.clone();
    let regions: Vec<_> = PAGES
        .iter()
        .map(|&page| (page, PAGE))
        .chain([(ARENA, ARENA_END - ARENA)])
        .collect();
    let mut rng = Rng(0x5_3290);
    for port in PORTS {
        let entry = port.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );

        let mut mem = Guest::new();
        mem.map_zeroed(0x3_0000, 0x31_0000, Permissions::RX).unwrap();
        for &(start, len) in &regions {
            mem.map_zeroed(start, len, Permissions::RW).unwrap();
        }
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        let seed = Arc::new(AtomicU32::new(0));
        let calls = Arc::new(Mutex::new(Vec::<Call>::new()));
        for &target in port.calls {
            let (seed, calls) = (seed.clone(), calls.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut mem = ctx.memory();
                let stack = [mem.u32(cpu.esp + 4)?, mem.u32(cpu.esp + 8)?];
                let mut calls = calls.lock().unwrap();
                let index = calls.len();
                calls.push(record(target, cpu, stack));
                if let Some((at, value)) = answer(target, seed.load(Ordering::Relaxed), index, cpu) {
                    mem.set_u32(at, value)?;
                }
                mem.ret(cpu, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut resumed = BTreeSet::new();

        for round in 0..ROUNDS {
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
                assert!(expected_calls.len() < 10_000, "{tag}: no return");
                let mut oracle = lifted::cpu::to_interp(&state);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || port.calls.contains(&c.eip)
                })
                .unwrap();
                state = lifted::cpu::from_interp(&oracle);
                let target = state.eip;
                if target == HARNESS_EXIT {
                    break;
                }
                let stack = [
                    ram.read_u32(state.esp + 4).unwrap(),
                    ram.read_u32(state.esp + 8).unwrap(),
                ];
                let index = expected_calls.len();
                expected_calls.push(record(target, &state, stack));
                if let Some((at, value)) = answer(target, round, index, &mut state) {
                    put(&mut ram, at, value);
                }
                state.eip = ram.read_u32(state.esp).unwrap();
                state.esp += 4 + popped(target);
                if state.eip != HARNESS_EXIT {
                    resumed.insert(state.eip);
                }
            }

            let result = Runner { max_transfers: 20_000 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{tag}: {result:?}"
            );
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{tag}");
            assert_eq!(
                [cpu.eax, cpu.ecx, cpu.edx, cpu.ebx, cpu.esp, cpu.ebp, cpu.esi, cpu.edi],
                [
                    state.eax, state.ecx, state.edx, state.ebx, state.esp, state.ebp, state.esi, state.edi
                ],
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
        let want: BTreeSet<_> = port.resumes.iter().copied().collect();
        assert_eq!(resumed, want, "{entry:#x} resume coverage");
    }
}

/// An unmasked invalid operation stops at the COMISS that raises it.
#[test]
fn an_unmasked_age_comparison_reports_its_instruction() {
    let mut mem = Guest::new();
    for page in [0x45_d000, 0x4e_0000, 0x51_0000, ARENA] {
        mem.map_zeroed(page, PAGE, Permissions::RW).unwrap();
    }
    for (at, value) in [
        (0x45_dbc0, 1.0f32.to_bits()),
        (0x4e_0300, ARENA),
        (ARENA + 0x44, ARENA + 0x100),
        (ARENA + 0x108, ARENA + 0x200),
        (GAME_TIME, ARENA + 0x600),
        (ARENA + 0x604, f32::NAN.to_bits()),
        (ARENA + 0x72c, NONE),
    ] {
        mem.set_u32(at, value).unwrap();
    }
    let mut cpu = CpuAbi {
        eax: ARENA + 0x700,
        esp: ARENA + 0x800,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    let raw = alive_or_wounded(&mut cpu, &mut mem, 0x5_89f6).unwrap();
    let mut ctx = ExecCtx::new(Runtime::new(mem, Dispatch::default()), 1);
    let transfer = crate::callback_abi::finish_simd(&cpu, &mut ctx, raw);
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: 0x5_8a3c,
            saved_eip: 0x5_8a3c,
            exception: runtime::events::GuestException::SimdException,
            ..
        })
    ));
    assert_eq!((cpu.eip, cpu.esp, cpu.mxcsr), (0x5_8a3c, ARENA + 0x800, 0x1f01));
}
