use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 13);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 5666);
    assert!(targets().all(|t| entries().all(|e| e != t)));
    let mut resumes: Vec<_> = SITES.iter().flat_map(|s| s.resumes).collect();
    resumes.sort_unstable();
    assert!(resumes.windows(2).all(|p| p[0] != p[1]));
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
        // Its own child and sibling, and not a unit.
        (body + 0x0c, 0),
        (body + 0x10, 0),
        (body + 0xaa, 2),
        (SP + 4, 0),
    ] {
        mem.set_u32(at, v).unwrap();
    }
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    let fault = update_driver_and_gunner(&mut cpu, &mut mem)
        .err()
        .expect("a cycle must fault");
    assert_eq!(fault.addr, body + 0x0c);
    assert_eq!(fault.reason, FaultReason::InvalidOperation);
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x1000;
const TAG_TABLE: u32 = WORLD + 0x2000;
const GLOBALS_BLOCK: u32 = WORLD + 0x3000;
const OPTIONS_BLOCK: u32 = WORLD + 0x3800;
const GRENADES: u32 = WORLD + 0x3900;
const MATERIALS: u32 = WORLD + 0x3a00;
const SEAT_BLOCKS: u32 = WORLD + 0x4000;
const MARKER_LIST: u32 = WORLD + 0x5000;
const PLAYER_BLOCK: u32 = WORLD + 0x5800;
const PLAYER_RECORDS: u32 = WORLD + 0x6000;
const BODIES: u32 = WORLD + 0x1_0000;
const DEFS: u32 = WORLD + 0x2_0000;
const SCRATCH: u32 = WORLD + 0x4_0000;
const SP: u32 = WORLD + 0x8_0800;
const OBJECT_COUNT: u32 = 4;
const UNITS: [u32; 3] = [0xe000_0000, 0xe000_0001, 0xe000_0002];
/// The record `[4677ec]` names, whose first word the force drop calls.
const DROP_RECORD: u32 = 0x46_7594;
/// Another address in that word, so the call cannot be bound statically.
const RETARGETED: u32 = 0x01_2340;
/// Stack words compared at each call: the return address, the arguments and
/// the caller's frame.
const FRAME: usize = 16;
/// Animation states on either side of the decision trees' constants.
const STATES: &[u32] = &[
    1,
    2,
    3,
    NONE,
    0x0400_004a,
    0x0400_076c,
    0x0500_000a,
    0x0500_00c3,
    0x0500_0769,
    0x0600_0006,
    0x0600_008c,
    0x0700_076e,
    0x0800_00c4,
    0x0900_0004,
    0x0900_0006,
    0x0900_0008,
    0x0a00_003e,
    0x0a00_0040,
    0x0a00_05b9,
    0x0a00_05bb,
    0x0a00_0767,
    0x0b00_0059,
    0x0b00_005a,
    0x0b00_05b2,
    0x0c00_0043,
    0x0c00_0058,
    0x0c00_005b,
    0x0c00_0073,
    0x0c00_0075,
    0x0c00_0077,
    0x0c00_06b3,
    0x0c00_06cd,
    0x0d00_003f,
    0x0d00_0042,
    0x0e00_002a,
    0x0e00_0038,
    0x0e00_003b,
    0x0e00_00c2,
    0x0e00_00c3,
    0x0e00_0608,
    0x0e00_067d,
    0x0f00_003a,
    0x1000_003c,
    0x1100_0074,
    0x1100_0076,
    0x1300_05bc,
    0x1400_05b3,
];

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
        for at in (SP - 0x800..SP + 0x40)
            .chain(SCRATCH..SCRATCH + 0x200)
            .step_by(4)
        {
            w.word(at, at.wrapping_mul(0x9e37_79b9));
        }
        w.word(TABLE + 0x44, HEADERS);
        w.word(GLOBALS_BLOCK + 0x100, r.pick(&[0, 2]));
        w.word(GLOBALS_BLOCK + 0x104, GRENADES);
        w.word(GLOBALS_BLOCK + 0x150, 2);
        w.word(GLOBALS_BLOCK + 0x154, MATERIALS);
        w.word(OPTIONS_BLOCK + 8, r.pick(&[1, 2]));
        w.byte(OPTIONS_BLOCK + 0xc, r.pick(&[4, 1, 1]));
        for i in 0..2 {
            w.word(GRENADES + i * 0x2c + 0x20, r.next());
            w.word(MATERIALS + i * 0xb4 + 0x64, r.pick(&[NONE, 7]));
            w.half(PLAYER_RECORDS + i * 0x21c + 0x28, r.pick(&[NONE, 0, 1]));
        }
        w.word(PLAYER_BLOCK + 0x44, PLAYER_RECORDS);
        for i in 0..4 {
            let seat = SEAT_BLOCKS + i * 0xb0;
            w.word(seat, r.next());
            w.half(seat + 0x3e, r.pick(&[NONE, 0, 3]));
            w.word(
                MARKER_LIST + i * 0x5c,
                r.pick(&[0x0800_01a2, 0x0900_01a3, 5]),
            );
        }
        for i in 0..OBJECT_COUNT {
            let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x1000);
            w.byte(HEADERS + i * 12 + 3, r.pick(&[0, 1, 2]));
            w.word(HEADERS + i * 12 + 8, body);
            w.word(TAG_TABLE + i * 16 + 8, def);
            w.word(body, 0xf000_0000 | i);
            w.word(body + 4, r.next());
            // Links go up, so no chain cycles.
            for off in [0x0c, 0x10, 0x14] {
                let above = if i + 1 < OBJECT_COUNT {
                    r.pick(&[NONE, 0xe000_0000 | (i + 1)])
                } else {
                    NONE
                };
                w.word(body + off, above);
            }
            for off in (0x70..0x7c).step_by(4) {
                w.word(body + off, r.next());
            }
            w.byte(body + 0xaa, r.pick(&[0, 1, 2]));
            w.word(body + 0xd4, r.pick(&[NONE, 9]));
            w.word(body + 0x12c, r.pick(&[NONE, 5]));
            w.half(body + 0x12a, 0x400);
            w.word(body + 0x134, r.next());
            w.byte(body + 0x136, r.next());
            w.word(body + 0x13c, r.pick(&[NONE, 0, 1]));
            w.half(body + 0x17e, r.pick(&[0, 1]));
            w.word(
                body + 0x184,
                r.pick(&[0, 0x3f00_0000, 0x3fc0_0000, 0x7fc0_0000]),
            );
            w.half(body + 0x1fc, r.pick(&[NONE, 0, 1, 2]));
            for off in [0x212, 0x213, 0x216, 0x217] {
                w.byte(body + off, r.pick(&[NONE, 0, 1, 2, 3]));
            }
            for n in 0..4 {
                let held = r.pick(&[NONE, UNITS[0], UNITS[1], UNITS[2]]);
                w.word(body + 0x218 + n * 4, held);
            }
            w.word(body + 0x238, r.pick(&[NONE, UNITS[1]]));
            w.byte(body + 0x23e, r.pick(&[0, 1, 2]));
            w.byte(body + 0x23f, r.pick(&[0, 1, 2]));
            w.word(body + 0x248, r.pick(&[NONE, UNITS[1]]));
            w.word(body + 0x24c, r.pick(&[NONE, UNITS[1], UNITS[2]]));
            w.word(body + 0x2a0, r.pick(&[NONE, UNITS[1]]));
            w.half(body + 0x33e, 0x600);
            w.half(body + 0x342, 0x900);
            w.half(body + 0x346, 0xa00);
            // The record at `+12a`.
            let seat = body + 0x400;
            w.word(seat, r.pick(&[NONE, 1]));
            w.half(seat + 6, r.pick(&[NONE, 1]));
            w.word(seat + 0x68, r.pick(&[NONE, 0, 1]));
            w.byte(seat + 0x6c, r.next());
            for off in [0x74, 0x78] {
                w.word(seat + off, r.pick(&[NONE, 1]));
            }
            w.word(seat + 0x7c, r.pick(STATES));
            // The record at `+33e`.
            let channels = body + 0x600;
            for at in (channels..channels + 0x180).step_by(4) {
                w.word(at, r.next());
            }
            w.word(channels + 0xa4, r.pick(STATES));
            w.word(channels + 0xc4, r.pick(&[1, 2, 3]));
            // The record at `+346`.
            let status = body + 0xa00;
            for off in [4, 8] {
                w.word(status + off, r.next() & r.next() & r.next());
            }
            for off in [0x10, 0x18] {
                w.word(status + off, r.pick(&[NONE, UNITS[0]]));
            }

            w.word(def + 0x38, r.pick(&[NONE, 0, 1]));
            w.word(def + 0x58, r.pick(&[NONE, 3]));
            w.word(def + 0x78, r.pick(&[0, 1, 4]));
            w.word(def + 0x7c, MARKER_LIST);
            w.word(def + 0xac, r.pick(&[NONE, 3]));
            w.word(def + 0xbc, r.next() & r.next());
            w.half(def + 0xc0, r.next());
            w.half(def + 0x1b4, r.pick(&[NONE, 0, 1, 2]));
            w.half(def + 0x1b6, r.pick(&[NONE, 0, 3]));
            w.word(def + 0x1cc, SEAT_BLOCKS);
        }
        w.word(SCRATCH + 0x0c, r.next());
        w.half(SCRATCH + 0x64, r.pick(&[0, 1, NONE]));
        w
    }
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, r: &mut Random, w: &mut World) -> CpuAbi {
    let unit = r.pick(&UNITS);
    let body = BODIES + (unit & 3) * 0x1000;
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
    let mut stack = [unit, r.next(), r.next(), r.next(), r.next()];
    match entry {
        0x0c_4410 => {
            w.half(body + 0x12a, r.pick(&[NONE, 0x400, 0x400]));
            (stack[1], stack[2]) = (SCRATCH, SCRATCH + 0x80);
        }
        0x0c_c170 => stack[0] = SCRATCH + 0x20,
        0x0c_e520 => cpu.edx = r.pick(&[NONE, UNITS[0], UNITS[1], UNITS[2]]),
        0x0c_e920 => (stack[0], stack[2]) = (r.pick(&[0, 1, 2, 3]), r.pick(&[0, 1])),
        0x0c_ed30 => stack[1] = r.pick(&UNITS),
        0x0c_eee0 => {
            stack[1] = r.pick(&[NONE, 0, 1]);
            stack[2] = r.pick(&[0xffff, 0, 1, 7, 0x8000]);
        }
        0x0d_09c0 => {
            stack[0] = r.pick(&[0, 1, 2, 3]);
            stack[1] = r.pick(&[NONE, 0xf000_0000, 0xf000_0001]);
            stack[2] = r.pick(&[0, 1]);
            stack[3] = SCRATCH + 0x40;
        }
        0x11_01e0 => {
            // Graph 4 has no definition; the channel's graph must be one.
            cpu.eax = r.pick(&[0, 1, 2, 4]);
            w.word(body + 0x468, r.pick(&[0, 1]));
            w.half(body + 0x12a, r.pick(&[NONE, 0x400, 0x400, 0x400]));
        }
        0x11_40b0 => stack[0] = r.pick(&[1, 2, 3]),
        _ => {}
    }
    w.word(SP, HARNESS_EXIT);
    for (i, v) in stack.into_iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, v);
    }
    cpu
}

