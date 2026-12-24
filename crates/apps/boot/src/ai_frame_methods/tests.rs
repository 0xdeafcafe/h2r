use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

const SCRATCH: std::ops::Range<u32> = 0x60_0000..0x64_0000;
const DATA_GLOBALS: std::ops::Range<u32> = 0x44_0000..0x52_0000;
/// Retail entries, resumes and direct callees.
const CODE: std::ops::Range<u32> = 0x14_0000..0x34_0000;
const SP: u32 = 0x63_f000;

const OBJECT: u32 = 0x60_3000;
const PATH: u32 = 0x60_6000;
const REFS: u32 = 0x60_c000;
const VERTICES: u32 = 0x60_d000;
const JOINT: u32 = 0x60_f000;
const ACTOR: u32 = 0x61_2000;
const CLASS: u32 = 0x61_6000;
const INSTANCE: u32 = 0x61_7000;
const P: u32 = 0x61_8000;
const Q: u32 = 0x61_8100;
const OUT: u32 = 0x61_8200;
const CURSOR: u32 = 0x61_8300;

/// Behaviour callbacks, by the bytes their `ret` pops.
const POPS_8: u32 = 0x70_0000;
const POPS_12: u32 = 0x70_0010;
const POPS_16: u32 = 0x70_0020;

const CASES: u32 = 400;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    fn pick<const N: usize>(&mut self, from: [u32; N]) -> u32 {
        from[self.below(N as u32) as usize]
    }
    fn float(&mut self) -> u32 {
        [0.0f32, 1.5, -2.0, 1000.0, 3.25, 0.1, 50.0, 200.0][self.below(8) as usize].to_bits()
    }
}

fn actor(i: u32) -> u32 {
    0x1_0000 | i
}

