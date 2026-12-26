use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

/// Every entry, resume and stand-in.
const CODE: std::ops::Range<u32> = 0x2_0000..0x42_0000;
/// The retail bytes the switches read their jump tables from.
const TABLES: std::ops::Range<u32> = 0x23_7000..0x23_9000;
const DATA_GLOBALS: std::ops::Range<u32> = 0x44_0000..0x52_0000;
const FRAME_GLOBALS: std::ops::Range<u32> = 0x54_c000..0x55_0000;
/// The key grid, label tables and context rules, then the pulse's constants.
const CONSTANTS: [std::ops::Range<u32>; 2] = [0x44_a000..0x44_b000, 0x45_d000..0x45_f000];
const SCRATCH: std::ops::Range<u32> = 0x60_0000..0x64_0000;
const SP: u32 = 0x63_f000;

const KEYBOARD: u32 = 0x60_0000;
const TEXT_OBJECT: u32 = 0x61_0000;
const TEXT: u32 = 0x61_1000;
const NO_TEXT: u32 = 0x61_1f00;
const NEW: u32 = 0x61_2000;
const WIDGET: u32 = 0x61_3000;
const BITMAP: u32 = 0x61_3100;
const ARGUMENTS: u32 = 0x61_3200;
const LABELS: u32 = 0x61_3300;
const CONTEXT: u32 = 0x61_3400;
const SCREEN_TABLE: u32 = 0x61_4000;
const ITEM_TABLE: u32 = 0x61_4100;
const TEXT_TABLE: u32 = 0x61_4200;
const WIDGET_TABLE: u32 = 0x61_4300;
const RENDER_GLOBALS: u32 = 0x61_5000;
const RENDER_TAGS: u32 = 0x61_6000;

/// Indirect callees: `ret`, `ret 4`, a key's text object, its string and a
/// context's further check.
const METHOD: u32 = 0x33_0000;
const METHOD_4: u32 = 0x33_0010;
const KEY_WIDGET: u32 = 0x33_0020;
const KEY_STRING: u32 = 0x33_0030;
const CHECK: u32 = 0x33_0040;
const METHODS: [u32; 5] = [METHOD, METHOD_4, KEY_WIDGET, KEY_STRING, CHECK];

/// Two values of the profile owner at `0x54e5d4`.
const OWNERS: [u32; 2] = [0x0000_1234, 0x0020_1234];
const CASES: u32 = 1500;
/// The done switch's contexts 0 to 0x15, and none.
const CONTEXTS: u32 = 23;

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

fn pair(low: u32, high: u32) -> u32 {
    low & 0xffff | high << 16
}

