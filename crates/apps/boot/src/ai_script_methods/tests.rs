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
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 1980);
    for site in SITES.iter() {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

#[test]
fn oversized_thread_table_yields_before_revisiting_a_slot() {
    let mut m = Guest::new();
    m.map_zeroed(WORLD, 0x4000, Permissions::RW).unwrap();
    let records = WORLD + 0x100;
    let bits = WORLD + 0x1000;
    m.set_u32(WORLD + 0x38, 0x1_0001).unwrap();
    m.set_u32(WORLD + 0x44, records).unwrap();
    m.set_u32(WORLD + 0x48, bits).unwrap();
    m.set_u32(bits + 0x2000, 1).unwrap();
    m.set_u32(records + 4, u32::MAX).unwrap();
    // A corrupt zero stride aliases thread 65536 to thread zero.
    let mut cpu = CpuAbi {
        ebx: WORLD,
        esp: WORLD + 0x3800,
        ..CpuAbi::default()
    };
    for _ in 0..2 {
        assert_eq!(
            thread_by_name(&mut cpu, &mut m, 0x20_9f40).unwrap(),
            TransferAbi::resume(0x20_9f40)
        );
        assert_eq!(
            (cpu.edi, cpu.esi, cpu.esp),
            (0x1_0000, 0x1_0000, WORLD + 0x3800)
        );
    }
}

#[test]
fn a_thread_pops_its_top_frame() {
    const BASE: u32 = 0x61_0000;
    let mut mem = Guest::new();
    mem.map_zeroed(BASE, 0x1000, Permissions::RW).unwrap();
    mem.map_zeroed(0x4f_9000, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(THREADS, BASE).unwrap();
    mem.set_u32(BASE + 0x44, BASE + 0x100).unwrap();
    mem.set_u32(BASE + 0x110, BASE + 0x800).unwrap();
    mem.set_u32(BASE + 0x800, BASE + 0x900).unwrap();
    mem.set_u32(BASE + 0xa00, HARNESS_EXIT).unwrap();
    let mut cpu = CpuAbi {
        eax: 0xabcd_0000,
        esp: BASE + 0xa00,
        ..CpuAbi::default()
    };
    assert!(stack_pop(&mut cpu, &mut mem, 0).is_ok());
    assert_eq!(mem.u32(BASE + 0x110).unwrap(), BASE + 0x900);
    assert_eq!(cpu.esp, BASE + 0xa04);
}

// Above the image: pools, records and stack.
const WORLD: u32 = 0x80_0000;
const SIZE: u32 = 0x82_0000;
const GLOBAL_POOL: u32 = WORLD + 0x100;
const THREAD_POOL: u32 = WORLD + 0x200;
const NODE_POOL: u32 = WORLD + 0x300;
const OBJECT_POOL: u32 = WORLD + 0x400;
const SCEN: u32 = WORLD + 0x600;
const HEADER_POOL: u32 = WORLD + 0x900;
const LIST_POOL: u32 = WORLD + 0x980;
const ACTOR_POOL: u32 = WORLD + 0xa00;
const HEADERS: u32 = WORLD + 0xb00;
const OBJECT: u32 = WORLD + 0xc00;
const BITS: u32 = WORLD + 0xd00;
const THREAD_BITS: u32 = WORLD + 0xf00;
const DEFINITIONS: u32 = WORLD + 0x1000;
const EXTERNAL_RECORDS: u32 = WORLD + 0x1200;
const VALUES: u32 = WORLD + 0x1300;
const SQUADS: u32 = WORLD + 0x1400;
const MEMBERS: u32 = WORLD + 0x1600;
const NODES: u32 = WORLD + 0x1a00;
const FRAMES: u32 = WORLD + 0x1b00;
const ENUMS: u32 = WORLD + 0x1c00;
const ITERATOR: u32 = WORLD + 0x1d00;
const ACTOR: u32 = WORLD + 0x1e00;
const LIST_RECORDS: u32 = WORLD + 0x1f00;
const OUT: u32 = WORLD + 0x2000;
const THREAD_RECORDS: u32 = WORLD + 0x3000;
const GLOBAL_RECORDS: u32 = WORLD + 0x5000;
const ACTOR_RECORDS: u32 = WORLD + 0x8000;
const SP: u32 = WORLD + 0x1_8000;

/// The global pool's indices in use: externals, then script globals.
const GLOBALS_IN_USE: u32 = FIRST_SCRIPT_GLOBAL + 3;
/// The bodies and their callees.
const CODE: [(u32, u32); 8] = [
    (0x11_c000, 0x1000),
    (0x16_b000, 0x1000),
    (0x1d_e000, 0x1000),
    (0x20_4000, 0x1000),
    (0x20_8000, 0x3000),
    (0x27_2000, 0x1000),
    (0x29_6000, 0x1000),
    (0x32_0000, 0x1000),
];
/// The image pages that hold the globals and tables a case writes.
const DATA: [u32; 6] = [
    0x44_5000, 0x47_0000, 0x47_3000, 0x4e_0000, 0x4f_5000, 0x4f_9000,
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

type Writes = Vec<(u32, Vec<u8>)>;

fn word(at: u32, v: u32) -> (u32, Vec<u8>) {
    (at, v.to_le_bytes().to_vec())
}

/// An AI reference: a group, a squad, an actor or a squad's member.
fn reference(r: &mut Random) -> u32 {
    let index = r.pick(&[0, 1]);
    match r.next() % 4 {
        0 => 0x4000_0000 | index,
        1 => index,
        2 => 0x8000_0000 | index,
        _ => 0xc000_0000 | r.pick(&[0, 1, 2]) << 16 | r.pick(&[0, 1, 2, 0x8000]),
    }
}

/// The globals, records and registers one case of `entry` reads.
fn case_of(entry: u32, r: &mut Random) -> (Writes, CpuAbi) {
    let mut w: Writes = Vec::new();
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: r.next(),
        ecx: r.next(),
        edx: r.next(),
        ebx: r.next(),
        ebp: r.next(),
        esi: r.next(),
        edi: r.next(),
        ..CpuAbi::default()
    };
    for register in &mut cpu.xmm {
        *register = [0x55; 16];
    }
    for at in (SP - 0x80..SP + 0x40).step_by(4) {
        w.push(word(at, r.next()));
    }
    for (global, value) in [
        (SCRIPT_GLOBALS, GLOBAL_POOL),
        (THREADS, THREAD_POOL),
        (SYNTAX, NODE_POOL),
        (OBJECTS, OBJECT_POOL),
        (SCENARIO, SCEN),
        (LIST_HEADERS, HEADER_POOL),
        (LISTS, LIST_POOL),
        (ACTORS, ACTOR_POOL),
        (DEFAULT_REAL, r.next()),
        (GLOBAL_POOL + 0x24, 8),
        (GLOBAL_POOL + 0x38, GLOBALS_IN_USE),
        (GLOBAL_POOL + 0x44, GLOBAL_RECORDS),
        (GLOBAL_POOL + 0x48, BITS),
        // Externals 1 to 3 and the script globals.
        (BITS, r.next() & 0xe),
        (
            BITS + (FIRST_SCRIPT_GLOBAL >> 5) * 4,
            r.next() & 0xe000_0000,
        ),
        (THREAD_POOL + 0x24, THREAD_STRIDE),
        (THREAD_POOL + 0x38, r.next() % 5),
        (THREAD_POOL + 0x44, THREAD_RECORDS),
        (THREAD_POOL + 0x48, THREAD_BITS),
        (THREAD_BITS, r.next() & 0xf),
        (NODE_POOL + 0x44, NODES),
        (OBJECT_POOL + 0x44, HEADERS),
        (SCEN + 0x160, 2),
        (SCEN + 0x164, SQUADS),
        (SCEN + 0x1bc, DEFINITIONS),
        (SCEN + 0x1c4, DEFINITIONS),
        (LIST_POOL + 0x44, LIST_RECORDS),
        (ACTOR_POOL + 0x24, ACTOR_STRIDE),
        (ACTOR_POOL + 0x44, ACTOR_RECORDS),
    ] {
        w.push(word(global, value));
    }
    let object = r.pick(&[0, 1, 2, 3]);
    for i in 0..4 {
        let kind = r.pick(&[0x1f, 0x31, 0x32, 0x37, 0x38, 0x25]);
        // External definitions for the delete, any type for the read.
        let external = if entry == 0x20_a2e0 {
            r.next() % 64
        } else {
            kind
        };
        let definition = EXTERNAL_RECORDS + 8 * i;
        let value = VALUES + 8 * i;
        w.push(word(EXTERNALS + 4 * i, definition));
        w.push(word(definition, external));
        w.push(word(definition + 4, r.pick(&[0, value, value])));
        w.push(word(value, r.next()));
        w.push(word(DEFINITIONS + 40 * i + 0x20, kind));
        w.push(word(HEADERS + 12 * i + 8, OBJECT + 16 * i));
        w.push(word(OBJECT + 16 * i + 4, r.pick(&[0, 0x1000_0000])));
        w.push(word(LIST_RECORDS + 12 * i + 4, r.pick(&[0, 0x1_0000])));
        w.push(word(LIST_RECORDS + 12 * i + 8, r.next()));
        let thread = THREAD_RECORDS + THREAD_STRIDE * i;
        let frame = FRAMES + 0x20 * i;
        let parent = FRAMES + 0x20 * ((i + 1) % 4) + 0x10;
        w.push(word(thread, r.next() & 0xff | r.pick(&[0, 0x300])));
        w.push(word(thread + 4, r.pick(&[u32::MAX, 0, 1, 2])));
        w.push(word(thread + 8, r.pick(&[u32::MAX, 0, 5])));
        w.push(word(thread + 0xc, r.next()));
        w.push(word(thread + 0x10, frame));
        w.push(word(frame, r.pick(&[0, parent])));
        w.push(word(frame + 4, r.pick(&[u32::MAX, 0, 1])));
        w.push(word(parent, r.next()));
        w.push(word(parent + 4, r.pick(&[u32::MAX, 0, 1])));
        w.push(word(NODES + 20 * i, r.pick(&[0x15_0000, 0x14_0000])));
    }
    for index in [
        1,
        2,
        3,
        FIRST_SCRIPT_GLOBAL,
        FIRST_SCRIPT_GLOBAL + 1,
        FIRST_SCRIPT_GLOBAL + 2,
    ] {
        let record = GLOBAL_RECORDS + 8 * index;
        w.push(word(record, r.next() & 0xffff));
        w.push(word(record + 4, r.pick(&[u32::MAX, object, object, 1, 2])));
    }
    for squad in 0..2 {
        let record = SQUADS + 0x74 * squad;
        w.push(word(record + 0x48, r.next() % 3));
        w.push(word(record + 0x4c, MEMBERS + 0x100 * squad));
        for member in 0..2 {
            w.push(word(MEMBERS + 0x100 * squad + 0x64 * member, r.next() % 2));
        }
    }
    for i in 0..2 {
        w.push(word(ACTOR_RECORDS + ACTOR_STRIDE * i, r.next() & 0xffff));
    }
    w.push(word(ACTOR + 0x38, r.next() % 2));
    for i in 0..4 {
        w.push(word(ITERATOR + 4 * i, r.pick(&[u32::MAX, 0, 1])));
    }

    let mut args = [r.next(), r.next(), r.next(), r.next()];
    let global = |r: &mut Random| r.pick(&[1, 2, 3, 0x8000, 0x8001, 0x8002, 0x8003, 0xffff_8001]);
    match entry {
        0x20_8cc0 | 0x20_8da0 => args = [args[0], args[1], OUT, 1 + r.next() % 16],
        0x20_8dd0 => {
            let kind = r.pick(&[0, 1]);
            for i in 0..2 {
                w.push(word(ENUM_NAMES + 8 * i, ENUMS + 16 * i));
                w.push(word(ENUMS + 16 * i, r.next()));
                w.push(word(ENUMS + 16 * i + 4, r.next()));
            }
            args = [kind, r.pick(&[0, 1]), OUT, 1 + r.next() % 16];
        }
        0x20_95e0 => args[0] = object,
        0x20_9bc0 => cpu.esi = r.pick(&[0x8001, 0x8002, 0, 1]),
        0x20_9c60 => cpu.eax = r.next() & 0xffff_0000 | r.next() % 4,
        0x20_9c80 => args[0] = r.next() % 4,
        0x20_9e70 => cpu.ebx = r.next() & 0xffff_0000 | r.next() % 3,
        0x20_a2e0 => cpu.eax = global(r),
        0x27_2b70 => cpu.ecx = reference(r),
        0x27_2d90 => (cpu.ecx, cpu.esi) = (reference(r), ITERATOR),
        0x27_2e20 => cpu.esi = ITERATOR,
        _ => {}
    }
    w.push(word(SP, HARNESS_EXIT));
    for (i, v) in args.into_iter().enumerate() {
        w.push(word(SP + 4 + 4 * i as u32, v));
    }
    (w, cpu)
}

/// What a fake callee does on its `n`th call of a case. Both sides run the
/// same one; all of them return with a plain `ret`. Iterators end.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    cpu.eax = match target {
        DATUM_NEXT_INDEX if n < 6 => r.pick(&[u32::MAX, n % 4]),
        DATUM_NEXT_INDEX => u32::MAX,
        SQUAD_ITERATOR_NEXT | GROUP_ITERATOR_NEXT if n < 8 => r.pick(&[0, ACTOR]),
        SQUAD_ITERATOR_NEXT | GROUP_ITERATOR_NEXT => 0,
        _ => r.pick(&[0, 1, 0x100, u32::MAX]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x2d7;
    cpu.eflags_defined = u32::MAX;
}

// Every register and flag, callee boundary and byte of RAM against the lifted
// original, run through the installed override.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_ai_script_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; SIZE as usize];
    // One runtime a site, so that a site which calls another meets a fake.
    for site in SITES.iter() {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &pristine, 1).unwrap();
        for (va, len) in CODE {
            mem.protect_range(va, len, Permissions::RX).unwrap();
        }
        let roots = [Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<CpuAbi>::new()));
        let seed = Arc::new(AtomicU32::new(0));
        let mut fakes = site.targets.to_vec();
        fakes.sort_unstable();
        fakes.dedup();
        for &target in &fakes {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let n = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(*cpu);
                    calls.len() as u32 - 1
                };
                callee(target, cpu, n, seed.load(Ordering::Relaxed));
                ctx.memory().ret(cpu, 0)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        for case in 1..=1024u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (writes, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x2d7 };
            ram.bytes.copy_from_slice(&pristine);
            for (at, bytes) in writes {
                assert!(at >= WORLD || DATA.contains(&(at & !0xfff)), "{at:#x}");
                assert!(ram.load(at, &bytes), "{at:#x}");
            }
            // The code pages are read-only; only data is written.
            for page in DATA {
                let range = page as usize..page as usize + 0x1000;
                rt.memory().write_bytes(page, &ram.bytes[range], 1).unwrap();
            }
            rt.memory()
                .write_bytes(WORLD, &ram.bytes[WORLD as usize..], 1)
                .unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let mut steps = 0;
            let expected = loop {
                steps += 1;
                assert!(steps < 200_000, "{entry:#x} case {case} runs on");
                let step = lifted::code::step_original(&mut code, &mut oracle, &mut ram);
                let mut at = lifted::cpu::from_interp(&oracle);
                let flow = match step {
                    Ok(flow) => flow,
                    Err(e) => panic!("{entry:#x} case {case}: {e:?}"),
                };
                // A callee is reached by CALL or by a tail JMP.
                let target = match flow {
                    ir::interp::Flow::Return { target } if target == HARNESS_EXIT => break at,
                    ir::interp::Flow::Call { target, .. }
                    | ir::interp::Flow::Jump { target, .. }
                        if fakes.contains(&target) =>
                    {
                        target
                    }
                    _ => continue,
                };
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                let n = seen.len() as u32;
                at.eip = target;
                seen.push(at);
                callee(target, &mut at, n, case);
                at.eip = resume;
                at.esp += 4;
                if resume == HARNESS_EXIT {
                    break at;
                }
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 200 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{entry:#x} case {case}: {result:?}"
            );
            assert_eq!(cpu, expected, "{entry:#x} case {case}");
            assert_eq!(*calls.lock().unwrap(), seen, "{entry:#x} case {case} calls");
            rt.memory().read_bytes(0, &mut actual, 1).unwrap();
            assert!(actual == ram.bytes, "{entry:#x} case {case} memory");
        }
    }
}
