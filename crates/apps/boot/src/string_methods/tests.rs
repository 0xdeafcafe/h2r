use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 17);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 2090);
    for site in SITES.iter() {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

#[test]
fn utf8_round_trips_through_utf16() {
    const BASE: u32 = 0x61_0000;
    const SP: u32 = BASE + 0x800;
    let mut mem = Guest::new();
    mem.map_zeroed(BASE, 0x1000, Permissions::RW).unwrap();
    // `é` and `€`.
    let text = [0xc3, 0xa9, 0xe2, 0x82, 0xac, 0];
    mem.write_bytes(BASE, &text, 1).unwrap();
    let mut cpu = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    for (i, v) in [HARNESS_EXIT, BASE, BASE + 0x100, 8]
        .into_iter()
        .enumerate()
    {
        mem.set_u32(SP + 4 * i as u32, v).unwrap();
    }
    assert!(utf8_to_wide(&mut cpu, &mut mem, 0).is_ok());
    assert_eq!(cpu.esp, SP + 0x10);
    assert_eq!(mem.u16(BASE + 0x100).unwrap(), 0xe9);
    assert_eq!(mem.u16(BASE + 0x102).unwrap(), 0x20ac);
    assert_eq!(mem.u16(BASE + 0x104).unwrap(), 0);

    for (unit, expected) in [(0xe9, &text[..2]), (0x20ac, &text[2..5])] {
        cpu.esp = SP;
        cpu.edi = unit;
        cpu.eax = BASE + 0x200;
        mem.set_u32(SP + 4, 8).unwrap();
        assert!(encode_utf8(&mut cpu, &mut mem, 0).is_ok());
        assert_eq!(cpu.eax as usize, expected.len());
        let mut out = vec![0; expected.len()];
        mem.read_bytes(BASE + 0x200, &mut out, 1).unwrap();
        assert_eq!(out, expected);
    }
}

// Above the image: stack, strings and outputs.
const WORLD: u32 = 0x80_0000;
const SIZE: u32 = 0x82_0000;
const TEXT: u32 = WORLD + 0x1000;
const OTHER: u32 = WORLD + 0x2000;
const OUT: u32 = WORLD + 0x3000;
const RANGES: u32 = WORLD + 0x4000;
const SP: u32 = WORLD + 0x1_8000;
/// The bodies, then their library callees.
const CODE: [(u32, u32); 2] = [(0x13_f000, 0x2000), (0x32_0000, 0x1_2000)];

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

    /// A character on or beside a class boundary, or any.
    fn character(&mut self) -> u32 {
        let edge = self.pick(&[
            0, 0x21, 0x41, 0x5b, 0x5d, 0x61, 0x7a, 0x7c, 0x7f, 0x80, 0xb0, 0xb7, 0xe9, 0xf3, 0x7ff,
            0x1100, 0x11ff, 0x2014, 0x201d, 0x2032, 0x2103, 0x3000, 0x3008, 0x300f, 0x301f, 0x3061,
            0x3085, 0x30a1, 0x30e3, 0x30fc, 0xd7af, 0xe000, 0xf8ff, 0xf900, 0xfaff, 0xfe50, 0xfe5b,
            0xff00, 0xff09, 0xff1f, 0xff5d, 0xff9f, 0xffdc, 0xffff, 0x1_f600, 0x1f_ffff, 0x20_0000,
        ]);
        match self.next() % 4 {
            0 => self.next() % 0x110,
            1 => self.next() & 0xffff,
            _ => edge.wrapping_add(self.next() % 5).wrapping_sub(2),
        }
    }
}

type Writes = Vec<(u32, Vec<u8>)>;

fn word(at: u32, v: u32) -> (u32, Vec<u8>) {
    (at, v.to_le_bytes().to_vec())
}

/// A terminated string of at most `most` units.
fn wide(r: &mut Random, at: u32, most: u32) -> (u32, Vec<u8>) {
    let n = r.next() % (most + 1);
    let mut bytes = Vec::new();
    for _ in 0..n {
        bytes.extend((r.character() as u16).max(1).to_le_bytes());
    }
    bytes.extend([0, 0]);
    (at, bytes)
}

/// Terminated bytes, mostly well formed UTF-8.
fn narrow_text(r: &mut Random, at: u32) -> (u32, Vec<u8>) {
    let mut bytes = Vec::new();
    for _ in 0..r.next() % 12 {
        match char::from_u32(r.character()) {
            Some(c) if c != '\0' && r.next() % 8 != 0 => {
                bytes.extend(c.encode_utf8(&mut [0; 4]).as_bytes())
            }
            _ => bytes.push((r.next() as u8).max(1)),
        }
    }
    // A cut sequence must still find a terminator.
    bytes.extend([0; 4]);
    (at, bytes)
}

