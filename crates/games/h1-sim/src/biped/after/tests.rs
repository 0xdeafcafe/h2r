//! The after stages and the seat branch on invented bipeds (no game data).
//! The oracle (`tests/h1_oracle_after.rs`) holds them to Halo 1's own.

use super::super::seated::{self, kind};
use super::super::{Biped, Definition, Feet, Frame, Globals, Requests, Stages, difficulty_value, flag, update};
use super::*;
use crate::state::BipedState;
use crate::world::{Plane, World};

/// What the host was asked, in order.
#[derive(Default)]
struct Rec {
    calls: Vec<String>,
    melee: Option<[u8; 2]>,
}

impl Stages for Rec {
    fn seated(&mut self, b: &mut Biped, _: &Definition, r: &mut Requests) -> Result<(), &'static str> {
        seated::seated(b, &Globals::default(), r, self);
        Ok(())
    }
    fn physics(&mut self, _: &mut Biped, _: &Definition, _: &mut Requests, _: &mut dyn World) -> Result<(), &'static str> {
        Ok(())
    }
    fn after(&mut self, b: &mut Biped, d: &Definition, r: &mut Requests) -> Result<(), &'static str> {
        after(b, d, &Globals::default(), r, self);
        Ok(())
    }
    fn animation(&mut self, _: &mut Biped, r: &Requests) -> Result<bool, &'static str> {
        self.calls.push(format!("animation {:#x}", r[0]));
        Ok(false)
    }
    fn actor_jump(&mut self, _: u32, _: f32, _: bool, _: &mut [f32; 3]) {}
    fn jump_effect(&mut self, _: u16) {}
    fn contact_effect(&mut self, effect: u16, contact: u16) {
        self.calls.push(format!("effect {effect} {contact}"));
    }
    fn ragdoll(&mut self, _: &Biped) {
        self.calls.push("ragdoll".into());
    }
    fn melee_start(&mut self, _: &Biped) -> Option<[u8; 2]> {
        self.calls.push("melee start".into());
        self.melee
    }
    fn melee_strike(&mut self, _: &Biped) {
        self.calls.push("melee strike".into());
    }
    fn actor_fall(&mut self, _: &Biped, actor: u32) {
        self.calls.push(format!("actor fall {actor}"));
    }
    fn remove(&mut self, _: &Biped) {
        self.calls.push("remove".into());
    }
    fn vehicle_callout(&mut self, _: &Biped, actor: u32) {
        self.calls.push(format!("callout {actor}"));
    }
    fn exit_seat(&mut self, _: &Biped) {
        self.calls.push("exit seat".into());
    }
    fn eject(&mut self, _: &Biped) {
        self.calls.push("eject".into());
    }
}

fn def(flags: u32) -> Definition {
    Definition {
        flags,
        unit_flags: 0,
        moving_turning_speed: 3.0,
        stationary_turning: 0.9,
        jump_velocity: 0.08,
        flight: [0.0; 4],
        angular_maximum: [0.0; 2],
    }
}

fn biped() -> Biped {
    Biped { frame: Frame::default(), state: BipedState::default() }
}

fn unit(v: [f32; 3]) -> bool {
    ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) - 1.0).abs() < 1e-5
}

#[test]
fn the_local_random_steps_its_seed_and_spans_the_range() {
    let x = X87::new(CONTROL);
    let mut seed = 0;
    let r = f32::from_bits(x.store32(local_random(&x, &mut seed, 1.0, 3.0)));
    assert_eq!(seed, 0x3c6e_f35f);
    let expected = (f64::from(0x3c6e_u32) * f64::from(INV_65535)) * 2.0 + 1.0;
    assert_eq!(r, expected as f32);
    for _ in 0..1000 {
        let r = f32::from_bits(x.store32(local_random(&x, &mut seed, TUMBLE[0], TUMBLE[1])));
        assert!((TUMBLE[0]..=TUMBLE[1]).contains(&r));
    }
}

