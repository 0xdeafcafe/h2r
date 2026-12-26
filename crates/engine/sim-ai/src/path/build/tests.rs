//! Unit tests of [`super`] (`path::build`), on the path tests' guest ([`crate::path::test_guest`]). The hints'
//! tests are [`crate::path::hints`]'s.

use super::*;
use crate::entry::{Args, Ret};
use crate::path::block_on;
use crate::path::test_guest::{TABLE, TABLE_AT, World, cx, table, vec3_at, world};

#[test]
fn the_kinds_limit_comes_from_the_table() {
    let mut w = world();
    table(&mut w, 6);
    w.guest.putf(TABLE + 0x80 + 8, 7.5);
    assert_eq!(ai_hint_get_jump_velocity(&mut cx!(w), 2), 7.5);
    assert_eq!(ai_hint_get_jump_velocity(&mut cx!(w), 6), 0.0);
    assert_eq!(ai_hint_get_jump_velocity(&mut cx!(w), -1), 0.0);
    table(&mut w, 0);
    assert_eq!(ai_hint_get_jump_velocity(&mut cx!(w), 2), 0.0);
    w.guest.put(TABLE_AT, 0);
    assert_eq!(ai_hint_get_jump_velocity(&mut cx!(w), 2), 0.0);
}

#[test]
fn a_set_holds_a_key_when_the_entrys_bit_is_set() {
    let mut w = world();
    let set = 0x8000;
    w.guest.put16(set, 0b100);
    w.guest.put16(set + 2, 3);
    for i in 0..3u32 {
        w.guest.put16(set + 8 * i + 4, 0xffff);
        w.guest.put(set + 8 * i + 8, 90 + i);
    }
    assert!(path_error_info_contains_link(&mut cx!(w), set, 92));
    assert!(!path_error_info_contains_link(&mut cx!(w), set, 91));
    assert!(!path_error_info_contains_link(&mut cx!(w), set, 77));
    // An entry whose word is not 0xffff does not count.
    w.guest.put16(set + 8 * 2 + 4, 3);
    assert!(!path_error_info_contains_link(&mut cx!(w), set, 92));
    w.guest.put16(set + 2, 0);
    assert!(!path_error_info_contains_link(&mut cx!(w), set, 90));
}

#[test]
fn a_leg_takes_its_fields() {
    let mut w = world();
    for i in 0..4 {
        w.guest.put(0x9000 + 4 * i, 0x100 + i);
    }
    path_input_set_start(&mut cx!(w), 0x9000, 0xa000, 0x55);
    assert_eq!(w.guest.byte(0xa010), 1);
    assert_eq!(w.guest.word(0xa014 + 12), 0x103);
    assert_eq!(w.guest.word(0xa024), 0x55);
    path_input_set_attractor(&mut cx!(w), 0xb000, 0x9000, 2.5, 7, 3.5, 9);
    assert_eq!(w.guest.byte(0xb028), 1);
    assert_eq!(w.guest.word(0xb02c + 8), 0x102);
    assert_eq!(w.guest.word(0xb03c), 2.5f32.to_bits());
    assert_eq!(w.guest.word(0xb038), 7);
    assert_eq!(w.guest.word(0xb040), 3.5f32.to_bits());
    assert_eq!(w.guest.byte(0xb044), 9);
}

