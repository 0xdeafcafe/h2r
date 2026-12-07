//! The flying controls' shared routines on chosen vectors. Bit-for-bit
//! agreement with Halo 1 is the oracle's
//! (`tests/h1_oracle_vehicle_flying.rs`); these pin the shapes.

use super::*;
use crate::physics::Pose;
use crate::physics::single;

fn length(v: [f32; 3]) -> f64 {
    let [x, y, z] = v.map(ld);
    ((x * x + y * y) + z * z).sqrt()
}

#[test]
fn level_is_the_worlds_up_square_to_the_facing_or_forward_when_it_has_none() {
    assert_eq!(level([1.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_eq!(level_from_up([0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    // Facing straight up: nothing of the up is left.
    assert_eq!(level([0.0, 0.0, 1.0]), WORLD_FORWARD);
    assert_eq!(level_from_up([0.0, 0.0, -1.0]), WORLD_FORWARD);
    // Facing up and ahead: the level leans back, square to the facing.
    let f = [0.6, 0.0, 0.8];
    for v in [level(f), level_from_up(f)] {
        assert!((length(v) - 1.0).abs() < 1e-6, "{v:?}");
        assert!((ld(v[0]) * 0.6 + ld(v[2]) * 0.8).abs() < 1e-6, "{v:?}");
        assert!(v[0] < 0.0 && v[2] > 0.0, "{v:?}");
    }
}

#[test]
fn turn_about_turns_up_toward_the_right_by_a_positive_angle_about_forward() {
    let mut v = [0.0, 0.0, 1.0];
    turn_about(&mut v, [1.0, 0.0, 0.0], 1.0, 0.0);
    assert_eq!(v, [0.0, -1.0, 0.0]);
    let mut v = [0.0, 0.0, 1.0];
    turn_about(&mut v, [1.0, 0.0, 0.0], 0.0, 1.0);
    assert_eq!(v, [0.0, 0.0, 1.0]);
}

#[test]
fn pitch_turns_the_two_vectors_together_in_their_plane() {
    let (mut up, mut facing) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    pitch(&mut up, &mut facing, 1.0, 0.0);
    assert_eq!((facing, up), ([0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]));
    let (mut up, mut facing) = ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    pitch(&mut up, &mut facing, 0.0, 1.0);
    assert_eq!((facing, up), ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
}

#[test]
fn frame_is_the_single_routines_frame_with_no_position() {
    let pose = Pose { position: [3.0; 3], velocity: [0.0; 3], forward: [0.6, 0.8, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] };
    let m = frame(pose.forward, pose.up);
    assert_eq!(m.rotation, single::frame(&pose).rotation);
    assert_eq!((m.scale, m.position), (1.0, [0.0; 3]));
    let t = inverse(&m);
    assert_eq!(t.rotation, [0.6, -0.8, 0.0, 0.8, 0.6, 0.0, 0.0, 0.0, 1.0]);
    // A frame with its inverse is no turn.
    let m = frame([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    assert_eq!(quaternion(&m.compose(&inverse(&m)).rotation), IDENTITY);
}

#[test]
fn quaternion_of_a_quarter_and_a_half_turn_about_up() {
    // Rows forward (0, 1, 0), left (-1, 0, 0), up: the positive trace.
    let quarter = [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let q = quaternion(&quarter);
    let h = st(0.5 * 2f64.sqrt());
    let k = 0.5 / 2f64.sqrt();
    assert_eq!(q, [0.0, 0.0, st(-2.0 * k), h]);
    let (axis, angle) = axis_angle(q);
    assert_eq!(axis, [0.0, 0.0, -1.0]);
    assert!((ld(angle) - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "{angle}");

    // A half turn: no positive trace; up's diagonal word is the largest.
    let half = [-1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0];
    let q = quaternion(&half);
    assert_eq!(q, [0.0, 0.0, 1.0, 0.0]);
    let (axis, angle) = axis_angle(q);
    assert_eq!((axis, angle), ([0.0, 0.0, 1.0], PI));
}

#[test]
fn axis_angle_past_pi_turns_the_other_way() {
    // `w` negative: twice the angle passes pi.
    let (axis, angle) = axis_angle([0.0, 0.0, -0.6, -0.8]);
    assert_eq!(axis, [0.0, 0.0, 1.0]);
    let expect = 2.0 * std::f64::consts::PI - 2.0 * (0.6f64).atan2(-0.8);
    assert!((ld(angle) - expect).abs() < 1e-5, "{angle} against {expect}");
    // No vector part: no turn, the axis left as it was.
    assert_eq!(axis_angle(IDENTITY), ([0.0; 3], 0.0));
}

#[test]
fn chase_takes_the_acceleration_toward_the_target_and_the_deceleration_against_it() {
    // At rest, chasing a speed ahead: about the fast rate (the change also
    // holds a tick of gravity, so the cosine is a little under 1).
    let c = chase([0.0; 3], [1.0, 0.0, 0.0], 0.5, 0.1);
    assert!((length(c) - 0.5).abs() < 1e-4 && c[0] > 0.0 && c[2] > 0.0, "{c:?}");
    // Moving, chasing a stop: the change runs against no target, the slow
    // rate.
    let c = chase([1.0, 0.0, 0.0], [0.0; 3], 0.5, 0.1);
    assert!((length(c) - 0.1).abs() < 1e-6 && c[0] < 0.0, "{c:?}");
    // A change within the rate is taken whole.
    let c = chase([0.0; 3], [0.01, 0.0, 0.0], 0.5, 0.1);
    assert_eq!(c, [0.01, 0.0, GRAVITY]);
}
