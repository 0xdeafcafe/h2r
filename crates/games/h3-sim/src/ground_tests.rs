//! The ground mode against hand-worked values of the formulas in the
//! research note (docs/games/h3/notes/2026-12-06-h3-bipeds-research.md,
//! "Ground step", "Crouch"). Synthetic numbers; no tag or map is read.

use std::sync::Arc;

use sim_objects::movement::Kind;
use sim_objects::steps::{GroundCarry, Motion, MovementStep, NoHost, Step, StepHost};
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
        crouch_transition_velocity: 5.0,
        downhill_velocity_scale: 1.2,
        uphill_velocity_scale: 0.4,
        downhill_falloff: -0.2,
        uphill_falloff: 0.2,
        uphill_cutoff: 0.5,
        adhesion_scale: 0.0,
    }
}

const UP: Vec3 = [0.0, 0.0, 1.0];

/// A biped on flat ground with `root` frame motion and the given velocity.
fn motion(root: Vec3, velocity: Vec3) -> Motion {
    Motion { root_motion: root, velocity, ground_normal: Some(UP), ..Motion::default() }
}

fn run(n: &Numbers, m: &Motion, normal: Vec3) -> Vec3 {
    solve(n, m, animation_velocity(m), speed_scale(m), normal).unwrap()
}

#[test]
fn the_length_squared_fuses_x_and_z_after_a_plain_y_square() {
    // x = 1 + 2^-12, y = 2^-12: y^2 = 2^-24 is exact; x^2 = 1 + 2^-11 + 2^-24.
    // Fused, x^2 + y^2 = 1 + 2^-11 + 2^-23 keeps its last bit; the unfused
    // sum rounds x^2 to 1 + 2^-11 first and the 2^-24 ties away.
    let x = 1.0 + 2f32.powi(-12);
    let y = 2f32.powi(-12);
    assert_eq!(length_squared([x, y, 0.0]), 1.0 + 2f32.powi(-11) + 2f32.powi(-23));
    assert_eq!(x * x + y * y, 1.0 + 2f32.powi(-11));
}

