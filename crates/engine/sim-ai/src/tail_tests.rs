//! Unit tests of lane 7's ports (`top_tail`, `actor_tail`): each runs the port on a store it builds and
//! reads the store and the calls it makes out through a probing host.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_objects::ObjectRecord;
use sim_world::{Handle, Rng, Tick};

use crate::actor_tail;
use crate::cx::{AiCx, Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::records::{Actor, CommandScript};
use crate::store::Ai;
use crate::tags::{AiTags, StyleTag};
use crate::tags_l2::{CHAR_BLOCKS, CharImage, RawBlock};
use crate::top_tail::{self, NoiseRules};
use crate::x::{Host, HostFuture, Stores};

const NONE: u32 = u32::MAX;
const CHAR: u32 = 0xe001_0007;
const PARENT: u32 = 0xe001_0008;
const STYLE: u32 = 0xe003_0005;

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

    fn object(&mut self, kind: u8) -> Handle {
        let mut body = vec![0u8; 0x400];
        body[0xaa] = kind;
        body[0x14..0x18].copy_from_slice(&NONE.to_le_bytes());
        body[0x12c..0x130].copy_from_slice(&NONE.to_le_bytes());
        body[0xc..0x10].copy_from_slice(&NONE.to_le_bytes());
        body[0x10..0x14].copy_from_slice(&NONE.to_le_bytes());
        let record = ObjectRecord { kind, body_size: 0x400, body, ..ObjectRecord::default() };
        self.objects.alloc(record).expect("room")
    }

    fn set_u32(&mut self, object: Handle, at: usize, v: u32) {
        let o = self.objects.get_mut(object).expect("live");
        o.body[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn u32_at(&self, object: Handle, at: usize) -> u32 {
        let o = self.objects.get(object).expect("live");
        u32::from_le_bytes(o.body[at..at + 4].try_into().expect("four bytes"))
    }

    fn i16_at(&self, object: Handle, at: usize) -> i16 {
        let o = self.objects.get(object).expect("live");
        i16::from_le_bytes([o.body[at], o.body[at + 1]])
    }

    fn actor(&mut self, character: u32) -> Handle {
        let h = self.ai.actors.alloc(Actor::default()).expect("room");
        let a = self.ai.actors.get_mut(h).expect("live");
        a.set_character(character);
        a.set_command_script(NONE);
        a.set_squad(NONE);
        a.set_o26c(NONE);
        h
    }

    /// The character `CHAR` has `count` elements of `stride` bytes at the block `off`, element `i` filled with `i + 1`.
    fn character(&mut self, tag: u32, parent: u32, off: u32, count: i32) {
        let mut blocks = BTreeMap::new();
        for &(o, stride) in CHAR_BLOCKS {
            let n = if o == off { count } else { 0 };
            let data = if o == off { (0..n as usize * stride as usize).map(|i| (i / stride as usize + 1) as u8).collect() } else { Vec::new() };
            blocks.insert(o, RawBlock { count: n, stride, data });
        }
        let lane2 = std::mem::take(&mut self.tags.l2).with_char(tag, CharImage { parent, blocks });
        self.tags.l2 = lane2;
    }

    /// The actor's command script names a style whose pick bytes are `picks`.
    fn style(&mut self, actor: Handle, picks: [u8; 8]) {
        self.tags = std::mem::take(&mut self.tags).with_styles(Vec::new(), Vec::new(), vec![(STYLE, StyleTag { picks, ..StyleTag::default() })]);
        let mut script = CommandScript::default();
        script.set_style_set(1);
        script.set_style_tag(STYLE);
        let s = self.ai.command_scripts.alloc(script).expect("room");
        self.ai.actors.get_mut(actor).expect("live").set_command_script(s.raw());
    }

    fn words(&self, call: usize) -> [u32; 48] {
        {
            let words = &self.probe.calls[call].1.mem[0].as_ref().expect("a block").words;
            let mut out = [0u32; 48];
            out[..words.len().min(48)].copy_from_slice(&words[..words.len().min(48)]);
            out
        }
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
        game.inputs.engine = Some(sim_game::engine::Env::default());
        let nav = Nav::default();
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

fn ring_entry(w: &World, slot: usize) -> [u8; 0x18] {
    w.ai.globals.noise_ring()[slot * 0x18..slot * 0x18 + 0x18].try_into().expect("an entry")
}

fn f32_at(e: &[u8; 0x18], at: usize) -> f32 {
    f32::from_le_bytes(e[at..at + 4].try_into().expect("four bytes"))
}

fn noise(w: &mut World, object: Handle, x: f32, kind: i16, weight: i16) {
    with_cx!(*w, cx, top_tail::ai_handle_spatial_effect(&mut cx, object.raw(), [x, 0.0, 0.0], kind, weight).await)
}

#[test]
fn a_first_noise_makes_an_entry_and_is_told() {
    let mut w = World::new();
    let o = w.object(0);
    noise(&mut w, o, 1.5, 3, 2);
    assert_eq!((w.ai.globals.noise_head(), w.ai.globals.noise_tail()), (0, 1));
    let e = ring_entry(&w, 0);
    assert_eq!(i16::from_le_bytes([e[0], e[1]]), 3);
    assert_eq!(i16::from_le_bytes([e[2], e[3]]), 2);
    assert_eq!(i16::from_le_bytes([e[4], e[5]]), 1);
    assert_eq!(f32_at(&e, 8), 1.5);
    assert_eq!(i32::from_le_bytes(e[0x14..0x18].try_into().unwrap()), 100);
    assert_eq!(w.probe.calls.len(), 1);
    let (addr, args) = w.probe.calls[0].clone();
    assert_eq!(addr, 0x1fbac0);
    assert_eq!((args.stack[0], args.stack[1], args.stack[2], args.stack[3]), (NONE, o.raw(), 3, 1));
    let words = w.words(0);
    assert_eq!((words[0], words[1], words[5]), (3 | (2 << 16), 1, 100));
}

#[test]
fn a_near_repeat_is_averaged_in_and_not_told_again() {
    let mut w = World::new();
    let o = w.object(0);
    noise(&mut w, o, 0.0, 3, 2);
    noise(&mut w, o, 0.5, 3, 2);
    assert_eq!((w.ai.globals.noise_head(), w.ai.globals.noise_tail()), (0, 1));
    let e = ring_entry(&w, 0);
    assert_eq!(i16::from_le_bytes([e[4], e[5]]), 2);
    assert_eq!(f32_at(&e, 8), 0.25);
    assert_eq!(w.probe.calls.len(), 1, "a noise heard within the second is not told again");
}

#[test]
fn a_repeat_after_the_second_takes_the_position_and_is_told() {
    let mut w = World::new();
    let o = w.object(0);
    noise(&mut w, o, 0.0, 3, 2);
    w.tick = 140;
    noise(&mut w, o, 0.5, 3, 2);
    let e = ring_entry(&w, 0);
    assert_eq!(f32_at(&e, 8), 0.5);
    assert_eq!(w.probe.calls.len(), 2);
}

#[test]
fn another_kind_or_a_far_noise_is_another_entry() {
    let mut w = World::new();
    let o = w.object(0);
    noise(&mut w, o, 0.0, 3, 2);
    noise(&mut w, o, 0.0, 4, 2);
    noise(&mut w, o, 5.0, 3, 2);
    assert_eq!((w.ai.globals.noise_head(), w.ai.globals.noise_tail()), (0, 3));
    assert_eq!(w.probe.calls.len(), 3);
}

#[test]
fn an_old_entry_is_forgotten_and_its_slot_reused() {
    let mut w = World::new();
    let o = w.object(0);
    noise(&mut w, o, 0.0, 3, 2);
    w.tick = 500;
    noise(&mut w, o, 0.0, 3, 2);
    let first = ring_entry(&w, 0);
    assert_eq!(i16::from_le_bytes([first[0], first[1]]), -1);
    assert_eq!((w.ai.globals.noise_head(), w.ai.globals.noise_tail()), (1, 2));
    assert_eq!(i32::from_le_bytes(ring_entry(&w, 1)[0x14..0x18].try_into().unwrap()), 500);
}

#[test]
fn the_ring_drops_its_oldest_entry_when_full() {
    let mut w = World::new();
    let o = w.object(0);
    let rules = NoiseRules { capacity: 3, ..NoiseRules::RETAIL };
    for i in 0..3 {
        with_cx!(w, cx, top_tail::f1ca690_with(&mut cx, &rules, o.raw(), [10.0 * i as f32, 0.0, 0.0], 3, 2).await);
    }
    // The third entry's tail met the head: the head moved on.
    assert_eq!((w.ai.globals.noise_head(), w.ai.globals.noise_tail()), (1, 0));
}

#[test]
fn no_noise_with_the_ai_off_or_no_weight() {
    let mut w = World::new();
    let o = w.object(0);
    noise(&mut w, o, 0.0, 3, 0);
    w.ai.globals.set_enabled(0);
    noise(&mut w, o, 0.0, 3, 2);
    assert_eq!(w.ai.globals.noise_tail(), 0);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_value_notice_is_stored_and_tells_the_object_once_a_second() {
    let mut w = World::new();
    let o = w.object(0);
    with_cx!(w, cx, top_tail::ai_handle_unit_effect(&mut cx, o.raw(), 5, 1).await);
    assert_eq!((w.i16_at(o, 0x13a), w.u32_at(o, 0x144)), (5, 100));
    assert_eq!(w.words(0)[0], 5 | (1 << 16));
    with_cx!(w, cx, top_tail::ai_handle_unit_effect(&mut cx, o.raw(), 5, 1).await);
    assert_eq!(w.probe.calls.len(), 1, "the same value inside the second is held");
    w.tick = 131;
    with_cx!(w, cx, top_tail::ai_handle_unit_effect(&mut cx, o.raw(), 5, 1).await);
    assert_eq!(w.probe.calls.len(), 2);
    with_cx!(w, cx, top_tail::ai_handle_unit_effect(&mut cx, o.raw(), 9, 1).await);
    assert_eq!(w.probe.calls.len(), 3, "a higher value is told at once");
    with_cx!(w, cx, top_tail::ai_handle_unit_effect(&mut cx, o.raw(), 12, 0).await);
    assert_eq!(w.probe.calls.len(), 3, "no weight, no notice");
}

#[test]
fn a_vehicle_tells_its_biped_children() {
    let mut w = World::new();
    let v = w.object(1);
    let c = w.object(0);
    let other = w.object(6);
    w.set_u32(v, 0x10, other.raw());
    w.set_u32(other, 0xc, c.raw());
    with_cx!(w, cx, top_tail::ai_handle_unit_effect(&mut cx, v.raw(), 5, 1).await);
    assert_eq!(w.probe.calls.len(), 1);
    assert_eq!(w.probe.calls[0].1.stack[1], c.raw());
}

#[test]
fn the_scratch_pool_lays_out_hands_out_and_tears_down() {
    let mut w = World::new();
    w.probe.write_mem(0x510c44, &0x1000u32.to_le_bytes());
    let a = with_cx!(w, cx, top_tail::ai_scratch_allocate(&mut cx).await);
    let b = with_cx!(w, cx, top_tail::ai_scratch_allocate(&mut cx).await);
    let c = with_cx!(w, cx, top_tail::ai_scratch_allocate(&mut cx).await);
    assert_eq!((a, b, c), (0x1000, 0x1000 + 0x22974, 0));
    assert_eq!(w.probe.mem.get(&0x510c48), Some(&1));
    with_cx!(w, cx, top_tail::ai_scratch_free(&mut cx, a).await);
    assert!(w.ai.scratch.ready);
    assert_eq!(with_cx!(w, cx, top_tail::ai_scratch_allocate(&mut cx).await), a);
    with_cx!(w, cx, top_tail::ai_scratch_free(&mut cx, a).await);
    with_cx!(w, cx, top_tail::ai_scratch_free(&mut cx, b).await);
    assert!(!w.ai.scratch.ready);
    assert_eq!(w.probe.mem.get(&0x510c48), Some(&0));
}

#[test]
fn an_object_without_a_parent_is_noticed_at_its_own_position() {
    let mut w = World::new();
    let o = w.object(6);
    w.set_u32(o, 0xb4, NONE);
    for (i, v) in [1.0f32, 2.0, 3.0].iter().enumerate() {
        w.set_u32(o, 0x30 + 4 * i, v.to_bits());
    }
    let p = with_cx!(w, cx, top_tail::ai_get_center_of_mass(&mut cx, o.raw()).await);
    assert_eq!(p, [1.0, 2.0, 3.0]);
    assert!(w.probe.calls.is_empty());
}

#[test]
fn a_notice_forwards_only_with_the_ai_on() {
    let mut w = World::new();
    let actor = w.actor(CHAR);
    let unit = w.object(0);
    w.ai.actors.get_mut(actor).unwrap().set_unit(unit.raw());
    let first = w.object(2);
    let second = w.object(2);
    w.set_u32(first, 0, 7);
    w.set_u32(second, 0, 8);
    w.tags = w.tags.with_definition_f238(7, 1.0).with_definition_f238(8, 2.0);
    w.probe.write_mem(0x4e8c24, &0x1000u32.to_le_bytes());
    w.probe.write_mem(0x1044, &0x2000u32.to_le_bytes());
    w.probe.write_mem(0x2000 + 3 * 0x21c + 0x2c, &0x1234u32.to_le_bytes());
    for (from, to, kind) in [(first, second, 0xbc), (second, first, 0xbd), (first, first, 0xbe)] {
        with_cx!(w, cx, top_tail::ai_handle_weapon_trade(&mut cx, 0xabcd_0003, actor.raw(), from.raw(), to.raw()).await);
        let (addr, args) = w.probe.calls.last().unwrap();
        assert_eq!(*addr, 0x20ba60);
        assert_eq!(&args.stack[..6], &[kind, unit.raw(), 0x1234, NONE, NONE, 0]);
    }
    w.ai.actors.get_mut(actor).unwrap().set_unit(NONE);
    with_cx!(w, cx, top_tail::ai_handle_weapon_trade(&mut cx, 3, actor.raw(), NONE, NONE).await);
    w.ai.globals.set_enabled(0);
    with_cx!(w, cx, top_tail::ai_handle_weapon_trade(&mut cx, 1, 2, 3, 4).await);
    with_cx!(w, cx, top_tail::ai_handle_projectile_impact(&mut cx, 1, 2).await);
    assert_eq!(w.probe.calls.len(), 3);
}

#[test]
fn the_character_block_a_style_picks() {
    let mut w = World::new();
    w.character(CHAR, NONE, 0x84, 3);
    let a = w.actor(CHAR);
    // No style: the first element.
    let e = with_cx!(w, cx, actor_tail::character_definition_evasion_multi_properties_get(&mut cx, a)).expect("a block");
    assert_eq!((e.len(), e[0], e[0x13]), (0x14, 1, 1));
    // The style's byte 3: element 2.
    w.style(a, [3, 0, 0, 0, 0, 0, 0, 0]);
    let e = with_cx!(w, cx, actor_tail::character_definition_evasion_multi_properties_get(&mut cx, a)).expect("a block");
    assert_eq!(e[0], 3);
    // A zero byte falls back to the word `+0x24` (zero here); a pick past the count is the first element.
    w.style(a, [9, 0, 0, 0, 0, 0, 0, 0]);
    let e = with_cx!(w, cx, actor_tail::character_definition_evasion_multi_properties_get(&mut cx, a)).expect("a block");
    assert_eq!(e[0], 1);
    // Another style byte picks another block: this character has none at `+0x8c`.
    assert_eq!(with_cx!(w, cx, actor_tail::character_definition_cover_multi_properties_get(&mut cx, a)), None);
}

#[test]
fn a_pick_below_the_block_stops_by_name() {
    let mut w = World::new();
    w.character(CHAR, NONE, 0x84, 3);
    let a = w.actor(CHAR);
    w.style(a, [0x80, 0, 0, 0, 0, 0, 0, 0]);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| with_cx!(w, cx, actor_tail::character_definition_evasion_multi_properties_get(&mut cx, a))));
    assert!(r.is_err());
}

#[test]
fn a_character_of_none_has_no_block() {
    let mut w = World::new();
    let a = w.actor(NONE);
    assert_eq!(with_cx!(w, cx, actor_tail::character_definition_evasion_multi_properties_get(&mut cx, a)), None);
    assert_eq!(with_cx!(w, cx, actor_tail::character_definition_look_properties_get(&mut cx, NONE)), None);
    assert_eq!(with_cx!(w, cx, actor_tail::actor_perception_properties_get(&mut cx, a)), None);
    assert_eq!(with_cx!(w, cx, actor_tail::character_firing_pattern_properties_get(&mut cx, a, 1)), None);
    assert_eq!(with_cx!(w, cx, actor_tail::character_vehicle_properties_get(&mut cx, a, 1)), None);
}

#[test]
fn a_block_is_found_up_the_parent_chain() {
    let mut w = World::new();
    w.character(CHAR, PARENT, 0x54, 0);
    w.character(PARENT, NONE, 0x54, 2);
    let e = with_cx!(w, cx, actor_tail::character_definition_look_properties_get(&mut cx, CHAR)).expect("the parent's block");
    assert_eq!((e.len(), e[0]), (0x50, 1));
}

#[test]
fn the_mode_block_is_picked_by_the_actors_state() {
    let mut w = World::new();
    w.character(CHAR, NONE, 0x4c, 4);
    let a = w.actor(CHAR);
    let pick = |w: &mut World| with_cx!(*w, cx, actor_tail::actor_perception_properties_get(&mut cx, a)).expect("a block")[0];
    // Level 0 or 1 with more than three elements: element 3 (byte 4).
    assert_eq!(pick(&mut w), 4);
    w.ai.actors.get_mut(a).unwrap().set_level2(1);
    assert_eq!(pick(&mut w), 4);
    // Level 2, no flag: element 0 (byte 1).
    w.ai.actors.get_mut(a).unwrap().set_level2(2);
    assert_eq!(pick(&mut w), 1);
    w.ai.actors.get_mut(a).unwrap().set_level2(4);
    assert_eq!(pick(&mut w), 3);
    w.ai.actors.get_mut(a).unwrap().set_o26c(7);
    assert_eq!(pick(&mut w), 2);
}

#[test]
fn a_keyed_block_hands_a_miss_on_to_the_parent() {
    let mut w = World::new();
    w.character(PARENT, NONE, 0xd4, 2);
    w.character(CHAR, PARENT, 0xd4, 0);
    // Parent elements: bytes all 1 (key 0x01010101) and all 2 (key 0x02020202).
    let a = w.actor(CHAR);
    let e = with_cx!(w, cx, actor_tail::character_firing_pattern_properties_get(&mut cx, a, 0x0202_0202)).expect("the second element");
    assert_eq!((e.len(), e[0]), (0x10, 2));
    assert_eq!(with_cx!(w, cx, actor_tail::character_firing_pattern_properties_get(&mut cx, a, 7)), None);
}

fn link(old: u8, object: u32) -> [u32; actor_tail::LINK_WORDS] {
    let mut l = [0u32; actor_tail::LINK_WORDS];
    l[0] = u32::from(old);
    l[1] = object;
    l
}

fn addrs(w: &World) -> Vec<u32> {
    w.probe.calls.iter().map(|c| c.0).collect()
}

#[test]
fn the_control_link_kinds_call_what_each_needs() {
    let mut w = World::new();
    let mut l = link(0, 0);
    l[5] = 9;
    with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 2).await);
    assert_eq!((l[0] as u8, l[4], l[5], l[6], l[7]), (2, 0, 0, 0, 0));
    assert!(addrs(&w).is_empty(), "kind 2 from none and kind 2's own init call nothing");

    let mut l = link(1, 0);
    with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 2).await);
    assert!(addrs(&w).is_empty(), "1 to 2 changes no attachment");

    let mut l = link(0, 0);
    with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 3).await);
    assert_eq!(addrs(&w), vec![0x1ec570, 0x1c3770]);
}

