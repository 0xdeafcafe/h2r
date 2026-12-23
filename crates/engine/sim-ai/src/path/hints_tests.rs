//! Unit tests of [`super`] (`path::hints`), on the path tests' guest ([`crate::path::test_guest`]).

use super::*;
use crate::path::block_on;
use crate::path::test_guest::{TABLE, World, cx, marker_answer, table, vec3_at, world};

/// A marker whose edge runs from `origin` along `axis` for `len`, its surface facing up.
fn edge(origin: [f32; 3], axis: [f32; 3], len: f32) -> Marker {
    let mut r = [0u32; 28];
    for i in 0..3 {
        r[0x60 / 4 + i] = origin[i].to_bits();
        r[0x54 / 4 + i] = axis[i].to_bits();
        r[0x3c / 4 + i] = fp::UP[i].to_bits();
    }
    r[0x6c / 4] = len.to_bits();
    r
}

/// A marker told apart by its first word.
fn tagged(v: u32) -> Marker {
    let mut r = [0u32; 28];
    r[0] = v;
    r
}

fn tags(markers: &[HintMarker]) -> Vec<u32> {
    markers.iter().map(|m| m.0[0]).collect()
}

#[test]
fn each_family_height_has_its_own_flag() {
    assert_eq!(HintFlags::bit(HintFamily::Vault, HintHeight::Step), 1);
    assert_eq!(HintFlags::bit(HintFamily::Vault, HintHeight::Crouch), 2);
    assert_eq!(HintFlags::bit(HintFamily::Mount, HintHeight::Step), 0x20);
    assert_eq!(HintFlags::bit(HintFamily::Mount, HintHeight::Stand), 0x80);
    assert_eq!(HintFlags::bit(HintFamily::Hoist, HintHeight::Crouch), 0x800);
    assert_eq!(HintFlags::bit(HintFamily::Hoist, HintHeight::Stand), 0x1000);
    assert!(HintFlags(0x40).allows(HintFamily::Mount, HintHeight::Crouch));
    assert!(!HintFlags(0x40).allows(HintFamily::Vault, HintHeight::Crouch));
    let names: Vec<u32> = HintFamily::Hoist.groups().iter().map(|g| g.name).collect();
    assert_eq!(names, vec![0x1100_052f, 0x1000_0530]);
}

#[test]
fn a_hoist_rise_must_lie_in_a_flagged_heights_band() {
    let mut w = world();
    table(&mut w, 6);
    // The hoist crouch band: [-1, 2] at +0xb0 + 8.
    w.guest.putf(TABLE + 0xb8, -1.0);
    w.guest.putf(TABLE + 0xbc, 2.0);
    let crouch = HintFlags(1 << 11);
    assert!(hoist_range_valid(&mut cx!(w), crouch, 1.0));
    assert!(!hoist_range_valid(&mut cx!(w), crouch, 4.0));
    // The ends are in; a height that is not flagged is not looked at.
    assert!(hoist_range_valid(&mut cx!(w), crouch, 2.0));
    assert!(hoist_range_valid(&mut cx!(w), crouch, -1.0));
    assert!(!hoist_range_valid(&mut cx!(w), HintFlags(0), 1.0));
    // The hoist step bit is never read: its band is not the crouch one.
    assert!(!hoist_range_valid(&mut cx!(w), HintFlags(1 << 10), 1.0));
    // No row: no band.
    table(&mut w, 0);
    assert!(!hoist_range_valid(&mut cx!(w), crouch, 1.0));
}

#[test]
fn a_vault_rise_reads_the_vault_bands() {
    let mut w = world();
    table(&mut w, 6);
    w.guest.putf(TABLE + 0xe0, 0.0);
    w.guest.putf(TABLE + 0xe4, 1.5);
    assert!(vault_range_valid(&mut cx!(w), HintFlags(1), 1.0));
    assert!(!vault_range_valid(&mut cx!(w), HintFlags(1), 3.0));
    // A NaN rise is in no band.
    assert!(!vault_range_valid(&mut cx!(w), HintFlags(1), f32::NAN));
    // The vault crouch band is the next eight bytes.
    w.guest.putf(TABLE + 0xe8, 2.0);
    w.guest.putf(TABLE + 0xec, 4.0);
    assert!(vault_range_valid(&mut cx!(w), HintFlags(2), 3.0));
    assert!(vault_range_valid(&mut cx!(w), HintFlags(3), 3.0));
}

