//! The hover control on an invented ghost. Bit-for-bit agreement with
//! Halo 1 is the oracle's (`tests/h1_oracle_vehicle_hover.rs`); these pin
//! the shapes.

use h1_contract::physics::phys::{MassPoint, Phys, PoweredPoint};
use h1_contract::physics::vehicle::{Type, Vehicle};

use super::*;
use crate::physics::Pose;
use crate::state::{Body, H1Object, VehicleState};
use crate::vehicle::{self, Control, Input, Outcome, Tail};
use h1_contract::physics::tail::TailWords;
use sim_objects::steps::{Marker, StepEvent};
use crate::world::Plane;

fn words() -> Vehicle {
    Vehicle {
        flags: 0,
        kind: Type::Hover,
        maximum_forward_speed: 0.5,
        maximum_reverse_speed: 0.25,
        speed_acceleration: 0.02,
        speed_deceleration: 0.04,
        maximum_left_turn: 180.0,
        maximum_right_turn: -180.0,
        wheel_circumference: 0.0,
        turn_rate: 180.0,
        blur_speed: 10.0,
        function_inputs: [0; 4],
        maximum_left_slide: 1.0,
        maximum_right_slide: 1.0,
        slide_acceleration: 0.25,
        slide_deceleration: 0.5,
        minimum_flipping_angular_velocity: 1.0,
        maximum_flipping_angular_velocity: 2.0,
        fixed_gun_yaw: 0.0,
        fixed_gun_pitch: 0.0,
    }
}

fn point(position: [f32; 3], powered: i16) -> MassPoint {
    MassPoint {
        name: "p".into(),
        powered,
        node: 0,
        flags: 0,
        relative_mass: 1.0,
        mass: 50.0,
        relative_density: 1.0,
        density: 1.0,
        position,
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        friction_type: 0,
        friction_parallel_scale: 1.0,
        friction_perpendicular_scale: 1.0,
        radius: 0.1,
    }
}

/// Two antigravity points a hover `phys` holds (flags `0x40`, as every
/// disc hover's), reaching `height` below each, and an unpowered nose.
fn phys(height: f32) -> Phys {
    let pp = |name: &str| PoweredPoint { name: name.into(), flags: 0x40, antigravity: [1.0, 0.0, height, 0.1, 1.0, 0.0] };
    Phys {
        radius: -1.0,
        moment_scale: 1.0,
        mass: 100.0,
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
        powered: vec![pp("left"), pp("right")],
        points: vec![point([0.0, 0.5, 0.0], 0), point([0.0, -0.5, 0.0], 1), point([0.5, 0.0, 0.0], -1)],
    }
}

fn ghost(z: f32, hover: f32) -> H1Object {
    let pose = Pose { position: [0.0, 0.0, z], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] };
    H1Object {
        handle: 0x0001_0001,
        entry: 0xe100_0009,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(pose),
        body: Body::Vehicle(VehicleState { hover, ..VehicleState::at_rest(3) }),
    }
}

/// The driver at full power, facing `degrees` left of +x.
fn driving(throttle: [f32; 2], degrees: f32, jump: bool) -> Input {
    let r = degrees.to_radians();
    Input {
        control: Control { throttle, facing: [r.cos(), r.sin(), 0.0], power: [1.0, 0.0], jump, ..Control::default() },
        ..Input::default()
    }
}

fn tick(o: &mut H1Object, phys: &Phys, input: &Input, world: &mut Plane) -> Tail {
    tick_with(o, phys, &TailWords::default(), input, world)
}

fn tick_with(o: &mut H1Object, phys: &Phys, tail: &TailWords, input: &Input, world: &mut Plane) -> Tail {
    match vehicle::step(o, &words(), tail, Some(phys), &[], input, world) {
        Outcome::Ran(t) => t,
        Outcome::Unported(why) => panic!("the hover ran: {why}"),
    }
}

fn hover_word(o: &H1Object) -> f32 {
    let Body::Vehicle(v) = &o.body else { panic!("a vehicle") };
    v.hover
}

fn pose(o: &H1Object) -> Pose {
    o.pose.expect("a pose")
}

