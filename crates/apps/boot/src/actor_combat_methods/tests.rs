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
const GLOBALS: u32 = 0x41_0000;
const GLOBALS_LEN: u32 = 0x11_0000;
const WORLD: u32 = 0x60_0000;
const WORLD_LEN: u32 = 0x1_0000;
const STACK: u32 = 0x62_0000;
const STACK_LEN: u32 = 0x1000;
const SIZE: u32 = STACK + STACK_LEN;
const SP: u32 = STACK + 0x800;
const REGIONS: [(u32, u32); 3] = [
    (GLOBALS, GLOBALS_LEN),
    (WORLD, WORLD_LEN),
    (STACK, STACK_LEN),
];
/// The code the callees and resumes lie in.
const CODE: u32 = 0x02_0000;
const CODE_LEN: u32 = 0x25_0000;

const ACTOR_POOL: u32 = WORLD;
const OBJECT_POOL: u32 = WORLD + 0x80;
const TARGET_POOL: u32 = WORLD + 0x100;
const PROP_POOL: u32 = WORLD + 0x180;
const PLAYER_POOL: u32 = WORLD + 0x200;
const CLUMP_POOL: u32 = WORLD + 0x280;
const TIME_AT: u32 = WORLD + 0x300;
const SEED_AT: u32 = WORLD + 0x320;
const OPTIONS_AT: u32 = WORLD + 0x400;
const BSP_AT: u32 = WORLD + 0x600;
const ALLEGIANCES_AT: u32 = WORLD + 0x800;
const UP_AT: u32 = WORLD + 0x900;
const HEADERS: u32 = WORLD + 0xa00;
const TAG_TABLE: u32 = WORLD + 0xb00;
const VECTOR: u32 = WORLD + 0xc00;
const OUT: u32 = WORLD + 0xd00;
const OUT2: u32 = WORLD + 0xd80;
const THROW: u32 = WORLD + 0xe00;
const RANGE: u32 = WORLD + 0xe80;
const SPEED: u32 = WORLD + 0xf00;
const PLAYERS: u32 = WORLD + 0x1000;
const PLAYER_BITS: u32 = WORLD + 0x1100;
const CLUMP_DATA: u32 = WORLD + 0x1200;
const TARGET_DATA: u32 = WORLD + 0x1300;
const PROP_DATA: u32 = WORLD + 0x1400;
const BSP_ENTRIES: u32 = WORLD + 0x1800;
const BARRELS: u32 = WORLD + 0x1900;
const MARKERS: u32 = WORLD + 0x1d00;
const PROP_RESULTS: u32 = WORLD + 0x1e00;
const KINDS: u32 = WORLD + 0x2200;
const WEAPONS: u32 = WORLD + 0x2300;
const INFOS: u32 = WORLD + 0x2400;
const PATTERN_HEADS: u32 = WORLD + 0x2600;
const PATTERNS: u32 = WORLD + 0x2700;
const DEFS: u32 = WORLD + 0x2800;
const ACTOR_DATA: u32 = WORLD + 0x5000;
const BODIES: u32 = WORLD + 0x8000;

#[test]
fn methods_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(METHODS.len(), 18);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 6035);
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

fn real(value: f32) -> u32 {
    value.to_bits()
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
    fn vector(&mut self, at: u32, seed: u32) {
        for i in 0..3 {
            let value = ((mix(seed, i as usize) % 17) as f32 - 8.0) * 0.125;
            self.d(at + 4 * i, value.to_bits());
        }
    }
}

