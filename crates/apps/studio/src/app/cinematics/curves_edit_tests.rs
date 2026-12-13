//! Key and block edits over invented channels.
use super::*;

fn k(tick: u32, value: f32) -> Key {
    Key { tick, value, interp: Interp::Linear }
}

fn picked(t: &[u32]) -> BTreeSet<u32> {
    t.iter().copied().collect()
}

fn ticks(keys: &[Key]) -> Vec<u32> {
    keys.iter().map(|k| k.tick).collect()
}

#[test]
fn a_drag_moves_the_picked_keys_inside_the_recording_and_the_range() {
    let keys = [k(0, 0.0), k(10, 0.5), k(20, 1.0)];
    let out = move_keys("throttle_x", &keys, &picked(&[10, 20]), 5, 0.4, 30);
    assert_eq!(ticks(&out), [0, 15, 25]);
    assert!((out[1].value - 0.9).abs() < 1e-6);
    assert_eq!(out[2].value, 1.0, "held to the range");
    // The group stops at the end together: 20 can go to 29, so 10 to 19.
    let out = move_keys("throttle_x", &keys, &picked(&[10, 20]), 50, 0.0, 30);
    assert_eq!(ticks(&out), [0, 19, 29]);
    let out = move_keys("throttle_x", &keys, &picked(&[10, 20]), -50, 0.0, 30);
    assert_eq!(ticks(&out), [0, 10], "the moved key wins tick 0");
}

#[test]
fn a_moved_key_wins_the_tick_it_lands_on() {
    let keys = [k(0, 0.0), k(10, 0.5), k(12, 0.9)];
    let out = move_keys("throttle_y", &keys, &picked(&[10]), 2, 0.0, 30);
    assert_eq!(out.iter().map(|k| (k.tick, k.value)).collect::<Vec<_>>(), [(0, 0.0), (12, 0.5)]);
}

#[test]
fn add_delete_and_interpolation() {
    let keys = [k(0, 0.0), k(10, 1.0)];
    let out = add_key("facing_yaw", &keys, 5, 400.0, 30);
    assert_eq!((out[1].tick, out[1].value), (5, 180.0));
    assert_eq!(add_key("weapon", &keys, 99, 1.4, 30)[2].tick, 29);
    assert_eq!(add_key("weapon", &keys, 3, 1.4, 30)[1].value, 1.0);
    assert_eq!(delete_keys(&out, &picked(&[5])).len(), 2);
    assert_eq!(delete_keys(&keys, &picked(&[0, 10])).len(), 1, "a channel keeps a key");
    let s = set_interp(&keys, &picked(&[10]), Interp::Smooth);
    assert_eq!((s[0].interp, s[1].interp), (Interp::Linear, Interp::Smooth));
}

#[test]
fn a_box_picks_the_keys_inside() {
    let keys = [k(0, 0.0), k(10, 0.5), k(20, 1.0)];
    assert_eq!(in_box(&keys, (5.0, 25.0), (0.9, 0.2)), picked(&[10]));
    assert_eq!(in_box(&keys, (5.0, 25.0), (1.1, 0.2)), picked(&[10, 20]));
    assert_eq!(in_box(&keys, (30.0, 40.0), (0.0, 1.0)), picked(&[]));
}

#[test]
fn a_flag_is_its_blocks_and_back() {
    let keys = from_spans(&[(50, 80), (70, 90), (10, 20)], 120);
    let got: Vec<_> = keys.iter().map(|k| (k.tick, k.value)).collect();
    assert_eq!(got, [(10, 1.0), (20, 0.0), (50, 1.0), (90, 0.0)]);
    assert_eq!(spans(&keys, 120), [(10, 20), (50, 90)]);
    // A block to the end has no off key and reads back to the end.
    let keys = from_spans(&[(100, 200)], 120);
    assert_eq!(keys.len(), 1);
    assert_eq!(spans(&keys, 120), [(100, 120)]);
    assert!(from_spans(&[(5, 5)], 120).is_empty());
}

#[test]
fn a_block_drag_moves_or_resizes_inside_the_recording() {
    assert_eq!(drag_span((50, 80), 0, 10, 120), (60, 90));
    assert_eq!(drag_span((50, 80), 0, 100, 120), (90, 120));
    assert_eq!(drag_span((50, 80), 0, -100, 120), (0, 30));
    assert_eq!(drag_span((50, 80), -1, 100, 120), (79, 80), "a tick at least");
    assert_eq!(drag_span((50, 80), 1, -100, 120), (50, 51));
    assert_eq!(drag_span((50, 80), 1, 100, 120), (50, 120));
}

/// A nudge that the recording's end cuts names the keys that really moved:
/// in ten ticks, [5, 9] by +1 moves neither, and the pick stays [5, 9].
#[test]
fn a_clamped_nudge_names_the_keys_that_moved_and_none_else() {
    let keys = [k(0, 0.0), k(5, 0.5), k(6, 0.7), k(9, 1.0)];
    let group = picked(&[5, 9]);
    let out = move_keys("throttle_x", &keys, &group, 1, 0.0, 10);
    assert_eq!(ticks(&out), [0, 5, 6, 9], "neither moved");
    assert_eq!(moved_ticks(&keys, &group, 1, 10), group, "the pick stays where the keys are");
    // Fits: the whole group moves, and so does the pick.
    let group = picked(&[5, 6]);
    assert_eq!(ticks(&move_keys("throttle_x", &keys, &group, 2, 0.0, 10)), [0, 7, 8, 9]);
    assert_eq!(moved_ticks(&keys, &group, 2, 10), picked(&[7, 8]));
    // Cut at the start together, and a key that is not there is not named.
    assert_eq!(moved_ticks(&keys, &picked(&[5, 6, 77]), -50, 10), picked(&[0, 1]));
    // A collision: the moved key wins the tick, the pick names it.
    let out = move_keys("throttle_x", &keys, &picked(&[5]), 1, 0.0, 10);
    assert_eq!(out.iter().map(|k| (k.tick, k.value)).collect::<Vec<_>>(), [(0, 0.0), (6, 0.5), (9, 1.0)]);
    assert_eq!(moved_ticks(&keys, &picked(&[5]), 1, 10), picked(&[6]));
}

#[test]
fn a_value_nudge_follows_the_channel_and_only_curves_interpolate() {
    assert_eq!(value_step("throttle_x"), 0.1);
    assert_eq!(value_step("facing_yaw"), 1.0);
    assert_eq!(value_step("weapon"), 1.0);
    assert!(interpolates("throttle_x"));
    assert!(!interpolates("weapon"));
    assert!(!interpolates(&hs::recording_curves::flag_name(3)));
}