#[test]
fn limit_scales_a_vector_down_to_the_most_only() {
    let mut v = [3.0, 4.0, 0.0];
    assert!(limit(&mut v, 1.0));
    assert_eq!(v, [(1.0f64 / 5.0 * 3.0) as f32, (1.0f64 / 5.0 * 4.0) as f32, 0.0]);
    let mut v = [0.3, 0.0, 0.4];
    assert!(!limit(&mut v, 1.0));
    assert_eq!(v, [0.3, 0.0, 0.4]);
}

#[test]
fn into_frame_reads_a_vector_along_forward_left_and_up() {
    let p = Pose { position: [5.0; 3], velocity: [0.0; 3], forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] };
    let frame = single::frame(&p);
    assert_eq!(into_frame(&frame, [0.0, 2.0, 0.5]), [2.0, 0.0, 0.5]);
    assert_eq!(into_frame(&frame, [-3.0, 0.0, 0.0]), [0.0, 3.0, 0.0]);
    assert_eq!(frame.rotate_scaled(into_frame(&frame, [0.25, -1.0, 2.0])), [0.25, -1.0, 2.0]);
}

#[test]
fn clamp_and_sign_take_the_routines_branches() {
    assert_eq!(clamp(-0.5, 0.0, 1.0), 0.0);
    assert_eq!(clamp(1.5, 0.0, 1.0), 1.0);
    assert_eq!(clamp(0.25, 0.0, 1.0), 0.25);
    assert!(clamp(f64::NAN, 0.0, 1.0).is_nan());
    assert_eq!((sign(-2.0), sign(0.0), sign(-0.0), sign(3.0)), (-1.0, 0.0, 0.0, 1.0));
}

#[test]
fn the_hover_word_rises_a_tenth_a_tick_while_the_rays_hold() {
    let phys = phys(0.5);
    let mut o = ghost(0.4, 0.0);
    let mut world = Plane::ground(0.0);
    let t = tick(&mut o, &phys, &driving([0.0; 2], 0.0, false), &mut world);
    assert!(t.physics);
    assert_eq!(t.events, vec![], "a definition that names no effect plays none");
    assert_eq!(hover_word(&o), STEP_UP);
    // The body bobs on its springs, so a ray may miss on a later tick and
    // the word step down again; it stays within 0..1 and moves at most a
    // tenth a tick (the exact walk is `h1_oracle_vehicle_ghost_*`'s).
    let mut last = hover_word(&o);
    for _ in 0..11 {
        tick(&mut o, &phys, &driving([0.0; 2], 0.0, false), &mut world);
        let w = hover_word(&o);
        assert!((0.0..=1.0).contains(&w) && (w - last).abs() <= STEP_UP + 1e-6, "{last} -> {w}");
        last = w;
    }
}

#[test]
fn the_hover_word_falls_when_the_rays_miss() {
    // Rays too short to reach the ground.
    let phys = phys(0.05);
    let mut o = ghost(2.0, 0.35);
    let mut world = Plane::ground(0.0);
    tick(&mut o, &phys, &driving([0.0; 2], 0.0, false), &mut world);
    assert_eq!(hover_word(&o), (f64::from(0.35f32) - f64::from(STEP_UP)) as f32);
    for _ in 0..5 {
        tick(&mut o, &phys, &driving([0.0; 2], 0.0, false), &mut world);
    }
    assert_eq!(hover_word(&o), 0.0);
}

#[test]
fn under_water_or_upside_down_the_throttle_does_nothing() {
    let phys = phys(0.5);
    let mut water = Plane::ground(0.0);
    water.water = Some(1.0);
    let mut a = ghost(0.4, 1.0);
    let mut b = ghost(0.4, 1.0);
    tick(&mut a, &phys, &driving([0.0; 2], 0.0, false), &mut water);
    tick(&mut b, &phys, &driving([1.0, 1.0], 90.0, false), &mut water);
    assert_eq!(pose(&a), pose(&b));

    let flipped = |o: &mut H1Object| {
        let p = o.pose.as_mut().unwrap();
        p.up = [0.0, 0.0, -1.0];
        p.position[2] = 3.0;
    };
    let mut world = Plane::ground(0.0);
    let (mut a, mut b) = (ghost(0.0, 1.0), ghost(0.0, 1.0));
    flipped(&mut a);
    flipped(&mut b);
    tick(&mut a, &phys, &driving([0.0; 2], 0.0, false), &mut world);
    tick(&mut b, &phys, &driving([1.0, -1.0], -90.0, false), &mut world);
    assert_eq!(pose(&a), pose(&b));
}

