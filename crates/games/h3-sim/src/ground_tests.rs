//! The ground mode against hand-worked values of the formulas in the
//! research note (docs/rewrites/notes/2026-12-06-h3-bipeds-research.md,
//! "Ground step", "Crouch"). Synthetic numbers; no tag or map is read.

use std::sync::Arc;

use sim_objects::movement::Kind;
use sim_objects::steps::{Motion, MovementStep, NoHost, Step, StepHost};
use sim_tags::formats::TagFormat;
use sim_tags::generated::Bipd;
use sim_tags::{Decode, Fault, TagBytes, TagLoc};
use sim_world::Store;

use crate::ground::*;
use crate::seam::Halo3Movement;
use crate::state::Mode;
use crate::{H3Store, biped};

fn near(a: f32, b: f32, eps: f32) {
    assert!((a - b).abs() <= eps, "{a} is not within {eps} of {b}");
}

fn near3(a: Vec3, b: Vec3, eps: f32) {
    for i in 0..3 {
        near(a[i], b[i], eps);
    }
}

fn numbers() -> Numbers {
    Numbers {
        moving_turning_speed: 6.0,
        stationary_turning_threshold: 0.1,
        crouch_transition_velocity: 5.0,
        downhill_velocity_scale: 1.2,
        uphill_velocity_scale: 0.4,
        downhill_cutoff: -0.5,
        downhill_falloff: -0.2,
        uphill_falloff: 0.2,
        uphill_cutoff: 0.5,
        adhesion_scale: 0.0,
        climb_inflection_angle: 0.0,
    }
}

const UP: Vec3 = [0.0, 0.0, 1.0];

#[test]
fn the_dot_product_fuses_where_the_xex_does() {
    // c = 1 + 2^-12; c * c = 1 + 2^-11 + 2^-24 needs 25 bits. Unfused, the
    // rounded product cancels to 0; fused, the 2^-24 survives.
    let c = 1.0 + 2f32.powi(-12);
    let r = 1.0 + 2f32.powi(-11);
    assert_eq!(dot([1.0, c, 0.0], [-r, c, 0.0]), 2f32.powi(-24));
}

#[test]
fn root_motion_is_forward_left_up_in_the_world_times_30() {
    // forward +y, up +z: left = up x forward = -x.
    let m = Motion { root_motion: [0.1, 0.05, 0.0], forward: [0.0, 1.0, 0.0], ..Motion::default() };
    near3(animation_velocity(&m), [-1.5, 3.0, 0.0], 1e-5);
}

#[test]
fn a_players_speed_is_one_less_the_stun_penalty_times_the_full_speed_factor() {
    let m = Motion { player: true, stun: 0.5, stun_penalty: 0.8, full_speed: 1.0, ..Motion::default() };
    near(speed_scale(&m), 0.6, 1e-6);
    assert_eq!(speed_scale(&Motion { player: false, stun: 0.5, stun_penalty: 0.8, ..Motion::default() }), 1.0);
    // The retail multiplier is 1: the ramp adds nothing. Above 1, it does.
    assert_eq!(full_speed(1.0, 0.5, 1.0), 1.0);
    near(full_speed(1.5, 0.5, 1.0), 1.25, 1e-6);
}

#[test]
fn the_slope_scale_blends_between_the_falloffs_and_cutoffs() {
    let n = numbers();
    assert_eq!(slope_scale(&n, -0.6), 1.2, "beyond the downhill cutoff");
    near(slope_scale(&n, -0.35), 1.1, 1e-6); // halfway from 1.2 to 1
    assert_eq!(slope_scale(&n, -0.2), 1.0);
    assert_eq!(slope_scale(&n, 0.0), 1.0, "level ground");
    assert_eq!(slope_scale(&n, 0.2), 1.0);
    near(slope_scale(&n, 0.35), 0.7, 1e-6); // halfway from 1 to 0.4
    assert_eq!(slope_scale(&n, 0.6), 0.4, "beyond the uphill cutoff");
}

