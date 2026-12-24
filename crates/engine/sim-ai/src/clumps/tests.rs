//! Tests of the clump maintenance `268510` (`clumps_update`) and of the `x::ai` wrappers of the membership
//! ports it and the notices reach: each runs over a store it builds, with a host that records every guest
//! callout (answering nothing) and refuses the four membership addresses the wrappers once called.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::l2::NONE;
use crate::nav::Nav;
use crate::records::{Actor, Clump, Prop, PropRef};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::tags_l2::{BspSound, Lane2Tags};
use crate::x::{Host, HostFuture, Stores};

/// `26a210`, `26ace0`, `26ae30` and `26b290`: the membership ports the wrappers run in Rust.
const RETIRED: [u32; 4] = [0x26a210, 0x26ace0, 0x26ae30, 0x26b290];

/// The guest calls `269870` makes over a clump with one prop and no actor: the prop's object is checked
/// (`badc0`), and the object iterator ends at once (`baeb0`, answered with nothing).
const PERCEPTION_CALLS: [u32; 2] = [0xbadc0, 0xbaeb0];

/// A host that answers every callout with nothing, records its address, and fails the test at a call of a
/// retired address.
#[derive(Default)]
struct Probe {
    calls: Vec<u32>,
    mem: BTreeMap<u32, u8>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        assert!(!RETIRED.contains(&addr), "the guest was called at {addr:#x}, a port that runs in Rust");
        self.calls.push(addr);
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
    tick: Tick,
}

impl World {
    /// A world at `tick` of a 30 Hz rate, whose structure bsp has no cluster (`269870` reads its sound tables).
    fn at(tick: u32) -> Self {
        let mut ai = Ai::new();
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        let mut tags = AiTags::default();
        tags.l2 = Lane2Tags::default().with_bsp_sound(BspSound::default());
        World { ai, objects: Objects::default(), rng: Rng::new(1), tags, probe: Probe::default(), tick: Tick::new(tick, 30) }
    }

    /// An active clump of age `age`, holding no props and no actors.
    fn clump(&mut self, age: i16) -> u32 {
        let h = self.ai.clumps.alloc(Clump::default()).expect("room");
        let c = self.ai.clumps.get_mut(h).expect("live");
        c.set_first_prop(NONE);
        c.set_first_actor(NONE);
        c.set_active(1);
        c.set_o1e(age);
        h.raw()
    }

    /// A prop of `object` at the head of the clump's chain.
    fn prop(&mut self, clump: u32, object: u32) -> u32 {
        let head = l2::clump(&self.ai, clump).first_prop();
        let h = self.ai.props.alloc(Prop::default()).expect("room");
        let p = self.ai.props.get_mut(h).expect("live");
        p.set_object(object);
        p.set_next(head);
        p.set_first_ref(NONE);
        l2::clump_mut(&mut self.ai, clump).set_first_prop(h.raw());
        h.raw()
    }

    /// An object of `kind` whose flag word `+0x134` is `flags`.
    fn object(&mut self, kind: u8, flags: u32) -> u32 {
        let mut body = vec![0u8; 0x400];
        body[0xaa] = kind;
        for at in [0xc, 0x10, 0x14, 0x12c, 0x13c] {
            body[at..at + 4].copy_from_slice(&NONE.to_le_bytes());
        }
        body[0x134..0x138].copy_from_slice(&flags.to_le_bytes());
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn actor(&mut self, clump: u32) -> u32 {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_prop_refs(NONE);
        a.set_clump(clump);
        a.set_next_in_clump(NONE);
        h.raw()
    }

    /// The tick's guest calls, in order.
    fn calls(&self) -> &[u32] {
        &self.probe.calls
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
        let players = Box::leak(Box::new(Players::default()));
        let game = Box::leak(Box::new(Game::default()));
        let nav = Box::leak(Box::new(Nav::default()));
        #[allow(unused_mut)]
        let mut $cx = AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players,
            game,
            rng: &mut w.rng,
            tick: w.tick,
            tags: &w.tags,
            nav,
            host: &mut w.probe,
        };
        drive(async { $body })
    }};
}

