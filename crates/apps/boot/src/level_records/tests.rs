use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 39);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 3590);
    for site in SITES {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

#[test]
fn a_flush_thread_with_nothing_to_do_gives_way_every_turn() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x51_0000, 0x8_0000, Permissions::RW).unwrap();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(FLUSH_THREAD, 9).unwrap();
    let mut cpu = CpuAbi { esp: WORLD + 0x100, ..CpuAbi::default() };
    let turn = wait_for_flush(&mut cpu, &mut mem, 0x21_3fa0).unwrap();
    assert_eq!(turn, TransferAbi::jump(0x21_3fa0));
    assert_eq!((mem.u8(0x55_bd20).unwrap(), cpu.esp), (1, WORLD + 0x100));
}

#[test]
fn inline_strcmp_leaves_retails_cursors() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x610000, 0x1000, Permissions::RW).unwrap();
    mem.write_bytes(0x610000, b"ab\0", 1).unwrap();
    mem.write_bytes(0x610100, b"ab\0", 1).unwrap();
    let mut cpu = CpuAbi {
        eax: 0x610000,
        esi: 0x610100,
        ..CpuAbi::default()
    };
    assert_eq!(compare(&mut cpu, &mem, Names::MapPair).unwrap(), 0);
    assert_eq!((cpu.eax, cpu.esi), (0x610002, 0x610102));
    mem.set_u8(0x610101, b'c').unwrap();
    (cpu.eax, cpu.esi) = (0x610000, 0x610100);
    assert_eq!(compare(&mut cpu, &mem, Names::MapPair).unwrap(), u32::MAX);
    assert_eq!((cpu.edx as u8, cpu.ebx as u8), (b'b', b'c'));
    assert_eq!((cpu.eax, cpu.esi), (0x610000, 0x610100));
}

#[test]
fn inline_strcmp_fault_preserves_the_load_before_the_right_operand() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    mem.write(WORLD, *b"ab").unwrap();
    mem.set_u8(WORLD + 0xfff, b'a').unwrap();
    for names in [Names::LevelPath, Names::MapPair, Names::FailedMap] {
        let failed = matches!(names, Names::FailedMap);
        let path = matches!(names, Names::LevelPath);
        let mut cpu = CpuAbi {
            eax: WORLD,
            ecx: WORLD,
            esi: WORLD + 0xfff,
            ..CpuAbi::default()
        };
        let fault = compare(&mut cpu, &mem, names).unwrap_err();
        assert_eq!(fault.addr, WORLD + 0x1000);
        let (byte, saved) = if failed {
            (cpu.eax, cpu.edx)
        } else {
            (cpu.edx, cpu.ecx)
        };
        assert_eq!(byte as u8, b'b');
        assert_eq!(saved as u8, if path { b'b' } else { b'a' });
        assert_eq!(cpu.esi, WORLD + 0xfff);
    }
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x64_0000;
const GAME: u32 = WORLD + 0x100;
const SCEN: u32 = WORLD + 0x400;
const CAMPAIGN: u32 = WORLD + 0x500;
const MULTI: u32 = WORLD + 0x800;
const CAMPAIGN_RECORDS: u32 = WORLD + 0x1000;
const MP_RECORDS: u32 = WORLD + 0x2000;
const ARRAY_A: u32 = WORLD + 0x5000;
const ARRAY_B: u32 = WORLD + 0x5100;
const OBJECT: u32 = WORLD + 0x5200;
const VTABLE: u32 = WORLD + 0x5300;
const TEXT: u32 = WORLD + 0x6000;
const TEXT2: u32 = WORLD + 0x6200;
const ITERATOR: u32 = WORLD + 0x7000;
const TAG_HEADER: u32 = WORLD + 0x7100;
const TAG_LIST: u32 = WORLD + 0x7200;
const FILTER: u32 = WORLD + 0x7400;
const BUFFER: u32 = WORLD + 0x8000;
const SP: u32 = WORLD + 0x2_0000;
const FREE: u32 = WORLD + 0x3_0000;

