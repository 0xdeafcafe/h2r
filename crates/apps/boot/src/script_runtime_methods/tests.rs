use super::*;
use ir::interp::Exit as Left;
use lifted::code::StepError;
use runtime::{
    Runner, Runtime,
    events::{GuestException, StopReason},
    guest::Permissions,
    runner::HARNESS_EXIT,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 33);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 3204);
    for site in SITES.iter() {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

#[test]
fn an_empty_string_is_the_true_cast() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x61_0000, 0x1000, Permissions::RW).unwrap();
    mem.write_bytes(0x61_0800, b"a\0", 1).unwrap();
    for (string, expected) in [(0x61_0900, 1), (0x61_0800, 0)] {
        let mut cpu = CpuAbi {
            esp: 0x61_0100,
            ..CpuAbi::default()
        };
        mem.set_u32(0x61_0100, HARNESS_EXIT).unwrap();
        mem.set_u32(0x61_0104, string).unwrap();
        assert!(string_to_boolean(&mut cpu, &mut mem, 0).is_ok());
        assert_eq!(cpu.eax & 0xff, expected);
        assert_eq!(cpu.esp, 0x61_0108);
    }
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const PLAYER_POOL: u32 = WORLD + 0x100;
const PLAYER_BITS: u32 = WORLD + 0x1c0;
const PLAYER_RECORDS: u32 = WORLD + 0x200;
const USERS: u32 = WORLD + 0xb00;
const OBJECT_POOL: u32 = WORLD + 0xc00;
const HEADERS: u32 = WORLD + 0xd00;
const OBJECT: u32 = WORLD + 0x1000;
const SCEN: u32 = WORLD + 0x2000;
const FLAGS: u32 = WORLD + 0x2400;
const SCENARIO_NAMES: u32 = WORLD + 0x2800;
const OPTION: u32 = WORLD + 0x2900;
const STRUCT: u32 = WORLD + 0x2a00;
const LIST_POOL: u32 = WORLD + 0x2b00;
const LIST_HEADS: u32 = WORLD + 0x2c00;
const REFERENCE_POOL: u32 = WORLD + 0x2d00;
const REFERENCES: u32 = WORLD + 0x2e00;
const NAME_OBJECTS: u32 = WORLD + 0x3000;
const TAG_TABLE: u32 = WORLD + 0x3c00;
const DEFINITION: u32 = WORLD + 0x3d00;
const SEQUENCES: u32 = WORLD + 0x3e00;
const RECORD: u32 = WORLD + 0x4000;
const SP: u32 = WORLD + 0x1_8000;
const CALLBACK: u32 = 0x29_fd40;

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

    /// -1 or a small index.
    fn index(&mut self) -> u32 {
        self.pick(&[u32::MAX, 0, 1, 2, 3])
    }

    /// -1 or an index past `after`, so that walks end.
    fn after(&mut self, after: u32) -> u32 {
        match self.next() % 4 {
            0 | 1 if after < 3 => after + 1 + self.next() % (3 - after),
            _ => u32::MAX,
        }
    }

    /// Ordinary, boundary and special singles.
    fn single(&mut self) -> u32 {
        let special = [
            0,
            0x8000_0000,
            1,
            0x7f80_0000,
            0xff80_0000,
            0x7fc0_0001,
            0x7f80_0001,
            1e30f32.to_bits(),
            1f32.to_bits(),
        ];
        match self.next() % 4 {
            0 => self.pick(&special),
            _ => ((self.next() % 4001) as f32 / 500.0 - 4.0).to_bits(),
        }
    }
}

type Writes = Vec<(u32, Vec<u8>)>;

