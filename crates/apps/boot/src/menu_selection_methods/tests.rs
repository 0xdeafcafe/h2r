use super::*;
use crate::callback_abi::assert_memory;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 50);
    for callback in [
        ARRAY_DTOR,
        CONFIRM_JOIN,
        CONFIRM_BOOT_CLAN,
        CONFIRM_BOOT_SQUAD,
    ] {
        assert!(
            entries().chain(targets()).any(|pc| pc == callback),
            "{callback:#x}"
        );
    }
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<u32>(), 3011);
    for site in SITES.iter() {
        assert!(
            site.resumes
                .iter()
                .all(|r| (site.entry..site.entry + site.len).contains(r))
        );
    }
    assert!(VARIANTS.windows(2).all(|p| p[0].entry < p[1].entry));
}

#[test]
fn confirmation_push_fault_precedes_controller_shift() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        esp: WORLD + 8,
        ecx: 3,
        ..CpuAbi::default()
    };
    assert!(ask(&mut cpu, &mut mem, CONFIRM_BOOT_SQUAD, [0x97, 3], 0x2b_6105).is_err());
    assert_eq!((cpu.esp, cpu.edx), (WORLD, 1));
    assert_eq!(cpu.eflags & 0x8d5, 0);
}

#[test]
fn the_player_menu_kind_picks_a_loader() {
    const BASE: u32 = 0x61_0000;
    let mut mem = Guest::new();
    mem.map_zeroed(BASE, 0x2000, Permissions::RW).unwrap();
    mem.set_u32(BASE + 0x1800, HARNESS_EXIT).unwrap();
    for (kind, loader) in [
        (0, 0x2b_7152),
        (1, 0x2b_71f0),
        (2, 0x2b_7201),
        (3, 0x2b_7212),
        (4, 0x2b_7223),
        (5, 0x2b_7152),
    ] {
        mem.set_u32(BASE + 0x10e8, kind).unwrap();
        let mut cpu = CpuAbi {
            ecx: BASE,
            esp: BASE + 0x1800,
            ..CpuAbi::default()
        };
        assert!(load_function(&mut cpu, &mut mem, 0).is_ok());
        assert_eq!(cpu.eax, loader);
        assert!(entries().any(|pc| pc == loader));
    }
}

// Above the image: the screen, what it points at and the stack.
const WORLD: u32 = 0x80_0000;
const SIZE: u32 = 0x82_0000;
const SCREEN: u32 = WORLD + 0x1000;
const PARAMS: u32 = WORLD + 0x9000;
const SOURCE: u32 = WORLD + 0x9100;
const RECORD: u32 = WORLD + 0x9200;
const HOLDER: u32 = WORLD + 0x9300;
const ITEM: u32 = WORLD + 0x9400;
const LIST: u32 = WORLD + 0x9500;
const ITEMS: u32 = WORLD + 0x9600;
const GAME_GLOBALS: u32 = WORLD + 0x9700;
const OUT: u32 = WORLD + 0x9800;
const SP: u32 = WORLD + 0x1_8000;
/// Every body and callee lies here.
const CODE: (u32, u32) = (0x3_0000, 0x2a_0000);
/// The image pages that hold the globals.
const DATA: [u32; 4] = [0x4e_6000, 0x50_9000, 0x51_e000, 0x54_e000];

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
    for at in (SP - 0x80..SP + 0x40).step_by(4) {
        w.push(word(at, r.next()));
    }
    let none_or_some = |r: &mut Random| r.pick(&[u32::MAX, 0, 3]);
    let controller = r.pick(&[0, 1, 2, 3, 7, 8, 31, 32]);
    for (at, value) in [
        (GAME, GAME_GLOBALS),
        (GAME_GLOBALS + 8, r.pick(&[1, 2])),
        (DELETING_PROFILE, none_or_some(r)),
        (EDITED_PROFILE, none_or_some(r)),
        (PRIVILEGES_LIST, r.next()),
        (PARAMS + 2, r.next()),
        (PARAMS + 4, r.next()),
        (PARAMS + 8, r.next()),
        (SOURCE, RECORD),
        (RECORD + 4, controller),
        (HOLDER + 0x10, SCREEN),
        (ITEM, r.pick(&[u32::MAX, 0, 1, 0x1_0002])),
        (SCREEN + 0x70, LIST),
        (SCREEN + 0x9bc, none_or_some(r)),
        (SCREEN + 0x9c0, none_or_some(r)),
        (SCREEN + 0x10e8, r.pick(&[0, 1, 2, 3, 4, 5, u32::MAX])),
        (SCREEN + 0x49a4, none_or_some(r)),
        (SCREEN + 0x49a8, r.pick(&[0, 1, 0x100, 0x1_0000])),
        (SCREEN + 0x4fd8, r.next()),
        (SCREEN + 0x4fdc, r.next()),
        (LIST + 0x3c, r.pick(&[0, 1, 5, 0x1_0000])),
        (LIST + 0x44, ITEMS),
    ] {
        w.push(word(at, value));
    }
    for i in 0..3 {
        w.push(word(
            ITEMS + 4 * i,
            r.next() & 0xffff | (r.next() % 20) << 16,
        ));
    }

    let mut args = [r.next(), r.next(), r.next()];
    match entry {
        0x2b_5406 | 0x2b_54b2 | 0x2c_a5d8..=0x2c_abc2 => args[0] = PARAMS,
        0x2b_53a7 | 0x2c_9e26 | 0x2b_6301 | 0x2b_7234 | 0x2c_9f73 | 0x2c_a091 => cpu.ecx = SCREEN,
        0x2b_549d | 0x2c_9e69 | 0x2c_9e9f | 0x2c_a225 | 0x2c_a244 => cpu.eax = SCREEN,
        0x2b_5d3b => {
            cpu.ecx = SCREEN;
            args = [SOURCE, ITEM, 0];
        }
        0x2b_5ecb => {
            cpu.eax = HOLDER;
            args[0] = SOURCE;
        }
        0x2b_5ef9 | 0x2b_5fab | 0x2b_60e3 => cpu.eax = SOURCE,
        0x2b_5f6a => {
            cpu.eax = SOURCE;
            args[0] = OUT;
        }
        0x2b_5f7e => cpu.edi = SOURCE,
        _ => {}
    }
    w.push(word(SP, HARNESS_EXIT));
    for (i, v) in args.into_iter().enumerate() {
        w.push(word(SP + 4 + 4 * i as u32, v));
    }
    (w, cpu)
}