#[test]
fn a_marker_faces_up_past_point_nine_five() {
    let mut m = edge([0.0; 3], [1.0, 0.0, 0.0], 1.0);
    assert!(HintMarker(m).faces_up());
    m[0x44 / 4] = 0.95f32.to_bits();
    assert!(!HintMarker(m).faces_up());
    m[0x44 / 4] = 0.0f32.to_bits();
    m[0x3c / 4] = 1.0f32.to_bits();
    assert!(!HintMarker(m).faces_up());
}

#[test]
fn the_closest_point_is_clamped_and_kept_a_step_from_the_ends() {
    let seg = HintMarker(edge([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 10.0));
    assert_eq!(seg.closest_point([4.0, 2.0, 0.0], 1.0), [4.0, 0.0, 0.0]);
    // Before the start: the step in; past the end: the step back.
    assert_eq!(seg.closest_point([-3.0, 2.0, 0.0], 1.0), [1.0, 0.0, 0.0]);
    assert_eq!(seg.closest_point([30.0, 2.0, 0.0], 1.0), [9.0, 0.0, 0.0]);
    // An edge no longer than two steps is only clamped.
    let short = HintMarker(edge([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 1.5));
    assert_eq!(short.closest_point([-3.0, 0.0, 0.0], 1.0), [0.0, 0.0, 0.0]);
    assert_eq!(short.closest_point([30.0, 0.0, 0.0], 1.0), [1.5, 0.0, 0.0]);
    // No length: the marker's own point.
    let none = HintMarker(edge([5.0, 6.0, 7.0], [1.0, 0.0, 0.0], 0.0));
    assert_eq!(none.closest_point([0.0, 0.0, 0.0], 1.0), [5.0, 6.0, 7.0]);
    assert_eq!(seg.along([4.0, 2.0, 0.0]), 4.0);
}

#[test]
fn the_second_group_fills_after_the_first_for_the_room_left() {
    let mut w = world();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![tagged(1), tagged(2)]), (0x1100_0527, vec![tagged(3), tagged(4), tagged(5)])]);
    let out = block_on(gather(&mut cx!(w), 9, HintFamily::Vault, HintFlags(3), 4));
    assert_eq!(tags(&out), vec![1, 2, 3, 4]);
    let second = &w.guest.calls[1].1;
    assert_eq!((second.stack[0], second.stack[1], second.stack[2]), (9, 0x1100_0527, 2));
}

#[test]
fn a_full_first_group_skips_the_second_and_a_clear_flag_asks_nothing() {
    let mut w = world();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![tagged(1), tagged(2)]), (0x1100_0527, vec![tagged(3)])]);
    assert_eq!(block_on(gather(&mut cx!(w), 9, HintFamily::Vault, HintFlags(3), 2)).len(), 2);
    assert_eq!(w.guest.calls.len(), 1);
    let mut w = world();
    assert!(block_on(gather(&mut cx!(w), 9, HintFamily::Vault, HintFlags(0), 2)).is_empty());
    assert!(w.guest.calls.is_empty());
    // The second group alone starts at the first marker.
    w.guest.answer = marker_answer(vec![(0x1100_0527, vec![tagged(3)])]);
    assert_eq!(tags(&block_on(gather(&mut cx!(w), 9, HintFamily::Vault, HintFlags(2), 2))), vec![3]);
}

#[test]
fn the_mount_and_hoist_families_walk_their_groups_in_order() {
    let mut w = world();
    w.guest.answer = marker_answer(vec![
        (0x0f00_052a, vec![tagged(1)]),
        (0x1100_052b, vec![tagged(2)]),
        (0x1000_052c, vec![tagged(3)]),
    ]);
    assert_eq!(tags(&block_on(gather(&mut cx!(w), 5, HintFamily::Mount, HintFlags(0xe0), 8))), vec![1, 2, 3]);
    let mut w = world();
    w.guest.answer = marker_answer(vec![(0x1100_052f, vec![tagged(7)]), (0x1000_0530, vec![tagged(8)])]);
    assert_eq!(tags(&block_on(gather(&mut cx!(w), 5, HintFamily::Hoist, HintFlags(0x1800), 8))), vec![7, 8]);
}

const ACTORS: u32 = 0x0001_0000;
const BLOCK: u32 = 0x0003_1000;

/// Actor 0 at `pos`, its character one tag whose movement block (at [`BLOCK`]) holds `flags` at `+0x1c`.
fn actor(w: &mut World, pos: [f32; 3], flags: u16) {
    w.guest.put(0x004f_55f0, 0x100);
    w.guest.put(0x100 + 0x44, ACTORS);
    w.guest.put(ACTORS + 0x54, 1);
    w.guest.put(ACTORS + 0x18, 0x77);
    vec3_at(w, ACTORS + 0x238, pos);
    w.guest.put(0x004e_3b44, 0x2_0000);
    w.guest.put(0x2_0000 + 16 + 8, 0x3_0000);
    w.guest.put(0x3_0000 + 0x5c, 1);
    w.guest.put(0x3_0000 + 0x60, BLOCK);
    w.guest.put16(BLOCK + 0x1c, flags);
}

