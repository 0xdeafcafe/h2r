//! The swarm spawners past retail's five (`Limits::swarm_spawners`): `290250` finds a free spawner past
//! the fifth and hands its index to `2902b0`, answers the spawner count when every one is busy, and
//! `290b90` lets go of an object a spawner past the fifth holds. Retail's five against the lifted
//! functions is the differential's (`tests/differential/swarms.rs`).

use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_world::{Rng, Tick};

use crate::cx::{AiCx, Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::limits::Limits;
use crate::nav::Nav;
use crate::records::Swarm;
use crate::store::Ai;
use crate::swarms::{swarm_spawner_new, swarm_spawners_handle_deleted_object};
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

const NONE: u32 = u32::MAX;
/// What the probe's `2902b0` answers.
const SPAWNED: u32 = 0x77;

/// A host that records each callout's address and stack words, and answers [`SPAWNED`].
#[derive(Default)]
struct Probe {
    calls: Vec<(u32, Vec<u32>)>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.stack[..8].to_vec()));
        Box::pin(async move { Ret::eax(SPAWNED) })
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
    /// A wide store: 512 actors and eight spawners, each spawner busy (count 1).
    fn wide() -> Self {
        let mut ai = Ai::with_limits(Limits { actors: 512, swarm_spawners: 8, ..Limits::RETAIL });
        for s in ai.swarm_spawners.iter_mut() {
            s.set_first(NONE);
            s.set_swarm(NONE);
            s.set_count(1);
        }
        World {
            ai,
            objects: Objects::default(),
            players: Players::default(),
            game: Game::default(),
            rng: Rng::new(1),
            tags: AiTags::default(),
            nav: Nav::default(),
            probe: Probe::default(),
        }
    }
}

macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {{
        let w = &mut $w;
        let mut $cx = AiCx {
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

const WORDS: [u32; 7] = [0x1000, 30, 0xe1e5_0003, 2, 0x11, 0x22, 0x0070_0000];

#[test]
fn a_free_spawner_past_the_fifth_spawns_with_its_index() {
    let mut w = World::wide();
    w.ai.swarm_spawners[6].set_count(0);
    assert_eq!(with_cx!(w, cx, swarm_spawner_new(&mut cx, WORDS).await), SPAWNED);
    let mut want = WORDS.to_vec();
    want.push(6);
    assert_eq!(w.probe.calls, vec![(0x2902b0, want)]);
}

#[test]
fn every_spawner_busy_answers_the_spawner_count() {
    let mut w = World::wide();
    assert_eq!(with_cx!(w, cx, swarm_spawner_new(&mut cx, WORDS).await), 8);
    assert!(w.probe.calls.is_empty());
    // A negative count is free, as retail's signed compare has it.
    w.ai.swarm_spawners[7].set_count(0xffff);
    assert_eq!(with_cx!(w, cx, swarm_spawner_new(&mut cx, WORDS).await), SPAWNED);
    assert_eq!(w.probe.calls[0].1[7], 7);
}

#[test]
fn a_spawner_past_the_fifth_lets_go_of_the_object() {
    const OBJECT: u32 = 0xe1e5_0009;
    let mut w = World::wide();
    let sw = w.ai.swarms.alloc(Swarm::default()).expect("room");
    w.ai.swarms.get_mut(sw).expect("live").set_spawned(1);
    let s = &mut w.ai.swarm_spawners[7];
    s.set_first(OBJECT);
    s.set_swarm(sw.raw());
    s.set_count(3);
    w.ai.swarm_spawners[5].set_first(0xe1e5_000a);
    with_cx!(w, cx, swarm_spawners_handle_deleted_object(&mut cx, OBJECT));
    let s = &w.ai.swarm_spawners[7];
    assert_eq!((s.first(), s.swarm(), s.count()), (NONE, NONE, 0));
    assert_eq!(w.ai.swarms.get(sw).expect("live").spawned(), 0);
    let other = &w.ai.swarm_spawners[5];
    assert_eq!((other.first(), other.count()), (0xe1e5_000a, 1));
    assert!(w.probe.calls.is_empty());
}

/// `28fbc7`: a swarm object with no block (`+0x134` set) ends the chain and is weighed at the point its
/// null block reads, zero: the only object is the nearest. A gap.
#[test]
fn a_swarm_object_with_no_block_is_weighed_at_zero_and_ends_the_chain() {
    let mut w = World::wide();
    let mut body = vec![0u8; 0x400];
    body[0x134..0x138].copy_from_slice(&1u32.to_le_bytes());
    let object = w.objects.alloc(sim_objects::ObjectRecord { body_size: 0x400, body, ..Default::default() }).expect("room").raw();
    let sw = w.ai.swarms.alloc(Swarm::default()).expect("room");
    w.ai.swarms.get_mut(sw).expect("live").set_object(object);
    let found = logging::gap::carry_on(|| with_cx!(w, cx, crate::swarms::nearest(&mut cx, sw.raw(), [1.0, 0.0, 0.0], NONE)));
    assert_eq!(found, object);
}