/// The case's initial words; unaligned halfwords are composed by the caller.
fn world(entry: u32, rng: &mut Rng) -> Vec<(u32, u32)> {
    let mut w = vec![
        (OBJECTS, 0x60_1000),
        (0x60_1044, 0x60_2000),
        (STRUCTURE, 0x60_5000),
        (0x60_50c4, rng.pick([1, 1, 1, 0])),
        (0x60_50c8, PATH),
        (SCENARIO, 0x60_b000),
        (REFERENCES, REFS),
        (ACTORS, 0x61_1000),
        (0x61_1024, 0x888),
        (0x61_1038, 4),
        (0x61_1044, ACTOR),
        (JOINTS, 0x60_e000),
        (0x60_e044, JOINT),
        (TIME, 0x61_5000),
        (0x61_5000, 30 << 16),
        (0x61_5008, 1000),
        (NO_PROPOSAL, 0x5599),
        (FARTHEST, 100.0f32.to_bits()),
        (PATH, 8),
        (PATH + 4, 0x60_7000),
        (PATH + 0x30, rng.below(4)),
        (PATH + 0x34, 0x60_8000),
    ];
    for surface in 0..10 {
        w.push((0x60_7000 + 8 * surface, rng.pick([0, 4, 4])));
    }
    for area in 0..4 {
        let at = 0x60_8000 + 0x1c * area;
        let first = rng.below(4);
        w.extend([
            (at, rng.pick([0, 1, 1, 1])),
            (at + 4, first),
            (at + 8, first + rng.below(8)),
            (at + 0xc, rng.below(4)),
            (at + 0x10, 0x60_9000),
            (at + 0x14, rng.below(4)),
            (at + 0x18, 0x60_a000),
        ]);
    }
    for i in 0..4 {
        let range = 0x60_9000 + 0x10 * i;
        let first = rng.below(6);
        w.extend([
            (range + 4, first),
            (range + 8, first + rng.below(6)),
            (range + 0xc, rng.pick([0xffff, 0, 1, 2])),
            // Reference index and station pair.
            (
                0x60_a000 + 4 * i,
                rng.below(100) | (rng.next() & 0x0303_0000),
            ),
        ]);
        let object = OBJECT + 0x400 * i;
        let area = rng.pick([0xffff, 0, 1, 2, 3]);
        w.extend([
            (0x60_2008 + 12 * i, object),
            (object + 0xa8, rng.pick([6, 7, 7, 2]) << 16),
            (object + 0x130, area),
            (object + 0x1d4, area),
            // Two nodes, 0x200 past the definition.
            (object + 0x114, 0x0200_0034),
        ]);
    }
    for i in 0..100 {
        let at = REFS + 16 * i;
        w.extend([
            (at, rng.pick([u32::MAX, 0, 1, 2, 3])),
            (at + 4, rng.pick([0xffff, 0, 1, 2]) << 16),
            (at + 8, rng.next() & 0x0303_0000),
        ]);
    }
    for at in (LOCAL_STATIONS..LOCAL_STATIONS + 0x70).step_by(4) {
        w.push((at, rng.next() & 0x0007_0007));
    }
    for at in (VERTICES..VERTICES + 0x80).step_by(4) {
        w.push((at, rng.float()));
    }
    for j in 0..4 {
        let at = JOINT + 0xbc * j;
        w.push((at, rng.pick([0, 1, 2, 3, 4, 0xffff]) << 16));
        for slot in 0..10 {
            let participant = at + 4 + 12 * slot;
            w.extend([
                (
                    participant,
                    match rng.pick([u32::MAX, actor(0), actor(1), actor(2), actor(3)]) {
                        // REMOVE reads an invited participant's actor without
                        // testing for an empty slot.
                        u32::MAX if entry == REMOVE => actor(0),
                        taken => taken,
                    },
                ),
                (
                    participant + 4,
                    rng.pick([0, 0, 1, 2, 3]) | rng.below(10) << 16,
                ),
                (participant + 8, rng.float()),
            ]);
        }
        w.push((at + 0x7c, rng.pick([1, 1, 2, 3])));
    }
    for i in 0..4 {
        let at = ACTOR + 0x888 * i;
        w.extend([(at, 1), (at + 0x7c, rng.pick([u32::MAX, 0, 1]))]);
        for slot in 0..4 {
            let instance = at + 0x90 + 0x40 * slot;
            w.extend([
                (instance, rng.below(3)),
                (instance + 0xc, rng.below(2)),
                (instance + 0x10, rng.below(4)),
                (instance + 0x14, rng.below(2) | rng.below(3) << 16),
                (instance + 0x18, rng.below(10)),
            ]);
        }
        for slot in 0..4 {
            let invitation = at + 0x194 + 12 * slot;
            w.extend([
                (
                    invitation,
                    rng.pick([0xffff, 0, 1, 2, 3]) | rng.below(10) << 16,
                ),
                (invitation + 4, rng.below(4)),
                (invitation + 8, rng.pick([900, 1100])),
            ]);
        }
    }
    for kind in 0..3 {
        let class = CLASS + 0x100 * kind;
        w.push((BEHAVIOURS + 4 * kind, class));
        let callback = |rng: &mut Rng, at| if rng.below(5) == 0 { 0 } else { at };
        let limits = rng.below(5) | rng.below(5) << 16;
        match entry {
            0x26e4b0 => w.extend([
                (class + 0x4c, callback(rng, POPS_8)),
                (class + 0x60, POPS_16),
                (class + 0x64, limits),
                (class + 0x68, rng.float()),
            ]),
            0x26e750 => w.extend([
                (class + 0x4c, callback(rng, POPS_8)),
                (class + 0x58, POPS_16),
                (class + 0x5c, limits),
                (class + 0x60, rng.float()),
            ]),
            0x26e650 => w.extend([
                (class + 0x54, callback(rng, POPS_12)),
                (class + 0x64, limits),
            ]),
            0x26e6d0 => w.push((class + 0x58, callback(rng, POPS_12))),
            0x26e710 => w.push((class + 0x5c, callback(rng, POPS_12))),
            _ => w.extend([(class + 0x54, POPS_16), (class + 0x5c, limits)]),
        }
    }
    w.extend([
        (INSTANCE, rng.below(3)),
        (INSTANCE + 4, rng.below(4)),
        (INSTANCE + 8, rng.next()),
        (INSTANCE + 0xc, rng.below(2)),
        (INSTANCE + 0x10, rng.below(4)),
        (INSTANCE + 0x14, rng.below(2) | rng.below(3) << 16),
        (INSTANCE + 0x18, rng.below(10)),
    ]);
    for point in [P, Q] {
        w.extend([
            (point, rng.float()),
            (point + 4, rng.float()),
            (point + 8, rng.float()),
            (point + 0xc, rng.pick([0xffff, 0, 1, 2, 3])),
        ]);
    }
    w.extend([
        (CURSOR, actor(rng.below(4))),
        (
            CURSOR + 4,
            rng.pick([0xffff, 0, 1, 2, 3, 4]) | rng.below(4) << 16,
        ),
    ]);
    w
}

