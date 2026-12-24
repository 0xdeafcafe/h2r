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

/// The image's constants, globals and data array pointers.
const GLOBALS: u32 = 0x43_0000;
const GLOBALS_LEN: u32 = 0x13_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x62_0000;
/// Deep enough for the console command's frame.
const STACK_LEN: u32 = 0x3000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x2000;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];
/// The code the callees and resumes lie in.
const CODE: u32 = 0x02_0000;
const CODE_LEN: u32 = 0x32_0000;
/// The allocator the fixture's vtable names.
const ALLOCATE: u32 = 0x2a_0000;

const PLAYER_POOL: u32 = WORLD;
const OBJECT_POOL: u32 = WORLD + 0x80;
const PG: u32 = WORLD + 0x100;
const CONTROL_STATE: u32 = WORLD + 0x300;
const TIME_AT: u32 = WORLD + 0x600;
const DIRECTOR: u32 = WORLD + 0x700;
const ALLOCATOR: u32 = WORLD + 0x1400;
const VTABLE: u32 = WORLD + 0x1410;
const HEADERS: u32 = WORLD + 0x1500;
const TAG_TABLE: u32 = WORLD + 0x1600;
const SCENARIO: u32 = WORLD + 0x1700;
const PROFILE: u32 = WORLD + 0x1900;
const DEFS: u32 = WORLD + 0x1a00;
const VECTOR: u32 = WORLD + 0x1c00;
const VECTOR2: u32 = WORLD + 0x1c10;
const OUT: u32 = WORLD + 0x1c40;
const INTERACTION: u32 = WORLD + 0x1c80;
const ARGUMENT: u32 = WORLD + 0x1c90;
const ALLOCATION: u32 = WORLD + 0x1e00;
const OPTIONS_AT: u32 = WORLD + 0x2100;
const PLAYER_DATA: u32 = WORLD + 0x4000;
const BODIES: u32 = WORLD + 0x6000;
const ARENA: u32 = WORLD + 0x9000;

#[test]
fn methods_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(METHODS.len(), 32);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 3222);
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

// The look curve is the sim seat's `SimNative` body.
#[test]
fn the_look_curve_is_not_claimed() {
    let curve = guest_layout::points::PLAYER_LOOK_CURVE.base;
    assert!(entries().all(|entry| entry != curve));
}

#[test]
fn an_exhausted_walk_faults_at_its_cursor() {
    let fault = follow(&mut (0..0), 0x1234).unwrap_err();
    assert_eq!((fault.addr, fault.access), (0x1234, Access::Read));
}

#[test]
fn pending_x87_fault_precedes_an_unmapped_operand() {
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    cpu.x87.control &= !1;
    cpu.x87.status = 0x8081;
    let mut mem = Guest::new();
    let pc = 0x15_218a;
    let step = x87_esp(&mut cpu, &mut mem, pc, [0xd9, 0x44], 4);
    let mut ctx = ExecCtx::new(Runtime::new(mem, Dispatch::default()), 1);
    let transfer = finish(
        &mut cpu,
        &mut ctx,
        step.map(|_| TransferAbi::ret(HARNESS_EXIT)),
    )
    .unwrap();
    assert_eq!(cpu.eip, pc);
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: at,
            saved_eip,
            exception: runtime::events::GuestException::FpError { status: 0x8081 },
            ..
        }) if *at == pc && *saved_eip == pc
    ));
}

#[test]
fn faulting_player_count_increment_preserves_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RX).unwrap();
    let mut cpu = CpuAbi {
        eax: WORLD,
        eflags: 0xad7,
        ..Default::default()
    };
    let before = cpu;
    let fault = announce(&mut cpu, &mut mem).unwrap_err();
    assert_eq!((fault.addr, fault.access), (WORLD, Access::Write));
    assert_eq!(cpu, before);
}

#[test]
fn bitmap_fault_leaves_the_shifted_mask_in_the_retail_register() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(PLAYER_POOL + 0x38, 4).unwrap();
    mem.set_u32(PLAYER_POOL + 0x48, STACK).unwrap();
    let mut cpu = CpuAbi {
        eax: 3,
        ..CpuAbi::default()
    };
    let fault = next_player(&mut cpu, &mem, PLAYER_POOL, |c| &mut c.edi).unwrap_err();
    assert_eq!((fault.addr, cpu.edi, cpu.ecx), (STACK, 8, 0));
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

/// A datum handle below `count`, its salt ignored by every lookup.
fn handle(rng: &mut Rng, count: u32) -> u32 {
    (rng.below(3) << 16) | rng.below(count)
}

fn maybe(rng: &mut Rng, count: u32) -> u32 {
    if rng.below(4) == 0 {
        u32::MAX
    } else {
        handle(rng, count)
    }
}