fn word(at: u32, v: u32) -> (u32, Vec<u8>) {
    (at, v.to_le_bytes().to_vec())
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
        register[..4].copy_from_slice(&r.single().to_le_bytes());
    }
    let rounding = r.pick(&[0, 1, 2, 3]);
    cpu.mxcsr = 0x1f80 | rounding << 13;
    cpu.x87.control = 0x037f | (rounding as u16) << 10;
    cpu.x87.tag = r.pick(&[0xffff, 0xffff, 0xffff, 0]) as u16;

    for at in (SP - 0x400..SP + 0x100).step_by(4) {
        w.push(word(at, r.single()));
    }
    for (global, value) in [
        (PLAYERS, PLAYER_POOL),
        (PLAYER_GLOBALS, USERS),
        (OBJECTS, OBJECT_POOL),
        (SCENARIO, SCEN),
        (STRUCTURE, STRUCT),
        (TAGS, TAG_TABLE),
        (OPTIONS, OPTION),
        (LISTS, LIST_POOL),
        (LIST_REFERENCES, REFERENCE_POOL),
        (NAMES, NAME_OBJECTS),
        (SOUND_ENVIRONMENT, RECORD),
        (UP, RECORD),
        (FRAME, 2),
        (PLAYER_POOL + 0x24, 0x21c),
        (PLAYER_POOL + 0x38, r.next() % 5),
        (PLAYER_POOL + 0x44, PLAYER_RECORDS),
        (PLAYER_POOL + 0x48, PLAYER_BITS),
        (PLAYER_BITS, r.next() & 0xf),
        (OBJECT_POOL + 0x44, HEADERS),
        (SCEN + 0x48, r.next() % 4),
        (SCEN + 0x4c, SCENARIO_NAMES),
        (SCEN + 0x1e0, r.next() % 5),
        (SCEN + 0x1e4, FLAGS),
        (OPTION + 0xc, r.pick(&[4, 1, 2])),
        (STRUCT + 0x9c, r.next() % 4),
        (STRUCT + 0xa0, RECORD),
        (LIST_POOL + 0x44, LIST_HEADS),
        (REFERENCE_POOL + 0x24, 0xc),
        (REFERENCE_POOL + 0x44, REFERENCES),
        (DEFINITION + 0x38, r.pick(&[u32::MAX, 7])),
        (DEFINITION + 0x44, r.next() % 4),
        (DEFINITION + 0x48, SEQUENCES),
        (RECORD, r.pick(&[1, 2])),
        (RECORD + 0x14, r.pick(&[u32::MAX, 5])),
    ] {
        w.push(word(global, value));
    }
    for i in 0..4 {
        let player = PLAYER_RECORDS + i * 0x21c;
        w.push(word(player, r.next() & 0x7fff));
        w.push(word(player + 0x2c, r.index()));
        w.push(word(USERS + 0xc + 4 * i, r.index()));
        w.push(word(HEADERS + i * 12 + 8, OBJECT + i * 0x200));
        w.push(word(OBJECT + i * 0x200, i));
        w.push(word(OBJECT + i * 0x200 + 0x14, r.after(i)));
        w.push(word(TAG_TABLE + i * 16 + 8, DEFINITION));
        w.push(word(LIST_HEADS + i * 12 + 8, r.index()));
        // A reference is its object, then the next reference.
        w.push(word(REFERENCES + i * 12 + 4, r.index()));
        w.push(word(REFERENCES + i * 12 + 8, r.after(i)));
        w.push(word(SEQUENCES + i * 0x74 + 0x50, r.pick(&[0, 1])));
        w.push(word(SEQUENCES + i * 0x74 + 0x70, r.pick(&[0, 2, 3])));
    }
    for i in 0..8 {
        w.push(word(NAME_OBJECTS + 4 * i, r.index()));
    }
    for at in (FLAGS..FLAGS + 4 * 0x38).step_by(4) {
        w.push(word(at, r.single()));
    }
    for port in 0..4 {
        let base = PORTS + port * 0xc70;
        w.push(word(base, r.pick(&[0, 0x10])));
        w.push(word(base + 0x1f8, r.pick(&[u32::MAX, 0])));
        w.push(word(base + 0x18 + 0x5c, r.next()));
    }

    let mut args = [0; 4].map(|_: u32| r.next());
    let name = |r: &mut Random| r.pick(&[u32::MAX, 0, 1, 7, 0x280, 0x8000]);
    match entry {
        0x20_a000 => args[0] = r.pick(&[0, 1, 0x100]),
        0x20_a020 => args[0] = r.pick(&[0, 1, 0x1_0000]),
        0x20_a040 => args[0] = r.pick(&[RECORD + 4, RECORD + 0x100]),
        0x20_a0d0 | 0x20_a0f0 => args[0] = r.single(),
        0x20_a130 | 0x29_fd40 | 0x29_fd60 | 0x29_fd80 | 0x29_fdd0 => args[0] = name(r),
        0x20_a170 => args[0] = r.index(),
        0x29_fc00 => (cpu.eax, cpu.ecx) = (r.index(), r.index()),
        0x29_fe10 => args[0] = r.pick(&[0, 2, 3, u32::MAX]),
        0x29_ff60 => args[0] = CALLBACK,
        0x2a_0380 => cpu.esi = r.index(),
        0x2a_03d0 | 0x2a_0730 => cpu.ecx = r.index(),
        0x2a_04f0 => cpu.eax = r.index(),
        0x2a_0580 => cpu.esi = r.pick(&[1, 2]),
        0x2a_05f0 => cpu.eax = r.next() & 3,
        0x2a_0650 => {
            args[0] = r.index();
            cpu.edi = r.index();
        }
        0x2a_06a0 => cpu.edx = r.next() & 3,
        0x2a_07c0 => cpu.edi = r.index(),
        0x2a_0960 => cpu.ecx = r.index(),
        _ => {}
    }
    w.push(word(SP, HARNESS_EXIT));
    for (i, v) in args.into_iter().enumerate() {
        w.push(word(SP + 4 + 4 * i as u32, v));
    }
    (w, cpu)
}