/// `[eax, ecx, edx, ebx, esi, edi]` and the stack arguments.
fn inputs(entry: u32, rng: &mut Rng) -> ([u32; 6], Vec<u32>) {
    let mut r: [u32; 6] = std::array::from_fn(|_| rng.next());
    let mut args = Vec::new();
    let [eax, ecx, edx, ebx, esi, edi] = &mut r;
    let reference = rng.pick([0xffff, 0, 1, 2, 3]) | 0xabcd_0000;
    match entry {
        0x2101d0 => (*eax, *edx) = (PATH, rng.below(4)),
        0x210310 => (*eax, *ecx) = (rng.pick([u32::MAX, 5]), rng.below(4)),
        0x2103d0 => *edx = rng.below(4),
        0x210420 => {
            (*eax, *ecx, *esi) = (OUT, rng.pick([u32::MAX, 0, 1]), P);
            args = vec![rng.next()];
        }
        0x2104b0 => {
            (*eax, *edi) = (reference, OUT);
            args = vec![P];
        }
        0x2105b0 => (*eax, *edi, *esi) = (reference, P, OUT),
        0x210690 => (*eax, *ecx, *ebx) = (reference, P, OUT),
        0x210770 => (*eax, *ebx, *edi) = (reference, P, OUT),
        0x210850 => (*eax, *esi) = (OUT, P),
        0x2108a0 => args = vec![rng.pick([u32::MAX, 0, 1, 2, 3, 5, 7, 9])],
        0x210970..=0x210b60 => (*eax, *edi) = (P, Q),
        0x210be0 => (*ecx, *eax, *ebx) = (P, OUT, Q),
        0x210c90 => (*eax, *ebx, *edi) = (P, Q, OUT),
        0x210d10 | 0x210d60 => {
            (*eax, *ecx, *edx) = (OUT, rng.below(4), VERTICES);
            args = vec![rng.below(4)];
        }
        0x26e3d0 => {
            *edi = INSTANCE;
            args = vec![rng.below(4), rng.below(4), rng.below(5)];
        }
        0x26e4b0..=0x26e750 => args = vec![actor(rng.below(4)), INSTANCE],
        0x26e8a0 => args = vec![actor(rng.below(4)), rng.below(4), rng.next()],
        0x26e940 => *ebx = actor(rng.below(4)),
        0x26e9c0 => (*ecx, *esi) = (actor(rng.below(4)), rng.below(4)),
        0x26ea10 => args = vec![actor(rng.below(4)), rng.below(10)],
        0x26eae0 => {
            (*eax, *edi) = (rng.below(4), rng.below(10));
            args = vec![actor(rng.below(4)), rng.float()];
        }
        0x26eb70 => args = vec![actor(rng.below(4)), INSTANCE],
        0x26ec20 => {
            *ebx = INSTANCE;
            args = vec![actor(rng.below(4))];
        }
        0x26ecc0 => {
            (*eax, *edx) = (actor(rng.below(4)), INSTANCE);
            args = vec![rng.below(4)];
        }
        0x26ed40 => {
            *eax = actor(rng.below(4));
            args = vec![rng.below(4)];
        }
        0x26edb0 => (*eax, *ebx) = (rng.below(10), rng.below(4)),
        0x26ee40 => *ebx = INSTANCE,
        0x26ef40 => *ecx = JOINT + 0xbc * rng.below(4),
        0x26ef70 => args = vec![rng.below(4), rng.below(3)],
        0x26f060 => (*ecx, *edi) = (actor(rng.below(4)), rng.below(4)),
        0x26f0c0 => *ecx = CURSOR,
        _ => {}
    }
    (r, args)
}

