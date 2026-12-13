//! The airborne mode, jump, landing and dead counters against hand-worked
//! values of the formulas in docs/games/h3/notes/2026-12-06-h3-bipeds-air-and-dead.md.
//! Synthetic numbers; no tag or map is read.

use sim_objects::steps::Motion;

use crate::air::*;
use crate::ground::{Numbers, Vec3};
use crate::state::LandingKind;

fn near(a: f32, b: f32, eps: f32) {
    assert!((a - b).abs() <= eps, "{a} is not within {eps} of {b}");
}

fn near3(a: Vec3, b: Vec3, eps: f32) {
    for i in 0..3 {
        near(a[i], b[i], eps);
    }
}

fn ground_numbers() -> Numbers {
    Numbers {
        crouch_transition_velocity: 5.0,
        downhill_velocity_scale: 1.0,
        uphill_velocity_scale: 1.0,
        downhill_falloff: -0.2,
        uphill_falloff: 0.2,
        uphill_cutoff: 0.5,
        adhesion_scale: 0.0,
    }
}

fn numbers() -> AirNumbers {
    AirNumbers {
        jump_velocity: 3.0,
        soft_landing_time: 0.6,
        hard_landing_time: 0.1,
        soft_landing_velocity: 0.5,
        hard_landing_velocity: 4.5,
        maximum_hard_landing_velocity: 8.5,
        airborne_reaction_time_scale: 0.0,
        gravity_scale: 0.0,
    }
}

const G: f32 = 3.2087;
/// `dt * G`.
const FALL: f32 = G / 30.0;

fn air(velocity: Vec3, accel: f32) -> Motion {
    Motion { velocity, air_acceleration: accel, gravity: Some(G), ..Motion::default() }
}

#[test]
fn seconds_become_ticks_by_a_fused_round_and_truncation() {
    assert_eq!(ticks_of(JUMP_COOLDOWN), 9); // 30 * 0.3 + 0.5 = 9.5
    assert_eq!(ticks_of(LEAVE_GROUND), 5); // 5.4 + 0.5 = 5.9
    assert_eq!(ticks_of(DEAD_CONTACT), 2); // 1.98 + 0.5 = 2.48
    assert_eq!(ticks_of(1.0), 30);
    assert_eq!(count(126), 127);
    assert_eq!(count(127), 127);
}

#[test]
fn without_air_acceleration_the_horizontal_velocity_is_kept_and_gravity_falls() {
    let m = air([2.0, 0.0, 1.0], 0.0);
    near3(solve(&m, [0.0; 3], 1.0, G), [2.0, 0.0, 1.0 - FALL], 1e-5);
}

#[test]
fn air_acceleration_cuts_the_horizontal_change_to_dt_times_it() {
    // Wanted change -2 (m = 2) against a cap of 4.8 / 30 = 0.16.
    let m = air([2.0, 0.0, 0.0], 4.8);
    near3(solve(&m, [0.0; 3], 1.0, G), [1.84, 0.0, -FALL], 1e-5);
    // A change under the cap is taken whole: the velocity stops.
    let m = air([0.1, 0.0, 0.0], 4.8);
    near3(solve(&m, [0.0; 3], 1.0, G), [0.0, 0.0, -FALL], 1e-6);
}

#[test]
fn the_brake_flag_takes_upward_speed_away_with_the_boost() {
    // v.z = 1.5 up: the change is (0, 0, -1.5); m = 1.5 > 0.8 and opposes the
    // velocity, f = 0.7 * 0.238 = 0.1666, cap = 0.16 + 0.1666^2 * 20 / 30
    // = 0.178504, so z = 1.5 - 0.178504 less gravity.
    let m = Motion { brake: true, ..air([0.0, 0.0, 1.5], 4.8) };
    near3(solve(&m, [0.0; 3], 1.0, G), [0.0, 0.0, 1.5 - 0.178_503_7 - FALL], 1e-4);
    // Without it the vertical speed is only gravity's.
    let m = Motion { brake: false, ..m };
    near3(solve(&m, [0.0; 3], 1.0, G), [0.0, 0.0, 1.5 - FALL], 1e-5);
    // Falling, the brake wants no vertical change.
    let m = Motion { brake: true, ..air([0.0, 0.0, -1.0], 4.8) };
    near3(solve(&m, [0.0; 3], 1.0, G), [0.0, 0.0, -1.0 - FALL], 1e-5);
}

