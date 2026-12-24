//! Unit tests of `clumps::upkeep` with a host that records callouts and holds guest memory as bytes.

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
    refreshing_prop: Option<Handle>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        if let (0xb8d30, Some(prop)) = (addr, self.refreshing_prop) {
            // Change the trailer during a marker lookup. Copying an old
            // 27-word snapshot back over the live prop would lose this write.
            st.ai.props.get_mut(prop).unwrap().bytes[0xc2..0xc4].copy_from_slice(&[0x5a, 0xa5]);
        }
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

    /// A clump with no props and no actors, active.
    fn clump(&mut self) -> Handle {
        let h = self.ai.clumps.alloc(Clump::default()).expect("room");
        let c = self.ai.clumps.get_mut(h).expect("live");
        c.set_first_prop(NONE);
        c.set_first_actor(NONE);
        c.set_active(1);
        c.set_o34(NONE);
        c.set_o38(NONE);
        h
    }

    /// An actor at `position` in `clump`, at the head of its list; `active` as the byte.
    fn actor_in(&mut self, clump: Handle, position: [f32; 3], active: u8) -> Handle {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let head = self.ai.clumps.get(clump).expect("live").first_actor();
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_clump(clump.raw());
        a.set_next_in_clump(head);
        a.set_prop_refs(NONE);
        a.set_unit(NONE);
        a.set_other(NONE);
        a.set_o26c(NONE);
        a.set_o338(NONE);
        a.set_active(active);
        a.set_o238(position);
        self.ai.clumps.get_mut(clump).expect("live").set_first_actor(h.raw());
        h
    }

    fn mem_u32(&self, at: u32) -> u32 {
        let b: Vec<u8> = (0..4).map(|i| self.probe.mem.get(&(at + i)).copied().unwrap_or(0)).collect();
        u32::from_le_bytes(b.try_into().expect("four bytes"))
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

fn clump_of(w: &World, h: Handle) -> &Clump {
    w.ai.clumps.get(h).expect("live")
}

#[test]
fn changing_kind_refreshes_the_observation_and_preserves_the_live_prop_trailer() {
    use crate::records::{Prop, PropRef};
    use sim_objects::ObjectRecord;

    let mut w = World::new();
    let actor = w.ai.actors.alloc(Actor::default()).unwrap();
    let a = w.ai.actors.get_mut(actor).unwrap();
    a.set_active(1);
    a.set_o328(3);
    a.set_o306(600);
    let mut body = vec![0; 0x400];
    l2::wr32(&mut body, 0x14, NONE);
    l2::wr32(&mut body, 0x64, 3.5f32.to_bits());
    l2::wr32(&mut body, 0x12c, actor.raw());
    l2::wr32(&mut body, 0x354, NONE);
    let object = w.objects.alloc(ObjectRecord { body_size: 0x400, body, ..Default::default() }).unwrap();
    // Kind 4 takes the first acknowledged reference. Without a track,
    // 269d02 builds the observation from the object.
    let mut reference = PropRef::default();
    reference.set_o24(1);
    reference.set_track(NONE);
    let reference = w.ai.prop_refs.alloc(reference).unwrap();
    let mut prop = Prop::default();
    prop.set_object(object.raw());
    prop.set_first_ref(reference.raw());
    prop.bytes[0x58..].fill(0xcc);
    let prop = w.ai.props.alloc(prop).unwrap();
    w.probe.refreshing_prop = Some(prop);
    with_cx!(w, cx, change_kind(&mut cx, prop.raw(), 4).await);
    let p = w.ai.props.get(prop).unwrap();
    assert_eq!((p.o2(), p.o4()), (4, 1));
    let obs = &p.bytes[0x58..];
    assert_eq!(l2::rd32(obs, 0), w.tick);
    assert_eq!(l2::rd32(obs, 4), 3.5f32.to_bits());
    assert_eq!((obs[0x61], obs[0x63], obs[0x69]), (1, 0, 0));
    assert_eq!(&obs[0x6a..], &[0x5a, 0xa5]);
    let calls: Vec<_> = w.probe.calls.iter().map(|c| c.0).collect();
    assert_eq!(calls, [0xb8d30, 0xb8d30, 0x11c120]);

    // At the same tick 25ccd0 returns before building an eye or making any calls.
    let saved = obs.to_vec();
    w.probe.calls.clear();
    with_cx!(w, cx, change_kind(&mut cx, prop.raw(), 5).await);
    let p = w.ai.props.get(prop).unwrap();
    assert_eq!(p.o2(), 5);
    assert_eq!(&p.bytes[0x58..], saved.as_slice());
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_clump_with_an_active_actor_stamps_the_tick() {
    let mut w = World::new();
    let c = w.clump();
    w.actor_in(c, [0.0; 3], 0);
    w.actor_in(c, [0.0; 3], 1);
    with_cx!(w, cx, clump_update_activation(&mut cx, c.raw()));
    assert_eq!((clump_of(&w, c).active(), clump_of(&w, c).o20()), (1, 100));
}

#[test]
fn a_clump_with_no_active_actor_goes_inactive_a_tick_back() {
    let mut w = World::new();
    let c = w.clump();
    w.actor_in(c, [0.0; 3], 0);
    with_cx!(w, cx, clump_update_activation(&mut cx, c.raw()));
    assert_eq!((clump_of(&w, c).active(), clump_of(&w, c).o20()), (0, 99));
    // An inactive clump is left alone.
    with_cx!(w, cx, clump_update_activation(&mut cx, c.raw()));
    assert_eq!(clump_of(&w, c).o20(), 99);
}

#[test]
fn waking_a_clump_sets_the_least_score_to_one() {
    let mut w = World::new();
    let c = w.clump();
    w.ai.clumps.get_mut(c).expect("live").set_active(0);
    with_cx!(w, cx, clump_activate(&mut cx, c.raw()));
    assert_eq!((clump_of(&w, c).active(), clump_of(&w, c).o24()), (1, 1));
}

#[test]
fn the_centre_is_the_mean_of_the_actors() {
    let mut w = World::new();
    let c = w.clump();
    w.actor_in(c, [0.0, 0.0, 0.0], 1);
    w.actor_in(c, [2.0, 4.0, 6.0], 1);
    with_cx!(w, cx, clump_update_position(&mut cx, c.raw()));
    assert_eq!((clump_of(&w, c).centre(), clump_of(&w, c).count()), ([1.0, 2.0, 3.0], 2));
}

#[test]
fn an_empty_clump_has_the_origin_for_a_centre() {
    let mut w = World::new();
    let c = w.clump();
    w.ai.clumps.get_mut(c).expect("live").set_centre([9.0; 3]);
    with_cx!(w, cx, clump_update_position(&mut cx, c.raw()));
    assert_eq!((clump_of(&w, c).centre(), clump_of(&w, c).count()), ([0.0; 3], 0));
}

#[test]
fn the_weight_of_an_actor_falls_with_distance() {
    let mut w = World::new();
    let c = w.clump();
    w.ai.clumps.get_mut(c).expect("live").set_count(1);
    let near = w.actor_in(c, [3.0, 0.0, 0.0], 1);
    let mid = w.actor_in(c, [5.5, 0.0, 0.0], 1);
    let far = w.actor_in(c, [6.5, 0.0, 0.0], 1);
    // Inside 4: one. Between: the count times 10 over the distance as a whole word, at most one. Past 6: none.
    assert_eq!(with_cx!(w, cx, score_clump(&cx, c.raw(), near)), 1.0);
    assert_eq!(with_cx!(w, cx, score_clump(&cx, c.raw(), mid)), 1.0);
    assert_eq!(with_cx!(w, cx, score_clump(&cx, c.raw(), far)), 0.0);
    w.ai.clumps.get_mut(c).expect("live").set_count(0);
    assert_eq!(with_cx!(w, cx, score_clump(&cx, c.raw(), mid)), 0.0);
}

#[test]
fn the_candidate_order_is_the_larger_score_then_the_one_with_a_prop_first() {
    let a = [0, 0, 5, NONE];
    let b = [0, 0, 3, NONE];
    assert_eq!((clump_qsort_compare_temp_props(&a, &b), clump_qsort_compare_temp_props(&b, &a)), (-1, 1));
    let with_prop = [0, 0, 4, 7];
    let without = [0, 0, 4, NONE];
    assert_eq!(clump_qsort_compare_temp_props(&with_prop, &without), -1);
    assert_eq!(clump_qsort_compare_temp_props(&without, &with_prop), 1);
    assert_eq!(clump_qsort_compare_temp_props(&with_prop, &with_prop), 1);
    // The score is a signed word: the high half of the dword does not count.
    assert_eq!(clump_qsort_compare_temp_props(&[0, 0, 0xffff_0005, NONE], &[0, 0, 5, NONE]), 1);
}

#[test]
fn the_runtime_sort_orders_candidates_by_score() {
    let mut v: Vec<[u32; 4]> = (0..30).map(|i| [0, i, i * 7 % 11, NONE]).collect();
    crt_qsort(&mut v, &|a, b| clump_qsort_compare_temp_props(a, b));
    let scores: Vec<i16> = v.iter().map(|e| e[2] as i16).collect();
    assert!(scores.windows(2).all(|p| p[0] >= p[1]), "{scores:?}");
    // The comparator returns +1 even for two identical scores without props.
    // The clump budget can cut a group of tied candidates in two.
    assert_eq!(
        v.iter().map(|e| e[1]).collect::<Vec<_>>(),
        [14, 25, 3, 28, 17, 6, 20, 9, 23, 1, 12, 26, 4, 15, 29, 18, 7, 21, 10, 13, 24, 2, 16, 27, 5, 19, 8, 0, 11, 22]
    );
}

#[test]
fn the_told_tick_is_the_tick() {
    let mut w = World::new();
    let c = w.clump();
    with_cx!(w, cx, clump_mark_relevance(&mut cx, c.raw()));
    assert_eq!(clump_of(&w, c).o38(), 100);
}

#[test]
fn an_actor_leaving_a_clump_is_relinked_out_of_its_list() {
    let mut w = World::new();
    let c = w.clump();
    let a = w.actor_in(c, [0.0; 3], 1);
    let b = w.actor_in(c, [0.0; 3], 1);
    let d = w.actor_in(c, [0.0; 3], 1);
    w.ai.clumps.get_mut(c).expect("live").set_count(3);
    // The list is d, b, a: the middle one leaves.
    with_cx!(w, cx, clump_remove_actor(&mut cx, c.raw(), b).await);
    assert_eq!(clump_of(&w, c).first_actor(), d.raw());
    assert_eq!(w.ai.actors.get(d).expect("live").next_in_clump(), a.raw());
    assert_eq!((w.ai.actors.get(b).expect("live").clump(), clump_of(&w, c).count()), (NONE, 2));
    // The head leaves.
    with_cx!(w, cx, clump_remove_actor(&mut cx, c.raw(), d).await);
    assert_eq!(clump_of(&w, c).first_actor(), a.raw());
    // One that is not in the list leaves the count alone.
    with_cx!(w, cx, clump_remove_actor(&mut cx, c.raw(), b).await);
    assert_eq!(clump_of(&w, c).count(), 1);
}

#[test]
fn a_new_clump_starts_active_at_the_position() {
    let mut w = World::new();
    let h = with_cx!(w, cx, new_clump(&mut cx, [1.0, 2.0, 3.0], 4).await);
    let c = clump_of(&w, Handle::from_raw(h));
    assert_eq!((c.centre(), c.team(), c.count(), c.active(), c.o24()), ([1.0, 2.0, 3.0], 4, 0, 1, 1));
    assert_eq!((c.first_actor(), c.first_prop(), c.o20(), c.o28(), c.o34(), c.o38(), c.o4c()), (NONE, NONE, 100, 100, NONE, NONE, NONE));
    assert_eq!(c.o2c(), 50.0);
}

#[test]
fn a_full_array_gives_up_the_clump_longest_without_an_active_actor() {
    let mut w = World::new();
    let mut made = Vec::new();
    while let Some(h) = w.ai.clumps.alloc(Clump::default()) {
        let c = w.ai.clumps.get_mut(h).expect("live");
        c.set_first_prop(NONE);
        c.set_first_actor(NONE);
        c.set_o20(50 + made.len() as u32);
        made.push(h);
    }
    // The slot with the least `+0x20` is the first.
    let h = with_cx!(w, cx, new_clump(&mut cx, [0.0; 3], 0).await);
    assert_eq!(Handle::from_raw(h).index(), made[0].index());
    assert_eq!(clump_of(&w, Handle::from_raw(h)).o20(), 100);
}

#[test]
fn freeing_a_clump_lets_its_actors_go() {
    let mut w = World::new();
    let c = w.clump();
    let a = w.actor_in(c, [0.0; 3], 1);
    w.ai.clumps.get_mut(c).expect("live").set_count(1);
    with_cx!(w, cx, clump_delete(&mut cx, c.raw()).await);
    assert!(w.ai.clumps.get(c).is_none());
    assert_eq!(w.ai.actors.get(a).expect("live").clump(), NONE);
}

#[test]
fn taking_in_a_clump_merges_its_numbers() {
    let mut w = World::new();
    let dest = w.clump();
    let src = w.clump();
    {
        let d = w.ai.clumps.get_mut(dest).expect("live");
        d.set_o2c(50.0);
        d.set_o30(1);
        d.set_o34(5);
        d.set_o26(2);
        d.set_o28(7);
    }
    {
        let s = w.ai.clumps.get_mut(src).expect("live");
        s.set_o2c(80.0);
        s.set_o30(2);
        s.set_o34(9);
        s.set_o26(3);
        s.set_o28(11);
    }
    with_cx!(w, cx, clump_absorb_memory(&mut cx, dest.raw(), src.raw()).await);
    let d = clump_of(&w, dest);
    assert_eq!((d.o2c(), d.o30(), d.o34(), d.o26(), d.o28()), (80.0, 3, 9, 3, 11));
    // The mark pass ran: the stamp took one and the flag is down.
    assert_eq!(w.mem_u32(0x4d_e2fc), 1);
    assert_eq!(w.probe.mem.get(&0x4d_e2f8).copied(), Some(0));
}

/// `2683f0` indexes `[0x44ae58]` by `mode + level * 4` with no bound: an index past its 16 words is the image word there.
#[test]
fn a_rate_index_past_the_table_reads_the_image_word() {
    let mut w = World::new();
    w.probe.mem.insert(0x0044_ae58 + 2 * 20, 3);
    assert_eq!(with_cx!(w, cx, (rate_word(&mut cx, 3), rate_word(&mut cx, 20))), (3, 3));
    assert_eq!(with_cx!(w, cx, rate_word(&mut cx, 21)), 0);
}

#[test]
fn no_perception_block_is_a_rate_of_zero() {
    let mut w = World::new();
    let c = w.clump();
    let a = w.actor_in(c, [0.0; 3], 1);
    let rate = with_cx!(w, cx, get_awareness_delta(&mut cx, 0, a, 0).await);
    assert_eq!(rate, 0.0);
    assert_eq!(w.probe.calls[0].0, 0x1e51a0);
}

#[test]
fn an_actor_with_no_reference_has_a_state_of_zero() {
    let mut w = World::new();
    let c = w.clump();
    let a = w.actor_in(c, [0.0; 3], 1);
    assert_eq!(with_cx!(w, cx, target_get_prop_class(&cx, a)), 0);
}

#[test]
fn a_clump_with_no_actors_is_freed_by_the_upkeep() {
    let mut w = World::new();
    let c = w.clump();
    with_cx!(w, cx, cull_dead_clumps(&mut cx).await);
    assert!(w.ai.clumps.get(c).is_none());
}

#[test]
fn a_clump_with_actors_is_kept_by_the_upkeep() {
    let mut w = World::new();
    let c = w.clump();
    w.actor_in(c, [0.0; 3], 1);
    w.ai.clumps.get_mut(c).expect("live").set_count(1);
    with_cx!(w, cx, cull_dead_clumps(&mut cx).await);
    assert!(w.ai.clumps.get(c).is_some());
}
