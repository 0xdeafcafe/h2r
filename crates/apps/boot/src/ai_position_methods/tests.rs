use super::*;
use runtime::guest::Permissions;
use runtime::runner::HARNESS_EXIT as STOP;
use runtime::{Event, ExecCtx, Runner, Runtime};
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

const HEAP: u32 = 0x60_0000;
const HEAP_LEN: u32 = 0x8000;
const ACTOR_POOL: u32 = HEAP;
const CLUMP_POOL: u32 = HEAP + 0x100;
const PROP_POOL: u32 = HEAP + 0x200;
const SCENE: u32 = HEAP + 0x300;
const CLOCK: u32 = HEAP + 0x500;
const AREAS: u32 = HEAP + 0x600;
const DEFINITIONS: u32 = HEAP + 0x800;
const POSITIONS: u32 = HEAP + 0xa00;
const ACTOR: u32 = HEAP + 0x1000;
const CLUMP: u32 = HEAP + 0x3000;
const PROP: u32 = HEAP + 0x3400;
const OUT: u32 = HEAP + 0x4000;
const VECTORS: u32 = HEAP + 0x4100;
const BLOCK: u32 = HEAP + 0x4200;
const SP: u32 = HEAP + 0x7800;
const UNMAPPED: u32 = 0x90_0000;
/// The image pages that hold the globals and constants.
const PAGES: [u32; 9] = [
    0x44_a000, 0x45_d000, 0x45_e000, 0x46_8000, 0x47_0000, 0x4e_0000, 0x4f_5000, 0x50_2000,
    0x51_0000,
];
/// The entries and callees, mapped executable for the runner.
const CODE: (u32, u32) = (0x20_0000, 0x13_0000);
const VARIANTS: u32 = 2048;
/// Calls followed in one case.
const SEGMENTS: usize = 12;

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.below(from.len() as u32) as usize]
    }

    /// Signed zeros, NaNs, infinities, denormals and finite values.
    fn float(&mut self) -> u32 {
        if self.below(3) == 0 {
            self.pick(&[
                0,
                0x8000_0000,
                0x7fc0_0000,
                0x7fa0_0000,
                0x7f80_0000,
                0xff80_0000,
                1,
                0x807f_ffff,
                0x3f80_0000,
            ])
        } else {
            ((self.below(4001) as f32 - 2000.0) / 100.0).to_bits()
        }
    }

    /// A position reference: area in the high word, index in the low.
    fn position(&mut self, none: u32) -> u32 {
        if self.below(6) == 0 {
            none
        } else {
            self.below(4) << 16 | self.below(5) | self.pick(&[0, 0, 0, 0x8000_0000])
        }
    }
}

struct Case {
    cpu: CpuAbi,
    heap: Vec<u8>,
    globals: Vec<(u32, u32)>,
}