/// What a fake callee does on its `n`th call of a case: registers, words
/// written and argument bytes popped. Both sides run the same one; `arg` is
/// its first stack argument.
fn callee(target: u32, cpu: &mut CpuAbi, arg: u32, n: u32, seed: u32) -> (Vec<(u32, u32)>, u32) {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let (out, other, wanted) = (cpu.esi, cpu.edx, cpu.ebp);
    cpu.eax = match target {
        ITERATE_OBJECTS => r.pick(&[0, BODIES, BODIES + 0x1000]),
        NEW_OBJECT | OBJECT_OF_PARENT => r.pick(&[NONE, UNITS[0], UNITS[2]]),
        GRAPH_ENTRY => SCRATCH + r.pick(&[0x100, 0x120]),
        _ => r.pick(&[0, 1, NONE, 0x100, 2]),
    };
    if target == OBJECT_OF_PARENT && cpu.eax == NONE {
        cpu.eax = UNITS[1];
    }
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    let writes = match target {
        ITERATE_OBJECTS => vec![(SP - 8, r.pick(&UNITS))],
        RESOLVE_NAME => vec![(arg, r.pick(&[0xffff_0000, 0x0003_0001, 0]))],
        SEAT_AND_STATE => vec![(out, r.pick(&[wanted, 5])), (other, r.pick(&[wanted, 5]))],
        _ => vec![],
    };
    let pop = match target {
        ITERATE_OBJECTS | NEW_OBJECT | ITEM_DETACH | UNREADY_WEAPON | BEGIN_CUSTOM
        | HAS_ANIMATION | STOP_WEAPON | GRAPH_ENTRY | IK_IS_ENABLED | ATTACHMENT
        | SET_WEAPON_TYPE | FORCE_DROP | DELETE_OBJECT => 4,
        TOSS_ITEM | WAKE | SET_AGE | RESOLVE_NAME | PLAY_OVERLAY | PLAY_BASE | RETARGETED
        | FORCE_DROP_ACTION | FIRST_PERSON_EVENT => 8,
        PLACEMENT | PLAY_SOUND | DROP_SLOT | RESERVE_BLOCK => 0xc,
        EQUIP_SLOT => 0x10,
        SET_STATE => 0x1c,
        PLAY_MELEE => 0x20,
        _ => 0,
    };
    (writes, pop)
}

