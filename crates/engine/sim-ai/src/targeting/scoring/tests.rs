//! Unit tests of `targeting::scoring`: each runs a port on a store it builds, with a host that answers every callout
//! with nothing and holds guest memory as bytes.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::records::{Actor, CommandScript, Prop, PropRef, Track};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

#[derive(Default)]
struct Probe {
    calls: Vec<(u32, Args)>,
    mem: BTreeMap<u32, u8>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        Box::pin(async { Ret::none() })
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

struct World {
    ai: Ai,
    objects: Objects,
    rng: Rng,
    tags: AiTags,
    probe: Probe,
    tick: u32,
}

impl World {
    fn new() -> Self {
        let mut ai = Ai::new();
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        World { ai, objects: Objects::default(), rng: Rng::new(1), tags: AiTags::default(), probe: Probe::default(), tick: 100 }
    }

    /// An active actor in no clump or squad, with no unit, target, command script or references, alertness 0.
    fn actor(&mut self) -> Handle {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_active(1);
        a.set_unit(NONE);
        a.set_clump(NONE);
        a.set_squad(NONE);
        a.set_prop_refs(NONE);
        a.set_character(NONE);
        a.set_command_script(NONE);
        a.set_o26c(NONE);
        a.set_o338(NONE);
        a.set_team(-1);
        h
    }

    /// A track whose block holds `state` at `+0` and `seen` at `+0x14`.
    fn track(&mut self, state: u16, seen: u32) -> Handle {
        let h = self.ai.tracks.alloc(Track::default()).expect("room");
        let t = self.ai.tracks.get_mut(h).expect("live");
        let b = l2::track_block_mut(t);
        l2::wr16(b, 0, state);
        l2::wr32(b, 0x14, seen);
        h
    }

    /// A prop reference to prop 0 with the track (or none), chained before `next`.
    fn reference(&mut self, track: u32, next: u32) -> Handle {
        let h = self.ai.prop_refs.alloc(PropRef::default()).expect("room");
        let r = self.ai.prop_refs.get_mut(h).expect("live");
        r.set_prop(0);
        r.set_track(track);
        r.set_next(next);
        h
    }

    fn actor_mut(&mut self, h: Handle) -> &mut Actor {
        self.ai.actors.get_mut(h).expect("live")
    }

    fn actor_ref(&self, h: Handle) -> &Actor {
        self.ai.actors.get(h).expect("live")
    }

    fn calls_to(&self, addr: u32) -> usize {
        self.probe.calls.iter().filter(|(a, _)| *a == addr).count()
    }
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
        let w = &mut $w;
        let players = Players::default();
        let game = Game::default();
        let nav = Nav::default();
        let mut $cx = AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &players,
            game: &game,
            rng: &mut w.rng,
            tick: Tick::new(w.tick, 30),
            tags: &w.tags,
            nav: &nav,
            host: &mut w.probe,
        };
        drive(async { $body })
    }};
}

#[test]
fn the_ports_are_the_addresses_the_module_names() {
    let addrs: Vec<u32> = PORTS.iter().map(|(a, _)| *a).collect();
    assert_eq!(addrs, [0x264b50, 0x265680, 0x265bb0, 0x265cb0, 0x2662f0, 0x266540]);
    assert!(ENTRIES.is_empty());
}

#[test]
fn an_inactive_actor_looks_at_nothing() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_active(0);
    let eye: Eye = [0; 14];
    with_cx!(w, cx, prop_status_refresh(&mut cx, a, 0, &eye, &eye).await);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_target_of_no_kind_is_left_alone() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_o358(0);
    w.actor_mut(a).set_o3ac(7);
    with_cx!(w, cx, actor_perception_refresh_danger_zone(&mut cx, a).await);
    assert_eq!((w.actor_ref(a).o358(), w.actor_ref(a).o3ac()), (0, 7));
    assert!(w.probe.calls.is_empty());
}

#[test]
fn the_references_lose_their_sight() {
    let mut w = World::new();
    let a = w.actor();
    let t0 = w.track(3, 0);
    let t1 = w.track(3, 0);
    let r1 = w.reference(t1.raw(), NONE);
    let r0 = w.reference(t0.raw(), r1.raw());
    let none = w.reference(NONE, NONE);
    w.ai.prop_refs.get_mut(r1).expect("live").set_next(none.raw());
    w.actor_mut(a).set_prop_refs(r0.raw());
    for t in [t0, t1] {
        let tr = w.ai.tracks.get_mut(t).expect("live");
        tr.set_o9a(5);
        tr.set_o98(7);
    }
    with_cx!(w, cx, actor_perception_forget_recent_damage(&mut cx, a));
    for t in [t0, t1] {
        let tr = w.ai.tracks.get(t).expect("live");
        assert_eq!((tr.o9a(), tr.o98()), (0, -1));
    }
}

