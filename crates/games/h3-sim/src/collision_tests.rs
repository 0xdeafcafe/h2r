//! The ground rule (`0x820e7498`) and the ground mode's transitions over
//! contacts, against hand-worked values and sweeps of a pill over a
//! synthetic floor, slope and step in `sim-collision`
//! (docs/games/h3/notes/2026-12-06-h3-bipeds-collision.md). No tag or map
//! is read.

use std::sync::Arc;

use sim_collision::hulls::Hull;
use sim_collision::pill::{self, Pill};
use sim_objects::movement::Kind;
use sim_objects::steps::{Contact, Contacts, Motion, MovementStep, Step, StepHost};
use sim_tags::formats::TagFormat;
use sim_tags::generated::Bipd;
use sim_tags::{Decode, Fault, TagBytes, TagLoc};
use sim_world::Store;

use crate::air::{self, COUNT_MAX};
use crate::contact::{self, MIN_ALIGNMENT, alignment, feet_limit, ground_contact, ground_normal, point};
use crate::seam::Halo3Movement;
use crate::state::{H3Object, Mode};
use crate::{H3Store, biped};

const UP: [f32; 3] = [0.0, 0.0, 1.0];
const RADIUS: f32 = 0.3;
const HEIGHT: f32 = 1.5;

fn near(a: f32, b: f32, eps: f32) {
    assert!((a - b).abs() <= eps, "{a} is not within {eps} of {b}");
}

fn contacts(origin_z: f32, points: Vec<Contact>) -> Contacts {
    Contacts { origin_z, reference: UP, points }
}

/// The unit normal of a surface tilted `degrees` from level, leaning to -x.
fn tilted(degrees: f32) -> [f32; 3] {
    let a = degrees.to_radians();
    [-a.sin(), 0.0, a.cos()]
}

// The rule.

#[test]
fn the_constants_are_the_words_the_xex_reads() {
    assert_eq!(MIN_ALIGNMENT.to_bits(), 0x3f5d_b3d7);
    assert_eq!(contact::BELOW_MARGIN.to_bits(), 0x3a83_126f);
    assert_eq!(contact::NO_ALIGNMENT, -f32::MAX);
    near(MIN_ALIGNMENT, 30f32.to_radians().cos(), 1e-6);
}

#[test]
fn the_limit_adds_the_radius_to_the_origin_then_takes_the_margin() {
    near(feet_limit(0.175, 2.0), 2.174, 1e-5);
    // Two roundings, add then subtract: 1 + 2^-24 is lost before the margin.
    let tiny = 2f32.powi(-24);
    assert_eq!(feet_limit(1.0, tiny), (1.0f32 + tiny) - 0.001);
    assert_eq!(feet_limit(1.0, tiny), 1.0 - 0.001);
}

#[test]
fn a_point_at_the_limit_or_above_it_is_not_under_the_feet() {
    let limit = feet_limit(RADIUS, 1.0);
    let c = |h| contacts(1.0, vec![point(h, UP)]);
    assert_eq!(ground_contact(RADIUS, &c(limit - 0.01)), Some(0));
    assert_eq!(ground_contact(RADIUS, &c(limit)), None, "the compare is strict");
    assert_eq!(ground_contact(RADIUS, &c(limit + 0.01)), None);
    assert_eq!(ground_contact(RADIUS, &c(f32::NAN)), None);
}

#[test]
fn a_normal_within_thirty_degrees_of_the_reference_is_ground_and_one_past_it_is_not() {
    let ground = |deg: f32| ground_contact(RADIUS, &contacts(0.0, vec![point(0.0, tilted(deg))]));
    assert_eq!(ground(0.0), Some(0));
    assert_eq!(ground(29.0), Some(0));
    assert_eq!(ground(31.0), None);
    assert_eq!(ground(60.0), None);
    // The bound itself is not above itself.
    let n = [0.0, 0.0, MIN_ALIGNMENT];
    assert_eq!(ground_contact(RADIUS, &contacts(0.0, vec![point(0.0, n)])), None);
}