#[test]
fn the_animation_motion_is_turned_by_the_forward_vector_and_scaled_by_the_speed() {
    // Forward along y: the animation's forward 1.5 a second is 1.5 along y;
    // the speed 0.5 makes it 0.75, cut to 0.16 by the cap.
    let m = Motion { forward: [0.0, 1.0, 0.0], ..air([0.0; 3], 4.8) };
    near3(solve(&m, [1.5, 0.0, 0.0], 0.5, 0.0), [0.0, 0.16, 0.0], 1e-6);
    // Under the cap it is whole: 0.75 * 0.1 (speed) = 0.075.
    near3(solve(&m, [1.5, 0.0, 0.0], 0.05, 0.0), [0.0, 0.075, 0.0], 1e-6);
}

#[test]
fn an_airborne_player_keeps_steering_toward_the_requested_motion() {
    // Turn forward along world Y. With 1.05 units/s² the change per
    // tick is 0.035, including after the host marks the biped airborne.
    let mut m = Motion {
        forward: [0.0, 1.0, 0.0],
        root_motion: [0.076464534, 0.0, 0.0],
        unit_airborne: true,
        ..air([0.0, 0.16, 3.08], 1.05)
    };
    for i in 1..=5 {
        tick(&ground_numbers(), &mut m).unwrap();
        let n = i as f32;
        near3(m.velocity, [0.0, 0.16 + n * 0.035, 3.08 - n * FALL], 1e-6);
    }
    m.root_motion = [0.0; 3];
    tick(&ground_numbers(), &mut m).unwrap();
    near3(m.velocity, [0.0, 0.30, 3.08 - 6.0 * FALL], 1e-6);
}

#[test]
fn a_tick_needs_gravity_and_takes_the_crouch_step() {
    let mut m = Motion { gravity: None, ..air([1.0, 0.0, 0.0], 4.8) };
    assert_eq!(tick(&ground_numbers(), &mut m), Err(NO_GRAVITY));
    assert_eq!(m.velocity, [1.0, 0.0, 0.0]);
    let mut m = Motion { crouch_held: true, ..air([1.0, 0.0, 0.0], 4.8) };
    tick(&ground_numbers(), &mut m).unwrap();
    near3(m.velocity, [0.84, 0.0, -FALL], 1e-5);
    near(m.crouch, 5.0 / 30.0, 1e-6);
}

#[test]
fn a_tick_applies_the_speed_scale_to_the_animation_twice() {
    // Root motion 0.01 a frame is 0.3 a second; the speed 0.5 (a stunned
    // player) makes it 0.15 in the build and 0.075 in the solve, under the
    // 0.16 cap.
    let m = Motion { player: true, stun: 0.5, stun_penalty: 1.0, root_motion: [0.01, 0.0, 0.0], gravity: Some(0.0), ..air([0.0; 3], 4.8) };
    let mut next = m;
    tick(&ground_numbers(), &mut next).unwrap();
    near3(next.velocity, [0.075, 0.0, 0.0], 1e-6);
}

#[test]
fn the_gravity_scale_is_one_unless_above_zero_and_multiplies_the_objects() {
    assert_eq!(gravity_scale(0.0, 0.0), 1.0);
    assert_eq!(gravity_scale(-1.0, -1.0), 1.0);
    assert_eq!(gravity_scale(0.5, 0.0), 0.5);
    assert_eq!(gravity_scale(0.0, 2.0), 2.0);
    assert_eq!(gravity_scale(0.5, 2.0), 1.0);
    near(gravity(G, gravity_scale(0.5, 0.0)), 1.60435, 1e-5);
}

#[test]
fn the_jump_gate_waits_the_arm_time_and_a_players_cooldown() {
    // 0.16 s is 4.8 ticks: the fifth tick since the last launch is the first
    // whose time (5 / 30 = 0.1667) passes it.
    let mut since = 3;
    assert!(!jump_gate(&mut since, true, None));
    assert_eq!(since, 4);
    assert!(jump_gate(&mut since, true, None));
    assert_eq!(since, 5);
    // Not held: no launch, the counter still counts.
    let mut since = 20;
    assert!(!jump_gate(&mut since, false, None));
    assert_eq!(since, 21);
    // A player under its cooldown (9 ticks) waits; one tick under it goes.
    let mut since = 20;
    assert!(!jump_gate(&mut since, true, Some(9)));
    assert!(jump_gate(&mut since, true, Some(8)));
    // The counter stops at 127.
    let mut since = 127;
    assert!(jump_gate(&mut since, true, None));
    assert_eq!(since, 127);
}

