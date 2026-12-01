//! Unit tests of `targeting::upkeep`: each runs a port on a store it builds, with a host that answers every callout
//! with nothing and holds guest memory as bytes.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::records::Actor;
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
fn the_port_is_the_address_the_module_names() {
    assert_eq!(PORTS, &[(0x267c50, "targeting::upkeep::f267c50")]);
    assert!(ENTRIES.is_empty());
}

/// The threat `+0x3d8` follows `+0x3d4` by `1 - 2^(-1 / n)` of the difference.
fn follows(from: f32, to: f32, n: f64) -> f32 {
    let share = 1.0 - 2f64.powf(-1.0 / n);
    ((f64::from(to) - f64::from(from)) * share + f64::from(from)) as f32
}

/// `267f24`: a target's track gives its point (`+0x2c`); with the track gone retail copies unset stack words, which is a
/// named gap that makes no look (no point), never the previous point or zeros.
#[test]
fn a_held_point_is_the_tracks_or_none() {
    let mut w = World::new();
    let a = w.actor();
    let t = w.ai.tracks.alloc(crate::records::Track::default()).expect("room");
    let b = l2::track_block_mut(w.ai.tracks.get_mut(t).expect("live"));
    for (i, v) in [1.5f32, -2.0, 3.25].iter().enumerate() {
        l2::wr32(b, 0x2c + 4 * i, v.to_bits());
    }
    let r = w.ai.prop_refs.alloc(crate::records::PropRef::default()).expect("room");
    w.ai.prop_refs.get_mut(r).expect("live").set_track(t.raw());
    w.actor_mut(a).set_o338(r.raw());
    assert_eq!(with_cx!(w, cx, held_point(&mut cx, a)), Some([1.5, -2.0, 3.25]));
}

/// The gap is named and panics under `H2_GAPS=panic` (the tests' setting); it never answers a point.
#[test]
#[should_panic(expected = "the target's track is gone for a state above 6 (0x267f24)")]
fn a_held_point_with_the_track_gone_is_a_named_gap() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.ai.prop_refs.alloc(crate::records::PropRef::default()).expect("room");
    w.ai.prop_refs.get_mut(r).expect("live").set_track(NONE);
    w.actor_mut(a).set_o338(r.raw());
    with_cx!(w, cx, held_point(&mut cx, a));
}

#[test]
fn an_actor_with_no_team_lets_its_looks_go() {
    let mut w = World::new();
    let a = w.actor();
    {
        let x = w.actor_mut(a);
        x.set_o3dc(1);
        x.set_o3dd(1);
        x.set_o3de(1);
        x.set_o3df(1);
        x.set_o3e0(5);
        x.set_o3e2(5);
        x.set_level2(3);
    }
    with_cx!(w, cx, f267c50(&mut cx, a).await);
    let x = w.actor_ref(a);
    assert_eq!((x.o3dc(), x.o3dd(), x.o3de(), x.o3df(), x.o3e0(), x.o3e2()), (0, 0, 0, 0, 0, 0));
    assert_eq!(x.update_level(), 4);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn the_update_level_follows_the_level() {
    for (level, step) in [(0, 1), (1, 3), (2, 4), (6, 4)] {
        let mut w = World::new();
        let a = w.actor();
        w.actor_mut(a).set_level2(level);
        with_cx!(w, cx, f267c50(&mut cx, a).await);
        assert_eq!(w.actor_ref(a).update_level(), step, "level {level}");
    }
}

#[test]
fn with_no_globals_the_threat_is_nothing_and_the_smoothed_threat_falls() {
    let mut w = World::new();
    let a = w.actor();
    w.actor_mut(a).set_o328(9);
    w.actor_mut(a).set_o3d8(2.0);
    with_cx!(w, cx, f267c50(&mut cx, a).await);
    let x = w.actor_ref(a);
    assert_eq!(x.o3d4(), 0.0);
    assert!((x.o3d8() - follows(2.0, 0.0, 30.0)).abs() < 1e-5, "{}", x.o3d8());
}

#[test]
fn the_alertness_names_the_float_of_the_globals() {
    for (alert, want) in [(7, 0.0), (8, 10.0), (9, 20.0), (10, 30.0), (11, 40.0)] {
        let mut w = World::new();
        w.tags = AiTags::default().with_globals_floats(Some([10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0]));
        let a = w.actor();
        w.actor_mut(a).set_o328(alert);
        with_cx!(w, cx, f267c50(&mut cx, a).await);
        assert_eq!(w.actor_ref(a).o3d4(), want, "alertness {alert}");
    }
}

#[test]
fn a_rising_threat_is_followed_over_a_quarter_of_the_rate() {
    let mut w = World::new();
    w.tags = AiTags::default().with_globals_floats(Some([10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0]));
    let a = w.actor();
    w.actor_mut(a).set_o328(9);
    with_cx!(w, cx, f267c50(&mut cx, a).await);
    // 30 * 0.25 is 7.5, which `fist` rounds to 8.
    let got = w.actor_ref(a).o3d8();
    assert!((got - follows(0.0, 20.0, 8.0)).abs() < 1e-4, "{got}");
}
