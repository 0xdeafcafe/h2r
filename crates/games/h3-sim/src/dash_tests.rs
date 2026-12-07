//! The lunge and the dash speed it uses against hand-worked values of the routines
//! (docs/games/h3/notes/2026-12-06-h3-bipeds-stun-impulse-dash.md).
//! Synthetic numbers; no tag or map is read.

use crate::dash::*;
use crate::ground::Vec3;

fn near(a: f32, b: f32, eps: f32) {
    assert!((a - b).abs() <= eps, "{a} is not within {eps} of {b}");
}

fn near3(a: Vec3, b: Vec3, eps: f32) {
    for i in 0..3 {
        near(a[i], b[i], eps);
    }
}

#[test]
fn the_speed_cap_scales_a_longer_vector_to_the_cap() {
    // |(3, 4, 0)| is 5, over 1.5: the scale is 0.3.
    let mut v = [3.0, 4.0, 0.0];
    assert!(cap_speed(&mut v, 1.5));
    near3(v, [0.9, 1.2, 0.0], 1e-6);
    let mut v = [1.0, 0.0, 0.0];
    assert!(!cap_speed(&mut v, 1.5));
    assert_eq!(v, [1.0, 0.0, 0.0]);
    let mut v = [1.5, 0.0, 0.0];
    assert!(!cap_speed(&mut v, 1.5));
}

#[test]
fn the_dash_speed_follows_the_distance_up_to_twelve_ticks_of_travel() {
    let top = 12.0 / 30.0;
    // A near target: 1.5 times the distance, under the ceiling.
    near(speed(0.1, 1, false), 0.15, 1e-6);
    near(speed(0.2, 3, false), 0.3, 1e-6);
    // A far one is cut to the ceiling, 0.4.
    near(speed(2.0, 5, false), top, 1e-6);
    // No distance leaves the floor.
    near(speed(0.0, 1, false), 0.001, 1e-9);
    // A delay spreads the excess over it: distance 0.5, delay 2, unforced:
    // (0.5 - 0.1) * 2 / 1 is 0.8, above 0.75 and over the ceiling.
    near(speed(0.5, 2, false), top, 1e-6);
    // Forced, under 0.15 the delay adds nothing.
    near(speed(0.12, 4, true), 0.18, 1e-6);
}

#[test]
fn a_lunge_runs_at_the_dash_speed_toward_a_target_in_range() {
    // 2 away along x: the speed's ceiling, 0.4 a tick, is 12 a second.
    let v = lunge([2.0, 0.0, 0.5], [0.0, 0.0, -1.0], true, 0).unwrap();
    near3(v, [12.0, 0.0, -1.0], 1e-3);
    // Close in, the speed is 1.5 times the distance a tick.
    let v = lunge([0.0, 0.1, 0.0], [0.0; 3], true, 0).unwrap();
    near3(v, [0.0, 0.1 * 1.5 * 30.0, 0.0], 1e-3);
}

#[test]
fn a_lunge_needs_a_target_within_the_end_distance() {
    assert!(lunge([5.5, 0.0, 0.0], [0.0; 3], true, 0).is_none());
    assert!(lunge([4.9, 0.0, 0.0], [0.0; 3], true, 0).is_some());
    assert!(lunge([0.0, 0.0, 0.0], [0.0; 3], true, 0).is_none());
}

#[test]
fn the_disabled_flag_stops_a_plain_strike_but_not_a_lunge() {
    assert!(lunge([1.0, 0.0, 0.0], [0.0; 3], false, NON_LUNGE_DASH_DISABLED).is_none());
    assert!(lunge([1.0, 0.0, 0.0], [0.0; 3], false, 0).is_some());
    assert!(lunge([1.0, 0.0, 0.0], [0.0; 3], true, NON_LUNGE_DASH_DISABLED).is_some());
}
