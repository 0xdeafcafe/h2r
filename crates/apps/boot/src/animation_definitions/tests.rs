use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn a_transition_key_can_be_the_last_byte_of_a_page() {
    let mut mem = Guest::new();
    mem.map_zeroed(0x610000, 0x1000, Permissions::RW).unwrap();
    mem.set_u8(0x610fff, 0x81).unwrap();
    for offset in [0x20, 0x24] {
        let mut cpu = CpuAbi {
            edi: 0x610100,
            esp: 0x610fff - offset,
            ..CpuAbi::default()
        };
        assert_eq!(match_state(&mut cpu, &mut mem).unwrap(), None);
    }
}

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 16);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 1578);
    for site in SITES {
        let (resumes, targets) = (site.resume.map_or(&[][..], |(r, _)| r), site.target_list);
        assert_eq!(resumes.is_empty(), targets.is_empty());
        assert!(
            resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
}

#[test]
fn partial_flag_instructions_keep_what_retail_keeps() {
    let mut cpu = CpuAbi {
        eflags: 2 | CF,
        eflags_defined: u32::MAX,
        ..CpuAbi::default()
    };
    assert_eq!(inc(&mut cpu, NONE), 0);
    assert_eq!(cpu.eflags, 2 | CF | PF | AF | ZF);
    assert_eq!(dec(&mut cpu, 1), 0);
    assert_eq!(cpu.eflags, 2 | CF | PF | ZF);
    assert_eq!(shl(&mut cpu, 0x0800_0000, 5), 0);
    assert_eq!(cpu.eflags, 2 | CF | PF | ZF);
    assert_eq!(cpu.eflags_defined & (AF | OF), 0);
    assert_eq!(imul(&mut cpu, 0x4000_0000, 0x6c), 0);
    assert_eq!(cpu.eflags, 2 | CF | OF);
}

#[test]
fn addss_keeps_the_x86_nan() {
    let addss = |a, b| {
        let mut cpu = CpuAbi::default();
        load_float(&mut cpu, a);
        super::addss(&mut cpu, b).unwrap()
    };
    let (one, inf) = (1f32.to_bits(), f32::INFINITY.to_bits());
    assert_eq!(addss(one, one), 2f32.to_bits());
    assert_eq!(addss(0x7f80_0001, 0x7fc0_0002), 0x7fc0_0001);
    assert_eq!(addss(one, 0xff80_0003), 0xffc0_0003);
    assert_eq!(addss(inf, f32::NEG_INFINITY.to_bits()), 0xffc0_0000);
}

#[test]
fn inexact_offset_sets_precision_and_an_unmasked_trap_keeps_the_operand() {
    let mut cpu = CpuAbi::default();
    let one = 1f32.to_bits();
    let half_ulp = 0x3380_0000;
    load_float(&mut cpu, one);
    assert_eq!(addss(&mut cpu, half_ulp), Some(one));
    assert_ne!(cpu.mxcsr & 0x20, 0);

    cpu.mxcsr = 0x1f80 & !(1 << 12);
    let loaded = cpu.xmm[0];
    assert_eq!(addss(&mut cpu, half_ulp), None);
    assert_eq!(cpu.xmm[0], loaded);
}

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x62_0000;
const GRAPH: u32 = WORLD;
const ELEMENTS: u32 = WORLD + 0x1000;
const KEYS: u32 = WORLD + 0x2000;
const TAG_TABLE: u32 = WORLD + 0x3000;
const DEFS: u32 = WORLD + 0x4000;
const NODES: u32 = WORLD + 0x5000;
const STATES: u32 = WORLD + 0x6000;
const TRANSITIONS: u32 = WORLD + 0x7000;
const ITERATOR: u32 = WORLD + 0x8000;
const OUT: u32 = WORLD + 0x8100;
const FLOATS: u32 = WORLD + 0x9000;
const META: u32 = WORLD + 0xa000;
const SOUNDS: u32 = WORLD + 0xb000;
const LISTS: u32 = WORLD + 0xc000;
const RECORD: u32 = WORLD + 0xd000;
const SP: u32 = WORLD + 0x1_8000;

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

    /// A random dword whose low byte is 0 or 1: a `bool` argument.
    fn flag(&mut self) -> u32 {
        self.next() & !0xff | self.next() & 1
    }

    fn datum(&mut self) -> u32 {
        let index = self.next() % 3;
        self.pick(&[NONE, 0xabcd_0000 | index])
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
}

/// The world, registers and stack arguments one case of `entry` reads.
fn case_of(entry: u32, r: &mut Random) -> (World, CpuAbi) {
    let mut w = World(vec![0; (SIZE - WORLD) as usize]);
    // Distinct words around the stack and the outputs show a stray write.
    for at in (SP - 0x200..SP + 0x40)
        .chain(ITERATOR..OUT + 0x40)
        .step_by(4)
    {
        w.word(at, at.wrapping_mul(0x9e37_79b9));
    }
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: r.next(),
        ecx: GRAPH,
        edx: r.next(),
        ebx: GRAPH,
        ebp: r.next(),
        esi: r.next(),
        edi: GRAPH,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut args = [0; 9].map(|_: u32| r.next());

    for i in 0..4 {
        w.half(KEYS + i * 4, r.pick(&[0, 1, 2]));
        w.half(KEYS + i * 4 + 2, r.pick(&[0, 1, 2, NONE]));
        let datum = r.datum();
        w.word(ELEMENTS + i * 0x20 + 4, datum);
        w.word(TAG_TABLE + i * 16 + 8, DEFS + i * 0x100);
        w.word(DEFS + i * 0x100 + 0x30, r.next());
        w.byte(NODES + i * 0x20 + 0xa, r.pick(&[0, 1, 2, 3]));
        w.byte(SOUNDS + i * 0x14 + 0x10, r.pick(&[0, 1]));
        w.word(LISTS + i * 4, r.next() % 4);
    }

    match entry {
        0x1dacb0 => {
            // The animation record `0x1daea0` answers.
            w.byte(RECORD + 0x11, r.pick(&[0, 1, 2, 3, 4]));
            w.half(RECORD + 0x14, r.pick(&[0, 1, 4, NONE]));
            w.word(RECORD + 0x4c, r.pick(&[0, 1, 3]));
            w.word(RECORD + 0x50, KEYS);
            w.byte(META, r.pick(&[0, 4]));
            w.byte(META + 1, r.pick(&[0, 4]));
            w.half(META + 2, r.pick(&[0, 2]));
            w.half(META + 6, r.pick(&[0, 8]));
            w.word(META + 0xc, r.pick(&[0, 16]));
            for i in 0..32 {
                let odd = [0x7f80_0001, 0x7f80_0000, 0xff80_0000, 0x3f80_0000];
                let choices = [r.next(), r.pick(&odd), 0x4048_f5c3];
                let v = r.pick(&choices);
                w.word(FLOATS + i * 4, v);
            }
            args[1] = r.pick(&[0, OUT]);
            args[2] = r.pick(&[0, OUT + 4]);
        }
        0x1dadb0 | 0x1dae20 | 0x1dae50 => {
            w.word(GRAPH + 0x4c, r.pick(&[NONE, 0, 1, 4]));
            w.word(GRAPH + 0x50, KEYS);
            cpu.esi = r.pick(&[0, 1, 2, NONE]);
        }
        0x1dae80 => {
            w.word(GRAPH + 0x54, r.pick(&[NONE, 0, 1]));
            w.word(GRAPH + 0x58, KEYS);
        }
        0x1db070 => {
            w.word(GRAPH + 0x1c, r.pick(&[0, 1, 3]));
            w.word(GRAPH + 0x20, STATES);
            for i in 0..3 {
                let state = STATES + i * 0x14;
                w.word(state + 4, r.pick(&[1, 2]));
                w.byte(state + 0xa, r.pick(&[1, 1, 2]));
                w.byte(state + 0xb, r.pick(&[1, 1, 2]));
                w.word(state + 0xc, r.pick(&[0, 1, 2]));
                w.word(state + 0x10, TRANSITIONS + i * 0x100);
                for j in 0..2 {
                    let t = TRANSITIONS + i * 0x100 + j * 0x14;
                    w.word(t + 4, r.pick(&[1, 1, 1, 2]));
                    w.word(t + 8, r.pick(&[1, 1, 1, 2]));
                    for off in [0xc, 0xe, 0xf] {
                        w.byte(t + off, r.pick(&[1, 1, 1, 2]));
                    }
                    w.word(t + 0x10, r.next());
                }
            }
            args = [OUT, 1, 1, 1, 1, 1, 1, 1, 1];
        }
        0x1dcf20 => {
            cpu.esi = ITERATOR;
            w.half(ITERATOR + 8, r.pick(&[NONE, 0, 1]));
            w.half(ITERATOR + 0xa, r.pick(&[0, 1, 2]));
            w.word(RECORD + 0xc, r.pick(&[0, 1, 3]));
            w.word(RECORD + 0x10, LISTS + 0x100);
            for i in 0..8 {
                w.word(LISTS + 0x100 + i * 4, r.next());
            }
        }
        0x1dd490 => {
            w.word(GRAPH + 0xc, r.pick(&[NONE, 0, 1, 4]));
            w.word(GRAPH + 0x10, NODES);
            cpu.esi = r.pick(&[0, 1, 2, 3, 0x100]);
        }
        0x1dd5d0 => {
            cpu.edi = OUT;
            args[0] = r.pick(&[0xffff_0001, 0x0003_0001, 0x8000_0002]);
            w.half(RECORD + 0x30, r.pick(&[NONE, 5]));
            w.half(RECORD + 0x32, r.pick(&[NONE, 6]));
        }
        0x1dd7a0 => cpu.eax = OUT,
        0x1dd880 => {
            (cpu.esi, cpu.edi) = (OUT, OUT + 4);
            w.word(GRAPH + 0x30, r.next());
            w.word(GRAPH + 0x4c, 3);
            w.word(GRAPH + 0x50, ELEMENTS);
            let low = r.pick(&[0xffff, 0, 1, 2, 3]);
            args[0] = r.pick(&[0xffff, 0, 1, 0x7fff, 0x8001]) << 16 | low;
        }
        0x1ddab0 => {
            w.word(GRAPH + 0xac, r.pick(&[NONE, 0, 1, 4]));
            w.word(GRAPH + 0xb0, SOUNDS);
        }
        0x1ddaf0 | 0x1ddd00 => {
            w.word(GRAPH + 0x4c, r.pick(&[NONE, 0, 1, 4]));
            w.word(GRAPH + 0x50, ELEMENTS);
            args[2] = r.flag();
            args[3] = r.flag();
        }
        0x1ddb90 => {
            cpu.ebx = r.flag();
            args[0] = GRAPH;
            args[4] = r.flag();
            w.word(GRAPH + 0xb0, SOUNDS);
            for (count, list) in [(0x24, 0x28), (0x2c, 0x30)] {
                w.word(RECORD + count, r.pick(&[0, 1, 4]));
                w.word(RECORD + list, LISTS);
            }
        }
        0x1ddc70 => {
            cpu.eax = r.flag();
            args[2] = r.flag();
        }
        _ => panic!("no case for {entry:#x}"),
    }
    w.word(SP, HARNESS_EXIT);
    for (i, v) in args.into_iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, v);
    }
    (w, cpu)
}

