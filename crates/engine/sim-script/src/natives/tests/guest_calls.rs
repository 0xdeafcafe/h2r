//! The generated guest calls (`natives::guest_calls`, `cargo xtask gen hs-gen`):
//! one test per argument shape, then the table test, which runs every
//! evaluator's marshal bytes over probe cells and checks the body makes the
//! same call.
use super::*;
use crate::natives::guest_calls::{self as generated, EVALUATORS, Evaluator};
use crate::natives::sound::{SoundCall, SoundThen};

/// The one call the body at `evaluate` asks for over `args`.
fn one(evaluate: u32, args: &[u32]) -> SoundCall {
    let mut m = Mock::default();
    assert_eq!(
        call(&mut m, evaluate, args),
        0,
        "a guest call's value comes from the driver"
    );
    assert_eq!(m.sound_calls.len(), 1, "{evaluate:#x} makes one call");
    m.sound_calls.remove(0)
}

fn bits(f: f32) -> u32 {
    f.to_bits()
}

#[test]
fn a_dword_cell_goes_on_the_stack_and_in_a_register() {
    // damage_object: `push [eax]; mov edi,[eax+4]`.
    let c = one(0x002a_1210, &[0x1234_5678, 0xe000_0042]);
    assert_eq!(
        (c.entry, c.stack, c.edi, c.ecx),
        (0x2a07c0, vec![0x1234_5678], 0xe000_0042, None)
    );
    assert_eq!(c.then, SoundThen::Void);
}

#[test]
fn a_word_cell_is_zero_extended() {
    // volume_teleport_players_not_inside: `mov cx,[eax]` and `mov dx,[eax+4]`
    // into cleared registers, both pushed.
    let c = one(0x002a_0df0, &[0xffff_8001, 0x1234_fffe]);
    assert_eq!(c.stack, [0x8001, 0xfffe]);
}

#[test]
fn a_signed_word_cell_is_sign_extended() {
    // kill_volume_enable: `movsx eax,word ptr [eax]`.
    assert_eq!(one(0x002a_0d30, &[0x0000_ffff]).eax, u32::MAX);
    assert_eq!(one(0x002a_0d30, &[0xffff_0007]).eax, 7);
}

#[test]
fn a_byte_cell_on_the_stack_and_a_real_in_xmm() {
    // unit_set_active_camo: `push byte a1; eax a0; xmm1 a2`.
    let c = one(0x002a_3250, &[9, 0x0101, bits(2.5)]);
    assert_eq!(
        (c.entry, c.stack, c.eax, c.xmm),
        (0x11a830, vec![1], 9, vec![(1, bits(2.5))])
    );
}

#[test]
fn ecx_and_a_constant_register() {
    // ai_kill and ai_kill_silent share `0x273670`: `bl` 0 or 1 tells them apart.
    let kill = one(0x002a_5170, &[0x0003_0001]);
    let silent = one(0x002a_51c0, &[0x0003_0001]);
    assert_eq!(
        (kill.entry, kill.ecx, kill.ebx),
        (0x273670, Some(0x0003_0001), 0)
    );
    assert_eq!(
        (silent.entry, silent.ecx, silent.ebx),
        (0x273670, Some(0x0003_0001), 1)
    );
}

#[test]
fn constants_on_the_stack_and_a_high_xmm() {
    // object_set_velocity (object, real): `push 0; push 0; esi a0; xmm6 a1`.
    let c = one(0x002a_1d80, &[5, bits(-1.0)]);
    assert_eq!(
        (c.stack, c.esi, c.xmm),
        (vec![0, 0], 5, vec![(6, bits(-1.0))])
    );
    // the three-real overload pushes the two cells in their place
    let c = one(0x002a_1dd0, &[5, bits(1.0), bits(2.0), bits(3.0)]);
    assert_eq!(
        (c.stack, c.esi, c.xmm),
        (vec![bits(2.0), bits(3.0)], 5, vec![(6, bits(1.0))])
    );
}