#[test]
fn ground_mode_resets_the_support_but_keeps_unused_words_and_padding() {
    let mut w = World::new();
    let mut l = link(0, 0);
    l[4..].fill(0xa5a5_a5a5);
    with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 1).await);
    assert!(addrs(&w).is_empty());
    let p = &l[4..];
    let one = 1f32.to_bits();
    assert_eq!(l[0], 1);
    assert_eq!(&p[..9], &[0, 0, 0, NONE, 0xa5a5_a5a5, 0xa5a5_a5a5, 0xa5a5_a5a5, NONE, NONE]);
    assert_eq!(&p[9..22], &[one, one, 0, 0, 0, one, 0, 0, 0, one, 0, 0, 0]);
    assert_eq!(&p[22..29], &[NONE, NONE, 0xa500_ffff, 0, 0, one, 0]);
    assert!(p[29..].iter().all(|&word| word == 0xa5a5_a5a5));
}

#[test]
fn a_position_kind_releases_the_old_payload_and_takes_the_object_position() {
    // The object has no parent: its position is read from its body, not through the guest.
    const AT: [f32; 3] = [4.5, -1.25, 9.0];
    let place = |w: &mut World, o: Handle| {
        for (i, v) in AT.into_iter().enumerate() {
            w.set_u32(o, 0x64 + 4 * i, v.to_bits());
        }
    };
    let mut w = World::new();
    let o = w.object(0);
    place(&mut w, o);
    let mut l = link(4, o.raw());
    l[4..].fill(0xface_cafe);
    with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 5).await);
    assert_eq!(addrs(&w), vec![0x1fc350, 0x1c3770]);
    assert_eq!(&l[4..7], &AT.map(f32::to_bits));
    assert_eq!(&l[7..13], &[0; 6]);
    assert_eq!(&l[13..16], &[NONE, 0xface_0001, 0xface_cafe]);

    let mut w = World::new();
    let o = w.object(0);
    place(&mut w, o);
    let mut l = link(5, o.raw());
    with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 5).await);
    assert_eq!(addrs(&w), vec![0x1fc350], "the same kind tells nothing");
    assert_eq!(l[14], 1);
    with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 4).await);
    assert_eq!(l[14], 0);
    assert_eq!(addrs(&w), vec![0x1fc350, 0x1fc350, 0x1c3770]);
}