#[test]
fn full_throttle_drives_forward_and_strafe_slides_left() {
    let phys = phys(0.5);
    let mut world = Plane::ground(0.0);
    let mut idle = ghost(0.4, 1.0);
    let mut ahead = ghost(0.4, 1.0);
    let mut strafe = ghost(0.4, 1.0);
    tick(&mut idle, &phys, &driving([0.0; 2], 0.0, false), &mut world);
    tick(&mut ahead, &phys, &driving([1.0, 0.0], 0.0, false), &mut world);
    tick(&mut strafe, &phys, &driving([0.0, 1.0], 0.0, false), &mut world);
    let (i, a, s) = (pose(&idle).velocity, pose(&ahead).velocity, pose(&strafe).velocity);
    assert!(a[0] > i[0], "forward: {a:?} against {i:?}");
    assert!(s[1] > i[1], "left: {s:?} against {i:?}");
    // The drive is the acceleration at most: the force over the mass, a
    // tick.
    assert!(a[0] - i[0] <= 0.0201, "{a:?}");
}

#[test]
fn a_hovering_ghost_yaws_toward_the_facing() {
    let phys = phys(0.5);
    let mut world = Plane::ground(0.0);
    let mut left = ghost(0.4, 1.0);
    let mut right = ghost(0.4, 1.0);
    tick(&mut left, &phys, &driving([0.0; 2], 90.0, false), &mut world);
    tick(&mut right, &phys, &driving([0.0; 2], -90.0, false), &mut world);
    assert!(pose(&left).angular[2] > 0.0, "{:?}", pose(&left));
    assert!(pose(&right).angular[2] < 0.0, "{:?}", pose(&right));
    // Clamped to 0.2 degrees a tick of change, times the moment and the
    // hover word.
    assert!(pose(&left).angular[2] <= YAW_HIGH * 1.0001);
}

#[test]
fn in_the_air_the_throttle_pitches_and_the_strafe_rolls() {
    let phys = phys(0.05);
    let mut world = Plane::ground(0.0);
    let mut ahead = ghost(5.0, 0.0);
    let mut strafe = ghost(5.0, 0.0);
    tick(&mut ahead, &phys, &driving([1.0, 0.0], 0.0, false), &mut world);
    tick(&mut strafe, &phys, &driving([0.0, 1.0], 0.0, false), &mut world);
    // About left (+y) by the forward throttle; about forward (-x) by the
    // strafe.
    let (a, s) = (pose(&ahead).angular, pose(&strafe).angular);
    assert!(a[1] > 0.0 && a[0] == 0.0, "{a:?}");
    assert!(s[0] < 0.0 && s[1] == 0.0, "{s:?}");
}

#[test]
fn the_brake_lifts_a_moving_ghosts_nose() {
    let phys = phys(0.5);
    let mut world = Plane::ground(0.0);
    let moving = |o: &mut H1Object| o.pose.as_mut().unwrap().velocity = [0.5, 0.0, 0.0];
    let (mut coast, mut brake) = (ghost(0.4, 1.0), ghost(0.4, 1.0));
    moving(&mut coast);
    moving(&mut brake);
    tick(&mut coast, &phys, &driving([0.0; 2], 0.0, false), &mut world);
    tick(&mut brake, &phys, &driving([0.0; 2], 0.0, true), &mut world);
    assert!(pose(&brake).velocity[2] > pose(&coast).velocity[2], "the lift");
    assert!(pose(&brake).angular[1] < pose(&coast).angular[1], "the nose up: negative about left");
}

#[test]
fn no_power_no_hover() {
    let phys = phys(0.5);
    let mut world = Plane::ground(0.0);
    let mut o = ghost(0.4, 1.0);
    let off = Input { control: Control { throttle: [1.0, 0.0], ..Control::default() }, ..Input::default() };
    tick(&mut o, &phys, &off, &mut world);
    // Nothing holds it: it falls as a turret would.
    assert!(pose(&o).velocity[2] < 0.0 && pose(&o).velocity[0] == 0.0);
}