#[test]
fn a_constant_between_cells() {
    // activate_team_nav_point_flag: the flag's 0 sits between the team and
    // the cutscene flag (`0x24d7ac` serves the object form with 1).
    let c = one(0x002a_a9f0, &[0x7_0002, 0x7_0003, 0xffff, bits(0.5)]);
    assert_eq!(c.stack, [2, 3, 0, u32::MAX, bits(0.5)]);
    let c = one(0x002a_aa50, &[2, 3, 0xe000_0001, bits(0.5)]);
    assert_eq!(c.stack, [2, 3, 1, 0xe000_0001, bits(0.5)]);
}

#[test]
fn a_word_in_a_callee_saved_register() {
    // cs_run_command_script: `mov di,[eax+4]`.
    let c = one(0x002a_6680, &[0xe000_0001, 0x5_0004]);
    assert_eq!((c.entry, c.ecx, c.edi), (0x2764c0, Some(0xe000_0001), 4));
}

#[test]
fn an_object_answer_is_the_leaf_eax() {
    // object_at_marker: `0x10ae60(a1; ecx a0)` answers the object.
    let c = one(0x002a_1c80, &[0xe000_0001, 0x22]);
    assert_eq!(
        (c.stack, c.ecx, c.then),
        (vec![0x22], Some(0xe000_0001), SoundThen::Eax)
    );
}

#[test]
fn a_boolean_answer_is_the_leaf_al() {
    // game_safe_to_save: no cells; `mov [esp],al` over a zeroed slot.
    let c = one(0x002a_9bb0, &[]);
    assert_eq!(
        (c.entry, c.stack.len(), c.then),
        (0x226190, 0, SoundThen::EaxMask { mask: 0xff })
    );
}

#[test]
fn the_recordings_start_through_one_leaf_with_their_flag() {
    // recording_play, _and_delete, _and_hover: `0x1fb360(flag; ecx word
    // a1, eax a0)` with the flag 0, 8 and 0x10, answering `al`.
    for (evaluate, flag) in [(0x002a_2ce0, 0), (0x002a_2d40, 8), (0x002a_2da0, 0x10)] {
        let c = one(evaluate, &[0xe000_0001, 0x0003_8002]);
        assert_eq!(
            (c.entry, c.stack, c.eax, c.ecx, c.then),
            (0x1fb360, vec![flag], 0xe000_0001, Some(0x8002), SoundThen::EaxMask { mask: 0xff })
        );
    }
    // recording_time: `0x1fb4c0(; eax a0)`, answering `ax`.
    let c = one(0x002a_2e50, &[0xe000_0001]);
    assert_eq!((c.entry, c.eax, c.then), (0x1fb4c0, 0xe000_0001, SoundThen::EaxMask { mask: 0xffff }));
}

#[test]
fn the_unit_and_vehicle_calls_load_their_registers() {
    // unit_enter_vehicle: `0x11ade0(unit, seat; ebx vehicle)`.
    let c = one(0x002a_3ad0, &[0xe000_0001, 0xe000_0002, 0x0400_0099]);
    assert_eq!((c.entry, c.stack, c.ebx), (0x11ade0, vec![0xe000_0001, 0x0400_0099], 0xe000_0002));
    // unit_open: `0x11a8c0(unit)`, the open message (type 0x17).
    let c = one(0x002a_32a0, &[0xe000_0001]);
    assert_eq!((c.entry, c.stack), (0x11a8c0, vec![0xe000_0001]));
    // unit_close: `0x11a910(unit)`, the close message (type 0x18).
    let c = one(0x002a_32e0, &[0xe000_0001]);
    assert_eq!((c.entry, c.stack), (0x11a910, vec![0xe000_0001]));
    // vehicle_hover: `0xf0fd0(; ecx byte a1, eax a0)`.
    let c = one(0x002a_a480, &[0xe000_0002, 0x0101]);
    assert_eq!((c.entry, c.eax, c.ecx), (0xf0fd0, 0xe000_0002, Some(1)));
    // object_beautify: `0xbc100(byte a1; eax a0)`.
    let c = one(0x002a_2190, &[0xe000_0003, 0x0100]);
    assert_eq!((c.entry, c.stack, c.eax), (0xbc100, vec![0], 0xe000_0003));
    // scenery_animation_start: `0x10a660(a0, a2, 0, -1, 1, 0; eax a1)`.
    let c = one(0x002a_2fd0, &[0xe000_0004, 0x1234, 0x0400_0001]);
    assert_eq!((c.entry, c.eax), (0x10a660, 0x1234));
    assert_eq!(c.stack, [0xe000_0004, 0x0400_0001, 0, u32::MAX, 1, 0]);
}