const NAMES: [&[u8]; 8] = [
    b"ascot\0",
    b"ascension\0",
    b"T:\\Zanz.MAP\0",
    b"w:\\ascot\0",
    b"z:\\maps\\ascot.map\0",
    b"t:x\0",
    b"maps\\ascot\0",
    b"\0",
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

    fn name(&mut self) -> &'static [u8] {
        NAMES[self.next() as usize % NAMES.len()]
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
    let mut args = [0; 4].map(|_: u32| r.next());
    // Distinct words around the stack show a stray write.
    for at in (SP - 0x600..SP + 0x40).step_by(4) {
        w.push(word(at, at.wrapping_mul(0x9e37_79b9)));
    }
    for at in (BUFFER..BUFFER + 0x400).step_by(4) {
        w.push(word(at, at.wrapping_mul(0x9e37_79b9)));
    }
    let loose = matches!(entry, 0x19_c4e0 | 0x19_c320);
    let game = if loose {
        r.pick(&[0, GAME, GAME, GAME])
    } else {
        GAME
    };
    let scen = if loose {
        r.pick(&[0, SCEN, SCEN, SCEN])
    } else {
        SCEN
    };
    w.push(word(GLOBALS, game));
    w.push(word(SCENARIO, scen));
    w.push(word(SCEN + 0x10, r.pick(&[1, 2])));
    w.push(word(GAME + 0x170, r.pick(&[0, 1, 1, 1])));
    w.push(word(GAME + 0x174, CAMPAIGN));
    w.push(word(GAME + 0x178, r.pick(&[0, 1, 1, 1])));
    w.push(word(GAME + 0x17c, r.pick(&[MULTI, MULTI, MULTI, 0])));
    w.push(word(CAMPAIGN, r.pick(&[0, 1, 3, 3])));
    w.push(word(CAMPAIGN + 4, CAMPAIGN_RECORDS));
    w.push(word(MULTI + 0x10, r.pick(&[0, 1, 3, 3])));
    w.push(word(MULTI + 0x14, MP_RECORDS));
    for i in 0..3 {
        let c = CAMPAIGN_RECORDS + i * 0x108;
        w.push(word(c, r.pick(&[1, 2])));
        w.push(word(c + 4, r.pick(&[u32::MAX, 0, 1, 5, 9])));
        w.push((c + 8, r.name().to_vec()));
        let m = MP_RECORDS + i * 0xc64;
        w.push(word(m, r.pick(&[u32::MAX, 0, 1, 5, 9])));
        w.push(word(m + 0xc4c, r.pick(&[u32::MAX, 0, 1])));
    }
    w.push((TEXT, r.name().to_vec()));
    w.push((TEXT2, r.name().to_vec()));
    for i in 0..8 {
        let at = FAILURES + i * 0x108;
        w.push((at, r.name().to_vec()));
        w.push(word(at + 0x100, r.pick(&[u32::MAX, 0, 1, 100])));
        w.push(word(at + 0x104, r.pick(&[0, 2, 3, 4])));
    }

    match entry {
        0x12_2c70 => {
            cpu.edi = ITERATOR;
            w.push(word(ITERATOR + 0xc, r.pick(&[0, 1, 3, 4])));
            w.push(word(ITERATOR + 0x10, r.pick(&[u32::MAX, 1, 2])));
            w.push(word(0x54_7f00, TAG_HEADER));
            w.push(word(TAG_HEADER + 0x18, r.pick(&[0, 1, 4])));
            // Index zero of a null table takes the empty-slot branch.
            w.push(word(0x4e_3b44, r.pick(&[TAG_LIST, TAG_LIST, 0])));
            for i in 0..4 {
                w.push(word(TAG_LIST + i * 16, r.pick(&[u32::MAX, 1, 2, 3])));
                w.push(word(TAG_LIST + i * 16 + 4, r.pick(&[u32::MAX, BUFFER])));
            }
            for i in 0..3 {
                w.push(word(FILTER + i * 4, r.pick(&[1, 2, 3])));
            }
        }
        0x19_bd50 => {
            w.push(word(MP_ARRAY, r.pick(&[0, ARRAY_A])));
            w.push(word(CAMPAIGN_ARRAY, r.pick(&[0, ARRAY_B])));
            w.push(word(ARRAY_A + 0x30, r.pick(&[0, OBJECT])));
            w.push(word(ARRAY_B + 0x30, r.pick(&[0, OBJECT])));
            w.push(word(OBJECT, VTABLE));
            w.push(word(VTABLE + 4, FREE));
        }
        0x19_c1d0 | 0x19_c670 => {
            w.push(word(MP_ARRAY, ARRAY_A));
            w.push(word(CAMPAIGN_ARRAY, ARRAY_B));
        }
        0x19_c320 => args[0] = TEXT,
        0x19_c4e0 => args[0] = r.pick(&[1, 2, 3]),
        0x19_c5f0 => args[0] = r.pick(&[u32::MAX, 0, 1, 5]),
        0x19_c7c0 | 0x19_c7d0 => {
            args[0] = r.pick(&[u32::MAX, 0, 1, 0x8000_0000]);
            args[1] = r.pick(&[u32::MAX, 0, 1, 0x7fff_ffff]);
        }
        0x19_c970 => cpu.eax = r.pick(&[u32::MAX, 1]),
        0x19_c9a0 => (args[0], args[1]) = (TEXT, TEXT2),
        0x19_c9e0 => cpu.esi = BUFFER,
        0x21_36c0 => {
            w.push(word(0x47_ff38, r.pick(&[u32::MAX, 7])));
            w.push(word(0x51_0838, r.pick(&[7, 8])));
            w.push(word(0x51_0a08, r.pick(&[0x2651, 1])));
        }
        0x21_3800 => (cpu.eax, cpu.ecx) = (BUFFER, TEXT),
        0x21_38f0 => (cpu.eax, args[0]) = (r.pick(&[0, 1, 3]), r.pick(&[0, 2, 3])),
        0x21_3fa0 => {
            w.push(word(FLUSH_THREAD, r.pick(&[0, 9])));
            // Clear, a live thread goes round again without a call.
            w.push((0x55_bd0c, vec![1]));
        }
        0x21_3fe0 | 0x21_4030 => {
            cpu.edi = r.pick(&[1, 2]);
            w.push(word(FLUSH_EVENT, r.pick(&[1, 2])));
            w.push(word(FLUSH_THREAD, r.pick(&[0, 9])));
        }
        0x21_4060 => cpu.ecx = TEXT,
        0x21_4100 => args[0] = TEXT,
        0x21_4990 => w.push(word(
            COPY_STATE,
            r.pick(&[0, 1, 0x10, 0x11, 0x12, u32::MAX]),
        )),
        0x21_49c0 => cpu.eax = r.pick(&[0, 1, 5]),
        0x21_4a60 => cpu.eax = TEXT,
        0x21_4ac0 => {
            cpu.eax = r.pick(&[u32::MAX, 0, 1, 5]);
            cpu.ebx = r.pick(&[u32::MAX, 0, 1, 5]);
        }
        0x21_4b80 => {
            cpu.eax = r.pick(&[0, 1, 2, 3, 4]);
            args[0] = r.pick(&[0, 0x100_0000, u32::MAX]);
            w.push(word(0x55_aca8, r.pick(&[u32::MAX, 0, 1, 3])));
        }
        0x21_4c30 | 0x21_4c70 => cpu.ecx = r.pick(&[0, 1, 2, 3, u32::MAX]),
        0x21_4c90 => cpu.esi = r.pick(&[u32::MAX, 0, 1, 2, 5, 6, 0x40]),
        0x21_4cc0 => {
            cpu.ecx = BUFFER;
            cpu.eax = r.pick(&[1, 0x10, 0x100]);
            cpu.ebx = r.pick(&[u32::MAX, 0, 1, 2, 5, 6, 0x40]);
        }
        0x21_4d40 => (cpu.eax, cpu.esi) = (TEXT, BUFFER),
        0x21_4db0 => (cpu.edi, cpu.ebx) = (TEXT, BUFFER),
        0x21_4e40 => (cpu.ecx, args[0]) = (TEXT, TEXT2),
        _ => {}
    }
    w.push(word(SP, HARNESS_EXIT));
    for (i, v) in args.into_iter().enumerate() {
        w.push(word(SP + 4 + 4 * i as u32, v));
    }
    (w, cpu)
}

