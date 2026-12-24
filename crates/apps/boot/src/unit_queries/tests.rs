use super::*;
use runtime::{
    Event, ExecCtx, Runner, Runtime,
    guest::{FaultReason, Permissions},
    runner::HARNESS_EXIT,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 36);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 3066);
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
fn a_cycle_of_guest_links_faults_instead_of_spinning() {
    const BODY: u32 = 0x60_2000;
    const ITERATOR: u32 = 0x60_3000;
    const UNIT: u32 = 0xe000_0000;
    let mut mem = Guest::new();
    mem.map_zeroed(OBJECTS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(0x60_0000, 0x1_0000, Permissions::RW)
        .unwrap();
    // One scenery object that is its own child, sibling and weapon holder.
    for (at, v) in [
        (OBJECTS, 0x60_0000),
        (0x60_0044, 0x60_1000),
        (0x60_1008, BODY),
        (BODY + 0xc, UNIT),
        (BODY + 0x10, UNIT),
        (BODY + 0x24c, UNIT),
        (BODY + 0xaa, 2),
        (ITERATOR + 0xc, UNIT),
    ] {
        mem.set_u32(at, v).unwrap();
    }
    let walks: [(Run, u32); 3] = [
        (ultimate_weapon_control_unit, BODY + 0x24c),
        (seat_occupant, BODY + 0xc),
        (passengers_next, ITERATOR + 0xc),
    ];
    for (walk, link) in walks {
        let mut cpu = CpuAbi {
            esp: 0x60_8000,
            eax: UNIT,
            ecx: UNIT,
            esi: ITERATOR,
            ..CpuAbi::default()
        };
        let fault = walk(&mut cpu, &mut mem).unwrap_err();
        assert_eq!(
            (fault.addr, fault.reason),
            (link, FaultReason::InvalidOperation)
        );
    }
}

#[test]
fn flags_follow_the_instruction() {
    let run = |op: fn(&mut CpuAbi)| {
        let mut cpu = CpuAbi {
            eflags: 2,
            ..CpuAbi::default()
        };
        op(&mut cpu);
        (cpu.eflags & !2, !cpu.eflags_defined)
    };
    assert_eq!(run(|c| cmp(c, 4, 4, 32)), (ZF | PF, 0));
    assert_eq!(run(|c| cmp(c, 0, 1, 16)), (CF | PF | AF | SF, 0));
    assert_eq!(run(|c| drop_result(add(c, 0x7f, 1, 8))), (AF | SF | OF, 0));
    assert_eq!(run(|c| drop_result(logic(c, 0, 8))), (ZF | PF, AF));
    assert_eq!(
        run(|c| drop_result(shift(c, 0x1000_0000, 4, true))),
        (CF | ZF | PF, AF | OF)
    );
}

fn drop_result(_: u32) {}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x1000;
const TAG_TABLE: u32 = WORLD + 0x2000;
const GLOBALS: u32 = WORLD + 0x3000;
const BODIES: u32 = WORLD + 0x1_0000;
const DEFS: u32 = WORLD + 0x2_0000;
const SEATS: u32 = WORLD + 0x3_0000;
const LIMITS: u32 = WORLD + 0x3_8000;
const SCRATCH: u32 = WORLD + 0x4_0000;
const SP: u32 = WORLD + 0x8_0800;
const OBJECT_COUNT: u32 = 4;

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

    /// A handle above `slot`, so every chain ends, or none.
    fn above(&mut self, slot: u32) -> u32 {
        let next = slot + 1 + self.next() % 2;
        if next < OBJECT_COUNT && self.next() % 4 != 0 {
            0xe000_0000 | next
        } else {
            NONE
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

    fn new(r: &mut Random) -> Self {
        let mut w = World(vec![0; (SIZE - WORLD) as usize]);
        // Distinct words under the stack and in the out buffer show a stray
        // or missing write.
        for at in (SP - 0x200..SP + 0x40)
            .chain(SCRATCH..SCRATCH + 0x100)
            .step_by(4)
        {
            w.word(at, at.wrapping_mul(0x9e37_79b9));
        }
        w.word(TABLE + 0x44, HEADERS);
        w.put(GLOBALS + 0xc, &[r.pick(&[1, 4]) as u8]);
        for i in 0..OBJECT_COUNT {
            let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x1000);
            w.word(HEADERS + i * 12 + 8, body);
            w.word(TAG_TABLE + i * 16 + 8, def);
            w.word(body, 0xf000_0000 | i);
            w.word(body + 4, r.next());
            for off in [0xc, 0x10, 0x14, 0x248, 0x24c, 0x218, 0x21c, 0x220, 0x224] {
                let link = r.above(i);
                w.word(body + off, link);
            }
            w.put(body + 0xaa, &[r.pick(&[0, 1, 2]) as u8]);
            w.word(body + 0xd4, r.pick(&[NONE, 5]));
            w.half(body + 0x12a, 0x400);
            w.word(body + 0x12c, r.pick(&[NONE, 7]));
            w.half(body + 0x1fc, r.pick(&[NONE, 0, 1]));
            let hands = [NONE, 0, 1, 2, 3];
            w.put(body + 0x212, &[r.pick(&hands) as u8, r.pick(&hands) as u8]);
            w.word(body + 0x23c, r.next());
            w.word(body + 0x240, r.next());
            w.word(body + 0x2a8, r.pick(&[3, 4]));
            w.half(body + 0x33e, 0x500);
            w.word(body + 0x400, r.pick(&[NONE, 1]));
            w.half(body + 0x406, r.pick(&[NONE, 2]));
            w.word(body + 0x468, r.pick(&[NONE, 2]));
            let states = [0x0d00_0042, 0x0c00_0043, 0x0600_008c, 9];
            w.word(body + 0x47c, r.pick(&states));
            w.word(body + 0x538, r.pick(&[11, 12]));
            w.word(def + 0xbc, r.next());
            w.word(def + 0x12c, r.next());
            w.word(def + 0x1c8, 2);
            w.word(def + 0x1cc, SEATS);
            w.word(def + 0x2c0, r.pick(&[NONE, 0, 1]));
            w.word(def + 0x2c4, LIMITS);
        }
        for seat in 0..2 {
            w.word(SEATS + seat * 0xb0, r.next());
            w.half(SEATS + seat * 0xb0 + 0x3e, r.pick(&[0, 1]));
        }
        w.half(LIMITS + 0xa, 3);
        w.half(LIMITS + 0xc, 5);
        w
    }
}

/// The registers and stack arguments each entry reads.
fn inputs(entry: u32, r: &mut Random, w: &mut World) -> CpuAbi {
    let unit = r.pick(&[0xe000_0000, 0xe000_0001]);
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: unit,
        ecx: unit,
        edx: unit,
        ebx: 0x5555,
        ebp: 0x6666,
        esi: SCRATCH,
        edi: SCRATCH + 0x40,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut stack = [r.next(), r.next()];
    match entry {
        0x0c6ef0 => cpu.edx = SCRATCH,
        0x0c8f60 => stack[0] = r.pick(&[NONE, 0, 1]),
        0x0c9200 => {
            cpu.edi = unit;
            stack[0] = r.pick(&[0, 1]);
        }
        0x0cb6d0 => cpu.eax = r.pick(&[unit, unit, NONE]),
        0x0cb7e0 | 0x0d0930 => cpu.eax = SCRATCH,
        0x0cbd50 | 0x0cdff0 => cpu.ecx = r.pick(&[0, 1, 0xffff]),
        0x0cc750 | 0x0cc7b0 => cpu.ecx = r.pick(&[0, 1, 2, 0xffff]),
        0x0cccd0 => cpu.edx = r.pick(&[0, 1]),
        0x0cd5c0 => stack[0] = r.pick(&[0xf000_0001, 0xf000_0003]),
        0x0ceea0 => stack = [unit, r.pick(&[3, 4])],
        0x0d0590 => cpu.ecx = SCRATCH,
        0x0d05c0 => w.word(SCRATCH + 0xc, r.pick(&[unit, NONE])),
        0x0d0980 => stack[0] = unit,
        0x0d0b70 => {
            stack[0] = r.pick(&[0, 1, 2, 3]);
            cpu.esi = r.pick(&[NONE, 1, 4, 9]);
            cpu.edi = r.pick(&[NONE, 1, 4, 9]);
        }
        0x0d0dc0 => stack[0] = r.pick(&[11, 12]),
        _ => {}
    }
    w.word(SP, HARNESS_EXIT);
    w.word(SP + 4, stack[0]);
    w.word(SP + 8, stack[1]);
    cpu
}

/// What a fake callee does on its `n`th call of a case: registers, words
/// written and argument bytes popped. Both sides run the same one.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> (Vec<(u32, u32)>, u32) {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let (iterator, marker, out, unit) = (cpu.edx, cpu.ebx, cpu.edx, cpu.edi);
    cpu.eax = 0;
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    match target {
        OBJECT_MARKER => (
            [0x60, 0x64, 0x68]
                .map(|off| (marker + off, r.next()))
                .to_vec(),
            12,
        ),
        OBJECT_WAKE => (vec![], 8),
        OBJECT_TRY_AND_GET => {
            cpu.eax = r.pick(&[0, BODIES + 0x2000]);
            (vec![], 4)
        }
        PASSENGERS_NEXT => {
            cpu.eax = u32::from(n < 4);
            let found = r.pick(&[unit, 0xe000_0003]);
            let seat = r.pick(&[NONE, 0, 1]);
            (vec![(iterator + 0xc, found), (iterator + 0x14, seat)], 0)
        }
        ACCELERATION_ORIGIN => {
            cpu.eax = r.pick(&[0, 1]);
            (
                [0x28, 0x2c, 0x30].map(|off| (out + off, r.next())).to_vec(),
                8,
            )
        }
        _ => (vec![], 0),
    }
}