#[test]
fn the_hud_texts_and_the_quiet_test_call_their_leaves() {
    // hud_set_help_text, hud_set_objective_text: the message index word.
    let c = one(0x002a_ae40, &[0xffff_0003]);
    assert_eq!((c.entry, c.stack), (0x24c831, vec![3]));
    let c = one(0x002a_ae90, &[0xffff_0004]);
    assert_eq!((c.entry, c.stack), (0x24c878, vec![4]));
    // game_all_quiet: no cells; `al` over a zeroed slot.
    let c = one(0x002a_9c10, &[]);
    assert_eq!((c.entry, c.stack.len(), c.then), (0x225fe0, 0, SoundThen::EaxMask { mask: 0xff }));
}

// ------------------------------------------------------------- the table test

/// A probe cell: the low byte and the low word have their sign bits set, so
/// a zero- and a sign-extension differ.
fn probe(i: usize) -> u32 {
    0xc0de_8080 | (i as u32 * 0x0101)
}

/// A register's value: `None` until the marshal code writes it.
#[derive(Default)]
struct Machine {
    regs: [Option<u32>; 8],
    xmm: [Option<u32>; 8],
    /// Registers written since their last push: the call's inputs.
    dirty: [bool; 8],
    xmm_dirty: [bool; 8],
    /// `eax` still holds the unpacked cells' address.
    cells: bool,
    stack: Vec<u32>,
}

