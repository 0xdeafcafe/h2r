//! The function export on hand-worked numbers. Bit-for-bit agreement with
//! Halo 1 is the oracle's (`tests/h1_oracle_vehicle_tail.rs`).

use h1_contract::physics::vehicle::Type;

use super::*;

fn words(sources: [u16; 4]) -> Vehicle {
    Vehicle {
        flags: 0,
        kind: Type::Wheeled,
        maximum_forward_speed: 1.0,
        maximum_reverse_speed: -0.5,
        speed_acceleration: 0.25,
        speed_deceleration: 0.5,
        maximum_left_turn: 30.0,
        maximum_right_turn: -15.0,
        wheel_circumference: 1.0,
        turn_rate: 90.0,
        blur_speed: 0.75,
        function_inputs: sources,
        maximum_left_slide: 1.0,
        maximum_right_slide: -2.0,
        slide_acceleration: 0.25,
        slide_deceleration: 0.5,
        minimum_flipping_angular_velocity: 1.0,
        maximum_flipping_angular_velocity: 2.0,
        fixed_gun_yaw: 0.0,
        fixed_gun_pitch: 0.0,
    }
}

/// Speed 0.5, slide 0.75, turn 0.25, travel 0.25, 0.5, 0.75, hover 0.75,
/// thrust 0.5; moving at 0.25 along its forward +x.
fn state() -> VehicleState {
    let mut s = VehicleState::at_rest(0);
    (s.speed, s.slide, s.turn) = (0.5, 0.75, 0.25);
    s.travel = [0.25, 0.5, 0.75];
    (s.hover, s.flight) = (0.75, 0.5);
    s
}

fn pose() -> Pose {
    Pose { position: [0.0; 3], velocity: [0.25, 0.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

/// Source `source` in slot A, the others 0 (kept from 9).
fn one(source: i16, s: &VehicleState, p: &Pose, flags: u32) -> f32 {
    let out = export(s, p, flags, &words([source as u16, 0, 0, 0]), [9.0; 4]);
    assert_eq!(&out[1..], &[9.0; 3], "a source of 0 keeps its slot");
    out[0]
}

#[test]
fn the_speeds_slides_and_turns_over_their_limits() {
    let (s, p) = (state(), pose());
    // The speed limits: forward 1, reverse 0.5, the larger 1.
    assert_eq!(one(1, &s, &p, 0), 0.5);
    assert_eq!(one(30, &s, &p, 0), 0.5);
    assert_eq!(one(2, &s, &p, 0), 0.5);
    assert_eq!(one(3, &s, &p, 0), 0.0, "going forward");
    let back = VehicleState { speed: -0.25, ..state() };
    assert_eq!(one(2, &back, &p, 0), 0.0, "backing up");
    assert_eq!(one(3, &back, &p, 0), 0.5);
    // The slide limits: left 1, right 2, the larger 2.
    assert_eq!(one(4, &s, &p, 0), 0.375);
    assert_eq!(one(5, &s, &p, 0), 0.75);
    assert_eq!(one(6, &s, &p, 0), 0.375);
    // The larger of 0.5 and 0.375.
    assert_eq!(one(7, &s, &p, 0), 0.5);
    // The turn limits: left 30, right 15.
    assert_eq!(one(8, &s, &p, 0), st(0.25 / 30.0));
    assert_eq!(one(9, &s, &p, 0), st(0.25 / 30.0));
    assert_eq!(one(10, &s, &p, 0), st(0.25 / 15.0));
    assert_eq!(one(22, &s, &p, 0), 0.25);
    assert_eq!(one(23, &s, &p, 0), 0.75);
}

#[test]
fn the_bits_and_the_unknown_sources_are_not_clamped() {
    let (mut s, p) = (state(), pose());
    s.flags = vehicle_flag::CROUCH;
    assert_eq!((one(11, &s, &p, 0), one(12, &s, &p, 0)), (1.0, 0.0));
    s.flags = vehicle_flag::BRAKE;
    assert_eq!((one(11, &s, &p, 0), one(12, &s, &p, 0)), (0.0, 1.0));
    assert_eq!(one(13, &s, &p, 0), 0.0);
    assert_eq!(one(37, &s, &p, 0), 0.0);
    assert_eq!(one(-1, &s, &p, 0), 0.0);
}

#[test]
fn the_velocity_sources_read_its_length_and_its_parts() {
    let (s, p) = (state(), pose());
    assert_eq!(one(14, &s, &p, 0), 0.25);
    // In water, on the ground, or neither.
    assert_eq!(one(15, &s, &p, 0x08), 0.25);
    assert_eq!(one(15, &s, &p, 0x02), 0.0);
    assert_eq!(one(16, &s, &p, 0x02), 0.25);
    assert_eq!(one(16, &s, &p, 0x1c), 0.0);
    assert_eq!(one(17, &s, &p, 0), 0.25);
    assert_eq!(one(18, &s, &p, 0), 0.0, "none along up");
    let rising = Pose { velocity: [0.0, 0.0, -0.5], ..pose() };
    assert_eq!(one(19, &s, &rising, 0), 0.5);
    // Across the forward: `(0.15 * 3.33)^2`.
    let across = Pose { velocity: [0.25, 0.15, 0.0], ..pose() };
    assert!((one(32, &s, &across, 0) - 0.25).abs() < 1e-6);
    // 0.25 / 1 * 0.5 thrust, less 0.05, times 1.18.
    let x = one(36, &s, &p, 0);
    assert!((f64::from(x) - (0.125 - 0.05) / 0.85).abs() < 1e-6);
}

#[test]
fn the_travel_hover_and_thrust_sources() {
    let (mut s, p) = (state(), pose());
    assert_eq!(one(24, &s, &p, 0), 0.25);
    assert_eq!(one(27, &s, &p, 0), 0.25);
    assert_eq!(one(20, &s, &p, 0), 0.5);
    assert_eq!(one(21, &s, &p, 0), 0.75);
    assert_eq!(one(33, &s, &p, 0), 0.75);
    assert_eq!(one(34, &s, &p, 0), 0.5);
    s.flight = 1.5;
    assert_eq!(one(34, &s, &p, 0), 1.0, "clamped");
    s.flight = -0.5;
    assert_eq!(one(34, &s, &p, 0), 0.0, "clamped");
}

#[test]
fn source_35_blends_toward_the_speed_by_the_air_ticks() {
    let (mut s, p) = (state(), pose());
    // No air ticks: half of 0.25 (along the forward) and half of 0.5 (the
    // speed over the forward limit).
    assert_eq!(one(35, &s, &p, 0), 0.375);
    // Five: `(5 * 0.2 + 1) / 2` past 1, the speed alone.
    s.air_ticks = 5;
    assert_eq!(one(35, &s, &p, 0), 0.5);
}

#[test]
fn a_zero_limit_divides_to_nan_and_the_clamp_lets_it_through() {
    let w = Vehicle { maximum_forward_speed: 0.0, maximum_reverse_speed: 0.0, ..words([1, 2, 0, 0]) };
    let still = VehicleState { speed: 0.0, ..state() };
    let out = export(&still, &pose(), 0, &w, [0.0; 4]);
    assert!(out[0].is_nan() && out[1].is_nan());
}
