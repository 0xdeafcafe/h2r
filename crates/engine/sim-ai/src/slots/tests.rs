//! The free-slot accessor ([`super`]) and three callers that read a slot by a guest handle: a
//! freed slot is a gap (a panic under `H2_GAPS=panic`, which every xtask run sets) and, carried on
//! from as in play, the guest's stale element, as retail's unchecked read finds it.

use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use logging::gap::{carry_on, panics};
use sim_world::{Handle, Pool, Rng, Source, Tick};

use super::*;
use crate::cx::{AiCx, Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::records::{Actor, CommandScript, PropRef, Swarm};
use crate::store::Ai;
use crate::tags::{AiTags, StyleTag};
use crate::x::{Host, HostFuture, Stores};

const NONE: u32 = u32::MAX;

/// A guest array: element `i` is `elements[i]`, zero past the end.
struct Guest<T>(Vec<T>);

impl<T: Clone + Default + Send + Sync> Source<T> for Guest<T> {
    fn load(&self, index: u16) -> T {
        self.0.get(usize::from(index)).cloned().unwrap_or_default()
    }
}

/// A pool in place over `elements`, the slots below the high water live where `salts` is not 0.
fn in_place<T: Clone + Default + Send + Sync + 'static>(salts: Vec<u16>, elements: Vec<T>) -> Pool<T> {
    let scan = salts.iter().position(|s| *s == 0).unwrap_or(salts.len()) as u32;
    Pool::in_place(64, 0x8010, scan, salts, Arc::new(Guest(elements))).expect("a pool in place")
}

fn swarm(object: u32) -> Swarm {
    let mut s = Swarm::default();
    s.set_object(object);
    s
}

/// The guest's swarms: slots 0 and 2 live, slot 1 freed with its element left as it was.
fn swarms() -> Pool<Swarm> {
    in_place(vec![0x8000, 0, 0x8002], vec![swarm(0x100), swarm(0x101), swarm(0x102)])
}

/// The text `f` panics with, `None` when it returns.
fn panic_text<R>(f: impl FnOnce() -> R) -> Option<String> {
    let payload = catch_unwind(AssertUnwindSafe(f)).err()?;
    Some(payload.downcast_ref::<String>().cloned().unwrap_or_default())
}

#[test]
fn a_live_slot_is_read_by_its_low_word_with_the_salt_unchecked() {
    let pool = swarms();
    let stale = Stale::default();
    assert_eq!(at(&pool, &stale, "swarm", 0x1234_0002).object(), 0x102);
    assert!(!read(&pool, &stale, 0x8002_0002).1);
    assert!(stale.is_empty());
}

#[test]
fn a_free_slot_is_a_gap_at_the_callers_site_and_reads_the_guest_element() {
    let pool = swarms();
    let stale = Stale::default();
    let (record, free) = read(&pool, &stale, 0x8001_0001);
    assert!(free);
    assert_eq!(record.object(), 0x101, "the element as the guest's array holds it");
    if panics() {
        let text = panic_text(|| at(&pool, &stale, "swarm", 1).object()).expect("a gap panics under H2_GAPS=panic");
        assert!(text.contains("swarm slot read by a handle is free"), "{text}");
        assert!(text.contains("slots/tests.rs"), "the gap names the caller's site: {text}");
    }
    carry_on(|| assert_eq!(at(&pool, &stale, "swarm", 1).object(), 0x101));
    assert_eq!(stale.len(), 1);
}

#[test]
fn a_write_to_a_free_slot_stays_in_the_crossings_copy() {
    let mut pool = swarms();
    let mut stale = Stale::default();
    carry_on(|| {
        at_mut(&mut pool, &mut stale, "swarm", 1).set_object(7);
        assert_eq!(at(&pool, &stale, "swarm", 1).object(), 7, "reads and writes of the crossing agree");
    });
    assert!(!pool.is_dirty(), "the scatter writes live slots only");
    assert!(pool.handle_at(1).is_none());
    stale.clear();
    carry_on(|| assert_eq!(at(&pool, &stale, "swarm", 1).object(), 0x101, "the next crossing reads the guest again"));
}

#[test]
fn a_pool_with_no_guest_array_reads_zero() {
    let pool: Pool<Swarm> = Pool::new(8, 0x7773);
    let stale = Stale::default();
    carry_on(|| {
        assert_eq!(*at(&pool, &stale, "swarm", 3), Swarm::default());
        assert_eq!(*at(&pool, &stale, "swarm", NONE), Swarm::default(), "past the capacity too");
    });
}

#[test]
fn deleting_a_free_slot_is_a_gap_and_changes_nothing() {
    let mut pool = swarms();
    assert_eq!(delete(&mut pool, "swarm", 0x0000_0002).map(|s| s.object()), Some(0x102), "a live slot whatever the salt");
    assert!(pool.handle_at(2).is_none());
    if panics() {
        assert!(panic_text(|| delete(&mut pool, "swarm", 1)).is_some());
    }
    carry_on(|| assert_eq!(delete(&mut pool, "swarm", 1), None));
    assert_eq!(pool.len(), 1);
}

#[test]
fn carry_on_holds_only_inside_and_survives_a_panic() {
    let before = panics();
    carry_on(|| assert!(!panics()));
    assert_eq!(panics(), before);
    assert!(panic_text(|| carry_on(|| -> u8 { panic!("inside") })).is_some());
    assert_eq!(panics(), before);
}

// Three callers.

#[derive(Default)]
struct Probe {
    calls: Vec<u32>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(addr);
        Box::pin(async move { Ret::none() })
    }

    fn read_mem(&mut self, _addr: u32, out: &mut [u8]) {
        out.fill(0);
    }

    fn write_mem(&mut self, _addr: u32, _bytes: &[u8]) {}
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

