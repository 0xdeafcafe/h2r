//! The command-script command bodies (`natives::cs_commands`) over the mock
//! host: one test per shape, then the table test, which checks every
//! evaluator's park against its disassembly's (`mov dword ptr [..+8], -3`
//! after the answer, or not).
use super::*;
use crate::natives::sound::{SoundCall, SoundThen};

fn current() -> Mock {
    Mock { cs_current: true, ..Mock::default() }
}

/// The record's bytes at `at`, as a little-endian number.
fn stored(m: &Mock, at: u32) -> Option<u32> {
    m.cs.get(&at).map(|b| {
        let mut w = [0u8; 4];
        w[..b.len()].copy_from_slice(b);
        u32::from_le_bytes(w)
    })
}

fn bits(f: f32) -> u32 {
    f.to_bits()
}

const P: u32 = 0x0007_0003;
const Q: u32 = 0x0008_0004;

/// (evaluator, arguments, kind, `+0x28`, `+0x2c`, `+8`): the atoms the
/// evaluators store, in the order they write.
#[allow(clippy::type_complexity)]
fn atoms() -> Vec<(u32, Vec<u32>, u32, Option<u32>, Option<u32>, Option<u32>)> {
    let r = bits(2.5);
    vec![
        (0x002a_6b30, vec![P], 0x0f, Some(P), None, Some(0)),
        (0x002a_6bc0, vec![P, r], 0x0f, Some(P), None, Some(r)),
        (0x002a_6c50, vec![P, Q], 0x11, Some(P), Some(Q), Some(0)),
        (0x002a_6ce0, vec![P, Q, r], 0x11, Some(P), Some(Q), Some(r)),
        (0x002a_6d70, vec![P], 0x10, Some(P), None, Some(0)),
        (0x002a_6e00, vec![P, r], 0x10, Some(P), None, Some(r)),
        (0x002a_6e90, vec![P], 0x01, Some(P), None, Some(0)),
        (0x002a_6f20, vec![P, r], 0x01, Some(P), None, Some(r)),
        (0x002a_6fb0, vec![P, Q], 0x02, Some(P), Some(Q), Some(0)),
        (0x002a_7040, vec![P, Q, r], 0x02, Some(P), Some(Q), Some(r)),
        (0x002a_70d0, vec![P, Q], 0x03, Some(P), Some(Q), None),
        (0x002a_7160, vec![P], 0x13, Some(P), None, None),
        (0x002a_7fc0, vec![0xe000_0009], 0x06, Some(0xe000_0009), None, None),
        (0x002a_8130, vec![P], 0x15, Some(P), None, None),
    ]
}

#[test]
fn an_atom_stores_its_kind_and_cells_and_parks() {
    for (evaluate, args, kind, a, b, real) in atoms() {
        let mut m = current();
        assert_eq!(call(&mut m, evaluate, &args), 0, "{evaluate:#x} answers void");
        let what = format!("{evaluate:#x}");
        assert_eq!(stored(&m, 4), Some(kind), "{what}: the kind word");
        assert_eq!(m.cs[&4].len(), 2, "{what}: a word");
        assert_eq!(stored(&m, 0x28), a, "{what}: the first handle");
        assert_eq!(stored(&m, 0x2c), b, "{what}: the second handle");
        assert_eq!(stored(&m, 8), real, "{what}: the real");
        assert_eq!(m.parks, 1, "{what}: the thread parks");
        assert!(m.sound_calls.is_empty());
    }
}

#[test]
fn an_atom_with_no_script_current_only_parks() {
    for (evaluate, args, ..) in atoms() {
        let mut m = Mock::default();
        call(&mut m, evaluate, &args);
        assert!(m.cs.is_empty(), "{evaluate:#x}: nothing stored");
        assert_eq!(m.parks, 1, "{evaluate:#x}: retail parks the thread anyway");
    }
}