#[test]
fn the_normaliser_scales_by_the_reciprocal_and_leaves_a_tiny_vector() {
    let mut v = [3.0, 4.0, 0.0];
    assert_eq!(normalise(&mut v), 5.0);
    near3(v, [0.6, 0.8, 0.0], 1e-6);
    let mut tiny = [0.00005, 0.0, 0.0];
    assert_eq!(normalise(&mut tiny), 0.0);
    assert_eq!(tiny, [0.00005, 0.0, 0.0]);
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
fn the_slope_scale_is_the_downhill_scale_at_the_falloff_and_blends_only_uphill() {
    let n = numbers();
    assert_eq!(slope_scale(&n, -0.6), 1.2);
    assert_eq!(slope_scale(&n, -0.2), 1.2, "at the falloff: not above it");
    assert_eq!(slope_scale(&n, -0.1), 1.0);
    assert_eq!(slope_scale(&n, 0.0), 1.0, "level ground");
    assert_eq!(slope_scale(&n, 0.2), 1.0);
    // (0.4 - 1) (0.35 - 0.2) / (0.5 - 0.2) + 1 = 0.7
    near(slope_scale(&n, 0.35), 0.7, 1e-6);
    assert_eq!(slope_scale(&n, 0.5), 0.4, "at the cutoff");
    assert_eq!(slope_scale(&n, 0.6), 0.4);
}

#[test]
fn the_change_is_cut_to_dt_times_4_point_8_along_its_direction() {
    let l = limit([1.5, 0.0, 0.0], [0.0; 3], ACCELERATION, false);
    near3(l.change, [0.16, 0.0, 0.0], 1e-6);
    assert!(l.clipped);
    // Within the cap it is the wanted change itself.
    let l = limit([0.1, 0.0, 0.0], [0.0; 3], ACCELERATION, false);
    assert_eq!((l.change, l.clipped), ([0.1, 0.0, 0.0], false));
    // Nothing wanted is nothing changed.
    assert_eq!(limit([0.0; 3], [1.0, 0.0, 0.0], ACCELERATION, true).change, [0.0; 3]);
}

#[test]
fn braking_adds_f_squared_20_dt_to_the_cap_only_when_flagged_and_opposed() {
    // want -2 against +2: m = 2, f = (2 - 0.8) * 0.238 = 0.2856,
    // cap = 0.16 + 0.2856^2 * 20 / 30 = 0.21437824.
    near3(limit([-2.0, 0.0, 0.0], [2.0, 0.0, 0.0], ACCELERATION, true).change, [-0.21437824, 0.0, 0.0], 1e-5);
    near3(limit([-2.0, 0.0, 0.0], [2.0, 0.0, 0.0], ACCELERATION, false).change, [-0.16, 0.0, 0.0], 1e-6);
    near3(limit([-2.0, 0.0, 0.0], [-2.0, 0.0, 0.0], ACCELERATION, true).change, [-0.16, 0.0, 0.0], 1e-6);
    // A change of 0.5 is under the floor: cap = dt * 0.3 = 0.01.
    near3(limit([-0.5, 0.0, 0.0], [2.0, 0.0, 0.0], 0.3, true).change, [-0.01, 0.0, 0.0], 1e-6);
    // The factor stops at 1: cap = 0.16 + 20 / 30.
    near(limit([-9.0, 0.0, 0.0], [2.0, 0.0, 0.0], ACCELERATION, true).change[0], -(0.16 + 20.0 / 30.0), 1e-5);
}

#[test]
fn the_adhesion_push_is_clamped_and_scaled() {
    near(push([0.0; 3], false, 0.0), 0.24, 1e-7);
    near(push([1.0, 0.0, 0.0], false, 0.0), 0.24, 1e-7); // 0.2127 is below the floor
    near(push([3.0, 0.0, 0.0], false, 0.0), 0.468, 1e-7);
    near(push([0.0; 3], true, 0.0), 0.12, 1e-7);
    near(push([0.0, 0.0, -9.0], true, 0.0), 0.234, 1e-7);
    near(push([0.0; 3], false, 0.5), 0.12, 1e-7);
}

#[test]
fn starting_a_walk_on_flat_ground_is_one_limited_step_and_the_push() {
    // Root motion 0.05 a frame is 1.5 a second; dv is 0.16 along x and the
    // push -0.24 into the ground.
    let m = motion([0.05, 0.0, 0.0], [0.0; 3]);
    near3(run(&numbers(), &m, UP), [0.16, 0.0, -0.24], 1e-5);
    // Adhesion off (jumped): no push.
    let m = Motion { jumped: true, ..m };
    near3(run(&numbers(), &m, UP), [0.16, 0.0, 0.0], 1e-5);
}

#[test]
fn the_forward_vector_turns_the_animation_into_the_world() {
    // forward +y: the animation's forward motion goes along +y, its left (+y of the
    // frame) along -x.
    let m = Motion { forward: [0.0, 1.0, 0.0], jumped: true, ..motion([0.05, 0.0, 0.0], [0.0; 3]) };
    near3(run(&numbers(), &m, UP), [0.0, 0.16, 0.0], 1e-5);
    let m = Motion { forward: [0.0, 1.0, 0.0], jumped: true, ..motion([0.0, 0.05, 0.0], [0.0; 3]) };
    near3(run(&numbers(), &m, UP), [-0.16, 0.0, 0.0], 1e-5);
}

#[test]
fn a_steep_uphill_scales_the_speed_and_the_direction_follows_the_ground() {
    // A ramp rising along +x at 30 degrees: the direction is (cos, 0, sin),
    // z = 0.5 (the uphill cutoff): speed 1.5 x 0.4 = 0.6, limited to 0.16.
    let n30 = [-0.5, 0.0, 0.866_025_4];
    let m = Motion { jumped: true, ..motion([0.05, 0.0, 0.0], [0.0; 3]) };
    near3(run(&numbers(), &m, n30), [0.13856, 0.0, 0.08], 1e-4);
    let m = motion([0.05, 0.0, 0.0], [0.0; 3]);
    near3(run(&numbers(), &m, n30), [0.25856, 0.0, -0.127846], 1e-4); // and the push 0.24 along -normal
}

#[test]
fn the_players_speed_scales_the_wanted_velocity_twice() {
    // Root motion 0.01 (0.3 a second) times the speed 0.5 is 0.15 in the
    // input, and the solve times it by 0.5 again: 0.075, under the cap.
    let m = Motion { player: true, stun: 0.5, stun_penalty: 1.0, jumped: true, ..motion([0.01, 0.0, 0.0], [0.0; 3]) };
    near3(run(&numbers(), &m, UP), [0.075, 0.0, 0.0], 1e-5);
}

#[test]
fn stopping_brakes_with_the_boost_once_the_change_passes_0_8() {
    // Moving at 1 with no animation: the change is -1 (m = 1 > 0.8, opposed),
    // f = 0.2 * 0.238 = 0.0476, cap = 0.16 + 0.0476^2 * 20 / 30.
    let m = Motion { jumped: true, brake: true, ..motion([0.0; 3], [1.0, 0.0, 0.0]) };
    near(run(&numbers(), &m, UP)[0], 1.0 - (0.16 + 0.0476f32.powi(2) * 20.0 / 30.0), 1e-5);
    let m = Motion { brake: false, ..m };
    near(run(&numbers(), &m, UP)[0], 1.0 - 0.16, 1e-6);
}

#[test]
fn gravity_pulls_only_a_cut_change_and_lateral_damping_scales_the_horizontal() {
    // dt * 3.2087 = 0.106957 off the vertical change, when the change was cut.
    let m = Motion { jumped: true, gravity: Some(3.2087), ..motion([0.05, 0.0, 0.0], [0.0; 3]) };
    near3(run(&numbers(), &m, UP), [0.16, 0.0, -0.106957], 1e-5);
    let uncut = Motion { jumped: true, gravity: Some(3.2087), ..motion([0.003, 0.0, 0.0], [0.0; 3]) };
    near3(run(&numbers(), &uncut, UP), [0.09, 0.0, 0.0], 1e-5);
    let m = Motion { jumped: true, lateral_damping: Some(0.25), ..motion([0.05, 0.0, 0.0], [0.0; 3]) };
    near3(run(&numbers(), &m, UP), [0.12, 0.0, 0.0], 1e-5);
}

#[test]
fn the_steep_case_is_not_ported() {
    let m = motion([0.05, 0.0, 0.0], [0.0; 3]);
    assert_eq!(solve(&numbers(), &m, [1.5, 0.0, 0.0], 1.0, [1.0, 0.0, 0.0]), Err(STEEP));
}

#[test]
fn a_biped_on_moving_ground_is_carried_with_it() {
    let n = numbers();
    // Walking on moving ground, the biped moving with it: the velocity
    // relative to the ground is what the static solve gives, plus the
    // ground's.
    let ground = [3.0, -1.0, 0.0];
    let walk = [0.05, 0.0, 0.0];
    let mut from_rest = Motion { ground_velocity: ground, ..motion(walk, ground) };
    let mut free = motion(walk, [0.0; 3]);
    tick(&n, &mut from_rest, UP).unwrap();
    tick(&n, &mut free, UP).unwrap();
    near3(from_rest.velocity, [0, 1, 2].map(|i| free.velocity[i] + ground[i]), 1e-5);
}

#[test]
fn the_carry_cap_limits_the_velocity_less_the_move_to_the_reach_and_a_half() {
    // The reach is |origin + anchor change| = 0: the limit is 0.5. The
    // velocity less the move (1, 2, 0) is (3, 4, 0), length 5: scaled to 0.5.
    let c = GroundCarry { moved_to: [1.0, 2.0, 0.0], ..GroundCarry::default() };
    near3(carry_cap([4.0, 6.0, 0.0], &c), [1.3, 2.4, 0.0], 1e-6);
    // Inside the limit the velocity is left alone.
    near3(carry_cap([1.2, 2.1, 0.0], &c), [1.2, 2.1, 0.0], 1e-6);
}

#[test]
fn the_carry_cap_limit_grows_with_the_origin_and_the_anchor_change() {
    // origin (1, 0, 0) + (anchor - last) (1, 0, 2): reach (2, 0, 2), length
    // sqrt 8; the limit is that plus 0.5. A velocity of 10 along x is capped
    // there; the move is zero (moved_to is the origin).
    let c = GroundCarry { origin: [1.0, 0.0, 0.0], moved_to: [1.0, 0.0, 0.0], anchor: [2.0, 0.0, 2.0], anchor_last: [1.0, 0.0, 0.0] };
    let limit = 8.0f32.sqrt() + 0.5;
    near3(carry_cap([10.0, 0.0, 0.0], &c), [limit, 0.0, 0.0], 1e-5);
}

#[test]
fn a_tick_applies_the_carry_cap_after_the_solve() {
    let n = numbers();
    let mut free = motion([0.05, 0.0, 0.0], [0.0; 3]);
    tick(&n, &mut free, UP).unwrap();
    let mut capped = Motion { ground_carry: Some(GroundCarry::default()), ..motion([0.05, 0.0, 0.0], [0.0; 3]) };
    tick(&n, &mut capped, UP).unwrap();
    // The solve's velocity is under 0.5, so the cap leaves it.
    near3(capped.velocity, free.velocity, 0.0);
    let mut fast = Motion { ground_carry: Some(GroundCarry::default()), ground_velocity: [30.0, 0.0, 0.0], ..motion([0.05, 0.0, 0.0], [30.0, 0.0, 0.0]) };
    tick(&n, &mut fast, UP).unwrap();
    // Carried at 30 with no move offset: capped to 0.5 in length.
    near(length(fast.velocity), 0.5, 1e-5);
}

#[test]
fn the_speed_scale_adds_the_full_speed_ramp_to_the_traits_for_a_player() {
    let base = Motion { player: true, full_speed: 1.5, ..Motion::default() };
    // Retail's multiplier is 1: the ramp adds nothing.
    near(speed_scale(&Motion { full_speed_ramp: 1.0, ..base }), 1.5, 0.0);
    // A multiplier of 1.25 at the ramp's end adds a quarter; at its start, nothing.
    near(speed_scale(&Motion { full_speed_multiplier: 1.25, full_speed_ramp: 1.0, ..base }), 1.75, 1e-6);
    near(speed_scale(&Motion { full_speed_multiplier: 1.25, full_speed_ramp: 0.0, ..base }), 1.5, 0.0);
    // Not a player: always 1.
    near(speed_scale(&Motion { player: false, full_speed_multiplier: 1.25, full_speed_ramp: 1.0, ..base }), 1.0, 0.0);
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
fn a_tick_runs_the_solve_and_the_crouch_step() {
    let mut m = Motion { crouch_held: true, crouching: true, ..motion([0.05, 0.0, 0.0], [0.0; 3]) };
    tick(&numbers(), &mut m, UP).unwrap();
    near(m.crouch, 5.0 / 30.0, 1e-6);
    // Crouched push 0.12.
    near3(m.velocity, [0.16, 0.0, -0.12], 1e-5);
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
    b.crouch_transition_velocity = 5.0;
    b.downhill_velocity_scale = 1.0;
    b.uphill_velocity_scale = 1.0;
    Arc::new(b)
}

struct Host {
    store: H3Store,
    motion: Option<Motion>,
    written: Option<Motion>,
    bipd: Option<Arc<Bipd>>,
    requests: Vec<sim_objects::steps::Request>,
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
    fn request(&mut self, object: u32, request: sim_objects::steps::Request) {
        assert_eq!(object, 7);
        assert!(self.written.is_some());
        self.requests.push(request);
    }
    fn biped(&mut self, _: u32) -> Option<Arc<Bipd>> {
        Some(self.bipd.clone().unwrap_or_else(bipd))
    }
}

fn host(motion: Option<Motion>) -> Host {
    let mut store = H3Store::new();
    store.create(7, TagFormat::Halo3);
    Host { store, motion, written: None, bipd: None, requests: Vec::new() }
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
fn the_registered_step_stays_unported_for_the_dead_mode_no_gravity_no_contact_and_no_host() {
    let ground = Motion { ground_normal: Some(UP), ..Motion::default() };
    let mut h = host(Some(ground));
    h.store.objects.get_mut(&7).unwrap().mode = Mode::Dead;
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(biped::DEAD_VELOCITY));
    assert!(h.written.is_none());
    let mut h = host(Some(ground));
    h.store.objects.get_mut(&7).unwrap().mode = Mode::Airborne;
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(crate::air::NO_GRAVITY));
    assert!(h.written.is_none());
    let mut h = host(Some(Motion::default()));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(biped::NO_CONTACT));
    let mut h = host(None);
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(biped::NO_MOTION));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut NoHost), Step::Unported(biped::NO_MOTION));
}