// Every register, flag and byte of the world against the lifted original,
// run through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_unit_action_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [
        (OBJECTS, TABLE),
        (TAGS, TAG_TABLE),
        (GAME_GLOBALS, GLOBALS_BLOCK),
        (GAME_OPTIONS, OPTIONS_BLOCK),
        (PLAYERS, PLAYER_BLOCK),
        (FIRST_PERSON, SCRATCH + 0x200),
    ] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    // Retail's own chain from the slot to the action.
    let image_word = |at: u32| {
        let at = at as usize;
        u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap())
    };
    assert_eq!(image_word(FORCE_DROP_HOOK), DROP_RECORD);
    assert_eq!(image_word(DROP_RECORD), FORCE_DROP_ACTION);
    assert!(targets().any(|t| t == FORCE_DROP_ACTION));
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
        if entry == 0x0c_e520 {
            fakes.extend([FORCE_DROP_ACTION, RETARGETED]);
        }
        fakes.retain(|&t| t != entry);
        let calls = Arc::new(Mutex::new(Vec::<(CpuAbi, [u32; FRAME])>::new()));
        let seed = Arc::new(AtomicU32::new(0));
        for &target in &fakes {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let mut mem = ctx.memory();
                let mut frame = [0; FRAME];
                for (i, word) in frame.iter_mut().enumerate() {
                    *word = mem.u32(cpu.esp.wrapping_add(4 * i as u32))?;
                }
                let n = {
                    let mut calls = calls.lock().unwrap();
                    calls.push((*cpu, frame));
                    calls.len() as u32 - 1
                };
                let arg = mem.u32(cpu.esp.wrapping_add(4))?;
                let (writes, pop) = callee(target, cpu, arg, n, seed.load(Ordering::Relaxed));
                for (at, v) in writes {
                    mem.set_u32(at, v)?;
                }
                mem.ret(cpu, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        for case in 1..=512u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let mut cpu = inputs(entry, &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            assert!(ram.load(WORLD, &world.0));
            rt.memory().write_bytes(WORLD, &world.0, 1).unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();
            if entry == 0x0c_e520 {
                let action = if case & 2 == 0 {
                    FORCE_DROP_ACTION
                } else {
                    RETARGETED
                };
                assert!(ram.load(DROP_RECORD, &action.to_le_bytes()));
                rt.memory()
                    .write_bytes(DROP_RECORD, &action.to_le_bytes(), 1)
                    .unwrap();
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let expected = loop {
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 20_000, |c| {
                    c.eip == HARNESS_EXIT || fakes.contains(&c.eip)
                })
                .unwrap_or_else(|e| panic!("{entry:#x} case {case}: {e:?}"));
                let mut at = lifted::cpu::from_interp(&oracle);
                if at.eip == HARNESS_EXIT {
                    break at;
                }
                let esp = at.esp as usize;
                let word = |i: usize| u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap());
                let (resume, arg) = (word(esp), word(esp + 4));
                let n = seen.len() as u32;
                let frame: [u32; FRAME] = std::array::from_fn(|i| word(esp + 4 * i));
                seen.push((at, frame));
                let (writes, pop) = callee(at.eip, &mut at, arg, n, case);
                for (to, v) in writes {
                    assert!(ram.load(to, &v.to_le_bytes()));
                }
                at.eip = resume;
                at.esp += 4 + pop;
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner {
                max_transfers: 2000,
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

// The held weapon's heat against `[45dbc0]` with invalid-operation unmasked.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn an_unmasked_weapon_heat_compare_faults_like_the_original() {
    const ENTRY: u32 = 0x0c_e920;
    const COMPARE: u32 = 0x0c_e972;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    // Unit 0 holds object 0, itself, whose heat is a NaN.
    for (at, v) in [
        (OBJECTS, TABLE),
        (TABLE + 0x44, HEADERS),
        (HEADERS + 8, BODIES),
        (BODIES + 0x218, 0),
        (BODIES + 0x184, 0x7fc0_0000),
        (GAME_OPTIONS, OPTIONS_BLOCK),
        (OPTIONS_BLOCK + 0x0c, 1),
        (SP, HARNESS_EXIT),
        (SP + 4, 0),
    ] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut dispatch = Dispatch::default();
    let root = Root {
        entry: ENTRY,
        feature: FEATURE.into(),
        point: NAME.into(),
    };
    install(&mut dispatch, image.xbe, &[root]).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let mut cpu = CpuAbi {
        eip: ENTRY,
        esp: SP,
        eflags: 0xad7,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };

    let mut oracle = lifted::cpu::to_interp(&cpu);
    let stopped = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100, |c| {
        c.eip == HARNESS_EXIT
    });
    assert!(
        matches!(
            stopped,
            Err(lifted::StepError::Exit(ir::interp::Exit::Fault {
                pc: COMPARE,
                fault: ir::Fault::SimdException,
                ..
            }))
        ),
        "{stopped:?}"
    );

    let result = Runner { max_transfers: 4 }.run(&mut cpu, &mut ctx, ENTRY);
    assert!(
        matches!(
            ctx.event(result.event_id),
            Some(Event::GuestException {
                pc: COMPARE,
                saved_eip: COMPARE,
                exception: runtime::events::GuestException::SimdException,
                ..
            })
        ),
        "{result:?}"
    );
    let mut expected = lifted::cpu::from_interp(&oracle);
    expected.eip = COMPARE;
    assert_eq!(cpu, expected);
    let mut actual = vec![0; (SIZE - WORLD) as usize];
    rt.memory().read_bytes(WORLD, &mut actual, 1).unwrap();
    assert!(actual == ram.bytes[WORLD as usize..]);
}