#[test]
fn the_word_atoms_store_a_short() {
    // cs_grenade: kind 5, the point, the short at +6 (`mov cx,[eax+4]`).
    let mut m = current();
    call(&mut m, 0x002a_7850, &[P, 0xabcd_0007]);
    assert_eq!(
        (stored(&m, 4), stored(&m, 0x28), stored(&m, 6), m.cs[&6].len(), m.parks),
        (Some(5), Some(P), Some(7), 2, 1)
    );
    // cs_set_behavior: kind 0xe and the short at +6 alone.
    let mut m = current();
    call(&mut m, 0x002a_8040, &[0xabcd_0009]);
    assert_eq!((stored(&m, 4), stored(&m, 6), stored(&m, 0x28), m.parks), (Some(0xe), Some(9), None, 1));
}

#[test]
fn vocalize_and_formation_park_even_when_their_stores_are_skipped() {
    for active in [true, false] {
        let mut m = Mock { cs_current: active, ..Mock::default() };
        call(&mut m, 0x002a_7a00, &[0x1234_abcd]);
        assert_eq!(stored(&m, 4), active.then_some(0xb));
        assert_eq!(stored(&m, 6), active.then_some(0xabcd));
        assert_eq!(m.parks, 1);
        for index in [0, 0x1234_0005, 6, 0xffff, 0x8000] {
            let mut m = Mock { cs_current: active, ..Mock::default() };
            call(&mut m, 0x002a_80c0, &[index, 0xc000_0001, P, Q]);
            if active && (index as u16) < 6 {
                assert_eq!(m.cs[&4], 0x12u16.to_le_bytes());
                assert_eq!(m.cs[&6], (index as u16).to_le_bytes());
                assert_eq!(stored(&m, 8), Some(0xc000_0001));
                assert_eq!(stored(&m, 0x28), Some(P));
                assert_eq!(stored(&m, 0x2c), Some(Q));
                assert_eq!(m.cs[&0x5c], [1]);
            } else {
                assert!(m.cs.is_empty());
            }
            assert_eq!(m.parks, 1);
            assert!(m.sound_calls.is_empty());
        }
    }
}

#[test]
fn cs_die_queues_the_short_and_parks_even_without_a_current_script() {
    for arg in [0xabcd_0002, 0xffff_ffff] {
        let mut m = current();
        assert_eq!(call(&mut m, 0x002a_7d70, &[arg]), 0);
        assert_eq!(m.cs.len(), 2);
        assert_eq!(m.cs[&4], 13u16.to_le_bytes());
        assert_eq!(m.cs[&6], (arg as u16).to_le_bytes());
        assert_eq!(m.parks, 1);
        assert!(m.sound_calls.is_empty());

        let mut m = Mock::default();
        assert_eq!(call(&mut m, 0x002a_7d70, &[arg]), 0);
        assert!(m.cs.is_empty());
        assert_eq!(m.parks, 1);
    }
}

#[test]
fn the_jumps_store_two_reals() {
    for (evaluate, kind) in [(0x002a_78e0, 7), (0x002a_7970, 8)] {
        let mut m = current();
        call(&mut m, evaluate, &[bits(1.5), bits(-2.0)]);
        assert_eq!(
            (stored(&m, 4), stored(&m, 8), stored(&m, 0xc), m.parks),
            (Some(kind), Some(bits(1.5)), Some(bits(-2.0)), 1)
        );
        let mut m = Mock::default();
        call(&mut m, evaluate, &[bits(1.5), bits(-2.0)]);
        assert_eq!((m.cs.len(), m.parks), (0, 1));
    }
}