#[test]
fn a_players_gravity_is_its_traits_and_the_worlds_is_scaled_by_it() {
    let fall = |player_gravity| {
        let air = Motion {
            velocity: [0.0, 0.0, 1.0],
            air_acceleration: 4.8,
            world_gravity: Some(3.0),
            player_gravity,
            ..Motion::default()
        };
        let mut h = host(Some(air));
        h.store.objects.get_mut(&7).unwrap().mode = Mode::Airborne;
        h.store.objects.get_mut(&7).unwrap().grounded = false;
        assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
        h.written.unwrap().velocity[2]
    };
    near(fall(Some(0.5)), 1.0 - 1.5 / 30.0, 1e-5);
    near(fall(Some(2.0)), 1.0 - 6.0 / 30.0, 1e-5);
    // No trait (a biped that is no player's): the definition's scale, 1 for the test `bipd`.
    near(fall(None), 1.0 - 3.0 / 30.0, 1e-5);
}

#[test]
fn terminal_fall_check_only_runs_for_a_descending_airborne_step() {
    use sim_objects::steps::Request;
    for (vz, landing_speed, check) in [
        (-26.83, None, true),
        (-1.0, None, true),
        (2.0, None, false),
        (-2.0, Some(2.0), false),
    ] {
        let mut h = host(Some(Motion {
            velocity: [0.0, 0.0, vz],
            gravity: Some(3.2087),
            landing_speed,
            ..Motion::default()
        }));
        let o = h.store.objects.get_mut(&7).unwrap();
        o.mode = Mode::Airborne;
        o.grounded = false;
        assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
        if check {
            assert_eq!(h.requests, [Request::CheckTerminalFall]);
        } else {
            assert!(h.requests.is_empty());
        }
    }
}

