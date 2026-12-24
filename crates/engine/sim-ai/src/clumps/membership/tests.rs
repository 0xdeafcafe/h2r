//! Unit tests of the clump membership ports: each runs the port on a store it builds and reads the
//! store and the calls it makes out through a probing host.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::records::{Actor, Clump, Track};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

/// A host that records every callout (answering `Ret::none()`) and holds guest memory as bytes.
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

/// An `AiCx` over the world `$w`, at tick 100.
macro_rules! cx_of {
    ($w:expr) => {{
        let w = &mut $w;
        let players = Box::leak(Box::new(Players::default()));
        let game = Box::leak(Box::new(Game::default()));
        let nav = Box::leak(Box::new(Nav::default()));
        AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players,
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
    rng: Rng,
    tags: AiTags,
    probe: Probe,
}

impl World {
    fn new() -> Self {
        let mut ai = Ai::new();
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        World { ai, objects: Objects::default(), rng: Rng::new(1), tags: AiTags::default(), probe: Probe::default() }
    }

    fn clump(&mut self) -> u32 {
        let h = self.ai.clumps.alloc(Clump::default()).expect("room");
        let c = self.ai.clumps.get_mut(h).expect("live");
        c.set_first_prop(NONE);
        c.set_first_actor(NONE);
        h.raw()
    }

    fn prop(&mut self, clump: u32, object: u32, level: i16) -> u32 {
        let head = l2::clump(&self.ai, clump).first_prop();
        let h = self.ai.props.alloc(Prop::default()).expect("room");
        let p = self.ai.props.get_mut(h).expect("live");
        p.set_object(object);
        p.set_next(head);
        p.set_first_ref(NONE);
        p.set_oc(level);
        l2::clump_mut(&mut self.ai, clump).set_first_prop(h.raw());
        h.raw()
    }

    fn actor(&mut self) -> u32 {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_prop_refs(NONE);
        a.set_clump(NONE);
        a.set_next_in_clump(NONE);
        h.raw()
    }

    /// A reference of `actor` to `prop`, first in both chains.
    fn reference(&mut self, actor: u32, prop: u32) -> u32 {
        let r = clump_new_prop_ref(&mut cx_of!(*self), prop);
        let old_actor = self.ai.actors.get(Handle::from_raw(actor)).expect("live").prop_refs();
        let old_prop = l2::prop(&self.ai, prop).first_ref();
        if old_actor != NONE {
            l2::prop_ref_mut(&mut self.ai, old_actor).set_prev(r);
        }
        if old_prop != NONE {
            l2::prop_ref_mut(&mut self.ai, old_prop).set_prev_of_prop(r);
        }
        let reference = l2::prop_ref_mut(&mut self.ai, r);
        reference.set_actor(actor);
        reference.set_next(old_actor);
        reference.set_next_of_prop(old_prop);
        reference.set_prop(prop);
        self.ai.actors.get_mut(Handle::from_raw(actor)).expect("live").set_prop_refs(r);
        l2::prop_mut(&mut self.ai, prop).set_first_ref(r);
        r
    }

    fn object(&mut self, kind: u8) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0xaa] = kind;
        for at in [0xc, 0x10, 0x14, 0x12c, 0x13c] {
            body[at..at + 4].copy_from_slice(&NONE.to_le_bytes());
        }
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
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
        #[allow(unused_mut)]
        let mut $cx = cx_of!($w);
        drive(async { $body })
    }};
}

#[test]
fn a_new_reference_is_the_farthest_and_has_no_links() {
    let mut w = World::new();
    let c = w.clump();
    let p = w.prop(c, 5, 1);
    {
        let pr = l2::prop_mut(&mut w.ai, p);
        pr.set_o2(3);
        pr.set_o4(1);
    }
    let r = with_cx!(w, cx, clump_new_prop_ref(&mut cx, p));
    assert_ne!(r, NONE);
    let reference = l2::prop_ref(&w.ai, r);
    assert_eq!((reference.o18(), reference.o24(), reference.object()), (3, 1, 5));
    assert_eq!((reference.actor(), reference.prop(), reference.track(), reference.o1c()), (NONE, NONE, NONE, -1));
    assert_eq!((reference.next(), reference.prev(), reference.next_of_prop(), reference.prev_of_prop()), (NONE, NONE, NONE, NONE));
    assert_eq!(reference.o28(), f32::MAX);
}