fn case(entry: u32, variant: u32) -> (Case, Random) {
    let mut r = Random(entry.wrapping_mul(0x9e37_79b9).wrapping_add(variant) | 1);
    let mut heap: Vec<u8> = (0..HEAP_LEN / 4)
        .flat_map(|_| r.float().to_le_bytes())
        .collect();
    let mut put = |at: u32, bytes: &[u8]| {
        let at = (at - HEAP) as usize;
        heap[at..at + bytes.len()].copy_from_slice(bytes);
    };
    macro_rules! word {
        ($at:expr, $v:expr) => {{
            let v: u32 = $v;
            put($at, &v.to_le_bytes());
        }};
    }
    macro_rules! half {
        ($at:expr, $v:expr) => {{
            let v: u32 = $v;
            put($at, &(v as u16).to_le_bytes());
        }};
    }
    let none = r.next();
    for (pool, records) in [(ACTOR_POOL, ACTOR), (CLUMP_POOL, CLUMP), (PROP_POOL, PROP)] {
        word!(pool + 0x44, records);
    }
    word!(SCENE + 0x16c, AREAS);
    for i in 0..4 {
        let area = AREAS + i * 0x38;
        word!(area + 0x28, r.below(5));
        word!(area + 0x2c, DEFINITIONS);
        word!(area + 0x34, POSITIONS);
    }
    for i in 0..8 {
        half!(POSITIONS + i * 0x88 + 0x38, r.below(3));
        half!(POSITIONS + i * 0x88 + 0x3a, r.below(4));
    }
    // Positions near enough to reach every distance bound of the score.
    if variant & 1 == 0 {
        for i in 0..3 {
            for axis in 0..3 {
                word!(
                    CLUMP + i * 0x50 + 4 + axis * 4,
                    (r.below(400) as f32 / 100.0).to_bits()
                );
                word!(ACTOR + i * 0x888 + 0x238 + axis * 4, 0);
            }
        }
    }
    let reference = r.position(none);
    for i in 0..3 {
        let actor = ACTOR + i * 0x888;
        word!(actor + 0x30, r.pick(&[u32::MAX, 0, 1, 2]));
        word!(actor + 0x26c, r.pick(&[u32::MAX, 0]));
        half!(actor + 0x3f2, r.below(2));
        let next = if i == 2 || r.below(3) == 0 {
            u32::MAX
        } else {
            i + 1
        };
        word!(actor + 0x80, next);
        for slot in 0..4 {
            let other = r.position(none);
            word!(actor + 0x402 + slot * 6, r.pick(&[reference, other]));
        }
        let clump = CLUMP + i * 0x50;
        half!(clump + 0x10, r.pick(&[0, 1, 2, 40, 0xffff]));
        word!(clump + 0x18, r.pick(&[u32::MAX, 0, 1, 2]));
        half!(clump + 0x26, r.pick(&[0, 3, 5, 0x8000]));
        half!(clump + 0x30, r.below(2));
        word!(clump + 0x34, r.pick(&[u32::MAX, 0, 90, 1000]));
    }
    for i in 0..4 {
        let prop = PROP + i * 0xc4;
        for offset in [0x23, 0x25, 0x30] {
            put(prop + offset, &[r.pick(&[0, 0, 1]) as u8]);
        }
    }
    word!(CLOCK + 4, r.pick(&[0x3d08_8889, 0x3f80_0000, 0]));
    word!(CLOCK + 8, r.pick(&[100, 1000]));

    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: r.below(3),
        ecx: r.below(3),
        edx: r.below(3),
        ebx: r.next(),
        ebp: r.next(),
        esi: r.next(),
        edi: OUT,
        eflags: [2, 0x8d7, 0x402][variant as usize % 3],
        xmm: [[0x55; 16]; 8],
        mxcsr: r.pick(&[0x1f80, 0x1f80, 0x3f80, 0x7f80, 0x9f80, 0x1f00]),
        ..CpuAbi::default()
    };
    cpu.x87.control = r.pick(&[0x37f, 0x27f, 0x07f, 0xc7f]) as u16;
    let mut args = vec![reference, r.below(2), VECTORS + 0x40, OUT + 0x80];
    match entry {
        0x26_2640 => {
            cpu.ecx = r.pick(&[reference >> 16, reference >> 16, 0xffff, 1]);
            cpu.edx = r.pick(&[0, 1, 2, 3, 4, 0xffff]);
        }
        0x26_2af0 => cpu.edi = r.pick(&[0, OUT]),
        0x26_8bb0 => {
            cpu.eax = CLUMP + r.below(3) * 0x50;
            cpu.ecx = ACTOR + r.below(3) * 0x888;
        }
        0x26_b6e0 | 0x26_b700 | 0x26_b750 => args[2] = VECTORS,
        0x26_b7a0 => {
            cpu.eax = r.below(4);
            args = vec![r.below(2), OUT, OUT + 1, OUT + 2];
        }
        _ => {}
    }
    let mut globals = vec![
        (0x4f_55f0, ACTOR_POOL),
        (0x50_2420, CLUMP_POOL),
        (0x50_241c, PROP_POOL),
        (0x4e_0350, SCENE),
        (0x51_0c54, CLOCK),
        (0x46_87a4, VECTORS),
        (0x46_87b0, VECTORS + 0x10),
        (0x47_0fa0, none),
    ];
    match variant % 16 {
        1 => {
            for pool in [ACTOR_POOL, CLUMP_POOL, PROP_POOL] {
                word!(pool + 0x44, UNMAPPED);
            }
            word!(SCENE + 0x16c, UNMAPPED);
        }
        2 => {
            cpu.edi = UNMAPPED;
            args[2] = UNMAPPED;
            args[1] = if entry == 0x26_b7a0 {
                UNMAPPED
            } else {
                args[1]
            };
        }
        3 => {
            for (_, value) in globals.iter_mut().skip(5) {
                *value = UNMAPPED;
            }
        }
        _ => {}
    }
    // The score reads only its two records, so break those.
    if entry == 0x26_8bb0 {
        match variant % 16 {
            1 => cpu.eax = UNMAPPED,
            2 => cpu.ecx = UNMAPPED,
            _ => {}
        }
    }
    word!(SP, STOP);
    for (i, arg) in args.into_iter().enumerate() {
        word!(SP + 4 + 4 * i as u32, arg);
    }
    (Case { cpu, heap, globals }, r)
}