/// A small float, so comparisons go both ways.
fn float(rng: &mut Rng) -> u32 {
    ((rng.below(17) as f32 - 8.0) * 0.125).to_bits()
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
    if target == ALLOCATE {
        return 4;
    }
    CALLEES.iter().find(|&&(t, _)| t == target).unwrap().1
}

/// A callee, the same on both sides: the bytes it writes, and its registers.
fn callee(target: u32, cpu: &mut CpuAbi, round: u32, call: usize) -> Writes {
    let choice = mix(round, call);
    let part = choice >> 8;
    let mut w = Writes::default();
    let either = |a: u32, b: u32| if choice % 3 == 0 { a } else { b };
    let eax = match target {
        ALLOCATE => either(0, ALLOCATION),
        0x0b_adc0 => either(0, BODIES + part % 8 * 0x400),
        0x0b_ae20 => either(0, BODIES),
        0x0c_be60 => either(part % 4, u32::MAX),
        0x0c_deb0 => either(0x1234_0000 | part & 0xffff, 0xffff),
        0x14_ef00 => either(u32::MAX, part % 4),
        0x14_f040 => {
            w.d(cpu.ebx, either(u32::MAX, part % 4));
            part
        }
        0x11_bed0 => {
            w.d(cpu.esi, part);
            w.d(cpu.esi + 4, either(0xffff, part % 4));
            part
        }
        0x16_b990 => either(u32::MAX, part % 4),
        0x33_14b0 => part % 2000,
        NORMALIZE => {
            let length = either(0, ((part % 3) as f32 * 0.5).to_bits());
            cpu.xmm[0] = u128::from(length).to_le_bytes();
            w.d(cpu.eax, part % 3 * 0x3f00_0000);
            part
        }
        0x0c_8880 => {
            let level = either(1.0f32.to_bits(), ((part % 9) as f32 * 0.5).to_bits());
            cpu.xmm[0] = u128::from(level).to_le_bytes();
            part
        }
        _ => either(part & !0xff, part | 1),
    };
    cpu.eax = eax;
    w
}

/// A world the methods walk, the same on both sides.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::default();
    for (at, value) in [
        (0x4e_0300, OBJECT_POOL),
        (0x4e_8c24, PLAYER_POOL),
        (0x4e_8c20, PG),
        (0x4e_d284, CONTROL_STATE),
        (0x4e_6948, OPTIONS_AT),
        (0x4e_3b44, TAG_TABLE),
        (0x4e_0350, SCENARIO),
        (0x4e_9ae8, DIRECTOR),
        (0x51_0c54, TIME_AT),
        (0x51_0c2c, ALLOCATOR),
        (0x4e_6080, ARENA),
        (0x46_87a8, VECTOR2),
        (ALLOCATOR, VTABLE),
        (VTABLE, ALLOCATE),
        (PLAYER_POOL + 0x24, 0x21c),
        (PLAYER_POOL + 0x44, PLAYER_DATA),
        (PLAYER_POOL + 0x48, PG + 0x1c0),
        (OBJECT_POOL + 0x44, HEADERS),
        (SCENARIO + 0x104, PROFILE),
    ] {
        w.d(at, value);
    }
    w.d(PLAYER_POOL + 0x38, rng.below(5));
    w.d(PG + 0x1c0, rng.below(16));
    w.d(0x4e_6084, rng.below(64) * 4);
    w.b(0x4e_d39c, pick(rng, [0, 0, 1]));
    w.b(0x4c_f770, rng.below(2));
    w.b(0x4c_f77b, rng.below(2));
    w.d(0x4c_f77c, rng.next_u64() as u32);
    w.d(0x55_e738, rng.below(2000));
    w.d(0x54_e854, float(rng));
    for i in 0..4 {
        w.d(0x55_e4d0 + i * 4, rng.below(2));
        w.d(PG + 0xc + i * 4, maybe(rng, 4));
        w.d(DIRECTOR + 0x2c + i * 4, maybe(rng, 8));
        let control = CONTROL_STATE + i * 0x94;
        w.d(control + 0x14, maybe(rng, 8));
        w.h(control + 0x42, rng.below(0x1_0000));
        w.d(control + 0x74, float(rng));
        w.d(control + 0x78, float(rng));
    }
    w.d(DIRECTOR + 0xc14, rng.below(4));
    w.h(TIME_AT + 2, pick(rng, [15, 30, 60]));
    w.d(OPTIONS_AT + 8, rng.below(4));
    w.b(OPTIONS_AT + 0xc, pick(rng, [0, 1, 4]));
    w.d(SCENARIO + 0x100, pick(rng, [0, 1]));
    w.h(PROFILE + 0x2c, rng.below(3));
    // Names from two letters, so a profile sometimes matches.
    let name = |w: &mut Writes, rng: &mut Rng, at: u32| {
        let odd = rng.below(12);
        for i in 0..12 {
            w.b(at + i, if i == odd { 1 + rng.below(2) } else { 1 });
        }
    };
    for i in 0..16 {
        name(&mut w, rng, OPTIONS_AT + 0x2dc + i * 0xe4 + 0xe);
    }
    for i in 0..4 {
        let player = PLAYER_DATA + i * 0x21c;
        w.h(player, rng.next_u64() as u32);
        w.b(player + 2, pick(rng, [0, 8]));
        name(&mut w, rng, player + 4);
        // The player's controller, which indexes the globals unmasked.
        w.d(player + 0x24, pick(rng, [u32::MAX, 0, 1, 2, 3]));
        w.h(player + 0x28, pick(rng, [0xffff, 0, 1]));
        w.d(player + 0x2c, maybe(rng, 8));
        for slot in 0..4 {
            w.h(player + 0x198 + slot * 2, pick(rng, [0, 0, 1, 0xffff]));
        }
    }
    for i in 0..8 {
        let body = BODIES + i * 0x400;
        w.b(HEADERS + i * 12 + 3, rng.below(3));
        w.d(HEADERS + i * 12 + 8, body);
        w.d(body, handle(rng, 4));
        w.d(body + 0x14, pick(rng, [u32::MAX, u32::MAX, 1]));
        w.d(body + 0xd4, maybe(rng, 8));
        w.b(body + 0x10a, rng.below(16));
        w.d(body + 0x134, rng.below(16));
        w.d(body + 0x13c, maybe(rng, 4));
        w.b(body + 0x212, pick(rng, [0xff, 0, 1, 2, 3]));
        w.b(body + 0x213, pick(rng, [0xff, 0, 1, 2, 3]));
        for seat in 0..4 {
            w.d(body + 0x218 + seat * 4, maybe(rng, 8));
        }
        w.b(body + 0x3dc, rng.below(3));
    }
    for i in 0..4 {
        let def = DEFS + i * 0x100;
        w.d(TAG_TABLE + i * 16 + 8, def);
        w.d(def + 0xcc, float(rng));
    }
    for i in 0..3 {
        w.d(VECTOR + i * 4, float(rng));
        w.d(VECTOR2 + i * 4, float(rng));
    }
    w.h(INTERACTION, pick(rng, [8, 8, 1]));
    w.d(INTERACTION + 4, handle(rng, 8));
    w.b(ARGUMENT + 1, pick(rng, [0, 0, 1]));
    w
}

