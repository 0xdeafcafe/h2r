//! Unit tests of lane 18's ports: each runs the port on a store it builds, with a host that records the calls
//! it makes and holds guest memory as bytes.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::records::{Actor, Clump, Prop, PropRef};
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
    mode: u32,
}

impl World {
    fn new() -> Self {
        let mut ai = Ai::new();
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        World { ai, objects: Objects::default(), rng: Rng::new(1), tags: AiTags::default(), probe: Probe::default(), tick: 100, mode: 3 }
    }

    fn object(&mut self, kind: u8) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0xaa] = kind;
        body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn body(&mut self, object: u32, at: usize, bytes: &[u8]) {
        let h = Handle::from_raw(object);
        self.objects.get_mut(h).expect("live").body[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn clump(&mut self, team: i16, o10: i16, actors: i16) -> u32 {
        let h = self.ai.clumps.alloc(Clump::default()).expect("room");
        let c = self.ai.clumps.get_mut(h).expect("live");
        c.set_team(team);
        c.set_count(o10);
        c.set_actors(actors);
        c.set_first_prop(NONE);
        c.set_first_actor(NONE);
        h.raw()
    }

    fn prop(&mut self, object: u32) -> u32 {
        let h = self.ai.props.alloc(Prop::default()).expect("room");
        let p = self.ai.props.get_mut(h).expect("live");
        p.set_object(object);
        p.set_next(NONE);
        p.set_first_ref(NONE);
        h.raw()
    }

    /// A reference to `prop` held by `holder` in `state`, first of the prop's chain.
    fn reference(&mut self, prop: u32, holder: u32, state: i16) -> u32 {
        let p = self.ai.props.handle_at(prop as u16).expect("live");
        let first = self.ai.props.get(p).expect("live").first_ref();
        let h = self.ai.prop_refs.alloc(PropRef::default()).expect("room");
        let r = self.ai.prop_refs.get_mut(h).expect("live");
        r.set_actor(holder);
        r.set_o24(state);
        r.set_next_of_prop(first);
        r.set_next(NONE);
        self.ai.props.get_mut(p).expect("live").set_first_ref(h.raw());
        h.raw()
    }

    fn float(&mut self, at: u32, v: f32) {
        self.probe.write_mem(at, &v.to_bits().to_le_bytes());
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
        let mut game = Game::default();
        game.inputs.engine = Some(sim_game::engine::Env { mode: w.mode, ..Default::default() });
        let nav = Nav::default();
        #[allow(unused_mut)]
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
fn entry_zero_clears_the_actor_count() {
    let mut w = World::new();
    let c = w.clump(2, 0, 0);
    w.ai.clumps.get_mut(Handle::from_raw(c)).expect("live").set_actors(5);
    assert_eq!(with_cx!(w, cx, clump_state_idle_next_state(&mut cx, c)), 0xffff);
    assert_eq!(w.ai.clumps.get(Handle::from_raw(c)).expect("live").actors(), 0);
}

#[test]
fn a_clump_older_than_thirty_seconds_is_cleared() {
    let mut w = World::new();
    let c = w.clump(2, 0, 0);
    w.ai.clumps.get_mut(Handle::from_raw(c)).expect("live").set_o30(1);
    assert_eq!(with_cx!(w, cx, clump_state_postcombat_next_state(&mut cx, c)), 0xffff);
    assert_eq!(w.ai.clumps.get(Handle::from_raw(c)).expect("live").o30(), 1);
    w.tick = 100 + 30 * 31;
    assert_eq!(with_cx!(w, cx, clump_state_postcombat_next_state(&mut cx, c)), 0);
    assert_eq!(w.ai.clumps.get(Handle::from_raw(c)).expect("live").o30(), 0);
}

#[test]
fn the_table_callbacks_read_the_floats_of_the_entry() {
    let mut w = World::new();
    let b = 0x7000u32;
    for (at, v, want) in [(8, 0.0, 1u16), (8, 1.0, 0xffff), (8, f32::NAN, 0xffff)] {
        w.float(b + 8, 1.0);
        w.float(b + at, v);
        assert_eq!(with_cx!(w, cx, clump_state_searching_next_state(&mut cx, b)), want);
    }
    w.float(b + 8, 1.0);
    w.float(b + 0x14, 1.0);
    assert_eq!(with_cx!(w, cx, clump_state_attacking_next_state(&mut cx, b)), 0xffff);
    w.float(b + 0x14, 0.0);
    assert_eq!(with_cx!(w, cx, clump_state_attacking_next_state(&mut cx, b)), 2);
    w.float(b + 8, 0.0);
    assert_eq!(with_cx!(w, cx, clump_state_attacking_next_state(&mut cx, b)), 1);
    w.float(b + 0xc, 0.5);
    assert_eq!(with_cx!(w, cx, clump_state_searching_override(&mut cx, b)), 1);
    w.float(b + 0xc, -0.5);
    assert_eq!(with_cx!(w, cx, clump_state_searching_override(&mut cx, b)), 0);
    w.float(b + 0x14, 2.0);
    assert_eq!(with_cx!(w, cx, clump_state_attacking_override(&mut cx, b)), 1);
    w.float(b + 0x14, f32::NAN);
    assert_eq!(with_cx!(w, cx, clump_state_attacking_override(&mut cx, b)), 0);
}

#[test]
fn a_clump_is_stamped_with_the_tick() {
    let mut w = World::new();
    let c = w.clump(2, 0, 0);
    with_cx!(w, cx, clump_notify_grenade_throw(&mut cx, NONE));
    assert_eq!(w.ai.clumps.get(Handle::from_raw(c)).expect("live").o40(), 0);
    with_cx!(w, cx, clump_notify_grenade_throw(&mut cx, c));
    assert_eq!(w.ai.clumps.get(Handle::from_raw(c)).expect("live").o40(), 100);
}

#[test]
fn a_prop_is_held_by_a_reference_in_state_one_or_two_of_another() {
    let mut w = World::new();
    let p = w.prop(5);
    assert!(!with_cx!(w, cx, clump_prop_immediate(&cx, p, 3)));
    w.reference(p, 9, 3);
    assert!(!with_cx!(w, cx, clump_prop_immediate(&cx, p, 3)));
    w.reference(p, 9, 2);
    assert!(with_cx!(w, cx, clump_prop_immediate(&cx, p, 3)));
    assert!(!with_cx!(w, cx, clump_prop_immediate(&cx, p, 9)));
    assert!(with_cx!(w, cx, clump_prop_immediate(&cx, p, NONE)));
}

#[test]
fn another_clump_of_the_side_holding_the_object_holds_the_prop() {
    let mut w = World::new();
    let (c0, c1) = (w.clump(3, 0, 0), w.clump(3, 0, 0));
    let (p0, p1) = (w.prop(5), w.prop(5));
    w.ai.clumps.get_mut(Handle::from_raw(c1)).expect("live").set_first_prop(p1);
    assert!(!with_cx!(w, cx, clump_dialogue_team_prop_immediate(&mut cx, p0, 3, c0).await));
    w.reference(p1, 9, 1);
    assert!(with_cx!(w, cx, clump_dialogue_team_prop_immediate(&mut cx, p0, 3, c0).await));
    // The clump's own props do not count, nor do those of a clump of the other side (mode 3: team 1).
    assert!(!with_cx!(w, cx, clump_dialogue_team_prop_immediate(&mut cx, p0, 3, c1).await));
    w.ai.clumps.get_mut(Handle::from_raw(c1)).expect("live").set_team(1);
    assert!(!with_cx!(w, cx, clump_dialogue_team_prop_immediate(&mut cx, p0, 3, c0).await));
    // `26ba40`: no clump takes it, one that finds it held does not.
    assert!(with_cx!(w, cx, clump_prop_found_allow_vocalization(&mut cx, NONE, 3, p0).await));
    assert!(with_cx!(w, cx, clump_prop_found_allow_vocalization(&mut cx, c0, 3, p0).await));
    w.ai.clumps.get_mut(Handle::from_raw(c1)).expect("live").set_team(3);
    assert!(!with_cx!(w, cx, clump_prop_found_allow_vocalization(&mut cx, c0, 3, p0).await));
}

#[test]
fn a_clump_off_the_side_takes_what_is_not_held_and_one_on_it_asks_its_actors() {
    let mut w = World::new();
    let o = w.object(0);
    let c0 = w.clump(3, 0, 0);
    let p = w.prop(o);
    // Mode 3: a team that is not 1 is not the side.
    assert!(with_cx!(w, cx, clump_prop_search_allow_vocalization(&mut cx, p, 3, c0).await));
    assert!(!with_cx!(w, cx, clump_prop_search_allow_vocalization(&mut cx, p, 3, NONE).await));
    w.body(o, 0x10a, &[4]);
    assert!(!with_cx!(w, cx, clump_prop_search_allow_vocalization(&mut cx, p, 3, c0).await));
    w.body(o, 0x10a, &[0]);
    // Team 1 is the side: the players are quiet, so the clump's actors decide.
    w.ai.clumps.get_mut(Handle::from_raw(c0)).expect("live").set_team(1);
    assert!(with_cx!(w, cx, clump_prop_search_allow_vocalization(&mut cx, p, 3, c0).await));
    let r = w.reference(p, 9, 1);
    let a = w.ai.actors.alloc(Actor::default()).expect("room");
    let rec = w.ai.actors.get_mut(a).expect("live");
    rec.set_next_in_clump(NONE);
    rec.set_o338(r);
    w.ai.clumps.get_mut(Handle::from_raw(c0)).expect("live").set_first_actor(a.raw());
    assert!(!with_cx!(w, cx, clump_prop_search_allow_vocalization(&mut cx, p, 3, c0).await));
    w.ai.prop_refs.get_mut(Handle::from_raw(r)).expect("live").set_o24(3);
    assert!(with_cx!(w, cx, clump_prop_search_allow_vocalization(&mut cx, p, 3, c0).await));
    w.ai.props.get_mut(Handle::from_raw(p)).expect("live").set_o34(1);
    assert!(!with_cx!(w, cx, clump_prop_search_allow_vocalization(&mut cx, p, 3, c0).await));
}

#[test]
fn the_density_of_a_side_is_a_fifth_or_four_fifths_of_its_words() {
    let mut w = World::new();
    let c = w.clump(3, 20, 2);
    w.clump(3, 0, 0);
    w.clump(1, 100, 0);
    assert_eq!(with_cx!(w, cx, clump_calculate_postombat_result(&mut cx, c).await), 1);
    w.ai.clumps.get_mut(Handle::from_raw(c)).expect("live").set_count(10);
    assert_eq!(with_cx!(w, cx, clump_calculate_postombat_result(&mut cx, c).await), 0);
    w.ai.clumps.get_mut(Handle::from_raw(c)).expect("live").set_count(1);
    assert_eq!(with_cx!(w, cx, clump_calculate_postombat_result(&mut cx, c).await), 2);
    w.ai.globals.set_enabled(0);
    assert_eq!(with_cx!(w, cx, clump_calculate_postombat_result(&mut cx, c).await), 2);
}

#[test]
fn the_chains_walk_the_actors_and_references() {
    let mut w = World::new();
    let c = w.clump(3, 0, 0);
    let a1 = w.ai.actors.alloc(Actor::default()).expect("room");
    let a0 = w.ai.actors.alloc(Actor::default()).expect("room");
    w.ai.actors.get_mut(a0).expect("live").set_next_in_clump(a1.raw());
    w.ai.actors.get_mut(a1).expect("live").set_next_in_clump(NONE);
    w.ai.clumps.get_mut(Handle::from_raw(c)).expect("live").set_first_actor(a0.raw());
    let mut chain = [7, 7];
    with_cx!(w, cx, clump_actor_iterator_new(&cx, c, &mut chain));
    assert_eq!(chain, [7, a0.raw()]);
    assert_eq!(with_cx!(w, cx, clump_actor_iterator_next(&cx, &mut chain)), Some(a0.raw()));
    assert_eq!(chain, [a0.raw(), a1.raw()]);
    assert_eq!(with_cx!(w, cx, clump_actor_iterator_next(&cx, &mut chain)), Some(a1.raw()));
    assert_eq!(with_cx!(w, cx, clump_actor_iterator_next(&cx, &mut chain)), None);
    assert_eq!(chain, [a1.raw(), NONE]);

    let p = w.prop(5);
    let r0 = w.reference(p, a0.raw(), 1);
    let r1 = w.reference(p, a0.raw(), 1);
    w.ai.prop_refs.get_mut(Handle::from_raw(r1)).expect("live").set_next(r0);
    w.ai.actors.get_mut(a0).expect("live").set_prop_refs(r1);
    let mut chain = [7, 7];
    with_cx!(w, cx, actor_prop_ref_iterator_new(&cx, a0.raw(), &mut chain));
    assert_eq!(chain, [7, r1]);
    assert_eq!(with_cx!(w, cx, actor_prop_ref_iterator_next(&cx, &mut chain)), Some(r1));
    assert_eq!(with_cx!(w, cx, actor_prop_ref_iterator_next(&cx, &mut chain)), Some(r0));
    assert_eq!(with_cx!(w, cx, actor_prop_ref_iterator_next(&cx, &mut chain)), None);
    assert_eq!(chain, [r0, NONE]);
}

#[test]
fn the_object_queries_read_the_body_of_the_root() {
    let mut w = World::new();
    let biped = w.object(0);
    assert!(with_cx!(w, cx, biped_pathfinding_available(&cx, biped)));
    w.body(biped, 0x3dc, &[1]);
    w.body(biped, 0x348, &[1]);
    assert!(!with_cx!(w, cx, biped_pathfinding_available(&cx, biped)));
    w.body(biped, 0x348, &[2]);
    assert!(with_cx!(w, cx, biped_pathfinding_available(&cx, biped)));

    // `26bf10`: a biped with no `+0x354` is in only on the tick its `+0x350` names.
    w.body(biped, 0x354, &NONE.to_le_bytes());
    assert!(!with_cx!(w, cx, object_pathfinding_immediate(&cx, biped)));
    w.body(biped, 0x350, &100u32.to_le_bytes());
    assert!(with_cx!(w, cx, object_pathfinding_immediate(&cx, biped)));
    w.body(biped, 0x354, &0u32.to_le_bytes());
    w.body(biped, 0x350, &0u32.to_le_bytes());
    assert!(with_cx!(w, cx, object_pathfinding_immediate(&cx, biped)));
    // A passenger is taken as its carrier: a vehicle is in unless `+0x17c` is 1 and `+0x12c`'s top bit set.
    let vehicle = w.object(0xc);
    let rider = w.object(6);
    w.body(rider, 0x14, &vehicle.to_le_bytes());
    assert!(with_cx!(w, cx, object_pathfinding_immediate(&cx, rider)));
    w.body(vehicle, 0x17c, &[1]);
    w.body(vehicle, 0x12c, &[0x80]);
    assert!(!with_cx!(w, cx, object_pathfinding_immediate(&cx, rider)));
    w.body(vehicle, 0x12c, &[0x7f]);
    assert!(with_cx!(w, cx, object_pathfinding_immediate(&cx, rider)));
    let other = w.object(6);
    assert!(!with_cx!(w, cx, object_pathfinding_immediate(&cx, other)));
}

#[test]
fn a_biped_without_a_cluster_gives_its_own_point() {
    let mut w = World::new();
    let biped = w.object(0);
    let (word, out) = with_cx!(w, cx, object_get_pathfinding_location(&mut cx, biped, [1, 2, 3, 0xabcd_0000]).await);
    assert_eq!(word, NONE);
    assert_eq!(out, [0, 0, 0, 0xabcd_ffff]);
    let (addr, args) = &w.probe.calls[0];
    assert_eq!((*addr, args.eax()), (0xdfdb0, biped));
    // A vehicle goes to `f1070`; the probe leaves the cluster none.
    let vehicle = w.object(1);
    let (word, _) = with_cx!(w, cx, object_get_pathfinding_location(&mut cx, vehicle, [1, 2, 3, 4]).await);
    assert_eq!(word, NONE);
    assert_eq!(w.probe.calls[1].0, 0xf1070);
}

#[test]
fn another_kind_without_a_pathfinding_element_has_no_place() {
    let mut w = World::new();
    let object = w.object(6);
    let (word, out) = with_cx!(w, cx, object_get_pathfinding_location(&mut cx, object, [1, 2, 3, 4]).await);
    assert_eq!((word, out), (NONE, [1, 2, 3, 4]));
    assert!(w.probe.calls.is_empty());
    // With one, the cast is made from the object's position.
    w.probe.write_mem(0x004e_0348, &0x9000u32.to_le_bytes());
    w.probe.write_mem(0x9000 + 0xc4, &1u32.to_le_bytes());
    w.probe.write_mem(0x9000 + 0xc8, &1u32.to_le_bytes());
    w.body(object, 0x30, &7u32.to_le_bytes());
    let (_, _) = with_cx!(w, cx, object_get_pathfinding_location(&mut cx, object, [1, 2, 3, 4]).await);
    let (addr, args) = &w.probe.calls[0];
    assert_eq!(*addr, 0x26d100);
    assert_eq!(args.mem[1].as_ref().map(|m| m.words.clone()), Some(vec![7, 0, 0]));
}