/// What a fake callee does on its `n`th call of a case: registers, the
/// argument bytes it pops and, for a menu choice, the flag it writes. Both
/// sides run the same one.
fn callee(entry: u32, target: u32, cpu: &mut CpuAbi, n: u32, seed: u32) -> (u32, bool) {
    let mut r = Random(seed.wrapping_add(n).wrapping_mul(0x9e37_79b9) | 1);
    cpu.eax = match target {
        // Only the message loader survives a failed allocation.
        ALLOCATE | MESSAGE_SCREEN_NEW if entry == 0x2b_54b2 => r.pick(&[0, SCREEN]),
        ALLOCATE | VARIANT_SCREEN_NEW | PRIVILEGES_SCREEN_NEW => SCREEN,
        LIST_SELECTED => r.pick(&[u32::MAX, 0, 3, 0x1_0002]),
        _ => r.pick(&[0, 1, 0x100, u32::MAX]),
    };
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0x2d7;
    cpu.eflags_defined = u32::MAX;
    let pop = match target {
        CONFIRM => 0x1c,
        VARIANT_SCREEN_NEW | DESTROY_ARRAY => 0x10,
        PRIVILEGES_SCREEN_NEW | MESSAGE_SCREEN_NEW => 0xc,
        VIEW_MESSAGE_SCREEN | SET_MUTE | UNSET_MUTE | CLAN_REMOVE => 8,
        ALLOCATE | LIST_SELECT | FILE_CLOSE | VIEW_MESSAGE | TRANSFER_LEADERSHIP
        | SEND_FEEDBACK | JOIN | PLAYER_ACTION | FRIEND_ADD | FRIEND_REMOVE | INVITE_ACCEPT
        | INVITE_DECLINE | WINDOW_CLOSE | MENU_RESUME => 4,
        _ => 0,
    };
    let keeps = matches!(
        target,
        TRANSFER_LEADERSHIP | SEND_FEEDBACK | SET_MUTE | UNSET_MUTE
    );
    (pop, keeps && r.next() & 1 == 0)
}

/// Where a choice's keep-open flag is: its pointer argument.
fn flag_argument(target: u32, esp: u32) -> u32 {
    esp + if matches!(target, SET_MUTE | UNSET_MUTE) {
        8
    } else {
        4
    }
}

// Every register and flag, callee boundary and byte of data against the
// lifted original, run through the installed override.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_menu_selection_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let pristine = ram.bytes.clone();
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    // One runtime a site, so that a site which calls another meets a fake.
    for site in SITES.iter() {
        let entry = site.entry;
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let mut mem = Guest::new();
        mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
        mem.write_bytes(0, &pristine, 1).unwrap();
        mem.protect_range(CODE.0, CODE.1, Permissions::RX).unwrap();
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
                let at = flag_argument(target, cpu.esp);
                let (pop, clear) = callee(entry, target, cpu, n, seed.load(Ordering::Relaxed));
                if clear {
                    let flag = ctx.memory().u32(at)?;
                    ctx.memory().set_u8(flag, 0)?;
                }
                ctx.memory().ret(cpu, pop)
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        for case in 1..=512u32 {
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
                assert!(steps < 1_000, "{entry:#x} case {case} runs on");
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
                let argument = flag_argument(target, at.esp) as usize;
                let (pop, clear) = callee(entry, target, &mut at, n, case);
                if clear {
                    let bytes = &ram.bytes[argument..argument + 4];
                    let flag = u32::from_le_bytes(bytes.try_into().unwrap());
                    assert!(ram.load(flag, &[0]), "{flag:#x}");
                }
                at.eip = resume;
                at.esp += 4 + pop;
                if resume == HARNESS_EXIT {
                    break at;
                }
                oracle = lifted::cpu::to_interp(&at);
            };

            let result = Runner { max_transfers: 200 }.run(&mut cpu, &mut ctx, entry);
            let label = format!("{entry:#x} case {case}");
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            assert_eq!(cpu, expected, "{label}");
            assert_eq!(*calls.lock().unwrap(), seen, "{label} calls");
            let memory = rt.memory();
            for (base, len) in DATA.into_iter().map(|page| (page, 0x1000)) {
                let expected = &ram.bytes[base as usize..(base + len) as usize];
                assert_memory(&memory, base, expected, &label);
            }
            assert_memory(&memory, WORLD, &ram.bytes[WORLD as usize..], &label);
        }
    }
}