/// The registers and stack arguments each method takes.
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi) -> [u32; 4] {
    let player = handle(rng, 4);
    cpu.eax = player;
    let mut args = [0; 4];
    for arg in &mut args {
        *arg = rng.next_u64() as u32;
    }
    match entry {
        0x14_b660 => args[0] = pick(rng, [0, 8, 8, 0x7f7f_7f7f]),
        0x14_bc00 => cpu.ebx = ARGUMENT,
        0x14_ddc0 | 0x14_de70 | 0x18_7a40 => cpu.ecx = pick(rng, [u32::MAX, 0, 1, 2, 3]),
        0x14_deb0 => args[0] = OUT,
        0x14_f270 => (args[0], args[1]) = (player, pick(rng, [u32::MAX, 0, 1, 2, 3])),
        0x15_02e0 => {
            cpu.eax = VECTOR;
            cpu.edi = pick(rng, [VECTOR, VECTOR2]);
            cpu.esi = OUT;
        }
        0x15_18f0 => cpu.eax = INTERACTION,
        0x15_1b80 => cpu.ecx = rng.next_u64() as u32 & pick(rng, [0xff, 0xffff_ff00]),
        0x15_1c10 => cpu.ecx = INTERACTION,
        0x15_2000 => cpu.esi = 0x7777_0000 | rng.below(4),
        0x15_2140 => cpu.ecx = player,
        0x15_2240 | 0x15_22b0 => args[0] = pick(rng, [0, 0, 1, 0x1_0000]),
        0x15_37a0 => args[0] = VECTOR,
        0x18_7130 | 0x18_7420 => cpu.eax = rng.below(4),
        0x18_74b0 => {
            cpu.eax = VECTOR;
            cpu.ecx = rng.below(4);
        }
        _ => {}
    }
    args
}

