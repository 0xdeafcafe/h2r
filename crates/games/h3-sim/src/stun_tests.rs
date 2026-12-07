//! The stun against hand-worked values of the formulas in
//! docs/games/h3/notes/2026-12-06-h3-bipeds-stun-impulse-dash.md. Synthetic
//! numbers; no tag or map is read.

use std::sync::Arc;

use sim_objects::movement::Kind;
use sim_objects::steps::{Motion, MovementStep, StepHost};
use sim_tags::formats::TagFormat;
use sim_tags::generated::Bipd;
use sim_tags::{Decode, Fault, TagBytes, TagLoc};
use sim_world::Store;

use crate::ground::DT;
use crate::seam::Halo3Movement;
use crate::stun::*;
use crate::{H3Store, Step};

fn near(a: f32, b: f32, eps: f32) {
    assert!((a - b).abs() <= eps, "{a} is not within {eps} of {b}");
}

/// The retail biped's stun duration, seconds.
const DURATION: f32 = 1.7;

#[test]
fn the_task_counts_the_duration_in_ticks_rounded_and_stops_at_a_byte() {
    // 1.7 s at 30 ticks: 51.0000015 + 0.5 truncates to 51.
    let s = start(DURATION, false, false, 7);
    assert_eq!((s.ticks, s.dead_physics, s.seed), (51, false, 7));
    // 0.04 s is 1.7, a count of 1; a long stun is cut to 255.
    assert_eq!(start(0.04, true, false, 7).ticks, 1);
    assert!(!start(0.04, true, false, 7).dead_physics);
    assert_eq!(start(100.0, false, false, 7).ticks, 255);
}

#[test]
fn a_dead_physics_biped_jitters_the_count_by_the_stream_and_goes_to_its_dead_mode() {
    // The stream from 0 steps to 0x3c6ef35f; its high half 0x3c6e (15470) times
    // half the count (25) is 386750, and a sixteenth-bit shift of that is 5.
    assert_eq!(next_seed(0), 0x3c6e_f35f);
    let s = start(DURATION, true, false, 0);
    assert_eq!((s.ticks, s.dead_physics, s.seed), (56, true, 0x3c6e_f35f));
    // Already in the dead physics mode: no jitter, no switch, the stream is untouched.
    let s = start(DURATION, true, true, 0);
    assert_eq!((s.ticks, s.dead_physics, s.seed), (51, false, 0));
    // The sum wraps as a byte: 255 plus 15470 * 127 >> 16 (29) is 284, which is 28.
    let s = start(100.0, true, false, 0);
    assert_eq!((s.ticks, s.dead_physics), (28, true));
}

#[test]
fn the_count_runs_down_to_zero_and_the_fraction_is_its_share_of_the_duration() {
    assert_eq!((count_down(3), count_down(1), count_down(0)), (2, 0, 0));
    near(fraction(51, DURATION), 1.0, 1e-6);
    near(fraction(25, DURATION), 25.0 / 30.0 / 1.7, 1e-6);
    assert_eq!(fraction(0, DURATION), 0.0);
    // No duration: 0 over 0 is NaN, and a NaN damps nothing.
    assert!(fraction(0, 0.0).is_nan());
    assert_eq!(damping(0, 0.0), None);
    assert_eq!(damping(0, DURATION), None);
    near(damping(25, DURATION).unwrap(), 0.490_196_1, 1e-6);
}

fn numbers() -> HitNumbers {
    HitNumbers { stun: 0.4, maximum_stun: 0.8, stun_time: 0.5, minimum_time: 0.2, maximum_time: 1.0, ticks_per_second: 30 }
}

#[test]
fn a_hit_adds_its_scale_of_stun_up_to_the_scale_of_the_maximum() {
    // Scale 0.5: a gain of 0.2 each hit and a cap of 0.4.
    let n = numbers();
    let a = hit(Hit::default(), &n, 0.5, true, true).unwrap();
    near(a.term, 0.2, 1e-7);
    let b = hit(a, &n, 0.5, true, true).unwrap();
    near(b.term, 0.4, 1e-7);
    // At the cap the term stays.
    assert_eq!(hit(b, &n, 0.5, true, true).unwrap().term, b.term);
    // A scale of 2 has a cap of 1.6, cut to 1, and a gain of 0.8.
    let a = hit(Hit::default(), &n, 2.0, true, true).unwrap();
    near(a.term, 0.8, 1e-7);
    assert_eq!(hit(a, &n, 2.0, true, true).unwrap().term, 1.0);
}

#[test]
fn a_negative_gain_is_none_and_a_nan_cap_is_none() {
    let n = numbers();
    let a = hit(Hit::default(), &n, -1.0, true, true).unwrap();
    assert_eq!(a.term, 0.0);
    let nan = HitNumbers { maximum_stun: f32::NAN, ..n };
    assert_eq!(hit(Hit::default(), &nan, 0.5, true, true).unwrap().term, 0.0);
}

#[test]
fn a_hits_ticks_rise_to_the_minimum_add_the_stun_time_and_stop_at_the_maximum() {
    // 0.5 s is 15 ticks, the minimum 0.2 s is 6 and the maximum 1 s is 30.
    let n = numbers();
    let a = hit(Hit::default(), &n, 0.5, true, true).unwrap();
    assert_eq!(a.ticks, 21);
    let b = hit(a, &n, 0.5, true, true).unwrap();
    assert_eq!(b.ticks, 30);
    // Above the minimum already: only the stun time is added.
    let c = hit(Hit { term: 0.0, ticks: 10 }, &n, 0.5, true, true).unwrap();
    assert_eq!(c.ticks, 25);
}