#[test]
fn the_reach_test_asks_each_pair_and_stops_at_the_first_no() {
    let mut w = world();
    vec3_at(&mut w, 0x4000, [0.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4100, [1.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4200, [0.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4300, [1.0, 0.0, 0.0]);
    w.guest.answer = Box::new(|addr: u32, _: &mut Args| if addr == 0xfa1a0 { Ret::al(true) } else { Ret::none() });
    assert!(block_on(ai_hint_test_jump(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 1);
    assert!(block_on(ai_hint_test_jump(&mut cx!(w), 1, 0x4000, 0x4200, 0x4100, 0x4300)));
    assert_eq!(w.guest.calls.len(), 3);
    // The second pair's call has its own order: the stack-1 point first.
    let last = &w.guest.calls[2].1;
    assert_eq!(last.mem[0].as_ref().map(|m| m.words[0]), Some(1.0f32.to_bits()));
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(!block_on(ai_hint_test_jump(&mut cx!(w), 1, 0x4000, 0x4200, 0x4100, 0x4300)));
    assert_eq!(w.guest.calls.len(), 4);
}

#[test]
fn a_rise_the_kinds_band_does_not_cover_is_a_no() {
    let mut w = world();
    table(&mut w, 6);
    vec3_at(&mut w, 0x4000, [0.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4100, [1.0, 0.0, 2.0]);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(true));
    // The band of kind 1 is zero: the test goes on.
    assert!(block_on(ai_hint_test_jump(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 1);
    // A band of 5 over a rise of 2 is above it: on.
    w.guest.putf(TABLE + 0x98 + 4, 5.0);
    assert!(block_on(ai_hint_test_jump(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 2);
    // A band of 1 under the rise: no, and nothing asked.
    w.guest.putf(TABLE + 0x98 + 4, 1.0);
    assert!(!block_on(ai_hint_test_jump(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 2);
}

/// The path state at `0x4_0000` with two records in a list and a point in sector 7.
fn walk(w: &mut World) {
    let state = 0x4_0000;
    let point = 0x5_0000;
    w.guest.put(state + 0x8c, 0xaaaa);
    for i in 0..4 {
        w.guest.put(state + 0x14 + 4 * i, 0x1000 + i);
    }
    let first = state + 0xb0;
    let second = first + 0x44;
    // The first record is the state's at sector 3: the hash slot of 3 (its low nine bits times 8) names it.
    w.guest.put(first + 8, 3);
    w.guest.put16(state + 0x120b6 + 2 * (3 << 3), 0);
    w.guest.put16(first + 2, 1);
    w.guest.put16(second + 2, 0xffff);
    w.guest.put(second + 8, 0x7a7a);
    for i in 0..4 {
        w.guest.put(first + 0x18 + 4 * i, 0x2000 + i);
        w.guest.put(second + 0x18 + 4 * i, 0x3000 + i);
    }
    // The second record's point is in sector 7: its sector word `+0x24` is the point's `+0xc`.
    w.guest.put16(second + 0x24, 7);
    w.guest.put16(point + 0xc, 7);
}

#[test]
fn a_walk_that_reaches_the_end_leaves_the_start() {
    let mut w = world();
    walk(&mut w);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(block_on(path_state_approach_point(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
    assert_eq!(w.guest.byte(0x6_0000), 1);
    assert_eq!(w.guest.word(0x6_0100), 0x1000);
    assert_eq!(w.guest.word(0x6_010c), 0x1003);
    // The record is found by the port (`272700`); the trace is the one guest call.
    assert_eq!(w.guest.calls.len(), 1);
    let trace = &w.guest.calls[0].1;
    assert_eq!(trace.regs[0], 0x5_0000);
    assert_eq!(trace.regs[1], 0x4_0000 + 0xb0 + 0x44 + 0x18);
    assert_eq!(&trace.stack[..4], &[0xaaaa, 3, 0x7a7a, 0]);
}

#[test]
fn a_walk_stopped_by_the_trace_leaves_the_last_record_walked_to() {
    let mut w = world();
    walk(&mut w);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(true));
    assert!(block_on(path_state_approach_point(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
    assert_eq!(w.guest.byte(0x6_0000), 0);
    assert_eq!(w.guest.word(0x6_0100), 0x2000);
    // A point in another sector stops at the first record too, with no trace.
    let mut w = world();
    walk(&mut w);
    w.guest.put16(0x5_0000 + 0xc, 8);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(block_on(path_state_approach_point(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
    assert_eq!(w.guest.byte(0x6_0000), 0);
    assert!(w.guest.calls.is_empty());
}

#[test]
fn a_state_with_no_record_for_the_sector_is_a_no() {
    let mut w = world();
    walk(&mut w);
    w.guest.put16(0x4_0000 + 0x120b6 + 2 * (3 << 3), 0xffff);
    assert!(!block_on(path_state_approach_point(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
}

#[test]
fn the_frame_composes_the_node_with_the_look_and_writes_the_matrix_out() {
    let mut w = world();
    w.guest.put(0x0046_87b0, 0x7_0000);
    vec3_at(&mut w, 0xe000, [0.0, 1.0, 0.0]);
    vec3_at(&mut w, 0xe100, [5.0, 6.0, 7.0]);
    w.guest.answer = Box::new(|addr: u32, args: &mut Args| match addr {
        0x10f9b0 => {
            args.mem[0].as_mut().expect("the node block").words[0] = 11;
            Ret::al(true)
        }
        0x1420f0 => {
            args.mem[1].as_mut().expect("the look block").words[0] = 22;
            Ret::none()
        }
        0x142a60 => {
            let look = args.mem[0].as_ref().expect("the first matrix").words[0];
            let node = args.mem[1].as_ref().expect("the second matrix").words[0];
            args.mem[2].as_mut().expect("the out block").words[0] = look * 100 + node;
            Ret::none()
        }
        _ => Ret::none(),
    });
    assert!(block_on(ai_hint_find_root_entry_matrix(&mut cx!(w), 1, 2, 0xe100, 0x77, 0xe000, 0xf000)));
    assert_eq!(w.guest.word(0xf000), 22 * 100 + 11);
    // The point and the origin reach `1420f0` as blocks: the point in `ecx`, the origin in `esi`.
    let look = &w.guest.calls[1].1;
    assert_eq!(look.regs[0], 0x7_0000);
    assert_eq!(look.mem[0].as_ref().map(|m| m.words[1]), Some(1.0f32.to_bits()));
    assert_eq!(look.mem[2].as_ref().map(|m| m.words[2]), Some(7.0f32.to_bits()));
    // No frame for the node: nothing is written.
    let mut w = world();
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(!block_on(ai_hint_find_root_entry_matrix(&mut cx!(w), 1, 2, 0xe100, 0x77, 0xe000, 0xf000)));
    assert_eq!(w.guest.word(0xf000), 0);
}