/// What a fake callee does on its `n`th call of a case: registers, bytes
/// written and argument bytes popped. Both sides run the same one.
fn callee(entry: u32, target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> (Writes, u32) {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let esp = cpu.esp;
    let (edi, esi, ebx) = (cpu.edi, cpu.esi, cpu.ebx);
    cpu.eax = r.pick(&[0, 0x1100, 0x1101]);
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    let mut w: Writes = Vec::new();
    let pop = match target {
        0x12_2d00 => {
            cpu.eax = FILTER;
            0
        }
        0x21_3760 => {
            w.push((esp + 0x2c, vec![r.pick(&[0, 0, 1]) as u8]));
            w.push(word(esp + 0x20, r.pick(&[esi, 0])));
            0x18
        }
        SLEEP => {
            let offset = if entry == 0x21_49c0 { 0x12 } else { 0x14 };
            if n > 2 || r.next() & 1 == 0 {
                w.push((esp + offset, vec![1]));
            }
            0
        }
        0x1a_0f10 => {
            w.push((esp + 0x2a, vec![r.pick(&[0, 0, 1]) as u8]));
            w.push((esp + 0x2b, vec![r.pick(&[0, 1]) as u8]));
            w.push(word(esp + 0x2c, r.pick(&[0x800, 0x400])));
            0x18
        }
        FREE => 4,
        FIND_FIRST | DOWNLOADED_MAP | FIND_NEXT => {
            if n > 6 {
                cpu.eax = 0;
            }
            4
        }
        STRRCHR => {
            cpu.eax = r.pick(&[0, edi, edi + 2]);
            0
        }
        MP_LEVEL => {
            cpu.eax = MP_RECORDS + r.pick(&[0, 1, 2]) * 0xc64;
            if entry == 0x19_c970 && r.next() & 1 == 0 {
                cpu.eax = 0;
            }
            4
        }
        SCENARIO_LEVEL => 8,
        0x33_039a | 0x11_ca80 | OPEN_ALL | 0x21_3e90 | 0x12_d520 | 0x33_14b0 | VSNPRINTF
        | SPRINTF | DEBUG_PRINT => 0,
        DELETE_RANGE => 4,
        0x2d_2750 => {
            cpu.eax = r.pick(&[u32::MAX, 0x40]);
            0x1c
        }
        0x2d_2241 => {
            w.push(word(esp + 0x28, r.pick(&[0x800, 0x400])));
            0x14
        }
        HEADER_VERIFY => 0,
        0x2d_1f3a | 0x2d_6b6b | 0x2d_1d66 | 0x33_03f3 => 4,
        BUSY => {
            if n > 8 {
                cpu.eax = 0;
            }
            0
        }
        0x21_3e30 => {
            cpu.eax = r.pick(&[u32::MAX, 5]);
            0
        }
        0x21_41f0 => {
            if n > 2 {
                w.push(word(FLUSH_THREAD, 0));
            }
            0
        }
        0x12_d400 => 0x10,
        CANONICAL => {
            w.push((ebx, r.name().to_vec()));
            0
        }
        FAILED_MAP => {
            cpu.eax = r.pick(&[0, FAILURES, FAILURES + 0x108]);
            0
        }
        0x11_c920 => 0,
        0x33_1598 => {
            cpu.eax = r.pick(&[u32::MAX, 0, 1]);
            8
        }
        SLOT_SIZE => 0,
        NEWER_SLOT => 0,
        SLOT_PATH => 0,
        SNPRINTF => {
            w.push((esi, r.name().to_vec()));
            0
        }
        STRSTR => {
            cpu.eax = r.pick(&[0, 1, 3, 5]);
            0
        }
        STRTOK => {
            cpu.eax = r.pick(&[0, BUFFER + 3]);
            0
        }
        SHORT_PATH => {
            w.push((esi, r.name().to_vec()));
            0
        }
        _ => panic!("no callee {target:#x}"),
    };
    (w, pop)
}

// Every register, flag, callee boundary and byte of RAM against the lifted
// original, run through the installed override.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_level_record_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; SIZE as usize];
    // One runtime a site, so that a site which calls another meets a fake.
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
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
        if entry == 0x19_bd50 {
            fakes.push(FREE);
        }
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
                let (writes, pop) = callee(entry, target, cpu, n, seed.load(Ordering::Relaxed));
                let mut mem = ctx.memory();
                for (at, bytes) in writes {
                    mem.write_bytes(at, &bytes, 1)?;
                }
                mem.ret(cpu, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        for case in 1..=64u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (writes, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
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
            let expected = loop {
                steps += 1;
                assert!(steps < 100_000, "{entry:#x} case {case} runs on");
                // A call, or a tail jump out of the method, reaches a fake.
                let flow = lifted::code::step_original(&mut code, &mut oracle, &mut ram)
                    .unwrap_or_else(|e| panic!("{entry:#x} case {case}: {e:?}"));
                let mut at = lifted::cpu::from_interp(&oracle);
                let target = match flow {
                    ir::interp::Flow::Return { target } if target == HARNESS_EXIT => break at,
                    ir::interp::Flow::Call { target, .. } => target,
                    _ if matches!(at.eip, OPEN_ALL | 0x21_3e90) => at.eip,
                    _ => continue,
                };
                let esp = at.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[esp..esp + 4].try_into().unwrap());
                let n = seen.len() as u32;
                seen.push(at);
                let (writes, pop) = callee(entry, target, &mut at, n, case);
                for (to, bytes) in writes {
                    assert!(ram.load(to, &bytes));
                }
                at.eip = resume;
                at.esp += 4 + pop;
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
