//! The object, unit, AI and command script bodies that read or write a
//! record's fields and nothing else (`object_scripting_set_shield_effect`,
//! `unit_enable_eye_tracking`, `vehicle_count_bipeds_killed`,
//! `ai_scripting_is_attacking`, `cs_crouch2`, `cs_set_style`, and the
//! park-only command evaluator), over the mock host.
use super::{Mock, call};
use crate::natives::NONE;

const OBJECT: u32 = 0xe000_0007;

fn bits(f: f32) -> u32 {
    f.to_bits()
}

/// A body word of `OBJECT`.
fn word(m: &Mock, at: u32) -> u32 {
    m.body.get(&(OBJECT, at)).copied().unwrap_or(0)
}

fn set_word(m: &mut Mock, at: u32, value: u32) {
    m.body.insert((OBJECT, at), value);
}

fn at_rate(rate: i16) -> Mock {
    Mock { rate, ..Mock::default() }
}

/// The shield effect's flags byte (`+0x10b`), ticks byte (`+0x108`), start
/// (`+0xf4`) and step (`+0xfc`).
fn effect(m: &Mock) -> (u8, u8, f32, f32) {
    let w = word(m, 0x108);
    ((w >> 24) as u8, w as u8, f32::from_bits(word(m, 0xf4)), f32::from_bits(word(m, 0xfc)))
}

const SHIELD_EFFECT: u32 = 0x002a_1b00;

#[test]
fn a_shield_effect_steps_from_the_stored_start_to_the_amount_over_its_ticks() {
    let mut m = at_rate(30);
    set_word(&mut m, 0xf4, bits(0.25));
    assert_eq!(call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(0.75), bits(2.0)]), 0);
    let (flags, ticks, start, step) = effect(&m);
    assert_eq!((flags, ticks, start), (0x08, 60, 0.25), "the start stays");
    assert_eq!(step, (0.75f32 - 0.25) / 60.0);
}

#[test]
fn a_shield_effect_is_capped_at_127_ticks() {
    let mut m = at_rate(30);
    call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(1.27), bits(10.0)]);
    let (flags, ticks, _, step) = effect(&m);
    assert_eq!((flags, ticks), (0x08, 0x7f));
    assert_eq!(step, 1.27f32 / 127.0);
}

#[test]
fn a_shield_effect_keeps_only_the_low_byte_of_negative_ticks_and_divides_by_it_signed() {
    let mut m = at_rate(30);
    call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(3.0), bits(-1.0)]);
    let (flags, ticks, start, step) = effect(&m);
    assert_eq!((flags, ticks, start), (0x08, 0xe2, 0.0), "-30 as a byte");
    assert_eq!(step, 3.0f32 / -30.0);
}

#[test]
fn a_shield_effect_with_no_ticks_jumps_to_the_amount() {
    let mut m = at_rate(30);
    set_word(&mut m, 0xfc, bits(9.0));
    call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(0.5), bits(0.0)]);
    assert_eq!(effect(&m), (0x08, 0, 0.5, 0.0));
}

#[test]
fn a_shield_effect_of_nothing_clears_the_fields() {
    let mut m = at_rate(30);
    call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(0.5), bits(2.0)]);
    let marked = word(&m, 0x108) | 0x0700_0000;
    set_word(&mut m, 0x108, marked);
    for zeroes in [[0.0, 0.0], [-0.0, 0.0]] {
        call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(zeroes[0]), bits(zeroes[1])]);
        assert_eq!(effect(&m), (0x07, 0xff, 0.0, 0.0), "the active bit goes, the other flags stay");
    }
}

#[test]
fn a_shield_effect_with_one_zero_is_still_an_effect() {
    let mut m = at_rate(30);
    call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(0.0), bits(1.0)]);
    let (flags, ticks, _, step) = effect(&m);
    assert_eq!((flags, ticks, step), (0x08, 30, 0.0));
    let mut m = at_rate(30);
    call(&mut m, SHIELD_EFFECT, &[OBJECT, bits(f32::NAN), bits(0.0)]);
    assert_eq!(effect(&m).0, 0x08, "a NaN is not equal to 0");
}

#[test]
fn a_shield_effect_on_none_touches_nothing() {
    let mut m = at_rate(30);
    call(&mut m, SHIELD_EFFECT, &[NONE, bits(0.5), bits(2.0)]);
    assert!(m.body.is_empty());
}

const EYE_TRACKING: u32 = 0x002a_3ca0;

