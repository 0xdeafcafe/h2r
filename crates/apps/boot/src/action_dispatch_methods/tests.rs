use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

const SCRATCH: std::ops::Range<u32> = 0x60_0000..0x64_0000;
const DATA_GLOBALS: std::ops::Range<u32> = 0x44_0000..0x52_0000;
/// Every entry, resume and stand-in.
const CODE: std::ops::Range<u32> = 0x3_0000..0x42_0000;
const SP: u32 = 0x63_f000;

const OBJECT: u32 = 0x60_3000;
const COMPONENT: u32 = 0x400;
const DEFINITION: u32 = 0x600;
const TAG_DATA: u32 = 0x61_2000;
const SEATS: u32 = 0x61_3000;
const SEED: u32 = 0x61_4000;
const FLAGGED: u32 = 0x61_5000;
const PARAMS: u32 = 0x61_6000;
const VALUE: u32 = 0x61_6100;
const METHODS: u32 = 0x61_7000;
const OUT: [u32; 2] = [0x61_8000, 0x61_8100];
const REQUEST: u32 = 0x61_9000;

/// An action type's method.
const METHOD: u32 = 0x33_0000;

const CASES: u32 = 1500;

/// Around the reload switches' index and jump tables.
const TABLES: std::ops::Range<u32> = 0xe_7000..0xe_8000;

const UNMAPPED: u32 = 0x7000_0000;
/// Both arms, values whose `jmp` reads the zero after them, and one whose
/// index byte is unmapped.
const RELOADS: [u32; 8] = [0, 1, 10, 11, 2, 5, 9, UNMAPPED];

const EVENTS: [u32; 16] = [
    0x0c00_0077,
    0x0a00_05b9,
    0x0b00_05b2,
    0x0bff_0073,
    0x0bff_0075,
    0x0500_000a,
    0x0900_06b2,
    0x0a00_0040,
    0x0e00_067d,
    0x1100_0074,
    0x1100_0076,
    0x1400_05b3,
    0x0c00_06b3,
    0x0c00_06cd,
    0x0e00_0038,
    0x0000_0001,
];

/// Animation identifiers, both switched on and unknown.
const ANIMATIONS: [u32; 28] = [
    0x0800_061e,
    0x0600_00cd,
    0x0500_00c3,
    0x0400_004a,
    0x0400_069d,
    0x0600_00cc,
    0x0800_0025,
    0x0600_06ac,
    0x0700_0543,
    0x0800_00c4,
    0x0e00_003b,
    0x0b00_006d,
    0x0a00_003e,
    0x0a00_0066,
    0x0d00_0539,
    0x0f00_003a,
    0x0f00_067f,
    0x1000_067e,
    0x0600_0007,
    0x0b00_053f,
    0x0f00_0545,
    0x0500_0281,
    0x0500_0534,
    0x1100_01b4,
    0x8000_0000,
    0x0200_0000,
    0x0600_0085,
    0x0700_005d,
];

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
    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.below(from.len() as u32) as usize]
    }
}

/// A handle strictly after object `i`, or none, so chains end.
fn later(rng: &mut Rng, i: u32) -> u32 {
    if i == 3 || rng.below(4) == 0 {
        u32::MAX
    } else {
        i + 1 + rng.below(3 - i)
    }
}

fn bytes(rng: &mut Rng, from: &[u32]) -> u32 {
    (0..4).fold(0, |all, i| all | rng.pick(from) << (8 * i))
}

