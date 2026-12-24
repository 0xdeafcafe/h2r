//! Unit tests of `targeting::refresh`: each runs a port on a store it builds, with a host that records every callout,
//! answers the ones a test names and holds guest memory as bytes.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Handle, Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::l2::{rd32, wr32};
use crate::nav::Nav;
use crate::records::{Actor, FiringSet, Prop, PropRef};
use crate::store::Ai;
use crate::tags::AiTags;
use crate::tags_l2::{CHAR_BLOCKS, CharImage, RawBlock};
use crate::x::{Host, HostFuture, Stores};

const CHAR: u32 = 0xe001_0007;

/// The tag index the seat walk reads through `[0x4e3b44]`, and the one unit definition (tag 0) every
/// [`World::unit`] shares: its seat count at `+0x1c8`.
const TAG_INDEX: u32 = 0x004e_3b44;
const TAGS: u32 = 0x0060_0000;
const DEF: u32 = 0x0061_0000;
/// Object kinds: the units.
const BIPED: u8 = 0;
const VEHICLE: u8 = 1;

type Answer = Box<dyn FnMut(&mut Args) -> Ret + Send>;

#[derive(Default)]
struct Probe {
    calls: Vec<(u32, Args)>,
    mem: BTreeMap<u32, u8>,
    answers: BTreeMap<u32, Answer>,
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        let ret = match self.answers.get_mut(&addr) {
            Some(f) => f(args),
            None => Ret::none(),
        };
        Box::pin(async move { ret })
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

    fn put(&mut self, at: u32, v: u32) {
        self.probe.write_mem(at, &v.to_le_bytes());
    }

    fn get(&mut self, at: u32) -> u32 {
        let mut b = [0u8; 4];
        self.probe.read_mem(at, &mut b);
        u32::from_le_bytes(b)
    }

    fn getf(&mut self, at: u32) -> f32 {
        f32::from_bits(self.get(at))
    }

    fn answer(&mut self, addr: u32, f: impl FnMut(&mut Args) -> Ret + Send + 'static) {
        self.probe.answers.insert(addr, Box::new(f));
    }

    fn calls(&self) -> Vec<u32> {
        self.probe.calls.iter().map(|c| c.0).collect()
    }

    /// An actor with nothing it points at.
    fn actor(&mut self) -> Handle {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_unit(NONE);
        a.set_other(NONE);
        a.set_clump(NONE);
        a.set_prop_refs(NONE);
        a.set_command_script(NONE);
        a.set_squad(NONE);
        a.set_character(NONE);
        a.set_o26c(NONE);
        a.set_o338(NONE);
        a.set_slots_5c([NONE; 8]);
        h
    }

    /// A character tag whose perception block (`+0x4c`, stride `0x34`) holds one element, `block`.
    fn character(&mut self, actor: Handle, block: &[(usize, u32)]) {
        let mut element = vec![0u8; 0x34];
        for &(at, bits) in block {
            element[at..at + 4].copy_from_slice(&bits.to_le_bytes());
        }
        let mut blocks = BTreeMap::new();
        for &(o, stride) in CHAR_BLOCKS {
            blocks.insert(o, RawBlock { count: 0, stride, data: Vec::new() });
        }
        blocks.insert(0x4c, RawBlock { count: 1, stride: 0x34, data: element });
        self.tags.l2 = std::mem::take(&mut self.tags.l2).with_char(CHAR, CharImage { parent: NONE, blocks });
        self.ai.actors.get_mut(actor).expect("live").set_character(CHAR);
    }