#[test]
fn a_prop_is_wanted_by_its_state_or_a_reference() {
    let mut w = World::new();
    let c = w.clump();
    let p = w.prop(c, 5, 1);
    assert!(!with_cx!(w, cx, clump_prop_acknowledged_by_someone(&cx, p)));
    let a = w.actor();
    let r = w.reference(a, p);
    assert!(!with_cx!(w, cx, clump_prop_acknowledged_by_someone(&cx, p)));
    l2::prop_ref_mut(&mut w.ai, r).set_o24(1);
    assert!(with_cx!(w, cx, clump_prop_acknowledged_by_someone(&cx, p)));
    l2::prop_ref_mut(&mut w.ai, r).set_o24(0);
    l2::prop_mut(&mut w.ai, p).set_o4(1);
    assert!(with_cx!(w, cx, clump_prop_acknowledged_by_someone(&cx, p)));
}

#[test]
fn a_reference_leaves_both_chains() {
    let mut w = World::new();
    let c = w.clump();
    let p = w.prop(c, 5, 1);
    let a = w.actor();
    let first = w.reference(a, p);
    let second = w.reference(a, p);
    // The chains hold second, first.
    with_cx!(w, cx, actor_remove_prop_ref(&mut cx, second).await);
    let head = w.ai.actors.get(Handle::from_raw(a)).expect("live").prop_refs();
    assert_eq!(head, first);
    assert_eq!(l2::prop_ref(&w.ai, first).prev(), NONE);
    assert_eq!(l2::prop_ref(&w.ai, second).actor(), NONE);
    with_cx!(w, cx, clump_remove_prop_ref(&mut cx, second));
    assert_eq!(l2::prop(&w.ai, p).first_ref(), first);
    assert_eq!(l2::prop_ref(&w.ai, first).prev_of_prop(), NONE);
    assert_eq!(l2::prop_ref(&w.ai, second).prop(), NONE);
}

#[test]
fn a_clump_lets_go_of_the_props_below_the_limit() {
    let mut w = World::new();
    let c = w.clump();
    let low = w.prop(c, 5, 1);
    let high = w.prop(c, 6, 4);
    let a = w.actor();
    w.reference(a, low);
    // The chain is high, low; a limit of 3 frees low and its reference.
    let n = with_cx!(w, cx, clump_cull_props(&mut cx, c, 3).await);
    assert_eq!(n, 1);
    assert_eq!(l2::clump(&w.ai, c).first_prop(), high);
    assert_eq!(w.ai.props.len(), 1);
    assert_eq!(w.ai.prop_refs.len(), 0);
    assert_eq!(w.ai.actors.get(Handle::from_raw(a)).expect("live").prop_refs(), NONE);
}

#[test]
fn a_prop_of_the_object_is_found_in_the_clump() {
    let mut w = World::new();
    let c = w.clump();
    let (o1, o2, o3) = (w.object(0), w.object(0), w.object(0));
    let one = w.prop(c, o1, 1);
    let two = w.prop(c, o2, 1);
    assert_eq!(with_cx!(w, cx, clump_get_prop_datum(&cx, c, o1)), one);
    assert_eq!(with_cx!(w, cx, clump_get_prop_datum(&cx, c, o2)), two);
    assert_eq!(with_cx!(w, cx, clump_get_prop_datum(&cx, c, o3)), NONE);
}

#[test]
fn a_prop_is_copied_field_for_field() {
    let mut src = vec![0u8; 0xc4];
    let mut dst = vec![0u8; 0xc4];
    for (i, b) in src.iter_mut().enumerate() {
        *b = (i % 251) as u8 + 1;
    }
    clump_new_prop_absorb(&src, &mut dst);
    // The copied ranges equal the source; the rest is untouched.
    for at in (0x4..0x6).chain(0x28..0x37).chain(0x38..0x3c).chain(0x3e..0xc4) {
        assert_eq!(dst[at], src[at], "byte {at:#x}");
    }
    for at in [0x0, 0x8, 0x14, 0x1c, 0x20, 0x37, 0x3c, 0x3d] {
        assert_eq!(dst[at], 0, "byte {at:#x}");
    }
}