/// The case's initial words.
fn world(entry: u32, rng: &mut Rng) -> Vec<(u32, u32)> {
    let mut w = vec![
        (OBJECTS, 0x60_1000),
        (0x60_1044, 0x60_2000),
        (TAGS, 0x61_1000),
        (RANDOM, SEED),
        (SEED, rng.next()),
        (REQUEST, rng.below(64)),
        (FLAGGED + 0x10, bytes(rng, &[0, 1, 1, 8, 0x10])),
        (VALUE, rng.pick(&RELOADS)),
        (PARAMS, rng.pick(&ANIMATIONS)),
        (
            PARAMS + 4,
            match entry {
                0xeccc0 => rng.below(6),
                _ => bytes(rng, &[0, 1]),
            },
        ),
        (PARAMS + 8, rng.next()),
        (PARAMS + 0xc, rng.next()),
        (PARAMS + 0x10, rng.next()),
        (TAG_DATA + 0x1cc, SEATS),
        (TAG_DATA + 0x290, rng.pick(&[2, 3]) << 16),
    ];
    for tag in 0..4 {
        w.push((0x61_1008 + 16 * tag, TAG_DATA));
    }
    for seat in 0..3 {
        let at = SEATS + 0xb0 * seat;
        w.push((at, rng.pick(&[0, 0x2000])));
        w.push((at + 0x3c, rng.pick(&[0xffff, 0, 1]) << 16));
    }
    for i in 0..4 {
        w.push((STRIKES + 8 + 12 * i, rng.next()));
    }
    for n in 0..64 {
        let table = METHODS + 0x10 * (n % 4);
        w.push((ACTION_TYPES + 4 * n, table));
    }
    for i in 0..4 {
        w.push((METHODS + 0x10 * i, METHOD));
        w.push((METHODS + 0x10 * i + 8, rng.pick(&[0, METHOD])));
        w.push((METHODS + 0x10 * i + 0xc, rng.pick(&[0, METHOD])));
    }
    for i in 0..4 {
        let object = OBJECT + 0x1000 * i;
        let definition = object + DEFINITION;
        let component = object + COMPONENT;
        let held = bytes(rng, &[0, 1, 0xff]);
        w.extend([
            (0x60_2000 + 12 * i, rng.below(3) << 24),
            (0x60_2008 + 12 * i, object),
            (object, i),
            (object + 4, rng.pick(&[0, 1 << 26])),
            (object + 0xc, later(rng, i)),
            (object + 0x10, later(rng, i)),
            (object + 0x14, rng.pick(&[u32::MAX, 0, 1, 2, 3])),
            (object + 0xa8, rng.pick(&[0, 1]) << 16),
            (object + 0x128, DEFINITION << 16),
            (object + 0x13c, rng.pick(&[u32::MAX, 7])),
            (object + 0x1fc, rng.pick(&[0xffff, 0, 1])),
            (object + 0x210, held << 16),
            // Often equal to the held bytes above.
            (
                object + 0x214,
                if rng.below(2) == 0 {
                    held << 16
                } else {
                    bytes(rng, &[0, 1, 0xff]) << 16
                },
            ),
            (object + 0x344, COMPONENT << 16),
            (object + 0x3dc, rng.pick(&[0, 4, 5])),
        ]);
        for hand in 0..4 {
            w.push((object + 0x218 + 4 * hand, rng.pick(&[u32::MAX, 0, 1, 2, 3])));
        }
        for at in [0x34, 0x40, 0x44, 0x4c, 0x50] {
            w.push((component + at, rng.pick(&[0, 1, 0x0001_0000, 0xffff_ffff])));
        }
        w.extend([
            (
                component + 4,
                rng.next() & rng.pick(&[u32::MAX, 0, 1 << 26]),
            ),
            (component + 8, rng.next()),
            (component + 0xc, bytes(rng, &[0, 1, 2, 3])),
            (component + 0x36 - 2, rng.pick(&[0, 2]) << 16),
        ]);
        // Seat handles, indices and flag bytes of the definition.
        for (handle, index, flags) in [(0x40, 0x46, 0x50), (0, 6, 0x10), (0x20, 0x26, 0x30)] {
            w.extend([
                (definition + handle, rng.pick(&[u32::MAX, 1])),
                (definition + index - 2, rng.pick(&[0, 0xffff_0000])),
                (definition + flags, bytes(rng, &[0, 1, 0xfe, 0xff])),
            ]);
        }
        w.extend([
            (definition + 0x70, rng.pick(&ANIMATIONS)),
            (definition + 0x7c, rng.pick(&[0, 0x0700_005c, 0x0700_005d])),
        ]);
    }
    w
}

