//! The leaf kernels by hand: the registers retail leaves, one case at a
//! time. The differential against the lifted bodies is
//! `sim_bridge::sim_weapon_leaves`'s.

use super::*;

#[test]
fn a_flag_keeps_the_shifted_word_above_its_low_byte() {
    // `shr eax, 3; and al, 1`.
    assert_eq!(flag(0x1234_5678, 3), (0x1234_5678 >> 3 & !0xff) | ((0x1234_5678 >> 3) & 1));
    assert_eq!(flag(0b1000, 3), 1);
    assert_eq!(flag(0, 28), 0);
    assert_eq!(flag(0xf000_0000, 28) & 0xff, 1);
}

#[test]
fn a_none_weapon_leaves_the_callers_register_but_its_low_byte() {
    assert_eq!(flag_unless_none(NONE, 0xaabb_ccdd, 18, || panic!("read")), 0xaabb_cc00);
    assert_eq!(byte_flag(NONE, 0xaabb_ccdd, || panic!("read")), 0xaabb_cc00);
    assert_eq!(flag_or_state(NONE, 0xaabb_ccdd, || panic!("read")), 0xaabb_cc00);
    assert_eq!(flag_in_mode(NONE, 0xaabb_ccdd, || panic!("read"), 20, || panic!("read")), Mode::Done(0xaabb_cc00));
}

#[test]
fn the_byte_flag_is_over_the_definitions_address() {
    assert_eq!(byte_flag(1, 0, || (0x0123_4567, 0xff)), 0x0123_4501);
    assert_eq!(byte_flag(1, 0, || (0x0123_4567, 0xfe)), 0x0123_4500);
}

#[test]
fn the_word_is_over_the_definitions_high_half() {
    assert_eq!(definition_word(0x1234_5678, 0xabcd), 0x1234_abcd);
    assert_eq!(word_positive(0x1234_5678, 1), 0x1234_5601);
    assert_eq!(word_positive(0x1234_5678, 0), 0x1234_5600);
    assert_eq!(word_positive(0x1234_5678, -1), 0x1234_5600);
}

#[test]
fn the_state_between_five_and_ten_answers_one() {
    for (state, bit, want) in [(4, 0, 0), (4, 1, 1), (5, 0, 1), (10, 0, 1), (11, 0, 0), (11, 1, 1), (-1, 0, 0)] {
        let flags = bit << 6;
        let v = flags >> 6;
        let got = flag_or_state(1, 0, || (flags, state));
        assert_eq!(got, (v & !0xff) | want, "state {state} bit {bit}");
    }
}

#[test]
fn mode_two_asks_the_game_and_zero_wins() {
    let flags = 1 << 20;
    assert_eq!(flag_in_mode(1, 0, || flags, 20, || 2), Mode::Ask { bit: 1 });
    assert_eq!(flag_in_mode(1, 0, || flags, 20, || 0x0000_0302), Mode::Done(0x0000_0301 & !0xff | 1));
    assert_eq!(flag_in_mode(1, 0, || flags, 20, || 3), Mode::Done(3 & !0xff | 1));
    assert_eq!(mode_answer(0x0102_0300, 1), 0x0102_0300);
    assert_eq!(mode_answer(0x0102_0301, 0), 0x0102_0300);
    assert_eq!(mode_answer(0x0102_0301, 1), 0x0102_0301);
}

#[test]
fn either_bit_is_one() {
    assert_eq!(either_flag(0) & 0xff, 0);
    assert_eq!(either_flag(1 << 22), (1 << 22 & !0xff) | 1);
    assert_eq!(either_flag(1 << 23), (1 << 23 >> 0x17 & !0xff) | 1);
    assert_eq!(either_flag(1 << 24), 1 << 24 >> 0x17 & !0xff);
}

#[test]
fn idle_wants_all_three_empty() {
    assert_eq!(idle(0, 0, 0), 1);
    assert_eq!(idle(1, 0, 0), 0);
    assert_eq!(idle(0, 1, 0), 0);
    assert_eq!(idle(0, 0, 1), 0);
}

#[test]
fn the_trigger_state_address_sign_extends_the_index() {
    assert_eq!(trigger_state_at(0x1000, 2), 0x1000 + 0x20 + 0x224);
    assert_eq!(trigger_state_at(0x1000, 0xffff), 0x1000 - 0x10 + 0x224);
    assert_eq!(trigger_state_at(0x1000, 0x1_0001), 0x1000 + 0x10 + 0x224);
    assert_eq!(trigger_is_two(2), 1);
    assert_eq!(trigger_is_two(3), 0);
}