#[test]
fn a_reference_with_no_track_is_not_scored() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(NONE, NONE);
    w.actor_mut(a).set_prop_refs(r.raw());
    with_cx!(w, cx, actor_compute_prop_target_weight_all(&mut cx, a).await);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn an_idle_actor_is_held_at_the_level_1() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_o88(9);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!((w.actor_ref(a).level2(), w.actor_ref(a).o88()), (1, 0));
    assert!(w.probe.calls.is_empty());
}

/// `2662f0` indexes `[0x44ae3c]` by the alertness word with `movsx`, and an index past its 13 words reads the retail
/// data that follows the table (the xbe has 0, 0, 0, 1, 3 at indexes 13 to 17), not the last row (9).
#[test]
fn an_alertness_past_the_table_reads_the_data_that_follows_it() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_o328(17);
    w.probe.write_mem(0x0044_ae3c + 17 * 2, &3i16.to_le_bytes());
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!(w.actor_ref(a).level2(), 3);
}

#[test]
fn the_held_level_counts_a_tick() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_level2(1);
    w.actor_mut(a).set_o88(4);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!((w.actor_ref(a).level2(), w.actor_ref(a).o88()), (1, 1));
}

#[test]
fn an_alertness_of_5_goes_to_the_level_6_and_starts_the_behaviour() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_o328(5);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!(w.actor_ref(a).level2(), 6);
    assert_eq!(w.actor_ref(a).o8c(), 0);
    assert_eq!(w.actor_ref(a).bytes[0x1c4], 7);
}

#[test]
fn a_level_of_7_sets_the_byte() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_o328(6);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!((w.actor_ref(a).level2(), w.actor_ref(a).o8c()), (7, 1));
}

#[test]
fn a_command_script_holds_the_level_it_names_less_one() {
    let mut w = World::new();
    let a = w.actor();
    let h = w.ai.command_scripts.alloc(CommandScript::default()).expect("room");
    w.ai.command_scripts.get_mut(h).expect("live").set_o84(3);
    w.actor_mut(a).set_command_script(h.raw());
    w.actor_mut(a).set_o328(5);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!(w.actor_ref(a).level2(), 2);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_level_of_3_falls_to_2_and_then_to_1_by_the_seconds() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_level2(3);
    w.actor_mut(a).set_o88(30);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!((w.actor_ref(a).level2(), w.actor_ref(a).o88()), (2, 0));
    w.actor_mut(a).set_level2(3);
    w.actor_mut(a).set_o88(460);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    assert_eq!((w.actor_ref(a).level2(), w.actor_ref(a).o88()), (1, 0));
}

#[test]
fn a_level_above_3_is_brought_down_to_3() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_level2(5);
    w.actor_mut(a).set_o88(100);
    with_cx!(w, cx, actor_situation_combat_status_update(&mut cx, a).await);
    // The counter was cleared, so 3 is let down to 2 at once.
    assert_eq!((w.actor_ref(a).level2(), w.actor_ref(a).o88()), (2, 0));
}

#[test]
fn an_actor_with_no_target_tells_its_unit_nothing() {
    let mut w = World::new();
    let a = w.actor();
    with_cx!(w, cx, actor_target_update(&mut cx, a).await);
    assert!(w.probe.calls.is_empty());
}

/// An actor with a unit and a level of 2 that targets a reference of a hostile prop at 3.0 (the prop is prop 0).
fn told_world(told: u8, track_state: u16, seen: u32) -> (World, Handle, Handle) {
    let mut w = World::new();
    let a = w.actor();
    let p = w.ai.props.alloc(Prop::default()).expect("room");
    let pr = w.ai.props.get_mut(p).expect("live");
    pr.set_o23(1);
    pr.set_o35(told);
    pr.set_o2c(3.0);
    let t = w.track(track_state, seen);
    let r = w.reference(t.raw(), NONE);
    w.actor_mut(a).set_unit(0x10);
    w.actor_mut(a).set_o324(2);
    w.actor_mut(a).set_o338(r.raw());
    (w, a, p)
}

#[test]
fn a_prop_already_told_is_not_told_again() {
    let (mut w, a, p) = told_world(1, 3, 10);
    with_cx!(w, cx, actor_target_update(&mut cx, a).await);
    assert!(w.probe.calls.is_empty());
    assert_eq!(w.ai.props.get(p).expect("live").o35(), 1);
}

#[test]
fn a_track_past_state_8_is_not_told() {
    let (mut w, a, _) = told_world(0, 9, 10);
    with_cx!(w, cx, actor_target_update(&mut cx, a).await);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_track_seen_this_tick_is_not_told() {
    let (mut w, a, _) = told_world(0, 3, 100);
    with_cx!(w, cx, actor_target_update(&mut cx, a).await);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_unit_with_no_measure_is_not_told() {
    let (mut w, a, p) = told_world(0, 3, 10);
    with_cx!(w, cx, actor_target_update(&mut cx, a).await);
    assert_eq!(w.calls_to(0x20e190), 1);
    assert_eq!(w.calls_to(0x1fb7e0), 0);
    assert_eq!(w.ai.props.get(p).expect("live").o35(), 0);
}