/// Runs `e.code` over the probe cells: the same reading as the generator's,
/// from the bytes, and answers the call it makes. Panics on an instruction
/// the generated shape never has.
fn decode(e: &Evaluator) -> SoundCall {
    let cells: Vec<u8> = (0..e.params.len())
        .flat_map(|i| probe(i).to_le_bytes())
        .collect();
    let mut m = Machine {
        cells: !e.params.is_empty(),
        ..Machine::default()
    };
    let code = e.code;
    let mut i = 0;
    let at = |i: usize| e.start + i as u32;
    // the memory operand of a modrm at `code[i]`: the cell bytes' offset
    let operand = |m: &Machine, i: usize| -> (usize, usize) {
        let modrm = code[i];
        assert_eq!(modrm & 7, 0, "{:#x}: a load not from [eax]", at(i));
        assert!(m.cells, "{:#x}: eax is no longer the cells", at(i));
        match modrm >> 6 {
            0 => (0, 1),
            1 => (code[i + 1] as i8 as isize as usize, 2),
            2 => (
                u32::from_le_bytes(code[i + 1..i + 5].try_into().unwrap()) as usize,
                5,
            ),
            _ => panic!("{:#x}: a register operand", at(i)),
        }
    };
    let load = |off: usize, n: usize| -> u32 {
        let mut b = [0u8; 4];
        b[..n].copy_from_slice(&cells[off..off + n]);
        u32::from_le_bytes(b)
    };
    let set = |m: &mut Machine, r: usize, v: u32| {
        m.regs[r] = Some(v);
        m.dirty[r] = true;
        if r == 0 {
            m.cells = false;
        }
    };
    // a narrow write keeps the register's known upper bits (none known: zero)
    let set_low = |m: &mut Machine, r: usize, v: u32, mask: u32| {
        let old = m.regs[r].unwrap_or(0);
        set(m, r, (old & !mask) | (v & mask));
    };
    loop {
        match code[i] {
            0x85 if code[i + 1] == 0xc0 => i += 2, // test eax,eax
            0x74 => i += 2,                        // je short: the unpack failed
            0x50..=0x57 => {
                let r = (code[i] - 0x50) as usize;
                // a register the marshal code set is a stack word; any other push saves it
                if let Some(v) = m.regs[r] {
                    m.stack.push(v);
                }
                m.dirty[r] = false;
                i += 1;
            }
            // mov r8, imm8 (the low four) / mov r32, imm32
            0xb0..=0xb3 => {
                set_low(
                    &mut m,
                    (code[i] - 0xb0) as usize,
                    u32::from(code[i + 1]),
                    0xff,
                );
                i += 2;
            }
            0xb8..=0xbf => {
                set(
                    &mut m,
                    (code[i] - 0xb8) as usize,
                    u32::from_le_bytes(code[i + 1..i + 5].try_into().unwrap()),
                );
                i += 5;
            }
            0x6a => {
                m.stack.push(code[i + 1] as i8 as i32 as u32);
                i += 2;
            }
            0x68 => {
                m.stack
                    .push(u32::from_le_bytes(code[i + 1..i + 5].try_into().unwrap()));
                i += 5;
            }
            // xor r8,r8 / xor r32,r32
            0x32 | 0x33 if code[i + 1] >> 6 == 3 && (code[i + 1] >> 3) & 7 == code[i + 1] & 7 => {
                let r = (code[i + 1] & 7) as usize;
                assert!(
                    code[i] == 0x33 || r < 4,
                    "{:#x}: a high byte register",
                    at(i)
                );
                let mask = if code[i] == 0x32 { 0xff } else { u32::MAX };
                set_low(&mut m, r, 0, mask);
                i += 2;
            }
            // or r32, -1
            0x83 if code[i + 1] >> 3 & 7 == 1 && code[i + 1] >> 6 == 3 && code[i + 2] == 0xff => {
                set(&mut m, (code[i + 1] & 7) as usize, u32::MAX);
                i += 3;
            }
            // mov dword ptr [esp], imm32: a store into a save's slot
            0xc7 if code[i + 1] == 0x04 && code[i + 2] == 0x24 => i += 7,
            0x8a => {
                let r = (code[i + 1] >> 3 & 7) as usize;
                assert!(r < 4, "{:#x}: a high byte register", at(i));
                let (off, n) = operand(&m, i + 1);
                set_low(&mut m, r, load(off, 1), 0xff);
                i += 1 + n;
            }
            0x8b => {
                let r = (code[i + 1] >> 3 & 7) as usize;
                let (off, n) = operand(&m, i + 1);
                set(&mut m, r, load(off, 4));
                i += 1 + n;
            }
            0x66 if code[i + 1] == 0x8b => {
                let r = (code[i + 2] >> 3 & 7) as usize;
                let (off, n) = operand(&m, i + 2);
                set_low(&mut m, r, load(off, 2), 0xffff);
                i += 2 + n;
            }
            0x0f if matches!(code[i + 1], 0xb6 | 0xb7 | 0xbe | 0xbf) => {
                let r = (code[i + 2] >> 3 & 7) as usize;
                let (off, n) = operand(&m, i + 2);
                let v = match code[i + 1] {
                    0xb6 => load(off, 1),
                    0xb7 => load(off, 2),
                    0xbe => load(off, 1) as u8 as i8 as i32 as u32,
                    _ => load(off, 2) as u16 as i16 as i32 as u32,
                };
                set(&mut m, r, v);
                i += 2 + n;
            }
            0xf3 if code[i + 1] == 0x0f && code[i + 2] == 0x10 => {
                let x = (code[i + 3] >> 3 & 7) as usize;
                let (off, n) = operand(&m, i + 3);
                m.xmm[x] = Some(load(off, 4));
                m.xmm_dirty[x] = true;
                i += 3 + n;
            }
            0xe8 => {
                assert_eq!(
                    i + 5,
                    code.len(),
                    "{:#x}: the leaf call ends the marshal code",
                    at(i)
                );
                let rel = i32::from_le_bytes(code[i + 1..i + 5].try_into().unwrap());
                let entry = at(i + 5).wrapping_add(rel as u32);
                let reg = |r: usize| m.regs[r].filter(|_| m.dirty[r]);
                let then = match e.ret {
                    "void" => SoundThen::Void,
                    "boolean" => SoundThen::EaxMask { mask: 0xff },
                    "short" => SoundThen::EaxMask { mask: 0xffff },
                    _ => SoundThen::Eax,
                };
                let mut call = SoundCall::new(entry, then);
                call.eax = reg(0).unwrap_or(0);
                call.ecx = reg(1);
                call.edx = reg(2).unwrap_or(0);
                call.ebx = reg(3).unwrap_or(0);
                call.esi = reg(6).unwrap_or(0);
                call.edi = reg(7).unwrap_or(0);
                call.stack = m.stack.iter().rev().copied().collect();
                call.xmm = (0..8)
                    .filter(|&x| m.xmm_dirty[x])
                    .map(|x| (x, m.xmm[x].unwrap()))
                    .collect();
                return call;
            }
            b => panic!(
                "{:#x} ({:#x}): byte {b:#04x} is not in the one-call shape",
                at(i),
                e.evaluate
            ),
        }
    }
}

