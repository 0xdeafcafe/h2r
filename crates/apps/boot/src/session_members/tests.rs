use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const SESSION: u32 = 0x60_0000;
const OUT: u32 = 0x61_0000;
const SOURCE: u32 = 0x62_0000;
const SP: u32 = 0x63_0800;
const END: u32 = 0x64_0000;

#[test]
fn methods_are_ordered_and_disjoint() {
    assert_eq!(METHODS.len(), 26);
    assert!(
        METHODS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(METHODS.iter().map(|m| m.len).sum::<usize>(), 1685);
    assert_eq!(targets().count(), 0);
}

#[test]
fn logical_results_undefine_af_and_keep_df() {
    let mut cpu = CpuAbi::default();
    for (value, width, expected) in [(0x80, 8, 0x80), (0x80, 32, 0), (0, 32, 0x44)] {
        cpu.eflags = 0x400 | 0x8d5;
        cpu.eflags_defined = u32::MAX;
        test(&mut cpu, value, width);
        assert_eq!(cpu.eflags, 0x400u32 | expected);
        assert_eq!(cpu.eflags_defined, !0x10);
    }
}

#[test]
fn inc_and_dec_keep_carry_and_its_validity() {
    for (eflags, defined) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        for step in [inc, dec] {
            let mut cpu = CpuAbi {
                eflags,
                eflags_defined: defined,
                ..CpuAbi::default()
            };
            step(&mut cpu, 7);
            assert_eq!((cpu.eflags & 1, cpu.eflags_defined & 1), (eflags, defined));
        }
    }
}