#[test]
fn the_registered_step_runs_the_airborne_mode_and_lands_on_the_ground() {
    let air = Motion { velocity: [2.0, 0.0, 1.0], air_acceleration: 4.8, gravity: Some(3.2087), ..Motion::default() };
    let mut h = host(Some(air));
    h.store.objects.get_mut(&7).unwrap().mode = Mode::Airborne;
    h.store.objects.get_mut(&7).unwrap().grounded = false;
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    near3(h.written.unwrap().velocity, [1.84, 0.0, 1.0 - 3.2087 / 30.0], 1e-5);
    let o = h.store.get(7).unwrap();
    assert_eq!((o.mode, o.grounded, o.airborne_ticks), (Mode::Airborne, false, 1));

    // The move finds ground: the mode is the ground's, the landing cleared.
    let mut h = host(Some(Motion { landing_speed: Some(2.5), ..air }));
    {
        let o = h.store.objects.get_mut(&7).unwrap();
        o.mode = Mode::Airborne;
        o.grounded = false;
        o.landing_ticks = 4;
    }
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    let o = h.store.get(7).unwrap();
    assert_eq!((o.mode, o.grounded, o.landing_ticks), (Mode::Ground, true, 0));
}

#[test]
fn a_ground_tick_that_lands_sets_the_landing_class_and_length() {
    // Soft 0.5, hard 4.5 and top 8.5 a second, 0.6 and 0.1 s: a landing at
    // 2.5 is soft, half the range, trunc(30 * 0.6 * 0.5 + 0.5) = 9 ticks.
    let mut b = Bipd::decode(&Zeros, 0).expect("a bipd of zeros decodes");
    b.crouch_transition_velocity = 5.0;
    b.downhill_velocity_scale = 1.0;
    b.uphill_velocity_scale = 1.0;
    b.maximum_soft_landing_time = 0.6;
    b.maximum_hard_landing_time = 0.1;
    b.minimum_soft_landing_velocity = 0.5;
    b.minimum_hard_landing_velocity = 4.5;
    b.maximum_hard_landing_velocity = 8.5;
    let ground = Motion { ground_normal: Some(UP), landing_speed: Some(2.5), ..Motion::default() };
    let mut h = host(Some(ground));
    h.bipd = Some(Arc::new(b));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    let o = h.store.get(7).unwrap();
    assert_eq!((o.landing_kind, o.landing_ticks), (crate::state::LandingKind::Soft, 9));
}

#[test]
fn a_biped_standing_on_a_slope_presses_into_it_by_the_push_and_no_more_however_long() {
    // The slope of the hop on Valhalla: a unit normal tilted off up.
    let mut normal = [-0.147, 0.066, 0.987];
    let l = length(normal);
    normal = normal.map(|c| c / l);
    let n = numbers();
    let mut m = Motion { ground_normal: Some(normal), ..Motion::default() };
    for tick_no in 0..60 {
        tick(&n, &mut m, normal).unwrap();
        let into = dot(m.velocity, normal);
        near(into, -PUSH_STANDING.0, 1e-4);
        let along = [0, 1, 2].map(|i| m.velocity[i] - normal[i] * into);
        assert!(length(along) < 1e-4, "tick {tick_no}: slides along the slope: {along:?}");
    }
}