#[test]
fn the_change_is_cut_to_dt_times_4_point_8() {
    near3(limit([1.5, 0.0, 0.0], [0.0; 3], ACCELERATION), [0.16, 0.0, 0.0], 1e-6);
    // Within the cap it is the wanted change itself.
    assert_eq!(limit([0.1, 0.0, 0.0], [0.0; 3], ACCELERATION), [0.1, 0.0, 0.0]);
}

#[test]
fn braking_adds_dt_f_squared_20_to_the_cap() {
    // want -2 against +2: m = 2, f = (2 - 0.8) * 0.238 = 0.2856,
    // cap = 0.16 + (1/30) * 0.2856^2 * 20 = 0.21437824.
    near3(limit([-2.0, 0.0, 0.0], [2.0, 0.0, 0.0], ACCELERATION), [-0.21437824, 0.0, 0.0], 1e-5);
    // A change of 0.5 is under the floor: no boost, cap = dt * 0.3 = 0.01.
    near3(limit([-0.5, 0.0, 0.0], [2.0, 0.0, 0.0], 0.3), [-0.01, 0.0, 0.0], 1e-6);
    // The factor stops at 1: cap = 0.16 + 20 / 30.
    near(limit([-9.0, 0.0, 0.0], [2.0, 0.0, 0.0], ACCELERATION)[0], -(0.16 + 20.0 / 30.0), 1e-5);
}

#[test]
fn the_adhesion_push_is_clamped_and_scaled() {
    near(push(0.0, false, 0.0), 0.24, 1e-7);
    near(push(1.0, false, 0.0), 0.24, 1e-7); // 0.2127 is below the floor
    near(push(3.0, false, 0.0), 0.468, 1e-7);
    near(push(0.0, true, 0.0), 0.12, 1e-7);
    near(push(9.0, true, 0.0), 0.234, 1e-7);
    near(push(0.0, false, 0.5), 0.12, 1e-7);
}

#[test]
fn starting_a_walk_on_flat_ground_is_one_limited_step_and_the_push() {
    // Root motion 0.05 a frame is 1.5 a second; dv is 0.16 along x and the
    // push -0.24 into the ground.
    let v = solve(&numbers(), [1.5, 0.0, 0.0], [0.0; 3], UP, false, false);
    near3(v, [0.16, 0.0, -0.24], 1e-5);
    // Just jumped: no push.
    let v = solve(&numbers(), [1.5, 0.0, 0.0], [0.0; 3], UP, false, true);
    near3(v, [0.16, 0.0, 0.0], 1e-5);
}

#[test]
fn a_steep_uphill_scales_the_speed_and_the_direction_follows_the_ground() {
    // A ramp rising along +x at 30 degrees; the wanted direction (cos, 0, sin)
    // has z = 0.5, the uphill cutoff: speed 1.5 x 0.4 = 0.6, want (0.5196, 0, 0.3).
    let n30 = [-0.5, 0.0, 0.866_025_4];
    let v = solve(&numbers(), [1.5, 0.0, 0.0], [0.0; 3], n30, false, true);
    near3(v, [0.13856, 0.0, 0.08], 1e-4); // 0.6 limited to 0.16
    let v = solve(&numbers(), [1.5, 0.0, 0.0], [0.0; 3], n30, false, false);
    near3(v, [0.25856, 0.0, -0.127846], 1e-4); // and the push 0.24 along -normal
}

#[test]
fn stopping_brakes_with_the_boost_once_the_change_passes_0_8() {
    // Moving at 1 with no animation: change -1 (m = 1 > 0.8, reversing),
    // f = 0.2 * 0.238 = 0.0476, cap = 0.16 + (1/30) * 0.0476^2 * 20.
    let v = solve(&numbers(), [0.0; 3], [1.0, 0.0, 0.0], UP, false, true);
    near(v[0], 1.0 - (0.16 + 0.0476f32.powi(2) * 20.0 / 30.0), 1e-5);
}

#[test]
fn crouch_moves_dt_times_the_velocity_toward_its_target() {
    let n = numbers();
    near(crouch_step(&n, 0.2, true), 5.0 / 30.0, 1e-6);
    near(crouch_step(&n, 0.95, true), 0.05, 1e-6);
    near(crouch_step(&n, 0.2, false), -5.0 / 30.0, 1e-6);
    near(crouch_step(&n, 0.1, false), -0.1, 1e-6);
}