    /// An object with no parent or driver.
    fn object(&mut self) -> Handle {
        let mut body = vec![0u8; 0x400];
        for at in [0xc, 0x10, 0x14, 0x12c] {
            body[at..at + 4].copy_from_slice(&NONE.to_le_bytes());
        }
        let record = ObjectRecord { kind: 0, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room")
    }

    /// A live unit of `kind` (header and body) of the shared definition ([`DEF`], tag 0): no parent,
    /// child, sibling, actor, player or seat.
    fn unit(&mut self, kind: u8) -> u32 {
        self.put(TAG_INDEX, TAGS);
        self.put(TAGS + 8, DEF);
        let mut body = vec![0u8; 0x400];
        for at in [0xc, 0x10, 0x14, 0x12c, 0x13c] {
            body[at..at + 4].copy_from_slice(&NONE.to_le_bytes());
        }
        body[0xaa] = kind;
        body[0x1fc..0x1fe].copy_from_slice(&(-1i16).to_le_bytes());
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room").raw()
    }

    /// `unit` hung first under `vehicle` (unlisted) in seat `seat`: what `c8f60` walks.
    fn seat_in(&mut self, unit: u32, vehicle: u32, seat: i16) {
        let first = rd32(&self.objects.get(Handle::from_raw(vehicle)).expect("live").body, 0x10);
        let body = &mut self.objects.get_mut(Handle::from_raw(unit)).expect("live").body;
        body[0xc..0x10].copy_from_slice(&first.to_le_bytes());
        body[0x14..0x18].copy_from_slice(&vehicle.to_le_bytes());
        body[0x1fc..0x1fe].copy_from_slice(&seat.to_le_bytes());
        self.objects.get_mut(Handle::from_raw(vehicle)).expect("live").body[0x10..0x14].copy_from_slice(&unit.to_le_bytes());
    }

    /// A prop reference of the actor to a new prop (kind `1`, `level` at its `+0xc`), at `state`, with no track,
    /// put at the head of the actor's chain.
    fn reference(&mut self, actor: Handle, state: i16, level: i16) -> u32 {
        let object = self.object();
        let mut prop = Prop::default();
        prop.set_oc(level);
        prop.set_o2(1);
        let p = self.ai.props.alloc(prop).expect("room");
        let head = self.ai.actors.get(actor).expect("live").prop_refs();
        let mut r = PropRef::default();
        r.set_prop(p.raw());
        r.set_object(object.raw());
        r.set_track(NONE);
        r.set_next(head);
        r.set_o18(1);
        r.set_o24(state);
        let h = self.ai.prop_refs.alloc(r).expect("room");
        self.ai.actors.get_mut(actor).expect("live").set_prop_refs(h.raw());
        h.raw()
    }

    fn track(&mut self, reference: u32) -> u32 {
        let h = self.ai.tracks.alloc(Track::default()).expect("room");
        l2::prop_ref_mut(&mut self.ai, reference).set_track(h.raw());
        h.raw()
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

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

fn bits(v: f32) -> u32 {
    v.to_bits()
}

/// Load the character through the actual tag decoder. The two charge
/// elements differ at +4, and each weapon range has a distinct value.
fn targeting_actor(w: &mut World, f1c: f32) -> (Handle, u32) {
    use sim_tags::{Fault, TagBytes, TagLoc};
    struct Image([u8; 0x700]);
    impl TagBytes for Image {
        fn tag_count(&self) -> u32 {
            (CHAR & 0xffff) + 1
        }
        fn locate(&self, index: u16) -> Result<Option<TagLoc>, Fault> {
            Ok((index == CHAR as u16).then_some(TagLoc { datum: CHAR, group: *b"char", address: 0x400 }))
        }
        fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
            buf.copy_from_slice(&self.0[at as usize..at as usize + buf.len()]);
            Ok(())
        }
    }

    let mut image = Image([0; 0x700]);
    let definition = 0xe012_0000;
    wr32(&mut image.0, 0x400 + 8, NONE);
    wr32(&mut image.0, 0x400 + 0x7c, 2);
    wr32(&mut image.0, 0x400 + 0x80, 0x500);
    wrf(&mut image.0, 0x500 + 4, 10.0);
    wrf(&mut image.0, 0x500 + 0x40 + 4, 11.0);
    wr32(&mut image.0, 0x400 + 0xcc, 1);
    wr32(&mut image.0, 0x400 + 0xd0, 0x600);
    wr32(&mut image.0, 0x600 + 8, definition);
    for (offset, value) in [(0xc, 35.0), (0x18, 15.0), (0x1c, f1c), (0x28, 45.0), (0x30, 55.0)] {
        wrf(&mut image.0, 0x600 + offset, value);
    }
    w.tags = AiTags::load(&image, 0, 0, 0).unwrap();
    let actor = w.actor();
    let unit = w.unit(BIPED);
    let weapon = w.object();
    wr32(&mut w.objects.get_mut(weapon).unwrap().body, 0, definition);
    let body = &mut w.objects.get_mut(Handle::from_raw(unit)).unwrap().body;
    body[0x212] = 1;
    wr32(body, 0x218 + 4, weapon.raw());
    let a = w.ai.actors.get_mut(actor).unwrap();
    a.set_character(CHAR);
    a.set_unit(unit);
    (actor, w.reference(actor, 1, 0))
}

#[test]
fn target_weight_uses_the_style_charge_and_held_weapon_ranges_without_callouts() {
    use crate::records::CommandScript;
    use crate::tags::StyleTag;
    let mut w = World::new();
    let (a, r) = targeting_actor(&mut w, 0.0);
    let p = l2::prop_ref(&w.ai, r).prop();
    let prop = l2::prop_mut(&mut w.ai, p);
    prop.set_o23(1);
    wr32(&mut prop.bytes, 0x58 + 0x3c, NONE);
    let score = |w: &mut World, distance| {
        l2::prop_ref_mut(&mut w.ai, r).set_o28(distance);
        with_cx!(*w, cx, crate::targeting::actor_compute_prop_target_weight(&mut cx, a, r).await)
    };
    // State 1 contributes 3, plus 5 / (distance * 0.1 + 1).
    w.put(DEF + 0x12f, 1);
    assert_eq!(score(&mut w, 10.0), 5.5, "equal charge range");
    let mut script = CommandScript::default();
    script.set_style_set(1);
    script.set_style_tag(9);
    let s = w.ai.command_scripts.alloc(script).unwrap();
    w.ai.actors.get_mut(a).unwrap().set_command_script(s.raw());
    let style = |w: &mut World, byte_31, word_24| {
        let mut style = StyleTag { byte_31, word_24, ..StyleTag::default() };
        style.picks[5] = 2;
        w.tags = std::mem::take(&mut w.tags).with_styles(vec![], vec![], vec![(9, style)]);
    };
    style(&mut w, 1, 2);
    assert_eq!(score(&mut w, 10.0), 15.5, "second charge element");
    w.put(DEF + 0x12f, 0);
    assert_eq!(score(&mut w, 10.0), 10.5, "stance zero, +0x18");
    assert_eq!(score(&mut w, 30.0), 7.25, "secondary range, +0xc");
    assert_eq!(score(&mut w, 40.0), 4.0, "outside both ranges");
    style(&mut w, 2, 0);
    assert_eq!(score(&mut w, 40.0), 9.0, "stance one, +0x28");
    assert_eq!(score(&mut w, 45.0), 3.0 + 5.0 / 5.5, "equal stance range");
    style(&mut w, 0, 2);
    assert_eq!(score(&mut w, 45.0), 8.0 + 5.0 / 5.5, "stance two from +0x24, range +0x30");
    assert!(w.calls().is_empty());
}

#[test]
fn only_a_positive_weapon_f1c_extends_the_state_three_timer_without_callouts() {
    for (f1c, inspected) in [(0.0, 1), (-1.0, 1), (f32::NAN, 1), (1.0, 0)] {
        let mut w = World::new();
        let (a, r) = targeting_actor(&mut w, f1c);
        let p = l2::prop_ref(&w.ai, r).prop();
        l2::prop_mut(&mut w.ai, p).set_actor(NONE);
        l2::prop_ref_mut(&mut w.ai, r).set_o24(3);
        let t = w.track(r);
        let b = l2::track_block_mut(l2::track_mut(&mut w.ai, t));
        wr16(b, 0x8a, 2);
        wr16(b, 0x90, 59); // Two seconds after the step, between the 1.5 and 10 second limits.
        with_cx!(w, cx, step(&mut cx, a, r, r).await);
        let b = l2::track_block(l2::track(&w.ai, t));
        assert_eq!((rd16(b, 0x90), b[0x88]), (60, inspected), "weapon +0x1c = {f1c}");
        assert!(w.calls().is_empty());
    }
}

#[test]
fn the_sort_puts_the_highest_level_first_and_never_ties() {
    assert_eq!(perception_qsort_compare_tracks(1, 2), 1);
    assert_eq!(perception_qsort_compare_tracks(2, 1), -1);
    assert_eq!(perception_qsort_compare_tracks(2, 2), -1);
    assert_eq!(perception_qsort_compare_tracks(-1, 0), 1);
}

#[test]
fn an_actors_level_is_its_update_levels() {
    let mut w = World::new();
    let a = w.actor();
    let level = |w: &mut World, update: i16, level2: i16| {
        let act = w.ai.actors.get_mut(a).expect("live");
        act.set_update_level(update);
        act.set_level2(level2);
        with_cx!(*w, cx, actor_get_perception_knowledge(&cx, a))
    };
    assert_eq!(level(&mut w, 0, 0), 0);
    assert_eq!(level(&mut w, 3, 0), 0);
    assert_eq!(level(&mut w, 4, 0), 1);
    assert_eq!(level(&mut w, 4, 2), 1);
    assert_eq!(level(&mut w, 0, 3), 2);
    assert_eq!(level(&mut w, 9, 5), 2);
}

#[test]
fn a_static_position_is_found_in_the_scenarios_block() {
    let mut w = World::new();
    w.put(SCENARIO, 0x1000);
    w.put(0x1000 + 0x16c, 0x2000);
    // Set 1 of the block holds two positions at 0x3000.
    w.put(0x2000 + 0x38 + 0x28, 2);
    w.put(0x2000 + 0x38 + 0x2c, 0x3000);
    let at = |w: &mut World, key: u32| with_cx!(*w, cx, firing_position_ref_get_definition(&mut cx, key));
    assert_eq!(at(&mut w, 1 << 16), 0x3000);
    assert_eq!(at(&mut w, 1 << 16 | 1), 0x3020);
    assert_eq!(at(&mut w, 1 << 16 | 2), 0, "the count is two");
    assert_eq!(at(&mut w, 1 << 16 | 0xffff), 0, "a negative index");
    assert_eq!(at(&mut w, NONE), 0);
}

#[test]
fn a_dynamic_position_is_found_in_its_firing_set() {
    let mut w = World::new();
    let mut set = FiringSet::default();
    wr16(&mut set.bytes, 8, 2);
    wr32(&mut set.bytes, 0x40, 0b10);
    w.ai.firing_sets.alloc(set).expect("room");
    w.put(0x51_eca4, 0x4000);
    w.put(0x4000 + 0x44, 0x5000);
    w.put(0x4000 + 0x24, 0x484);
    let at = |w: &mut World, key: u32| with_cx!(*w, cx, firing_position_ref_get_definition(&mut cx, key));
    assert_eq!(at(&mut w, 0x8000_0001), 0x5000 + 0x44 + 0x20);
    assert_eq!(at(&mut w, 0x8000_0000), 0, "its bit is not in the mask");
    assert_eq!(at(&mut w, 0x8000_0002), 0, "past the count");
}

#[test]
fn the_sight_cache_names_the_holder_or_none() {
    let mut w = World::new();
    w.put(SIGHT_CACHE, 0x6000);
    w.put(0x6000 + 0x28, 4);
    assert_eq!(with_cx!(w, cx, firing_position_get_owner(&mut cx, 7).await), NONE);
    w.answer(0x13e2d0, |_| Ret::eax(0x7000));
    w.put(0x7000 + 0xc, 0x1234_0002);
    assert_eq!(with_cx!(w, cx, firing_position_get_owner(&mut cx, 7).await), 0x1234_0002);
    let (addr, args) = &w.probe.calls[1];
    assert_eq!((*addr, args.edi(), args.stack(0)), (0x13e2d0, 0x6000, 7));
}

/// A position record in the scenario's block (set 0, index 0) at 0x3000.
fn one_position(w: &mut World) {
    w.put(SCENARIO, 0x1000);
    w.put(0x1000 + 0x16c, 0x2000);
    w.put(0x2000 + 0x28, 1);
    w.put(0x2000 + 0x2c, 0x3000);
    // The point's reference is none (the world's own frame), so 210850's port hands the point back as it is.
    w.put(0x3000 + 0xc, NONE);
}

#[test]
fn a_places_world_point_and_up_are_written() {
    let mut w = World::new();
    one_position(&mut w);
    for (i, v) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
        w.put(0x3000 + 4 * i as u32, bits(v));
    }
    assert!(with_cx!(w, cx, firing_position_get_landing_point(&mut cx, 0, 0x8000, 0x8100).await));
    assert_eq!([w.getf(0x8000), w.getf(0x8004), w.getf(0x8008)], [1.0, 2.0, 3.0]);
    assert_eq!([w.getf(0x8100), w.getf(0x8104), w.getf(0x8108)], fp::UP);
    // No up pointer: nothing at 0x8200.
    assert!(with_cx!(w, cx, firing_position_get_landing_point(&mut cx, 0, 0x8000, 0).await));
    assert_eq!(w.get(0x8200), 0);
    // A key with no position answers false and calls nothing more.
    let before = w.probe.calls.len();
    assert!(!with_cx!(w, cx, firing_position_get_landing_point(&mut cx, 5, 0x8000, 0x8100).await));
    assert_eq!(w.probe.calls.len(), before);
}

#[test]
fn a_facing_is_flattened_and_normalised() {
    let mut w = World::new();
    one_position(&mut w);
    w.answer(0x29d6c0, |a| {
        a.mem[0].as_mut().expect("the block").words = vec![bits(3.0), bits(4.0), bits(5.0)];
        Ret::al(true)
    });
    assert!(with_cx!(w, cx, firing_position_get_perch_entry(&mut cx, 0, 0x8000, 0x8100).await));
    near(w.getf(0x8100), 0.6);
    near(w.getf(0x8104), 0.8);
    assert_eq!(w.getf(0x8108), 0.0);
    // A facing with no length in the plane has none to give.
    w.answer(0x29d6c0, |a| {
        a.mem[0].as_mut().expect("the block").words = vec![0, 0, bits(5.0)];
        Ret::al(true)
    });
    assert!(!with_cx!(w, cx, firing_position_get_perch_entry(&mut cx, 0, 0x8000, 0x8100).await));
    // The callee declining leaves what it wrote, unflattened.
    w.answer(0x29d6c0, |a| {
        a.mem[0].as_mut().expect("the block").words = vec![bits(3.0), bits(4.0), bits(5.0)];
        Ret::al(false)
    });
    assert!(!with_cx!(w, cx, firing_position_get_perch_entry(&mut cx, 0, 0x8000, 0x8100).await));
    assert_eq!(w.getf(0x8108), 5.0);
}

#[test]
fn a_references_timers_run_down_and_up() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(a, 1, 0);
    let track = w.track(r);
    {
        let rr = l2::prop_ref_mut(&mut w.ai, r);
        wr16(&mut rr.bytes, 0x1e, 1);
        rr.set_o1c(7);
        rr.set_o27(2);
    }
    l2::track_mut(&mut w.ai, track).bytes[4 + 0x5e] = 1;
    {
        let b = l2::track_block_mut(l2::track_mut(&mut w.ai, track));
        wr16(b, 0x28, 3);
        wr16(b, 0xa0, 2);
        wr16(b, 8, 0x7ffe);
    }
    with_cx!(w, cx, update_prop_timers(&mut cx, r));
    let rr = l2::prop_ref(&w.ai, r);
    assert_eq!((rd16(&rr.bytes, 0x1e), rr.o1c()), (0, -1), "the countdown reaches zero and lets the word go");
    let obs = l2::Obs::Track(track).bytes(&w.ai).to_vec();
    assert_eq!(rd16(&obs, 0x5c), 1);
    let b = l2::track_block(l2::track(&w.ai, track));
    assert_eq!((rd16(b, 0x28), rd16(b, 0xa0), rd16(b, 8)), (4, 1, 0x7fff));
    // At the limit it stays; with the byte clear the observation's counter and the block's word clear.
    with_cx!(w, cx, update_prop_timers(&mut cx, r));
    let b = l2::track_block(l2::track(&w.ai, track));
    assert_eq!((rd16(b, 0xa0), rd16(b, 8)), (0, 0x7fff));
    l2::prop_ref_mut(&mut w.ai, r).set_o27(0);
    l2::track_mut(&mut w.ai, track).bytes[4 + 0x5e] = 0;
    with_cx!(w, cx, update_prop_timers(&mut cx, r));
    let obs = l2::Obs::Track(track).bytes(&w.ai).to_vec();
    assert_eq!(rd16(&obs, 0x5c), 0);
    assert_eq!(rd16(l2::track_block(l2::track(&w.ai, track)), 8), 0);
}