// Every register, flag, x87, SSE and byte against the lifted original at
// each call, tail jump and return.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn reverse_weapon_copy_matches_retail_at_the_call() {
    // With DF set the copy overwrites saved registers. Compare the call
    // boundary before the callee can return through the damaged frame.
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    let pool = [
        (PLAYERS, PLAYER_POOL),
        (PLAYER_POOL + 0x38, 1),
        (PLAYER_POOL + 0x48, PG),
        (PG, 1),
        (PLAYER_POOL + 0x44, PLAYER_DATA),
        (PLAYER_POOL + 0x24, PLAYER_SIZE),
        (PLAYER_DATA, 1),
    ];
    let profile = (0..36).map(|i| (PLAYER_DATA + 0xd4 - 4 * i, 0x1234_0000 + i));
    for (at, word) in pool.into_iter().chain(profile) {
        mem.set_u32(at, word).unwrap();
        assert!(ram.load(at, &word.to_le_bytes()));
    }
    let mut cpu = CpuAbi {
        eip: 0x15_23c0,
        esp: SP,
        eflags: 0x402,
        ..Default::default()
    };
    let mut oracle = lifted::cpu::to_interp(&cpu);
    let expected = lifted::code::segment(&mut code, &mut oracle, &mut ram, 2000).unwrap();
    assert_eq!(expected, TransferAbi::call(0x14_be90, 0x15_244a));
    let actual = store_persistent_weapons(cpu.eip, &mut cpu, &mut mem).unwrap();
    assert_eq!(actual, expected);
    cpu.eip = actual.target_pc;
    assert_eq!(cpu, lifted::cpu::from_interp(&oracle));
    crate::callback_abi::assert_memory(&mem, STACK, &ram.bytes[STACK as usize..], "reverse MOVSD");
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x14_b580);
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
        for target in targets()
            .chain([ALLOCATE])
            .filter(|&target| target != entry)
        {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut at_entry = *cpu;
                at_entry.eip = target;
                let call = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(at_entry);
                    calls.len()
                };
                let writes = callee(target, cpu, seed.load(Ordering::Relaxed), call);
                let mut memory = ctx.memory();
                for (at, bytes) in writes.0 {
                    for (i, byte) in bytes.into_iter().enumerate() {
                        memory.set_u8(at + i as u32, byte)?;
                    }
                }
                memory.ret(cpu, pop_bytes(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut returned = BTreeSet::new();

        for round in 0..1024 {
            for (start, len) in REGIONS {
                let pages = start as usize..(start + len) as usize;
                ram.bytes[pages.clone()].copy_from_slice(&pristine[pages]);
            }
            calls.lock().unwrap().clear();
            seed.store(round, Ordering::Relaxed);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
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
            let args = arguments(entry, &mut rng, &mut cpu);
            // These three pickup paths dereference the player's unit without
            // a NONE check. Other methods exercise absent units as well.
            if matches!(entry, 0x15_2000 | 0x15_2240 | 0x15_22b0) {
                let player = PLAYER_DATA + (cpu.eax & 0xffff) * PLAYER_SIZE;
                words.d(player + 0x2c, handle(&mut rng, 8));
            }
            if round % 2 != 0 && matches!(entry, 0x14_b580 | 0x15_29a0) {
                cpu.eflags |= 0x400;
                if entry == 0x14_b580 {
                    // Leave room for all 76 backwards STOSD writes.
                    words.d(PLAYER_GLOBALS, WORLD + 0x3000);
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
            let mut segments = 0;
            loop {
                segments += 1;
                assert!(segments <= 256, "{entry:#x} round {round}: runaway");
                let mut oracle = lifted::cpu::to_interp(&state);
                // To the next call or return; `0x14bf80` leaves by a jump to
                // its tail.
                let mut transfer = None;
                for _ in 0..100_000 {
                    let flow = lifted::code::step(&mut code, &mut oracle, &mut ram)
                        .unwrap_or_else(|e| panic!("{entry:#x} round {round}: {e:?}"));
                    transfer = match flow {
                        ir::interp::Flow::Return { target } => Some(TransferAbi::ret(target)),
                        ir::interp::Flow::Call {
                            target,
                            continuation,
                        } => Some(TransferAbi::call(target, continuation)),
                        _ if oracle.eip == JOINED_TAIL => Some(TransferAbi::jump(JOINED_TAIL)),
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
                    if target == HARNESS_EXIT {
                        break;
                    }
                    // A method that called itself returns into itself.
                    continue;
                }
                // A jump leaves the caller's return address in place.
                let resume = ram.read_u32(state.esp).unwrap();
                if transfer != TransferAbi::jump(target) {
                    assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                    returned.insert(resume);
                }
                state.eip = target;
                if target == entry {
                    continue;
                }
                expected.push(state);
                let writes = callee(target, &mut state, round, expected.len());
                for (at, bytes) in writes.0 {
                    assert!(ram.load(at, &bytes), "{at:#x}");
                }
                state.esp += 4 + pop_bytes(target);
                state.eip = resume;
                if resume == HARNESS_EXIT {
                    break;
                }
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
