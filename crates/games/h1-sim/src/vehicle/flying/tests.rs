//! The flying and plane controls on invented vehicles, through the whole
//! vehicle step. Bit-for-bit agreement with Halo 1 is the oracle's
//! (`tests/h1_oracle_vehicle_flying.rs`); these pin the shapes.

use h1_contract::physics::phys::{MassPoint, Phys, PoweredPoint};
use h1_contract::physics::vehicle::{Type, Vehicle};

use crate::physics::Pose;
use crate::state::{Body, H1Object, VehicleState, vehicle_flag};
use crate::vehicle::{self, Control, Input, Outcome, Tail, gap, hover, plane};
use crate::world::Plane;

fn words(kind: Type) -> Vehicle {
    Vehicle {
        flags: 0,
        kind,
        maximum_forward_speed: 0.5,
        maximum_reverse_speed: 0.25,
        speed_acceleration: 0.02,
        speed_deceleration: 0.04,
        maximum_left_turn: 30.0,
        maximum_right_turn: -30.0,
        wheel_circumference: 0.0,
        turn_rate: 1.0,
        blur_speed: 10.0,
        function_inputs: [0; 4],
        maximum_left_slide: 0.0,
        maximum_right_slide: 0.0,
        slide_acceleration: 0.0,
        slide_deceleration: 0.0,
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
        mass: 25.0,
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

/// A body of four points about its centre: the banshee's shape (two
/// antigravity points, flags `0x40`, radius -1) or, with `radius`
/// positive, a lifepod's or a pelican's (the single routine), with
/// `powered` antigravity points or none.
fn phys(radius: f32, powered: bool) -> Phys {
    let pp = |name: &str| PoweredPoint { name: name.into(), flags: 0x40, antigravity: [1.0, 0.0, 0.5, 0.1, 1.0, 0.0] };
    let (a, b) = if powered { (0, 1) } else { (-1, -1) };
    Phys {
        radius,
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
        powered: if powered { vec![pp("left"), pp("right")] } else { Vec::new() },
        points: vec![
            point([0.0, 0.5, 0.0], a),
            point([0.0, -0.5, 0.0], b),
            point([0.5, 0.0, 0.0], -1),
            point([-0.5, 0.0, 0.0], -1),
        ],
    }
}

fn craft(z: f32) -> H1Object {
    let pose = Pose { position: [0.0, 0.0, z], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] };
    H1Object {
        handle: 0x0001_0001,
        entry: 0xe100_0009,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(pose),
        body: Body::Vehicle(VehicleState::at_rest(4)),
    }
}

/// The driver at `power`, facing `degrees` left of +x, level.
fn flown(throttle: f32, degrees: f32, power: f32) -> Input {
    let r = degrees.to_radians();
    Input {
        control: Control { throttle: [throttle, 0.0], facing: [r.cos(), r.sin(), 0.0], power: [power, 0.0], ..Control::default() },
        attached: false,
    }
}

fn tick(o: &mut H1Object, kind: Type, phys: &Phys, input: &Input) -> Tail {
    match vehicle::step(o, &words(kind), Some(phys), &[], input, &mut Plane::ground(0.0)) {
        Outcome::Ran(t) => t,
        Outcome::Unported(why) => panic!("the {kind:?} ran: {why}"),
    }
}

fn state(o: &H1Object) -> &VehicleState {
    let Body::Vehicle(v) = &o.body else { panic!("a vehicle") };
    v
}

fn pose(o: &H1Object) -> Pose {
    o.pose.expect("a pose")
}

/// The banshee, the fighter of a positive radius and the plane.
fn kinds() -> [(Type, Phys); 3] {
    [(Type::Flying, phys(-1.0, true)), (Type::Flying, phys(4.0, true)), (Type::Plane, phys(4.0, false))]
}

#[test]
fn every_flying_type_runs_and_names_its_thrusters_before_the_tail() {
    for (kind, phys) in kinds() {
        let mut o = craft(5.0);
        let t = tick(&mut o, kind, &phys, &flown(0.0, 0.0, 1.0));
        assert!(t.physics, "{kind:?}");
        let thrusters = if kind == Type::Plane { plane::THRUSTERS } else { hover::THRUSTERS };
        assert_eq!(t.gaps[0], thrusters, "{kind:?}");
        assert_eq!(&t.gaps[1..4], &[gap::SUSPENSION, gap::FLIPPED, gap::FUNCTIONS], "{kind:?}");
    }
}

#[test]
fn facing_left_yaws_left_and_facing_right_yaws_right() {
    for (kind, phys) in kinds() {
        let (mut left, mut right) = (craft(5.0), craft(5.0));
        tick(&mut left, kind, &phys, &flown(0.0, 60.0, 1.0));
        tick(&mut right, kind, &phys, &flown(0.0, -60.0, 1.0));
        assert!(pose(&left).angular[2] > 0.0, "{kind:?} {:?}", pose(&left));
        assert!(pose(&right).angular[2] < 0.0, "{kind:?} {:?}", pose(&right));
    }
}

#[test]
fn with_no_power_a_flying_vehicle_falls_as_a_body() {
    for (kind, phys) in kinds() {
        let mut o = craft(5.0);
        tick(&mut o, kind, &phys, &flown(1.0, 60.0, 0.0));
        let p = pose(&o);
        assert!(p.velocity[2] < 0.0, "{kind:?} {p:?}");
        assert_eq!((p.velocity[0], p.velocity[1], p.angular), (0.0, 0.0, [0.0; 3]), "{kind:?}");
    }
}

#[test]
fn a_lifepod_with_no_powered_points_falls_whatever_the_driver_does() {
    let pod = phys(1.0, false);
    let (mut idle, mut driven) = (craft(5.0), craft(5.0));
    tick(&mut idle, Type::Flying, &pod, &flown(0.0, 0.0, 0.0));
    tick(&mut driven, Type::Flying, &pod, &flown(1.0, 90.0, 1.0));
    assert_eq!(pose(&idle), pose(&driven));
    assert!(pose(&idle).velocity[2] < 0.0);
}

#[test]
fn the_banshee_speeds_up_along_its_forward_with_the_throttle() {
    let phys = phys(-1.0, true);
    let (mut idle, mut ahead) = (craft(5.0), craft(5.0));
    for _ in 0..10 {
        tick(&mut idle, Type::Flying, &phys, &flown(0.0, 0.0, 1.0));
        tick(&mut ahead, Type::Flying, &phys, &flown(1.0, 0.0, 1.0));
    }
    assert!(state(&ahead).speed > 0.0);
    assert!(pose(&ahead).velocity[0] > pose(&idle).velocity[0], "{:?} against {:?}", pose(&ahead), pose(&idle));
}

#[test]
fn the_banshees_turn_word_rises_toward_its_spin_and_falls_back() {
    let phys = phys(-1.0, true);
    let mut o = craft(5.0);
    // The word reads the spin the tick starts with: none on the first.
    tick(&mut o, Type::Flying, &phys, &flown(0.0, 90.0, 1.0));
    assert_eq!(state(&o).flight, 0.0);
    assert!(pose(&o).angular[2] > 0.0);
    // Spinning: the word rises, by at most 0.05 a tick.
    tick(&mut o, Type::Flying, &phys, &flown(0.0, 90.0, 1.0));
    let risen = state(&o).flight;
    assert!(risen > 0.0 && risen <= f32::from_bits(0x3d4c_cccd), "{risen}");
    // Held still, it falls.
    if let Some(p) = o.pose.as_mut() {
        p.angular = [0.0; 3];
    }
    tick(&mut o, Type::Flying, &phys, &flown(0.0, 0.0, 0.0));
    assert!(state(&o).flight < risen, "{} against {risen}", state(&o).flight);
}

#[test]
fn the_planes_lift_word_eases_to_its_share_and_the_thrust_word_is_zero_at_rest() {
    let phys = phys(4.0, false);
    for (crouch, jump, share) in [(false, false, 0.75), (true, false, 0.25), (false, true, 1.0)] {
        let mut o = craft(5.0);
        let input = Input { control: Control { crouch, jump, ..flown(0.0, 0.0, 1.0).control }, attached: false };
        tick(&mut o, Type::Plane, &phys, &input);
        assert_eq!(state(&o).hover, f32::from_bits(0x3d4c_cccd), "the first step, 0.05");
        for _ in 0..25 {
            tick(&mut o, Type::Plane, &phys, &input);
        }
        assert_eq!(state(&o).hover, share, "crouch {crouch} jump {jump}");
        assert_eq!(state(&o).flight, 0.0);
    }
}

#[test]
fn a_held_plane_runs_no_physics() {
    let phys = phys(4.0, false);
    let mut o = craft(5.0);
    if let Body::Vehicle(v) = &mut o.body {
        v.flags |= plane::HELD;
    }
    let before = pose(&o);
    let t = tick(&mut o, Type::Plane, &phys, &flown(1.0, 90.0, 1.0));
    assert!(!t.physics);
    assert_eq!(t.gaps[0], plane::THRUSTERS);
    assert_eq!(pose(&o), before);
    assert_eq!(state(&o).hover, 0.0);
    assert!(state(&o).flags & vehicle_flag::BRAKE == 0);
}

#[test]
fn an_ai_banshee_is_not_pitched_by_the_fixed_gun_pitch() {
    let phys = phys(-1.0, true);
    let mut w = words(Type::Flying);
    w.fixed_gun_pitch = 0.3;
    let run = |ai: bool| {
        let mut o = craft(5.0);
        let input = Input { control: Control { ai, ..flown(0.0, 0.0, 1.0).control }, attached: false };
        match vehicle::step(&mut o, &w, Some(&phys), &[], &input, &mut Plane::ground(0.0)) {
            Outcome::Ran(_) => pose(&o),
            Outcome::Unported(why) => panic!("{why}"),
        }
    };
    let (player, ai) = (run(false), run(true));
    // The player's facing is pitched up: the nose is turned toward it
    // (about left, negative); the AI's facing is level, no pitch.
    assert!(player.angular[1] < 0.0, "{player:?}");
    assert_eq!(ai.angular[1], 0.0, "{ai:?}");
}