#[test]
fn every_generated_call_matches_its_evaluator() {
    let specs: Vec<u32> = generated::SPECS.iter().map(|s| s.evaluate).collect();
    let table: Vec<u32> = EVALUATORS.iter().map(|e| e.evaluate).collect();
    assert_eq!(specs, table, "one evaluator row per generated body");
    assert!(specs.len() >= 79, "{} generated guest calls", specs.len());
    for e in EVALUATORS {
        let want = decode(e);
        let args: Vec<u32> = (0..e.params.len()).map(probe).collect();
        let mut got = one(e.evaluate, &args);
        got.xmm.sort();
        assert_eq!(
            got, want,
            "{:#x}: the body's call against the evaluator's bytes",
            e.evaluate
        );
    }
}

#[test]
fn the_marshal_code_starts_at_the_unpack_return() {
    // an evaluator with cells starts its marshal code with the unpack's
    // `test eax,eax`; one without starts at its entry
    for e in EVALUATORS {
        assert!(
            (0x0029_ed00..0x002a_e000).contains(&e.evaluate),
            "{:#x}",
            e.evaluate
        );
        assert!(
            e.start >= e.evaluate && e.start < e.evaluate + 0x80,
            "{:#x}",
            e.evaluate
        );
        if !e.params.is_empty() {
            assert_eq!(
                &e.code[..2],
                &[0x85, 0xc0],
                "{:#x}: the unpack's test",
                e.evaluate
            );
        }
    }
}

#[test]
fn the_vehicle_seat_requests_run_the_retail_leaves() {
    // vehicle_load_magic (vehicle, seats, list): `0x11b0c0(seats, list; edx
    // vehicle)`; vehicle_unload (vehicle, seats): `0x11b2b0(; ecx seats, edx
    // vehicle)`. The seat requests (`0xe6900` and its handlers `0xea830`,
    // `0xeab80`, `0xeaea0`) run in retail, answering a short.
    let c = one(0x002a_40e0, &[0xe000_0001, 0xe000_0002, 0xe000_0003]);
    assert_eq!(
        (c.entry, c.stack, c.edx, c.then),
        (0x11b0c0, vec![0xe000_0002, 0xe000_0003], 0xe000_0001, SoundThen::EaxMask { mask: 0xffff })
    );
    let c = one(0x002a_4140, &[0xe000_0001, 0xe000_0002]);
    assert_eq!(
        (c.entry, c.ecx, c.edx, c.then),
        (0x11b2b0, Some(0xe000_0002), 0xe000_0001, SoundThen::EaxMask { mask: 0xffff })
    );
}