#[test]
fn a_hit_stuns_only_a_player_in_a_game_of_mode_two_by_a_damage_with_a_stun() {
    let n = numbers();
    assert_eq!(hit(Hit::default(), &n, 0.5, false, true), None);
    assert_eq!(hit(Hit::default(), &n, 0.5, true, false), None);
    assert_eq!(hit(Hit::default(), &HitNumbers { stun: 0.0, ..n }, 0.5, true, true), None);
    assert_eq!(hit(Hit::default(), &HitNumbers { stun: f32::NAN, ..n }, 0.5, true, true), None);
}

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

fn bipd(flags: u32) -> Arc<Bipd> {
    let mut b = Bipd::decode(&Zeros, 0).expect("a bipd of zeros decodes");
    b.crouch_transition_velocity = 5.0;
    b.downhill_velocity_scale = 1.0;
    b.uphill_velocity_scale = 1.0;
    b.stun_duration = DURATION;
    b.flags = flags;
    Arc::new(b)
}

struct Host {
    store: H3Store,
    motion: Motion,
    written: Option<Motion>,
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
        Some(bipd(0))
    }
}

fn host(ticks: u16) -> Host {
    let mut store = H3Store::new();
    store.create(7, TagFormat::Halo3);
    store.objects.get_mut(&7).unwrap().stun_ticks = ticks;
    let motion = Motion { root_motion: [0.05, 0.0, 0.0], ground_normal: Some([0.0, 0.0, 1.0]), ..Motion::default() };
    Host { store, motion, written: None }
}

#[test]
fn a_stunned_biped_counts_down_and_its_ground_change_is_damped_by_the_fraction() {
    // The unstunned tick (the ground tests') changes the velocity to
    // [0.16, 0, -0.24]; the stun takes one tick off 26 and damps the
    // horizontal change by 1 - 25 dt / 1.7.
    let mut h = host(26);
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    let k = 1.0 - (DT * 25.0) / DURATION;
    let v = h.written.unwrap().velocity;
    near(v[0], 0.16 * k, 1e-6);
    near(v[1], 0.0, 1e-7);
    near(v[2], -0.24, 1e-6);
    assert_eq!(h.store.get(7).unwrap().stun_ticks, 25);
    // The last tick of the count leaves nothing to damp.
    let mut h = host(1);
    assert_eq!(Halo3Movement.step(Kind::Biped, 7, &mut h), Step::Ran);
    near(h.written.unwrap().velocity[0], 0.16, 1e-6);
    assert_eq!(h.store.get(7).unwrap().stun_ticks, 0);
}

#[test]
fn the_store_starts_the_task_on_a_halo_3_biped_only() {
    let mut s = H3Store::new();
    s.create(7, TagFormat::Halo3);
    let b = bipd(DEAD_PHYSICS_WHEN_STUNNED);
    let start = s.start_stun(7, &b, false, 0).unwrap();
    assert_eq!((start.ticks, start.dead_physics), (56, true));
    assert_eq!(s.get(7).unwrap().stun_ticks, 56);
    assert_eq!(s.start_stun(8, &b, false, 0), None);
    // Without the flag the count is the plain 51.
    let start = s.start_stun(7, &bipd(0), false, 0).unwrap();
    assert_eq!((start.ticks, start.dead_physics, start.seed), (51, false, 0));
}

// ---- the hit stun's countdown, the dead exit and the store's hit

#[test]
fn decay_counts_down_and_clears_the_term() {
    assert_eq!(decay(Hit { term: 0.5, ticks: 0 }), Hit { term: 0.5, ticks: 0 });
    assert_eq!(decay(Hit { term: 0.5, ticks: 3 }), Hit { term: 0.5, ticks: 2 });
    assert_eq!(decay(Hit { term: 0.5, ticks: 1 }), Hit { term: 0.0, ticks: 0 });
}

#[test]
fn the_dead_mode_exits_only_for_the_last_count() {
    assert!(leaves_dead(1, true, true, false));
    assert!(!leaves_dead(2, true, true, false));
    assert!(!leaves_dead(1, false, true, false));
    assert!(!leaves_dead(1, true, false, false));
    assert!(!leaves_dead(1, true, true, true));
}

#[test]
fn the_store_keeps_a_players_hit_stun_and_its_penalty() {
    let mut s = H3Store::new();
    let numbers = HitNumbers {
        stun: 0.5,
        maximum_stun: 1.0,
        stun_time: 1.0,
        minimum_time: 0.0,
        maximum_time: 1000.0,
        ticks_per_second: 30,
    };
    // Not in the store: dropped.
    assert!(s.hit_stun(1, &numbers, 0.8, 1.0, true, true).is_none());
    let mut o = crate::state::H3Object::default();
    o.handle = 1;
    s.objects.insert(1, o);
    // Not a player, or not multiplayer: no stun.
    assert!(s.hit_stun(1, &numbers, 0.8, 1.0, false, true).is_none());
    assert!(s.hit_stun(1, &numbers, 0.8, 1.0, true, false).is_none());
    let got = s.hit_stun(1, &numbers, 0.8, 1.0, true, true).expect("stuns");
    let object = &s.objects[&1];
    assert_eq!(object.stun_term(), got.term);
    assert_eq!(object.hit_stun_ticks, got.ticks);
    assert_eq!(object.stun_penalty_bits, 0.8f32.to_bits());
    assert!(got.term > 0.0 && got.ticks > 0);
}
