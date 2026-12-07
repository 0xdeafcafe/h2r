//! The tread control on an invented tank. Bit-for-bit agreement with
//! Halo 1 is the oracle's (`tests/h1_oracle_vehicle_tread.rs`); these pin
//! the shapes.

use h1_contract::physics::phys::{MassPoint, Phys, PoweredPoint};
use h1_contract::physics::vehicle::{Type, Vehicle};

use super::*;
use crate::physics::Pose;
use crate::physics::entry::Queued;
use crate::physics::record::Record;
use crate::state::{Body, H1Object, VehicleState};
use crate::vehicle::{self, Control, Input, Outcome, Tail, def_flag};
use h1_contract::physics::tail::TailWords;
use crate::world::Plane;

fn words() -> Vehicle {
    Vehicle {
        flags: def_flag::SPEED_WAKES | def_flag::TURN_WAKES,
        kind: Type::Tread,
        maximum_forward_speed: 0.25,
        maximum_reverse_speed: 0.125,
        speed_acceleration: 0.025,
        speed_deceleration: 0.05,
        maximum_left_turn: 0.0,
        maximum_right_turn: 0.0,
        wheel_circumference: 1.0,
        turn_rate: 0.0,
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
        mass: 10.0,
        relative_density: 1.0,
        density: 1.0,
        position,
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        friction_type: 0,
        friction_parallel_scale: 1.0,
        friction_perpendicular_scale: 1.0,
        radius: 0.25,
    }
}

/// A tank `phys`: four points at the corners, the left pair on the first
/// powered point and the right pair on the second (ground friction, flags
/// `0x1`, as the scorpion's).
fn phys() -> Phys {
    let tread = PoweredPoint { name: "t".into(), flags: 1, antigravity: [0.0; 6] };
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
        powered: vec![tread.clone(), tread],
        points: vec![
            point([1.0, 0.5, 0.0], 0),
            point([-1.0, 0.5, 0.0], 0),
            point([1.0, -0.5, 0.0], 1),
            point([-1.0, -0.5, 0.0], 1),
        ],
    }
}

fn upright(z: f32) -> Pose {
    Pose { position: [0.0, 0.0, z], velocity: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], angular: [0.0; 3] }
}

fn tank() -> H1Object {
    H1Object {
        handle: 0x0001_0001,
        entry: 0xe100_000b,
        force: [0.0; 3],
        torque: [0.0; 3],
        flags: 0,
        pose: Some(upright(0.2)),
        body: Body::Vehicle(VehicleState::at_rest(4)),
    }
}

fn state(o: &H1Object) -> &VehicleState {
    let Body::Vehicle(v) = &o.body else { panic!("a vehicle") };
    v
}

/// The driver facing `degrees` left of +x.
fn driving(throttle: f32, degrees: f32, jump: bool) -> Input {
    let r = degrees.to_radians();
    Input { control: Control { throttle: [throttle, 0.0], facing: [r.cos(), r.sin(), 0.0], jump, ..Control::default() }, ..Input::default() }
}

fn tick(o: &mut H1Object, input: &Input) -> Tail {
    match vehicle::step(o, &words(), &TailWords::default(), Some(&phys()), &[], input, &mut Plane::ground(0.0)) {
        Outcome::Ran(t) => t,
        Outcome::Unported(why) => panic!("the step ran: {why}"),
    }
}

#[test]
fn the_treads_are_the_speed_less_and_plus_the_turn() {
    assert_eq!(treads(0.5, 0.25), [0.25, 0.75]);
    // Turning in place: the treads run opposite ways.
    assert_eq!(treads(0.0, 0.5), [-0.5, 0.5]);
    assert_eq!(treads(0.25, 0.0), [0.25, 0.25]);
    // Each is one chain rounded once.
    let (s, t) = (0.1f32, 0.3f32);
    assert_eq!(treads(s, t), [(f64::from(s) - f64::from(t)) as f32, (f64::from(t) + f64::from(s)) as f32]);
}

