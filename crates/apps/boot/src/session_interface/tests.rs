use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::ops::Range;

const SESSION: u32 = 0x60_0000;
const TARGET_SESSION: u32 = 0x60_8000;
const OUT: u32 = 0x61_0000;
const SOURCE: u32 = 0x62_0000;
const SP: u32 = 0x63_0800;
const END: u32 = 0x64_0000;

/// Everything the methods touch: the interface's globals, the life cycle's,
/// and the test's sessions, buffers and stack.
const ARENAS: [Range<u32>; 3] = [0x4c_d000..0x4c_f000, 0x52_7000..0x52_8000, SESSION..END];

#[test]
fn methods_are_ordered_and_disjoint() {
    assert_eq!(METHODS.len(), 20);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 1358);
    assert_eq!(targets().count(), 0);
}

#[test]
fn byte_test_uses_bit_seven_and_undefines_af() {
    let mut cpu = CpuAbi {
        eflags: 0x400 | 0x8d5,
        eflags_defined: u32::MAX,
        ..CpuAbi::default()
    };
    test8(&mut cpu, 0x80);
    assert_eq!(cpu.eflags, 0x400 | 0x80);
    assert_eq!(cpu.eflags_defined, !0x10);
}

#[test]
fn only_states_three_to_eight_are_active() {
    let mut cpu = CpuAbi::default();
    for state in [u32::MAX, 0, 2, 3, 8, 9] {
        let answers = active(&mut cpu, state);
        assert_eq!(answers, (3..=8).contains(&(state as i32)), "{state}");
    }
}

