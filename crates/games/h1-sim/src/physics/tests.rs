//! The staged path's pieces and the single routine on invented tags with
//! retail's constants. Bit-for-bit agreement with Halo 1 is the oracle's
//! (`tests/h1_oracle_kernels.rs`, `tests/h1_oracle_entry.rs`); these pin
//! the shapes.

use h1_contract::physics::phys::{MassPoint, Phys, PoweredPoint};

use super::entry;
use super::forces::{self, NO_WATER, ramp};
use super::frame::Frame;
use super::integrate::{self, turn};
use super::matrix::{Matrix, apply3, basis, mul3, transpose3};
use super::record::{Record, flag};
use super::single::{self, ICE, rotate};
use super::{GRAVITY, Pose, Powered};
use crate::world::{Contact, Hit, Plane, World};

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

#[test]
fn the_world_inverse_inertia_of_an_upright_body_is_its_own() {
    let i = [0.5, 0.0, 0.0, 0.0, 0.25, 0.0, 0.0, 0.0, 0.125];
    let r = basis([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    assert_eq!(r, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    assert_eq!(mul3(&transpose3(&r), &mul3(&i, &r)), i);
    assert_eq!(apply3(&i, [2.0, 4.0, 8.0]), [1.0, 1.0, 1.0]);
}

#[test]
fn a_turn_about_up_swings_forward() {
    let quarter = std::f32::consts::FRAC_PI_2;
    let (f, u) = turn([0.0, 0.0, quarter], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    assert!(f[0].abs() < 1e-6 && (f[1] - 1.0).abs() < 1e-6, "forward turns to +y: {f:?}");
    assert_eq!(u, [0.0, 0.0, 1.0]);
    assert_eq!(turn([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), "no turn copies");
}

#[test]
fn a_body_in_the_air_falls_by_its_force() {
    let p = phys(vec![point([0.0; 3], 0.1)]);
    let mut pose = at(5.0);
    let records = vec![Record { position: [0.0, 0.0, 5.0], ..Record::default() }];
    let m = integrate::integrate(&p, &mut pose, [0.0, 0.0, -2.0], [0.0; 3], &records, &Plane::ground(0.0)).unwrap();
    assert_eq!(pose.velocity, [0.0, 0.0, -0.1]);
    assert_eq!(pose.position, [0.0, 0.0, 4.9]);
    assert_eq!(m, integrate::Motion { hits: 0, flags: 0 });
}

#[test]
fn a_move_through_the_ground_stops_short_of_it() {
    let p = phys(vec![point([0.0; 3], 0.1)]);
    let mut pose = at(0.05);
    pose.velocity = [0.0, 0.0, -0.1];
    let records = vec![Record { position: [0.0, 0.0, 0.05], ..Record::default() }];
    let m = integrate::integrate(&p, &mut pose, [0.0; 3], [0.0; 3], &records, &Plane::ground(0.0)).unwrap();
    // The first pass hits at t = 0.5 and keeps 0.42 of the normal speed's
    // loss; the second pass's shorter move clears the plane, and the mask
    // is the last pass's.
    assert_eq!(m.hits, 0);
    assert!(pose.position[2] > 0.0 && pose.position[2] < 0.05, "short of the plane: {:?}", pose.position);
    assert!(pose.velocity[2] > -0.1 && pose.velocity[2] < 0.0, "the normal part shrinks: {:?}", pose.velocity);
}

#[test]
fn integrate_needs_the_inverse_inertia() {
    let mut p = phys(vec![point([0.0; 3], 0.1)]);
    p.inertial_matrices.truncate(1);
    let mut pose = at(1.0);
    let e = integrate::integrate(&p, &mut pose, [0.0; 3], [0.0; 3], &[Record::default()], &Plane::ground(0.0));
    assert_eq!(e, Err(integrate::Error::Inertia { have: 1 }));
}

#[test]
fn the_entry_runs_a_positive_radius_through_the_single_routine_and_leaves_the_queue() {
    let mut p = phys(vec![point([0.0; 3], 0.1)]);
    let mut records = vec![Record::default()];
    let mut queued = entry::Queued { force: [0.0, 0.0, 1.0], torque: [0.0; 3] };
    let mut pose = at(5.0);
    let world = &mut Plane::ground(0.0);
    entry::entry(1, &mut pose, &mut queued, &p, &[], entry::Inputs::default(), &mut records, world).unwrap();
    assert_eq!(queued, entry::Queued::default());
    // The pelican's radius word (4, the census): 0x84d40 calls 0x824b0,
    // which neither adds nor clears the queued cells.
    p.radius = 4.0;
    queued.force = [0.0, 0.0, 1.0];
    let before = pose;
    let m = entry::entry(1, &mut pose, &mut queued, &p, &[], entry::Inputs::default(), &mut records, world).unwrap();
    assert_eq!(queued.force, [0.0, 0.0, 1.0]);
    assert_eq!(m.hits, 0, "0x824b0 does not write +0x478");
    assert!(pose.velocity[2] < before.velocity[2], "it falls: {:?}", pose.velocity);
}

/// A `phys` the single routine runs: the pelican's radius word (4, the
/// census), a gravity scale and a moment scale of 1.
fn single_phys(points: Vec<MassPoint>) -> Phys {
    Phys { radius: 4.0, ..phys(points) }
}

#[test]
fn the_single_routine_falls_by_the_rounded_gravity_and_places_the_move_unswept() {
    let p = single_phys(vec![point([0.0; 3], 0.1)]);
    let mut pose = at(5.0);
    let mut records = vec![Record::default()];
    let m = single::single(&mut pose, &p, None, None, None, &mut records, &mut Plane::ground(0.0)).unwrap();
    // `0x82519` stores GRAVITY times the scale, the weight -(g * mass) is
    // stored, and the change is the weight over the mass.
    let weight = -(f64::from(GRAVITY) * 20.0) as f32;
    let dv = (f64::from(weight) * (1.0 / 20.0)) as f32;
    assert_eq!(pose.velocity, [0.0, 0.0, dv]);
    assert_eq!(pose.position, [0.0, 0.0, (5.0 + f64::from(dv)) as f32]);
    assert_eq!(m.flags, 0);
    assert_eq!(records[0].flags, flag::SLOW);

    // A move through the ground is placed where it lands: no sweep.
    let mut pose = at(0.5);
    pose.velocity = [0.0, 0.0, -1.0];
    single::single(&mut pose, &p, None, None, None, &mut records, &mut Plane::ground(0.0)).unwrap();
    assert!(pose.position[2] < -0.4, "through the plane: {:?}", pose.position);
}

#[test]
fn the_single_routine_turns_by_the_torque_over_the_inertia_about_its_axis() {
    // Two points of mass 10 one unit either side of the centre on x, of
    // radius 0.5: about z each holds 10 * (1 + 0.4 * 0.25) (`0x1f0bdc`,
    // 0.4, a solid sphere's share).
    let p = single_phys(vec![point([1.0, 0.0, 0.0], 0.5), point([-1.0, 0.0, 0.0], 0.5)]);
    let mut pose = at(5.0);
    let mut records = vec![Record::default(); 2];
    let torque = [0.0, 0.0, 2.2];
    single::single(&mut pose, &p, None, None, Some(torque), &mut records, &mut Plane::ground(0.0)).unwrap();
    let inertia = 2.0 * (10.0 * (1.0 + 0.25 * f64::from(0.4f32)));
    assert_eq!(pose.angular, [0.0, 0.0, (f64::from(2.2f32) * (1.0 / inertia)) as f32]);
    let (s, c) = (f64::from(pose.angular[2]).sin(), f64::from(pose.angular[2]).cos());
    let f = pose.forward.map(f64::from);
    assert!((f[0] - c).abs() < 1e-6 && (f[1] - s).abs() < 1e-6, "forward turns toward +y: {f:?}");
    assert_eq!(pose.up, [0.0, 0.0, 1.0]);
    // An inertia of 0 (no points) changes nothing; nor does a torque
    // under 1e-4.
    let mut pose = at(5.0);
    single::single(&mut pose, &single_phys(vec![]), None, None, Some(torque), &mut [], &mut Plane::ground(0.0)).unwrap();
    assert_eq!(pose.angular, [0.0; 3]);
    let mut pose = at(5.0);
    single::single(&mut pose, &p, None, None, Some([0.0, 0.0, 5e-5]), &mut records, &mut Plane::ground(0.0)).unwrap();
    assert_eq!(pose.angular, [0.0; 3]);
}

#[test]
fn the_axis_turn_is_rodrigues() {
    // A quarter turn (sine 1, cosine 0) about z takes x to y, exactly.
    assert_eq!(rotate([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0, 0.0), [0.0, 1.0, 0.0]);
    // About x, y goes to z; a vector along the axis stays.
    assert_eq!(rotate([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], 1.0, 0.0), [0.0, 0.0, 1.0]);
    assert_eq!(rotate([0.0, 0.0, 2.0], [0.0, 0.0, 1.0], 0.5, 0.75), [0.0, 0.0, 2.0]);
    // No turn copies.
    assert_eq!(single::turn([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
}

/// The plane with every surface of one Halo 1 material type.
struct Material(Plane, u16);

impl World for Material {
    fn ray(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        self.0.ray(origin, delta)
    }
    fn gather(&mut self, point: [f32; 3], radius: f32) -> bool {
        self.0.gather(point, radius)
    }
    fn test(&self, point: [f32; 3]) -> Option<Contact> {
        self.0.test(point).map(|mut c| {
            c.surface.material = Some(self.1);
            c
        })
    }
    fn sweep(&self, origin: [f32; 3], delta: [f32; 3]) -> Option<Hit> {
        self.0.sweep(origin, delta)
    }
    fn water_depth(&self, point: [f32; 3]) -> Option<f32> {
        self.0.water_depth(point)
    }
    fn location(&self, point: [f32; 3]) -> (u32, i16) {
        self.0.location(point)
    }
    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        self.0.bounds()
    }
}

#[test]
fn the_single_routine_cuts_ground_friction_on_ice_to_an_eighth() {
    // Friction type 1 (forward): type 0 takes the force unscaled.
    let mut mp = point([0.0; 3], 0.1);
    mp.friction_type = 1;
    let p = single_phys(vec![mp]);
    let sliding = || {
        let mut pose = at(0.05);
        pose.velocity = [0.2, 0.0, 0.0];
        pose
    };
    let mut records = vec![Record::default()];
    single::single(&mut sliding(), &p, None, None, None, &mut records, &mut Material(Plane::ground(0.0), 0)).unwrap();
    let rock = records[0];
    let ice_world = &mut Material(Plane::ground(0.0), ICE as u16);
    single::single(&mut sliding(), &p, None, None, None, &mut records, ice_world).unwrap();
    let ice = records[0];
    assert_eq!((rock.material, ice.material), (0, ICE));
    assert!(rock.ground_friction.force[0] < 0.0, "friction opposes the slide: {:?}", rock.ground_friction);
    assert_eq!(ice.ground_friction.force[0], rock.ground_friction.force[0] * 0.125);
    assert_eq!(ice.ground, rock.ground, "the spring is the same");
}

#[test]
fn the_single_routine_springs_only_with_a_ground_depth() {
    let mut p = single_phys(vec![point([0.0; 3], 0.1)]);
    let mut records = vec![Record::default()];
    single::single(&mut at(0.05), &p, None, None, None, &mut records, &mut Plane::ground(0.0)).unwrap();
    assert!(records[0].ground > 0.0 && records[0].flags & flag::GROUND != 0);
    p.ground_depth = 0.0;
    single::single(&mut at(0.05), &p, None, None, None, &mut records, &mut Plane::ground(0.0)).unwrap();
    assert_eq!(records[0].ground, 0.0);
    assert_eq!(records[0].ground_force, [0.0; 3]);
    assert_ne!(records[0].flags & flag::GROUND, 0, "the point is still in the ground");
}

#[test]
fn the_single_routines_antigravity_lifts_and_sets_no_hover_bit() {
    let mut mp = point([0.0; 3], 0.1);
    mp.powered = 0;
    let mut p = single_phys(vec![mp]);
    // Flags 0x40 (antigravity), banshee_oldplayback's: strength, offset,
    // height, damp fraction, normal k1, k0.
    p.powered = vec![PoweredPoint { name: "hover".into(), flags: 0x40, antigravity: [1.0, 0.0, 1.0, 0.1, 0.7, 0.5] }];
    let mut input = Powered { scales: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0], orientation: [0.0, 0.0, 0.0, 1.0], ..Powered::NONE };
    input.orient();
    let inputs = [input];
    let mut records = vec![Record::default()];
    single::single(&mut at(0.5), &p, Some(&inputs), None, None, &mut records, &mut Plane::ground(0.0)).unwrap();
    assert!(records[0].powered[2] > 0.0, "{:?}", records[0].powered);
    assert_eq!(records[0].flags & flag::HOVER, 0);
    // The staged path sets it for the same point.
    let staged = Phys { radius: -1.0, ..p.clone() };
    let pose = at(0.5);
    let frame = Frame::new(1, &pose, &staged);
    forces::forces(&frame, &pose, &staged, &[], Some(&inputs), &mut records, &mut Plane::ground(0.0)).unwrap();
    assert_ne!(records[0].flags & flag::HOVER, 0);
    // A point naming a powered point the inputs lack is a named error.
    let e = single::single(&mut at(0.5), &p, Some(&[]), None, None, &mut records, &mut Plane::ground(0.0));
    assert_eq!(e, Err(single::Error::Powered { point: 0, powered: 0 }));
}