/// `[eax, ecx, edx, ebx, esi, edi]` and the stack arguments.
fn inputs(entry: u32, rng: &mut Rng) -> ([u32; 6], Vec<u32>) {
    let mut r: [u32; 6] = std::array::from_fn(|_| rng.next());
    let [eax, ecx, _, ebx, esi, edi] = &mut r;
    let unit = rng.below(4);
    let flag = rng.below(2);
    let mut args = vec![unit, rng.next()];
    match entry {
        0xe6800 => *eax = FLAGGED,
        0xe6900 => (*eax, *edi) = (rng.pick(&[unit, u32::MAX]), REQUEST),
        0xe6960 | 0xe69c0 => (*ecx, *edi) = (unit, rng.below(64)),
        0xe6a20 => {
            (*eax, *esi) = (rng.pick(&EVENTS), unit);
            args = vec![rng.below(4), rng.below(4)];
        }
        0xe6b00 => {
            *ebx = unit;
            args = vec![
                rng.pick(&ANIMATIONS),
                rng.pick(&[0, OUT[0]]),
                rng.pick(&[0, OUT[0], OUT[1]]),
            ];
        }
        0xe6fe0 => (*eax, *ecx) = (unit, rng.below(64)),
        0xe7020 => {
            (*ebx, *edi) = (rng.pick(&[0, OUT[0]]), unit);
            args = vec![rng.next()];
        }
        0xe70b0 => (*ecx, *eax) = (unit, OUT[0]),
        0xe70e0 => *eax = unit,
        0xe7280 => args = vec![unit, VALUE],
        0xe7320 => args = vec![unit, rng.pick(&RELOADS)],
        0xe73c0 => args = vec![unit, rng.pick(&[0, 1, 2, u32::MAX])],
        0xe8460 => {
            *eax = flag;
            args = vec![unit];
        }
        0xe8510 => {
            *ebx = *ebx & !0xff | flag;
            args = vec![unit, rng.below(2), rng.below(2)];
        }
        0xe8b20 | 0xe8c10 | 0xe8d10 => args = vec![unit, rng.pick(&[8, 0, 5, 40])],
        0xe9370 | 0xe9500 | 0xea830 | 0xec2d0 | 0xec940 | 0xec970 | 0xecb80 | 0xeccc0 | 0xed680 => {
            args = vec![unit, PARAMS]
        }
        // It copies `params+4..10h` to the component's `+20h..2Ch`: run
        // the two over each other too.
        0xecd50 => {
            let component = OBJECT + 0x1000 * unit + COMPONENT;
            args = vec![
                unit,
                rng.pick(&[PARAMS, component + 0x18, component + 0x20]),
            ];
        }
        _ => {}
    }
    (r, args)
}

/// The bytes the callee's `ret` pops.
fn popped(target: u32) -> u32 {
    match target {
        EVENT | PLAY_ANIMATION | HAS_ANIMATION | THROW_ANIMATE | HOLSTER | STOP_WEAPON
        | CLEAR_OVERLAY | DROP_WEAPON | CAN_SWITCH | SWITCH_END | EXIT_SEAT | CLEAR_ACTION
        | PERCH_DONE | DEPLOY | REMAINING => 4,
        FIND_ANIMATION | RELOAD | ATTACH_WEAPON | VEHICLE_ANIMATION | HAS_SEAT | ENTRY_DONE
        | ENTRY_STATE | EJECT | POSTURE_EXIT | REPORT_SUBMIT | METHOD => 8,
        SWITCH_START | EXIT | SWAP_SEAT | POSTURE_EXIT_END => 0xc,
        THROW | START_OVERLAY | READY_WEAPON | SET_POSTURE => 0x10,
        ENTER_SEAT => 0x18,
        QUEUE_ANIMATION => 0x1c,
        _ => 0,
    }
}

/// A callee's effects. `seed` picks the results, `fifth` is its fifth
/// stack argument.
fn stand_in(
    target: u32,
    seed: u32,
    fifth: u32,
    cpu: &mut CpuAbi,
    mut write: impl FnMut(u32, &[u8]),
) {
    let pick = |from: &[u32]| from[(seed >> 8) as usize % from.len()];
    match target {
        CURRENT_ANIMATION => {
            let found = pick(&[0x0600_0085, 0x0400_069d, 0x0600_06ac, 0x0700_005d, 0]);
            write(cpu.edx, &found.to_le_bytes());
            // ESI takes the animation and EDX the second word; callers
            // compare one or the other, so pick them apart.
            let animation: u32 =
                [0x0600_0085, 0x0400_069d, 0x0600_06ac, 0x0700_005d, 0][(seed >> 16) as usize % 5];
            write(cpu.esi, &animation.to_le_bytes());
        }
        POSTURE => write(cpu.eax, &(pick(&[0, 2]) as u16).to_le_bytes()),
        // Boarding passes no out pointer.
        ENTER_SEAT if fifth != 0 => write(fifth, &[(seed >> 16) as u8 & 1]),
        _ => {}
    }
    cpu.eax = match target {
        REMAINING => pick(&[1, 2]),
        // Retail writes through EAX and returns it unchanged.
        POSTURE => cpu.eax,
        HAS_SEAT => pick(&[0, 1]),
        _ if seed & 1 != 0 => seed,
        _ => seed & !0xff,
    };
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
}

