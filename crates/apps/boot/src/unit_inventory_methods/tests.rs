//! Each site stepped beside the lifted original: every register, flag and
//! byte of the world at each call, resume, return, fault and exception.

use super::*;
use runtime::{ExecCtx, Runtime, abi, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 21);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 4234);
    assert!(targets().all(|t| entries().all(|e| e != t)));
    let mut resumes: Vec<_> = SITES.iter().flat_map(|s| s.resumes).collect();
    resumes.sort_unstable();
    assert!(resumes.windows(2).all(|p| p[0] != p[1]));
}

#[test]
fn raised_instructions_become_guest_events() {
    let rt = Runtime::new(Guest::new(), Dispatch::default());
    let mut ctx = ExecCtx::new(rt, 1);
    for (reason, kind) in [
        (SIMD, abi::FAULT),
        (PENDING, abi::FAULT),
        (UNMODELLED, abi::STOP),
    ] {
        let mut cpu = CpuAbi::default();
        cpu.x87.status = 0x8081;
        let transfer = finish(&mut cpu, &mut ctx, Err(raise(0x0e_e01b, reason))).unwrap();
        assert_eq!((transfer.kind, cpu.eip), (kind, 0x0e_e01b));
        let event = ctx.event(transfer.event_id);
        assert!(
            match (reason, event) {
                (SIMD, Some(Event::GuestException { exception, .. })) =>
                    *exception == GuestException::SimdException,
                (PENDING, Some(Event::GuestException { exception, .. })) =>
                    *exception == GuestException::FpError { status: 0x8081 },
                (UNMODELLED, Some(Event::GeneratedStop { reason, .. })) =>
                    *reason == StopReason::Unmodelled,
                _ => false,
            },
            "{reason:?}"
        );
    }
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const TIME: u32 = WORLD + 0x400;
const SEATS: u32 = WORLD + 0x1000;
const DEFS: u32 = WORLD + 0x2000;
const ARG: u32 = WORLD + 0x3000;
const SCRATCH: u32 = WORLD + 0x4000;
const BODIES: u32 = WORLD + 0x8000;
const SP: u32 = WORLD + 0x1_8000;
const UNITS: [u32; 3] = [0xf000_0000, 0xf000_0001, 0xf000_0002];
const GROUP: u32 = SCRATCH + 0x300;
const ACTOR: u32 = SCRATCH + 0x500;
const GRAPHS: u32 = SCRATCH + 0x600;
const GRAPH: u32 = SCRATCH + 0x700;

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

    fn float(&mut self) -> u32 {
        match self.next() % 8 {
            0 => 0,
            1 => 0x7fc0_0000,
            2 => (-0.0f32).to_bits(),
            _ => ((self.next() % 2001) as f32 / 100.0 - 10.0).to_bits(),
        }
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
        // Distinct words under the stack show a stray or missing write.
        for at in (SP - 0x400..SP + 0x40).step_by(4) {
            w.word(at, at.wrapping_mul(0x9e37_79b9));
        }
        let holder = [NONE, UNITS[0], UNITS[1], UNITS[2]];
        w.word(TABLE + 0x44, HEADERS);
        w.half(TIME + 2, 30);
        w.word(TIME + 4, (1.0f32 / 30.0).to_bits());
        for i in 0..4 {
            w.byte(HEADERS + i * 12 + 3, r.pick(&[0, 1, 2, 3]));
            w.word(HEADERS + i * 12 + 8, BODIES + i * 0x1000);
            let def = DEFS + i * 0x300;
            w.word(TAG_TABLE + i * 16 + 8, def);
            w.byte(def + 0x12f, r.pick(&[0, 0, 1]));
            w.word(def + 0x1cc, SEATS);
            w.word(def + 0x288, r.next());
            w.word(def + 0x28c, r.next());
            let seat = SEATS + i * 0xb0;
            w.word(seat, r.next() | r.pick(&[0, 8, 0x800, 0x8_0000, 0x8_0808]));
            w.half(seat + 0x3e, r.pick(&[0, 1, 3]));
            w.word(seat + 0xac, r.pick(&[NONE, 0, 1, 2]));

            let body = BODIES + i * 0x1000;
            w.word(body, r.next() & 0xffff_0000 | r.pick(&[0, 1, 2, 3]));
            w.word(body + 0x10, r.next());
            w.word(body + 0x14, r.pick(&holder));
            w.byte(body + 0x18, r.pick(&[0, 1, 2, 3]));
            for off in [0x70, 0x74, 0x78, 0x168, 0x16c] {
                w.word(body + off, r.float());
            }
            w.byte(body + 0xaa, r.pick(&[0, 1, 2]));
            w.byte(body + 0x10a, r.next());
            w.half(body + 0x116, 0x800);
            w.half(body + 0x12a, 0x400);
            w.word(body + 0x12c, r.pick(&holder));
            w.word(body + 0x13c, r.pick(&holder));
            w.half(body + 0x1fc, r.pick(&[NONE, 0, 1]));
            for k in 0..4 {
                w.byte(body + 0x212 + k, r.pick(&[0xff, 0, 1]));
                w.word(body + 0x218 + 4 * k, r.pick(&holder));
            }
            w.byte(body + 0x258, r.pick(&[0, 1, 5, 40, 120, 0xfb]));
            w.half(body + 0x33e, 0x600);
            w.half(body + 0x346, 0xa00);
            w.byte(body + 0x3dc, r.pick(&[6, 0]));
            w.word(body + 0x3ec, r.pick(&[0, 5, NONE, 100]));
            w.byte(body + 0x411, r.pick(&[0, 1, 8, 2]));
            w.byte(body + 0x412, r.pick(&[0, 1]));
            w.byte(body + 0x46c, r.pick(&[0, 0, 1]));
            w.byte(body + 0x600, r.next());
            for at in (body + 0x800..body + 0x900).step_by(4) {
                w.word(at, r.float());
            }
            let status = body + 0xa00;
            for off in [4, 8] {
                let rare = r.next() & r.next() & r.next();
                w.word(status + off, rare);
            }
            w.half(status + 0x1e, r.pick(&[0, 1, 2, NONE]));
            w.word(status + 0x2c, r.pick(&[NONE, 0x0a00_05bb, 0x1300_05bc, 5]));
            w.byte(status + 0x30, r.next());
            w.byte(status + 0x31, r.next());
            w.byte(status + 0x32, r.pick(&[0, 1, 2]));
            w.byte(status + 0x33, r.pick(&[0, 1, 2]));
            w.byte(status + 0x35, r.pick(&[0, 1, 3, 0x80]));
            w.half(status + 0x38, r.pick(&[0, 1, 2, NONE]));
            w.half(status + 0x3a, r.next());
            w.half(status + 0x3c, r.next());
            w.half(status + 0x3e, r.pick(&[0, 1, 2, NONE]));
        }
        // The action request most entries take.
        w.word(ARG, r.next() % 64);
        w.word(ARG + 4, r.pick(&[0, 1, 2, 3]));
        w.word(ARG + 8, r.next());
        w.byte(ARG + 0x0c, r.pick(&[0, 1]));
        for off in [0x10, 0x14, 0x18] {
            w.word(ARG + off, r.float());
        }
        for i in 0..3 {
            w.byte(SCRATCH + 0x201 + 8 * i, r.pick(&[2, 3, 4]));
        }
        w.half(GROUP + 0x138, r.pick(&[0, 1, 3]));
        w.word(ACTOR + 0x3c, r.pick(&[NONE, UNITS[1]]));
        w.byte(GRAPHS + 0x20, 1);
        w.word(GRAPH, r.next() % 4);
        w.word(GRAPH + 4, r.next());
        w.half(GRAPH + 6, r.pick(&[NONE, 0]));
        w
    }
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, unit: u32, r: &mut Random, w: &mut World) -> CpuAbi {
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
    let mut stack = [unit, ARG, SCRATCH + 0x100, r.next(), r.next()];
    match entry {
        0x0e_9780 => {
            stack[0] = r.pick(&[0, 1]);
            stack[1] = r.pick(&[0, ARG]);
            stack[2] = r.pick(&[0, SCRATCH + 0x100]);
        }
        0x0e_af50 => {
            cpu.edi = r.pick(&UNITS);
            stack[0] = r.pick(&[0, 1, 3]);
        }
        0x0e_e8a0 => stack[0] = r.pick(&[0, 1]),
        _ => {}
    }
    w.word(SP, HARNESS_EXIT);
    for (i, v) in stack.into_iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, v);
    }
    cpu
}