#[test]
fn the_difficulty_row_answers_one_without_a_table_and_holds_the_difficulty() {
    assert_eq!(difficulty_value(None, 2), 1.0);
    let row = Some([0.5, 1.0, 1.5, 2.0]);
    assert_eq!(difficulty_value(row, 2), 1.5);
    assert_eq!(difficulty_value(row, 7), 2.0);
    assert_eq!(difficulty_value(row, -1), 0.5);
}

#[test]
fn a_short_fall_asks_nothing_and_a_long_one_asks_for_the_airborne_animation() {
    let d = def(0);
    let mut b = biped();
    b.state.flags = flag::AIRBORNE;
    b.state.airborne_ticks = 3;
    let mut r: Requests = [0, 1];
    airborne(&mut b, &d, &mut r);
    assert_eq!(r, [0, 1]);
    b.state.airborne_ticks = 4;
    airborne(&mut b, &d, &mut r);
    assert_eq!(r[0], request::AIRBORNE);
    // A flying biped's fall is never long, unless it is limp.
    let mut r: Requests = [0, 0];
    airborne(&mut b, &def(definition_flag::FLYING), &mut r);
    assert_eq!(r[0], 0);
    // The landing animation byte keeps its request.
    b.frame.animation_turn = 0x27;
    airborne(&mut b, &d, &mut r);
    assert_eq!(r[0], request::KEPT);
}

#[test]
fn a_tumbling_fall_kicks_the_angular_velocity_and_turns_the_biped() {
    let mut b = biped();
    b.state.flags = flag::AIRBORNE;
    b.state.airborne_ticks = 10;
    b.frame.local_seed = 12345;
    let mut r: Requests = [0, 0];
    airborne(&mut b, &def(tag_flag::TUMBLES), &mut r);
    // Upright: a level axis at a random angle, two draws.
    let w = b.frame.angular;
    let len = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    assert!((TUMBLE[0] - 1e-6..=TUMBLE[1] + 1e-6).contains(&len), "{w:?}");
    assert_eq!(w[2], 0.0);
    assert_ne!(b.frame.local_seed, 12345);
    assert!(unit(b.frame.forward) && unit(b.frame.up));
    let d = b.frame.forward.iter().zip(&b.frame.up).map(|(a, c)| a * c).sum::<f32>();
    assert!(d.abs() < 1e-5);
    assert_ne!(b.frame.up, UP);
    assert_eq!(r[0], request::AIRBORNE);
}

#[test]
fn the_tumble_with_no_angular_velocity_keeps_forward_and_up() {
    let mut f = Frame { forward: [0.0, 1.0, 0.0], ..Frame::default() };
    tumble(&mut f);
    assert_eq!(f.forward, [0.0, 1.0, 0.0]);
    assert_eq!(f.up, UP);
}

#[test]
fn a_limp_biped_lies_or_falls_and_its_ragdoll_runs_while_its_counter_is_short() {
    let d = def(0);
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.limp = true;
    let mut r: Requests = [0, 1];
    limp(&mut b, &d, &mut r, &mut rec);
    assert_eq!(r, [request::LIMP, 0]);
    b.state.airborne_ticks = 3;
    limp(&mut b, &d, &mut r, &mut rec);
    assert_eq!(r, [request::LIMP_FALLING, 0]);
    limp(&mut b, &def(tag_flag::LIMP_NO_FALL), &mut r, &mut rec);
    assert_eq!(r, [request::LIMP, 0]);
    b.state.flags |= RAGDOLL;
    b.frame.ragdoll = [1, 4];
    let mut r: Requests = [7, 1];
    limp(&mut b, &d, &mut r, &mut rec);
    assert_eq!(r, [7, 0]);
    assert_eq!(rec.calls, ["ragdoll"]);
}

#[test]
fn an_action_ends_at_its_length_and_plays_its_effect_on_its_second_tick() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.state.action = 0;
    b.frame.action_ticks = [0, 3];
    let g = Globals::default();
    let mut r: Requests = [0, 0];
    action(&mut b, &g, &mut r, &mut rec);
    assert_eq!((r[0], b.state.action, rec.calls.len()), (request::ACTION, 0, 0));
    action(&mut b, &g, &mut r, &mut rec);
    assert_eq!(rec.calls, ["effect 5 0", "effect 5 1"]);
    action(&mut b, &g, &mut r, &mut rec);
    assert_eq!(b.state.action, u16::MAX);
    assert_eq!(b.frame.action_ticks, [3, 3]);
    b.state.action = 1;
    b.frame.action_ticks = [0, 9];
    action(&mut b, &g, &mut r, &mut rec);
    assert_eq!(r[0], request::ACTION_ONE);
}