#[test]
fn the_most_aligned_contact_wins_and_a_tie_keeps_the_first() {
    let c = contacts(0.0, vec![point(0.0, tilted(20.0)), point(0.0, tilted(5.0)), point(0.0, tilted(5.0)), point(0.0, tilted(10.0))]);
    assert_eq!(ground_contact(RADIUS, &c), Some(1));
    assert_eq!(ground_normal(RADIUS, &c), Some(tilted(5.0)));
}

#[test]
fn a_skipped_point_never_chooses_and_nothing_chooses_nothing() {
    let mut skipped = point(0.0, UP);
    skipped.ignored = true;
    assert_eq!(ground_contact(RADIUS, &contacts(0.0, vec![skipped, point(0.0, tilted(10.0))])), Some(1));
    assert_eq!(ground_contact(RADIUS, &contacts(0.0, vec![])), None);
    assert_eq!(ground_normal(RADIUS, &contacts(0.0, vec![skipped])), None);
}

#[test]
fn the_alignment_is_measured_against_the_reference_not_the_world() {
    let c = Contacts { origin_z: 0.0, reference: [1.0, 0.0, 0.0], points: vec![point(0.0, [1.0, 0.0, 0.0])] };
    assert_eq!(ground_contact(RADIUS, &c), Some(0));
    assert_eq!(alignment([1.0, 0.0, 0.0], UP), 0.0);
}

#[test]
fn the_alignment_fuses_y_and_x_after_a_plain_z_product() {
    // z: 2^-12 * 2^-12 = 2^-24 exact; y: (1 + 2^-12)^2 = 1 + 2^-11 + 2^-24.
    // Fused with the product, 1 + 2^-11 + 2^-23 keeps its last bit; an
    // unfused y product rounds to 1 + 2^-11 and the sum loses it.
    let e = 2f32.powi(-12);
    let a = alignment([0.0, 1.0 + e, e], [0.0, 1.0 + e, e]);
    assert_eq!(a, 1.0 + 2f32.powi(-11) + 2f32.powi(-23));
}

// The sweep.

fn block(lo: [f32; 3], hi: [f32; 3]) -> Hull {
    let mut planes = Vec::new();
    for a in 0..3 {
        let mut p = [0.0; 4];
        p[a] = 1.0;
        p[3] = hi[a];
        planes.push(p);
        let mut q = [0.0; 4];
        q[a] = -1.0;
        q[3] = -lo[a];
        planes.push(q);
    }
    Hull { planes }
}

fn floor() -> Hull {
    block([-50.0, -50.0, -5.0], [50.0, 50.0, 0.0])
}

/// A wedge whose top face is `z = x * tan(degrees)`, for x in 0 to 10.
fn slope(degrees: f32) -> Hull {
    let n = tilted(degrees);
    Hull {
        planes: vec![
            [n[0], 0.0, n[2], 0.0],
            [0.0, 1.0, 0.0, 5.0],
            [0.0, -1.0, 0.0, 5.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0, 10.0],
        ],
    }
}

fn standing(at: [f32; 3]) -> Pill {
    Pill::upright(at, HEIGHT, RADIUS)
}

/// What the host gives the step: the pill's contacts with the hulls.
fn contacts_of(hulls: &[Hull], pill: &Pill) -> Contacts {
    let points = pill::contacts(hulls, pill, pill::TOUCH)
        .into_iter()
        .map(|c| Contact { height: c.point[2], normal: c.normal, ignored: false })
        .collect();
    Contacts { origin_z: pill.bottom[2] - pill.radius, reference: UP, points }
}

/// The pill dropped from above onto the hulls at `x`.
fn dropped(hulls: &[Hull], x: f32) -> Pill {
    pill::slide(hulls, &standing([x, 0.0, 6.0]), [0.0, 0.0, -9.0]).pill
}

#[test]
fn a_pill_resting_on_a_floor_has_the_floor_for_ground() {
    let hulls = [floor()];
    let p = dropped(&hulls, 3.0);
    let c = contacts_of(&hulls, &p);
    assert_eq!(c.points.len(), 1);
    assert_eq!(ground_normal(RADIUS, &c), Some(UP));
}

