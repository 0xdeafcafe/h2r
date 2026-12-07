//! The dash's ported pieces against hand-worked values of the routines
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

fn start_in() -> StartIn {
    StartIn {
        dashing: false,
        target: Some(5),
        me: 1,
        target_is_biped: true,
        forced: true,
        allowed: false,
        target_has_player: false,
        crouch_held: false,
        delay: 4,
        origin: [1.0, 2.0, 3.0],
        velocity: [3.0, 4.0, 0.0],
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
    // Equal to the cap is not over it.
    let mut v = [1.5, 0.0, 0.0];
    assert!(!cap_speed(&mut v, 1.5));
}

#[test]
fn a_start_keeps_the_flags_target_origin_and_the_capped_velocity() {
    let d = start(&start_in()).unwrap();
    assert!(d.forced && !d.target_player && d.not_crouched);
    assert_eq!((d.target, d.delay, d.origin), (5, 4, [1.0, 2.0, 3.0]));
    near3(d.velocity, [0.9, 1.2, 0.0], 1e-6);
    let d = start(&StartIn { forced: false, allowed: true, target_has_player: true, crouch_held: true, ..start_in() }).unwrap();
    assert!(!d.forced && d.target_player && !d.not_crouched);
}

#[test]
fn a_start_needs_a_target_biped_that_is_not_itself_and_a_forced_or_allowed_dash() {
    assert_eq!(start(&StartIn { dashing: true, ..start_in() }), None);
    assert_eq!(start(&StartIn { target: None, ..start_in() }), None);
    assert_eq!(start(&StartIn { target: Some(1), ..start_in() }), None);
    assert_eq!(start(&StartIn { target_is_biped: false, ..start_in() }), None);
    assert_eq!(start(&StartIn { forced: false, allowed: false, ..start_in() }), None);
    assert!(start(&StartIn { forced: false, allowed: true, ..start_in() }).is_some());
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
fn the_tick_budget_is_two_or_six_plus_the_travel_rounded_and_at_most_thirty() {
    assert_eq!(tick_budget(2.2, false), 4);
    assert_eq!(tick_budget(2.2, true), 8);
    assert_eq!(tick_budget(100.0, false), 30);
    // A negative travel truncates toward zero: 2 - 10 + 0.5 is -7.5.
    assert_eq!(tick_budget(-10.0, false), -7);
}

#[test]
fn the_delay_counts_down_and_becomes_minus_one_at_zero() {
    assert_eq!(count_delay(3), 2);
    assert_eq!(count_delay(1), -1);
    assert_eq!(count_delay(0), 0);
    assert_eq!(count_delay(-1), -1);
}

#[test]
fn the_dash_ends_by_distance_steering_arrival_plan_or_counter() {
    let p = Progress { distance: 1.0, steering: true, arrived: false, planned: 3, budget: 10, counter: 5 };
    assert!(!ended(&p));
    assert!(ended(&Progress { distance: 5.5, ..p }));
    assert!(!ended(&Progress { distance: 5.0, ..p }));
    assert!(ended(&Progress { steering: false, ..p }));
    assert!(ended(&Progress { arrived: true, ..p }));
    assert!(ended(&Progress { planned: 0, ..p }));
    // The budget 10 plus the grace 6 is 16: one short runs, 16 ends.
    assert!(!ended(&Progress { counter: 15, ..p }));
    assert!(ended(&Progress { counter: 16, ..p }));
}

#[test]
fn the_limit_cuts_to_the_start_speed_plus_slack() {
    // From rest: 2 along x is cut to 0.8, and 0.8 from the start is under the pull.
    let mut v = [2.0, 0.0, 0.0];
    assert!(limit([0.0; 3], &mut v));
    near3(v, [0.8, 0.0, 0.0], 1e-6);
    // Within the slack and the pull, nothing changes.
    let mut v = [0.5, 0.0, 0.0];
    assert!(!limit([0.0; 3], &mut v));
    assert_eq!(v, [0.5, 0.0, 0.0]);
}

#[test]
fn the_limit_pulls_a_velocity_pointing_away_from_the_start_back_toward_it() {
    // Start 3 along x, v -1 along x: 4 apart, direction +x. The excess is
    // 4 - 1.2; the part of v pointing away is 1, which is less: v + 1 is 0.
    let mut v = [-1.0, 0.0, 0.0];
    assert!(limit([3.0, 0.0, 0.0], &mut v));
    near3(v, [0.0, 0.0, 0.0], 1e-6);
    // A v toward the start has nothing pointing away: untouched.
    let mut v = [1.0, 0.0, 0.0];
    assert!(!limit([3.0, 0.0, 0.0], &mut v));
    assert_eq!(v, [1.0, 0.0, 0.0]);
}

#[test]
fn the_limit_holds_the_vertical_rise_to_three_tenths_over_the_start() {
    let mut v = [0.0, 0.0, 0.5];
    assert!(limit([0.0; 3], &mut v));
    near3(v, [0.0, 0.0, 0.3], 1e-6);
    // Over a start that is itself rising the allowance is relative.
    let mut v = [0.0, 0.0, 0.7];
    assert!(!limit([0.0, 0.0, 0.5], &mut v));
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