/// The case's initial words.
fn world(entry: u32, rng: &mut Rng) -> Vec<(u32, u32)> {
    let context = rng.pick(&[
        0,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        8,
        9,
        10,
        11,
        12,
        13,
        14,
        15,
        16,
        17,
        18,
        19,
        20,
        21,
        14,
        16,
        7,
        5,
        u32::MAX,
    ]);
    let text = match entry {
        0x237c04 | 0x237f2a | 0x238932 | 0x2389c7 | 0x238cba => rng.pick(&[TEXT, TEXT, 0]),
        _ => TEXT,
    };
    let mut w = vec![
        (KEYBOARD, SCREEN_TABLE),
        (KEYBOARD + 0x64, rng.pick(&[0x3f80_0000, 0x3f00_0000, 0])),
        (KEYBOARD + 0xf8, rng.next()),
        (KEYBOARD + 0x610, context),
        (KEYBOARD + 0x614, rng.below(5)),
        (KEYBOARD + 0x818, text),
        (KEYBOARD + 0x81c, TEXT + 2 * rng.below(7)),
        (
            KEYBOARD + 0x820,
            pair(rng.pick(&[2, 4, 8, 16]), rng.below(5)),
        ),
        (KEYBOARD + 0x824, pair(rng.below(11), rng.next() & 0xf)),
        (KEYBOARD + 0x828, rng.below(2)),
        (KEYBOARD + 0x372c, rng.pick(&[u32::MAX, 0])),
        (TEXT_OBJECT, TEXT_TABLE),
        (SCREEN_TABLE + 0x1c, METHOD_4),
        (ITEM_TABLE + 0x3c, KEY_WIDGET),
        (TEXT_TABLE + 8, KEY_STRING),
        (WIDGET_TABLE + 4, METHOD_4),
        (WIDGET_TABLE + 0x3c, METHOD),
        (WIDGET, WIDGET_TABLE),
        (WIDGET + 0x40, rng.pick(&[0, 0x2_0000])),
        (WIDGET + 0x50, rng.pick(&[0, 1, 0x7fff_ffff])),
        (BITMAP + 4, pair(rng.next(), rng.next())),
        (ARGUMENTS, rng.next()),
        (ARGUMENTS + 4, rng.next()),
        (ARGUMENTS + 8, rng.next()),
        (0x4e_034c, RENDER_GLOBALS),
        (RENDER_GLOBALS + 0x108, 1),
        (RENDER_GLOBALS + 0x10c, RENDER_GLOBALS + 0x200),
        (RENDER_GLOBALS + 0x264, 0xabcd_0002),
        (0x4e_3b44, RENDER_TAGS),
        (RENDER_TAGS + 0x28, RENDER_TAGS + 0x100),
        (RENDER_TAGS + 0x148, RENDER_TAGS + 0x200),
        (RENDER_TAGS + 0x278, pair(rng.next(), rng.next())),
        (CLOCK, rng.pick(&[0, 100, 12_345, 0x8000_0010])),
        (CONTROLLER_PROFILE, rng.pick(&[u32::MAX, 0, 1, 1 << 21])),
        (0x54_e5d4, rng.pick(&OWNERS)),
    ];
    // Key -1 and the 47 keys share the item table.
    for key in 0..48 {
        w.push((KEYBOARD + 0x72c + 0x100 * key, ITEM_TABLE));
    }
    for i in 0..22 {
        let rules = CONTEXT_RULES + 8 * i;
        w.push((rules, rng.below(16)));
        w.push((rules + 4, rng.pick(&[0, CHECK])));
    }
    w.push((CONTEXT_RULES - 8, rng.below(16)));
    w.push((CONTEXT_RULES - 4, 0));
    let length = rng.below(20);
    let character = |n: u32, rng: &mut Rng| match n < length {
        true => rng.pick(&[0x20, 0x41, 0x61, 0x31, 0x2e, 0x25a1]),
        false => 0,
    };
    for i in 0..16 {
        let low = character(2 * i, rng);
        let high = character(2 * i + 1, rng);
        w.push((TEXT + 4 * i, pair(low, high)));
    }
    for i in 0..4 {
        w.push((LABELS + 4 * i, rng.next()));
    }
    // The event: `[0]` its type and `[8]` its button.
    match entry {
        0x237797 => w.extend([
            (ARGUMENTS, rng.pick(&[5, 5, 5, 1])),
            (ARGUMENTS + 8, rng.pick(&[0, 1, 1, 2])),
        ]),
        0x237f2a => w.extend([
            (ARGUMENTS, rng.pick(&[1, 2, 3, 4, 5, 5, 5, 5, 6])),
            (ARGUMENTS + 8, rng.pick(&[1, 2, 3, 5, 6, 7, 12, 13, 14, 15])),
        ]),
        0x2377f6 => w.push((NEW + 0xf8, rng.pick(&[0x29, 0x2a, 0x2b, 0x2c, 0x2d, 5]))),
        _ => {}
    }
    w
}