#[test]
fn reset_descends_through_mapped_memory_with_df_set() {
    let mut m = Guest::new();
    m.map_zeroed(SESSION, 0x1_0000, Permissions::RW).unwrap();
    let table = SESSION + 0x761c;
    for at in (table - 0x40..table + 0x40).step_by(4) {
        m.set_u32(at, 7).unwrap();
    }
    let mut cpu = CpuAbi {
        esp: SESSION + 0x9000,
        edx: SESSION,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    reset_connection(&mut cpu, &mut m).unwrap();
    for i in -15i32..16 {
        let at = table.wrapping_add_signed(4 * i);
        let expected = match i {
            -12..=0 => 0,
            13 => 8,          // +0x7650, connection generation
            14 | 15 => u32::MAX, // +0x7654 and +0x7658, cleared indices
            _ => 7,
        };
        assert_eq!(m.u32(at).unwrap(), expected, "{i}");
    }
}

#[test]
fn reverse_reset_keeps_progress_on_an_unmapped_word() {
    let mut m = Guest::new();
    let page = SESSION + 0x8000;
    m.map_zeroed(page, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        esp: page + 0x800,
        edx: page + 4 - 0x761c,
        edi: 0x1122_3344,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    m.set_u32(page, 7).unwrap();
    m.set_u32(page + 4, 7).unwrap();
    assert!(reset_connection(&mut cpu, &mut m).is_err());
    assert_eq!((cpu.edi, cpu.ecx, cpu.eax), (page - 4, 11, 0));
    assert_eq!(cpu.esp, page + 0x7fc);
    assert_eq!(m.u32(cpu.esp).unwrap(), 0x1122_3344);
    assert_eq!((m.u32(page).unwrap(), m.u32(page + 4).unwrap()), (0, 0));
}

#[test]
fn only_states_five_to_eight_host() {
    let mut cpu = CpuAbi::default();
    for state in [u32::MAX, 0, 2, 3, 4, 5, 8, 9] {
        let answers = active(&mut cpu, state) && hosting(&mut cpu, state);
        assert_eq!(answers, (5..=8).contains(&(state as i32)), "{state}");
    }
}

/// Small words, so counts, flags and compares take both ways.
fn noise(at: u32, round: u32) -> u32 {
    let mix = (at / 4 ^ round.wrapping_mul(0x9e37)).wrapping_mul(0x9e37_79b9);
    [0, 1, 2, u32::MAX, 0x0101_0100, 0x8000_0000, 16, 17][(mix >> 29) as usize]
}

/// The session fields that steer a method, in the variant's way.
fn fields(state: u32, variant: u32) -> Vec<(u32, u32)> {
    let session = |offset: u32, value: u32| (SESSION + offset, value);
    let count = [0, 3, 16, u32::MAX][variant as usize];
    let same = variant % 2 == 0;
    let mut fields = vec![
        session(STATE, state),
        // Parameter validity: squads, players and the first word.
        session(0, [16, 2, 17, u32::MAX][variant as usize]),
        session(0x184, count),
        session(0x4d0c, if same { 5 } else { u32::MAX }),
        session(0x4d10, u32::from(variant < 2)),
        session(0x49fc, u32::from(!same)),
        session(0x49f8, if same { SOURCE } else { 7 }),
        session(0x72d8, 2),
        session(0x50, if same { 2 } else { 1 }),
        session(0x54, variant),
        session(0x1118, variant),
        session(0x4990, 2),
        session(0x4994, 16),
    ];
    // REPE CMPSD sees equal words, a difference in just one direction,
    // or a difference at the starting address.
    for i in -6i32..=6 {
        let differs = [false, i == 3, i == -3, i == 0][variant as usize];
        let held = noise(SOURCE.wrapping_add_signed(4 * i), variant) ^ u32::from(differs);
        fields.push(session(0x49ccu32.wrapping_add_signed(4 * i), held));
    }
    for i in 0..16 {
        fields.push(session(0x72dc + 20 * i, u32::from(i % 3 != 0)));
        fields.push(session(0x72e0 + 20 * i, i));
        let valid = variant == 0 || i < 5;
        fields.push(session(0x248 + 4 * i, if valid { i } else { 0x80 }));
        fields.push(session(
            0x288 + 4 * i,
            if valid { u32::MAX } else { 0x4000_0000 },
        ));
        fields.push(session(0x2c8 + 4 * i, i % 2));
    }
    fields
}

fn registers(entry: u32, variant: u32) -> (CpuAbi, [u32; 2]) {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax: 0xabcd_ef01,
        ecx: SESSION,
        edx: SESSION,
        ebx: SOURCE,
        ebp: 0x6666,
        esi: SOURCE,
        edi: variant % 2,
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::default()
    };
    let mut args = [SOURCE + 0x100, OUT + 0x20];
    match entry {
        0x0599b0 => {
            cpu.eax = OUT;
            cpu.edx = [u32::MAX, 7, 0x3ff, 0x400][variant as usize];
        }
        0x05a680 => {
            cpu.eax = if variant & 1 == 0 { OUT } else { 0 };
            cpu.edx = if variant & 2 == 0 { OUT + 16 } else { 0 };
        }
        0x05aed0 => cpu.eax = variant,
        0x05af70 => args = [variant, 15],
        0x05b0d0 => {
            cpu.esi = OUT;
            args = [OUT + 8, OUT + 12];
        }
        0x05b120 | 0x062e30 => cpu.esi = SESSION,
        0x05c5c0 => cpu.eax = if variant & 1 == 0 { SOURCE } else { 0 },
        0x05c660 => cpu.esi = if variant & 1 == 0 { SOURCE } else { 0 },
        0x05f5c0 => args[0] = [4, u32::MAX, 99, 3][variant as usize],
        0x05f670 => cpu.esi = [4, u32::MAX, 99, 3][variant as usize],
        _ => {}
    }
    (cpu, args)
}

// Every register, flag and byte of the session, buffers and stack against
// the lifted original, run through the installed overrides.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SESSION..END);
    let mut mem = Guest::new();
    mem.map_zeroed(SESSION, END - SESSION, Permissions::RW)
        .unwrap();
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
    let arena = SESSION as usize..END as usize;
    let mut actual = vec![0; arena.len()];
    // Repeat the string methods with DF set, including both participant
    // paths. The descending data block crosses the update counter.
    let reverse = [0x05aed0, 0x05c2e0, 0x05c5c0, 0x062b40];
    for (entry, df) in entries()
        .map(|e| (e, 0u32))
        .chain(reverse.map(|e| (e, 0x400)))
    {
        for state in [u32::MAX, 0, 2, 3, 4, 5, 6, 7, 8, 9] {
            for variant in 0..4 {
                for at in (SESSION..END).step_by(4) {
                    assert!(ram.load(at, &noise(at, variant).to_le_bytes()));
                }
                let (mut cpu, args) = registers(entry, variant);
                cpu.eflags = df | if variant < 2 { 2 } else { 0xad7 };
                cpu.eflags_defined = if variant % 2 == 0 { 0 } else { u32::MAX };
                let stack = [(SP, HARNESS_EXIT), (SP + 4, args[0]), (SP + 8, args[1])];
                for (at, value) in fields(state, variant).into_iter().chain(stack) {
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                rt.memory()
                    .write_bytes(SESSION, &ram.bytes[arena.clone()], 1)
                    .unwrap();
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
                rt.memory().read_bytes(SESSION, &mut actual, 1).unwrap();
                assert!(actual == ram.bytes[arena.clone()], "{case}: memory");
            }
        }
    }
}