#[test]
fn the_settle_effect_plays_after_three_ticks_while_the_biped_moves() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.state.state_ticks = 4;
    b.frame.velocity = [0.01, 0.0, 0.0];
    settle(&b, &mut rec);
    assert!(rec.calls.is_empty());
    b.frame.velocity = [0.05, 0.0, 0.0];
    settle(&b, &mut rec);
    assert_eq!(rec.calls, ["effect 2 0", "effect 2 1"]);
}

#[test]
fn a_footstep_plays_at_each_foot_frame_while_moving() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.animation_turn = 5;
    b.frame.throttle = [1.0, 0.0, 0.0];
    b.frame.feet = Some(Feet { frame: 4, left: 4, right: 12 });
    footsteps(&mut b, &mut rec);
    b.frame.feet = Some(Feet { frame: 12, left: 4, right: 12 });
    b.frame.animation_state = 2;
    footsteps(&mut b, &mut rec);
    b.frame.feet = Some(Feet { frame: 7, left: 4, right: 12 });
    footsteps(&mut b, &mut rec);
    assert_eq!(rec.calls, ["effect 0 0", "effect 1 1"]);
    // Standing plays the stand effect on the animation's first frame.
    b.frame.animation_turn = 2;
    b.frame.feet = Some(Feet { frame: 0, left: 0, right: 0 });
    footsteps(&mut b, &mut rec);
    assert_eq!(&rec.calls[2..], ["effect 3 0", "effect 3 1"]);
}

#[test]
fn the_settle_counter_runs_to_three_after_a_turn() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.state.turn_mode = 1;
    footsteps(&mut b, &mut rec);
    assert_eq!(b.frame.settle_ticks, 1);
    b.state.turn_mode = 0;
    for n in [2, 3] {
        footsteps(&mut b, &mut rec);
        assert_eq!(b.frame.settle_ticks, n);
    }
    footsteps(&mut b, &mut rec);
    assert_eq!(b.frame.settle_ticks, 0);
    assert_eq!(rec.calls, ["effect 3 0", "effect 3 1"]);
}

#[test]
fn the_melee_timer_starts_on_a_players_press_and_strikes_on_its_tick() {
    let mut rec = Rec { melee: Some([3, 2]), ..Rec::default() };
    let mut b = biped();
    b.frame.control_flags = MELEE_PRESS;
    melee(&mut b, &mut rec);
    assert!(rec.calls.is_empty(), "no player, no melee");
    b.frame.player = 0;
    melee(&mut b, &mut rec);
    assert_eq!(b.frame.melee, [3, 2]);
    melee(&mut b, &mut rec);
    melee(&mut b, &mut rec);
    melee(&mut b, &mut rec);
    assert_eq!(b.frame.melee, [0, 2]);
    assert_eq!(rec.calls, ["melee start", "melee strike"]);
}

#[test]
fn an_actor_long_in_the_air_probes_at_most_every_fifteen_ticks() {
    let d = def(0);
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.actors[0] = 7;
    b.state.airborne_ticks = 31;
    b.frame.game_time = 100;
    actor_fall(&mut b, &d, &mut rec);
    b.frame.game_time = 115;
    actor_fall(&mut b, &d, &mut rec);
    b.frame.game_time = 116;
    actor_fall(&mut b, &d, &mut rec);
    assert_eq!(rec.calls, ["actor fall 7", "actor fall 7"]);
    assert_eq!(b.frame.probe_time, 116);
    b.state.airborne_ticks = 30;
    b.frame.game_time = 200;
    actor_fall(&mut b, &d, &mut rec);
    assert_eq!(rec.calls.len(), 2);
}