/// `[eax, ecx, edx, ebx, esi, edi]` and the stack arguments.
fn inputs(entry: u32, rng: &mut Rng, context: u32) -> ([u32; 6], Vec<u32>) {
    let mut r: [u32; 6] = std::array::from_fn(|_| rng.next());
    let [eax, ecx, _, ebx, esi, edi] = &mut r;
    let mut args = vec![rng.next(), rng.next()];
    match entry {
        0x23760b | 0x23763f | 0x2377f6 => *ecx = NEW,
        LOAD_VARIANT_OPTIONS | LOAD_PROFILE_EDIT | LOAD => args = vec![ARGUMENTS],
        0x237797 | 0x237f2a => (*ecx, args) = (KEYBOARD, vec![ARGUMENTS]),
        CONSTRUCT => {
            *esi = KEYBOARD;
            args = vec![rng.next(), rng.next(), rng.next()];
        }
        0x237976 | RESET | MOVE_CURSOR | SHIFT | BACKSPACE | 0x238922 | 0x238bf1 | 0x238cba => {
            *eax = KEYBOARD;
            args = vec![rng.pick(&[1, 0, u32::MAX])];
        }
        0x237998 => *ecx = KEYBOARD,
        0x237c04 => (*ecx, args) = (KEYBOARD, vec![CONTEXT]),
        GET_NEXT_KEY => (*eax, args) = (KEYBOARD, vec![rng.pick(&[0, 1, 2, 3, 4, 5])]),
        0x2380a6 | 0x2380c0 | 0x2380d6 | 0x2387fe => args = vec![KEYBOARD],
        VALIDATE | 0x23882f | 0x2388a1 => *esi = KEYBOARD,
        SET_TEXT => {
            *ebx = KEYBOARD;
            let text = if context == 0x10 {
                rng.pick(&[TEXT, 0])
            } else {
                TEXT
            };
            args = vec![text, rng.pick(&[5, 0x11, 0x12, 0x96, 0x97, 0x100, 0x8000])];
        }
        BUTTON => {
            *ecx = KEYBOARD;
            *eax = rng.pick(&[
                0, 5, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x28, 0x28, 0x28, 0x29, 0x2a, 0x2b, 0x2c,
                0xffff,
            ]) | *eax & 0xffff_0000;
        }
        0x238742 | 0x2387a5 | CLEAR_SELECTED => *ebx = KEYBOARD,
        INSERT => (*eax, args) = (KEYBOARD, vec![rng.next()]),
        0x238c21 => {
            *ecx = *ecx & !0xff | rng.below(4);
            args = vec![rng.below(16), TEXT, 0x20];
        }
        0x238c69 => {
            *ecx = *ecx & !0xff | rng.below(4);
            args = vec![rng.below(16), rng.below(5), TEXT, 0x20];
        }
        VALID_GAMERTAG => *edi = TEXT,
        PRECACHE => args = vec![KEYBOARD, LABELS, rng.pick(&[0, 1, 3, u32::MAX])],
        _ => {}
    }
    (r, args)
}

/// The bytes the callee's `ret` pops.
fn popped(target: u32) -> u32 {
    match target {
        METHOD_4 | CHECK | ALLOCATE | 0x215e60 | 0x22ec73 | SET_STRING | 0x236235 | MOVE_CURSOR
        | INSERT | 0x2300ea | GET_NEXT_KEY | NAME_TAKEN | 0x2387fe | 0x22e957 | 0x120df0
        | 0x199bef | 0xabe60 | 0x1a0180 | 0x22d2b7 | 0x13ee20 | 0x2541b2 => 4,
        0x253c8b | SET_TEXT | 0x253ab4 | SEND_INVITE => 8,
        0x23768d | 0x237758 | CONSTRUCT | PRECACHE | FIND_WIDGET | 0x253a73 => 0xc,
        0x22f5ca | 0x20670 | 0x318d0 | DRAW_BITMAP | PREPARE_LOAD | 0x1487c3 => 0x10,
        0x19b527 => 0x18,
        _ => 0,
    }
}