/// What a fake callee does on its `n`th call of a case: registers and
/// argument bytes popped, as retail's `ret` does. Both sides run the same one.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> u32 {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    cpu.eax = r.pick(&[0, 1, 0x1100, 0x1101]);
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x2d7;
    cpu.eflags_defined = u32::MAX;
    match target {
        NEXT_OBJECT => cpu.eax = if n < 6 { r.pick(&[0, RECORD]) } else { 0 },
        FIRST_PLAYER | LIST_FIRST => cpu.eax = r.index(),
        BITMAP_CACHED => cpu.xmm[2] = [0x33; 16],
        _ => {}
    }
    match target {
        NAMED_LIST_NEW | FIRST_PLAYER | INSIDE_TRIGGER | LIST_FIRST | OBJECT_ORIGIN | DETACH
        | NAME_CONTAINS | REGION_STATE | LOCATION | BITMAP_CACHED | COLLECT
        | ENVIRONMENT_CHANGED => 0,
        LIST_ADD | DELETE_REFUSED | DELETE_OBJECT | NEXT_OBJECT | PREDICT_CLUSTER | CALLBACK
        | DAMAGE_DATA | DAMAGE_ONE => 4,
        PLACE_OBJECT | PREDICT_OBJECT | BITMAP_REQUEST | DAMAGE_AREA => 8,
        NEW_EFFECT | MARKER => 0xc,
        ORIENT | SET_REGION => 0x10,
        ATTACH_EFFECT => 0x14,
        DAMAGE_APPLY => 0x18,
        _ => panic!("no callee {target:#x}"),
    }
}

// Every register, flag, FPU and SSE word, callee boundary and byte of RAM
// against the lifted original, run through the installed override. The bodies
// with FPU instructions also run with exceptions unmasked or pending.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_script_runtime_method_matches_the_original() {
    let _retail = sim_objects::object_names::at(sim_objects::limits::ObjectLimits::RETAIL.names);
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
        if entry == 0x29_ff60 {
            fakes.push(CALLBACK);
        }
        // The cast table stores addresses; it calls none of them.
        if entry == 0x20_a1a0 {
            fakes.clear();
        }
        fakes.sort_unstable();
        fakes.dedup();
        // Runner checks execution at each transfer. Keep the fixture writable
        // so each case can restore the full image, including the code pages.
        for pc in std::iter::once(&entry).chain(site.resumes).chain(&fakes) {
            mem.protect_range(*pc & !0xfff, 0x1000, Permissions::RWX)
                .unwrap();
        }
        for &target in &fakes {
            let (calls, seed) = (calls.clone(), seed.clone());
            dispatch.register_override(target, "test callee", move |cpu, ctx, _| {
                let n = {
                    let mut calls = calls.lock().unwrap();
                    calls.push(*cpu);
                    calls.len() as u32 - 1
                };
                let pop = callee(target, cpu, n, seed.load(Ordering::Relaxed));
                ctx.memory().ret(cpu, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let floats = matches!(entry, 0x29_fc00 | 0x2a_05f0);
        for case in 1..=if floats { 1024u32 } else { 256 } {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (writes, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x2d7 };
            if case > 256 {
                cpu.x87.control &= !(r.next() as u16 & 0x3f);
                cpu.x87.status = r.pick(&[0, 0, 0, 0x8081]) as u16;
            }
            ram.bytes.copy_from_slice(&pristine);
            for (at, bytes) in writes {
                assert!(ram.load(at, &bytes), "{at:#x}");
            }
            rt.memory().write_bytes(0, &ram.bytes, 1).unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let mut steps = 0;
            let mut left = None;
            let expected = loop {
                steps += 1;
                assert!(steps < 100_000, "{entry:#x} case {case} runs on");
                let step = lifted::code::step_original(&mut code, &mut oracle, &mut ram);
                let mut at = lifted::cpu::from_interp(&oracle);
                let flow = match step {
                    Ok(flow) => flow,
                    Err(StepError::Exit(exit)) => {
                        left = Some(exit);
                        break at;
                    }
                    Err(e) => panic!("{entry:#x} case {case}: {e:?}"),
                };
                let target = match flow {
                    ir::interp::Flow::Return { target } if target == HARNESS_EXIT => break at,
                    ir::interp::Flow::Call { target, .. } => target,
                    _ => continue,
                };
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                let n = seen.len() as u32;
                seen.push(at);
                let pop = callee(target, &mut at, n, case);
                at.eip = resume;
                at.esp += 4 + pop;
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 200 }.run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            let same = match &left {
                None => matches!(event, Some(Event::HarnessExit)),
                Some(Left::Fault {
                    pc,
                    fault: ir::Fault::FpError,
                    ..
                }) => matches!(
                    event,
                    Some(Event::GuestException {
                        pc: at,
                        exception: GuestException::FpError { status },
                        ..
                    }) if at == pc && *status == expected.x87.status
                ),
                Some(Left::Stop { pc, .. }) => matches!(
                    event,
                    Some(Event::GeneratedStop {
                        pc: at,
                        reason: StopReason::Unmodelled,
                        ..
                    }) if at == pc
                ),
                Some(_) => false,
            };
            assert!(same, "{entry:#x} case {case}: {left:?}, {result:?}");
            assert_eq!(cpu, expected, "{entry:#x} case {case}");
            assert_eq!(*calls.lock().unwrap(), seen, "{entry:#x} case {case} calls");
            rt.memory().read_bytes(0, &mut actual, 1).unwrap();
            assert!(actual == ram.bytes, "{entry:#x} case {case} memory");
        }
    }
}