#[test]
fn a_look_stores_its_flag_and_the_target_only_when_on() {
    for (evaluate, kind) in [(0x002a_72a0, 2), (0x002a_7350, 1)] {
        let mut m = current();
        call(&mut m, evaluate, &[0x0101, P]);
        assert_eq!(
            (stored(&m, 0x46), stored(&m, 0x48), stored(&m, 0x4c), m.parks),
            (Some(1), Some(kind), Some(P), 0),
            "the flag is the low byte"
        );
        // A boolean whose low byte is 0 stores the flag 0 and no target.
        let mut m = current();
        call(&mut m, evaluate, &[0x0100, P]);
        assert_eq!((stored(&m, 0x46), stored(&m, 0x48), stored(&m, 0x4c)), (Some(0), None, None));
        let mut m = Mock::default();
        call(&mut m, evaluate, &[1, P]);
        assert!(m.cs.is_empty());
    }
}

#[test]
fn the_shoot_byte_is_stored_without_a_park() {
    let mut m = current();
    call(&mut m, 0x002a_76f0, &[0x0102]);
    assert_eq!((stored(&m, 0x45), m.cs[&0x45].len(), m.parks), (Some(2), 1, 0));
    let mut m = Mock::default();
    call(&mut m, 0x002a_76f0, &[1]);
    assert!(m.cs.is_empty());
}

#[test]
fn the_vehicle_speed_flag_follows_the_comparison() {
    fn at(m: &mut Mock, speed: f32) {
        m.cs.clear();
        call(m, 0x002a_77d0, &[bits(speed)]);
    }
    // Mock's constant word is 0, so a positive speed is above it.
    let mut m = current();
    at(&mut m, 2.0);
    assert_eq!((stored(&m, 0x64), stored(&m, 0x68)), (Some(1), Some(bits(2.0))));
    for speed in [0.0, -1.0, f32::NAN] {
        at(&mut m, speed);
        assert_eq!((stored(&m, 0x64), stored(&m, 0x68)), (Some(0), None), "{speed}: not above the floor");
    }
    let mut m = Mock::default();
    at(&mut m, 2.0);
    assert!(m.cs.is_empty());
    assert_eq!(m.parks, 0);
}

/// (evaluator, arguments, the leaf, its registers (eax, ecx, ebx, edx, esi,
/// edi), the stack words, the xmm singles).
#[allow(clippy::type_complexity)]
fn call_rows() -> Vec<(u32, Vec<u32>, u32, (u32, Option<u32>, u32, u32, u32, u32), Vec<u32>, Vec<(usize, u32)>)> {
    let r = bits(1.5);
    vec![
        (0x002a_6920, vec![0x77], 0x2768d0, (0, None, 0x77, 0, 0, 0), vec![], vec![]),
        (0x002a_71e0, vec![P], 0x2769d0, (0, Some(P), 0, 0, 0, 0), vec![], vec![]),
        // the boolean is a zero-extended byte
        (0x002a_7c60, vec![1, 2, r, 0xffff_ff01], 0x2772b0, (0, None, 0, 0, 0, 0), vec![1, 2, r, 1], vec![]),
        (0x002a_81b0, vec![9, r, 5, 6], 0x276b40, (0, None, 9, 0, 0, 0), vec![5, 6], vec![(0, r)]),
        (0x002a_8220, vec![9, r, 5, 6], 0x276c00, (0, None, 0, 0, 9, 0), vec![5, 6], vec![(0, r)]),
        (0x002a_8290, vec![r, 5, 6], 0x276cc0, (0, None, 0, 0, 0, 0), vec![5, 6], vec![(0, r)]),
        (0x002a_8300, vec![r, 5, 6], 0x276d50, (0, None, 0, 0, 0, 0), vec![5, 6], vec![(0, r)]),
    ]
}

#[test]
fn a_command_call_names_the_leaf_and_parks() {
    for (evaluate, args, entry, regs, stack, xmm) in call_rows() {
        let mut m = Mock::default();
        assert_eq!(call(&mut m, evaluate, &args), 0);
        assert_eq!(m.sound_calls.len(), 1, "{evaluate:#x} makes one call");
        let c = &m.sound_calls[0];
        assert_eq!(
            (c.entry, (c.eax, c.ecx, c.ebx, c.edx, c.esi, c.edi), &c.stack, &c.xmm, c.then),
            (entry, regs, &stack, &xmm, SoundThen::Void),
            "{evaluate:#x}"
        );
        assert_eq!(m.parks, 1, "{evaluate:#x}");
    }
}