#[test]
fn a_pill_on_a_gentle_slope_is_grounded_on_its_normal_and_on_a_steep_one_is_not() {
    for (deg, grounded) in [(10.0, true), (25.0, true), (29.0, true), (35.0, false), (50.0, false)] {
        let hulls = [floor(), slope(deg)];
        let p = dropped(&hulls, 4.0);
        let c = contacts_of(&hulls, &p);
        assert!(!c.points.is_empty(), "{deg}: it rests on something");
        let found = ground_normal(RADIUS, &c);
        assert_eq!(found.is_some(), grounded, "{deg} degrees");
        if let Some(n) = found {
            let want = tilted(deg);
            near(n[0], want[0], 1e-5);
            near(n[2], want[2], 1e-5);
        }
    }
}

#[test]
fn a_pill_at_a_wall_has_a_contact_that_is_not_ground_and_keeps_the_floor_that_is() {
    let wall = block([2.0, -5.0, 0.0], [3.0, 5.0, 4.0]);
    let hulls = [floor(), wall];
    let p = pill::slide(&hulls, &standing([0.0, 0.0, 0.0]), [4.0, 0.0, 0.0]).pill;
    let c = contacts_of(&hulls, &p);
    assert_eq!(c.points.len(), 2, "the floor and the wall");
    let wall_point = c.points.iter().find(|x| x.normal[0] < -0.5).expect("the wall");
    assert!(wall_point.height >= feet_limit(RADIUS, c.origin_z), "level with the sphere's centre: not below the feet");
    assert_eq!(ground_normal(RADIUS, &c), Some(UP));
}

#[test]
fn a_pill_on_a_step_tread_is_grounded_and_in_the_air_beside_it_is_not() {
    let step = block([2.0, -5.0, 0.0], [6.0, 5.0, 0.2]);
    let hulls = [floor(), step];
    let on = pill::slide(&hulls, &standing([3.0, 0.0, 1.0]), [0.0, 0.0, -2.0]).pill;
    near(on.bottom[2] - RADIUS, 0.2, 2e-4);
    assert_eq!(ground_normal(RADIUS, &contacts_of(&hulls, &on)), Some(UP));
    let off = standing([0.0, 0.0, 0.5]);
    assert!(contacts_of(&hulls, &off).points.is_empty());
}

// The transitions.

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

fn bipd() -> Bipd {
    let mut b = Bipd::decode(&Zeros, 0).expect("a bipd of zeros decodes");
    b.radius = RADIUS;
    b.height_standing = HEIGHT;
    b.jump_velocity = 3.0;
    b.crouch_transition_velocity = 5.0;
    b.downhill_velocity_scale = 1.0;
    b.uphill_velocity_scale = 1.0;
    b
}

fn standing_object() -> H3Object {
    H3Object::standing(7)
}

fn on_floor() -> Contacts {
    contacts_of(&[floor()], &dropped(&[floor()], 0.0))
}

fn in_air() -> Contacts {
    contacts(0.0, vec![])
}

#[test]
fn a_tick_on_the_floor_takes_its_normal_clears_the_ground_loss_and_counts_the_jump_timer() {
    let mut o = H3Object { no_ground_ticks: 3, since_jump: 10, ..standing_object() };
    let mut m = Motion::default();
    assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor()), Step::Ran);
    assert_eq!(m.ground_normal, Some(UP));
    assert_eq!((o.mode, o.grounded, o.no_ground_ticks, o.since_jump), (Mode::Ground, true, 0, 11));
}

#[test]
fn a_tick_with_no_ground_keeps_the_normal_and_counts_ticks_until_the_mode_leaves() {
    let mut o = standing_object();
    let mut m = Motion { ground_normal: Some(UP), ..Motion::default() };
    // trunc(30 * 0.18 + 0.5) = 5 ticks.
    assert_eq!(air::ticks_of(air::LEAVE_GROUND), 5);
    for tick in 1..=4u16 {
        assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &in_air()), Step::Ran);
        assert_eq!((o.mode, o.no_ground_ticks), (Mode::Ground, tick));
        assert_eq!(m.ground_normal, Some(UP));
    }
    assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &in_air()), Step::Ran);
    assert_eq!((o.mode, o.grounded, o.no_ground_ticks), (Mode::Airborne, false, 5));
    assert_eq!(m.ground_normal, None);
}