/// The stack bytes a callee pops.
fn pops(target: u32) -> u32 {
    match target {
        BEGIN_AREA => 8,
        SCRIPT_DEFINITION | POSITION_VALID | DEFINITION => 4,
        _ => 0,
    }
}

/// `eax` as a stubbed callee leaves it.
fn answer(target: u32, r: &mut Random) -> u32 {
    match target {
        DEFINITION | SCRIPT_DEFINITION => r.pick(&[0, BLOCK, BLOCK + 0x100]),
        NEXT_IN_AREA => r.pick(&[0, 1, 0xffff, 0x1_ffff]),
        FTOL => r.pick(&[0, 1, 2, 3, 100, 0xffff, 0x8000]),
        _ => r.pick(&[0, 1, 0x100, 0x101]),
    }
}

/// Return from a stubbed callee. `ftol` also pops the x87 stack.
fn apply(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, eax: u32) {
    if target == FTOL {
        drop_top(cpu, mem, FTOL).unwrap();
    }
    cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    cpu.eax = eax;
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x8d7;
    cpu.eflags_defined = CpuAbi::default().eflags_defined;
}

fn memory(image_ram: &[u8], start: &Case) -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(CODE.0, CODE.1, Permissions::RX).unwrap();
    for page in PAGES {
        mem.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
        let from = page as usize;
        mem.write_bytes(page, &image_ram[from..from + 0x1000], 1)
            .unwrap();
    }
    mem.map_zeroed(HEAP, HEAP_LEN, Permissions::RW).unwrap();
    mem.write_bytes(HEAP, &start.heap, 1).unwrap();
    for &(at, value) in &start.globals {
        mem.set_u32(at, value).unwrap();
    }
    mem
}

fn same_memory(mem: &Guest, ram: &[u8], case: &str) {
    for (base, len) in PAGES
        .into_iter()
        .map(|at| (at, 0x1000))
        .chain([(HEAP, HEAP_LEN)])
    {
        let retail = &ram[base as usize..(base + len) as usize];
        crate::callback_abi::assert_memory(mem, base, retail, case);
    }
}

#[test]
fn the_table_is_sorted_and_resumes_lie_inside_their_bodies() {
    assert!(
        METHODS
            .windows(2)
            .all(|m| m[0].entry + m[0].len as u32 <= m[1].entry)
    );
    assert_eq!(entries().count(), 12);
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 1447);
    for method in METHODS {
        let body = method.entry..method.entry + method.len as u32;
        assert!(method.resumes.iter().all(|pc| body.contains(pc)));
    }
}