/// What a fake callee does on its `n`th call of a case: registers, words
/// written and argument bytes popped. Both sides run the same one.
fn callee(target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> (Vec<(u32, u32)>, u32) {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    let out = cpu.edi;
    cpu.eax = 0x1111;
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    match target {
        GRAPH_ANIMATION => {
            cpu.eax = RECORD;
            (vec![], 4)
        }
        ANIMATION_VIEW => (vec![(out, FLOATS), (out + 4, META), (out + 8, r.next())], 8),
        SEARCH => {
            cpu.eax = r.pick(&[0, RECORD, RECORD, RECORD]);
            (vec![], 0xc)
        }
        SOUND_REQUEST | PRECACHE_GRAPH_SOUNDS => (vec![], 0),
        PRECACHE_WEAPON_TYPE => (vec![], 0x14),
        PRECACHE_LOCAL => (vec![], 0xc),
        _ => panic!("no callee {target:#x}"),
    }
}

// Every register, flag, callee boundary and byte of the world against the
// lifted original, run through the installed override.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_animation_definition_query_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    assert!(ram.load(TAGS, &TAG_TABLE.to_le_bytes()));
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let mut actual = vec![0; (SIZE - WORLD) as usize];
    // One runtime a site, so that a site which calls another meets a fake.
    for site in SITES {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RWX).unwrap();
        mem.write_bytes(0, &ram.bytes, 1).unwrap();
        let roots = [Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        let calls = Arc::new(Mutex::new(Vec::<CpuAbi>::new()));
        let seed = Arc::new(AtomicU32::new(0));
        let mut fakes = site.target_list.to_vec();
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
        for case in 1..=256u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let (world, mut cpu) = case_of(entry, &mut r);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            assert!(ram.load(WORLD, &world.0));
            rt.memory().write_bytes(WORLD, &world.0, 1).unwrap();
            seed.store(case, Ordering::Relaxed);
            calls.lock().unwrap().clear();

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut seen = Vec::new();
            let expected = loop {
                let transfer = lifted::code::segment(&mut code, &mut oracle, &mut ram, 2000)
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

            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, entry);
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
