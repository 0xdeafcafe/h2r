//! Unit tests of the target selection ports: each runs the port on a store it builds and reads the store
//! and the calls it makes out through a probing host.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use guest_layout::Off;
use sim_objects::ObjectRecord;
use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::records::{Actor, Prop, PropRef, Track};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

/// A host that records every callout, answers it from `answers` (`Ret::none()` for an address with no answer), and
/// holds guest memory as bytes.
#[derive(Default)]
struct Probe {
    calls: Vec<(u32, Args)>,
    answers: BTreeMap<u32, Ret>,
    mem: BTreeMap<u32, u8>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        let ret = self.answers.get(&addr).copied().unwrap_or(Ret::none());
        Box::pin(async move { ret })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.mem.get(&(addr + i as u32)).copied().unwrap_or(0);
        }
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(addr + i as u32, *b);
        }
    }
}

/// An `AiCx` over the world `$w`, at tick 100 and 30 Hz.
macro_rules! cx_of {
    ($w:expr) => {{
        let w = &mut $w;
        let game = Box::leak(Box::new(Game::default()));
        let nav = Box::leak(Box::new(Nav::default()));
        AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &w.players,
            game,
            rng: &mut w.rng,
            tick: Tick::new(100, 30),
            tags: &w.tags,
            nav,
            host: &mut w.probe,
        }
    }};
}

struct World {
    ai: Ai,
    objects: Objects,
    players: Players,
    rng: Rng,
    tags: AiTags,
    probe: Probe,
}

fn drive<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Runs `$body` (an expression that may `.await`) with `$cx` an `AiCx` over the world `$w`.
macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {{
        let mut $cx = cx_of!($w);
        drive(async { $body })
    }};
}

/// Where the tag index, a definition and its blocks sit in the probe's guest memory.
const TAGS: u32 = 0x7000;
const DEFINITION: u32 = 0x7100;
const SEATS: u32 = 0x7200;
const WEAPON_DEFINITION: u32 = 0x7300;

impl World {
    fn new() -> Self {
        let mut ai = Ai::new();
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        let mut probe = Probe::default();
        // `cbd50` answers none for every slot unless a test says otherwise.
        probe.answers.insert(0xcbd50, Ret::eax(NONE));
        World {
            ai,
            objects: Objects::default(),
            players: Players::default(),
            rng: Rng::new(1),
            tags: AiTags::default(),
            probe,
        }
    }

    fn put32(&mut self, at: u32, v: u32) {
        self.probe.write_mem(at, &v.to_le_bytes());
    }

    fn put_f(&mut self, at: u32, v: f32) {
        self.put32(at, v.to_bits());
    }

    fn actor(&mut self) -> Handle {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_prop_refs(NONE);
        a.set_clump(NONE);
        a.set_unit(NONE);
        a.set_o338(NONE);
        a.set_o26c(NONE);
        a.set_character(NONE);
        a.set_team(1);
        a.set_o31c(-1);
        a.set_command_script(NONE);
        a.set_squad(NONE);
        h
    }