#[test]
fn a_blocks_seconds_run_out() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(a, 1, 0);
    let track = w.track(r);
    // 45 ticks of 1/30 s is 1.5 s: the 45th tick clears the byte and sets the word to none.
    {
        let b = l2::track_block_mut(l2::track_mut(&mut w.ai, track));
        wr16(b, 0x28, 44);
        b[0x2a] = 1;
    }
    with_cx!(w, cx, update_prop_timers(&mut cx, r));
    let b = l2::track_block(l2::track(&w.ai, track));
    assert_eq!((rd16(b, 0x28), b[0x2a]), (0xffff, 0));
}

/// A character block with the floats `263d70` reads: `+8` 0.5, `+0xc` 1.0, `+0x10` 1.5, `+0x14` 2.0.
const RATES: [(usize, u32); 4] = [(8, 0x3f00_0000), (0xc, 0x3f80_0000), (0x10, 0x3fc0_0000), (0x14, 0x4000_0000)];

#[test]
fn an_angle_becomes_two_rates() {
    let mut w = World::new();
    let a = w.actor();
    assert_eq!(with_cx!(w, cx, actor_get_vision_distances(&mut cx, a, 0.1, 4.0, 0.5)), (0.0, 0.0), "no block");
    w.character(a, &RATES);
    let rates = |w: &mut World, angle: f32| with_cx!(*w, cx, actor_get_vision_distances(&mut cx, a, angle, 4.0, 0.5));
    // x5 = 2.0, x4 = 1.0, x7 = 1.4, x6 = 0.7.
    assert_eq!(rates(&mut w, 1.6), (0.0, 0.0), "past +0x10");
    let (first, second) = rates(&mut w, 1.2);
    assert_eq!((first, second), (1.0, 0.7), "past +0xc");
    let (first, second) = rates(&mut w, 0.25);
    assert_eq!((first, second), (2.0, 1.4 * 1.0));
    let (first, second) = rates(&mut w, 0.7);
    near(first, 1.6);
    near(second, 1.05);
}