/// A command script's record after `evaluate`, which answers void, parks and
/// makes no guest call.
fn motion(evaluate: u32, args: &[u32]) -> Vec<(u32, Vec<u8>)> {
    let mut m = Mock { rate: 30, ..current() };
    assert_eq!(call(&mut m, evaluate, args), 0, "{evaluate:#x}");
    assert!(m.sound_calls.is_empty(), "{evaluate:#x}");
    assert_eq!(m.parks, 1, "{evaluate:#x}");
    let mut none = Mock { rate: 30, ..Mock::default() };
    assert_eq!(call(&mut none, evaluate, args), 0, "{evaluate:#x}");
    assert!(none.cs.is_empty() && none.sound_calls.is_empty(), "{evaluate:#x}");
    assert_eq!(none.parks, 1, "{evaluate:#x}");
    m.cs.into_iter().collect()
}

#[test]
fn pause_stores_the_kind_and_whole_ticks() {
    // 22.5 ticks goes to the even 22.
    assert_eq!(
        motion(0x002a_7690, &[bits(0.75)]),
        [
            (0x04, 0u16.to_le_bytes().to_vec()),
            (0x08, bits(22.0).to_le_bytes().to_vec()),
        ]
    );
}

#[test]
fn move_in_direction_stores_the_command_and_the_facing_quarter() {
    for (facing, quarter) in [(45.0, 0u16), (90.0, 1), (-90.0, 2), (180.0, 3)] {
        assert_eq!(
            motion(0x002a_7620, &[bits(1.5), bits(2.0), bits(facing)]),
            [
                (0x04, 4u16.to_le_bytes().to_vec()),
                (0x06, quarter.to_le_bytes().to_vec()),
                (0x08, bits(2.0).to_le_bytes().to_vec()),
                (0x0c, bits(1.5).to_le_bytes().to_vec()),
                (0x28, NONE.to_le_bytes().to_vec()),
            ],
            "{facing}"
        );
    }
}

#[test]
fn teleport_calls_without_parking() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_7df0, &[P, Q]);
    let c = &m.sound_calls[0];
    assert_eq!((c.entry, c.ecx, c.eax, m.parks), (0x2773d0, Some(P), Q, 0));
}

#[test]
fn play_line_needs_the_actor_and_the_script() {
    let mut m = Mock { cs_words: Some([3, 5]), ..Mock::default() };
    call(&mut m, 0x002a_7cf0, &[0x1234]);
    let c = &m.sound_calls[0];
    // the stack is the actor, the script and 0: `push 0; push script; push actor`
    assert_eq!((c.entry, c.edx, &c.stack, m.parks), (0x291ea0, 0x1234, &vec![3, 5, 0], 1));
    for words in [[NONE, 5], [3, NONE], [NONE, NONE]] {
        let mut m = Mock { cs_words: Some(words), ..Mock::default() };
        call(&mut m, 0x002a_7cf0, &[0x1234]);
        assert_eq!((m.sound_calls.len(), m.parks), (0, 1), "{words:x?}: no call, still parked");
    }
}

#[test]
fn approach_stop_calls_with_the_script_word_in_eax() {
    let mut m = Mock { cs_words: Some([3, 5]), ..Mock::default() };
    call(&mut m, 0x002a_8370, &[]);
    let c = &m.sound_calls[0];
    assert_eq!((c.entry, c.eax, m.parks), (0x259e70, 5, 1));
    let mut m = Mock::default();
    call(&mut m, 0x002a_8370, &[]);
    assert_eq!((m.sound_calls.len(), m.parks), (0, 1));
}