#[test]
fn ready_reads_lazily_and_a_hot_weapon_is_not_ready() {
    let boom = || -> i32 { panic!("read") };
    let none = || -> i16 { panic!("read") };
    assert_eq!(ready(0x1234_0107, 1.0, 1.0, boom, none, none, none), 0x1000);
    assert_eq!(ready(0x1234_0107, 2.0, 1.0, boom, none, none, none), 0x1000);
    assert_eq!(ready(0x1234_0107, 0.5, 1.0, || 0, none, none, none), 0x1001);
    assert_eq!(ready(0x1234_0107, 0.5, 1.0, || 1, || 0, none, none), 0x1001);
    assert_eq!(ready(0x1234_0107, 0.5, 1.0, || 1, || 4, || 1, none), 0x1001);
    assert_eq!(ready(0x1234_0107, 0.5, 1.0, || 1, || 4, || 0, || 1), 0x1001);
    assert_eq!(ready(0x1234_0107, 0.5, 1.0, || 1, || 4, || 0, || 0), 0x1000);
    // Unordered compares as "below": not hot.
    assert_eq!(ready(0x1234_0107, f32::NAN, 1.0, || 0, none, none, none), 0x1001);
}

#[test]
fn the_holder_is_the_parent_when_one_of_three_holds() {
    let (o, p) = (0xe200_0001, 0xe100_0002);
    assert_eq!(holder(o, 0x10, 0, 5, p), p);
    assert_eq!(holder(o, 0, 1, 5, p), p);
    assert_eq!(holder(o, 0, 0, NONE, p), p);
    assert_eq!(holder(o, 0, 0, 5, p), o);
    assert_eq!(holder(o, 0x10, 0, 5, NONE), o);
}

#[test]
fn the_slot_is_the_first_that_holds_the_weapon() {
    let slots = [9, 7, 7, 3];
    assert_eq!(slot_of(7, 1, 5, |i| slots[i as usize]), 1);
    assert_eq!(slot_of(3, 1, 5, |i| slots[i as usize]), 3);
    assert_eq!(slot_of(8, 1, 5, |i| slots[i as usize]), NONE);
    assert_eq!(slot_of(7, 0, 5, |_| panic!("read")), NONE);
    assert_eq!(slot_of(7, 1, NONE, |_| panic!("read")), NONE);
}

#[test]
fn a_barrel_without_an_effect_has_the_default() {
    assert_eq!(barrel_effect(-1, 2, || panic!("read")), 0);
    assert_eq!(barrel_effect(2, 2, || panic!("read")), 0);
    assert_eq!(barrel_effect(0, 0, || panic!("read")), 0x0f00_00db);
    assert_eq!(barrel_effect(1, 1, || panic!("read")), 0x1100_00dc);
    assert_eq!(barrel_effect(0, 2, || 0), 0x0f00_00db);
    assert_eq!(barrel_effect(1, 2, || NONE), 0x1100_00dc);
    assert_eq!(barrel_effect(1, 2, || 0x1234_5678), 0x1234_5678);
}

#[test]
fn the_game_state_test_reads_the_word_by_mode() {
    // Modes 1 and 9: bit 4 clear, over the word shifted by 4.
    assert_eq!(game_state_test(0xaabb_ccdd, 1, || 0x0000_0010), 0x0000_0000);
    assert_eq!(game_state_test(0xaabb_ccdd, 9, || 0x0000_0000), 0x0000_0001);
    assert_eq!(game_state_test(0xaabb_ccdd, 1, || 0x1234_5670), 0x0123_4500);
    // Mode 3: the byte's bit 0 clear, over the caller's `eax`.
    assert_eq!(game_state_test(0xaabb_ccdd, 3, || 0x1), 0xaabb_cc00);
    assert_eq!(game_state_test(0xaabb_ccdd, 3, || 0x2), 0xaabb_cc01);
    // Any other mode: 0 over the caller's `eax`, the word unread.
    assert_eq!(game_state_test(0xaabb_ccdd, 2, || panic!("read")), 0xaabb_cc00);
    assert_eq!(game_state_test(0xaabb_ccdd, 0, || panic!("read")), 0xaabb_cc00);
}