fn tracking(m: &Mock) -> bool {
    word(m, 0x134) & 0x100_0000 != 0
}

#[test]
fn eye_tracking_follows_the_byte_for_a_unit_with_both_eye_bones() {
    let mut m = Mock::default();
    set_word(&mut m, 0x134, 0x0000_0003);
    call(&mut m, EYE_TRACKING, &[OBJECT, 1]);
    assert_eq!(word(&m, 0x134), 0x0100_0003, "only the bit changes");
    call(&mut m, EYE_TRACKING, &[OBJECT, 0x0000_0100]);
    assert_eq!(word(&m, 0x134), 0x0000_0003, "the argument is its low byte");
}

#[test]
fn a_unit_missing_an_eye_bone_cannot_track() {
    for (at, value) in [(0x1f4, 0x00ff_0000), (0x1f4, 0xff00_0000)] {
        let mut m = Mock::default();
        set_word(&mut m, 0x1f4, value);
        set_word(&mut m, 0x134, 0x0100_0000);
        call(&mut m, EYE_TRACKING, &[OBJECT, 1]);
        assert!(!tracking(&m), "{at:#x}: {value:#x} clears it");
    }
    let mut m = Mock::default();
    set_word(&mut m, 0x1f4, 0x0001_0000);
    call(&mut m, EYE_TRACKING, &[OBJECT, 1]);
    assert!(tracking(&m), "a bone index below 0xff is a bone");
}

#[test]
fn bipeds_killed_reads_the_vehicle_count() {
    let mut m = Mock::default();
    set_word(&mut m, 0x3ac, 12);
    assert_eq!(call(&mut m, 0x002a_a4c0, &[OBJECT]), 12);
    assert_eq!(call(&mut m, 0x002a_a4c0, &[NONE]), 0);
}

#[test]
fn an_ai_is_never_attacking_by_this_call() {
    let mut m = Mock::default();
    for reference in [0, 0xc3e7_03e7, 0x8000_0001] {
        assert_eq!(call(&mut m, 0x002a_58a0, &[reference]), 0);
    }
    assert!(m.log.is_empty() && m.body.is_empty());
}

fn current() -> Mock {
    Mock { cs_current: true, ..Mock::default() }
}

fn stored(m: &Mock, at: u32) -> Option<&[u8]> {
    m.cs.get(&at).map(Vec::as_slice)
}

#[test]
fn crouching_over_a_time_stores_the_byte_and_the_rate() {
    let mut m = current();
    call(&mut m, 0x002a_7ee0, &[0xabcd_ef01, bits(2.0)]);
    assert_eq!(stored(&m, 0x5c), Some(&[1u8][..]));
    assert_eq!(stored(&m, 0x60), Some(&bits(0.5).to_le_bytes()[..]));
}

#[test]
fn crouching_over_no_time_stores_only_the_byte() {
    for seconds in [0.0, -1.0, 1.0e-4, f32::NAN] {
        let mut m = current();
        call(&mut m, 0x002a_7ee0, &[0, bits(seconds)]);
        assert_eq!(stored(&m, 0x5c), Some(&[0u8][..]), "{seconds}");
        assert_eq!(stored(&m, 0x60), None, "{seconds}: no rate");
    }
    let mut m = current();
    call(&mut m, 0x002a_7ee0, &[1, bits(1.0e-3)]);
    assert!(stored(&m, 0x60).is_some(), "above the floor");
}

#[test]
fn the_command_script_stores_skip_without_a_current_script() {
    let mut m = Mock::default();
    call(&mut m, 0x002a_7ee0, &[1, bits(2.0)]);
    call(&mut m, 0x002a_8830, &[0x1234]);
    assert!(m.cs.is_empty());
}

#[test]
fn a_style_stores_its_handle_and_marks_it_set() {
    let mut m = current();
    call(&mut m, 0x002a_8830, &[0xe123_0004]);
    assert_eq!(stored(&m, 0x88), Some(&0xe123_0004u32.to_le_bytes()[..]));
    assert_eq!(stored(&m, 0x86), Some(&[1u8][..]));
    assert_eq!(m.parks, 0);
}

#[test]
fn the_park_only_evaluator_stores_nothing_and_parks_with_or_without_a_script() {
    for mut m in [current(), Mock::default()] {
        assert_eq!(call(&mut m, 0x002a_7f60, &[]), 0);
        assert!(m.cs.is_empty());
        assert_eq!(m.parks, 1);
    }
}