/// Tick 33 at 30 Hz is the aging tick (a multiple of the tenth of a second, 3, and not of the second, 30). The
/// clump whose age is the globals' `+0x18` gets the three passes: `269870` calls the guest (the object
/// iterator), and `26a210` and `26b290` run in Rust, so the only calls are `269870`'s and the host refuses a
/// call of either.
#[test]
fn the_aging_tick_runs_the_second_and_third_passes_in_rust() {
    let mut w = World::at(33);
    let c = w.clump(0);
    let unit = w.object(0, 0x180);
    let prop = w.prop(c, unit);
    l2::prop_mut(&mut w.ai, prop).set_o23(1);
    {
        // State 1 with a stamp thirty-three seconds old, and no actor to hold it: `26b290` drops it to 0.
        let cl = l2::clump_mut(&mut w.ai, c);
        cl.set_o26(1);
        cl.set_o28(33u32.wrapping_sub(1000));
    }
    with_cx!(w, cx, clumps_update(&mut cx).await);
    assert_eq!(w.calls(), &PERCEPTION_CALLS[..]);
    // `26a210`: the prop takes bits 7 and 8 of its unit's flag word.
    let p = l2::prop(&w.ai, prop);
    assert_eq!((p.o26(), p.obf()), (1, 1));
    // `26b290`: the clump's state and its stamp.
    let cl = l2::clump(&w.ai, c);
    assert_eq!((cl.o26(), cl.o28()), (0, 33));
    // The clump's turn is spent: its age starts again.
    assert_eq!(cl.o1e(), 0);
}

/// A clump that is not the oldest only ages: neither pass runs, so neither the prop nor the state moves.
#[test]
fn a_clump_before_its_turn_ages_and_runs_no_pass() {
    let mut w = World::at(33);
    let c = w.clump(5);
    w.ai.globals.set_o18(9);
    let unit = w.object(0, 0x180);
    let prop = w.prop(c, unit);
    l2::prop_mut(&mut w.ai, prop).set_o23(1);
    {
        let cl = l2::clump_mut(&mut w.ai, c);
        cl.set_o26(1);
        cl.set_o28(33u32.wrapping_sub(1000));
    }
    with_cx!(w, cx, clumps_update(&mut cx).await);
    assert!(w.calls().is_empty(), "{:x?}", w.calls());
    let p = l2::prop(&w.ai, prop);
    assert_eq!((p.o26(), p.obf()), (0, 0));
    let cl = l2::clump(&w.ai, c);
    assert_eq!((cl.o26(), cl.o1e()), (1, 6));
    assert_eq!(w.ai.globals.o18(), 6);
}

/// `x::ai::clump_handle_deleted_object` (`26ae30`): an object that is gone leaves its clump's props, with no guest call.
#[test]
fn a_gone_object_leaves_its_clump_without_the_guest() {
    let mut w = World::at(33);
    let c = w.clump(0);
    let kept = w.object(3, 0);
    let gone = w.object(3, 0);
    let keep = w.prop(c, kept);
    w.prop(c, gone);
    with_cx!(w, cx, x::ai::clump_handle_deleted_object(&mut cx, Handle::from_raw(gone)).await);
    assert!(w.calls().is_empty(), "{:x?}", w.calls());
    assert_eq!(l2::clump(&w.ai, c).first_prop(), keep);
    assert_eq!(w.ai.props.len(), 1);
}

/// `x::ai::clump_create_new_prop_ref` (`26ace0`): an actor with no clump has none to make, and one whose clump
/// has a prop of the object, and a reference of the actor to it, gets that reference; neither calls the guest.
#[test]
fn a_prop_reference_is_found_or_refused_without_the_guest() {
    let mut w = World::at(33);
    let object = w.object(3, 0);
    let lonely = w.actor(NONE);
    let made = with_cx!(w, cx, x::ai::clump_create_new_prop_ref(&mut cx, object, Handle::from_raw(lonely), 3).await);
    assert_eq!(made, NONE);

    let c = w.clump(0);
    let holder = w.actor(c);
    let prop = w.prop(c, object);
    let r = {
        let h = w.ai.prop_refs.alloc(PropRef::default()).expect("room");
        let reference = w.ai.prop_refs.get_mut(h).expect("live");
        reference.set_actor(holder);
        reference.set_next_of_prop(NONE);
        reference.set_prop(prop);
        h.raw()
    };
    l2::prop_mut(&mut w.ai, prop).set_first_ref(r);
    let found = with_cx!(w, cx, x::ai::clump_create_new_prop_ref(&mut cx, object, Handle::from_raw(holder), 3).await);
    assert_eq!(found, r);
    assert!(w.calls().is_empty(), "{:x?}", w.calls());
}
