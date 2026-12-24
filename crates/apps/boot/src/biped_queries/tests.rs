use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 25);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 2221);
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
fn the_second_push_fault_leaves_the_first_constraint_save_in_place() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x610000, 0x2000, Permissions::RW).unwrap();
    mem.set_u32(0x61107c, 0x611100).unwrap();
    mem.set_u32(0x611108, 0x611200).unwrap();
    mem.set_u32(0x61120c, 0x611300).unwrap();
    let mut cpu = CpuAbi {
        ecx: 0x611000,
        eax: 0,
        esp: 0x610004,
        esi: 0x12345678,
        edi: 0x87654321,
        ..CpuAbi::default()
    };
    assert!(constraint_rigid_bodies(&mut cpu, &mut mem).is_err());
    assert_eq!(cpu.esp, 0x610000);
    assert_eq!(mem.u32(cpu.esp).unwrap(), 0x12345678);
    assert_eq!((cpu.esi, cpu.edi), (0, 0x87654321));
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x70_0000;
const TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x1000;
const TAG_TABLE: u32 = WORLD + 0x2000;
const GLOBALS: u32 = WORLD + 0x3000;
const BSP: u32 = WORLD + 0x5000;
const SURFACES: u32 = WORLD + 0x5100;
const COMPONENT_ARRAY: u32 = WORLD + 0x6000;
const COMPONENT: u32 = WORLD + 0x7000;
const CONSTRAINTS: u32 = WORLD + 0x8000;
const LISTS: u32 = WORLD + 0x9000;
const BODIES: u32 = WORLD + 0x1_0000;
const DEFS: u32 = WORLD + 0x2_0000;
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
        w.word(GLOBALS + 0x1130, r.next());
        w.word(BSP + 0x2c, SURFACES);
        for i in 0..4 {
            w.word(SURFACES + i * 8 + 4, r.next());
        }
        w.word(COMPONENT_ARRAY + 0x44, COMPONENT);
        for i in 0..2 {
            let component = COMPONENT + i * 0xa0;
            w.word(component + 0x7c, CONSTRAINTS);
            w.word(component + 0x80, r.pick(&[0, 1, 3]));
        }
        for i in 0..3 {
            let constraint = CONSTRAINTS + 0x100 + i * 0x100;
            w.word(CONSTRAINTS + i * 12 + 8, constraint);
            for (side, off) in [(0, 0xc), (1, 0x10)] {
                let list = LISTS + (i * 2 + side) * 0x100;
                w.word(constraint + off, list);
                w.word(list + 0x30, list + 0x40);
                w.word(list + 0x34, r.pick(&[NONE, 0, 1, 3]));
                for n in 0..3 {
                    w.word(list + 0x40 + n * 8, r.pick(&[0x2001, 0x2002, 9]));
                    w.word(list + 0x44 + n * 8, r.pick(&[NONE, 5, 6]));
                }
            }
        }
        for i in 0..OBJECT_COUNT {
            let (body, def) = (BODIES + i * 0x1000, DEFS + i * 0x1000);
            // Links go up, so no chain cycles.
            let above = if i + 1 < OBJECT_COUNT {
                r.pick(&[NONE, 0xe000_0000 | (i + 1)])
            } else {
                NONE
            };
            w.word(HEADERS + i * 12 + 8, body);
            w.word(TAG_TABLE + i * 16 + 8, def);
            w.word(body, 0xf000_0000 | i);
            w.word(body + 0x14, above);
            w.byte(body + 0xaa, r.pick(&[0, 1, 2]));
            w.word(body + 0xb4, r.pick(&[0, 1]));
            w.word(body + 0xc0, r.next());
            w.byte(body + 0x10a, r.next());
            w.word(body + 0x134, r.next());
            w.word(body + 0x13c, r.pick(&[NONE, 5]));
            for off in [0x168, 0x16c, 0x170, 0x348] {
                w.word(body + off, r.next());
            }
            w.byte(body + 0x34b, r.pick(&[0, 1]));
            for off in [0x212, 0x213] {
                w.byte(body + off, r.pick(&[NONE, 0, 1, 2, 3]));
            }
            for n in 0..4 {
                w.word(body + 0x218 + n * 4, r.next());
            }
            w.word(body + 0x24c, r.pick(&[0xe000_0000, 0xe000_0001]));
            w.word(body + 0x354, r.pick(&[NONE, 1, 2]));
            w.word(body + 0x35c, r.pick(&[NONE, 1]));
            w.word(body + 0x360, r.pick(&[NONE, 7]));
            w.word(body + 0x390, r.pick(&[3, 4]));
            w.byte(body + 0x39d, r.pick(&[0, 3, 0x80]));
            w.byte(body + 0x3dc, r.pick(&[0, 1, 3, 6]));
            w.word(body + 0x3e4, r.pick(&[1, 2]));
            w.word(body + 0x3e8, r.pick(&[NONE, 1, 2]));
            w.byte(body + 0x3f8, r.pick(&[0, 1]));
            w.word(def + 0x1f0, r.next());
            w.word(def + 0x264, r.next());
        }
        w.word(SCRATCH + 0x40, r.pick(&[0, 2, 8]));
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
        ebx: unit,
        ebp: 0x6666,
        esi: unit,
        edi: 0x7777,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut stack = [
        unit,
        r.next(),
        r.next(),
        r.next(),
        r.next(),
        r.next(),
        r.next(),
    ];
    match entry {
        0x0d_c3a0 => {
            cpu.ecx = COMPONENT;
            cpu.eax = r.pick(&[0, 1, 2]);
            cpu.ebx = SCRATCH + 0x10;
            stack[0] = SCRATCH + 0x20;
        }
        0x0d_c580 => stack[1] = r.pick(&[3, 4]),
        0x0d_ee60 => {
            cpu.ebx = r.pick(&[0, 1]);
            stack[0] = r.pick(&[NONE, 0xe000_0002]);
        }
        0x0e_23e0 => {
            stack[4] = SCRATCH + 0x40;
            stack[5] = r.pick(&[1, 2, 3]);
        }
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
    let (out, other) = (cpu.esi, cpu.ebx);
    cpu.eax = r.pick(&[0, 1, NONE]);
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    let pop = match target {
        WORLD_POSITION => {
            return ([0, 4, 8].map(|off| (out + off, r.next())).to_vec(), 0);
        }
        CONSTRAINT_BODIES => {
            let sectors = [NONE, 1, 2, 3];
            return (vec![(arg, r.pick(&sectors)), (other, r.pick(&sectors))], 4);
        }
        SET_TRANSLATION => 0xc,
        CAN_MELEE | WEAPON_IN_SLOT => 8,
        SET_PHYSICS_STATE | SET_DEAD_PHYSICS_STATE | STOP_PHANTOM | DELETE_OBJECT | RESET => 4,
        BRING_TO_SAFETY => 0x1c,
        _ => 0,
    };
    (vec![], pop)
}

// Every register, flag and byte of the world against the lifted original,
// run through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_biped_query_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    for (at, v) in [
        (OBJECTS, TABLE),
        (TAGS, TAG_TABLE),
        (GAME_GLOBALS, GLOBALS),
        (STRUCTURE, BSP),
        (COMPONENTS, COMPONENT_ARRAY),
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
        for case in 1..=128u32 {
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
                let word = |i: usize| u32::from_le_bytes(ram.bytes[i..i + 4].try_into().unwrap());
                let (resume, arg) = (word(esp), word(esp + 4));
                let n = seen.len() as u32;
                seen.push(at);
                let (writes, pop) = callee(at.eip, &mut at, arg, n, case);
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