    fn object(&mut self, kind: u8, definition: u32) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0..4].copy_from_slice(&definition.to_le_bytes());
        body[0xaa] = kind;
        for at in [0xc, 0x10, 0x14, 0x12c, 0x13c] {
            body[at..at + 4].copy_from_slice(&NONE.to_le_bytes());
        }
        body[0x1fc..0x1fe].copy_from_slice(&(-1i16).to_le_bytes());
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn set_u32(&mut self, object: u32, at: u32, v: u32) {
        let h = self.objects.handle_at(object as u16).expect("live");
        self.objects.get_mut(h).expect("live").set_field(Off::<u32>::new(at), v);
    }

    fn set_u8(&mut self, object: u32, at: u32, v: u8) {
        let h = self.objects.handle_at(object as u16).expect("live");
        self.objects.get_mut(h).expect("live").set_field(Off::<u8>::new(at), v);
    }

    fn set_i16(&mut self, object: u32, at: u32, v: i16) {
        let h = self.objects.handle_at(object as u16).expect("live");
        self.objects.get_mut(h).expect("live").set_field(Off::<i16>::new(at), v);
    }

    fn set_f(&mut self, object: u32, at: u32, v: f32) {
        self.set_u32(object, at, v.to_bits());
    }

    /// A prop of `object`, hostile or not, with no actor of its own.
    fn prop(&mut self, object: u32, hostile: bool) -> u32 {
        let h = self.ai.props.alloc(Prop::default()).expect("room");
        let p = self.ai.props.get_mut(h).expect("live");
        p.set_object(object);
        p.set_actor(NONE);
        p.set_o23(u8::from(hostile));
        h.raw()
    }

    fn track(&mut self) -> u32 {
        self.ai.tracks.alloc(Track::default()).expect("room").raw()
    }

    /// A reference of `actor` to `prop` first in the actor's list, of kind 1, with `track`.
    fn reference(&mut self, actor: Handle, prop: u32, track: Option<u32>, state: i16) -> u32 {
        let object = l2::prop(&self.ai, prop).object();
        let head = self.ai.actors.get(actor).expect("live").prop_refs();
        let h = self.ai.prop_refs.alloc(PropRef::default()).expect("room");
        let r = self.ai.prop_refs.get_mut(h).expect("live");
        r.set_prop(prop);
        r.set_object(object);
        r.set_track(track.unwrap_or(NONE));
        r.set_o18(1);
        r.set_o24(state);
        r.set_o27(1);
        r.set_o28(5.0);
        r.set_next(head);
        self.ai.actors.get_mut(actor).expect("live").set_prop_refs(h.raw());
        h.raw()
    }

    fn block8(&mut self, track: u32, at: usize, v: u8) {
        l2::tb(&mut cx_of!(*self), track)[at] = v;
    }

    fn block_f(&mut self, track: u32, at: usize, v: f32) {
        wrf(l2::tb(&mut cx_of!(*self), track), at, v);
    }

    fn block_f_of(&self, track: u32, at: usize) -> f32 {
        rdf(l2::track_block(l2::track(&self.ai, track)), at)
    }

    fn block16(&self, track: u32, at: usize) -> u16 {
        rd16(l2::track_block(l2::track(&self.ai, track)), at)
    }

    /// One actor, a hostile prop, a track and a reference to it at `state`.
    fn one(&mut self, state: i16) -> (Handle, u32, u32, u32) {
        let a = self.actor();
        let object = self.object(0, 0);
        let p = self.prop(object, true);
        let t = self.track();
        let r = self.reference(a, p, Some(t), state);
        (a, p, t, r)
    }
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-5, "{a} is not {b}");
}

/// `actor_perception_aiming_vector_test_blockage` over three guest vectors.
fn line(point: [f32; 3], direction: [f32; 3]) -> (u32, f32, [f32; 3]) {
    let mut w = World::new();
    for (i, v) in [point, [0.0; 3], direction].iter().enumerate() {
        for (j, f) in v.iter().enumerate() {
            w.put_f(0x100 + i as u32 * 0x10 + j as u32 * 4, *f);
        }
    }
    let (mut d, mut v) = (7.0f32, [7.0f32; 3]);
    let code = actor_perception_aiming_vector_test_blockage(&mut cx_of!(w), 0x100, 0x110, 0x120, Some(&mut d), Some(&mut v));
    (code, d, v)
}

#[test]
fn a_direction_of_no_length_gives_zero_and_the_defaults() {
    assert_eq!(line([10.0, 0.0, 0.0], [0.0; 3]), (0, 0.0, [0.0; 3]));
}

#[test]
fn a_point_ahead_and_a_little_raised_is_code_two() {
    let (code, distance, vector) = line([10.0, 0.0, 0.5], [1.0, 0.0, 0.0]);
    assert_eq!(code, 2);
    near(distance, 10.0);
    assert_eq!(vector, [0.0, 0.0, -0.5]);
}

#[test]
fn a_point_that_leans_away_is_code_one_and_a_point_far_off_is_none() {
    assert_eq!(line([10.0, 0.0, -0.7], [1.0, 0.0, 0.0]).0, 1);
    assert_eq!(line([10.0, 0.8, 0.0], [1.0, 0.0, 0.0]).0, 1);
    assert_eq!(line([10.0, 2.0, 0.0], [1.0, 0.0, 0.0]).0, 0);
    assert_eq!(line([10.0, 0.0, 5.0], [1.0, 0.0, 0.0]).0, 0);
}