/// A callee's effects and the bytes its `ret` pops. `seed` picks the result.
fn stand_in(target: u32, seed: u32, cpu: &mut CpuAbi, mut write: impl FnMut(u32, u32)) -> u32 {
    let pick = |from: &[u32]| from[seed as usize % from.len()];
    let floats = [1.25f32.to_bits(), (-3.5f32).to_bits(), 8.0f32.to_bits()];
    let out = match target {
        TO_LOCAL | TO_WORLD | INVERSE_POINT | INVERSE_VECTOR | RESOLVE | STATION_LOCAL
        | STATION_WORLD => Some(cpu.eax),
        POSITION_TO_WORLD => Some(cpu.edi),
        VECTOR_TO_WORLD => Some(cpu.esi),
        _ => None,
    };
    if let Some(out) = out {
        for (i, v) in (0..).zip(floats) {
            write(out.wrapping_add(4 * i), v);
        }
    }
    if target == OBJECTS_IN_RADIUS {
        for i in 0..4 {
            write(cpu.ebx + 4 * i, pick(&[u32::MAX, 0, 1, 2, 3]));
        }
    }
    if target == SURFACE_UNDER {
        cpu.ebx = 0xaaaa_0000 | pick(&[0, 1, 2, 3, 0x80]);
    }
    cpu.eax = match target {
        OBJECTS_IN_RADIUS | COUNT | POPS_16 => seed % 4,
        SURFACE => pick(&[0xffff, 0, 1]),
        SURFACE_UNDER | POSITION_TO_LOCAL | POSITION_TO_WORLD | START => seed & 1,
        JOINT_OF_CLUMP => pick(&[u32::MAX, 0, 1, 2, 3]),
        ALLOCATE_INVITATION | INVITE => pick(&[0xffff, 0, 1, 2, 3]),
        POPS_8 => pick(&[u32::MAX, actor(0), actor(1)]),
        _ => seed,
    };
    cpu.ecx = 0xdddd;
    if target != JOINT_OF_CLUMP {
        cpu.edx = 0xeeee;
    }
    cpu.eflags = 0x246;
    match target {
        SURFACE_UNDER | OBJECTS_IN_RADIUS | TO_LOCAL | STATION_LOCAL | STATION_WORLD
        | POSITION_TO_WORLD | INVITE_ALL | DECLINE => 4,
        TRIM | ACCEPTED | INVITE | POPS_8 => 8,
        START | POPS_12 => 0xc,
        POPS_16 => 0x10,
        _ => 0,
    }
}

/// `__chkstk`: move `esp` down by `eax` and return to the caller.
fn check_stack(cpu: &mut CpuAbi, resume: u32) -> TransferAbi {
    cpu.esp = cpu.esp.wrapping_add(4).wrapping_sub(cpu.eax);
    TransferAbi::ret(resume)
}

#[test]
fn finished_joint_skips_the_waiting_check() {
    let mut mem = Guest::new();
    mem.map_zeroed(JOINTS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    mem.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(JOINTS, OBJECT).unwrap();
    mem.set_u32(OBJECT + 0x44, OBJECT + 0x100).unwrap();
    let sp = OBJECT + 0x800;
    mem.set_u32(sp, HARNESS_EXIT).unwrap();
    for state in [2, 3] {
        mem.set_u32(OBJECT + 0x102, state).unwrap();
        mem.set_u32(OBJECT + 0x214, 1).unwrap();
        let mut cpu = CpuAbi {
            esp: sp,
            edi: OBJECT + 0x200,
            ..CpuAbi::default()
        };
        assert_eq!(
            start(START, &mut cpu, &mut mem).unwrap(),
            TransferAbi::ret(HARNESS_EXIT)
        );
        assert_eq!(cpu.eflags & 0x8d5, 0x44);
        assert_eq!(mem.u32(OBJECT + 0x214).unwrap(), state);
    }
}

#[test]
fn point_copy_leaves_loaded_word_on_store_fault() {
    let mut mem = Guest::new();
    mem.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(OBJECT, 42).unwrap();
    let mut ecx = 0;
    assert_eq!(
        copy_word(&mut mem, OBJECT, PATH, &mut ecx)
            .unwrap_err()
            .addr,
        PATH
    );
    assert_eq!(ecx, 42);
}

#[test]
fn distance_trap_reports_the_faulting_subtraction() {
    let mut mem = Guest::new();
    mem.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    mem.set_u32(OBJECT, 0x7f80_0001).unwrap();
    let mut cpu = CpuAbi {
        esp: OBJECT + 0x800,
        eax: OBJECT,
        edi: OBJECT + 0x100,
        mxcsr: 0x1f00,
        ..CpuAbi::default()
    };
    let mut ctx = ExecCtx::new(Runtime::new(mem, Dispatch::default()), 1);
    let site = SITES.iter().find(|site| site.entry == 0x210970).unwrap();
    let result = execute(site, site.entry, &mut cpu, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(result.event_id),
        Some(Event::GuestException {
            pc: 0x210984,
            saved_eip: 0x210984,
            exception: GuestException::SimdException,
            ..
        })
    ));
    assert_eq!(cpu.mxcsr & 1, 1);
    assert_eq!(cpu.esp, OBJECT + 0x7e0);
}

