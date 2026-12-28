//! The vehicle step's head, ramps, turret, common tail and end on
//! invented words.
//! Bit-for-bit agreement with Halo 1 is the oracle's
//! (`tests/h1_oracle_vehicle.rs`); these pin the shapes.

use h1_contract::physics::phys::{MassPoint, Phys};
use h1_contract::physics::vehicle::{Type, Vehicle};

use super::ramp::{self, Words};
use super::*;
use crate::state::Body;
use crate::world::Plane;

fn words(kind: Type) -> Vehicle {
    Vehicle {
        flags: 0,
        kind,
        maximum_forward_speed: 1.0,
        maximum_reverse_speed: 0.5,
        speed_acceleration: 0.25,
        speed_deceleration: 0.5,
        maximum_left_turn: 30.0,
        maximum_right_turn: -30.0,
        wheel_circumference: 1.0,
        turn_rate: 90.0,
        blur_speed: 0.75,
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

/// A definition whose tail names nothing.
fn bare() -> TailWords {
    TailWords::default()
}

fn upright(z: f32) -> Pose {
    Pose { position: [0.0, 0.0, z], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

fn point(radius: f32) -> MassPoint {
    MassPoint {
        name: "p".into(),
        powered: -1,
        node: 0,
        flags: 0,
        relative_mass: 1.0,
        mass: 10.0,
        relative_density: 1.0,
        density: 1.0,
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        friction_type: 0,
        friction_parallel_scale: 1.0,
        friction_perpendicular_scale: 1.0,
        radius,
    }
}

fn phys() -> Phys {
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
        points: vec![point(0.1)],
    }
}

fn object(points: usize, z: f32) -> H1Object {
    H1Object {
        handle: 0x0001_0001,
        entry: 0xe100_0007,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(upright(z)),
        body: Body::Vehicle(VehicleState::at_rest(points)),
    }
}

fn state(o: &H1Object) -> &VehicleState {
    let Body::Vehicle(v) = &o.body else { panic!("a vehicle") };
    v
}

fn ran(o: Outcome) -> Tail {
    match o {
        Outcome::Ran(t) => t,
        Outcome::Unported(why) => panic!("the step ran: {why}"),
    }
}

const RATE: Words = Words { max: 1.0, min: 1.0, acceleration: 0.1, deceleration: 0.2 };

#[test]
fn accelerate_raises_by_the_acceleration_and_brakes_by_the_deceleration() {
    let mut v = 0.0;
    ramp::accelerate(&mut v, &RATE, 1.0);
    assert_eq!(v, 0.1);
    // Below minus the deceleration a raise is the deceleration.
    let mut v = -0.5;
    ramp::accelerate(&mut v, &RATE, 1.0);
    assert_eq!(v, (f64::from(0.2f32) + -0.5) as f32);
    // At most `|a| * max`.
    let mut v = 0.95;
    ramp::accelerate(&mut v, &RATE, 1.0);
    assert_eq!(v, 1.0);
    // Zero leaves it.
    let mut v = 0.3;
    ramp::accelerate(&mut v, &RATE, 0.0);
    assert_eq!(v, 0.3);
}

#[test]
fn a_speed_ramp_with_no_deceleration_never_leaves_zero_as_0x80c10_does() {
    // From 0 the raise is `deceleration + 0` once `-deceleration` is not
    // below the value (`-0 < 0` is false): a vehicle whose deceleration
    // word is 0 keeps its speed word at 0 whatever the throttle.
    let w = Words { max: 1.0, min: 1.0, acceleration: 0.1, deceleration: 0.0 };
    let mut v = 0.0;
    for _ in 0..10 {
        ramp::toward(&mut v, &w, 1.0, 1.0);
    }
    assert_eq!(v, 0.0);
    let ok = Words { deceleration: 0.2, ..w };
    ramp::toward(&mut v, &ok, 1.0, 1.0);
    assert_eq!(v, 0.1);
}

#[test]
fn toward_reaches_the_target_and_stops_on_it() {
    let mut v = 0.0;
    assert!(!ramp::toward(&mut v, &RATE, 0.25, 1.0));
    assert!(!ramp::toward(&mut v, &RATE, 0.25, 1.0));
    assert!(ramp::toward(&mut v, &RATE, 0.25, 1.0));
    assert_eq!(v, 0.25);
    // From above, by the deceleration.
    let mut v = 0.5;
    let mut ticks = 0;
    while !ramp::toward(&mut v, &RATE, 0.0, 1.0) {
        ticks += 1;
    }
    assert_eq!((v, ticks), (0.0, 2));
    // Already there.
    let mut v = 0.75;
    assert!(ramp::toward(&mut v, &RATE, 0.75, 1.0));
}

#[test]
fn step_toward_steps_clamps_and_wraps() {
    let range = Words { max: 1.0, min: -1.0, acceleration: 0.0, deceleration: 0.0 };
    let mut v = 0.0;
    assert!(!ramp::step_toward(&mut v, &range, false, 0.5, 0.2));
    assert!(!ramp::step_toward(&mut v, &range, false, 0.5, 0.2));
    assert!(ramp::step_toward(&mut v, &range, false, 0.5, 0.2));
    assert_eq!(v, 0.5);
    // A target past the range: clamped, not there.
    let mut v = 0.9;
    assert!(!ramp::step_toward(&mut v, &range, false, 2.0, 0.2));
    assert_eq!(v, 1.0);
    // With wrap, the short way round.
    let mut v = 0.9;
    assert!(ramp::step_toward(&mut v, &range, true, -0.9, 0.2));
    assert_eq!(v, -0.9);
}

#[test]
fn the_facing_angle_is_about_up_toward_left() {
    let pose = upright(0.0);
    let a = facing_angle(&pose, [0.0, 1.0, 0.0]);
    assert!((a - std::f32::consts::FRAC_PI_2).abs() < 1e-6, "{a}");
    assert_eq!(facing_angle(&pose, [1.0, 0.0, 0.0]), 0.0);
    assert!(facing_angle(&pose, [0.0, -1.0, 0.0]) < 0.0);
}

#[test]
fn the_head_sets_crouch_and_brake_from_the_control() {
    let w = words(Type::Turret);
    let mut s = VehicleState::at_rest(0);
    let (mut pose, mut flags) = (upright(0.0), 0);
    let c = Control { crouch: true, jump: true, facing: [1.0, 0.0, 0.0], ..Control::default() };
    head(&mut s, &w, &mut pose, &mut flags, &c);
    assert_eq!(s.flags, vehicle_flag::CROUCH | vehicle_flag::BRAKE);
    head(&mut s, &w, &mut pose, &mut flags, &Control { facing: [1.0, 0.0, 0.0], ..Control::default() });
    assert_eq!(s.flags, 0);

    // Throttle against the speed brakes with the definition's flag.
    let mut w = words(Type::Turret);
    w.flags = def_flag::OPPOSITE_BRAKES;
    s.speed = 0.5;
    let c = Control { throttle: [-1.0, 0.0], facing: [1.0, 0.0, 0.0], ..Control::default() };
    head(&mut s, &w, &mut pose, &mut flags, &c);
    assert_eq!(s.flags & vehicle_flag::BRAKE, vehicle_flag::BRAKE);
    // The brake runs the speed toward 0 and leaves the slide.
    assert_eq!(s.speed, 0.0);
}

#[test]
fn the_head_turns_within_the_limits_at_the_turn_rate() {
    let w = words(Type::Wheeled);
    let mut s = VehicleState::at_rest(0);
    let (mut pose, mut flags) = (upright(0.0), 0);
    let c = Control { facing: [0.0, 1.0, 0.0], ..Control::default() };
    let angle = head(&mut s, &w, &mut pose, &mut flags, &c);
    assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    // 90 degrees a second: 3 degrees a tick.
    assert!((s.turn - 3f32.to_radians()).abs() < 1e-6, "{}", s.turn);
    for _ in 0..20 {
        head(&mut s, &w, &mut pose, &mut flags, &c);
    }
    // Held at the 30 degree limit.
    assert!((s.turn - 30f32.to_radians()).abs() < 1e-6, "{}", s.turn);
}

#[test]
fn a_moving_input_wakes_the_physics_by_the_definitions_flags() {
    let mut w = words(Type::Turret);
    let mut s = VehicleState::at_rest(0);
    let (mut pose, mut flags) = (upright(0.0), object_flag::REST);
    let c = Control { throttle: [1.0, 0.0], facing: [1.0, 0.0, 0.0], ..Control::default() };
    head(&mut s, &w, &mut pose, &mut flags, &c);
    assert_eq!(flags, object_flag::REST, "no wake flag");
    w.flags = def_flag::SPEED_WAKES;
    head(&mut s, &w, &mut pose, &mut flags, &c);
    assert_eq!(flags, 0);
    // The driver's power wakes with its flag.
    let mut s = VehicleState::at_rest(0);
    w.flags = def_flag::DRIVER_POWER_WAKES;
    flags = object_flag::REST;
    head(&mut s, &w, &mut pose, &mut flags, &Control { power: [0.5, 0.0], facing: [1.0, 0.0, 0.0], ..Control::default() });
    assert_eq!(flags, 0);
}

#[test]
fn a_flipped_vehicle_is_righted_for_thirty_ticks_at_most() {
    let w = words(Type::Wheeled);
    let mut s = VehicleState::at_rest(0);
    s.flags = vehicle_flag::FLIPPING;
    s.flip_kind = 1;
    // On its side: up along y.
    let mut pose = Pose { up: [0.0, 1.0, 0.0], velocity: [0.5, 0.0, 0.0], ..upright(0.0) };
    let mut flags = object_flag::REST;
    head(&mut s, &w, &mut pose, &mut flags, &Control { facing: [1.0, 0.0, 0.0], ..Control::default() });
    // About forward, at the least flipping speed (the up's z is 0), kind 1's sign.
    assert_eq!(pose.angular, [-0.3, 0.0, 0.0]);
    assert_eq!(pose.velocity, [0.5, 0.0, 0.0]);
    assert_eq!((s.flip_ticks, flags), (1, 0));

    s.flip_ticks = 30;
    head(&mut s, &w, &mut pose, &mut flags, &Control { facing: [1.0, 0.0, 0.0], ..Control::default() });
    assert_eq!((s.flags & vehicle_flag::FLIPPING, s.flip_kind, s.flip_ticks), (0, 0, 0));
}

#[test]
fn a_tank_being_righted_keeps_its_velocity_along_its_forward() {
    let w = words(Type::Tread);
    let mut s = VehicleState::at_rest(0);
    s.flags = vehicle_flag::FLIPPING;
    s.flip_kind = 3;
    let mut pose = Pose { up: [0.0, 1.0, 0.0], velocity: [0.5, 0.25, -0.125], ..upright(0.0) };
    let mut flags = 0;
    head(&mut s, &w, &mut pose, &mut flags, &Control { facing: [1.0, 0.0, 0.0], ..Control::default() });
    assert_eq!(pose.velocity, [0.5, 0.0, 0.0]);
    // Kind 3: about `forward x up` (z), the other sign.
    assert_eq!(pose.angular, [0.0, 0.0, -0.3]);
}

#[test]
fn an_unported_type_is_its_slices_gap_and_changes_nothing() {
    let (kind, gap) = (Type::Boat, BOAT);
    let mut o = object(0, 1.0);
    let before = o.clone();
    let input = Input { control: Control { jump: true, ..Control::default() }, ..Input::default() };
    assert_eq!(step(&mut o, &words(kind), &bare(), None, &[], &input, &mut Plane::ground(0.0)), Outcome::Unported(gap));
    assert_eq!(o, before);
}

#[test]
fn an_attached_vehicle_stops_and_wakes() {
    let mut o = object(0, 1.0);
    o.flags = object_flag::REST;
    o.pose.as_mut().unwrap().velocity = [1.0, 2.0, 3.0];
    o.pose.as_mut().unwrap().angular = [0.5, 0.0, 0.0];
    let input = Input { attached: true, ..Input::default() };
    let graph = TailWords { graph: true, ..bare() };
    let tail = ran(step(&mut o, &words(Type::Turret), &graph, Some(&phys()), &[], &input, &mut Plane::ground(0.0)));
    // `0x39c64`: the pose words and the animation, as the end of every
    // path.
    let posed = StepEvent::Pose {
        steering: 0.0,
        speed: 0.0,
        slide: 0.0,
        thrust: 0.0,
        brake: 0.0,
        treads: [0.0; 2],
        hover: 0.0,
        flight: 0.0,
        engine: 0.0,
        gear: 0,
        suspension: vec![],
    };
    assert_eq!(tail, Tail { events: vec![posed, StepEvent::Animate], physics: false });
    let pose = o.pose.unwrap();
    assert_eq!((pose.velocity, pose.angular, o.flags), ([0.0; 3], [0.0; 3], 0));
}

#[test]
fn a_tick_that_ran_the_entry_notes_the_rest_tests_inputs_for_the_report() {
    let mut o = object(1, 5.0);
    o.handle = 0xe9_0002;
    ran(step(&mut o, &words(Type::Turret), &bare(), Some(&phys()), &[], &Input::default(), &mut Plane::ground(0.0)));
    let rest = crate::reconcile::noted(0xe9_0002).expect("noted").rest;
    // One point in the air: not on the ground, falling a little.
    assert_eq!((rest.points, rest.ground, rest.foreign), (1, 0, 0));
    assert!(rest.v2 > 0.0, "{rest:?}");
}

#[test]
fn a_turret_in_the_air_falls_through_the_physics_entry() {
    let mut o = object(1, 5.0);
    o.force = [0.5, 0.0, 0.0];
    let tail = ran(step(&mut o, &words(Type::Turret), &bare(), Some(&phys()), &[], &Input::default(), &mut Plane::ground(0.0)));
    assert!(tail.physics);
    assert_eq!(tail.events, vec![]);
    // `0x35630`: in the air, the air ticks count and the ground ticks are 0.
    assert_eq!((state(&o).air_ticks, state(&o).ground_ticks), (1, 0));
    let pose = o.pose.unwrap();
    assert!(pose.velocity[2] < 0.0 && pose.position[2] < 5.0, "it falls: {pose:?}");
    // The entry took the queued force.
    assert_eq!((o.force, o.torque), ([0.0; 3], [0.0; 3]));
    assert_eq!(o.flags & object_flag::REST, 0);
    assert!(!state(&o).points[0].grounded());
}

#[test]
fn a_turret_at_rest_or_without_phys_skips_the_physics() {
    let mut o = object(0, 1.0);
    o.flags = object_flag::REST;
    let before = o.pose;
    let tail = ran(step(&mut o, &words(Type::Turret), &bare(), Some(&phys()), &[], &Input::default(), &mut Plane::ground(0.0)));
    assert_eq!(tail, Tail { events: vec![], physics: false });
    assert_eq!(o.pose, before);

    // The rest timer runs the coast (`0x39b9c`): a tick of it, moved by
    // the damped velocity.
    if let Body::Vehicle(v) = &mut o.body {
        v.rest_ticks = 3;
    }
    o.pose.as_mut().unwrap().velocity = [1.0, 0.0, 0.0];
    let tail = ran(step(&mut o, &words(Type::Turret), &bare(), None, &[], &Input::default(), &mut Plane::ground(0.0)));
    assert_eq!(tail, Tail { events: vec![], physics: false });
    assert_eq!(state(&o).rest_ticks, 2);
    let k = f32::from_bits(0x3f55_c28f);
    assert_eq!((o.pose.unwrap().velocity[0], o.pose.unwrap().position[0]), (k, k));
}

/// The events without the pose words ([`pose_words_follow_halo_1s_vehicle_pose`]).
fn unposed(events: Vec<StepEvent>) -> Vec<StepEvent> {
    events.into_iter().filter(|e| !matches!(e, StepEvent::Pose { .. })).collect()
}

#[test]
fn pose_words_follow_halo_1s_vehicle_pose() {
    // `0x36500`: the turn, the speed and the wheels' travel, the back
    // wheels' (the brake word, no Halo 1 slot) the front's; the treads'
    // travel for Halo 2's tread words. The suspension keeps the graph's entries:
    // entry 1 has no animation and entry 2's mass point is not powered,
    // so the converted graph holds entries 0 and 3, in that order.
    let mut o = object(0, 1.0);
    if let Body::Vehicle(v) = &mut o.body {
        v.turn = 0.25;
        v.speed = 0.5;
        v.slide = 0.125;
        v.hover = 0.375;
        v.flight = 0.625;
        v.travel = [0.75, 0.5, 0.125];
        v.suspension = [10, 20, 30, 40, 50, 0, 0, 0];
    }
    let entry = |point: i16, animation: i16| Suspension { point, animation, extension: -0.5, compression: 0.25 };
    let t = TailWords {
        graph: true,
        suspension: vec![entry(0, 1), entry(0, -1), entry(1, 2), entry(0, 3)],
        ..bare()
    };
    let mut p = phys();
    p.points[0].powered = 0;
    let mut unpowered = p.points[0].clone();
    unpowered.powered = -1;
    p.points.push(unpowered);
    // Attached: the step goes straight to its end (`0x394a1`).
    let input = Input { attached: true, ..Input::default() };
    let tail = ran(step(&mut o, &words(Type::Turret), &t, Some(&p), &[], &input, &mut Plane::ground(0.0)));
    // The speed and slide a second's: 0.5 a tick is 15. The engine is the
    // speed over the larger limit (1), in the one gear.
    let posed = StepEvent::Pose {
        steering: 0.25,
        speed: 15.0,
        slide: 3.75,
        thrust: 0.75,
        brake: 0.75,
        treads: [0.5, 0.125],
        hover: 0.375,
        flight: 0.625,
        engine: 0.5,
        gear: 0,
        suspension: vec![10, 40],
    };
    assert_eq!(tail.events, vec![posed.clone(), StepEvent::Animate]);

    // A flier's flight word is Halo 2's thrust by the driver's power: 0
    // empty, half at half power.
    for (power, want) in [(0.0, 0.0), (0.5, 0.3125)] {
        let input = Input { attached: true, control: Control { power: [power, 0.0], ..Control::default() }, ..Input::default() };
        let tail = ran(step(&mut o, &words(Type::Flying), &t, Some(&p), &[], &input, &mut Plane::ground(0.0)));
        let Some(StepEvent::Pose { flight, .. }) = tail.events.first() else { panic!("a pose: {:?}", tail.events) };
        assert_eq!(*flight, want);
    }

    // No graph, no pose and no animation.
    let tail = ran(step(&mut o, &words(Type::Turret), &bare(), Some(&p), &[], &input, &mut Plane::ground(0.0)));
    assert_eq!(tail.events, vec![]);
}

#[test]
fn the_end_follows_the_blur_speed_and_names_the_rider_damage() {
    let mut o = object(0, 1.0);
    if let Body::Vehicle(v) = &mut o.body {
        v.speed = 0.875;
    }
    // No acceleration: the speed holds.
    let mut w = words(Type::Turret);
    w.speed_acceleration = 0.0;
    w.speed_deceleration = 0.0;
    w.flags = def_flag::KILLS_RIDERS;
    // Falling at 1 past a terminal velocity of 0.5: `-0.5 > -1`.
    o.pose.as_mut().unwrap().velocity = [0.0, 0.0, -1.0];
    let t = TailWords { graph: true, rider_damage: true, terminal_velocity: 0.5, ..bare() };
    let tail = ran(step(&mut o, &w, &t, None, &[], &Input::default(), &mut Plane::ground(0.0)));
    assert_eq!(unposed(tail.events), vec![StepEvent::RiderDamage, StepEvent::Animate, StepEvent::Blur { on: true }]);
    assert_eq!(state(&o).flags & vehicle_flag::BLUR, vehicle_flag::BLUR);
    let tail = ran(step(&mut o, &w, &t, None, &[], &Input::default(), &mut Plane::ground(0.0)));
    assert_eq!(unposed(tail.events), vec![StepEvent::RiderDamage, StepEvent::Animate], "no change, no call");

    // Falling at exactly the terminal velocity is not past it; the
    // globals naming no rider damage, or the definition's bit clear, is
    // none either.
    o.pose.as_mut().unwrap().velocity = [0.0, 0.0, -0.5];
    let tail = ran(step(&mut o, &w, &t, None, &[], &Input::default(), &mut Plane::ground(0.0)));
    assert_eq!(unposed(tail.events), vec![StepEvent::Animate]);
    o.pose.as_mut().unwrap().velocity = [0.0, 0.0, -1.0];
    let none = TailWords { rider_damage: false, ..t.clone() };
    assert_eq!(unposed(ran(step(&mut o, &w, &none, None, &[], &Input::default(), &mut Plane::ground(0.0))).events), vec![StepEvent::Animate]);
    let off = Vehicle { flags: 0, ..w.clone() };
    assert_eq!(unposed(ran(step(&mut o, &off, &t, None, &[], &Input::default(), &mut Plane::ground(0.0))).events), vec![StepEvent::Animate]);

    // Slowing under the blur speed turns it off.
    if let Body::Vehicle(v) = &mut o.body {
        v.speed = 0.5;
    }
    assert_eq!(ran(step(&mut o, &off, &bare(), None, &[], &Input::default(), &mut Plane::ground(0.0))).events, vec![StepEvent::Blur { on: false }]);
    assert_eq!(state(&o).flags & vehicle_flag::BLUR, 0);
}

#[test]
fn the_ceiling_springs_the_vertical_velocity_back() {
    let mut pose = upright(12.0);
    ceiling(&mut pose, 1.0, (0.0, 10.0));
    // (2 * 1/64 + 0 * 1/16) down.
    assert_eq!(pose.velocity[2], -0.03125);
    let mut pose = upright(-1.0);
    ceiling(&mut pose, 0.5, (1.0, 0.0));
    assert_eq!(pose.velocity[2], 0.015625);
    // No limits, no change.
    let mut pose = upright(100.0);
    ceiling(&mut pose, 1.0, (0.0, 0.0));
    assert_eq!(pose.velocity[2], 0.0);
}

/// A wheeled `phys`: four points at the corners, radius 0.25, the two at
/// the front powered (ground friction, flags `0x1`, as the warthog's).
fn wheeled_phys() -> Phys {
    use h1_contract::physics::phys::PoweredPoint;
    let corner = |x: f32, y: f32, powered: i16| MassPoint { position: [x, y, 0.0], powered, ..point(0.25) };
    let wheel = PoweredPoint { name: "w".into(), flags: 1, antigravity: [0.0; 6] };
    Phys {
        powered: vec![wheel.clone(), wheel],
        points: vec![corner(1.0, 0.5, 0), corner(1.0, -0.5, 1), corner(-1.0, 0.5, -1), corner(-1.0, -0.5, -1)],
        ..phys()
    }
}

#[test]
fn the_travel_wraps_within_the_circumference() {
    let mut t = 0.75;
    wheeled::travel(&mut t, 0.5, 1.0);
    assert_eq!(t, 0.25);
    // Backward past 0: one circumference added.
    let mut t = 0.25;
    wheeled::travel(&mut t, -0.5, 1.0);
    assert_eq!(t, 0.75);
    // `fmod` keeps the dividend's sign, so -0 stays -0 and is not below 0.
    let mut t = 0.5;
    wheeled::travel(&mut t, -1.5, 1.0);
    assert_eq!(t.to_bits(), (-0.0f32).to_bits());
    // The sum is stored before the remainder.
    let mut t = 0.1;
    wheeled::travel(&mut t, 2.0, 0.75);
    assert_eq!(t, (f64::from((f64::from(2.0f32) + f64::from(0.1f32)) as f32) % f64::from(0.75f32)) as f32);
}

#[test]
fn the_wheeled_inputs_steer_both_points_by_half_the_turn() {
    let [a, b] = wheeled::inputs(0.5, 0.0);
    assert_eq!(a.orientation, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(b.orientation.map(f32::to_bits), [0.0f32, 0.0, -0.0, 1.0].map(f32::to_bits));
    assert_eq!(a.scales, [0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(b.scales, a.scales);

    let [a, b] = wheeled::inputs(-0.25, 0.5);
    assert_eq!((a.scales[0], b.scales[0]), (-0.25, -0.25));
    // `sin` and `cos` of 0.25, the second point the other way.
    assert!((a.orientation[2] - 0.25f32.sin()).abs() < 1e-6 && (a.orientation[3] - 0.25f32.cos()).abs() < 1e-6);
    assert_eq!(b.orientation[2], -a.orientation[2]);
    assert_eq!(b.orientation[3], a.orientation[3]);
    assert_eq!((a.orientation[0], a.orientation[1]), (0.0, 0.0));
}

/// The wheeled control against the physics entry called by hand with its
/// inputs: the same pose, records and flags; a `phys` with another powered
/// point count gets no inputs.
#[test]
fn the_wheeled_control_runs_the_entry_with_its_inputs() {
    for (p, powered) in [(wheeled_phys(), true), (phys(), false)] {
        let w = words(Type::Wheeled);
        let mut state = VehicleState::at_rest(p.points.len());
        (state.speed, state.turn, state.travel) = (0.5, 0.25, [0.75, 0.0, 0.0]);
        let (mut pose, mut queued) = (upright(0.2), entry::Queued::default());
        let mut records = vec![Record::default(); p.points.len()];
        let flags = wheeled::wheeled(&mut Pieces {
            handle: 1,
            flags: 0,
            pose: &mut pose,
            queued: &mut queued,
            state: &mut state,
            words: &w,
            phys: &p,
            materials: &[],
            angle: 0.0,
            control: &Control::default(),
            records: &mut records,
            world: &mut Plane::ground(0.0),
            markers: &[],
            jet_markers: &[],
            tail: &bare(),
            events: &mut Vec::new(),
        })
        .unwrap();
        assert_eq!(state.travel, [0.25, 0.0, 0.0]);

        let (mut by_hand, mut q) = (upright(0.2), entry::Queued::default());
        let mut r = vec![Record::default(); p.points.len()];
        let mut inputs = wheeled::inputs(0.5, 0.25);
        let args = Inputs { powered: powered.then_some(&mut inputs[..]), ..Inputs::default() };
        let motion = entry::entry(1, &mut by_hand, &mut q, &p, &[], args, &mut r, &mut Plane::ground(0.0)).unwrap();
        assert_eq!((pose, records, flags), (by_hand, r, motion.flags));
    }
}

#[test]
fn a_wheeled_vehicle_under_throttle_drives_forward() {
    let p = wheeled_phys();
    let mut o = object(p.points.len(), 0.2);
    let w = Vehicle { flags: def_flag::SPEED_WAKES, ..words(Type::Wheeled) };
    let input = Input { control: Control { throttle: [1.0, 0.0], facing: [1.0, 0.0, 0.0], ..Control::default() }, ..Input::default() };
    for _ in 0..30 {
        let tail = ran(step(&mut o, &w, &bare(), Some(&p), &[], &input, &mut Plane::ground(0.0)));
        assert!(tail.physics);
    }
    let pose = o.pose.unwrap();
    assert!(pose.velocity[0] > 0.0 && pose.position[0] > 0.0, "it drives along +x: {pose:?}");
    assert_eq!(state(&o).speed, 1.0, "the top speed");
    let t = state(&o).travel[0];
    assert!((0.0..1.0).contains(&t), "within the circumference: {t}");
}

#[test]
fn a_stationary_graph_without_speed_limits_gets_a_finite_engine_weight() {
    let v = Vehicle { maximum_forward_speed: 0.0, maximum_reverse_speed: 0.0, ..words(Type::Turret) };
    let event = pose(&VehicleState::at_rest(0), &v, &bare(), None, (&upright(0.0), 0.0, 0.0));
    let StepEvent::Pose { engine, .. } = event else { panic!("missing pose") };
    assert_eq!(engine, 0.0);
}