fn jump(velocity: Vec3, ground_velocity: Option<Vec3>) -> JumpInput {
    JumpInput { velocity, up: [0.0, 0.0, 1.0], ground_velocity, penalty: None, hook: None }
}

#[test]
fn a_jump_lifts_the_upward_speed_to_the_jump_velocity() {
    // d = 0.5, jv = 3: v + up * 2.5.
    near3(launch(&numbers(), &jump([1.0, 0.0, 0.5], None)), [1.0, 0.0, 3.0], 1e-6);
    // Already faster than jv: kept.
    near3(launch(&numbers(), &jump([1.0, 0.0, 4.0], None)), [1.0, 0.0, 4.0], 0.0);
    // Falling: the lift is jv - d = 3 + 2.
    near3(launch(&numbers(), &jump([0.0, 0.0, -2.0], None)), [0.0, 0.0, 3.0], 1e-6);
    // A tilted up vector lifts along it: up = (0.6, 0, 0.8), d = 0, k = 3.
    let j = JumpInput { up: [0.6, 0.0, 0.8], ..jump([0.0; 3], None) };
    near3(launch(&numbers(), &j), [1.8, 0.0, 2.4], 1e-6);
}

#[test]
fn a_players_jump_is_penalised_by_the_stun_and_may_be_assisted() {
    // jv = (1 - 0.8 * 0.5) * 3 = 1.8.
    let j = JumpInput { penalty: Some(JumpPenalty { stun: 0.5, penalty: 0.8 }), ..jump([0.0; 3], None) };
    near3(launch(&numbers(), &j), [0.0, 0.0, 1.8], 1e-6);
}

#[test]
fn the_ground_velocity_is_measured_against_and_added_back_for_a_hooked_jump() {
    let g = [0.0, 0.0, 2.0];
    // On a rising platform at its own speed the lift is the whole jv: the
    // object ends at 2 + 3; without a hook the ground is not added.
    near3(launch(&numbers(), &jump([0.0, 0.0, 2.0], Some(g))), [0.0, 0.0, 5.0], 1e-6);
    // With the hook the velocity is the lifted one plus the ground's: 5 + 2.
    let j = JumpInput { hook: Some(JumpHook { assist: None }), ..jump([0.0, 0.0, 2.0], Some(g)) };
    near3(launch(&numbers(), &j), [0.0, 0.0, 7.0], 1e-6);
    // The assisted velocity replaces the lift, then the ground is added.
    let j = JumpInput { hook: Some(JumpHook { assist: Some([1.0, 2.0, 3.0]) }), ..jump([0.0, 0.0, 2.0], Some(g)) };
    near3(launch(&numbers(), &j), [1.0, 2.0, 5.0], 1e-6);
    // No ground object: the hook adds nothing.
    let j = JumpInput { hook: Some(JumpHook { assist: None }), ..jump([0.0, 0.0, 2.0], None) };
    near3(launch(&numbers(), &j), [0.0, 0.0, 3.0], 1e-6);
}

#[test]
fn a_soft_landing_takes_the_fraction_of_the_soft_range() {
    // v = 2.5: x = 2.5 - 0.5 = 2, range = 4.5 - 0.5 = 4, f = 0.5,
    // ticks = trunc(30 * 0.6 * 0.5 + 0.5) = 9.
    let l = land(&numbers(), 2.5, false).unwrap();
    assert_eq!(l.kind, LandingKind::Soft);
    let m = l.motor.unwrap();
    assert_eq!(m.ticks, 9);
    near(m.impact, 2.5 / 30.0, 1e-6);
    assert!(!l.clears_forced);
}

#[test]
fn a_hard_landing_takes_the_speed_itself_over_the_hard_range() {
    // v = 6.5: x = v (not v - 4.5), range = 8.5 - 4.5 = 4, f = 1.625 held to
    // 1, ticks = trunc(30 * 0.1 + 0.5) = 3.
    let l = land(&numbers(), 6.5, false).unwrap();
    assert_eq!(l.kind, LandingKind::Hard);
    assert_eq!(l.motor.unwrap().ticks, 3);
    // At the hard velocity itself it is hard.
    assert_eq!(land(&numbers(), 4.5, false).unwrap().kind, LandingKind::Hard);
    assert_eq!(land(&numbers(), 4.4, false).unwrap().kind, LandingKind::Soft);
}