#[test]
fn ground_found_again_restarts_the_count() {
    let mut o = standing_object();
    let mut m = Motion { ground_normal: Some(UP), ..Motion::default() };
    for _ in 0..3 {
        biped::step_contacts(&mut o, &mut m, &bipd(), &in_air());
    }
    assert_eq!(o.no_ground_ticks, 3);
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    assert_eq!(o.no_ground_ticks, 0);
}

#[test]
fn the_airborne_reaction_time_scale_stretches_the_wait_and_a_fixed_velocity_never_leaves() {
    let mut b = bipd();
    b.airborne_reaction_time_scale = 2.0;
    // trunc(30 * (2 * 0.18) + 0.5) = 11 ticks.
    let mut o = standing_object();
    let mut m = Motion { ground_normal: Some(UP), ..Motion::default() };
    for _ in 0..10 {
        biped::step_contacts(&mut o, &mut m, &b, &in_air());
    }
    assert_eq!(o.mode, Mode::Ground);
    biped::step_contacts(&mut o, &mut m, &b, &in_air());
    assert_eq!(o.mode, Mode::Airborne);

    let mut o = standing_object();
    let mut m = Motion { ground_normal: Some(UP), fixed_velocity: true, ..Motion::default() };
    for _ in 0..20 {
        biped::step_contacts(&mut o, &mut m, &bipd(), &in_air());
    }
    assert_eq!(o.mode, Mode::Ground);
    let mut o = standing_object();
    let mut m = Motion { ground_normal: Some(UP), physics_ground: false, ..Motion::default() };
    for _ in 0..20 {
        biped::step_contacts(&mut o, &mut m, &bipd(), &in_air());
    }
    assert_eq!(o.mode, Mode::Ground);
}

#[test]
fn a_held_jump_launches_once_the_gate_opens_and_a_player_waits_out_the_cooldown() {
    let mut o = standing_object();
    let mut m = Motion { jump_held: true, velocity: [1.0, 0.0, 0.0], world_gravity: Some(4.0), ..Motion::default() };
    assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor()), Step::Ran);
    // The solve left the velocity; the launch lifts the up speed to 3.
    near(m.velocity[2], 3.0, 1e-6);
    assert_eq!((o.since_jump, m.jump_cooldown), (0, None), "a non-player has no cooldown");
    assert_eq!((o.mode, o.grounded, m.ground_normal), (Mode::Airborne, false, None));
    // Even a lingering contact cannot reapply ground adhesion on the next tick.
    assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor()), Step::Ran);
    assert_eq!(o.since_jump, 0, "the gate only runs on the ground");
    near(m.velocity[2], 3.0 - 4.0 / 30.0, 1e-6);

    let mut o = standing_object();
    let mut p = Motion { jump_held: true, jump_cooldown: Some(0), player: true, ..Motion::default() };
    biped::step_contacts(&mut o, &mut p, &bipd(), &on_floor());
    assert_eq!(p.jump_cooldown, Some(9));
    near(p.velocity[2], 3.0, 1e-6);
    let mut o = standing_object();
    let mut blocked = Motion { jump_held: true, jump_cooldown: Some(9), player: true, ..Motion::default() };
    biped::step_contacts(&mut o, &mut blocked, &bipd(), &on_floor());
    assert!(blocked.velocity[2] < 0.0, "under the cooldown: no launch, only the adhesion push");
    assert_eq!(o.since_jump, COUNT_MAX);
    assert_eq!((o.mode, blocked.ground_normal), (Mode::Ground, Some(UP)));
}