#[test]
fn an_actor_with_no_movement_block_picks_nothing_and_asks_nothing() {
    let mut w = world();
    actor(&mut w, [0.0; 3], 1);
    w.guest.put(0x3_0000 + 0x5c, 0);
    w.guest.put(0x3_0000 + 8, u32::MAX);
    assert!(block_on(find_vault_marker(&mut cx!(w), 0, 9, 1.0)).is_none());
    assert!(block_on(find_mount_marker(&mut cx!(w), 0, 9, 1.0)).is_none());
    assert!(block_on(find_hoist_marker(&mut cx!(w), 0, 9, 1.0)).is_none());
    assert!(w.guest.calls.is_empty());
}

#[test]
fn the_mount_picker_takes_the_nearest_edge_start_that_faces_up() {
    let mut w = world();
    actor(&mut w, [0.0; 3], 0x20);
    let far = edge([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 4.0);
    let near = edge([3.0, 0.0, 0.0], [0.0, 1.0, 0.0], 4.0);
    let mut down = edge([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 4.0);
    down[0x3c / 4 + 2] = (-1.0f32).to_bits();
    w.guest.answer = marker_answer(vec![(0x0f00_052a, vec![far, down, near])]);
    let pick = block_on(find_mount_marker(&mut cx!(w), 0, 9, 1.0)).expect("a mount marker");
    assert_eq!(pick.marker, HintMarker(near));
    // The point a step along from the start, the edge's own x.
    assert_eq!(pick.point, [3.0, 1.0, 0.0]);
    // The unit's markers are asked for, the room whole.
    let asked = &w.guest.calls[0].1;
    assert_eq!((asked.stack[0], asked.stack[1], asked.stack[2]), (9, 0x0f00_052a, MARKER_ROOM));
}

#[test]
fn the_hoist_picker_takes_the_nearest_whole_edge() {
    let mut w = world();
    actor(&mut w, [4.0, 0.0, 0.0], 0x800);
    let along = edge([0.0, 5.0, 0.0], [1.0, 0.0, 0.0], 10.0);
    let point = edge([4.0, 3.0, 0.0], [1.0, 0.0, 0.0], 0.0);
    w.guest.answer = marker_answer(vec![(0x1100_052f, vec![along, point])]);
    let pick = block_on(find_hoist_marker(&mut cx!(w), 0, 9, 1.0)).expect("a hoist marker");
    assert_eq!(pick.marker, HintMarker(point));
    // The edge alone: 5 away, its nearest point straight across.
    w.guest.answer = marker_answer(vec![(0x1100_052f, vec![along])]);
    let pick = block_on(find_hoist_marker(&mut cx!(w), 0, 9, 1.0)).expect("a hoist marker");
    assert_eq!(pick.marker, HintMarker(along));
    assert_eq!(pick.point, [4.0, 5.0, 0.0]);
}

#[test]
fn the_vault_picker_weighs_the_distance_and_hands_back_the_point() {
    let mut w = world();
    actor(&mut w, [4.0, 2.0, 0.0], 1);
    let mut one = edge([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 10.0);
    one[0x50 / 4] = 1.0f32.to_bits();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![one])]);
    let pick = block_on(find_vault_marker(&mut cx!(w), 0, 9, 1.0)).expect("a vault marker");
    assert_eq!(pick.marker.length(), 10.0);
    assert_eq!(pick.point, [4.0, 0.0, 0.0]);
    // A marker facing down is not a candidate.
    let mut down = one;
    down[0x3c / 4 + 2] = (-1.0f32).to_bits();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![down])]);
    assert!(block_on(find_vault_marker(&mut cx!(w), 0, 9, 1.0)).is_none());
}

#[test]
fn the_vault_picker_prefers_a_marker_faced_head_on() {
    let mut w = world();
    actor(&mut w, [0.0, 0.0, 0.0], 1);
    // Both 2 away; the second faces along the offset, so its weight is 3 / 3 against the first's 3 / 1.
    let side = edge([2.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0);
    let mut faced = edge([0.0, 2.0, 0.0], [1.0, 0.0, 0.0], 0.0);
    faced[0x4c / 4] = 1.0f32.to_bits();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![side, faced])]);
    let pick = block_on(find_vault_marker(&mut cx!(w), 0, 9, 1.0)).expect("a vault marker");
    assert_eq!(pick.marker, HintMarker(faced));
    assert_eq!(pick.point, [0.0, 2.0, 0.0]);
}