#[test]
fn an_angle_out_of_bounds_gives_no_rates() {
    let mut w = World::new();
    let a = w.actor();
    w.character(a, &RATES);
    let n = [1.0, 0.0, 0.0];
    let run = |w: &mut World, w3: [f32; 3]| with_cx!(*w, cx, actor_visibility_test_frustum(&mut cx, a, n, [1.0, 0.0, 0.0], [0.0; 3], w3, 4.0, 0.5));
    // w . n = 0: the angle is zero; the second angle too: the first rate is x5 = 2.0 and the second x7 = 1.4.
    let (first, second) = run(&mut w, [0.0, 1.0, 0.0]);
    near(first, 2.0);
    near(second, 1.4);
    // w . n = 1 against a root of 1: the angle is pi/4, above pi/6.
    assert_eq!(run(&mut w, [1.0, 0.0, 0.0]), (0.0, 0.0));
    // Minus pi/4 is the lower bound; below it (w . n = -2 against a root of 1) nothing.
    assert_eq!(run(&mut w, [-2.0, 0.0, 0.0]), (0.0, 0.0));
}

#[test]
fn a_look_is_by_the_distance_and_the_mode() {
    let mut w = World::new();
    let a = w.actor();
    w.character(a, &[(4, bits(10.0))]);
    let eye: Eye = [0; 14];
    let look = |w: &mut World, x: f32, selector: i8, mode: u16, seen: u32| {
        with_cx!(*w, cx, actor_visibility_at_point(&mut cx, a, [x, 0.0, 0.0], &eye, None, selector, mode, false, seen).await)
    };
    // The point is 3 away: near (7), so mode 0 gives 3 and mode 1 gives 1.
    assert_eq!(look(&mut w, 3.0, 2, 0, 0x9000), 3);
    assert_eq!(look(&mut w, 3.0, 2, 1, 0x9000), 1);
    // Beyond 36 squared, inside the near reach: 2.
    assert_eq!(look(&mut w, 6.5, 2, 0, 0x9000), 2);
    // Inside the far reach only.
    assert_eq!(look(&mut w, 9.0, 2, 0, 0x9000), 1);
    assert_eq!(w.probe.mem.get(&0x9000), None, "nothing was marked");
    // Out of reach: 0, and the byte is set.
    assert_eq!(look(&mut w, 12.0, 2, 0, 0x9000), 0);
    assert_eq!(w.probe.mem.get(&0x9000), Some(&1));
    // The selector scales the reach (0.3 and 0.7 of 10), and a mode past 1 sees nothing.
    assert_eq!(look(&mut w, 2.0, 0, 1, 0x9100), 1);
    assert_eq!(look(&mut w, 4.0, 0, 1, 0x9100), 0);
    assert_eq!(w.probe.mem.get(&0x9100), Some(&1));
    assert_eq!(look(&mut w, 6.0, 1, 1, 0x9200), 1);
    assert_eq!(look(&mut w, 3.0, 2, 2, 0x9200), 0);
    assert_eq!(w.probe.mem.get(&0x9200), None);
}