/// A callee's effects: `seed` picks the results, `args` are its first three
/// stack arguments.
fn stand_in(
    target: u32,
    seed: u32,
    args: [u32; 3],
    cpu: &mut CpuAbi,
    mut write: impl FnMut(u32, &[u8]),
) {
    let pick = |from: &[u32]| from[(seed >> 8) as usize % from.len()];
    let shorts = u64::from(seed)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .to_le_bytes();
    match target {
        0x253ab4 => write(args[1], &shorts),
        0x253a73 => write(args[2], &shorts),
        PREPARE_LOAD => {
            // The keyboard and the invites always have a callback.
            // Only the variant name pushes 5 second, and only it tests the slot.
            let callback = if args[1] == 5 {
                pick(&[0, METHOD_4])
            } else {
                METHOD_4
            };
            write(cpu.ecx.wrapping_add(0x1c), &callback.to_le_bytes());
        }
        0x120e20 => write(cpu.ecx, &pick(&OWNERS).to_le_bytes()),
        _ => {}
    }
    cpu.eax = match target {
        ALLOCATE | 0x23768d | 0x237758 | CONSTRUCT => NEW,
        SCREEN | METHOD_4 => KEYBOARD,
        FIND_WIDGET => pick(&[0, WIDGET, WIDGET, WIDGET]),
        KEY_WIDGET => TEXT_OBJECT,
        KEY_STRING => pick(&[TEXT, TEXT, NO_TEXT]),
        0x236235 => pick(&[0, BITMAP, BITMAP, BITMAP]),
        0x22f871 => ARGUMENTS,
        // A widget's method at +3ch answers the object its next call reads.
        METHOD => WIDGET,
        // Retail tests all of EAX: answer zero, and a nonzero with AL clear.
        IS_IN_SET | IS_SPACE | 0x321e23 => pick(&[0, 1, (seed | 1) << 8]),
        WIDE_LENGTH => pick(&[0, 1, 2, 3, 5, 15, 40]),
        VALIDATE => pick(&[0, 0, 1, 2]),
        GET_NEXT_KEY => seed & !0xff | pick(&[0x29, 0x2a, 0x2b, 0x2c, 5, 0x90]),
        0x1480ff | PROFILE_INDEX | 0xabe60 => pick(&[u32::MAX, 0, 3]),
        _ => seed & !0xff | pick(&[0, 1, 1]),
    };
    cpu.ecx = 0xdddd;
    cpu.edx = match target {
        SCREEN => cpu.edx,
        PREPARE_LOAD => 0,
        _ => 0xeeee,
    };
    cpu.eflags = 0x246;
}

type Call = (u32, [u32; 8]);

fn call(target: u32, c: &CpuAbi) -> Call {
    let registers = [c.eax, c.ecx, c.edx, c.ebx, c.esi, c.edi, c.ebp, c.esp];
    (target, registers)
}

fn word_at(bytes: &[u8], at: u32) -> u32 {
    let at = at as usize;
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[test]
fn sites_are_in_address_order() {
    assert_eq!(SITES.len(), 37);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
    // The profile-creating contexts stay guest code.
    for entry in [0x238537, 0x2385d6, 0x238642, 0x2386c5] {
        assert!(entries().all(|e| e != entry));
    }
}

#[test]
fn a_character_that_is_no_letter_or_digit_is_asked_whether_it_is_a_space() {
    let mut m = Guest::new();
    m.map_zeroed(KEYBOARD, 0x1000, Permissions::RW).unwrap();
    m.set_u32(KEYBOARD + 0x818, KEYBOARD + 0x900).unwrap();
    let mut c = CpuAbi {
        esi: KEYBOARD,
        esp: KEYBOARD + 0x800,
        ..CpuAbi::default()
    };
    validate(0x238154, &mut c, &mut m).unwrap();
    assert_eq!(m.u32(c.esp).unwrap(), 0x23816f);
}

#[test]
fn held_callbacks_are_pinned() {
    for callback in [
        0x2b80b9,
        0x2b80c9,
        0x1a2cb7,
        0x23760b,
        0x23763f,
        LOAD_VARIANT_OPTIONS,
        LOAD,
        0x2380a6,
        0x2380c0,
        0x2380d6,
    ] {
        assert!(targets().any(|pc| pc == callback), "{callback:#x}");
    }
}

#[test]
fn pending_caret_exception_precedes_the_next_operand() {
    let mut m = Guest::new();
    m.map_zeroed(CLOCK & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    let mut c = CpuAbi {
        eax: KEYBOARD,
        ..CpuAbi::default()
    };
    c.x87.status = 0x8081;
    let before = c.x87;
    let raw = render(0x237d26, &mut c, &mut m).unwrap();
    let mut ctx = ExecCtx::new(Runtime::new(m, Dispatch::default()), 1);
    let transfer = finish_pulse(&c, &mut ctx, raw);
    assert_eq!(c.x87, before);
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: 0x237d35,
            saved_eip: 0x237d35,
            exception: runtime::events::GuestException::FpError { status: 0x8081 },
            ..
        })
    ));
}