#[test]
fn the_tracks_of_a_biped_let_go_of_it() {
    let mut w = World::new();
    let o = w.object(1);
    let mut t = Track::default();
    t.set_object(o);
    let mine = w.ai.tracks.alloc(t).expect("room");
    let mut t = Track::default();
    t.set_object(7);
    let other = w.ai.tracks.alloc(t).expect("room");
    with_cx!(w, cx, clump_handle_deleted_object(&mut cx, o).await);
    assert_eq!(w.ai.tracks.get(mine).expect("live").object(), NONE);
    assert_eq!(w.ai.tracks.get(other).expect("live").object(), 7);
}

#[test]
fn a_gone_object_takes_its_prop_from_every_clump() {
    let mut w = World::new();
    let o = w.object(3);
    let c = w.clump();
    let keep = w.prop(c, 9, 1);
    w.prop(c, o, 1);
    with_cx!(w, cx, clump_handle_deleted_object(&mut cx, o).await);
    assert_eq!(l2::clump(&w.ai, c).first_prop(), keep);
    assert_eq!(w.ai.props.len(), 1);
}

#[test]
fn the_clump_tallies_its_actors_by_class_and_asks_its_state() {
    let mut w = World::new();
    let c = w.clump();
    let (a, b) = (w.actor(), w.actor());
    w.ai.actors.get_mut(Handle::from_raw(a)).expect("live").set_o328(2);
    w.ai.actors.get_mut(Handle::from_raw(a)).expect("live").set_next_in_clump(b);
    w.ai.actors.get_mut(Handle::from_raw(b)).expect("live").set_o328(0);
    {
        let cl = l2::clump_mut(&mut w.ai, c);
        cl.set_first_actor(a);
        cl.set_count(2);
        cl.set_o26(1);
        // Stamped more than thirty seconds before the tick (100 at 30 Hz).
        cl.set_o28(100u32.wrapping_sub(1000));
    }
    with_cx!(w, cx, clump_update_behavior_state(&mut cx, c).await);
    // State 1: the promotion tests of state 3 and 2 (`26b750`, `26b6e0`) and the state's own `26b660` are ports now;
    // the tallies leave no class at the third level, so neither promotes, and the old stamp drops the clump to 0.
    assert!(w.probe.calls.is_empty());
    let cl = l2::clump(&w.ai, c);
    assert_eq!((cl.o26(), cl.o28()), (0, 100));
}

#[test]
fn a_level_below_the_clumps_limit_makes_no_prop() {
    let mut w = World::new();
    let c = w.clump();
    l2::clump_mut(&mut w.ai, c).set_o24(2);
    assert_eq!(with_cx!(w, cx, clump_new_prop_internal(&mut cx, c, 1).await), NONE);
    assert_eq!(w.ai.props.len(), 0);
    let made = with_cx!(w, cx, clump_new_prop_internal(&mut cx, c, 2).await);
    assert_ne!(made, NONE);
    assert_eq!(w.ai.props.len(), 1);
}

/// `26b35c`, `26b5f7`: an actor's class past the thirteen tallies and a clump state past the table's four
/// rows are gaps: the tallies past the thirteen are dropped, and the state's row answers none, so the
/// clump keeps its state and stamp.
#[test]
fn a_class_past_the_tallies_and_a_state_past_the_rows_leave_the_clump_as_it_was() {
    let mut w = World::new();
    let c = w.clump();
    let a = w.actor();
    w.ai.actors.get_mut(Handle::from_raw(a)).expect("live").set_o328(20);
    {
        let cl = l2::clump_mut(&mut w.ai, c);
        cl.set_first_actor(a);
        cl.set_count(1);
        cl.set_o26(5);
        cl.set_o28(7);
    }
    logging::gap::carry_on(|| with_cx!(w, cx, clump_update_behavior_state(&mut cx, c).await));
    assert!(w.probe.calls.is_empty());
    let cl = l2::clump(&w.ai, c);
    assert_eq!((cl.o26(), cl.o28()), (5, 7));
}