// Each segment, to a call, the return or a fault, is compared with the
// original. A case that returns is then replayed through the runner, with the
// installed port and stubs at its call targets.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_ai_position_method_matches_retail_and_resumes_through_the_runner() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_LEN);
    for method in METHODS {
        let entry = method.entry;
        let bytes = image.xbe.bytes_at(entry, method.len).unwrap();
        assert_eq!(fnv64(bytes), method.hash, "{entry:#x}");
        let mut resumed = BTreeSet::new();
        let (mut returned, mut faulted) = (0, 0);
        for variant in 0..VARIANTS {
            let (start, mut r) = case(entry, variant);
            let tag = format!("{entry:#x} variant {variant}");
            for page in PAGES {
                let from = page as usize;
                assert!(ram.load(page, &image.ram.bytes[from..from + 0x1000]));
            }
            assert!(ram.load(HEAP, &start.heap));
            for &(at, value) in &start.globals {
                assert!(ram.load(at, &value.to_le_bytes()));
            }
            let mut mem = memory(&image.ram.bytes, &start);
            let mut cpu = start.cpu.clone();
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut trace = VecDeque::new();
            let mut pc = entry;
            let mut finished = false;
            for _ in 0..SEGMENTS {
                let native = (method.run)(pc, &mut cpu, &mut mem);
                let retail = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 4096, |c| {
                    c.eip == STOP || method.calls.contains(&c.eip)
                });
                assert_eq!(
                    native.is_ok(),
                    retail.is_ok(),
                    "{tag}: {native:?} {retail:?}"
                );
                let expected = lifted::cpu::from_interp(&oracle);
                cpu.eip = expected.eip;
                assert_eq!(cpu, expected, "{tag} from {pc:#x}");
                same_memory(&mem, &ram.bytes, &tag);
                let Ok(transfer) = native else {
                    faulted += 1;
                    break;
                };
                if expected.eip == STOP {
                    assert_eq!(transfer, TransferAbi::ret(STOP), "{tag}");
                    finished = true;
                    break;
                }
                let target = expected.eip;
                assert_eq!(transfer.target_pc, target, "{tag}");
                let eax = answer(target, &mut r);
                trace.push_back((cpu.clone(), target, eax));
                let mut after = expected;
                apply(&mut cpu, &mut mem, target, eax);
                apply(&mut after, &mut mem, target, eax);
                if target == SCRIPT_DEFINITION {
                    // A tail jump: the stub returns for this function.
                    cpu.eip = STOP;
                    after.eip = STOP;
                    oracle = lifted::cpu::to_interp(&after);
                    finished = true;
                    break;
                }
                pc = transfer.resume_pc;
                assert!(method.resumes.contains(&pc), "{tag} {pc:#x}");
                resumed.insert(pc);
                cpu.eip = pc;
                after.eip = pc;
                oracle = lifted::cpu::to_interp(&after);
            }
            if !finished {
                continue;
            }
            returned += 1;
            let expected = lifted::cpu::from_interp(&oracle);
            let root = Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            };
            let mut dispatch = Dispatch::default();
            install(&mut dispatch, image.xbe, &[root]).unwrap();
            let trace = Arc::new(Mutex::new(trace));
            for &target in method.calls {
                let trace = trace.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let (mut at_call, expected_target, eax) =
                        trace.lock().unwrap().pop_front().unwrap();
                    assert_eq!(target, expected_target);
                    at_call.eip = c.eip;
                    assert_eq!(*c, at_call, "{target:#x}");
                    let mut mem = ctx.memory();
                    let back = mem.u32(c.esp)?;
                    apply(c, &mut mem, target, eax);
                    c.eip = back;
                    Ok(TransferAbi::ret(back))
                });
            }
            let rt = Runtime::new(memory(&image.ram.bytes, &start), dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut cpu = start.cpu.clone();
            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{tag}: {result:?}"
            );
            assert!(trace.lock().unwrap().is_empty(), "{tag}");
            cpu.eip = expected.eip;
            assert_eq!(cpu, expected, "{tag} through the runner");
            same_memory(&rt.memory(), &ram.bytes, &tag);
        }
        assert!(returned > VARIANTS / 4, "{entry:#x}: {returned} returns");
        // Leaves without a pointer to break never fault.
        if entry != 0x26_2640 {
            assert!(faulted > 0, "{entry:#x} never faulted");
        }
        for &resume in method.resumes {
            assert!(
                resume == MEMBER_LOOP || resumed.contains(&resume),
                "{entry:#x}: {resume:#x} never resumed"
            );
        }
    }
}

// A cyclic member chain never ends: after one wrap the port yields at the
// header in the state retail has on that arrival.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_cyclic_member_chain_returns_to_dispatch_at_its_header() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_LEN);
    let (mut start, _) = case(0x26_8900, 0);
    for (at, value) in [(CLUMP + 0x18, 0), (ACTOR + 0x80, 0)] {
        let at = (at - HEAP) as usize;
        start.heap[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
    }
    start.cpu.eax = 0;
    start.cpu.mxcsr = 0x1f80;
    assert!(ram.load(HEAP, &start.heap));
    for &(at, value) in &start.globals {
        assert!(ram.load(at, &value.to_le_bytes()));
    }
    let mut mem = memory(&image.ram.bytes, &start);
    let mut cpu = start.cpu.clone();
    let mut oracle = lifted::cpu::to_interp(&cpu);
    assert_eq!(
        clump_position(0x26_8900, &mut cpu, &mut mem),
        Ok(TransferAbi::resume(MEMBER_LOOP))
    );
    let mut arrivals = 0;
    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2_000_000, |c| {
        arrivals += u32::from(c.eip == MEMBER_LOOP);
        arrivals == 0x1_0001
    })
    .unwrap();
    let expected = lifted::cpu::from_interp(&oracle);
    cpu.eip = expected.eip;
    assert_eq!(cpu, expected);
    same_memory(&mem, &ram.bytes, "cycle");
}