/// A new kind outside the init table is a gap (a panic under `H2_GAPS=panic`): the kind is stored and
/// no payload is made.
#[test]
fn a_new_kind_outside_the_init_table_is_a_gap_and_makes_no_payload() {
    let mut w = World::new();
    let mut l = link(0, 0);
    if logging::gap::panics() {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 7).await)));
        assert!(r.is_err());
    }
    let mut l = link(0, 0);
    logging::gap::carry_on(|| with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 7).await));
    assert_eq!(l[0] as u8, 7);
    assert!(addrs(&w).is_empty());
}

/// An old kind of 7 to 12 runs past the release table into the init table (`1e54e1`): kind 9 makes
/// kind 3's payload (`1ec570`) and the link keeps kind 9.
#[test]
fn an_old_kind_past_the_release_table_runs_an_init_row() {
    let mut w = World::new();
    let mut l = link(9, 0);
    logging::gap::carry_on(|| with_cx!(w, cx, actor_tail::f1e54d0(&mut cx, &mut l, 2).await));
    assert_eq!(l[0] as u8, 9, "the jump lands on the tail with the kind unchanged");
    assert_eq!(addrs(&w), vec![0x1ec570]);
}

#[test]
fn a_kind_past_the_team_table_reads_the_guest_memory_after_it() {
    // 25bf10 indexes the table at 0x471088 by the other actor's kind with no bound: kind 18 reads the
    // pointer at 0x4710d0, and the row's word +6 there is compared with the actor's kind.
    let mut w = World::new();
    let (a, b) = (w.actor(0), w.actor(0));
    w.ai.actors.get_mut(a).expect("live").set_o4(5);
    w.ai.actors.get_mut(b).expect("live").set_o4(18);
    w.probe.write_mem(0x471088 + 18 * 4, &0x5000u32.to_le_bytes());
    w.probe.write_mem(0x5006, &5i16.to_le_bytes());
    with_cx!(w, cx, crate::perception::actor_stimulus_prop_just_killed(&mut cx, a, NONE, b).await);
    assert_eq!(w.ai.actors.get(b).unwrap().bytes[0x1c4], 0x3e);
}