/// The globals, strings and registers one case of `entry` reads.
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
    for at in (SP - 0x80..SP + 0x40).step_by(4) {
        w.push(word(at, r.next()));
    }
    w.push(word(ESCAPE_TIME, r.pick(&[0, 100, u32::MAX])));
    let mut args = [r.next(), r.next(), r.next()];
    let capacity = |r: &mut Random| r.pick(&[u32::MAX, 0, 1, 2, 3, 8, 64]);
    match entry {
        0x13_fa70 => {
            w.push(wide(r, OUT, 6));
            w.push(wide(r, TEXT, 6));
            (cpu.eax, cpu.edx, cpu.ecx) = (OUT, TEXT, capacity(r));
        }
        0x13_fac0 => (cpu.edi, cpu.esi) = (OUT, 1 + r.next() % 16),
        0x13_fae0 => {
            w.push(wide(r, TEXT, 8));
            (cpu.eax, cpu.ecx) = (TEXT, capacity(r));
        }
        0x13_fb70 => (cpu.edi, cpu.esi) = (OUT, 1 + r.next() % 16),
        0x13_fb90 => {
            w.push(wide(r, TEXT, 8));
            (cpu.eax, cpu.ecx, cpu.edx) = (TEXT, OUT, capacity(r));
        }
        0x13_fbd0 => {
            cpu.edx = r.pick(&[0, 0x6c, 0x72, 0x63, 0x6e, 0x74, 0x7c, 0x78, 0x1_006c]);
            cpu.edi = OUT;
        }
        0x13_fc90 => {
            w.push(narrow_text(r, TEXT));
            (cpu.edx, cpu.ecx, cpu.eax) = (TEXT, OUT, capacity(r));
        }
        0x13_fcd0 => {
            let mut next = 0;
            let count = r.next() % 6;
            for i in 0..6 {
                let first = next + 1 + r.next() % 8;
                next = first + r.next() % 4;
                w.push(word(RANGES + 4 * i, first | next << 16));
            }
            cpu.ecx = count;
            args = [r.next() % (next + 4), RANGES, 0];
        }
        0x13_fd20 => args = [r.pick(&[0, 0x41]), r.character(), 0],
        0x13_fd90 | 0x13_fde0 | 0x14_0260 => args[0] = r.character(),
        0x14_0420 => cpu.ecx = r.character(),
        0x14_0440 => {
            w.push(narrow_text(r, TEXT));
            args = [TEXT, OUT, capacity(r)];
        }
        0x14_05a0 => {
            cpu.edi = r.character();
            cpu.eax = OUT;
            args[0] = capacity(r);
        }
        0x14_0650 => {
            w.push(wide(r, OTHER, 8));
            cpu.eax = OTHER;
            args = [OUT, capacity(r), 0];
        }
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
    cpu.eax = match target {
        TICKS => r.pick(&[0, 100, 101, u32::MAX]),
        // The encoder's answer; a length over what is left is clipped.
        ENCODE_UTF8 => r.pick(&[0, 1, 2, 3, 4]),
        _ => r.pick(&[0, 1, 0x100]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x2d7;
    cpu.eflags_defined = u32::MAX;
    match target {
        STRNCPY_WIDE | VSNPRINTF_WIDE | TICKS => 0,
        NON_BEGINNING | NON_ENDING | EAST_ASIAN | ENCODE_UTF8 => 4,
        IN_LIST => 8,
        _ => panic!("no callee {target:#x}"),
    }
}

// Every register and flag, callee boundary and byte of RAM against the lifted
// original, run through the installed override.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_string_method_matches_the_original() {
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
                let pop = callee(target, cpu, n, seed.load(Ordering::Relaxed));
                ctx.memory().ret(cpu, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        // The class tests have a case for most characters.
        let cases = if matches!(entry, 0x13_fde0 | 0x14_0260) {
            8192u32
        } else {
            512
        };
        for case in 1..=cases {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (writes, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0x2d7 };
            ram.bytes.copy_from_slice(&pristine);
            for (at, bytes) in writes {
                assert!(ram.load(at, &bytes), "{at:#x}");
            }
            // The code pages are read-only; only data is written.
            let data = ESCAPE_TIME as usize..ESCAPE_TIME as usize + 4;
            rt.memory()
                .write_bytes(ESCAPE_TIME, &ram.bytes[data], 1)
                .unwrap();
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
                assert!(steps < 100_000, "{entry:#x} case {case} runs on");
                let step = lifted::code::step_original(&mut code, &mut oracle, &mut ram);
                let mut at = lifted::cpu::from_interp(&oracle);
                let flow = match step {
                    Ok(flow) => flow,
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