struct World {
    ai: Ai,
    objects: Objects,
    players: Players,
    game: Game,
    rng: Rng,
    tags: AiTags,
    nav: Nav,
    probe: Probe,
}

impl World {
    fn new() -> Self {
        World {
            ai: Ai::new(),
            objects: Objects::default(),
            players: Players::default(),
            game: Game::default(),
            rng: Rng::new(1),
            tags: AiTags::default(),
            nav: Nav::default(),
            probe: Probe::default(),
        }
    }

    fn actor(&mut self) -> Handle {
        self.ai.actors.alloc(Actor::default()).expect("room")
    }
}

macro_rules! with_cx {
    ($w:expr, mut $cx:ident, $body:expr) => {
        with_cx!(@bind $w, (mut $cx), $body)
    };
    ($w:expr, $cx:ident, $body:expr) => {
        with_cx!(@bind $w, ($cx), $body)
    };
    (@bind $w:expr, ($($binding:tt)*), $body:expr) => {{
        let w = &mut $w;
        let $($binding)* = AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &w.players,
            game: &w.game,
            rng: &mut w.rng,
            tick: Tick::new(100, 30),
            tags: &w.tags,
            nav: &w.nav,
            host: &mut w.probe,
        };
        drive(async { $body })
    }};
}

/// The raw handle of slot 0 as it was before it was freed.
const FREED: u32 = 0x8000_0000;

/// `28e200` of a swarm already freed reads the guest's stale element: its actor still names the
/// swarm, so the actor's link is cleared, as retail's unchecked reads do; the delete changes nothing.
#[test]
fn freeing_a_freed_swarm_clears_its_stale_actors_link() {
    let mut w = World::new();
    let a = w.actor();
    w.ai.actors.get_mut(a).expect("live").set_other(FREED);
    let mut stale = Swarm::default();
    stale.set_actor(a.raw());
    w.ai.swarms = in_place(vec![0, 0x8001], vec![stale, swarm(NONE)]);
    if panics() {
        assert!(panic_text(|| with_cx!(w, mut cx, crate::swarms::swarm_delete(&mut cx, Handle::from_raw(FREED)).await)).is_some());
    }
    carry_on(|| with_cx!(w, mut cx, crate::swarms::swarm_delete(&mut cx, Handle::from_raw(FREED)).await));
    assert_eq!(w.ai.actors.get(a).expect("live").other(), NONE);
    assert_eq!(w.ai.swarms.len(), 1);
    assert!(w.probe.calls.is_empty());
}

/// `272a00` through an actor whose command script was freed: the stale script still has its style
/// set, so its style answers.
#[test]
fn a_freed_command_scripts_style_still_answers() {
    const STYLE: u32 = 0xe100_0042;
    let mut w = World::new();
    let tag = StyleTag { word_24: 9, ..StyleTag::default() };
    w.tags = std::mem::take(&mut w.tags).with_styles(Vec::new(), Vec::new(), vec![(STYLE, tag)]);
    let mut script = CommandScript::default();
    script.set_style_set(1);
    script.set_style_tag(STYLE);
    w.ai.command_scripts = in_place(vec![0, 0x8001], vec![script, CommandScript::default()]);
    let a = w.actor();
    w.ai.actors.get_mut(a).expect("live").set_command_script(FREED);
    let style = carry_on(|| with_cx!(w, mut cx, crate::orders::style_of(&mut cx, a)));
    assert_eq!(style, Some(tag));
}

/// `25d700` of a freed prop reference answers the track its stale element holds.
#[test]
fn a_freed_prop_references_track_is_its_stale_one() {
    let mut w = World::new();
    let mut reference = PropRef::default();
    reference.set_track(0x8003_0005);
    w.ai.prop_refs = in_place(vec![0, 0x8001], vec![reference, PropRef::default()]);
    let track = carry_on(|| with_cx!(w, cx, crate::perception::prop_view_get(&cx, FREED)));
    assert_eq!(track, Some(0x8003_0005));
}

/// `cx.obj` of an object freed this crossing: a gap, then the header the delete left (its kind and
/// cluster); a write through `cx.obj_mut` stays in the crossing's copy.
#[test]
fn a_freed_object_reads_the_header_its_delete_left() {
    let mut w = World::new();
    let h = w.objects.alloc(sim_objects::ObjectRecord { kind: 3, cluster: 9, ..Default::default() }).expect("room");
    w.objects.delete(h).expect("live");
    if panics() {
        assert!(panic_text(|| with_cx!(w, cx, cx.obj(h.raw()).kind)).is_some());
    }
    let (kind, cluster, written) = carry_on(|| {
        with_cx!(w, mut cx, {
            let r = cx.obj(h.raw());
            let (kind, cluster) = (r.kind, r.cluster);
            cx.obj_mut(h.raw()).flags = 0x40;
            (kind, cluster, cx.obj(h.raw()).flags)
        })
    });
    assert_eq!((kind, cluster, written), (3, 9, 0x40));
    assert!(w.objects.handle_at(h.index()).is_none(), "the table keeps the slot free");
}

/// `cx.player` of a player freed this crossing reads the player as freed.
#[test]
fn a_freed_player_reads_as_freed() {
    let mut w = World::new();
    let mut p = sim_players::Player::default();
    p.bytes[0x10] = 0x77;
    let h = w.players.alloc(p).expect("room");
    w.players.delete(h).expect("live");
    let byte = carry_on(|| with_cx!(w, cx, cx.player(h.raw()).bytes[0x10]));
    assert_eq!(byte, 0x77);
}