#[test]
fn an_actor_with_no_block_sees_nothing() {
    let mut w = World::new();
    let a = w.actor();
    let eye: Eye = [0; 14];
    assert_eq!(with_cx!(w, cx, actor_visibility_at_point(&mut cx, a, [1.0, 0.0, 0.0], &eye, None, 2, 0, false, 0).await), 0);
}

#[test]
fn the_far_reach_walks_the_targets_seats() {
    let mut w = World::new();
    let a = w.actor();
    w.character(a, &[(4, bits(10.0)), (8, 0x3f00_0000), (0xc, 0x3f80_0000), (0x10, 0x3fc0_0000), (0x14, 0x4000_0000)]);
    {
        // The actor's three vectors: u = (-1, 0, 0) (so its dot with the offset (-3, 0, 0) is 3), the others zero.
        let act = w.ai.actors.get_mut(a).expect("live");
        wr32(&mut act.bytes, 0x2a8, bits(-1.0));
    }
    let eye: Eye = [0; 14];
    let flagged = |w: &mut World| with_cx!(*w, cx, actor_visibility_at_point(&mut cx, a, [3.0, 0.0, 0.0], &eye, None, 2, 0, true, 0).await);
    // No target: the first answer only: the far 10 and near 7, as without the flag.
    assert_eq!(flagged(&mut w), 3);
    // A target vehicle with no seats: the same.
    let target = w.unit(VEHICLE);
    w.ai.actors.get_mut(a).expect("live").set_o26c(target);
    assert_eq!(flagged(&mut w), 3);
    // A seat with no occupant is skipped.
    w.put(DEF + 0x1c8, 1);
    assert_eq!(flagged(&mut w), 3);
    assert_eq!(w.calls(), Vec::<u32>::new(), "the seats and their occupants are Rust's");
}