// Every register, flag and byte of the world against the lifted original,
// run through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_unit_query_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [(OBJECTS, TABLE), (TAGS, TAG_TABLE), (GAME_GLOBALS, GLOBALS)] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let calls = Arc::new(Mutex::new(Vec::<CpuAbi>::new()));
    let seed = Arc::new(AtomicU32::new(0));
    let mut fakes: Vec<_> = targets().collect();
    fakes.sort_unstable();
    fakes.dedup();
    for target in fakes {
        let (calls, seed) = (calls.clone(), seed.clone());
        dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
            let n = {
                let mut calls = calls.lock().unwrap();
                calls.push(*cpu);
                calls.len() as u32 - 1
            };
            let (writes, pop) = callee(target, cpu, n, seed.load(Ordering::Relaxed));
            let mut mem = ctx.memory();
            for (at, v) in writes {
                mem.set_u32(at, v)?;
            }
            mem.ret(cpu, pop)
        });
    }
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; (SIZE - WORLD) as usize];
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        for case in 1..=64u32 {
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
                let transfer = lifted::code::segment(&mut code, &mut oracle, &mut ram, 500)
                    .unwrap_or_else(|e| panic!("{entry:#x} case {case}: {e:?}"));
                let mut at = lifted::cpu::from_interp(&oracle);
                if transfer == TransferAbi::ret(HARNESS_EXIT) {
                    break at;
                }
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                let n = seen.len() as u32;
                seen.push(at);
                let (writes, pop) = callee(transfer.target_pc, &mut at, n, case);
                for (to, v) in writes {
                    assert!(ram.load(to, &v.to_le_bytes()));
                }
                at.eip = resume;
                at.esp += 4 + pop;
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 40 }.run(&mut cpu, &mut ctx, entry);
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