#[test]
fn a_slayer_jump_takes_the_full_arc_from_launch_to_floor_contact() {
    // Retail Slayer, no stun or ground motion. See the air note, "Gravity".
    const G: f32 = f32::from_bits(0x4085_7af5);
    let mut b = bipd();
    b.jump_velocity = 3.08;
    b.radius = 0.175;
    b.height_standing = 0.725;
    let mut o = standing_object();
    let mut m = Motion {
        player: true,
        jump_held: true,
        jump_hook: true,
        jump_cooldown: Some(0),
        world_gravity: Some(G),
        player_gravity: Some(1.0),
        ..Motion::default()
    };
    let hulls = [floor()];
    let mut p = Pill::upright([0.0; 3], b.height_standing, b.radius);
    let mut peak = (0, 0.0);
    for tick in 1..=46 {
        let c = contacts_of(&hulls, &p);
        assert_eq!(biped::step_contacts(&mut o, &mut m, &b, &c), Step::Ran);
        assert_eq!((o.mode, o.grounded, m.ground_normal), (Mode::Airborne, false, None));
        // The launch moves at full speed. Gravity first acts on tick two.
        let n = tick as f32;
        near(m.velocity[2], b.jump_velocity - (n - 1.0) * G / 30.0, 1e-5);
        p = pill::slide(&hulls, &p, m.velocity.map(|v| v * crate::ground::DT)).pill;
        let z = p.bottom[2] - p.radius;
        let expected = n * (b.jump_velocity - (n - 1.0) * G / 60.0) / 30.0;
        near(z, expected.max(0.0), 2e-4);
        if z > peak.1 {
            peak = (tick, z);
        }
    }
    assert_eq!(peak.0, 23);
    near(peak.1, 1.188_746, 1e-5);
    let landed = contacts_of(&hulls, &p);
    assert_eq!(ground_normal(b.radius, &landed), Some(UP));
    m.landing_speed = Some(-m.velocity[2]);
    m.velocity[2] = 0.0;
    m.jump_held = false;
    assert_eq!(biped::step_contacts(&mut o, &mut m, &b, &landed), Step::Ran);
    assert_eq!((o.mode, o.grounded), (Mode::Ground, true));
}

fn carried(tick: u32) -> Motion {
    Motion {
        velocity: [50.0, 0.0, 0.0],
        ground_velocity: [50.0, 0.0, 0.0],
        ground_carry: Some(sim_objects::steps::GroundCarry::default()),
        tick,
        ..Motion::default()
    }
}

#[test]
fn the_carry_cap_runs_the_tick_after_the_anchor_was_kept_and_the_step_keeps_the_anchor() {
    let mut o = standing_object();
    // The first tick has no anchor kept: uncapped, and the step keeps this one.
    let mut m = carried(5);
    m.root_motion = [0.1, 0.0, 0.0];
    assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor()), Step::Ran);
    assert!(m.velocity[0] > 10.0, "no earlier anchor: {:?}", m.velocity);
    assert_eq!((o.carry_kept, o.carry_tick), (true, 5));
    let kept = o.carry_anchor_bits.map(f32::from_bits);
    assert!(kept[0] > 0.0, "the animation velocity is kept: {kept:?}");
    // The next tick follows it: capped (the limit is the anchor's change and half a unit).
    let mut m = carried(6);
    m.root_motion = [0.1, 0.0, 0.0];
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    assert!(m.velocity[0].abs() < 1.0, "capped: {:?}", m.velocity);
    assert_eq!(o.carry_tick, 6);
    // A tick that skips one starts over.
    let mut m = carried(9);
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    assert!(m.velocity[0] > 10.0, "a gap in ticks: {:?}", m.velocity);
    assert_eq!(o.carry_tick, 9);
}

#[test]
fn a_host_that_asks_for_no_cap_keeps_no_anchor() {
    let mut o = standing_object();
    let mut m = Motion { tick: 3, ..Motion::default() };
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    assert!(!o.carry_kept);
}

#[test]
fn a_players_kept_jump_cooldown_holds_the_gate_and_a_launch_sets_it() {
    // The host fills a player's cooldown as 0; the object keeps the count.
    let mut o = H3Object { jump_cooldown: 10, ..standing_object() };
    let mut m = Motion { jump_held: true, jump_cooldown: Some(0), player: true, ..Motion::default() };
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    assert!(m.velocity[2] < 0.0, "held shut: {:?}", m.velocity);
    assert_eq!(o.jump_cooldown, 9, "counted down a tick");
    // A launch from an open gate keeps the cooldown on the object.
    let mut o = standing_object();
    let mut m = Motion { jump_held: true, jump_cooldown: Some(0), player: true, ..Motion::default() };
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    near(m.velocity[2], 3.0, 1e-6);
    assert_eq!(o.jump_cooldown, 9);
    // Idle ticks count it down to 0 and stop.
    for _ in 0..12 {
        let mut idle = Motion { jump_cooldown: Some(0), player: true, world_gravity: Some(4.0), ..Motion::default() };
        assert_eq!(biped::step_contacts(&mut o, &mut idle, &bipd(), &in_air()), Step::Ran);
    }
    assert_eq!(o.jump_cooldown, 0);
    // A non-player keeps none.
    let mut o = standing_object();
    let mut m = Motion { jump_held: true, ..Motion::default() };
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    assert_eq!(o.jump_cooldown, 0);
}