#[test]
fn an_occupant_with_a_player_widens_the_far_reach_and_one_without_does_not() {
    let mut w = World::new();
    let a = w.actor();
    w.character(a, &[(4, bits(10.0)), (8, 0x3f00_0000), (0xc, 0x3f80_0000), (0x10, 0x3fc0_0000), (0x14, 0x4000_0000)]);
    // The actor's u = (1, 0, 0): its dot with the offset (-3, 0, 0) is -3, an angle past the block's
    // `+0x10`, so its own rates are 0 and it sees nothing.
    wr32(&mut w.ai.actors.get_mut(a).expect("live").bytes, 0x2a8, bits(1.0));
    let eye: Eye = [0; 14];
    let flagged = |w: &mut World| with_cx!(*w, cx, actor_visibility_at_point(&mut cx, a, [3.0, 0.0, 0.0], &eye, None, 2, 0, true, 0).await);
    let target = w.unit(VEHICLE);
    w.put(DEF + 0x1c8, 2);
    w.ai.actors.get_mut(a).expect("live").set_o26c(target);
    assert_eq!(flagged(&mut w), 0, "two empty seats");
    // An occupant facing (-1, 0, 0) in seat 1: its dot is 3, the angle 0, the far 10 and near 7.
    let rider = w.unit(BIPED);
    w.seat_in(rider, target, 1);
    for (at, v) in [(0x18c, -1.0), (0x190, 0.0), (0x194, 0.0)] {
        w.objects.get_mut(Handle::from_raw(rider)).expect("live").body[at..at + 4].copy_from_slice(&bits(v).to_le_bytes());
    }
    assert_eq!(flagged(&mut w), 0, "an occupant with no player (`+0x13c` none) is passed over");
    w.objects.get_mut(Handle::from_raw(rider)).expect("live").body[0x13c..0x140].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(flagged(&mut w), 3, "the occupant's rates are kept");
    // In a seat past the vehicle's count, or under another seat word, it is not found.
    w.put(DEF + 0x1c8, 1);
    assert_eq!(flagged(&mut w), 0);
    w.put(DEF + 0x1c8, 2);
    w.objects.get_mut(Handle::from_raw(rider)).expect("live").body[0x1fc..0x1fe].copy_from_slice(&2u16.to_le_bytes());
    assert_eq!(flagged(&mut w), 0, "in seat 2 of a vehicle of two it sits in no seat listed");
    w.objects.get_mut(Handle::from_raw(rider)).expect("live").body[0x1fc..0x1fe].copy_from_slice(&0u16.to_le_bytes());
    assert_eq!(flagged(&mut w), 3, "in seat 0 it is found again");
    assert_eq!(w.calls(), Vec::<u32>::new());
}