#[test]
fn a_biped_outside_the_structure_below_the_floor_is_removed() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.position[2] = -2001.0;
    let g = Globals::default();
    out_of_world(&mut b, &g, &mut rec);
    assert!(rec.calls.is_empty());
    b.frame.outside = true;
    out_of_world(&mut b, &g, &mut rec);
    assert_eq!(rec.calls, ["remove"]);
    out_of_world(&mut b, &Globals { no_kill_below: true, ..g }, &mut rec);
    assert_eq!(rec.calls.len(), 1);
}

#[test]
fn a_seated_biped_is_not_moved_and_reaches_the_animation_update() {
    let d = def(0);
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.parented = true;
    b.frame.position = [1.0, 2.0, 3.0];
    b.frame.velocity = [0.1, 0.0, 0.0];
    b.frame.parent.kind = kind::VEHICLE;
    let before = b;
    update(&mut b, &d, &Globals::default(), &mut rec, &mut Plane::ground(0.0)).unwrap();
    assert_eq!(b, before, "the parent places a seated biped");
    assert_eq!(rec.calls, ["animation 0x0"]);
}

#[test]
fn a_rider_leaves_on_its_exit_request_and_a_flipped_vehicle_ejects_it() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.parented = true;
    b.frame.parent = super::super::Parent { kind: kind::VEHICLE, flags: seated::PARENT_EJECTS, up: [0.0, 0.0, -1.0], ..Default::default() };
    b.frame.control_flags = seated::EXIT;
    let mut r: Requests = [0, 0];
    seated::seated(&mut b, &Globals::default(), &mut r, &mut rec);
    assert_eq!(rec.calls, ["exit seat", "eject"]);
    seated::seated(&mut b, &Globals { no_flip_exit: true, ..Globals::default() }, &mut r, &mut rec);
    assert_eq!(rec.calls.len(), 3);
    // Upright, nothing ejects.
    b.frame.parent.up = [0.0, 0.0, 1.0];
    b.frame.control_flags = 0;
    seated::seated(&mut b, &Globals::default(), &mut r, &mut rec);
    assert_eq!(rec.calls.len(), 3);
}

#[test]
fn a_seated_actor_calls_out_about_its_vehicle_through_the_host() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.parented = true;
    b.frame.parent = super::super::Parent { kind: kind::VEHICLE, unit_flags: seated::CALLS_OUT, ticks: 31, ..Default::default() };
    b.frame.actors[0] = 9;
    b.frame.seated_ticks = 0x79;
    let mut r: Requests = [0, 0];
    seated::seated(&mut b, &Globals::default(), &mut r, &mut rec);
    seated::seated(&mut b, &Globals::default(), &mut r, &mut rec);
    assert_eq!(rec.calls, ["callout 9"], "the probe waits fifteen ticks");
}

#[test]
fn a_biped_riding_a_biped_asks_for_the_riding_animation_with_the_parents_limp_bit() {
    let mut rec = Rec::default();
    let mut b = biped();
    b.frame.parent.kind = kind::BIPED;
    let mut r: Requests = [0, 0];
    seated::seated(&mut b, &Globals::default(), &mut r, &mut rec);
    assert_eq!(r, [0x20, 0]);
    b.frame.parent.limp = true;
    seated::seated(&mut b, &Globals::default(), &mut r, &mut rec);
    assert_eq!(r, [0x24, 0]);
}

#[test]
fn the_after_stage_picks_by_the_bipeds_state() {
    let d = def(0);
    let mut rec = Rec::default();
    let mut b = biped();
    b.state.flags = flag::AIRBORNE;
    b.state.airborne_ticks = 5;
    let mut r: Requests = [0, 0];
    after(&mut b, &d, &Globals::default(), &mut r, &mut rec);
    assert_eq!(r[0], request::AIRBORNE);
    // On the ground with an action: the action's request.
    b.state.flags = 0;
    b.state.action = 2;
    b.frame.action_ticks = [0, 10];
    after(&mut b, &d, &Globals::default(), &mut r, &mut rec);
    assert_eq!(r[0], request::ACTION);
}
