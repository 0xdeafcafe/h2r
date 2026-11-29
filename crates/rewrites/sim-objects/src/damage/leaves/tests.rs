//! The section kernels by hand. The differential against the lifted bodies
//! is `sim_bridge::sim_damage_leaves`'s.

use super::*;

const D: Descriptor = Descriptor { offset: 0x10, second: 0x20, size: 8 };

fn block(count: i32) -> impl FnOnce(u32) -> Header {
    move |at| {
        assert_eq!(at, 0x1000 + 0x10, "the block is the base plus the offset");
        Header { count, data: 0x5000 }
    }
}

#[test]
fn the_information_is_a_blocks_data_when_it_has_an_element() {
    let link = || 0x1234_0007;
    assert_eq!(info(NONE, || panic!("read"), |_| panic!("read")), 0);
    assert_eq!(info(1, || NONE, |_| panic!("read")), 0);
    assert_eq!(info(1, link, |l| {
        assert_eq!(l, 0x1234_0007);
        Header { count: 0, data: 9 }
    }), 0);
    assert_eq!(info(1, link, |_| Header { count: -3, data: 9 }), 0);
    assert_eq!(info(1, link, |_| Header { count: 1, data: 9 }), 9);
}

#[test]
fn a_block_element_is_data_plus_size_times_index() {
    assert_eq!(block_element(0, D, 0x1000, block(3)), 0x5000);
    assert_eq!(block_element(2, D, 0x1000, block(3)), 0x5010);
    assert_eq!(block_element(3, D, 0x1000, block(3)), 0);
    assert_eq!(block_element(-1, D, 0x1000, |_| panic!("read")), 0);
    assert_eq!(block_element(0, D, 0x1000, block(0)), 0);
    assert_eq!(block_element(i32::MAX, D, 0x1000, block(i32::MIN)), 0x5000u32.wrapping_add(8i32.wrapping_mul(i32::MAX) as u32));
    let none = Descriptor { offset: 0xffff, ..D };
    assert_eq!(block_element(0, none, 0x1000, |_| panic!("read")), 0);
    let none = Descriptor { second: 0xffff, ..D };
    assert_eq!(block_element(0, none, 0x1000, |_| panic!("read")), 0);
    // A negative offset reaches back from the base.
    let back = Descriptor { offset: 0xfff0, ..D };
    assert_eq!(block_element(0, back, 0x1000, |at| {
        assert_eq!(at, 0x1000 - 0x10);
        Header { count: 1, data: 7 }
    }), 7);
}

#[test]
fn a_section_is_forty_bytes_in_its_kinds_block() {
    let descriptor = |kind: u32| {
        assert_eq!(kind, 4);
        0x10
    };
    assert_eq!(section(2, 4, descriptor, 0x1000, block(3)), 0x5000 + 80);
    assert_eq!(section(3, 4, descriptor, 0x1000, block(3)), 0);
    assert_eq!(section(0xffff, 4, |_| panic!("read"), 0x1000, |_| panic!("read")), 0);
    assert_eq!(section(0xfffe, 4, descriptor, 0x1000, |_| panic!("read")), 0);
    assert_eq!(section(1, -1, |_| panic!("read"), 0x1000, |_| panic!("read")), 0);
    assert_eq!(section(1, 13, |_| panic!("read"), 0x1000, |_| panic!("read")), 0);
    assert_eq!(section(1, 4, |_| 0xffff, 0x1000, |_| panic!("read")), 0);
}

#[test]
fn a_kinds_liveness_follows_its_mask_and_kind_six() {
    let boom = || -> Option<(u32, i32)> { panic!("read") };
    for kind in [0u8, 1, 2, 3, 4, 7, 8, 11, 12] {
        assert_eq!(kind_live(0x1234_5600, kind, boom), 0x1234_5601, "kind {kind}");
    }
    for kind in [5u8, 9, 10, 13, 31] {
        assert_eq!(kind_live(0x1234_5601, kind, boom), 0x1234_5600, "kind {kind}");
    }
    // The shift takes the low five bits.
    assert_eq!(kind_live(0, 32, boom), 1);
    assert_eq!(kind_live(0, 38, || Some((0x7700, 1))), 0x7701);
    assert_eq!(kind_live(0x1234_5678, 6, || None), 0x1234_5600);
    assert_eq!(kind_live(0x1234_5678, 6, || Some((0x7700, 0))), 0x7700);
    assert_eq!(kind_live(0x1234_5678, 6, || Some((0x7700, -1))), 0x7700);
    assert_eq!(kind_live(0x1234_5678, 6, || Some((0x7700, 1))), 0x7701);
}

