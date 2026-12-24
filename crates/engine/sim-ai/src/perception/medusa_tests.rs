//! The medusa cheat in `25ae40` ([`super::actor_stimulus_prop_acknowledged`]): with the cheat on, an actor that notices a
//! hostile player's unit (prop `+0x23`, `+0x25`) whose observation is not yet watched (`+0x5e`) is
//! killed as the original's debug build did, `1e2a00` unmarked (body flag `0x20`, then `b7360`) and
//! kept (no `1e1a00`); an actor of type `0xf` is spared, and with the cheat off nothing changes.

use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::Ret;
use crate::nav::Nav;
use crate::records::{Actor, Prop, PropRef};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

/// The unit body's flag byte `1e2a00` marks (`0x20` unmarked, `0x40` marked).
const KILL_FLAGS: usize = 0x10a;
/// `b7360`, the call `1e2a00` makes on the unit after the flag.
const UNIT_RELEASE: u32 = 0xb7360;
/// `1e1a00`, the actor's delete, which a kept kill does not reach.
const ACTOR_DELETE: u32 = 0x1e1a00;

/// A host that records each callout's address and answers none.
#[derive(Default)]
struct Probe {
    calls: Vec<(u32, u32)>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.regs[0]));
        Box::pin(async { Ret::none() })
    }

    fn read_mem(&mut self, _addr: u32, out: &mut [u8]) {
        out.fill(0);
    }

    fn write_mem(&mut self, _addr: u32, _bytes: &[u8]) {}
}

struct World {
    ai: Ai,
    objects: Objects,
    players: Players,
    rng: Rng,
    tags: AiTags,
    probe: Probe,
    game: Game,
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

/// Runs `$body` (an expression that may `.await`) with `$cx` an `AiCx` over the world `$w`, at tick
/// 100 and 30 Hz, with the world's game (its cheats).
macro_rules! with_cx {
    ($w:expr, $cx:ident, $body:expr) => {{
        let w = &mut $w;
        let nav = Nav::default();
        #[allow(unused_mut)]
        let mut $cx = AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &w.players,
            game: &w.game,
            rng: &mut w.rng,
            tick: Tick::new(100, 30),
            tags: &w.tags,
            nav: &nav,
            host: &mut w.probe,
        };
        drive(async { $body })
    }};
}

/// What a test changes from the case the cheat strikes.
#[derive(Clone, Copy)]
struct Case {
    medusa: bool,
    hostile: u8,
    player: u8,
    watched: u8,
    actor_type: i16,
}

const STRIKES: Case = Case { medusa: true, hostile: 1, player: 1, watched: 0, actor_type: 3 };

impl World {
    /// An actor of `case.actor_type` with a unit, and a reference of kind 1 (no track, so its
    /// observation is the prop's, `+0x58`) to a prop of another object, set up as `case` says.
    fn new(case: Case) -> (World, Handle, u32, u32) {
        let mut ai = Ai::new();
        ai.globals.set_on(1);
        ai.globals.set_enabled(1);
        let mut game = Game::default();
        game.inputs.cheats.medusa = case.medusa;
        let mut w = World {
            ai,
            objects: Objects::default(),
            players: Players::default(),
            rng: Rng::new(1),
            tags: AiTags::default(),
            probe: Probe::default(),
            game,
        };
        let unit = w.object();
        let other = w.object();
        let a = w.ai.actors.alloc(Actor::default()).expect("room");
        {
            let actor = w.ai.actors.get_mut(a).expect("live");
            actor.set_o4(case.actor_type);
            actor.set_unit(unit);
            actor.set_prop_refs(NONE);
        }
        let p = w.ai.props.alloc(Prop::default()).expect("room");
        {
            let prop = w.ai.props.get_mut(p).expect("live");
            prop.set_object(other);
            prop.set_actor(NONE);
            prop.set_o23(case.hostile);
            prop.set_o25(case.player);
            prop.bytes[0x58 + 0x5e] = case.watched;
        }
        let r = w.ai.prop_refs.alloc(PropRef::default()).expect("room");
        {
            let reference = w.ai.prop_refs.get_mut(r).expect("live");
            reference.set_prop(p.raw());
            reference.set_object(other);
            reference.set_track(NONE);
            reference.set_o18(1);
            reference.set_next(NONE);
        }
        (w, a, r.raw(), unit)
    }