/// Retail's argument cleanup.
fn pops(target: u32) -> u32 {
    match target {
        COUNT_BOARDER | BOARDING_KIND | GRAPH_ENTRY | EXIT_TO_GROUND | CLEAR_VELOCITY
        | CAN_LEAP | HAS_IMPULSE | MARKERS | NEW_OBJECT | WEAPON_SEAT => 4,
        LEAVE_SEAT | SET_ANIMATION_STATE | PICK_UP | FORCE_DROP_ACTION => 8,
        ENTER_VEHICLE | PLACEMENT | GIVE_WEAPON => 0x0c,
        APPLY_MELEE | PLAY_ANIMATION | MELEE_IMPACT | MELEE_SWING | RUMBLE => 0x10,
        SET_STATE => 0x1c,
        _ => 0,
    }
}

/// What a fake callee does on a case's `n`th call: registers and bytes
/// written. Both sides run the same one; `arg` is its first stack argument.
fn callee(
    entry: u32,
    target: u32,
    cpu: &mut CpuAbi,
    arg: u32,
    n: u32,
    seed: u32,
) -> Vec<(u32, Vec<u8>)> {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let (out, other, third, local) = (cpu.esi, cpu.edx, cpu.edi, cpu.eax);
    let bytes = |v: u32| v.to_le_bytes().to_vec();
    cpu.eax = match target {
        WEAPON_SEAT => r.pick(&[0, GROUP]),
        NEXT_OCCUPANT if n > 5 => 0,
        NEXT_OCCUPANT => r.pick(&[0, BODIES, BODIES + 0x1000]),
        ACTOR_OF => r.pick(&[0, ACTOR]),
        NEW_OBJECT => r.pick(&[NONE, UNITS[1]]),
        BOARDING_KIND => r.pick(&[2, 1]),
        GRAPH_ENTRY => GRAPHS + r.pick(&[0, 0x10]),
        _ => r.pick(&[0, 1, NONE, 0x100, 2]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    match target {
        UNIT_STATE => vec![
            (
                other,
                bytes(r.pick(&[
                    0x0400_004a,
                    0x0c00_05b7,
                    0x0b00_05b8,
                    0x0700_005c,
                    0x0800_061e,
                    5,
                ])),
            ),
            (out, (r.next() as u16).to_le_bytes().to_vec()),
        ],
        HAS_IMPULSE => vec![(cpu.ebx, vec![r.pick(&[0, 1]) as u8])],
        MAGNITUDE | BERSERK_DURATION | DEFAULT_DURATION => {
            cpu.xmm[0] = u128::from(r.float()).to_le_bytes();
            vec![]
        }
        UNIT_POSITION => (0..3).map(|i| (out + 4 * i, bytes(r.float()))).collect(),
        MARKERS => vec![
            (out, bytes(r.pick(&[0, 1, 3, NONE]))),
            (arg, bytes(SCRATCH + 0x200)),
            (third, bytes(r.next())),
        ],
        NEXT_OCCUPANT => vec![(
            out + 8,
            (r.pick(&[0, 1, 3, NONE]) as u16).to_le_bytes().to_vec(),
        )],
        // The animation's caller passes a local for the graph in `eax`.
        APPLY_MELEE if entry == 0x0e_9780 => vec![(local, bytes(GRAPH))],
        _ => vec![],
    }
}

/// Where a site's walk ended, and what it went through on the way.
#[derive(Default)]
struct Coverage {
    resumes: BTreeSet<u32>,
    callees: BTreeSet<u32>,
    faults: u32,
    raised: u32,
}

struct Pair {
    code: lifted::code::Original,
    ram: ir::interp::FlatMemory,
    mem: Guest,
}

impl Pair {
    /// Steps `site` from `cpu` beside the original, faking every callee.
    fn walk(&mut self, site: &Site, mut cpu: CpuAbi, case: u32, seen: &mut Coverage) {
        let entry = site.entry;
        let name = format!("{entry:#x} case {case}");
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut step = (site.run)(&mut cpu, &mut self.mem);
        for n in 0..40 {
            let ran = lifted::code::segment(&mut self.code, &mut oracle, &mut self.ram, 20_000);
            let mut expected = lifted::cpu::from_interp(&oracle);
            let at = expected.eip;
            // A port does not keep `eip`.
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{name} at {at:#x}");
            crate::callback_abi::assert_memory(
                &self.mem,
                WORLD,
                &self.ram.bytes[WORLD as usize..],
                &name,
            );
            let original = match ran {
                Ok(flow) => flow,
                Err(error) => {
                    self.raised(error, step, &name, seen);
                    return;
                }
            };
            let transfer = step.unwrap_or_else(|f| panic!("{name}: {f:?}, original at {at:#x}"));
            assert_eq!(transfer, original, "{name}");
            if at == HARNESS_EXIT {
                assert_eq!(transfer.kind, abi::RETURN, "{name}");
                return;
            }
            assert_eq!(transfer.kind, abi::CALL, "{name}");
            assert!(
                site.callees.contains(&at),
                "{name} unexpected callee {at:#x}"
            );
            let esp = cpu.esp as usize;
            let word = |ram: &ir::interp::FlatMemory, i: usize| {
                u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap())
            };
            let (resume, arg) = (word(&self.ram, esp), word(&self.ram, esp + 4));
            assert_eq!(transfer.resume_pc, resume, "{name}");
            seen.callees.insert(at);
            seen.resumes.insert(resume);
            let mut faked = expected;
            let writes = callee(entry, at, &mut faked, arg, n, case);
            let port = callee(entry, at, &mut cpu, arg, n, case);
            assert_eq!(writes, port, "{name}");
            for (to, bytes) in writes {
                assert!(self.ram.load(to, &bytes), "{name} fake at {to:#x}");
                self.mem.write_bytes(to, &bytes, 1).unwrap();
            }
            cpu.esp += 4 + pops(at);
            faked.esp += 4 + pops(at);
            faked.eip = resume;
            oracle = lifted::cpu::to_interp(&faked);
            step = (site.resume)(&mut cpu, &mut self.mem, resume);
        }
        panic!("{name}: still calling");
    }

    /// The original stopped on `error`, and the port must have too.
    fn raised(&self, error: lifted::StepError, step: Exit, name: &str, seen: &mut Coverage) {
        use ir::interp::Exit as Stop;
        let lifted::StepError::Exit(stop) = error else {
            panic!("{name}: {error}");
        };
        let fault = step.err().unwrap_or_else(|| panic!("{name}: {stop:?}"));
        match stop {
            Stop::Memory {
                fault: original, ..
            } => {
                assert_eq!(
                    (fault.addr, fault.access == Access::Write),
                    (original.addr, original.write),
                    "{name}"
                );
                seen.faults += 1;
            }
            Stop::Fault {
                pc,
                fault: kind @ (ir::Fault::SimdException | ir::Fault::FpError),
                ..
            } => {
                let reason = if matches!(kind, ir::Fault::SimdException) {
                    SIMD
                } else {
                    PENDING
                };
                assert_eq!(fault, raise(pc, reason), "{name}");
                seen.raised += 1;
            }
            other => panic!("{name}: {other:?}"),
        }
    }

    fn load(&mut self, world: &World) {
        assert!(self.ram.load(WORLD, &world.0));
        self.mem.write_bytes(WORLD, &world.0, 1).unwrap();
    }
}

fn pair(image: &lifted::image::Image) -> Pair {
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [(OBJECTS, TABLE), (TAGS, TAG_TABLE), (GAME_TIME, TIME)] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    for site in SITES {
        let first = site.entry & !0xfff;
        let end = (site.entry + site.len + 0xfff) & !0xfff;
        mem.protect_range(first, end - first, Permissions::RX)
            .unwrap();
    }
    for pc in targets() {
        mem.protect_range(pc & !0xfff, 0x1000, Permissions::RX)
            .unwrap();
    }
    Pair {
        code: image.original(),
        ram,
        mem,
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_unit_inventory_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    install(&mut Dispatch::default(), image.xbe, &roots).unwrap();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut pair = pair(image);
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut seen = Coverage::default();
        for case in 1..=768u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let unit = r.pick(&UNITS);
            let mut cpu = inputs(entry, unit, &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            // A pending x87 exception, and unmasked SSE invalid-operation.
            if case % 8 == 0 {
                cpu.x87.status = 0x8081;
                cpu.x87.control = 0x037e;
            }
            if case % 8 == 3 {
                cpu.mxcsr = 0x1f00;
            }
            pair.load(&world);
            pair.walk(site, cpu, case, &mut seen);
        }
        let all = |of: &[u32]| of.iter().copied().collect::<BTreeSet<_>>();
        assert_eq!(seen.resumes, all(site.resumes), "{entry:#x} resumes");
        assert_eq!(seen.callees, all(site.callees), "{entry:#x} callees");
    }
}

// Each pointer chain broken in turn, and the unit's body cut off at every
// field, so both sides stop on the same access with the same state.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broken_pointers_fault_like_the_original() {
    const CUTS: &[u32] = &[
        0, 4, 0x10, 0x14, 0x18, 0x70, 0x78, 0xa8, 0xac, 0x108, 0x114, 0x118, 0x128, 0x12c, 0x130,
        0x168, 0x16c, 0x1fc, 0x200, 0x210, 0x214, 0x218, 0x220, 0x258, 0x25c, 0x33c, 0x340, 0x344,
        0x348, 0x3dc, 0x3e0, 0x3ec, 0x3f0, 0x400, 0x410, 0x414, 0x46c, 0x470, 0x600, 0x604, 0x800,
        0x820, 0x840, 0x880, 0x8c0, 0xa00, 0xa08, 0xa0c, 0xa1c, 0xa20, 0xa2c, 0xa30, 0xa34, 0xa38,
        0xa3c, 0xa40,
    ];
    let pointers = [OBJECTS, TAGS, GAME_TIME, TABLE + 0x44, DEFS + 0x1cc];
    let image = crate::callback_abi::image();
    let mut pair = pair(image);
    for site in SITES {
        let mut seen = Coverage::default();
        for case in 0..(CUTS.len() + pointers.len() + 1) as u32 * 8 {
            let entry = site.entry;
            let which = (case / 8) as usize;
            let mut r = Random(entry ^ (case + 1).wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let mut cpu = inputs(entry, UNITS[0], &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            let mut globals = [TABLE, TAG_TABLE, TIME];
            if let Some(&cut) = CUTS.get(which) {
                let from = (BODIES - WORLD) as usize;
                let body = world.0[from..from + cut as usize].to_vec();
                world.put(SIZE - cut, &body);
                world.word(HEADERS + 8, SIZE.wrapping_sub(cut));
            } else if let Some(&pointer) = pointers.get(which - CUTS.len()) {
                if let Some(i) = [OBJECTS, TAGS, GAME_TIME]
                    .iter()
                    .position(|&g| g == pointer)
                {
                    globals[i] = SIZE;
                } else if pointer == DEFS + 0x1cc {
                    for i in 0..4 {
                        world.word(DEFS + i * 0x300 + 0x1cc, SIZE);
                    }
                } else {
                    world.word(pointer, SIZE);
                }
            } else {
                // The request itself.
                world.word(SP + 8, SIZE);
            }
            for (at, v) in [OBJECTS, TAGS, GAME_TIME].into_iter().zip(globals) {
                assert!(pair.ram.load(at, &v.to_le_bytes()));
                pair.mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
            }
            pair.load(&world);
            pair.walk(site, cpu, case, &mut seen);
        }
        assert!(seen.faults > 0, "{:#x}", site.entry);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn unmasked_exceptions_stop_where_the_original_does() {
    let image = crate::callback_abi::image();
    let mut pair = pair(image);
    for site in SITES {
        let entry = site.entry;
        if entry != 0x0e_dff0 && entry != 0x0e_a7c0 {
            continue;
        }
        let mut seen = Coverage::default();
        let mut r = Random(entry | 1);
        let mut world = World::new(&mut r);
        let mut cpu = inputs(entry, UNITS[0], &mut r, &mut world);
        if entry == 0x0e_dff0 {
            // A pending exception stops the first `fld`.
            world.word(BODIES + 0x168, 1.0f32.to_bits());
            cpu.x87.status = 0x8081;
            cpu.x87.control = 0x037e;
        } else {
            // A quiet NaN tick length raises invalid at `comiss`.
            world.byte(HEADERS + 3, 0);
            world.word(TIME + 4, 0x7fc0_0000);
            cpu.mxcsr = 0x1f00;
        }
        pair.load(&world);
        pair.walk(site, cpu, 0, &mut seen);
        assert_eq!(seen.raised, 1, "{entry:#x}");
        if entry == 0x0e_a7c0 {
            // MULSS consumes a denormal tick length before COMISS.
            world.byte(BODIES + 0x258, 1);
            world.word(TIME + 4, 1);
            // The guest Pentium III ignores DAZ. Only the mask suppresses #XM.
            for (mxcsr, raised) in [(0x1e80, 1), (0x1ec0, 1), (0x1f80, 0)] {
                let mut seen = Coverage::default();
                cpu.mxcsr = mxcsr;
                pair.load(&world);
                pair.walk(site, cpu, mxcsr, &mut seen);
                assert_eq!(seen.raised, raised);
                assert_eq!(seen.callees.contains(&COUNT_BOARDER), raised == 0);
            }
        }
    }
}