#[test]
fn properties_copy_downwards_through_mapped_memory_with_df_set() {
    let mut m = Guest::new();
    m.map_zeroed(0x4c_d000, 0x2000, Permissions::RW).unwrap();
    m.map_zeroed(SOURCE, 0x1000, Permissions::RW).unwrap();
    let (from, stack) = (SOURCE + 0x200, SOURCE + 0x800);
    for i in 0..PROPERTY_WORDS {
        m.set_u32(from - 4 * i, i + 1).unwrap();
    }
    m.set_u32(stack + 4, from).unwrap();
    let mut cpu = CpuAbi {
        esp: stack,
        eax: 1,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    set_local_user_properties(&mut cpu, &mut m).unwrap();
    let to = USERS + USER + 0x14;
    for i in 0..PROPERTY_WORDS {
        assert_eq!(m.u32(to - 4 * i).unwrap(), i + 1, "{i}");
    }
    assert_eq!(m.u32(to + 4).unwrap(), 0);
}

#[test]
fn byte_tests_undefine_af_for_down_getters_and_matching_identifiers() {
    let mut m = Guest::new();
    m.map_zeroed(0x52_7000, 0x1000, Permissions::RW).unwrap();
    m.map_zeroed(SOURCE, 0x1000, Permissions::RW).unwrap();
    let (first, second, stack) = (SOURCE, SOURCE + 0x10, SOURCE + 0x800);
    for (i, word) in [11, 12, 13].into_iter().enumerate() {
        m.set_u32(first + 4 * i as u32, word).unwrap();
        m.set_u32(second + 4 * i as u32, word).unwrap();
    }
    m.set_u32(stack + 4, 1).unwrap();
    let entry = CpuAbi {
        esp: stack,
        ecx: first,
        edx: second,
        eflags: 0x8d7,
        eflags_defined: u32::MAX,
        ..CpuAbi::default()
    };
    // ZF and PF alone; AF cleared and undefined.
    let check = |cpu: &CpuAbi| {
        assert_eq!(cpu.eflags, 0x46);
        assert_eq!(cpu.eflags_defined, !0x10);
    };

    let mut down = entry;
    start_mode(&mut down, &mut m).unwrap();
    assert_eq!(down.eax, 0);
    check(&down);

    let mut matching = entry;
    users_identical(&mut matching, &mut m).unwrap();
    assert_eq!(matching.eax as u8, 1);
    check(&matching);
}

/// Small words, so counts, flags and compares take both ways.
fn noise(at: u32, round: u32) -> u32 {
    let mix = (at / 4 ^ round.wrapping_mul(0x9e37)).wrapping_mul(0x9e37_79b9);
    [0, 1, 2, 3, 4, u32::MAX, 0x8000_0000, 100][(mix >> 29) as usize]
}

/// The words that steer a method, in the variant's way.
fn fields(state: u32, variant: u32) -> Vec<(u32, u32)> {
    let odd = variant % 2;
    let mut fields = vec![
        // Down, then up in the squad's and the target's life cycle states.
        (LIVE, u32::from(variant != 0)),
        (LIFE_CYCLE, [1, 1, 7, 10][variant as usize]),
        (SQUAD, SESSION),
        (TARGET, TARGET_SESSION),
    ];
    for session in [SESSION, TARGET_SESSION] {
        fields.extend([
            (session + STATE, state),
            (session + 0x50, 2),
            (session + 0x54, [0, 3, 16, u32::MAX][variant as usize]),
            (session + 0x72d8, 2 - odd),
            (session + 0x4980, 1 + (variant >> 1)),
            (session + 0x49a8, odd),
            (
                session + 0x111c,
                [0xffff, 0x8004, 0, 0xffff][variant as usize],
            ),
        ]);
        // Player 2 matches the identifier at SOURCE in odd variants.
        for i in 0..3 {
            let word = noise(SOURCE + 4 * i, variant) ^ u32::from(odd == 0 && i == 1);
            fields.push((session + 0x1120 + 2 * 0x13c + 4 * i, word));
        }
    }
    // The getters select user `variant`. Exercise both the copies and an
    // unused slot, including a used slot with a null properties output.
    for user in 0..4 {
        fields.push((USERS + user * USER, u32::from(user != 3)));
    }
    fields
}

fn registers(entry: u32, variant: u32) -> (CpuAbi, [u32; 6]) {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: 0xabcd_ef01,
        ecx: 0x1234_5678,
        edx: 0x9abc_def0,
        ebx: OUT + 0x800,
        ebp: 0x6666,
        esi: OUT + 0x900,
        edi: OUT + 0xa00,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut args = [0, 1, 2, 3, 4, 5].map(|i| OUT + 0x100 + 16 * i);
    let clear = variant & 2 != 0;
    match entry {
        0x063d00 => {
            cpu.ecx = if variant == 3 { 0 } else { SOURCE };
            cpu.edx = SOURCE + 0x10;
            args[0] = variant & 1;
        }
        0x063d50 => args[0] = SOURCE,
        0x063dc0 => cpu.eax = variant,
        0x064690 => cpu.edx = variant,
        0x0647a0 => {
            cpu.ecx = variant;
            cpu.edx = OUT;
        }
        0x0647d0 => {
            cpu.edx = variant;
            cpu.ecx = if clear { 0 } else { OUT };
            cpu.ebx = if clear { 0 } else { OUT + 4 };
            args[0] = if variant == 1 { 0 } else { OUT + 0x200 };
        }
        0x064840 => {
            cpu.eax = variant;
            args[0] = SOURCE;
        }
        0x064c70 => cpu.edi = if variant == 2 { 0 } else { SOURCE },
        0x065280 => cpu.eax = if clear { 0 } else { OUT },
        0x0652a0 => args[0] = if variant == 3 { 0 } else { OUT },
        0x0656e0 => {
            cpu.edx = SESSION;
            if clear {
                (cpu.esi, cpu.edi, cpu.ebx) = (0, 0, 0);
                args = [0; 6];
            }
        }
        _ => {}
    }
    (cpu, args)
}

/// Peer statuses for one variant: every kind, then a failure.
fn statuses(variant: u32) -> impl Iterator<Item = (u32, u32)> {
    let kinds = [[4; 4], [3, 2, 4, 2], [2, 3, 3, 0], [3, 1, 2, 4]][variant as usize];
    (0..16).flat_map(move |i| {
        [SESSION, TARGET_SESSION]
            .into_iter()
            .flat_map(move |session| {
                let at = session + 0xe0 + 0x10c * i;
                [(at, kinds[i as usize % 4]), (at + 4, 90 - 5 * i)]
            })
    })
}

// Every register, flag and byte of the globals, sessions, buffers and stack
// against the lifted original, run through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SESSION..END);
    let mut mem = Guest::new();
    for arena in ARENAS {
        mem.map_zeroed(arena.start, arena.end - arena.start, Permissions::RW)
            .unwrap();
    }
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    // The runner checks instruction permissions on native transfers too.
    mem.map_zeroed(0x1_0000, 0x40_0000, Permissions::RX).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    // Initialize, remove, get and set each run with DF clear and set.
    let reverse = [0x063d50, 0x064690, 0x0647d0, 0x064840];
    for (entry, df) in entries()
        .map(|e| (e, 0u32))
        .chain(reverse.map(|e| (e, 0x400)))
    {
        for state in [u32::MAX, 0, 2, 3, 5, 8, 9] {
            for variant in 0..4 {
                for arena in ARENAS {
                    for at in arena.step_by(4) {
                        assert!(ram.load(at, &noise(at, variant).to_le_bytes()));
                    }
                }
                let (mut cpu, args) = registers(entry, variant);
                cpu.eflags = df | if variant < 2 { 2 } else { 0xad7 };
                cpu.eflags_defined = if variant % 2 == 0 { 0 } else { u32::MAX };
                let stack = std::iter::once(HARNESS_EXIT)
                    .chain(args)
                    .zip((SP..).step_by(4))
                    .map(|(value, at)| (at, value));
                for (at, value) in fields(state, variant)
                    .into_iter()
                    .chain(statuses(variant))
                    .chain(stack)
                {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                for arena in ARENAS {
                    let bytes = &ram.bytes[arena.start as usize..arena.end as usize];
                    rt.memory().write_bytes(arena.start, bytes, 1).unwrap();
                }
                let mut oracle = lifted::cpu::to_interp(&cpu);
                let case = format!("{entry:#x}, state {state:#x}, variant {variant}, DF {df:#x}");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
                    c.eip == HARNESS_EXIT
                })
                .unwrap_or_else(|e| panic!("{case}: {e:?}"));
                let result = Runner { max_transfers: 2 }.run(&mut cpu, &mut ctx, entry);
                assert!(
                    matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                    "{case}: {result:?}"
                );
                assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{case}");
                for arena in ARENAS {
                    let mut actual = vec![0; (arena.end - arena.start) as usize];
                    rt.memory().read_bytes(arena.start, &mut actual, 1).unwrap();
                    assert!(
                        actual == ram.bytes[arena.start as usize..arena.end as usize],
                        "{case}: memory at {:#x}",
                        arena.start
                    );
                }
            }
        }
    }
}
