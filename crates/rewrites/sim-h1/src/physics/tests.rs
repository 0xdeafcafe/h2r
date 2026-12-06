//! The staged path's pieces on invented tags. Bit-for-bit agreement with
//! Halo 1 is the oracle's (`tests/h1_oracle_kernels.rs`); these pin the
//! shapes.

use h1_contract::physics::phys::{MassPoint, Phys};

use super::forces::{self, NO_WATER, ramp};
use super::frame::Frame;
use super::matrix::Matrix;
use super::record::{Record, flag};
use super::{GRAVITY, Pose};
use crate::world::Plane;

fn point(position: [f32; 3], radius: f32) -> MassPoint {
    MassPoint {
        name: "p".into(),
        powered: -1,
        node: 0,
        flags: 0,
        relative_mass: 1.0,
        mass: 10.0,
        relative_density: 1.0,
        density: 1.0,
        position,
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        friction_type: 0,
        friction_parallel_scale: 1.0,
        friction_perpendicular_scale: 1.0,
        radius,
    }
}

fn phys(points: Vec<MassPoint>) -> Phys {
    Phys {
        radius: -1.0,
        moment_scale: 1.0,
        mass: 20.0,
        center_of_mass: [0.0; 3],
        density: 1.0,
        gravity_scale: 1.0,
        ground_friction: 0.2,
        ground_depth: 0.02,
        ground_damp_fraction: 0.05,
        ground_normal_k1: 0.7,
        ground_normal_k0: 0.5,
        water_friction: 0.05,
        water_depth: 0.25,
        water_density: 1.0,
        air_friction: 0.005,
        moments: [1.0; 3],
        inertial_matrices: vec![[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]; 2],
        powered: Vec::new(),
        points,
    }
}

fn at(z: f32) -> Pose {
    Pose { position: [0.0, 0.0, z], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

#[test]
fn ramp_clamps_both_ways() {
    assert_eq!(ramp(0.0, 0.5, 0.7), 0.0);
    assert_eq!(ramp(1.0, 0.5, 0.7), 1.0);
    assert!((ramp(0.6, 0.5, 0.7) - 0.5).abs() < 1e-9);
    // Reversed: 1 below b, 0 above a.
    assert_eq!(ramp(0.4, 0.7, 0.5), 1.0);
    assert_eq!(ramp(0.8, 0.7, 0.5), 0.0);
    assert!((ramp(0.6, 0.7, 0.5) - 0.5).abs() < 1e-9);
}

#[test]
fn the_identity_quaternion_is_the_identity() {
    let m = Matrix::from_quaternion([0.0, 0.0, 0.0, 1.0]);
    assert_eq!(m.rotation, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    assert_eq!(m.scale, 1.0);
    // A zero quaternion scales by nothing.
    assert_eq!(Matrix::from_quaternion([0.0; 4]).rotation, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn the_frame_places_the_origin_from_the_centre_of_mass() {
    let mut p = phys(vec![point([0.0; 3], 0.1)]);
    p.center_of_mass = [0.5, 0.0, 0.25];
    let f = Frame::new(7, &at(1.0), &p);
    assert_eq!(f.matrix.left(), [0.0, 1.0, 0.0]);
    assert_eq!(f.matrix.position, [-0.5, 0.0, 0.75]);
}

#[test]
fn a_point_in_the_air_feels_gravity_and_drag_only() {
    let p = phys(vec![point([0.0; 3], 0.1)]);
    let pose = at(5.0);
    let frame = Frame::new(1, &pose, &p);
    let mut records = vec![Record::default()];
    let sums = forces::forces(&frame, &pose, &p, &[], None, &mut records, &mut Plane::ground(0.0)).unwrap();
    let r = &records[0];
    assert_eq!(r.flags, flag::SLOW, "at rest, touching nothing");
    assert!(r.depth < 0.0);
    assert_eq!(r.water_depth, NO_WATER);
    assert_eq!(sums.force[2], -(GRAVITY * 20.0));
}

#[test]
fn a_sunk_point_is_pushed_up() {
    let p = phys(vec![point([0.0; 3], 0.1)]);
    let pose = at(0.05);
    let frame = Frame::new(1, &pose, &p);
    let mut records = vec![Record::default()];
    let sums = forces::forces(&frame, &pose, &p, &[], None, &mut records, &mut Plane::ground(0.0)).unwrap();
    let r = &records[0];
    assert_ne!(r.flags & flag::GROUND, 0);
    assert!(r.ground > 0.0 && r.ground_force[2] > 0.0);
    assert!(sums.force[2] > 0.0, "at two and a half times the ground depth the spring outweighs gravity: {:?}", sums.force);
}

#[test]
fn a_missing_powered_point_is_a_named_error() {
    let mut mp = point([0.0; 3], 0.1);
    mp.powered = 3;
    let p = phys(vec![mp]);
    let pose = at(1.0);
    let frame = Frame::new(1, &pose, &p);
    let mut records = vec![Record::default()];
    let e = forces::forces(&frame, &pose, &p, &[], Some(&[]), &mut records, &mut Plane::ground(0.0)).unwrap_err();
    assert_eq!(e, forces::Error::Powered { point: 0, powered: 3 });
}