#[test]
fn the_location_plane_test_gets_its_point_in_edi() {
    use crate::entry::{Reg, Slot};
    let mut w = World::new();
    let place = crate::x::coll::Location { leaf: 1, cluster: 2, bsp: 0 };
    with_cx!(w, cx, crate::x::coll::scenario_location_underwater(&mut cx, place, [1.0, 2.0, 3.0], 0).await);
    let mem = &w.probe.calls[0].1.mem;
    let point = mem.iter().flatten().find(|m| m.at == Slot::Reg(Reg::Edi)).expect("edi points at the point");
    assert_eq!(point.words, vec![1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits()]);
}

/// `263ed0` takes the actor's range from the character tags (`1e51a0`'s port), not a guest call, and
/// both its cluster lookups (`11bf30`) are calls that move no store: perception asks them for every
/// actor and everything it notices.
#[test]
fn perception_reads_the_range_from_the_tags_and_moves_no_store_for_the_cluster_lookups() {
    let mut w = World::new();
    w.character(CHAR, NONE, 0x4c, 1);
    let a = w.actor(CHAR);
    let mut eye = [0u32; 14];
    eye[10] = 3;
    let target = crate::x::coll::Location { leaf: 7, cluster: 4, bsp: 0 };
    let r = with_cx!(w, cx, crate::perception::actor_audibility_at_point(&mut cx, a, [1000.0, 0.0, 0.0], &eye, target, 2, 0).await);
    assert_eq!(r, 0, "a point far past the range is not noticed");
    let addrs: Vec<u32> = w.probe.calls.iter().map(|(addr, _)| *addr).collect();
    assert!(!addrs.contains(&0x1e51a0), "the range is the port's, no guest call: {addrs:x?}");
    let lookups: Vec<&Args> = w.probe.calls.iter().filter(|(addr, _)| *addr == 0x11bf30).map(|(_, args)| args).collect();
    assert_eq!(lookups.len(), 2, "the eye's and the target's cluster: {addrs:x?}");
    assert!(lookups.iter().all(|args| args.storeless));
}