/// A grid of one code never advances to a distinct key.
#[test]
fn a_cursor_with_nowhere_to_go_yields_without_pushing_again() {
    let mut m = Guest::new();
    m.map_zeroed(KEY_GRID & !0xfff, 0x1000, Permissions::RW)
        .unwrap();
    m.map_zeroed(KEYBOARD, 0x1000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        eax: KEYBOARD,
        esp: KEYBOARD + 0x900,
        ..CpuAbi::default()
    };
    for (direction, header) in [(1, 0x237eda), (2, 0x237ea4), (3, 0x237e6f), (4, 0x237e37)] {
        c.eax = KEYBOARD;
        c.esp = KEYBOARD + 0x900;
        m.set_u32(c.esp + 4, direction).unwrap();
        assert!(site_at(GET_NEXT_KEY).resumes.contains(&header));
        for pc in [GET_NEXT_KEY, header] {
            assert_eq!(
                next_key(pc, &mut c, &mut m).unwrap(),
                TransferAbi::resume(header)
            );
            assert_eq!(c.esp, KEYBOARD + 0x8fc);
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_keyboard_function_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SCRATCH);
    for site in SITES {
        let entry = site.entry;
        let mut roots = vec![root(entry)];
        let mut stands: Vec<u32> = site.calls.iter().copied().chain(METHODS).collect();
        // The done key's shift states run the relabelling in place, so its
        // resume has to be installed.
        if entry == BUTTON {
            roots.push(root(SHIFT));
            stands.retain(|&t| t != SHIFT);
            stands.push(0x2541b2);
        }
        let mut reached = BTreeSet::new();
        // The done key once more in every context, with each callee
        // answering zero, so that every arm of its switch is taken.
        let scripted = if entry == BUTTON { CONTEXTS } else { 0 };
        for case in 0..CASES + scripted {
            let forced = case.checked_sub(CASES);
            let mut rng = Rng(u64::from(entry) << 32 | u64::from(case) * 0x9e37_79b9 + 1);
            let mut words = world(entry, &mut rng);
            if entry == 0x2388a1 {
                words.push((0x46_eeb6, case % 3));
                words.push((0x46_e814, rng.next()));
                words.push((0x46_eeb2, rng.next()));
            }
            if let Some(context) = forced {
                // Past the last context is "none", which skips the check.
                let context = match context + 1 {
                    CONTEXTS => u32::MAX,
                    _ => context,
                };
                words.push((KEYBOARD + 0x610, context));
                words.push((KEYBOARD + 0x372c, u32::MAX));
            }
            let context = words
                .iter()
                .find(|w| w.0 == KEYBOARD + 0x610)
                .map_or(0, |w| w.1);
            let (mut registers, args) = inputs(entry, &mut rng, context);
            let mut seed = rng.next();
            if forced.is_some() {
                registers[0] = 0x28;
                seed = 0;
            }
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
            for range in [DATA_GLOBALS, FRAME_GLOBALS, SCRATCH] {
                let len = range.end - range.start;
                mem.map_zeroed(range.start, len, Permissions::RW).unwrap();
                assert!(ram.load(range.start, &vec![0; len as usize]));
            }
            for range in CONSTANTS {
                let bytes = image
                    .xbe
                    .bytes_at(range.start, (range.end - range.start) as usize)
                    .unwrap();
                mem.write_bytes(range.start, bytes, 1).unwrap();
                assert!(ram.load(range.start, bytes));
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
                    let mut args = [0; 3];
                    for (i, arg) in args.iter_mut().enumerate() {
                        *arg = m.u32(c.esp.wrapping_add(4 + 4 * i as u32))?;
                    }
                    let seed = seed.rotate_left(calls.len() as u32);
                    stand_in(target, seed, args, c, |at, v| {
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
                mxcsr: 0x1f80,
                ..CpuAbi::default()
            };
            cpu.x87.control = 0x027f;
            cpu.x87.tag = 0xffff;
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_calls = Vec::new();
            loop {
                assert!(expected_calls.len() < 2000, "{label}: no return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stands.contains(&c.eip)
                })
                .unwrap_or_else(|error| panic!("{label}: {error}"));
                let mut c = lifted::cpu::from_interp(&oracle);
                if c.eip == HARNESS_EXIT {
                    break;
                }
                let resume = word_at(&ram.bytes, c.esp);
                let args = [4, 8, 12].map(|at| word_at(&ram.bytes, c.esp + at));
                reached.insert(resume);
                let target = c.eip;
                // The override sees ESP at the return address too.
                expected_calls.push(call(target, &c));
                let seed = seed.rotate_left(expected_calls.len() as u32);
                stand_in(target, seed, args, &mut c, |at, v| {
                    assert!(ram.load(at, v));
                });
                c.esp += 4 + popped(target);
                c.eip = resume;
                oracle = lifted::cpu::to_interp(&c);
            }

            let result = Runner {
                max_transfers: 2000,
            }
            .run(&mut cpu, &mut ctx, entry);
            let event = ctx.event(result.event_id);
            assert!(
                matches!(event, Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            assert_eq!(*calls.lock().unwrap(), expected_calls, "{label}");
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{label}");
            let m = rt.memory();
            for range in [DATA_GLOBALS, FRAME_GLOBALS, SCRATCH] {
                let original = &ram.bytes[range.start as usize..range.end as usize];
                crate::callback_abi::assert_memory(&m, range.start, original, &label);
            }
        }
        // The four cursor back edges are exercised by the single-key grid.
        if entry == GET_NEXT_KEY {
            continue;
        }
        for &resume in site.resumes {
            assert!(
                reached.contains(&resume),
                "{entry:#x} never called to {resume:#x}"
            );
        }
    }
}

fn root(entry: u32) -> Root {
    Root {
        entry,
        feature: FEATURE.into(),
        point: NAME.into(),
    }
}

fn site_at(entry: u32) -> &'static Site {
    SITES.iter().find(|s| s.entry == entry).unwrap()
}

#[test]
fn the_done_keys_are_refused_without_the_shift_entry() {
    let mut dispatch = Dispatch::default();
    assert!(require_shift(&dispatch, &[root(BUTTON)]).is_err());
    assert!(require_shift(&dispatch, &[root(BUTTON), root(SHIFT)]).is_ok());
    assert!(require_shift(&dispatch, &[root(SHIFT)]).is_ok());
    // A stranger at the entry does not implement the resume.
    dispatch.register_override(SHIFT, "test callee", |_, _, _| Ok(TransferAbi::jump(0)));
    assert!(require_shift(&dispatch, &[root(BUTTON)]).is_err());

    let mut dispatch = Dispatch::default();
    register(&mut dispatch, site_at(SHIFT));
    assert!(require_shift(&dispatch, &[root(BUTTON)]).is_ok());
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn a_refused_installation_registers_nothing() {
    let image = crate::callback_abi::image();
    let mut dispatch = Dispatch::default();
    // `0x23760b` comes first and is fine on its own.
    let roots = [root(0x23760b), root(BUTTON)];
    assert!(install(&mut dispatch, image.xbe, &roots).is_err());
    for site in [site_at(0x23760b), site_at(BUTTON), site_at(SHIFT)] {
        assert_eq!(dispatch.override_name(site.entry), None);
        assert!(!site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)));
    }
    // The partner may come from an earlier installation.
    install(&mut dispatch, image.xbe, &[root(SHIFT)]).unwrap();
    install(&mut dispatch, image.xbe, &[root(BUTTON)]).unwrap();
}

/// The four shift keys through both entries on the real dispatcher: `0x29`
/// jumps to `SHIFT`, the others relabel inside `BUTTON` and resume in
/// `SHIFT`'s `0x238bdb`.
#[test]
fn every_shift_key_relabels_across_both_entries() {
    const RELABEL: u32 = 0x25_41b2;
    for (key, state, labels) in [
        (0x29, 1, PLAIN_LABELS),
        (0x2a, 2, SYMBOL_LABELS),
        (0x2b, 4, ACCENT_LABELS),
        (0x2c, 8, EXTRA_LABELS),
    ] {
        let mut mem = Guest::new();
        mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RX)
            .unwrap();
        mem.map_zeroed(CONSTANTS[0].start, 0x1000, Permissions::RW)
            .unwrap();
        mem.map_zeroed(SCRATCH.start, SCRATCH.end - SCRATCH.start, Permissions::RW)
            .unwrap();
        for table in [PLAIN_LABELS, SYMBOL_LABELS, ACCENT_LABELS, EXTRA_LABELS] {
            mem.set_u32(table, table).unwrap();
        }
        mem.set_u32(SP, HARNESS_EXIT).unwrap();

        let mut dispatch = Dispatch::default();
        register(&mut dispatch, site_at(BUTTON));
        register(&mut dispatch, site_at(SHIFT));
        let labelled = Arc::new(Mutex::new(Vec::new()));
        let seen = labelled.clone();
        dispatch.register_override(RELABEL, "test callee", move |c, ctx, _| {
            let m = ctx.memory();
            seen.lock()
                .unwrap()
                .push((m.u32(c.esp.wrapping_add(4))?, c.edi));
            m.ret(c, 4)
        });
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let mut cpu = CpuAbi {
            eip: BUTTON,
            esp: SP,
            eax: key,
            ecx: KEYBOARD,
            ebx: 0x1111,
            esi: 0x2222,
            edi: 0x3333,
            ebp: 0x4444,
            ..CpuAbi::default()
        };
        let result = Runner { max_transfers: 500 }.run(&mut cpu, &mut ctx, BUTTON);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{key:#x}: {result:?}"
        );
        assert_eq!(
            [cpu.esp, cpu.ebx, cpu.esi, cpu.edi, cpu.ebp],
            [SP + 4, 0x1111, 0x2222, 0x3333, 0x4444],
            "{key:#x}"
        );
        assert_eq!(word(&rt.memory(), KEYBOARD + 0x826).unwrap(), state);
        let labelled = labelled.lock().unwrap();
        assert_eq!(labelled.len(), 47, "{key:#x}");
        assert_eq!(labelled[0], (labels, KEYBOARD + 0x82c), "{key:#x}");
        assert_eq!(labelled[46].1, KEYBOARD + 0x82c + 46 * 0x100, "{key:#x}");
    }
}

#[test]
fn cursor_write_fault_preserves_the_comparison_flags() {
    let mut m = Guest::new();
    m.map_zeroed(KEYBOARD, 0x1000, Permissions::RX).unwrap();
    for pc in [0x237eda, 0x237ea4, 0x237e6f, 0x237e37] {
        let mut c = CpuAbi {
            eax: KEYBOARD,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        let before = c;
        let fault = next_key(pc, &mut c, &mut m).unwrap_err();
        assert_eq!(fault.access, Access::Write);
        assert_eq!(c, before);
    }
}