#[test]
fn a_class_is_zero_one_two_or_none() {
    assert_eq!(class(0, 0, 0, 0), 1);
    assert_eq!(class(0, 1, 0xffff, 0), 0);
    assert_eq!(class(0, 1, 5, 0), 0);
    assert_eq!(class(0, 1, 5, 5), 1);
    assert_eq!(class(0, 1, 5, 12), 0);
    assert_eq!(class(0, 1, 5, 6), 1);
    assert_eq!(class(0, 2, 5, 0), NONE);
    assert_eq!(class(0, -1, 5, 0), NONE);
    assert_eq!(class(1, 0, 0, 0), 0);
    assert_eq!(class(2, 0, 0, 0), 2);
    assert_eq!(class(3, 0, 0, 0), NONE);
    assert_eq!(class(-1, 0, 0, 0), NONE);
}

#[test]
fn a_record_is_ready_when_unset_and_live_or_not_class_one() {
    let boom = || -> bool { panic!("read") };
    let none = || -> u32 { panic!("read") };
    // A flag in bit 0 is never ready.
    assert_eq!(ready(1, 0xffff, || true, || 0), 0);
    assert_eq!(ready(0xff, 3, boom, none), 0);
    // A word `+2` counts as live and as not class one, unasked.
    assert_eq!(ready(0, 3, boom, none), 1);
    assert_eq!(ready(0xfe, 3, boom, none), 1);
    assert_eq!(ready(0, 0xffff, || true, || 1), 1);
    assert_eq!(ready(0, 0xffff, || false, || 0), 1);
    assert_eq!(ready(0, 0xffff, || false, || 2), 1);
    assert_eq!(ready(0, 0xffff, || false, || 1), 0);
}

#[test]
fn a_check_passes_by_flag_then_by_kind_two_or_word_or_ready() {
    let s = Section { byte_30: 0, word_26: 0, word_2c: 0x0123, word_2: 0xffff, global: 0x0123 };
    let boom = || -> u32 { panic!("read") };
    let at = |s: Section| move || s;
    // Neither the record's flag nor the stack's: the low byte clears.
    assert_eq!(check(0x1234_5678, 0x01, 0, at(s), boom), 0x1234_5600);
    assert_eq!(check(0x1234_5678, 0x01, 2, at(s), boom), 0x1234_5600);
    // Kind two tests a bit of the word `+26`.
    let two = Section { byte_30: 2, word_26: 0b1000, global: 3, ..s };
    assert_eq!(check(0x1234_5678, 0, 0, at(two), boom), 1);
    let two = Section { byte_30: 2, word_26: 0b0111, global: 3, ..s };
    assert_eq!(check(0x1234_5678, 0, 0, at(two), boom), 0);
    let two = Section { byte_30: 2, word_26: 0x0100, global: 0x0108, ..s };
    assert_eq!(check(0x1234_5678, 1, 1, at(two), boom), 0x0100 & !0xff | 1);
    // A word `+2` passes, over the word `+2c` in the low half.
    let set = Section { word_2: 4, word_2c: 0xabcd, ..s };
    assert_eq!(check(0x1234_5678, 0, 0, at(set), boom), 0x1234_ab01);
    // Else the ready test, or the word `+2c` being none or the global.
    assert_eq!(check(0x1234_5678, 0, 0, at(s), || 0), 1);
    let far = Section { word_2c: 0x0042, ..s };
    assert_eq!(check(0x1234_5678, 0, 0, at(far), || 0), 0);
    assert_eq!(check(0x1234_5678, 0, 0, at(far), || 1), 1);
    let none = Section { word_2c: 0xffff, ..s };
    assert_eq!(check(0x1234_5678, 0, 0, at(none), || 0), 1);
}

#[test]
fn any_set_finds_a_byte() {
    assert_eq!(any_set(0x1234_5678, 0, |_| panic!("read")), 0x1234_5600);
    assert_eq!(any_set(0x1234_5678, -2, |_| panic!("read")), 0x1234_5600);
    assert_eq!(any_set(0x1234_5678, 3, |i| (i == 2) as u8), 0x1234_5601);
    assert_eq!(any_set(0x1234_5678, 3, |_| 0), 0x1234_5600);
}