#[test]
fn a_track_refresh_asks_the_actors_view_and_looks() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(a, 1, 0);
    w.track(r);
    w.ai.actors.get_mut(a).expect("live").set_o7(1);
    w.ai.actors.get_mut(a).expect("live").set_other(77);
    w.answer(0x28fa60, |_| Ret::al(false));
    with_cx!(w, cx, force_prop_position_refresh(&mut cx, r, a).await);
    assert_eq!(w.calls(), vec![0x28fa60], "no view: no look");
    // With a view the look runs: an inactive actor does nothing more.
    w.ai.actors.get_mut(a).expect("live").set_o7(0);
    with_cx!(w, cx, force_prop_position_refresh(&mut cx, r, a).await);
    assert_eq!(w.calls(), vec![0x28fa60]);
}

#[test]
fn an_empty_actor_still_runs_its_prelude_and_counts() {
    let mut w = World::new();
    let a = w.actor();
    with_cx!(w, cx, actor_perception_update(&mut cx, a).await);
    assert!(w.calls().is_empty(), "265680 is a port now: no guest call");
    let act = w.ai.actors.get(a).expect("live");
    assert_eq!((act.o50(), act.o350()), (1, 1), "the floor is 1 and the count of ticks without state 6 goes up");
    // A count that is none stays none.
    w.ai.actors.get_mut(a).expect("live").set_o350(NONE);
    with_cx!(w, cx, actor_perception_update(&mut cx, a).await);
    assert_eq!(w.ai.actors.get(a).expect("live").o350(), NONE);
}

#[test]
fn a_notice_runs_the_slot_refresh_first() {
    let mut w = World::new();
    let a = w.actor();
    w.ai.actors.get_mut(a).expect("live").set_notice_b(1);
    with_cx!(w, cx, actor_perception_update(&mut cx, a).await);
    assert!(w.calls().is_empty(), "265680 is a port now: no guest call");
    assert_eq!(w.ai.actors.get(a).expect("live").slots_5c(), [NONE; 8]);
}

#[test]
fn a_state_one_reference_nobody_can_see_is_let_go_and_levels_up() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(a, 1, 0);
    with_cx!(w, cx, actor_perception_update(&mut cx, a).await);
    let rr = l2::prop_ref(&w.ai, r);
    assert_eq!(rr.o24(), 0, "25c820 clears the state");
    assert_eq!(rr.o0c(), 5, "kind 1's row adds 5");
    assert_eq!(w.ai.actors.get(a).expect("live").o50(), 5);
}

#[test]
fn the_target_reference_is_at_level_three_and_adds_twenty_five() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(a, 4, 0);
    {
        let rr = l2::prop_ref_mut(&mut w.ai, r);
        rr.set_o27(1);
        rr.set_o26(0);
    }
    w.ai.actors.get_mut(a).expect("live").set_o338(r);
    w.answer(0x28fa60, |_| Ret::al(false));
    with_cx!(w, cx, actor_perception_update(&mut cx, a).await);
    let rr = l2::prop_ref(&w.ai, r);
    assert_eq!(rr.o1a(), 3);
    assert_eq!(rr.o0c(), 5 + 0x19);
    assert_eq!(w.ai.actors.get(a).expect("live").o50(), 30);
}