#[test]
fn sites_are_in_address_order() {
    assert_eq!(SITES.len(), 40);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_ai_function_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SCRATCH);
    for site in SITES {
        let entry = site.entry;
        let roots = [Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        }];
        let stands: Vec<u32> = site
            .calls
            .iter()
            .copied()
            .chain([POPS_8, POPS_12, POPS_16])
            .collect();
        let mut reached = BTreeSet::new();
        for case in 0..CASES {
            let mut rng = Rng(u64::from(entry) << 32 | u64::from(case) * 0x9e37_79b9 + 1);
            let words = world(entry, &mut rng);
            let (registers, args) = inputs(entry, &mut rng);
            let seed = rng.next();
            let label = format!("{entry:#x} case {case} {registers:x?} {args:x?}");

            let mut mem = Guest::new();
            mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RX)
                .unwrap();
            mem.map_zeroed(POPS_8, 0x1000, Permissions::RX).unwrap();
            for range in [DATA_GLOBALS, SCRATCH] {
                let len = range.end - range.start;
                mem.map_zeroed(range.start, len, Permissions::RW).unwrap();
                assert!(ram.load(range.start, &vec![0; len as usize]));
            }
            let stack = [(SP, HARNESS_EXIT)].into_iter().chain(
                args.iter()
                    .enumerate()
                    .map(|(i, &v)| (SP + 4 + 4 * i as u32, v)),
            );
            for (at, value) in words.into_iter().chain(stack) {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }

            let mut dispatch = Dispatch::default();
            install(&mut dispatch, image.xbe, &roots).unwrap();
            let calls = Arc::new(Mutex::new(0));
            for &target in &stands {
                let calls = calls.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let mut m = ctx.memory();
                    if target == CHKSTK {
                        let resume = m.u32(c.esp)?;
                        return Ok(check_stack(c, resume));
                    }
                    let mut call = calls.lock().unwrap();
                    *call += 1;
                    let pop = stand_in(target, seed.rotate_left(*call), c, |at, v| {
                        m.set_u32(at, v).unwrap()
                    });
                    m.ret(c, pop)
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let [eax, ecx, edx, ebx, esi, edi] = registers;
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax,
                ecx,
                edx,
                ebx,
                ebp: 0x6666_0002,
                esi,
                edi,
                eflags: 0xad7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut call = 0;
            loop {
                assert!(call < 2000, "{label}: no return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stands.contains(&c.eip)
                })
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                let mut c = lifted::cpu::from_interp(&oracle);
                if c.eip == HARNESS_EXIT {
                    break;
                }
                let at = c.esp as usize;
                let resume = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
                reached.insert(resume);
                if c.eip == CHKSTK {
                    check_stack(&mut c, resume);
                } else {
                    call += 1;
                    let target = c.eip;
                    let pop = stand_in(target, seed.rotate_left(call), &mut c, |at, v| {
                        assert!(ram.load(at, &v.to_le_bytes()));
                    });
                    c.esp += 4 + pop;
                }
                c.eip = resume;
                oracle = lifted::cpu::to_interp(&c);
            }

            let result = Runner {
                max_transfers: 2000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            let mut expected = lifted::cpu::from_interp(&oracle);
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{label}");
            let m = rt.memory();
            for range in [DATA_GLOBALS, SCRATCH] {
                let original = &ram.bytes[range.start as usize..range.end as usize];
                crate::callback_abi::assert_memory(&m, range.start, original, &label);
            }
        }
        for resume in site.resumes {
            assert!(
                reached.contains(resume),
                "{entry:#x} never called to {resume:#x}"
            );
        }
    }
}