#[test]
fn the_tread_inputs_drive_each_point_straight_ahead() {
    let [l, r] = inputs([-0.25, 0.75]);
    assert_eq!(l.scales, [-0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(r.scales, [0.75, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!((l.orientation, r.orientation), ([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]));
}

/// The tread control against the physics entry called by hand with its
/// inputs: the same pose, records and flags, each tread's travel moved by
/// its own speed and the wheeled travel left; a `phys` with another
/// powered point count gets no inputs.
#[test]
fn the_tread_control_runs_the_entry_with_its_inputs() {
    let mut one = phys();
    one.powered.truncate(1);
    for p in one.points.iter_mut() {
        p.powered = 0;
    }
    for (p, powered) in [(phys(), true), (one, false)] {
        let w = words();
        let mut state = VehicleState::at_rest(p.points.len());
        (state.speed, state.turn, state.travel) = (0.25, 0.5, [0.125, 0.5, 0.75]);
        let (mut pose, mut queued) = (upright(0.2), Queued::default());
        let mut records = vec![Record::default(); p.points.len()];
        let flags = tread(&mut vehicle::Pieces {
            handle: 1,
            pose: &mut pose,
            queued: &mut queued,
            state: &mut state,
            words: &w,
            phys: &p,
            materials: &[],
            angle: 0.0,
            flags: 0,
            control: &Control::default(),
            records: &mut records,
            world: &mut Plane::ground(0.0),
            markers: &[],
            jet_markers: &[],
            tail: &TailWords::default(),
            events: &mut Vec::new(),
        })
        .unwrap();
        // Left -0.25 from 0.5, right 0.75 from 0.75 (wrapped at 1).
        assert_eq!(state.travel, [0.125, 0.25, 0.5]);

        let (mut by_hand, mut q) = (upright(0.2), Queued::default());
        let mut r = vec![Record::default(); p.points.len()];
        let mut inputs = inputs([-0.25, 0.75]);
        let args = Inputs { powered: powered.then_some(&mut inputs[..]), ..Inputs::default() };
        let motion = entry::entry(1, &mut by_hand, &mut q, &p, &[], args, &mut r, &mut Plane::ground(0.0)).unwrap();
        assert_eq!((pose, records, flags), (by_hand, r, motion.flags));
    }
}

/// The step picks the tread control for type 0 and runs it with the
/// common tail: a tank whose definition names nothing hands no events.
#[test]
fn the_step_runs_a_tank() {
    assert!(vehicle::control(Type::Tread).is_ok());
    let mut o = tank();
    let tail = tick(&mut o, &driving(0.0, 0.0, false));
    assert!(tail.physics);
    assert_eq!(tail.events, vec![]);
}

/// Full throttle straight ahead: the speed reaches the top speed, both
/// treads run at it and the tank drives along +x.
#[test]
fn full_throttle_drives_forward_at_the_top_speed() {
    let mut o = tank();
    for _ in 0..30 {
        tick(&mut o, &driving(1.0, 0.0, false));
    }
    let s = state(&o);
    assert_eq!((s.speed, s.turn), (0.25, 0.0), "the top speed, no turn");
    assert_eq!(s.travel[1], s.travel[2], "both treads alike");
    assert_eq!(s.travel[0], 0.0, "the wheeled travel is not the tank's");
    let pose = o.pose.unwrap();
    assert!(pose.velocity[0] > 0.0 && pose.position[0] > 0.0, "it drives along +x: {pose:?}");
}

/// A little throttle with the driver facing behind on the left: the speed
/// ramps toward the throttle and the turn, at twice the rate, toward the
/// top speed (the facing past a right angle), so the turn passes the speed
/// on the first tick, the left tread runs backward, the right forward, and
/// the tank yaws left.
#[test]
fn a_tank_turns_nearly_in_place_toward_the_facing() {
    let mut o = tank();
    let input = driving(0.1, 120.0, false);
    tick(&mut o, &input);
    let s = state(&o);
    assert_eq!((s.speed, s.turn), (0.025, 0.05), "a tick of each ramp");
    let [left, right] = treads(s.speed, s.turn);
    assert!(left < 0.0 && right > 0.0, "{left} {right}");
    // The first yaw the treads give is to the left.
    let mut yaw = 0.0;
    for _ in 0..30 {
        yaw = o.pose.unwrap().angular[2];
        if yaw != 0.0 {
            break;
        }
        tick(&mut o, &input);
    }
    assert!(yaw > 0.0, "it yaws left: {:?}", o.pose);
}

/// The brake (jump) at speed ramps the speed to 0 by the deceleration, and
/// with the speed at 0 the turn ramps to 0 too.
#[test]
fn the_brake_stops_the_treads() {
    let mut o = tank();
    for _ in 0..20 {
        tick(&mut o, &driving(1.0, 30.0, false));
    }
    assert_eq!(state(&o).speed, 0.25);
    for _ in 0..20 {
        tick(&mut o, &driving(0.0, 30.0, true));
    }
    let s = state(&o);
    assert_eq!((s.speed, s.turn), (0.0, 0.0));
}
