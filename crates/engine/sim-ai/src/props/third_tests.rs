//! Unit tests for `props::third`: a squad's walk and its membership test over a scenario order with
//! task-specific area lists ([`crate::order_areas`]), and the retail walk it keeps otherwise. Guest memory
//! is a map; every callout is recorded.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_world::{Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::order_areas::scenario::*;
use crate::order_areas::{DESCRIPTOR, FIRST, GUARD, MARKER, SEARCH};
use crate::records::{Actor, Squad};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

const SCNR: u32 = 0x0001_0000;
const ORD: u32 = 0x0002_0000;
const REFS: u32 = 0x0003_0000;
const ZONE: u32 = 0x0004_0000;
const AREAS: u32 = 0x0005_0000;
const QUERY: u32 = 0x0006_0000;
const LIST: u32 = 0x0007_0000;
const COUNT: u32 = 0x0008_0000;

/// A host that records every callout (answering `answer`) and holds guest memory as bytes.
#[derive(Default)]
struct Probe {
    calls: Vec<(u32, Args)>,
    mem: BTreeMap<u32, u8>,
    answer: u32,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        let eax = self.answer;
        Box::pin(async move { Ret::eax(eax) })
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
    actor: Handle,
    squad: Handle,
}

impl World {
    fn put8(&mut self, at: u32, v: u8) {
        self.probe.mem.insert(at, v);
    }

    fn put16(&mut self, at: u32, v: u16) {
        for (i, b) in v.to_le_bytes().iter().enumerate() {
            self.probe.mem.insert(at + i as u32, *b);
        }
    }

    fn put32(&mut self, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().iter().enumerate() {
            self.probe.mem.insert(at + i as u32, *b);
        }
    }

    fn get16(&self, at: u32) -> u16 {
        u16::from_le_bytes([0, 1].map(|i| self.probe.mem.get(&(at + i)).copied().unwrap_or(0)))
    }

    fn actor_bytes(&mut self) -> &mut [u8] {
        &mut self.ai.actors.get_mut(self.actor).expect("live").bytes[..]
    }

    /// The actor's active behaviour, the frame at the stack's top 0.
    fn behave(&mut self, behavior: u16) {
        wr16(self.actor_bytes(), 0x190, 0);
        wr16(self.actor_bytes(), 0x90, behavior);
    }

    /// The `(element, block)` of each area the walk placed: `262180` tells each to the query (`29db90`,
    /// `eax` the element, `edx` the block).
    fn placed(&self) -> Vec<(u32, u32)> {
        self.probe.calls.iter().filter(|(a, _)| *a == 0x29db90).map(|(_, args)| (args.regs[0], args.regs[2])).collect()
    }
}

/// An actor of a squad whose order 0 is marked with search and guard lists at orders 1 and 2. Order `i`
/// lists the ordinary area `i` of zone 0, whose positions are `10 * i .. 10 * i + 5`. The actor searches
/// (behaviour 34), has no command script and no target reference (`+0x26c`); the query asks for none of its filters and tells
/// the query of each area (`+0x56`).
fn world() -> World {
    let mut ai = Ai::new();
    let actor = ai.actors.alloc(Actor::default()).expect("room");
    let squad = ai.squads.alloc(Squad::default()).expect("room");
    let mut w = World { ai, objects: Objects::default(), rng: Rng::new(1), tags: AiTags::default(), probe: Probe::default(), actor, squad };
    {
        let s = &mut w.ai.squads.get_mut(squad).expect("live").bytes[..];
        wr16(s, 0x2a, 0);
        wr8(s, 0x60, 0);
        wr32(s, 0x80, NONE);
    }
    let raw = squad.raw();
    let a = w.actor_bytes();
    wr32(a, 0x30, raw);
    wr32(a, 0x26c, NONE);
    wr8(a, 0x3f2, 0);
    wr32(a, 0x858, NONE);
    w.behave(34);
    w.put32(SCENARIO, SCNR);
    w.put32(SCNR + ORDERS, 3);
    w.put32(SCNR + ORDERS + 4, ORD);
    w.put32(SCNR + ZONES, 1);
    w.put32(SCNR + ZONES + 4, ZONE);
    w.put32(ZONE + ZONE_AREAS, 3);
    w.put32(ZONE + ZONE_AREAS + 4, AREAS);
    // The zone is on the loaded bsp (`262180` compares its `+0x24` with `[0x4686c4]`).
    w.put16(ZONE + 0x24, w.ai.word_4686c4 as u16);
    for i in 0..3u32 {
        let order = ORD + i * ORDER_BYTES;
        w.put32(order + PRIMARY, 1);
        w.put32(order + PRIMARY + 4, REFS + 8 * i);
        w.put16(REFS + 8 * i + 6, i as u16);
        w.put16(AREAS + i * AREA_BYTES + AREA_FIRST, 10 * i as u16);
        w.put16(AREAS + i * AREA_BYTES + AREA_COUNT, 5);
    }
    w.put16(ORD + DESCRIPTOR as u32, MARKER | SEARCH | GUARD);
    w.put16(ORD + FIRST as u32, 1);
    w.put8(QUERY + 0x56, 1);
    w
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

macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {{
        let w = &mut $w;
        let players = Players::default();
        let game = Game::default();
        let nav = Nav::default();
        #[allow(unused_mut)]
        let mut $cx = AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &players,
            game: &game,
            rng: &mut w.rng,
            tick: Tick::new(100, 30),
            tags: &w.tags,
            nav: &nav,
            host: &mut w.probe,
        };
        drive(async { $body })
    }};
}

