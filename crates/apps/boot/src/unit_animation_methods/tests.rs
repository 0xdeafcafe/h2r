use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 34);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 4550);
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x1000;
const TAG_TABLE: u32 = WORLD + 0x2000;
const GLOBALS_BLOCK: u32 = WORLD + 0x3000;
const PLAYER_BLOCK: u32 = WORLD + 0x3400;
const OPTIONS_BLOCK: u32 = WORLD + 0x3800;
const SEAT_BLOCKS: u32 = WORLD + 0x4000;
const WEAPON_LISTS: u32 = WORLD + 0x5000;
const BODIES: u32 = WORLD + 0x1_0000;
const DEFS: u32 = WORLD + 0x2_0000;
const SCRATCH: u32 = WORLD + 0x4_0000;
const SP: u32 = WORLD + 0x8_0800;
const OBJECT_COUNT: u32 = 4;
const UNITS: [u32; 3] = [0xe000_0000, 0xe000_0001, 0xe000_0002];

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.next() as usize % from.len()]
    }
}

struct World(Vec<u8>);

impl World {
    fn put(&mut self, at: u32, bytes: &[u8]) {
        let at = (at - WORLD) as usize;
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn word(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }

    fn half(&mut self, at: u32, v: u32) {
        self.put(at, &(v as u16).to_le_bytes());
    }

    fn byte(&mut self, at: u32, v: u32) {
        self.put(at, &[v as u8]);
    }

    fn new(r: &mut Random) -> Self {
        let mut w = World(vec![0; (SIZE - WORLD) as usize]);
        // Distinct words under the stack and in the out buffers show a stray
        // or missing write.
        for at in (SP - 0x400..SP + 0x40)
            .chain(SCRATCH..SCRATCH + 0x100)
            .step_by(4)
        {
            w.word(at, at.wrapping_mul(0x9e37_79b9));
        }
        w.word(TABLE + 0x44, HEADERS);
        w.word(GLOBALS_BLOCK + 0x134, PLAYER_BLOCK);
        w.word(PLAYER_BLOCK + 0xb8, r.pick(&[0, 1, 3]));
        w.byte(OPTIONS_BLOCK + 0xc, r.pick(&[4, 4, 4, 1]));
        w.word(OPTIONS_BLOCK + 8, r.pick(&[1, 2]));
        for i in 0..4 {
            let seat = SEAT_BLOCKS + i * 0xb0;
            w.word(seat, r.next());
            w.word(seat + 0xc, r.next());
            w.half(seat + 0x3e, r.pick(&[NONE, 3]));
            w.word(WEAPON_LISTS + i * 8 + 4, r.pick(&[NONE, 7]));
        }
        for i in 0..OBJECT_COUNT {
            let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x1000);
            w.word(HEADERS + i * 12 + 8, body);
            w.word(TAG_TABLE + i * 16 + 8, def);
            w.word(body, 0xf000_0000 | i);
            // Links go up, so no chain cycles.
            for off in [0x0c, 0x10, 0x14] {
                let above = if i + 1 < OBJECT_COUNT {
                    r.pick(&[NONE, 0xe000_0000 | (i + 1)])
                } else {
                    NONE
                };
                w.word(body + off, above);
            }
            w.byte(body + 0xaa, r.pick(&[0, 1, 2]));
            w.word(body + 0xd4, r.pick(&[NONE, 9]));
            w.byte(body + 0x10a, r.next());
            w.half(body + 0x12a, 0x400);
            w.word(body + 0x130, r.pick(&[NONE, 5]));
            w.byte(body + 0x134, r.next());
            w.byte(body + 0x136, r.next());
            w.word(body + 0x13c, r.pick(&[NONE, 5]));
            w.half(body + 0x1fc, r.pick(&[NONE, 0, 1]));
            for off in [0x212, 0x213] {
                w.byte(body + off, r.pick(&[NONE, 0, 1, 2, 3]));
            }
            for n in 0..4 {
                let held = r.pick(&[NONE, 0xe000_0000, 0xe000_0001, 0xe000_0002]);
                w.word(body + 0x218 + n * 4, held);
            }
            w.byte(body + 0x20c, r.pick(&[0, 1, 2, 3]));
            w.word(body + 0x238, r.pick(&[NONE, 0xe000_0002]));
            w.word(body + 0x2a0, r.pick(&[NONE, 0xe000_0001]));
            w.half(body + 0x2a4, r.pick(&[0, 1]));
            w.word(body + 0x2a8, r.pick(&[NONE, 5]));
            w.word(body + 0x2ac, r.pick(&[NONE, 5]));
            w.half(body + 0x33e, 0x600);
            // The record at `+12a`.
            let seat = body + 0x400;
            w.word(seat, r.pick(&[NONE, 1]));
            w.half(seat + 6, r.pick(&[NONE, 1]));
            w.word(seat + 0x68, r.pick(&[NONE, 1]));
            for off in [0x70, 0x74, 0x78, 0x7c] {
                w.word(seat + off, r.pick(&[NONE, 1, 2]));
            }
            // The record at `+33e`.
            let channels = body + 0x600;
            for at in (channels..channels + 0x180).step_by(4) {
                w.word(at, r.next());
            }
            w.byte(channels + 0x89, r.pick(&[0, 1]));
            w.byte(channels + 0x8b, r.pick(&[0, 1, 2, 3]));
            let state = channels + 0x9c;
            if r.next() & 1 != 0 {
                w.word(state, NONE);
            }
            w.half(state + 6, r.pick(&[NONE, 1]));
            w.word(channels + 0xa4, r.pick(&[1, 2, 3]));
            w.word(channels + 0xc4, r.pick(&[1, 2, 3]));

            w.word(def + 0x38, r.pick(&[NONE, 1]));
            w.word(def + 0xbc, r.next());
            w.byte(def + 0x12e, r.next());
            w.word(def + 0x158, r.next());
            w.word(def + 0x15c, r.next());
            w.word(def + 0x160, r.pick(&[NONE, 0, 5]));
            w.word(def + 0x1c0, r.pick(&[0, 1, 3]));
            w.word(def + 0x1c4, WEAPON_LISTS);
            w.word(def + 0x1cc, SEAT_BLOCKS);
            w.half(def + 0x1fe, r.pick(&[0, 1, NONE]));
            w.word(def + 0x284, r.next());
        }
        w
    }
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, r: &mut Random, w: &mut World) -> CpuAbi {
    let unit = r.pick(&UNITS);
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: unit,
        ecx: unit,
        edx: unit,
        ebx: unit,
        ebp: unit,
        esi: unit,
        edi: unit,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut stack = [unit, r.next(), r.next(), r.next()];
    match entry {
        0x0c_6fb0 => stack[1] = r.pick(&[0, 1]),
        0x0c_8960 => cpu.ecx = r.pick(&[NONE, 0, 1, 2]),
        0x0c_8ef0 => (stack[2], stack[3]) = (SCRATCH, SCRATCH + 8),
        0x0c_bd80 => stack[1] = r.pick(&[0, SCRATCH]),
        0x0c_e470 => cpu.eax = r.pick(&[0, 1, 2, 3]),
        0x0d_0870 => stack[1] = r.pick(&[0, 1]),
        0x0d_12b0 | 0x0d_1360 => {
            cpu.eax = r.pick(&[NONE, unit, unit]);
            cpu.edx = r.pick(&[NONE, 0, 1]);
        }
        0x10_f3b0 => {
            cpu.edx = r.pick(&[0x0700_0101, 0x0700_0001, 5]);
            // The graph tag it indexes must be one.
            let body = BODIES + (unit & 3) * 0x1000;
            w.word(body + 0x468, r.pick(&[0, 1]));
        }
        0x10_f630 => (cpu.esi, cpu.edx) = (SCRATCH, SCRATCH + 4),
        0x11_4040 => cpu.edi = r.pick(&[1, 2, 3]),
        _ => {}
    }
    w.word(SP, HARNESS_EXIT);
    for (i, v) in stack.into_iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, v);
    }
    cpu
}