#[test]
fn a_point_behind_gives_zero_with_its_distance() {
    let (code, distance, vector) = line([-10.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!((code, vector), (0, [0.0; 3]));
    near(distance, 10.0);
}

#[test]
fn the_level_of_a_reference_by_its_state_and_track() {
    let mut w = World::new();
    let (_, _, t, r) = w.one(0);
    let level = |w: &mut World| set_prop_class(&mut cx_of!(*w), r);
    assert_eq!(level(&mut w), 0);
    l2::prop_ref_mut(&mut w.ai, r).set_o24(3);
    // Nothing noticed: the ticks since the block's `+0x10` are 100, over a second.
    assert_eq!(level(&mut w), 4);
    assert_eq!(w.block16(t, 0), 4);
    l2::prop_ref_mut(&mut w.ai, r).set_o18(2);
    assert_eq!(level(&mut w), 0);
    l2::prop_ref_mut(&mut w.ai, r).set_o18(6);
    w.block8(t, 0x88, 1);
    assert_eq!(level(&mut w), 3);
    w.block8(t, 0x69, 1);
    assert_eq!(level(&mut w), 2);
    w.block8(t, 0x2a, 1);
    assert_eq!(level(&mut w), 0xc);
    // The observation's byte `+0x5e` (the track's `+4`, for a track-held reference of kind 6): level 1 beats all.
    l2::prop_ref_mut(&mut w.ai, r).set_o18(1);
    let tr = l2::track_mut(&mut w.ai, t);
    tr.bytes[4 + 0x5e] = 1;
    assert_eq!(level(&mut w), 1);
}

#[test]
fn a_recent_track_at_state_three_is_five_once_it_has_run_five_ticks() {
    let mut w = World::new();
    let (_, _, t, r) = w.one(3);
    l2::prop_ref_mut(&mut w.ai, r).set_o28(1.0);
    l2::wr32(l2::tb(&mut cx_of!(w), t), 0x10, 95);
    l2::wr16(l2::tb(&mut cx_of!(w), t), 0, 5);
    assert_eq!(set_prop_class(&mut cx_of!(w), r), 5);
    l2::wr16(l2::tb(&mut cx_of!(w), t), 0, 4);
    assert_eq!(set_prop_class(&mut cx_of!(w), r), 4);
}

#[test]
fn states_one_and_two_are_graded_by_nearness_and_the_blocks_byte() {
    let mut w = World::new();
    let (_, _, t, r) = w.one(1);
    let level = |w: &mut World| set_prop_class(&mut cx_of!(*w), r);
    l2::prop_ref_mut(&mut w.ai, r).set_o27(0);
    assert_eq!(level(&mut w), 6);
    l2::prop_ref_mut(&mut w.ai, r).set_o27(1);
    l2::prop_ref_mut(&mut w.ai, r).set_o28(0.5);
    assert_eq!(level(&mut w), 0xb);
    l2::prop_ref_mut(&mut w.ai, r).set_o28(5.0);
    w.block8(t, 0x39, 3);
    assert_eq!(level(&mut w), 7);
    l2::prop_ref_mut(&mut w.ai, r).set_o28(20.0);
    assert_eq!(level(&mut w), 6);
    w.block8(t, 0x39, 2);
    // The observation of a kind 1 reference with a track is the track's `+4`: byte `+0x63` clear.
    assert_eq!(level(&mut w), 8);
    l2::track_mut(&mut w.ai, t).bytes[4 + 0x63] = 1;
    assert_eq!(level(&mut w), 9);
    w.block8(t, 0x39, 1);
    assert_eq!(level(&mut w), 0xa);
}

#[test]
fn the_tracks_float_settles_toward_the_target() {
    let mut w = World::new();
    let (_, _, t, r) = w.one(3);
    w.block_f(t, 0x54, 2.0);
    set_awareness(&mut cx_of!(w), t, r);
    // Held to 1, the reference's byte `+0x27` is 1 (below 2): the target is 0, so 0.995 of 1.
    near(w.block_f_of(t, 0x54), 0.995);
    w.block8(t, 0x2a, 1);
    set_awareness(&mut cx_of!(w), t, r);
    near(w.block_f_of(t, 0x54), 1.0);
    w.block8(t, 0x2a, 0);
    l2::prop_ref_mut(&mut w.ai, r).set_o27(2);
    w.block8(t, 0x39, 3);
    w.block_f(t, 0x54, 0.0);
    set_awareness(&mut cx_of!(w), t, r);
    near(w.block_f_of(t, 0x54), 0.3);
    w.block8(t, 0x39, 4);
    w.block_f(t, 0x54, 1.0);
    set_awareness(&mut cx_of!(w), t, r);
    near(w.block_f_of(t, 0x54), 0.995);
}

#[test]
fn an_actor_with_no_unit_does_not_pass_the_seat_test() {
    let mut w = World::new();
    let a = w.actor();
    assert!(!actor_has_scary_weapon(&cx_of!(w), a.raw()));
}

#[test]
fn nothing_is_seen_by_no_unit_a_flagged_unit_or_a_thing() {
    let mut w = World::new();
    assert_eq!(with_cx!(w, cx, actor_get_inherent_scariness(&mut cx, NONE).await), 0.0);
    let thing = w.object(2, 0);
    assert_eq!(with_cx!(w, cx, actor_get_inherent_scariness(&mut cx, thing).await), 0.0);
    let flagged = w.object(0, 0);
    w.set_u8(flagged, 0x10a, 4);
    assert_eq!(with_cx!(w, cx, actor_get_inherent_scariness(&mut cx, flagged).await), 0.0);
}

#[test]
fn a_riders_seat_and_both_weapons_add_up() {
    let mut w = World::new();
    w.put32(0x4e3b44, TAGS);
    let tag = |w: &mut World, index: u32, data: u32| w.put32(TAGS + index * 16 + 8, data);
    tag(&mut w, 3, DEFINITION);
    tag(&mut w, 4, WEAPON_DEFINITION);
    w.put32(DEFINITION + 0x1cc, SEATS);
    w.put_f(SEATS + 0xb0 + 0x38, 7.0);
    w.put_f(WEAPON_DEFINITION + 0x238, 2.5);
    let vehicle = w.object(1, 3);
    let weapon = w.object(2, 4);
    let unit = w.object(0, 0);
    w.set_u32(unit, 0x14, vehicle);
    w.set_i16(unit, 0x1fc, 1);
    // `cbd50` answers the weapon for both slots.
    w.probe.answers.insert(0xcbd50, Ret::eax(weapon));
    // With no globals tag, the sum is the seat's float and the weapon's, twice.
    let seen = with_cx!(w, cx, actor_get_inherent_scariness(&mut cx, unit).await);
    near(seen, 7.0 + 2.5 + 2.5);
    assert_eq!(w.probe.calls.iter().filter(|c| c.0 == 0xcbd50).count(), 2);
}

#[test]
fn a_unit_with_a_driver_link_and_no_actor_takes_the_globals_float() {
    let mut w = World::new();
    w.put32(0x4e034c, 0x7500);
    w.put32(0x7500 + 0xc8, 1);
    w.put32(0x7500 + 0xcc, 0x7600);
    w.put_f(0x7600 + 0x160, 4.0);
    w.put_f(0x7600 + 0x164, 1.0);
    let unit = w.object(0, 0);
    w.set_u32(unit, 0x13c, 5);
    w.probe.answers.insert(0xcbd50, Ret::eax(NONE));
    assert_eq!(with_cx!(w, cx, actor_get_inherent_scariness(&mut cx, unit).await), 4.0);
}

#[test]
fn the_excess_is_what_the_other_has_over_the_actors_own_and_never_below_zero() {
    let mut w = World::new();
    let (a, p, t, r) = w.one(3);
    let other = w.actor();
    l2::prop_mut(&mut w.ai, p).set_actor(other.raw());
    w.ai.actors.get_mut(other).expect("live").set_o2cc(6.0);
    w.ai.actors.get_mut(a).expect("live").set_o2cc(2.5);
    with_cx!(w, cx, set_scariness(&mut cx, a, p, t, r).await);
    near(w.block_f_of(t, 0x60), 3.5);
    w.ai.actors.get_mut(a).expect("live").set_o2cc(9.0);
    with_cx!(w, cx, set_scariness(&mut cx, a, p, t, r).await);
    assert_eq!(w.block_f_of(t, 0x60), 0.0);
}

#[test]
fn a_new_target_replaces_the_old_and_only_a_tracked_reference_is_rescored() {
    let mut w = World::new();
    let (a, _, t, r) = w.one(3);
    w.ai.actors.get_mut(a).expect("live").set_o338(r);
    // The old target has a track: the score is `265d30`'s, which needs a world of its own, so let it be none here.
    l2::prop_ref_mut(&mut w.ai, r).set_track(NONE);
    with_cx!(w, cx, actor_perception_set_target(&mut cx, NONE, a).await);
    assert_eq!(w.ai.actors.get(a).expect("live").o338(), NONE);
    with_cx!(w, cx, actor_perception_set_target(&mut cx, r, a).await);
    assert_eq!(w.ai.actors.get(a).expect("live").o338(), r);
    assert_eq!(w.block_f_of(t, 0x3c), 0.0);
}

#[test]
fn a_prop_that_must_be_ignored_or_has_no_holder_says_no() {
    let mut w = World::new();
    let (a, p, _, r) = w.one(3);
    let mut out = [1.0, 2.0, 3.0];
    l2::prop_mut(&mut w.ai, p).set_o22(1);
    assert!(!with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
    l2::prop_mut(&mut w.ai, p).set_o22(0);
    assert!(!with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
    assert_eq!(out, [1.0, 2.0, 3.0]);
    l2::prop_mut(&mut w.ai, p).set_o25(1);
    // The reference's object has no driver.
    assert!(!with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
}

#[test]
fn a_driven_object_is_taken_at_once_when_the_observation_says_so_or_lately_noticed() {
    let mut w = World::new();
    let (a, p, t, r) = w.one(3);
    l2::prop_mut(&mut w.ai, p).set_o25(1);
    let object = l2::prop(&w.ai, p).object();
    w.set_u32(object, 0x13c, 0x5_0001);
    for i in 0..3 {
        w.set_f(object, 0x168 + i * 4, (i + 1) as f32);
    }
    let mut slot = w.ai.player_slots.slot(0);
    slot.set_player(0x5_0001);
    slot.set_o0c(60);
    w.ai.player_slots.set_slot(0, &slot);
    let mut out = [0.0; 3];
    // Tick 100, noticed at 60: 40 ticks is under 2.5 seconds' 75.
    assert!(with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
    assert_eq!(out, [1.0, 2.0, 3.0]);
    // Not lately, no tally: no.
    slot.set_o0c(10);
    w.ai.player_slots.set_slot(0, &slot);
    assert!(!with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
    // The observation's byte `+0x63` (the track's `+4`) says yes whatever the stamp.
    l2::track_mut(&mut w.ai, t).bytes[4 + 0x63] = 1;
    assert!(with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
}

#[test]
fn another_hostile_reference_in_the_direction_of_the_vector_is_a_yes() {
    let mut w = World::new();
    let (a, p, t, r) = w.one(3);
    l2::prop_mut(&mut w.ai, p).set_o25(1);
    let object = l2::prop(&w.ai, p).object();
    w.set_u32(object, 0x13c, 0x5_0001);
    w.set_f(object, 0x168, 1.0);
    let mut slot = w.ai.player_slots.slot(0);
    slot.set_player(0x5_0001);
    slot.set_o0c(10);
    w.ai.player_slots.set_slot(0, &slot);
    w.ai.actors.get_mut(a).expect("live").set_o324(1);
    // A second reference, hostile, at state 1, its observation 5 ahead of the first's (both in the props, no tracks).
    let other_object = w.object(0, 0);
    let q = w.prop(other_object, true);
    let s = w.reference(a, q, None, 1);
    l2::prop_mut(&mut w.ai, q).bytes[0x58 + 4..0x58 + 8].copy_from_slice(&5.0f32.to_le_bytes());
    let mut out = [0.0; 3];
    assert!(with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
    // Turn the vector away: no.
    w.set_f(object, 0x168, -1.0);
    assert!(!with_cx!(w, cx, actor_perception_friend_prop_is_attacking(&mut cx, r, a, &mut out).await));
    let _ = (t, s);
}

#[test]
fn an_actor_with_no_references_runs_the_two_calls_and_leaves_its_tallies_clear() {
    let mut w = World::new();
    let a = w.actor();
    w.ai.actors.get_mut(a).expect("live").bytes[0x324..0x334].fill(0xaa);
    with_cx!(w, cx, actor_situation_update(&mut cx, a).await);
    let actor = w.ai.actors.get(a).expect("live");
    assert_eq!(&actor.bytes[0x324..0x328], &[0; 4]);
    assert_eq!((actor.o328(), actor.o32c()), (0, NONE));
    let calls: Vec<u32> = w.probe.calls.iter().map(|c| c.0).collect();
    assert!(calls.is_empty(), "266540 and 2662f0 are ports now: no guest call");
    // Nothing to face: the lock is let go.
    assert_eq!((actor.o31c(), actor.o31e(), actor.o320()), (-1, 0, 0));
}

#[test]
fn a_hostile_reference_with_a_track_is_graded_and_counted() {
    let mut w = World::new();
    let (a, _, t, r) = w.one(3);
    with_cx!(w, cx, actor_situation_update(&mut cx, a).await);
    let actor = w.ai.actors.get(a).expect("live");
    // Level 4 (the block was last seen 100 ticks ago, at 5 away), the tallies one and one.
    assert_eq!((actor.o328(), actor.o32c()), (4, r));
    assert_eq!((actor.o324(), actor.o325(), actor.o326(), actor.o327()), (1, 1, 0, 0));
    assert_eq!(w.block16(t, 0), 4);
    // No score above zero, so no target change (`267770` is not run): the two calls only.
    let calls: Vec<u32> = w.probe.calls.iter().map(|c| c.0).collect();
    assert_eq!(calls, vec![0xcbd50, 0xcbd50]);
}

#[test]
fn a_reference_of_kind_two_to_a_near_prop_counts_in_the_other_tallies() {
    let mut w = World::new();
    let a = w.actor();
    let object = w.object(0, 0);
    let p = w.prop(object, false);
    let t = w.track();
    let r = w.reference(a, p, Some(t), 3);
    l2::prop_ref_mut(&mut w.ai, r).set_o18(2);
    l2::prop_ref_mut(&mut w.ai, r).set_o28(2.0);
    with_cx!(w, cx, actor_situation_update(&mut cx, a).await);
    let actor = w.ai.actors.get(a).expect("live");
    // Within 8: the first tally; the block's word `+6` is 0: the second (within 3).
    assert_eq!((actor.o324(), actor.o325(), actor.o326(), actor.o327()), (0, 0, 1, 1));
}

#[test]
fn a_driver_facing_the_actor_is_told_when_the_count_reaches_the_first_limit() {
    let mut w = World::new();
    let a = w.actor();
    {
        let actor = w.ai.actors.get_mut(a).expect("live");
        actor.set_o30c(1);
        actor.set_o310(0);
        actor.set_o30e(89);
    }
    let mut slot = w.ai.player_slots.slot(0);
    slot.set_player(NONE);
    w.ai.player_slots.set_slot(0, &slot);
    with_cx!(w, cx, actor_situation_update(&mut cx, a).await);
    // The count is 90 (three seconds), but the slot has no player: nobody is told.
    assert_eq!(w.ai.actors.get(a).expect("live").o30e(), 90);
    assert!(w.probe.calls.iter().all(|c| c.0 != 0x1fb7e0));
    // Without the flag the count is cleared.
    w.ai.actors.get_mut(a).expect("live").set_o30c(0);
    with_cx!(w, cx, actor_situation_update(&mut cx, a).await);
    assert_eq!(w.ai.actors.get(a).expect("live").o30e(), 0);
}

#[test]
fn the_lock_on_a_player_is_let_go_when_the_actor_has_no_target() {
    let mut w = World::new();
    let a = w.actor();
    {
        let actor = w.ai.actors.get_mut(a).expect("live");
        actor.set_o31c(1);
        actor.set_o31e(9);
        actor.set_o320(4);
    }
    with_cx!(w, cx, actor_situation_update(&mut cx, a).await);
    let actor = w.ai.actors.get(a).expect("live");
    assert_eq!((actor.o31c(), actor.o31e(), actor.o320()), (-1, 0, 0));
}
