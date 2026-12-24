//! Unit tests of the firing sets' ports: each runs on a store it builds, with a host that records the calls that
//! leave the AI, answers them from a script and holds guest memory as bytes.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_world::{Handle, Rng, Tick};

use super::sets;
use crate::cx::{AiCx, Game, Objects, Players};
use crate::entry::{Args, Mem, Reg, Ret, Slot};
use crate::l2::{rd16, rd32, wr16, wr32};
use crate::nav::Nav;
use crate::records::{Actor, FiringSet};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

const NONE: u32 = u32::MAX;
const OBJECT: u32 = 0x1234_5678;

#[derive(Default)]
struct Probe {
    calls: Vec<(u32, Args)>,
    answers: BTreeMap<u32, VecDeque<Ret>>,
    mem: BTreeMap<u32, u8>,
    reads: Vec<(u32, usize)>,
    trace_sector: u32,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        if addr == 0x26c590 {
            args.mem[0].as_mut().expect("trace record").words[4] = self.trace_sector;
        }
        let ret = self.answers.get_mut(&addr).and_then(VecDeque::pop_front).unwrap_or(Ret::none());
        Box::pin(async move { ret })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        self.reads.push((addr, out.len()));
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.mem.get(&addr.wrapping_add(i as u32)).copied().unwrap_or(0);
        }
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(addr.wrapping_add(i as u32), *b);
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

    /// A firing set with `edit` run on its bytes.
    fn set(&mut self, edit: impl FnOnce(&mut [u8])) -> u32 {
        let h = self.ai.firing_sets.alloc(FiringSet::default()).expect("room");
        edit(&mut self.ai.firing_sets.get_mut(h).expect("live").bytes);
        h.raw()
    }

    fn bytes(&self, set: u32) -> &[u8] {
        let h = self.ai.firing_sets.handle_at(set as u16).expect("live");
        &self.ai.firing_sets.get(h).expect("live").bytes
    }

    /// An actor holding no set, no position and no target.
    fn actor(&mut self) -> Handle {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_o3f4(NONE);
        a.set_o3f8(NONE);
        a.set_o26c(NONE);
        a.set_command_script(NONE);
        a.set_squad(NONE);
        a.set_stack_top(-1);
        h
    }

    fn answer(&mut self, addr: u32, ret: Ret) {
        self.probe.answers.entry(addr).or_default().push_back(ret);
    }

    fn addresses(&self) -> Vec<u32> {
        self.probe.calls.iter().map(|c| c.0).collect()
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

#[test]
fn a_set_is_found_by_its_object_and_kind() {
    let mut w = World::new();
    let first = w.set(|b| wr32(b, 4, 7));
    let second = w.set(|b| {
        wr32(b, 4, OBJECT);
        wr16(b, 2, 1);
    });
    let third = w.set(|b| wr32(b, 4, OBJECT));
    with_cx!(w, cx, {
        assert_eq!(sets::dynamic_firing_set_find(&cx, OBJECT, 0), third);
        assert_eq!(sets::dynamic_firing_set_find(&cx, OBJECT, 1), second);
        assert_eq!(sets::dynamic_firing_set_find(&cx, 7, 0), first);
        assert_eq!(sets::dynamic_firing_set_find(&cx, 8, 0), NONE);
    });
}

#[test]
fn the_sets_of_an_object_forget_it() {
    let mut w = World::new();
    let a = w.set(|b| wr32(b, 4, OBJECT));
    let b = w.set(|b| wr32(b, 4, 3));
    let c = w.set(|b| wr32(b, 4, OBJECT));
    with_cx!(w, cx, sets::dynamic_firing_set_handle_deleted_object(&mut cx, OBJECT));
    assert_eq!([a, b, c].map(|s| rd32(w.bytes(s), 4)), [NONE, 3, NONE]);
}

#[test]
fn a_position_is_found_by_its_reference() {
    let mut w = World::new();
    let set = w.set(|b| {
        wr16(b, 8, 4);
        wr32(b, 0x40, 1 << 3);
        wr32(b, 0x44 + 3 * 0x20 + 0x14, 0xdead);
    });
    let reference = |index: u16| u32::from(index) | (set & 0xffff) << 16;
    with_cx!(w, cx, {
        let found = sets::dynamic_firing_position_ref_get_definition(&cx, reference(3)).expect("position 3 is in the mask");
        assert_eq!((found.len(), rd32(found, 0x14)), (0x20, 0xdead));
        assert!(sets::dynamic_firing_position_ref_get_definition(&cx, reference(2)).is_none(), "bit 2 is clear");
        assert!(sets::dynamic_firing_position_ref_get_definition(&cx, reference(4)).is_none(), "4 is not under the count");
        assert!(sets::dynamic_firing_position_ref_get_definition(&cx, reference(0xffff)).is_none(), "a negative index");
        assert!(sets::dynamic_firing_position_ref_get_definition(&cx, reference(3) | 0x8000_0000).is_some(), "the top bit of the slot is dropped");
    });
}

#[test]
fn an_index_out_of_range_takes_nothing_and_a_position_the_set_has_is_taken_already() {
    let mut w = World::new();
    let set = w.set(|b| wr32(b, 0x40, 1 << 3));
    with_cx!(w, cx, {
        assert!(!sets::dynamic_firing_point_initialize(&mut cx, set, -1, 0, 0, 0, 0).await);
        assert!(!sets::dynamic_firing_point_initialize(&mut cx, set, 32, 0, 0, 0, 0).await);
        assert!(sets::dynamic_firing_point_initialize(&mut cx, set, 3, 0, 0, 0, 0).await);
    });
    assert!(w.probe.calls.is_empty(), "no call leaves the AI before the place is asked for");
    assert_eq!(rd32(w.bytes(set), 0x40), 1 << 3);
}

/// The scenario point at `at` is in the world's own frame (its word `+0xc` is none).
fn in_the_world(w: &mut World, at: u32) {
    w.probe.mem.insert(at + 0xc, 0xff);
    w.probe.mem.insert(at + 0xd, 0xff);
}

#[test]
fn a_position_with_no_leaf_is_refused_with_the_set_untouched() {
    let mut w = World::new();
    let set = w.set(|_| {});
    w.probe.mem.insert(0x4e0340, 0x10);
    in_the_world(&mut w, 0x5000);
    w.answer(0x14a280, Ret::eax(NONE));
    let taken = with_cx!(w, cx, sets::dynamic_firing_point_initialize(&mut cx, set, 5, 0x5000, 1, 0, 0).await);
    assert!(!taken);
    assert_eq!(w.addresses(), [0x14a280]);
    assert_eq!(rd32(w.bytes(set), 0x40), 0);
}

#[test]
fn a_position_with_a_leaf_but_no_cluster_keeps_the_cluster_word_and_is_refused() {
    let mut w = World::new();
    let set = w.set(|_| {});
    // [0x4e0348] is a bsp whose `+0x30` names a table; leaf 2's first word (at table + 16) is `0xffff`.
    w.probe.mem.insert(0x4e0348, 0x20);
    w.probe.mem.insert(0x20 + 0x30, 0x80);
    w.probe.mem.insert(0x80 + 16, 0xff);
    w.probe.mem.insert(0x80 + 17, 0xff);
    in_the_world(&mut w, 0x5000);
    w.answer(0x14a280, Ret::eax(2));
    let taken = with_cx!(w, cx, sets::dynamic_firing_point_initialize(&mut cx, set, 5, 0x5000, 1, 0, 0).await);
    assert!(!taken);
    assert_eq!(rd16(w.bytes(set), 0x44 + 5 * 0x20 + 0x12), 0xffff);
    assert_eq!(rd32(w.bytes(set), 0x40), 0);
}

#[test]
fn a_position_in_a_cluster_is_taken_with_its_flags_and_use() {
    let mut w = World::new();
    let set = w.set(|_| {});
    w.probe.mem.insert(0x4e0348, 0x20);
    w.probe.mem.insert(0x20 + 0x30, 0x40);
    w.probe.mem.insert(0x40 + 24, 7);
    for (i, word) in [1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits(), 0x0000_ffff].into_iter().enumerate() {
        for (k, byte) in word.to_le_bytes().into_iter().enumerate() {
            w.probe.mem.insert(0x5000 + 4 * i as u32 + k as u32, byte);
        }
    }
    w.answer(0x14a280, Ret::eax(3));
    let taken = with_cx!(w, cx, sets::dynamic_firing_point_initialize(&mut cx, set, 5, 0x5000, 2, 0xabcd, 0).await);
    assert!(taken);
    let b = w.bytes(set);
    let at = 0x44 + 5 * 0x20;
    assert_eq!(rd32(b, 0x40), 1 << 5);
    assert_eq!(rd16(b, at + 0x12), 7, "the leaf's cluster");
    assert_eq!(rd32(b, at + 0x14), 0xabcd);
    assert_eq!(rd32(b, at), 1.0f32.to_bits());
    assert_eq!(rd16(b, at + 0xc), 0xffff, "the point's frame word");
    assert_eq!(rd16(b, at + 0xe), 0xd0, "taken (0x40) and a word of use 1 to 3 (0x90)");
    assert_eq!(rd16(b, at + 0x10), 0xffff);
    assert_eq!(rd16(b, 0x444 + 2 * 5), 2);
    assert_eq!(rd32(b, at + 0x18), 0, "no direction: no angles");
}

#[test]
fn the_last_holder_frees_the_set() {
    let mut w = World::new();
    let a = w.actor();
    let set = w.set(|b| wr16(b, 0xa, 2));
    w.ai.actors.get_mut(a).expect("live").set_o3f4(set);
    with_cx!(w, cx, sets::dynamic_firing_set_discard(&mut cx, a).await);
    assert_eq!(w.ai.actors.get(a).expect("live").o3f4(), NONE);
    assert_eq!(rd16(w.bytes(set), 0xa), 1, "one holder left, the set stays");
    w.ai.actors.get_mut(a).expect("live").set_o3f4(set);
    with_cx!(w, cx, sets::dynamic_firing_set_discard(&mut cx, a).await);
    assert_eq!(w.ai.actors.get(a).expect("live").o3f4(), NONE);
    assert!(w.ai.firing_sets.handle_at(set as u16).is_none(), "the last holder let go: the set is freed");
}

#[test]
fn a_set_answers_from_its_cache_while_the_tick_is_not_past_it() {
    let mut w = World::new();
    let yes = w.set(|b| {
        b[0x38] = 1;
        wr32(b, 0x3c, 100);
    });
    let no = w.set(|b| wr32(b, 0x3c, 100));
    with_cx!(w, cx, {
        assert!(sets::firing_set_update(&mut cx, yes).await);
        assert!(!sets::firing_set_update(&mut cx, no).await);
    });
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_set_with_no_object_fails_and_keeps_the_tick() {
    let mut w = World::new();
    let set = w.set(|b| {
        b[0x38] = 1;
        wr32(b, 4, NONE);
        wr32(b, 0x3c, 99);
    });
    assert!(!with_cx!(w, cx, sets::firing_set_update(&mut cx, set).await));
    assert_eq!((w.bytes(set)[0x38], rd32(w.bytes(set), 0x3c)), (0, 100));
}

#[test]
fn a_set_whose_object_has_no_place_fails() {
    let mut w = World::new();
    // An object of kind 6 with no pathfinding element (`[0x4e0348]` is zero): `26bfa0`'s port finds no place.
    let mut body = vec![0u8; 0x400];
    body[0xaa] = 6;
    body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
    let record = sim_objects::ObjectRecord { kind: 6, body_size: 0x400, body, ..Default::default() };
    let object = w.objects.alloc(record).expect("room").raw();
    let set = w.set(|b| {
        wr32(b, 4, object);
        wr16(b, 2, 0);
    });
    assert!(!with_cx!(w, cx, sets::firing_set_update(&mut cx, set).await));
    assert!(w.addresses().is_empty());
    assert_eq!((w.bytes(set)[0x38], rd32(w.bytes(set), 0x3c)), (0, 100));
}

#[test]
fn an_actor_with_no_position_is_left_alone() {
    let mut w = World::new();
    let a = w.actor();
    with_cx!(w, cx, sets::actor_dynamic_firing_positions_update(&mut cx, a).await);
    assert!(w.probe.calls.is_empty());
    assert_eq!(w.ai.actors.get(a).expect("live").o3f8(), NONE);
}

#[test]
fn an_actor_with_a_target_lets_its_position_go() {
    let mut w = World::new();
    let a = w.actor();
    {
        let actor = w.ai.actors.get_mut(a).expect("live");
        actor.set_o3f8(5);
        actor.set_o26c(7);
        actor.set_o3fc(9);
    }
    with_cx!(w, cx, sets::actor_dynamic_firing_positions_update(&mut cx, a).await);
    let actor = w.ai.actors.get(a).expect("live");
    assert_eq!((actor.o3f8(), actor.o3fc()), (NONE, 0));
}

#[test]
fn no_object_is_never_near() {
    let mut w = World::new();
    let a = w.actor();
    assert!(!with_cx!(w, cx, sets::support_object_accessible(&mut cx, a, NONE, true).await));
    assert!(w.probe.calls.is_empty());
}

#[test]
fn the_markers_of_three_names_are_asked_for_in_turn_and_their_kinds_written() {
    let mut w = World::new();
    w.answer(0xb8d30, Ret::eax(1));
    w.answer(0xb8d30, Ret::eax(2));
    w.answer(0xb8d30, Ret::eax(1));
    let found = with_cx!(w, cx, sets::object_get_dynamic_cover_points(&mut cx, 0xaa, 0x1000, 0x2000, 6).await);
    assert_eq!(found, 4);
    let calls: Vec<_> = w.probe.calls.iter().map(|(addr, a)| (*addr, a.stack(1), a.stack(2), a.regs[3])).collect();
    assert_eq!(
        calls,
        [(0xb8d30, 0x1000_06c0, 6, 0x1000), (0xb8d30, 0x1100_06c1, 5, 0x1070), (0xb8d30, 0x0b00_06c2, 3, 0x1150)]
    );
    let kinds: Vec<u16> = (0..4).map(|i| u16::from_le_bytes([w.probe.mem[&(0x2000 + 2 * i)], w.probe.mem[&(0x2001 + 2 * i)]])).collect();
    assert_eq!(kinds, [2, 1, 1, 3]);
}

#[test]
fn markers_stop_when_the_room_is_used() {
    let mut w = World::new();
    w.answer(0xb8d30, Ret::eax(2));
    let found = with_cx!(w, cx, sets::object_get_dynamic_cover_points(&mut cx, 0xaa, 0x1000, 0, 2).await);
    assert_eq!(found, 2);
    assert_eq!(w.probe.calls.len(), 1, "no room for the second and third names");
}

#[test]
fn a_view_is_refused_by_a_set_of_another_kind_or_a_view_with_no_heading() {
    let mut w = World::new();
    let other = w.set(|_| {});
    let one = w.set(|b| wr16(b, 2, 1));
    assert!(!with_cx!(w, cx, sets::dynamic_firing_position_find_test_point(&mut cx, other, 0x3000, 1, 0, 0x4000, 0x5000).await));
    assert!(w.probe.reads.is_empty());
    assert!(!with_cx!(w, cx, sets::dynamic_firing_position_find_test_point(&mut cx, one, 0x3000, 1, 0, 0x4000, 0x5000).await));
    assert!(w.probe.calls.is_empty());
    // A heading, but a mode that is none of 1 to 3.
    for (i, byte) in 1.0f32.to_le_bytes().into_iter().enumerate() {
        w.probe.mem.insert(0x3000 + 0x48 + i as u32, byte);
    }
    assert!(!with_cx!(w, cx, sets::dynamic_firing_position_find_test_point(&mut cx, one, 0x3000, 4, 0, 0x4000, 0x5000).await));
    assert!(w.probe.calls.is_empty());
    assert!(w.probe.reads.iter().all(|&(at, _)| at == 0x3000));
    assert!(w.probe.mem.range(0x4000..).next().is_none());
}

#[test]
fn a_free_reference_stops_before_reading_the_record_or_writing_the_sector() {
    let mut w = World::new();
    let one = w.set(|b| wr16(b, 2, 1));
    w.ai.path_refs.set_object(0, NONE);
    w.probe.write_mem(0x3048, &1f32.to_le_bytes());
    w.probe.write_mem(0x3060, &1f32.to_le_bytes());
    assert!(!with_cx!(w, cx, sets::dynamic_firing_position_find_test_point(&mut cx, one, 0x3000, 3, 0x6000, 0x4000, 0x5000).await));
    assert_eq!(w.probe.reads, [(0x3000, 0x6c)]);
    assert!(w.probe.calls.is_empty());
    assert_eq!(w.probe.mem[&0x4003], 0x3f, "the inverse transform still copies the point");
    assert!(w.probe.mem.range(0x400c..).next().is_none());
}

#[test]
fn a_view_that_reaches_gives_its_point() {
    let mut w = World::new();
    let one = w.set(|b| {
        wr16(b, 2, 1);
        wr32(b, 0x0c, 7f32.to_bits());
        wr32(b, 0x10, 16f32.to_bits());
        wr32(b, 0x14, 101f32.to_bits());
        wr16(b, 0x18, 0xffff);
        wr32(b, 0x34, 7);
    });
    for (i, byte) in 1.0f32.to_le_bytes().into_iter().enumerate() {
        w.probe.mem.insert(0x3000 + 0x48 + i as u32, byte);
    }
    for (i, v) in [10.0f32, 20.0, 30.0].into_iter().enumerate() {
        for (k, byte) in v.to_le_bytes().into_iter().enumerate() {
            w.probe.mem.insert(0x3000 + 0x60 + 4 * i as u32 + k as u32, byte);
        }
    }
    w.answer(0x1fa7f0, Ret::eax(0x9000));
    w.answer(0x26c590, Ret::al(false));
    w.probe.trace_sector = 0x1234_5678;
    assert!(with_cx!(w, cx, sets::dynamic_firing_position_find_test_point(&mut cx, one, 0x3000, 3, 0x6000, 0x4000, 0x5000).await));
    assert_eq!(w.addresses(), [0x1fa7f0, 0x26c590]);
    let trace = &w.probe.calls[1].1;
    assert_eq!((trace.eax(), trace.stack(0), trace.stack(2), trace.stack(4), trace.stack(5)), (7, 0x9000, NONE, 5f32.to_bits(), 0));
    assert_eq!(trace.mem[0], Some(Mem::new(Slot::Reg(Reg::Esi), &[0; 9])));
    assert_eq!(trace.mem[1], Some(Mem::floats(Slot::Stack(1), &[7.0, 16.0, 101.0])));
    assert_eq!(trace.mem[2], Some(Mem::floats(Slot::Stack(3), &[0.6, 0.8, 0.0])));
    assert_eq!(u32::from_le_bytes([0, 1, 2, 3].map(|i| w.probe.mem[&(0x5000 + i)])), 0x1234_5678);
    assert_eq!(rd16(&[w.probe.mem[&0x400c], w.probe.mem[&0x400d]], 0), 0xffff, "the record's word +0xc is the sector");
    let point: Vec<f32> = (0..3)
        .map(|i| f32::from_le_bytes([0, 1, 2, 3].map(|k| w.probe.mem[&(0x6000 + 4 * i + k)])))
        .collect();
    assert_eq!(point, [10.0, 20.0, 30.0]);
}

#[test]
fn a_short_planar_path_writes_the_full_input_sector_without_a_trace() {
    let mut w = World::new();
    let from = [0, 0, 30f32.to_bits(), 0x1234_ffff];
    w.probe.write_mem(0x4000, &0.00005f32.to_le_bytes());
    assert!(with_cx!(w, cx, crate::x::ai::sector_index_from_point_and_sector(&mut cx, from, 0x4000, 0xabcd_1234, 0x5000).await));
    assert_eq!(w.probe.reads, [(0x4000, 4), (0x4004, 4)]);
    assert!(w.probe.calls.is_empty());
    assert_eq!(u32::from_le_bytes([0, 1, 2, 3].map(|i| w.probe.mem[&(0x5000 + i)])), 0xabcd_1234);
}

#[test]
fn a_stopped_trace_leaves_the_sector_and_point_outputs_untouched() {
    let mut w = World::new();
    let one = w.set(|b| {
        wr16(b, 2, 1);
        wr16(b, 0x18, 0xffff);
    });
    w.probe.write_mem(0x3048, &1f32.to_le_bytes());
    w.probe.write_mem(0x3060, &1f32.to_le_bytes());
    w.answer(0x1fa7f0, Ret::eax(0x9000));
    w.answer(0x26c590, Ret::al(true));
    w.probe.trace_sector = 9;
    assert!(!with_cx!(w, cx, sets::dynamic_firing_position_find_test_point(&mut cx, one, 0x3000, 3, 0x6000, 0x4000, 0x5000).await));
    assert_eq!(w.addresses(), [0x1fa7f0, 0x26c590]);
    assert_eq!(w.probe.mem[&0x400c], 0xff, "frame recorded before tracing");
    assert!(w.probe.mem.range(0x5000..).next().is_none());
}