/// A callee, the same on both sides: the bytes it writes, and its registers.
fn callee(
    target: u32,
    cpu: &mut CpuAbi,
    round: u32,
    call: usize,
    load: impl Fn(u32) -> u32,
) -> Writes {
    let choice = mix(round, call);
    let seed = choice.rotate_left(7);
    let part = choice >> 8;
    let found = (choice >> 9) & 1;
    let stacked = |at: u32| (STACK..SIZE - 16).contains(&at);
    let esp = cpu.esp;
    let arg = |n: u32| load(esp + 4 * n);
    let either = |value: u32| if choice % 3 == 0 { 0 } else { value };
    let mut w = Writes::default();
    let mut xmm0 = None;
    let eax = match target {
        UNIT_WEAPON if choice % 4 == 0 => u32::MAX,
        UNIT_WEAPON => part % 8,
        // Retail dereferences this one without testing it.
        PROP_GET => PROP_RESULTS + part % 4 * 0x100,
        TARGET_OF => either(KINDS + part % 8 * 4),
        WEAPON_DATUM => either(WEAPONS + part % 4 * 0x40),
        0x1e_5280 => either(INFOS + part % 4 * 0x80),
        0x1e_5300 => either(PATTERN_HEADS + part % 4 * 0x20),
        0x1e_47d0 if choice % 3 == 0 || call > 6 => 0,
        0x1e_47d0 => ACTOR_DATA + part % 4 * 0x888,
        _ => {
            match target {
                OBJECT_MARKERS => w.vector(cpu.ebx + 0x60, seed),
                HEAD_POSITION => w.vector(cpu.eax, seed),
                GUN_POSITION => w.vector(cpu.ecx, seed),
                0x0b_9dd0 => w.vector(cpu.esi, seed),
                0x21_04b0 => w.vector(cpu.edi, seed),
                0x21_0850 => w.vector(cpu.eax, seed),
                NORMALIZE => xmm0 = Some([0.0, 0.5, 1.0][(part % 3) as usize]),
                0x11_ce20 => xmm0 = Some([-1.0, 0.25, 0.875, 1.0][(part % 4) as usize]),
                0x02_b400 => xmm0 = Some([-1.0, 0.0, 0.5, 1.0][(part % 4) as usize]),
                0x1e_96a0 | FLIGHT_TIME => xmm0 = Some([0.5, 1.0, 1.5][(part % 3) as usize]),
                // The range, left on the x87 stack: fldz, fld1, fldpi or fldl2t.
                0x03_ea30 => {
                    let op = [0xee, 0xe8, 0xeb, 0xe9][(part % 4) as usize];
                    x87(cpu, &mut Guest::new(), 0, &[0xd9, op], None).unwrap();
                }
                COLLATERAL if stacked(arg(2)) => w.h(arg(2), part % 6),
                COLLISION_TEST => {
                    let result = arg(6);
                    for i in 1..5 {
                        w.d(
                            result + 4 * i,
                            real((mix(seed, i as usize) % 9) as f32 * 0.125),
                        );
                    }
                }
                TRAJECTORY => {
                    // The velocity, argument 7, is a vector. Every other output
                    // is one float, some in a caller's own argument slot.
                    for n in 1..11 {
                        let (at, seed) = (arg(n), seed.wrapping_add(n));
                        if stacked(at) && n == 7 {
                            w.vector(at, seed);
                        } else if stacked(at) {
                            w.d(at, real(((mix(seed, 0) % 17) as f32 - 8.0) * 0.125));
                        }
                    }
                    w.b(arg(11), (choice >> 11) & 1);
                }
                _ => {}
            }
            // The answer in AL, or the marker count in AX.
            if target == OBJECT_MARKERS {
                choice & !0xffff | found
            } else {
                choice & !0xff | found
            }
        }
    };
    cpu.eax = eax;
    if let Some(value) = xmm0 {
        cpu.xmm[0] = u128::from(f32::to_bits(value)).to_le_bytes();
    }
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    w
}

fn pop_bytes(target: u32) -> u32 {
    CALLEES
        .iter()
        .find(|&&(callee, _)| callee == target)
        .unwrap()
        .1
}