#[test]
fn a_jump_is_not_taken_without_the_button_or_after_a_hard_landing() {
    let mut o = standing_object();
    let mut m = Motion::default();
    biped::step_contacts(&mut o, &mut m, &bipd(), &on_floor());
    assert!(m.velocity[2] < 0.0);

    // A hard landing this tick (the motor's class is 1): the launch declines.
    let mut b = bipd();
    b.minimum_soft_landing_velocity = 0.5;
    b.minimum_hard_landing_velocity = 4.5;
    b.maximum_hard_landing_velocity = 8.5;
    b.maximum_soft_landing_time = 0.6;
    b.maximum_hard_landing_time = 0.1;
    let mut o = standing_object();
    let mut m = Motion { jump_held: true, landing_speed: Some(6.0), ..Motion::default() };
    biped::step_contacts(&mut o, &mut m, &b, &on_floor());
    assert_eq!(o.landing_kind, crate::state::LandingKind::Hard);
    assert_eq!((o.mode, m.ground_normal), (Mode::Ground, Some(UP)));
    assert!(m.velocity[2] < 1.0, "{:?}", m.velocity);
    assert_eq!(o.since_jump, COUNT_MAX);
}

#[test]
fn a_tick_with_no_contacts_from_the_host_is_the_ground_step_as_before() {
    let mut o = standing_object();
    let mut m = Motion { ground_normal: Some(UP), ..Motion::default() };
    assert_eq!(biped::step_with(&mut o, &mut m, &bipd()), Step::Ran);
    assert_eq!((o.no_ground_ticks, o.since_jump), (0, COUNT_MAX), "no transition ran");
    let mut o = standing_object();
    assert_eq!(biped::step_with(&mut o, &mut Motion::default(), &bipd()), Step::Unported(biped::NO_CONTACT));
    // Contacts with no ground and none kept: the biped is airborne, and
    // with no gravity from the host that is named, not walked on (the
    // object stays as it was).
    assert_eq!(biped::step_contacts(&mut o, &mut Motion::default(), &bipd(), &in_air()), Step::Unported(crate::air::NO_GRAVITY));
    assert_eq!(o, standing_object());
}

#[test]
fn a_move_that_finds_no_ground_and_none_kept_falls_under_the_step_not_halo_2s_physics() {
    let mut o = standing_object();
    let mut m = Motion { world_gravity: Some(4.0), ..Motion::default() };
    assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &in_air()), Step::Ran, "the step owns the fall");
    assert_eq!(o.mode, Mode::Airborne);
    assert!(!o.grounded);
    assert!(m.velocity[2] < 0.0, "gravity pulls it down: {:?}", m.velocity);
    // It lands on the tick the move leaves a landing speed.
    let mut m = Motion { world_gravity: Some(4.0), landing_speed: Some(1.0), ..m };
    assert_eq!(biped::step_contacts(&mut o, &mut m, &bipd(), &in_air()), Step::Ran);
    assert_eq!(o.mode, Mode::Ground);
}

#[test]
fn a_ground_normal_past_the_steep_case_answers_unported_by_name() {
    // A contact within 30 degrees is never steep: only a kept normal can be.
    let mut o = standing_object();
    let mut m = Motion { ground_normal: Some([1.0, 0.0, 0.0]), ..Motion::default() };
    assert_eq!(
        biped::step_contacts(&mut o, &mut m, &bipd(), &in_air()),
        Step::Unported(crate::ground::STEEP)
    );
    assert_eq!(o, standing_object(), "nothing changed");
}

struct Host {
    store: H3Store,
    motion: Motion,
    written: Option<Motion>,
    contacts: Option<Contacts>,
}

