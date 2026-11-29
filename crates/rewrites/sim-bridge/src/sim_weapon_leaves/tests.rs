//! The typed weapon leaves against the lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running), and alone over a fake guest.
//!
//! Every case writes every word the typed side reads, since it faults on
//! the rest; the lifted side starts from the image's RAM under the same
//! writes. Registers the lifted body leaves in `eax` above its low byte
//! are compared whole, so each case starts from a garbage `eax` or `ecx`
//! where retail takes the weapon elsewhere.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::{EntryFn, Regs};

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const HOLDER_BODY: u32 = 0x0060_1800;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const TRIGGERS: u32 = 0x0060_3000;
const BARRELS: u32 = 0x0060_3400;
const GLOBALS: u32 = 0x0060_3800;
/// The weapon: slot 1. Its holder: slot 2.
const WEAPON: u32 = 0xe200_0001;
const HOLDER: u32 = 0xe300_0002;
const TAG: u32 = 0x1234_0007;
const NONE: u32 = u32::MAX;
const JUNK: u32 = 0xdead_beef;

type Writes = Vec<(u32, Vec<u8>)>;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, le(v)));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

/// The arena, the tag table and the two objects' bodies.
fn world() -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, DATA_PTR + 24 + 8, HOLDER_BODY);
    put(&mut w, BODY, TAG);
    put(&mut w, HOLDER_BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + 7 * 16 + 8, DEF);
    put(&mut w, points::GAME_GLOBALS.base, GLOBALS);
    w
}

fn run(name: &str, point: u32, w: &Writes, regs: Regs, stack: &[u32], stubs: &[Stub], entry: &EntryFn) -> bool {
    let case = Case { point, writes: w, regs, stack, stubs, watch: &[] };
    check(name, &case, entry)
}

const FLAG_WORDS: [u32; 9] = [0, !0, 1 << 3, 1 << 18, 1 << 20, 1 << 21, 1 << 28, 0x1234_5678, 0xa5a5_a5a5];

/// One flag leaf over the flag words, the weapon in `ecx` or `eax`.
fn flag_leaf(point: &points::Point, entry: &EntryFn, in_ecx: bool, mode_stub: Option<&[Stub]>) -> bool {
    for &f in &FLAG_WORDS {
        for mode in [1, 2, 3] {
            for answer in [0u32, 1, 0x0102_0300, 0x0102_0301, 0xff] {
                let mut w = world();
                put(&mut w, DEF + 0x12c, f);
                put(&mut w, GLOBALS + 8, mode);
                let regs = if in_ecx { Regs { ecx: WEAPON, eax: JUNK, ..Default::default() } } else { Regs { eax: WEAPON, ..Default::default() } };
                let stubs: Vec<Stub> = mode_stub.map(|s| s.iter().map(|s| Stub { eax: answer, ..*s }).collect()).unwrap_or_default();
                let name = format!("{} flags {f:#x} mode {mode} answer {answer:#x}", point.name);
                if !run(&name, point.base, &w, regs, &[], &stubs, entry) {
                    return false;
                }
            }
        }
        if in_ecx {
            let w = world();
            let regs = Regs { ecx: NONE, eax: JUNK, ..Default::default() };
            if !run(&format!("{} none", point.name), point.base, &w, regs, &[], &[], entry) {
                return false;
            }
        }
    }
    true
}

fn e_flag_3(cx: Cx) -> EntryFuture {
    Box::pin(def_flag_3(cx))
}
fn e_flag_28(cx: Cx) -> EntryFuture {
    Box::pin(def_flag_28(cx))
}
fn e_flag_18(cx: Cx) -> EntryFuture {
    Box::pin(def_flag_18(cx))
}
fn e_flag_20(cx: Cx) -> EntryFuture {
    Box::pin(def_flag_20(cx))
}
fn e_flag_21(cx: Cx) -> EntryFuture {
    Box::pin(def_flag_21(cx))
}
fn e_flag_22_23(cx: Cx) -> EntryFuture {
    Box::pin(def_flag_22_23(cx))
}
fn e_word_290(cx: Cx) -> EntryFuture {
    Box::pin(def_word_290(cx))
}
fn e_byte_flag(cx: Cx) -> EntryFuture {
    Box::pin(def_byte_flag(cx))
}
fn e_flag_or_state(cx: Cx) -> EntryFuture {
    Box::pin(flag_or_state(cx))
}
fn e_count_positive(cx: Cx) -> EntryFuture {
    Box::pin(def_count_positive(cx))
}
fn e_idle_hold(cx: Cx) -> EntryFuture {
    Box::pin(idle_hold(cx))
}
fn e_trigger_is_two(cx: Cx) -> EntryFuture {
    Box::pin(trigger_is_two(cx))
}
fn e_heat_ready(cx: Cx) -> EntryFuture {
    Box::pin(heat_ready(cx))
}
fn e_holder(cx: Cx) -> EntryFuture {
    Box::pin(holder(cx))
}
fn e_holder_slot(cx: Cx) -> EntryFuture {
    Box::pin(holder_slot(cx))
}
fn e_barrel_effect(cx: Cx) -> EntryFuture {
    Box::pin(barrel_effect(cx))
}