/// Followable data for every method's walk.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::default();
    for (global, value) in [
        (ACTORS, ACTOR_POOL),
        (OBJECTS, OBJECT_POOL),
        (TAGS, TAG_TABLE),
        (TARGETS, TARGET_POOL),
        (PROPS, PROP_POOL),
        (UNITS, PLAYER_POOL),
        (CLUMPS, CLUMP_POOL),
        (TIME, TIME_AT),
        (RANDOM_SEED, SEED_AT),
        (OPTIONS, OPTIONS_AT),
        (BSP, BSP_AT),
        (ALLEGIANCES, ALLEGIANCES_AT),
        (UP, UP_AT),
    ] {
        w.d(global, value);
    }
    for (pool, data) in [
        (ACTOR_POOL, ACTOR_DATA),
        (OBJECT_POOL, HEADERS),
        (TARGET_POOL, TARGET_DATA),
        (PROP_POOL, PROP_DATA),
        (PLAYER_POOL, PLAYERS),
        (CLUMP_POOL, CLUMP_DATA),
    ] {
        w.d(pool + 0x44, data);
    }
    w.d(PLAYER_POOL + 0x24, 0x40);
    w.d(PLAYER_POOL + 0x38, rng.below(5));
    w.d(PLAYER_POOL + 0x48, PLAYER_BITS);
    w.d(PLAYER_BITS, rng.below(16));
    w.h(TIME_AT + 2, pick(rng, [30, 60]));
    w.d(TIME_AT + 4, real(1.0 / 30.0));
    w.d(SEED_AT, rng.next_u64() as u32);
    w.d(OPTIONS_AT + 8, rng.below(4));
    w.h(OPTIONS_AT + 0x132, rng.below(4));
    w.d(BSP_AT + 0x100, pick(rng, [0, 1, 1, 1]));
    w.d(BSP_AT + 0x104, BSP_ENTRIES);
    w.vector(UP_AT, rng.next_u64() as u32);
    w.vector(VECTOR, rng.next_u64() as u32);
    w.vector(THROW, rng.next_u64() as u32);
    w.h(THROW + 0xc, pick(rng, [0xffff, 0, 1]));
    w.d(RANGE + 0x48, float(rng));
    w.d(RANGE + 0x4c, float(rng));
    w.d(SPEED, float(rng));

    for i in 0..4 {
        w.d(BSP_ENTRIES + i * 0x2c + 0x28, maybe(rng, 4));
        w.h(CLUMP_DATA + i * 0x34 + 0x14, pick(rng, [0, 1, 4, 0x7fff]));
        let player = PLAYERS + i * 0x40;
        w.d(player + 0x2c, maybe(rng, 8));
        let target = TARGET_DATA + i * 0x3c;
        w.d(target + 8, handle(rng, 4));
        w.d(target + 0x20, handle(rng, 8));
        w.h(target + 0x24, rng.below(5));
        let prop = PROP_DATA + i * 0xc4;
        w.b(prop + 0x23, pick(rng, [0, 1, 1]));
        w.b(prop + 0x25, pick(rng, [0, 0, 1]));
        let result = PROP_RESULTS + i * 0x100;
        w.vector(result + 0x10, rng.next_u64() as u32);
        w.d(result + 0x20, handle(rng, 8));
        w.d(result + 0x3c, pick(rng, [u32::MAX, u32::MAX, 1]));
        w.h(result + 0x54, rng.below(8));
        w.b(result + 0x5e, pick(rng, [0, 0, 1]));
        let weapon = WEAPONS + i * 0x40;
        w.h(weapon + 4, rng.below(4));
        w.d(weapon + 0xc, float(rng));
        w.d(weapon + 0x14, float(rng));
        w.d(weapon + 0x18, pick(rng, [0, real(0.5)]));
        w.d(weapon + 0x1c, pick(rng, [real(2.0), real(8.0)]));
        w.d(weapon + 0x20, float(rng));
        let info = INFOS + i * 0x80;
        w.d(info + 0x20, pick(rng, [real(0.5), real(8.0), real(8.0)]));
        for offset in [0x38, 0x3c, 0x40, 0x44] {
            w.d(
                info + offset,
                pick(rng, [0, real(0.5), real(2.0), real(4.0)]),
            );
        }
        let head = PATTERN_HEADS + i * 0x20;
        w.d(head + 8, pick(rng, [u32::MAX, 0, 1, 2, 3]));
        w.d(head + 0xc, PATTERNS);
        w.d(BARRELS + i * 0xec + 0x90, maybe(rng, 8));
        let marker = MARKERS + i * 0x1c;
        w.d(marker, 1 + rng.below(3));
        w.d(marker + 8, float(rng));
        w.h(marker + 0xc, pick(rng, [0xffff, 0, 1, 3, 5]));
    }
    for i in 0..8 {
        w.h(KINDS + i * 4, i + rng.below(2));
    }
    for i in 0..32 {
        w.d(PATTERNS + i * 4, float(rng));
    }
    for i in 0..8 {
        let def = DEFS + i * 0x400;
        w.d(TAG_TABLE + i * 16 + 8, def);
        w.d(def + 0x38, pick(rng, [u32::MAX, 4, 5, 6]));
        w.d(def + 0x68, rng.below(4));
        w.d(def + 0x6c, MARKERS);
        w.d(def + 0xbc, rng.below(4));
        w.d(def + 0x164, pick(rng, [0, real(0.5), real(-0.5)]));
        w.d(def + 0x2d0, rng.below(4));
        w.d(def + 0x2d4, BARRELS);

        let body = BODIES + i * 0x400;
        w.d(HEADERS + i * 12 + 8, body);
        w.d(body, handle(rng, 4));
        w.vector(body + 0x30, rng.next_u64() as u32);
        w.b(body + 0xaa, rng.below(3));
        w.h(body + 0x120, rng.below(5) * 8);
        w.h(body + 0x122, 0x180);
        w.d(body + 0x13c, pick(rng, [u32::MAX, u32::MAX, 1]));
        for region in 0..6 {
            w.b(body + 0x182 + region * 8, pick(rng, [0, 1, 0xff]));
        }
        w.b(body + 0x212, pick(rng, [0xff, 0, 1, 2, 3]));
        for seat in 0..4 {
            w.d(body + 0x218 + seat * 4, maybe(rng, 8));
        }
    }
    for i in 0..4 {
        let actor = ACTOR_DATA + i * 0x888;
        w.d(actor + 0x18, handle(rng, 8));
        w.d(actor + 0x1c, maybe(rng, 4));
        w.h(actor + 0x24, pick(rng, [0, 1, 2, 3, 0x10, 0x8000, 0xffff]));
        w.vector(actor + 0x22c, rng.next_u64() as u32);
        w.vector(actor + 0x238, rng.next_u64() as u32);
        w.b(actor + 0x268, rng.below(2));
        w.d(actor + 0x26c, maybe(rng, 8));
        w.d(actor + 0x274, maybe(rng, 8));
        w.d(actor + 0x290, float(rng));
        w.d(actor + 0x294, float(rng));
        w.d(actor + 0x338, pick(rng, [u32::MAX, 0, 1, 2, 3]));
        w.d(actor + 0x33c, rng.below(4));
        w.b(actor + 0x340, pick(rng, [0, 1, 1]));
        w.d(actor + 0x350, pick(rng, [0, 30, 300, 3000]));
        w.b(actor + 0x48b, pick(rng, [0, 0, 1]));
        w.h(actor + 0x6fe, rng.below(4));
        w.h(actor + 0x706, pick(rng, [0, 30, 100, 0xffff]));
        w.h(actor + 0x720, rng.below(10));
        w.h(actor + 0x722, rng.below(3));
        w.d(actor + 0x724, handle(rng, 4));
        w.b(actor + 0x7c6, rng.below(2));
        w.d(actor + 0x7e4, rng.next_u64() as u32);
    }
    w
}