type Call = (u32, [u32; 8]);

fn call(target: u32, c: &CpuAbi) -> Call {
    let registers = [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi, c.ebp, c.esp];
    (target, registers)
}

/// How the original leaves a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum End {
    Return,
    /// A `jmp` to address 0.
    Null,
    Fault,
}

fn word_at(bytes: &[u8], at: u32) -> u32 {
    let at = at as usize;
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[test]
fn animation_stack_fault_preserves_the_shifted_header_offset() {
    let mut m = Guest::new();
    m.map_zeroed(OBJECTS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    m.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    m.set_u32(OBJECTS, OBJECT).unwrap();
    let mut c = CpuAbi {
        esp: OBJECT + 12,
        ebx: 1,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    assert_eq!(
        animation_finished(0xe6b00, &mut c, &mut m)
            .unwrap_err()
            .addr,
        OBJECT - 4
    );
    assert_eq!((c.esp, c.ebp), (OBJECT, 12));
    assert_eq!(c.eflags & 0xcd5, 0x404);
    assert_eq!(c.eflags_defined & 0x8d5, 0xc5);
}

#[test]
fn cyclic_vehicle_children_yield_at_the_walk_headers() {
    let mut m = Guest::new();
    m.map_zeroed(OBJECTS & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    m.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    let headers = OBJECT + 0x800;
    m.set_u32(OBJECTS, OBJECT + 0x500).unwrap();
    m.set_u32(OBJECT + 0x544, headers).unwrap();
    m.set_u32(headers + 8, OBJECT).unwrap();
    for pc in [0xe9320, 0xe93f0, 0xe9580] {
        let s = SITES.iter().find(|s| s.resumes.contains(&pc)).unwrap();
        let mut c = CpuAbi {
            ecx: headers,
            ebx: u32::MAX,
            esp: SP,
            ..CpuAbi::default()
        };
        assert_eq!(
            (s.run)(pc, &mut c, &mut m).unwrap(),
            TransferAbi::resume(pc)
        );
        assert_eq!(c.esp, SP);
    }
}

#[test]
fn a_matching_current_animation_asks_for_its_follow_up() {
    let mut m = Guest::new();
    m.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        eax: 1,
        esp: OBJECT + 0x800,
        ..CpuAbi::default()
    };
    // Above the saved ESI, the slot the callee filled through ESI.
    m.set_u32(c.esp + 0x10, 0x0600_0085).unwrap();
    validate_animation(0xe706a, &mut c, &mut m).unwrap();
    assert_eq!(m.u32(c.esp).unwrap(), 0xe7086);
}

#[test]
fn sites_are_in_address_order() {
    assert_eq!(SITES.len(), 46);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_action_function_matches_the_original() {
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
        // A function that calls itself runs on both sides.
        let stands: Vec<u32> = site
            .calls
            .iter()
            .copied()
            .filter(|&t| t != entry)
            .chain([METHOD])
            .collect();
        let mut reached = BTreeSet::new();
        let mut ends = BTreeSet::new();
        for case in 0..CASES {
            let mut rng = Rng(u64::from(entry) << 32 | u64::from(case) * 0x9e37_79b9 + 1);
            let words = world(entry, &mut rng);
            let (registers, args) = inputs(entry, &mut rng);
            let seed = rng.next();
            let label = format!("{entry:#x} case {case} {registers:x?} {args:x?}");

            let mut mem = Guest::new();
            mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RW)
                .unwrap();
            let tables = image
                .xbe
                .bytes_at(TABLES.start, (TABLES.end - TABLES.start) as usize)
                .unwrap();
            mem.write_bytes(TABLES.start, tables, 1).unwrap();
            mem.protect(CODE.start, Permissions::RX).unwrap();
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
            let calls = Arc::new(Mutex::new(Vec::<Call>::new()));
            for &target in &stands {
                let calls = calls.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let mut m = ctx.memory();
                    let mut calls = calls.lock().unwrap();
                    calls.push(call(target, c));
                    let fifth = m.u32(c.esp.wrapping_add(0x14))?;
                    let seed = seed.rotate_left(calls.len() as u32);
                    stand_in(target, seed, fifth, c, |at, v| {
                        m.write_bytes(at, v, 1).unwrap()
                    });
                    m.ret(c, popped(target))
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
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            let end = loop {
                let ran = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    matches!(c.eip, 0 | HARNESS_EXIT) || stands.contains(&c.eip)
                });
                if let Err(error) = ran {
                    use ir::interp::Exit;
                    use lifted::code::StepError;
                    // The interpreter can stop at a validated switch before
                    // following its literal null target. Check the exact jump.
                    match error {
                        StepError::Exit(Exit::UnknownTarget { pc, target: 0 })
                            if matches!((entry, pc), (0xe7280, 0xe72c0) | (0xe7320, 0xe7373)) =>
                        {
                            break End::Null;
                        }
                        StepError::Exit(Exit::Memory { pc, fault }) => {
                            let index = match (entry, pc) {
                                (0xe7280, 0xe72b6) => 0xe7310,
                                (0xe7320, 0xe736c) => 0xe73a8,
                                _ => panic!("{label}: {error}"),
                            };
                            assert_eq!(
                                (fault.addr, fault.write),
                                (UNMAPPED + index, false),
                                "{label}"
                            );
                            break End::Fault;
                        }
                        _ => panic!("{label}: {error}"),
                    }
                }
                let mut c = lifted::cpu::from_interp(&oracle);
                match c.eip {
                    HARNESS_EXIT => break End::Return,
                    0 => break End::Null,
                    _ => {}
                }
                let resume = word_at(&ram.bytes, c.esp);
                let fifth = word_at(&ram.bytes, c.esp + 0x14);
                reached.insert(resume);
                let target = c.eip;
                // The override sees ESP at the return address too.
                expected_calls.push(call(target, &c));
                let seed = seed.rotate_left(expected_calls.len() as u32);
                stand_in(target, seed, fifth, &mut c, |at, v| {
                    assert!(ram.load(at, v));
                });
                c.esp += 4 + popped(target);
                c.eip = resume;
                oracle = lifted::cpu::to_interp(&c);
            };
            ends.insert(end);

            let result = Runner {
                max_transfers: 2000,
            }
            .run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            let ended = match end {
                End::Return => matches!(event, Some(Event::HarnessExit)),
                End::Null => matches!(event, Some(Event::UnsupportedTarget { target: 0, .. })),
                End::Fault => {
                    let index = if entry == 0xe7280 { 0xe7310 } else { 0xe73a8 };
                    matches!(event, Some(Event::MemoryFault { fault, .. })
                        if fault.addr == UNMAPPED + index && fault.len == 1 && fault.access == Access::Read)
                }
            };
            assert!(ended, "{label}: {end:?} {result:?}");
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
            let mut expected = lifted::cpu::from_interp(&oracle);
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{label}");
            let m = rt.memory();
            for range in [DATA_GLOBALS, SCRATCH] {
                let original = &ram.bytes[range.start as usize..range.end as usize];
                crate::callback_abi::assert_memory(&m, range.start, original, &label);
            }
        }
        if matches!(entry, 0xe7280 | 0xe7320) {
            assert_eq!(
                ends,
                BTreeSet::from([End::Return, End::Null, End::Fault]),
                "{entry:#x}"
            );
        }
        for &resume in site.resumes {
            // The recursive call's return is inside the oracle's own run.
            assert!(
                matches!(resume, 0xe9320 | 0xe9359 | 0xe93f0 | 0xe9580)
                    || reached.contains(&resume),
                "{entry:#x} never called to {resume:#x}"
            );
        }
    }
}