#[test]
fn the_flag_leaves_with_the_weapon_in_eax_match_the_lifted_ones() {
    if !flag_leaf(&points::WEAPON_DEF_FLAG_3, &e_flag_3, false, None) {
        return;
    }
    assert!(flag_leaf(&points::WEAPON_DEF_FLAG_28, &e_flag_28, false, None));
    assert!(flag_leaf(&points::WEAPON_DEF_FLAG_22_23, &e_flag_22_23, false, None));
}

#[test]
fn the_flag_leaves_with_the_weapon_in_ecx_match_the_lifted_ones() {
    if !flag_leaf(&points::WEAPON_DEF_FLAG_18, &e_flag_18, true, None) {
        return;
    }
    // The mode leaves ask `159d40` in game mode 2 only.
    let ask = [Stub::new(MODE_TEST, 0, 0, 0)];
    assert!(flag_leaf(&points::WEAPON_DEF_FLAG_20, &e_flag_20, true, Some(&ask)));
    assert!(flag_leaf(&points::WEAPON_DEF_FLAG_21, &e_flag_21, true, Some(&ask)));
}

#[test]
fn the_definition_word_and_byte_match_the_lifted_ones() {
    for word in [0u16, 1, 0x7fff, 0x8000, 0xffff] {
        let mut w = world();
        put16(&mut w, DEF + 0x290, word);
        let regs = Regs { eax: WEAPON, ..Default::default() };
        if !run(&format!("101280 {word:#x}"), points::WEAPON_DEF_WORD_290.base, &w, regs, &[], &[], &e_word_290) {
            return;
        }
    }
    for byte in [0u8, 1, 2, 0xff, 0xfe] {
        let mut w = world();
        w.push((DEF + 0x12f, vec![byte]));
        for ecx in [WEAPON, NONE] {
            let regs = Regs { ecx, eax: JUNK, ..Default::default() };
            assert!(run(&format!("1012c0 {byte:#x} {ecx:#x}"), points::WEAPON_DEF_BYTE_FLAG.base, &w, regs, &[], &[], &e_byte_flag));
        }
    }
    for count in [0u16, 1, 2, 0x7fff, 0x8000, 0xffff] {
        let mut w = world();
        put16(&mut w, DEF + 0x1fe, count);
        let regs = Regs { eax: WEAPON, ..Default::default() };
        assert!(run(&format!("100fd0 {count:#x}"), points::WEAPON_DEF_COUNT_POSITIVE.base, &w, regs, &[], &[], &e_count_positive));
    }
}