/// What a fake callee does on its `n`th call of a case: registers, words
/// written and argument bytes popped. Both sides run the same one.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> (Vec<(u32, u32)>, u32) {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let (out, other, state) = (cpu.esi, cpu.edx, cpu.edi);
    cpu.eax = match target {
        MARKERS => r.pick(&[0, 1, 4]),
        NEW_OBJECT | SEAT_BY_LABEL => r.pick(&[NONE, 0xe000_0000, 0xe000_0002]),
        _ => r.pick(&[0, 1, NONE, 0xe000_0000, 0xe000_0001]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    let writes = match target {
        SEAT_AND_STATE => vec![(out, r.pick(&[state, 5])), (other, r.pick(&[state, 5]))],
        SEATS => vec![(SP - 4, r.next())],
        NEARBY_SEATS => [0x10, 0x0c, 8].map(|off| (SP - off, r.next())).to_vec(),
        WEAPON_ANIMATION => vec![(SP - 0x24, r.pick(&[NONE, 0x0005_ffff]))],
        IMPULSE_ANIMATION => vec![(SP + 4, r.pick(&[NONE, 0x0005_ffff]))],
        _ => vec![],
    };
    let pop = match target {
        DELETE_OBJECT | NEW_OBJECT | SEAT_BY_LABEL | UPDATE_DRIVER | HAS_WEAPON | SEND_SEAT
        | ADD_ACTION | ITEM_DETACH => 4,
        WAKE | ATTACH | THROW_ITEM | ITEM_ATTACH | ACTIVE_WEAPON => 8,
        MARKERS | PLACEMENT | SEAT_ENTRANCE | ADD_WEAPON | DROP_SLOT => 0xc,
        SEATS => 0x10,
        NEARBY_SEATS | WEAPON_ANIMATION => 0x18,
        SET_STATE => 0x1c,
        IMPULSE_ANIMATION => 0x20,
        _ => 0,
    };
    (writes, pop)
}

#[test]
fn a_cycle_of_guest_links_faults_instead_of_spinning() {
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
    let body = BODIES;
    for (at, v) in [
        (OBJECTS, TABLE),
        (TABLE + 0x44, HEADERS),
        (HEADERS + 8, body),
        // Its own child and sibling, holding nothing and not a vehicle.
        (body + 0x0c, 0),
        (body + 0x10, 0),
        (body + 0xaa, 2),
        (body + 0x212, 0xffff),
        (SP + 4, 0),
    ] {
        mem.set_u32(at, v).unwrap();
    }
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    let fault = active_primary_weapon(&mut cpu, &mut mem)
        .err()
        .expect("a cycle must fault");
    assert_eq!(fault.addr, body + 0x0c);
    assert_eq!(fault.reason, FaultReason::InvalidOperation);
}

// Every register, flag and byte of the world against the lifted original,
// run through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_unit_animation_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [
        (OBJECTS, TABLE),
        (TAGS, TAG_TABLE),
        (GAME_GLOBALS, GLOBALS_BLOCK),
        (GAME_OPTIONS, OPTIONS_BLOCK),
        (PREDICTION, SCRATCH),
    ] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; (SIZE - WORLD) as usize];
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
        mem.write_bytes(0, &ram.bytes, 1).unwrap();
        let mut dispatch = Dispatch::default();
        let root = Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        };
        install(&mut dispatch, image.xbe, &[root]).unwrap();
        // A site that recurses runs itself; the rest are faked.
        let mut fakes: Vec<_> = site.callees.to_vec();
        fakes.retain(|&t| t != entry);
        let calls = Arc::new(Mutex::new(Vec::<CpuAbi>::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for &target in &fakes {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let n = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(*cpu);
                    calls.len() as u32 - 1
                };
                let mut mem = ctx.memory();
                let (writes, pop) = callee(target, cpu, n, seed.load(Ordering::Relaxed));
                for (at, v) in writes {
                    mem.set_u32(at, v)?;
                }
                mem.ret(cpu, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        for case in 1..=256u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let mut cpu = inputs(entry, &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            assert!(ram.load(WORLD, &world.0));
            rt.memory().write_bytes(WORLD, &world.0, 1).unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let expected = loop {
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 5000, |c| {
                    c.eip == HARNESS_EXIT || fakes.contains(&c.eip)
                })
                .unwrap_or_else(|e| panic!("{entry:#x} case {case}: {e:?}"));
                let mut at = lifted::cpu::from_interp(&oracle);
                if at.eip == HARNESS_EXIT {
                    break at;
                }
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                let n = seen.len() as u32;
                seen.push(at);
                let (writes, pop) = callee(at.eip, &mut at, n, case);
                for (to, v) in writes {
                    assert!(ram.load(to, &v.to_le_bytes()));
                }
                at.eip = resume;
                at.esp += 4 + pop;
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner {
                max_transfers: 1000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} case {case}: {result:?}"
            );
            assert_eq!(cpu, expected, "{entry:#x} case {case}");
            assert_eq!(*calls.lock().unwrap(), seen, "{entry:#x} case {case} calls");
            rt.memory().read_bytes(WORLD, &mut actual, 1).unwrap();
            assert!(
                actual == ram.bytes[WORLD as usize..],
                "{entry:#x} case {case} memory"
            );
        }
    }
}