/// The squad's walk (`261ec0`) into a list of four, and the areas it placed. The list starts full, so
/// `262180` takes no position of an area and only tells the query of it.
fn walk_areas(w: &mut World) -> Vec<(u32, u32)> {
    w.probe.calls.clear();
    w.put16(COUNT, 4);
    let (actor, squad) = (w.actor, w.squad.raw());
    assert!(with_cx!(*w, cx, squad_get_available_firing_positions(&mut cx, actor, squad, LIST, COUNT, 4, QUERY).await));
    w.placed()
}

#[test]
fn the_walk_takes_the_list_of_the_actors_task() {
    let mut w = world();
    assert_eq!(walk_areas(&mut w), [(1, 0)]);
    assert_eq!(w.get16(QUERY + 0x69e), 5);
    w.behave(5);
    assert_eq!(walk_areas(&mut w), [(2, 0)]);
}

#[test]
fn the_walk_keeps_the_orders_own_list_otherwise() {
    // A behaviour with no task, a task the order has no list for.
    let mut w = world();
    w.behave(15);
    assert_eq!(walk_areas(&mut w), [(0, 0)]);
    w.behave(37);
    assert_eq!(walk_areas(&mut w), [(0, 0)]);
    // A command script.
    let mut w = world();
    wr32(w.actor_bytes(), 0x858, 3);
    assert_eq!(walk_areas(&mut w), [(0, 0)]);
    // An unmarked order, a descriptor of another kind, an alternate past the orders.
    let mut w = world();
    w.put16(ORD + DESCRIPTOR as u32, 0);
    assert_eq!(walk_areas(&mut w), [(0, 0)]);
    let mut w = world();
    w.put16(ORD + DESCRIPTOR as u32, 0x1200 | SEARCH);
    assert_eq!(walk_areas(&mut w), [(0, 0)]);
    let mut w = world();
    w.put32(SCNR + ORDERS, 2);
    w.behave(5);
    assert_eq!(walk_areas(&mut w), [(0, 0)]);
    // A reference to an area the zone does not have.
    let mut w = world();
    w.put16(REFS + 8 + 6, 3);
    assert_eq!(walk_areas(&mut w), [(0, 0)]);
    // Secondary lists: retail's walk of the order's own (here empty) secondary list.
    let mut w = world();
    let squad = w.squad;
    wr8(&mut w.ai.squads.get_mut(squad).expect("live").bytes[..], 0x60, 1);
    assert_eq!(walk_areas(&mut w), []);
}

/// `262590` for the actor and `pair`, and the callouts it made.
fn member(w: &mut World, pair: u32, flag: u8) -> (bool, Vec<u32>) {
    w.probe.calls.clear();
    w.probe.answer = 0xffff;
    let actor = w.actor;
    let found = with_cx!(*w, cx, firing_position_valid(&mut cx, actor, pair, flag).await);
    (found, w.probe.calls.iter().map(|(a, _)| *a).collect())
}

#[test]
fn membership_answers_from_the_list_of_the_actors_task() {
    let mut w = world();
    assert_eq!(member(&mut w, 12, 0), (true, vec![]));
    assert_eq!(member(&mut w, 15, 0), (false, vec![]));
    assert_eq!(member(&mut w, 3, 0), (false, vec![]));
    assert_eq!(member(&mut w, 0x0001_000c, 1), (false, vec![]));
    w.behave(5);
    assert_eq!(member(&mut w, 22, 1), (true, vec![]));
    // An area whose flag bit 0 is set holds none for an actor with no target reference (`+0x26c`).
    w.behave(34);
    w.put8(AREAS + AREA_BYTES + AREA_FLAGS, 1);
    assert_eq!(member(&mut w, 12, 0), (false, vec![]));
    wr32(w.actor_bytes(), 0x26c, 7);
    assert_eq!(member(&mut w, 12, 0), (true, vec![]));
}

#[test]
fn membership_of_an_unmarked_order_is_retails_squad_walk() {
    let mut w = world();
    w.put16(ORD + DESCRIPTOR as u32, 0);
    assert_eq!(member(&mut w, 12, 0), (false, vec![0x204ec0, 0x205010]));
    let mut w = world();
    w.behave(15);
    assert_eq!(member(&mut w, 12, 0), (false, vec![0x204ec0, 0x205010]));
}