#[test]
fn a_selected_actor_resets_one_references_level_once() {
    let mut w = World::new();
    let a = w.actor();
    let first = w.reference(a, 4, 0);
    let second = w.reference(a, 4, 0);
    for r in [first, second] {
        let rr = l2::prop_ref_mut(&mut w.ai, r);
        rr.set_o27(1);
        rr.set_o0c(3);
    }
    w.ai.actors.get_mut(a).expect("live").set_selected(1);
    // 0x50 is 0 (the floor): the head (second) is at 3 and resets; the first then takes the kind's 5.
    w.answer(0x28fa60, |_| Ret::al(false));
    with_cx!(w, cx, actor_perception_update(&mut cx, a).await);
    assert_eq!(l2::prop_ref(&w.ai, second).o0c(), 0);
    assert_eq!(l2::prop_ref(&w.ai, first).o0c(), 8);
}

#[test]
fn the_slots_keep_the_references_with_tracks_highest_level_first() {
    let mut w = World::new();
    let a = w.actor();
    let low = w.reference(a, 1, 2);
    let high = w.reference(a, 1, 9);
    let none = w.reference(a, 1, 0);
    for r in [low, high] {
        w.track(r);
    }
    w.ai.actors.get_mut(a).expect("live").set_slots_5c([low, NONE, high, NONE, NONE, NONE, NONE, 0xdead_beef]);
    with_cx!(w, cx, actor_acknowledged_props_update(&mut cx, a).await);
    let slots = w.ai.actors.get(a).expect("live").slots_5c();
    assert_eq!(slots[..2], [low, high], "the slots' references stay in the order the list put them");
    assert_eq!(slots[2], none, "a level-zero reference in the chain is listed too (only the slots' own need a level)");
    assert_eq!(slots[3..], [NONE; 5]);
    assert_eq!(l2::prop_ref(&w.ai, low).o1a(), 2);
    assert_eq!(l2::prop_ref(&w.ai, high).o1a(), 9);
    assert_ne!(l2::prop_ref(&w.ai, none).track(), NONE);
    // The marks flag is off again.
    assert_eq!(w.probe.mem.get(&0x4d_e2f8), Some(&0));
}

#[test]
fn a_reference_in_the_chain_with_no_track_is_given_one() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(a, 1, 4);
    with_cx!(w, cx, actor_acknowledged_props_update(&mut cx, a).await);
    let track = l2::prop_ref(&w.ai, r).track();
    assert_ne!(track, NONE);
    assert_eq!(w.ai.actors.get(a).expect("live").slots_5c()[0], r);
    assert_eq!(w.ai.actors.get(a).expect("live").slots_5c()[1..], [NONE; 7]);
    // The track starts as `25c570` makes one.
    let t = l2::track(&w.ai, track);
    assert_eq!(rd32(&t.bytes, 0x44), NONE);
    assert_eq!(t.bytes[0x64], 1);
    assert_eq!(rd16(&t.bytes, 0x58), 0xffff);
}

#[test]
fn a_slot_with_a_dead_reference_or_no_track_is_cleared() {
    let mut w = World::new();
    let a = w.actor();
    let r = w.reference(a, 0, 4);
    // The reference holds no track; a salt that is not the reference's names a dead one.
    w.ai.actors.get_mut(a).expect("live").set_slots_5c([r, r ^ 0x0001_0000, NONE, NONE, NONE, NONE, NONE, NONE]);
    with_cx!(w, cx, actor_acknowledged_props_update(&mut cx, a).await);
    assert_eq!(w.ai.actors.get(a).expect("live").slots_5c(), [NONE; 8]);
}

#[test]
fn a_full_list_lets_the_rest_go() {
    let mut w = World::new();
    let a = w.actor();
    let mut refs = Vec::new();
    for level in 1..=10i16 {
        let r = w.reference(a, 1, level);
        w.track(r);
        refs.push(r);
    }
    with_cx!(w, cx, actor_acknowledged_props_update(&mut cx, a).await);
    let slots = w.ai.actors.get(a).expect("live").slots_5c();
    // The eight highest levels (10 down to 3) are kept, each with its track.
    let kept: Vec<i16> = slots.iter().map(|&r| l2::prop_ref(&w.ai, r).o1a()).collect();
    assert_eq!(kept, vec![10, 9, 8, 7, 6, 5, 4, 3]);
    // The two lowest let go of their tracks, their states and their rates.
    for r in [refs[0], refs[1]] {
        let rr = l2::prop_ref(&w.ai, r);
        assert_eq!((rr.track(), rr.o24()), (NONE, 0));
    }
}