#[test]
fn a_face_sets_its_flags_after_the_call_when_on() {
    let face = |m: &Mock| -> SoundCall { m.sound_calls[0].clone() };
    for (evaluate, entry) in [(0x002a_74a0, 0x276f80), (0x002a_75a0, 0x277060)] {
        let mut m = current();
        call(&mut m, evaluate, &[0xff01, P]);
        let c = face(&m);
        assert_eq!((c.entry, c.edx, c.edi, c.ecx), (entry, 1, P, None));
        assert_eq!(c.then, SoundThen::ScriptBytes { at: 0x50, len: 2 });
        // off: the leaf still runs, no flags
        let mut m = current();
        call(&mut m, evaluate, &[0xff00, P]);
        assert_eq!((face(&m).entry, face(&m).then, face(&m).edx), (entry, SoundThen::Void, 0));
        // no script: nothing at all
        let mut m = Mock::default();
        call(&mut m, evaluate, &[1, P]);
        assert!(m.sound_calls.is_empty());
        assert_eq!(m.parks, 0);
    }
    let mut m = current();
    call(&mut m, 0x002a_7520, &[0xff01]);
    let c = face(&m);
    assert_eq!((c.entry, c.ecx, c.then), (0x276fd0, Some(1), SoundThen::ScriptBytes { at: 0x50, len: 2 }));
    let mut m = current();
    call(&mut m, 0x002a_7520, &[0xff00]);
    assert_eq!((face(&m).ecx, face(&m).then), (Some(0), SoundThen::Void));
}

/// Every evaluator the lane ported, and whether the disassembly parks the
/// thread after the answer: the table check.
const TABLE: [(u32, bool); 41] = [
    (0x002a_6920, true),
    (0x002a_6b30, true),
    (0x002a_6bc0, true),
    (0x002a_6c50, true),
    (0x002a_6ce0, true),
    (0x002a_6d70, true),
    (0x002a_6e00, true),
    (0x002a_6e90, true),
    (0x002a_6f20, true),
    (0x002a_6fb0, true),
    (0x002a_7040, true),
    (0x002a_70d0, true),
    (0x002a_7160, true),
    (0x002a_71e0, true),
    (0x002a_72a0, false),
    (0x002a_7350, false),
    (0x002a_74a0, false),
    (0x002a_7520, false),
    (0x002a_75a0, false),
    (0x002a_7620, true),
    (0x002a_7690, true),
    (0x002a_76f0, false),
    (0x002a_77d0, false),
    (0x002a_7850, true),
    (0x002a_78e0, true),
    (0x002a_7970, true),
    (0x002a_7a00, true),
    (0x002a_7c60, true),
    (0x002a_7cf0, true),
    (0x002a_7d70, true),
    (0x002a_7df0, false),
    (0x002a_7f60, true),
    (0x002a_7fc0, true),
    (0x002a_8040, true),
    (0x002a_80c0, true),
    (0x002a_8130, true),
    (0x002a_81b0, true),
    (0x002a_8220, true),
    (0x002a_8290, true),
    (0x002a_8300, true),
    (0x002a_8370, true),
];

#[test]
fn the_table_has_a_body_per_evaluator_and_parks_as_the_disassembly_does() {
    assert_eq!(crate::natives::cs_commands::SPECS.len(), TABLE.len());
    for (evaluate, parks) in TABLE {
        assert!(crate::natives::cs_commands::SPECS.iter().any(|s| s.evaluate == evaluate), "{evaluate:#x}");
        // A body run over a current script and generous cells: the park count.
        let mut m = current();
        let args = [1, 2, 3, 4];
        let arity = match evaluate {
            0x002a_8370 => 0,
            _ => args.len(),
        };
        call(&mut m, evaluate, &args[..arity]);
        assert_eq!(m.parks, u32::from(parks), "{evaluate:#x}");
    }
}