#[test]
fn a_landing_is_none_under_the_soft_velocity_or_not_above_zero_and_forced_is_hard() {
    assert_eq!(land(&numbers(), 0.4, false), None);
    assert_eq!(land(&numbers(), 0.0, false), None);
    assert_eq!(land(&numbers(), -1.0, false), None);
    let soft_at_zero = AirNumbers { soft_landing_velocity: -1.0, ..numbers() };
    assert_eq!(land(&soft_at_zero, 0.0, false), None);
    // Forced: hard at the top speed whatever the speed was, even none.
    let l = land(&numbers(), 0.0, true).unwrap();
    assert_eq!(l.kind, LandingKind::Hard);
    assert_eq!(l.motor.unwrap().ticks, 3);
    assert!(l.clears_forced);
}

#[test]
fn a_landing_without_a_range_has_a_class_but_no_motor_and_ticks_stop_at_127() {
    let flat = AirNumbers { maximum_hard_landing_velocity: 4.5, ..numbers() };
    assert_eq!(land(&flat, 5.0, false), Some(Landing { kind: LandingKind::Hard, motor: None, clears_forced: false }));
    // 10 s of soft landing time: 30 * 10 * 0.975 + 0.5 = 292, held to 127.
    let long = AirNumbers { soft_landing_time: 10.0, ..numbers() };
    assert_eq!(land(&long, 4.4, false).unwrap().motor.unwrap().ticks, 127);
}

fn leave(no_ground_ticks: i8) -> LeaveGround {
    LeaveGround { no_ground_ticks, no_ground: true, fixed_velocity: false, physics_ground: true }
}

#[test]
fn the_ground_is_left_after_the_reaction_time_scaled_by_the_tag() {
    let n = numbers();
    assert!(!leaves_ground(&n, &leave(4)));
    assert!(leaves_ground(&n, &leave(5)));
    // A scale of 2 makes it 0.36 s: 30 * 0.36 + 0.5 = 11.3, 11 ticks.
    let n = AirNumbers { airborne_reaction_time_scale: 2.0, ..n };
    assert!(!leaves_ground(&n, &leave(10)));
    assert!(leaves_ground(&n, &leave(11)));
    // Not above 0 is no scale.
    let n = AirNumbers { airborne_reaction_time_scale: -1.0, ..n };
    assert!(leaves_ground(&n, &leave(5)));
}

#[test]
fn the_ground_is_kept_with_contact_a_fixed_velocity_or_another_physics_mode() {
    let n = numbers();
    assert!(!leaves_ground(&n, &LeaveGround { no_ground: false, ..leave(100) }));
    assert!(!leaves_ground(&n, &LeaveGround { fixed_velocity: true, ..leave(100) }));
    assert!(!leaves_ground(&n, &LeaveGround { physics_ground: false, ..leave(100) }));
}

#[test]
fn a_dead_body_in_contact_forgets_its_loose_ticks_after_the_contact_time() {
    // 0.066 s is 2 ticks.
    let mut t = DeadTimers { no_contact: 7, contact: 0 };
    t.tick(true, false);
    assert_eq!(t, DeadTimers { no_contact: 7, contact: 1 });
    t.tick(true, false);
    assert_eq!(t, DeadTimers { no_contact: 0, contact: 2 });
    // In the motor's state 1 it takes 0.3 s: 9 ticks.
    let mut t = DeadTimers { no_contact: 7, contact: 7 };
    t.tick(true, true);
    assert_eq!(t.no_contact, 7);
    t.tick(true, true);
    assert_eq!(t, DeadTimers { no_contact: 0, contact: 9 });
}

#[test]
fn a_dead_body_without_contact_counts_loose_and_forgets_contact_after_0_18_s() {
    let mut t = DeadTimers { no_contact: 3, contact: 6 };
    t.tick(false, false);
    assert_eq!(t, DeadTimers { no_contact: 4, contact: 6 });
    t.tick(false, false);
    assert_eq!(t, DeadTimers { no_contact: 5, contact: 0 });
    let mut t = DeadTimers { no_contact: 127, contact: 0 };
    t.tick(false, false);
    assert_eq!(t.no_contact, 127);
}

#[test]
fn a_dead_body_is_falling_when_loose_long_enough_unpinned_and_parentless() {
    let t = DeadTimers { no_contact: 5, contact: 0 };
    assert!(t.falling(false, false));
    assert!(!t.falling(true, false));
    assert!(!t.falling(false, true));
    assert!(!DeadTimers { no_contact: 4, contact: 0 }.falling(false, false));
}