    fn object(&mut self) -> u32 {
        let mut body = vec![0u8; 0x400];
        for at in [0xc, 0x10, 0x14, 0x12c, 0x13c] {
            body[at..at + 4].copy_from_slice(&NONE.to_le_bytes());
        }
        let record = ObjectRecord { kind: 0, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    fn kill_flags(&self, unit: u32) -> u8 {
        let h = self.objects.handle_at(unit as u16).expect("live");
        self.objects.get(h).expect("live").body[KILL_FLAGS]
    }

    fn calls(&self, addr: u32) -> Vec<u32> {
        self.probe.calls.iter().filter(|(a, _)| *a == addr).map(|(_, eax)| *eax).collect()
    }
}

/// Runs `25ae40` with no flag (so neither the kind 3 nor the kind 1 tail runs) and answers whether
/// the actor was struck, after checking the strike is the debug build's when it was.
fn struck(case: Case) -> bool {
    let (mut w, a, r, unit) = World::new(case);
    with_cx!(w, cx, actor_stimulus_prop_acknowledged(&mut cx, a, r, false).await);
    let released = w.calls(UNIT_RELEASE);
    let flags = w.kill_flags(unit);
    if released.is_empty() {
        assert_eq!(flags, 0, "no strike leaves the unit's flags");
        return false;
    }
    assert_eq!(released, [unit], "b7360 on the actor's unit, once");
    assert_eq!(flags, 0x20, "unmarked: 0x20, not 0x40");
    assert!(w.calls(ACTOR_DELETE).is_empty(), "kept: the actor is not deleted");
    assert!(w.ai.actors.get(a).is_some());
    true
}

#[test]
fn medusa_kills_an_actor_that_notices_a_hostile_player() {
    assert!(struck(STRIKES));
}

#[test]
fn with_the_cheat_off_nothing_is_killed() {
    assert!(!struck(Case { medusa: false, ..STRIKES }));
}

#[test]
fn each_of_the_debug_builds_conditions_holds_it_back() {
    for (what, case) in [
        ("not hostile (+0x23)", Case { hostile: 0, ..STRIKES }),
        ("not a player's unit (+0x25)", Case { player: 0, ..STRIKES }),
        ("already watched (obs +0x5e)", Case { watched: 1, ..STRIKES }),
        ("the spared type 0xf", Case { actor_type: MEDUSA_SPARED_TYPE, ..STRIKES }),
    ] {
        assert!(!struck(case), "{what}");
    }
}

#[test]
fn the_test_reads_the_observation_from_the_track_when_the_reference_has_one() {
    // Kind 1's row word +6 is not 1, so with a track the observation is the track's (`+4`): a
    // watched byte there holds the cheat back though the prop's own block is clear.
    let (mut w, a, r, _) = World::new(STRIKES);
    let t = w.ai.tracks.alloc(crate::records::Track::default()).expect("room");
    w.ai.prop_refs.get_mut(Handle::from_raw(r)).expect("live").set_track(t.raw());
    assert!(matches!(with_cx!(w, cx, prop_state_get(&cx, r)), Obs::Track(_)), "kind 1's row word +6 is not 1");
    w.ai.tracks.get_mut(t).expect("live").bytes[4 + 0x5e] = 1;
    assert!(!with_cx!(w, cx, medusa_strikes(&cx, a, r)));
    w.ai.tracks.get_mut(t).expect("live").bytes[4 + 0x5e] = 0;
    assert!(with_cx!(w, cx, medusa_strikes(&cx, a, r)));
}

#[test]
fn the_reaction_before_it_still_runs() {
    // An actor whose `+0x684` is not above zero takes state 1 for a second's ticks either way.
    for medusa in [false, true] {
        let (mut w, a, r, _) = World::new(Case { medusa, ..STRIKES });
        with_cx!(w, cx, actor_stimulus_prop_acknowledged(&mut cx, a, r, false).await);
        let actor = w.ai.actors.get(a).expect("live");
        assert_eq!((actor.o686(), actor.o688(), actor.o68c()), (30, 1, r), "medusa {medusa}");
    }
}