impl StepHost for Host {
    fn store(&mut self, kind: u16) -> Option<&mut dyn Store> {
        (kind == crate::store::KIND).then_some(&mut self.store as &mut dyn Store)
    }
    fn motion(&mut self, _: u32) -> Option<Motion> {
        Some(self.motion)
    }
    fn set_motion(&mut self, _: u32, motion: &Motion) {
        self.written = Some(*motion);
    }
    fn biped(&mut self, _: u32) -> Option<Arc<Bipd>> {
        Some(Arc::new(bipd()))
    }
    fn contacts(&mut self, _: u32) -> Option<Contacts> {
        self.contacts.clone()
    }
}

fn host(contacts: Option<Contacts>) -> Host {
    let mut store = H3Store::new();
    store.create(7, TagFormat::Halo3);
    Host { store, motion: Motion::default(), written: None, contacts }
}

#[test]
fn the_registered_step_recovers_a_sunken_foot_through_the_slide_without_launching() {
    use crate::ground::{ACCELERATION, DT};

    // Flat support, walking at the animation speed. Model the host missing
    // the floor in its travel sweep but measuring it on each down ray.
    for (z, floor_z) in [(-0.1393, 0.0), (-4.97206, -4.90013)] {
        let mut h = host(None);
        h.motion.position[2] = z;
        h.motion.root_motion[0] = 0.05;
        h.motion.velocity = [1.5, 0.0, -0.24];
        for _ in 0..40 {
            h.contacts = Some(contacts(h.motion.position[2], vec![point(floor_z, UP)]));
            assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
            let m = h.written.unwrap();
            assert!(!m.placed, "the host must still sweep the move");
            assert_eq!(m.position, h.motion.position);
            assert_eq!(m.ground_normal, Some(UP));
            assert!((0.0..=ACCELERATION * DT).contains(&m.velocity[2]));
            near(m.velocity[0], 1.5, 1e-5);
            h.motion = m;
            h.motion.position[2] += m.velocity[2] * DT;
            assert!(h.motion.position[2] <= floor_z + 1e-6);
        }
        near(h.motion.position[2], floor_z, 1e-6);
        near(h.motion.velocity[2], 0.0, 1e-6);
    }
}

#[test]
fn floor_fit_limits_adhesion_to_the_measured_gap_and_keeps_the_jump() {
    use crate::ground::DT;

    let mut h = host(Some(contacts(0.0, vec![point(-0.002, UP)])));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    near(h.written.unwrap().velocity[2] * DT, -0.002, 1e-6);
    h.contacts = Some(contacts(0.0, vec![point(0.0, UP)]));
    h.motion.jump_held = true;
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    assert_eq!(h.store.get(7).unwrap().mode, Mode::Airborne);
    near(h.written.unwrap().velocity[2], 3.0, 1e-6);
}

#[test]
fn floor_fit_requires_a_current_static_level_contact() {
    let base = Motion { velocity: [1.0, 0.5, -0.24], ground_normal: Some(UP), ..Motion::default() };
    let mut skipped = point(0.1, UP);
    skipped.ignored = true;
    for (mut m, points) in [
        (base, vec![]),
        (base, vec![skipped, point(0.01, tilted(20.0))]),
        (base, vec![point(0.175, UP)]),
        (Motion { fixed_velocity: true, ..base }, vec![point(0.1, UP)]),
        (Motion { ground_velocity: [0.0, 0.0, -1.0], ..base }, vec![point(0.1, UP)]),
    ] {
        contact::fit_floor(&mut m, 0.175, &contacts(0.0, points));
        assert_eq!(m.velocity, base.velocity);
    }
}

#[test]
fn the_registered_step_takes_the_hosts_contacts() {
    let mut h = host(Some(on_floor()));
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    assert_eq!(h.written.unwrap().ground_normal, Some(UP));
    // None from the host: the old answer for a motion with no normal.
    let mut h = host(None);
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Unported(biped::NO_CONTACT));
    // Walking off an edge over enough ticks leaves the ground.
    let mut h = host(Some(in_air()));
    h.motion.ground_normal = Some(UP);
    for _ in 0..5 {
        assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
        h.motion = h.written.unwrap();
    }
    assert_eq!(h.store.get(7).unwrap().mode, Mode::Airborne);
}