/// The registers and stack arguments each method takes.
fn arguments(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi) -> [u32; 10] {
    let actor = handle(rng, 4);
    cpu.eax = actor;
    let mut args = [0; 10];
    for arg in &mut args {
        *arg = rng.next_u64() as u32;
    }
    match entry {
        0x1f_c710 => cpu.ecx = OUT,
        0x1f_dbf0 => args[0] = rng.below(5),
        0x1f_dce0 => {
            cpu.edi = actor;
            args[0] = pick(rng, [0, 3, 3, 3]);
        }
        0x1f_e1e0 => {
            cpu.eax = OUT;
            cpu.xmm[1] = u128::from(float(rng)).to_le_bytes();
        }
        0x1f_e410 => {
            cpu.esi = VECTOR;
            args[0] = float(rng);
        }
        0x1f_ee20 => cpu.ecx = pick(rng, [0, RANGE, RANGE, RANGE]),
        0x1f_ef40 => {
            cpu.ebx = actor;
            args[0] = THROW;
        }
        0x1f_f010 => (args[0], args[1]) = (actor, VECTOR),
        0x1f_f200 => {
            cpu.ecx = VECTOR;
            args[0] = rng.below(4);
            args[2] = float(rng);
            // With no speed to read, there is nowhere to scale it into.
            args[6] = pick(rng, [0, SPEED, SPEED, SPEED]);
            args[7] = if args[6] == 0 { 0 } else { pick(rng, [0, OUT]) };
            args[8] = pick(rng, [0, OUT2]);
        }
        0x1f_f6c0 => {
            cpu.eax = maybe(rng, 4);
            cpu.ecx = actor;
            (args[0], args[1]) = (VECTOR, OUT);
        }
        0x1f_f7d0 => {
            (args[0], args[1]) = (VECTOR, pick(rng, [0, OUT]));
            cpu.xmm[1] = u128::from(real(rng.below(9) as f32 * 0.5)).to_le_bytes();
            cpu.xmm[2] = u128::from(real(rng.below(9) as f32 * 0.5)).to_le_bytes();
        }
        0x1f_fa30 => {
            cpu.ebx = actor;
            args[0] = THROW;
        }
        0x1f_fbd0 => {
            args = [VECTOR; 10];
            args[0] = handle(rng, 8);
            args[1] = pick(rng, [0, 0, 1, 2, 0xffff]);
        }
        0x1f_fe00 => (args[0], args[1]) = (actor, handle(rng, 8)),
        0x20_0110 => {
            cpu.ecx = rng.below(4);
            (args[0], args[1]) = (pick(rng, [0, OUT]), pick(rng, [0, OUT2]));
        }
        _ => {}
    }
    args
}

// Every register, flag, x87, SSE and byte against the lifted original at
// each call, tail jump and return.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut rng = Rng(0x1f_c710);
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
                let mut memory = ctx.memory();
                let writes = callee(target, cpu, seed.load(Ordering::Relaxed), call, |at| {
                    memory.u32(at).unwrap()
                });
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
                // To the next call or return; `0x1fc710` can also leave by a
                // jump to the unit's head position.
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
                        _ if oracle.eip == HEAD_POSITION => Some(TransferAbi::jump(HEAD_POSITION)),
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
                // A jump leaves the caller's return address in place.
                let resume = ram.read_u32(state.esp).unwrap();
                if transfer != TransferAbi::jump(target) {
                    assert_eq!(transfer, TransferAbi::call(target, resume), "{entry:#x}");
                    returned.insert(resume);
                }
                state.eip = target;
                expected.push(state);
                let writes = callee(target, &mut state, round, expected.len(), |at| {
                    ram.read_u32(at).unwrap()
                });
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