#[test]
fn turning_is_at_most_dt_times_the_turning_speed() {
    let n = numbers();
    near(turn(&n, 0.0, 1.0, true), 0.2, 1e-6);
    near(turn(&n, 0.0, -0.1, true), -0.1, 1e-6);
    // Not moving: within the threshold nothing turns, beyond it the same bound.
    assert_eq!(turn(&n, 0.0, 0.05, false), 0.0);
    near(turn(&n, 0.0, 0.5, false), 0.2, 1e-6);
    // The short way round: 3.0 toward -3.0 is +0.2832 (2 pi - 6), cut to 0.2, wrapped.
    near(turn(&n, 3.0, -3.0, true), 3.2 - std::f32::consts::TAU, 1e-5);
}

#[test]
fn a_tick_runs_crouch_turning_and_velocity_over_the_ground_relative_velocity() {
    let mut m = Motion {
        root_motion: [0.05, 0.0, 0.0],
        crouch_held: true,
        moving: true,
        wanted_facing: 1.0,
        ground_velocity: [1.0, 0.0, 0.0],
        velocity: [1.0, 0.0, 0.0],
        ..Motion::default()
    };
    tick(&numbers(), &mut m, UP);
    near(m.crouch, 5.0 / 30.0, 1e-6);
    near(m.facing, 0.2, 1e-6);
    // Crouched push 0.12; relative velocity (0.16, 0, -0.12), plus the ground's.
    near3(m.velocity, [1.16, 0.0, -0.12], 1e-5);
}

/// A tag source of zeros: a retail-format `bipd` of no numbers.
struct Zeros;

impl TagBytes for Zeros {
    fn tag_count(&self) -> u32 {
        0
    }
    fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(None)
    }
    fn read(&self, _: u32, buf: &mut [u8]) -> Result<(), Fault> {
        buf.fill(0);
        Ok(())
    }
}

fn bipd() -> Arc<Bipd> {
    let mut b = Bipd::decode(&Zeros, 0).expect("a bipd of zeros decodes");
    b.moving_turning_speed = 6.0;
    b.crouch_transition_velocity = 5.0;
    b.downhill_velocity_scale = 1.0;
    b.uphill_velocity_scale = 1.0;
    Arc::new(b)
}

struct Host {
    store: H3Store,
    motion: Option<Motion>,
    written: Option<Motion>,
}

impl StepHost for Host {
    fn store(&mut self, kind: u16) -> Option<&mut dyn Store> {
        (kind == crate::store::KIND).then_some(&mut self.store as &mut dyn Store)
    }
    fn motion(&mut self, _: u32) -> Option<Motion> {
        self.motion
    }
    fn set_motion(&mut self, _: u32, motion: &Motion) {
        self.written = Some(*motion);
    }
    fn biped(&mut self, _: u32) -> Option<Arc<Bipd>> {
        Some(bipd())
    }
}

fn host(motion: Option<Motion>) -> Host {
    let mut store = H3Store::new();
    store.create(7, TagFormat::Halo3);
    Host { store, motion, written: None }
}

#[test]
fn the_registered_step_runs_the_ground_mode_and_writes_the_motion_back() {
    let ground = Motion { root_motion: [0.05, 0.0, 0.0], ground_normal: Some(UP), ..Motion::default() };
    let mut h = host(Some(ground));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    near3(h.written.unwrap().velocity, [0.16, 0.0, -0.24], 1e-5);
    let o = h.store.get(7).unwrap();
    assert!(o.grounded && !o.crouching);
}

#[test]
fn the_registered_step_stays_unported_for_other_modes_no_contact_and_no_host() {
    let ground = Motion { ground_normal: Some(UP), ..Motion::default() };
    for mode in [Mode::Airborne, Mode::Dead] {
        let mut h = host(Some(ground));
        h.store.objects.get_mut(&7).unwrap().mode = mode;
        assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(biped::NOT_GROUND));
        assert!(h.written.is_none());
    }
    let mut h = host(Some(Motion::default()));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(biped::NO_CONTACT));
    let mut h = host(None);
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(biped::NO_MOTION));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut NoHost), Step::Unported(biped::NO_MOTION));
}