#[test]
fn the_state_leaf_matches_the_lifted_one() {
    for state in [0i32, 4, 5, 7, 10, 11, -1, i32::MIN] {
        for f in [0u32, 1 << 6, !0] {
            let mut w = world();
            put(&mut w, BODY + 0x178, state as u32);
            put(&mut w, DEF + 0x12c, f);
            for ecx in [WEAPON, NONE] {
                let regs = Regs { ecx, eax: JUNK, ..Default::default() };
                if !run(&format!("101440 {state} {f:#x} {ecx:#x}"), points::WEAPON_FLAG_OR_STATE.base, &w, regs, &[], &[], &e_flag_or_state) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_idle_hold_matches_the_lifted_one() {
    for (a, b, c) in [(0u8, 0u8, 0u32), (1, 0, 0), (0, 1, 0), (0, 0, 1), (0xff, 0xff, 0xffff_ffff)] {
        let mut w = world();
        w.push((BODY + 0x20c, vec![a]));
        w.push((BODY + 0x218, vec![b]));
        put(&mut w, BODY + 0x178, c);
        let regs = Regs { eax: WEAPON, ..Default::default() };
        if !run(&format!("101e80 {a} {b} {c}"), points::WEAPON_IDLE_HOLD.base, &w, regs, &[], &[], &e_idle_hold) {
            return;
        }
    }
}

#[test]
fn the_trigger_state_test_matches_the_lifted_one() {
    for index in [0u32, 1, 2, 0xffff, 0x1_0001, 0xffff_ffff] {
        for state in [0u16, 1, 2, 3, 0xffff] {
            let mut w = world();
            let at = leaves::trigger_state_at(BODY, index);
            put16(&mut w, at, state);
            let regs = Regs { eax: WEAPON, ecx: JUNK, ..Default::default() };
            if !run(&format!("1029d0 {index:#x} {state}"), points::WEAPON_TRIGGER_IS_TWO.base, &w, regs, &[index], &[], &e_trigger_is_two) {
                return;
            }
        }
    }
}

#[test]
fn the_ready_test_matches_the_lifted_one() {
    for heat in [0.0f32, 0.5, 1.0, 2.0, f32::NAN, -1.0] {
        for count in [0i32, 1, 2, -1] {
            for first in [0u16, 1, 0x7fff, 0x8000] {
                for (w22c, w22a) in [(0u16, 0u16), (1, 0), (0, 1), (0xffff, 0xffff)] {
                    let mut w = world();
                    put(&mut w, 0x0045_dbc0, 1.0f32.to_bits());
                    put(&mut w, BODY + 0x184, heat.to_bits());
                    put(&mut w, DEF + 0x2c0, count as u32);
                    put(&mut w, DEF + 0x2c4, TRIGGERS);
                    put16(&mut w, TRIGGERS + 0xa, first);
                    put16(&mut w, BODY + 0x22c, w22c);
                    put16(&mut w, BODY + 0x22a, w22a);
                    let regs = Regs { eax: WEAPON, ..Default::default() };
                    if !run(&format!("100f00 {heat} {count} {first} {w22c} {w22a}"), points::WEAPON_HEAT_READY.base, &w, regs, &[], &[], &e_heat_ready) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_holder_matches_the_lifted_one() {
    for header in [0u8, 0x10, 0xff, 0xef] {
        for body_flags in [0u32, 1, 2, !0] {
            for d38 in [0u32, 5, NONE] {
                for parent in [NONE, HOLDER, 0] {
                    let mut w = world();
                    w.push((DATA_PTR + 12 + 2, vec![header]));
                    put(&mut w, BODY + 4, body_flags);
                    put(&mut w, DEF + 0x38, d38);
                    put(&mut w, BODY + 0x14, parent);
                    let regs = Regs { eax: WEAPON, ..Default::default() };
                    if !run(&format!("101ec0 {header:#x} {body_flags:#x} {d38:#x} {parent:#x}"), points::WEAPON_HOLDER.base, &w, regs, &[], &[], &e_holder) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_holder_slot_matches_the_lifted_one() {
    for flags in [0u8, 1, 0xfe, 0xff] {
        for holder in [HOLDER, NONE] {
            for slots in [[0, 0, 0, 0], [WEAPON, 0, 0, 0], [0, 0, 0, WEAPON], [1, WEAPON, WEAPON, 0], [HOLDER, 2, 3, 4]] {
                let mut w = world();
                w.push((BODY + 0x12c, vec![flags]));
                put(&mut w, BODY + 0x154, holder);
                for (i, s) in slots.iter().enumerate() {
                    put(&mut w, HOLDER_BODY + 0x218 + 4 * i as u32, *s);
                }
                let regs = Regs { esi: WEAPON, eax: JUNK, ..Default::default() };
                if !run(&format!("101f50 {flags:#x} {holder:#x} {slots:?}"), points::WEAPON_HOLDER_SLOT.base, &w, regs, &[], &[], &e_holder_slot) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_barrel_effect_matches_the_lifted_one() {
    for index in [0u32, 1, 2, NONE, 0x8000_0000] {
        for count in [0i32, 1, 2, 3] {
            for effect in [0u32, NONE, 0x1234_5678] {
                let mut w = world();
                put(&mut w, DEF + 0x2d0, count as u32);
                put(&mut w, DEF + 0x2d4, BARRELS);
                put(&mut w, BARRELS + 0x30, effect);
                put(&mut w, BARRELS + 0xec + 0x30, effect ^ 1);
                let regs = Regs { ecx: index, edx: WEAPON, eax: JUNK, ..Default::default() };
                if !run(&format!("101b10 {index:#x} {count} {effect:#x}"), points::WEAPON_BARREL_EFFECT.base, &w, regs, &[], &[], &e_barrel_effect) {
                    return;
                }
            }
        }
    }
}

/// Alone: the mode leaf asks the game only in mode 2, with no arguments.
#[test]
fn the_mode_leaf_calls_the_game_test_in_mode_two_only() {
    use guest_layout::entry::testing;
    for (mode, calls) in [(1u32, 0usize), (2, 1), (3, 0)] {
        let mut g = guest_layout::testing::FakeGuest::new();
        g.map(STACK - 0x800, 0x1000);
        let mut w = world();
        put(&mut w, DEF + 0x12c, 1 << 20);
        put(&mut w, GLOBALS + 8, mode);
        for (at, b) in w {
            g.put(at, &b);
        }
        let regs = Regs { esp: STACK, ecx: WEAPON, ..Default::default() };
        let run = testing::run(&e_flag_20, g, regs, |c, _| match c.target {
            MODE_TEST => Regs { eax: 0x0000_0101, ..Default::default() },
            t => panic!("an unexpected callout {t:#x}"),
        });
        let ret = run.result.clone().unwrap();
        assert_eq!(run.calls.len(), calls, "mode {mode}");
        // Mode 2: the callee's `eax` with `bl` (1) in its low byte; else the mode word.
        let want = if mode == 2 { 0x0000_0101 } else { mode & !0xff | 1 };
        assert_eq!(ret, Ret::new(want, 0), "mode {mode}");
    }
}
