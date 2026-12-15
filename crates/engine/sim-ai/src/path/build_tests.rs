//! Unit tests of [`super`] (`path::build`): a guest of bytes, answers for the callouts and the guest's records.

use std::collections::HashMap;

use sim_world::{Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::path::block_on;
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};

type Answer = Box<dyn FnMut(u32, &mut Args) -> Ret + Send>;

/// The guest: its memory, the calls that left the AI and how each is answered.
struct Guest {
    mem: HashMap<u32, u8>,
    calls: Vec<(u32, Args)>,
    answer: Answer,
}

impl Guest {
    fn new() -> Self {
        Self { mem: HashMap::new(), calls: Vec::new(), answer: Box::new(|_: u32, _: &mut Args| Ret::none()) }
    }

    fn put(&mut self, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().iter().enumerate() {
            self.mem.insert(at + i as u32, *b);
        }
    }

    fn put16(&mut self, at: u32, v: u16) {
        for (i, b) in v.to_le_bytes().iter().enumerate() {
            self.mem.insert(at + i as u32, *b);
        }
    }

    fn putf(&mut self, at: u32, v: f32) {
        self.put(at, v.to_bits());
    }

    fn word(&self, at: u32) -> u32 {
        let b = |i: u32| self.mem.get(&(at + i)).copied().unwrap_or(0);
        u32::from_le_bytes([b(0), b(1), b(2), b(3)])
    }

    fn byte(&self, at: u32) -> u8 {
        self.mem.get(&at).copied().unwrap_or(0)
    }
}

impl Host for Guest {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push((addr, args.clone()));
        let ret = (self.answer)(addr, args);
        Box::pin(async move { ret })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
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
    nav: Nav,
    players: Players,
    game: Game,
    guest: Guest,
}

fn world() -> World {
    World {
        ai: Ai::new(),
        objects: Objects::default(),
        rng: Rng::new(1),
        tags: AiTags::default(),
        nav: Nav::default(),
        players: Players::default(),
        game: Game::default(),
        guest: Guest::new(),
    }
}

macro_rules! cx {
    ($w:expr) => {
        AiCx {
            ai: &mut $w.ai,
            objects: &mut $w.objects,
            players: &$w.players,
            game: &$w.game,
            rng: &mut $w.rng,
            tick: Tick::new(0, 30),
            tags: &$w.tags,
            nav: &$w.nav,
            host: &mut $w.guest,
        }
    };
}

const GLOBALS: u32 = 0x1000;
const TABLE: u32 = 0x2000;

/// The globals' table with `count` rows; the tests put the numbers.
fn table(w: &mut World, count: u32) {
    w.guest.put(TABLE_AT, GLOBALS);
    w.guest.put(GLOBALS + 0xc8, count);
    w.guest.put(GLOBALS + 0xcc, TABLE);
}

fn vec3_at(w: &mut World, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        w.guest.putf(at + 4 * i as u32, c);
    }
}

#[test]
fn the_kinds_limit_comes_from_the_table() {
    let mut w = world();
    table(&mut w, 6);
    w.guest.putf(TABLE + 0x80 + 8, 7.5);
    assert_eq!(f26f290(&mut cx!(w), 2), 7.5);
    assert_eq!(f26f290(&mut cx!(w), 6), 0.0);
    assert_eq!(f26f290(&mut cx!(w), -1), 0.0);
    table(&mut w, 0);
    assert_eq!(f26f290(&mut cx!(w), 2), 0.0);
    w.guest.put(TABLE_AT, 0);
    assert_eq!(f26f290(&mut cx!(w), 2), 0.0);
}

#[test]
fn a_band_test_holds_the_height_difference_to_the_flagged_kinds_pair() {
    let mut w = world();
    table(&mut w, 6);
    // Kind 1 of the high flags: the pair at 0xb0 + 8.
    w.guest.putf(TABLE + 0xb8, -1.0);
    w.guest.putf(TABLE + 0xbc, 2.0);
    // The record's flags: bit 11 is kind 1.
    w.guest.put(0x3004, 1 << 11);
    vec3_at(&mut w, 0x4000, [0.0, 0.0, 5.0]);
    vec3_at(&mut w, 0x4100, [0.0, 0.0, 4.0]);
    assert!(f26f2d0(&mut cx!(w), 0x3000, 0x4000, 0x4100));
    vec3_at(&mut w, 0x4100, [0.0, 0.0, 1.0]);
    assert!(!f26f2d0(&mut cx!(w), 0x3000, 0x4000, 0x4100));
    // The ends are in; a flag that is not set is not looked at.
    vec3_at(&mut w, 0x4100, [0.0, 0.0, 3.0]);
    assert!(f26f2d0(&mut cx!(w), 0x3000, 0x4000, 0x4100));
    w.guest.put(0x3004, 0);
    assert!(!f26f2d0(&mut cx!(w), 0x3000, 0x4000, 0x4100));
    // The low flags use the pair at +0xe0 for kinds 0 and 1.
    w.guest.putf(TABLE + 0xe0, 0.0);
    w.guest.putf(TABLE + 0xe4, 1.5);
    w.guest.put(0x3004, 1);
    vec3_at(&mut w, 0x4100, [0.0, 0.0, 4.0]);
    assert!(f26f360(&mut cx!(w), 0x3000, 0x4000, 0x4100));
    vec3_at(&mut w, 0x4100, [0.0, 0.0, 2.0]);
    assert!(!f26f360(&mut cx!(w), 0x3000, 0x4000, 0x4100));
}

#[test]
fn a_plane_faces_up_past_point_nine_five() {
    let mut w = world();
    vec3_at(&mut w, 0x5000 + 0x3c, [0.0, 0.0, 1.0]);
    assert!(f26f8f0(&mut cx!(w), 0x5000));
    vec3_at(&mut w, 0x5000 + 0x3c, [0.0, 0.0, 0.95]);
    assert!(!f26f8f0(&mut cx!(w), 0x5000));
    vec3_at(&mut w, 0x5000 + 0x3c, [1.0, 0.0, 0.0]);
    assert!(!f26f8f0(&mut cx!(w), 0x5000));
}

fn segment(origin: [f32; 3], dir: [f32; 3], len: f32) -> [u32; RECORD] {
    let mut r = [0u32; RECORD];
    for i in 0..3 {
        r[0x60 / 4 + i] = origin[i].to_bits();
        r[0x54 / 4 + i] = dir[i].to_bits();
        r[0x3c / 4 + i] = fp::UP[i].to_bits();
    }
    r[0x6c / 4] = len.to_bits();
    r
}

#[test]
fn the_nearest_segment_point_is_clamped_and_kept_a_step_from_the_ends() {
    let seg = segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 10.0);
    assert_eq!(segment_point(&seg, [4.0, 2.0, 0.0], 1.0), [4.0, 0.0, 0.0]);
    // Before the start: the step in; past the end: the step back.
    assert_eq!(segment_point(&seg, [-3.0, 2.0, 0.0], 1.0), [1.0, 0.0, 0.0]);
    assert_eq!(segment_point(&seg, [30.0, 2.0, 0.0], 1.0), [9.0, 0.0, 0.0]);
    // A segment no longer than two steps is only clamped.
    let short = segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 1.5);
    assert_eq!(segment_point(&short, [-3.0, 0.0, 0.0], 1.0), [0.0, 0.0, 0.0]);
    assert_eq!(segment_point(&short, [30.0, 0.0, 0.0], 1.0), [1.5, 0.0, 0.0]);
    // No length: the record's own point.
    let none = segment([5.0, 6.0, 7.0], [1.0, 0.0, 0.0], 0.0);
    assert_eq!(segment_point(&none, [0.0, 0.0, 0.0], 1.0), [5.0, 6.0, 7.0]);
}

#[test]
fn the_segment_function_writes_the_point_into_the_guest() {
    let mut w = world();
    let seg = segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 10.0);
    for (i, v) in seg.iter().enumerate() {
        w.guest.put(0x6000 + 4 * i as u32, *v);
    }
    vec3_at(&mut w, 0x7000, [4.0, 2.0, 0.0]);
    assert!(f270130(&mut cx!(w), 0x6000, 0x7100, 0x7000, 1.0));
    assert_eq!(w.guest.word(0x7100), 4.0f32.to_bits());
    assert_eq!(w.guest.word(0x7104), 0);
}

#[test]
fn a_set_holds_a_key_when_the_entrys_bit_is_set() {
    let mut w = world();
    let set = 0x8000;
    w.guest.put16(set, 0b100);
    w.guest.put16(set + 2, 3);
    for i in 0..3u32 {
        w.guest.put16(set + 8 * i + 4, 0xffff);
        w.guest.put(set + 8 * i + 8, 90 + i);
    }
    assert!(f270600(&mut cx!(w), set, 92));
    assert!(!f270600(&mut cx!(w), set, 91));
    assert!(!f270600(&mut cx!(w), set, 77));
    // An entry whose word is not 0xffff does not count.
    w.guest.put16(set + 8 * 2 + 4, 3);
    assert!(!f270600(&mut cx!(w), set, 92));
    w.guest.put16(set + 2, 0);
    assert!(!f270600(&mut cx!(w), set, 90));
}

#[test]
fn a_leg_takes_its_fields() {
    let mut w = world();
    for i in 0..4 {
        w.guest.put(0x9000 + 4 * i, 0x100 + i);
    }
    f270590(&mut cx!(w), 0x9000, 0xa000, 0x55);
    assert_eq!(w.guest.byte(0xa010), 1);
    assert_eq!(w.guest.word(0xa014 + 12), 0x103);
    assert_eq!(w.guest.word(0xa024), 0x55);
    f2705c0(&mut cx!(w), 0xb000, 0x9000, 2.5, 7, 3.5, 9);
    assert_eq!(w.guest.byte(0xb028), 1);
    assert_eq!(w.guest.word(0xb02c + 8), 0x102);
    assert_eq!(w.guest.word(0xb03c), 2.5f32.to_bits());
    assert_eq!(w.guest.word(0xb038), 7);
    assert_eq!(w.guest.word(0xb040), 3.5f32.to_bits());
    assert_eq!(w.guest.byte(0xb044), 9);
}

/// Answers `b8d30`: the records of each marker kind, as many as the room asks for.
fn marker_answer(kinds: Vec<(u32, Vec<[u32; RECORD]>)>) -> Answer {
    Box::new(move |addr: u32, args: &mut Args| {
        if addr != 0xb8d30 {
            return Ret::none();
        }
        let marker = args.stack[1];
        let room = args.stack[2] as usize;
        let Some((_, records)) = kinds.iter().find(|(m, _)| *m == marker) else {
            return Ret::eax(0);
        };
        let mem = args.mem[0].as_mut().expect("the records block");
        let n = records.len().min(room);
        for (i, r) in records.iter().take(n).enumerate() {
            mem.words[i * RECORD..(i + 1) * RECORD].copy_from_slice(r);
        }
        Ret::eax(n as u32)
    })
}

fn tagged(v: u32) -> [u32; RECORD] {
    let mut r = [0u32; RECORD];
    r[0] = v;
    r
}

#[test]
fn the_second_marker_kind_fills_after_the_first_for_the_room_left() {
    let mut w = world();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![tagged(1), tagged(2)]), (0x1100_0527, vec![tagged(3), tagged(4), tagged(5)])]);
    let mut buf = vec![0u32; 4 * RECORD];
    let count = block_on(f26f930(&mut cx!(w), 4, 9, &mut buf, 3));
    assert_eq!(count, 4);
    assert_eq!((buf[0], buf[RECORD], buf[2 * RECORD], buf[3 * RECORD]), (1, 2, 3, 4));
    let second = &w.guest.calls[1].1;
    assert_eq!((second.stack[0], second.stack[1], second.stack[2]), (9, 0x1100_0527, 2));
}

#[test]
fn a_full_first_stage_skips_the_second_and_a_clear_flag_asks_nothing() {
    let mut w = world();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![tagged(1), tagged(2)]), (0x1100_0527, vec![tagged(3)])]);
    let mut buf = vec![0u32; 2 * RECORD];
    assert_eq!(block_on(f26f930(&mut cx!(w), 2, 9, &mut buf, 3)), 2);
    assert_eq!(w.guest.calls.len(), 1);
    let mut w = world();
    assert_eq!(block_on(f26f930(&mut cx!(w), 2, 9, &mut buf, 0)), 0);
    assert!(w.guest.calls.is_empty());
    // The second kind alone starts at the first record.
    w.guest.answer = marker_answer(vec![(0x1100_0527, vec![tagged(3)])]);
    assert_eq!(block_on(f26f930(&mut cx!(w), 2, 9, &mut buf, 2)), 1);
    assert_eq!(buf[0], 3);
}

#[test]
fn the_other_gatherers_walk_their_stages_in_order() {
    let mut w = world();
    w.guest.answer = marker_answer(vec![
        (0x0f00_052a, vec![tagged(1)]),
        (0x1100_052b, vec![tagged(2)]),
        (0x1000_052c, vec![tagged(3)]),
    ]);
    let mut buf = vec![0u32; 8 * RECORD];
    assert_eq!(block_on(f26fbf0(&mut cx!(w), 8, 5, &mut buf, 0xe0)), 3);
    assert_eq!((buf[0], buf[RECORD], buf[2 * RECORD]), (1, 2, 3));
    let mut w = world();
    w.guest.answer = marker_answer(vec![(0x1100_052f, vec![tagged(7)]), (0x1000_0530, vec![tagged(8)])]);
    assert_eq!(block_on(f26fe20(&mut cx!(w), 8, 5, &mut buf, 0x1800)), 2);
    assert_eq!((buf[0], buf[RECORD]), (7, 8));
}

const ACTORS: u32 = 0x0001_0000;
const BLOCK: u32 = 0x0003_1000;

/// Actor 0 at `pos`, its character one tag whose movement block (at [`BLOCK`]) holds `flags` at `+0x1c`.
fn actor(w: &mut World, pos: [f32; 3], flags: u16) {
    w.guest.put(0x004f_55f0, 0x100);
    w.guest.put(0x100 + 0x44, ACTORS);
    w.guest.put(ACTORS + 0x54, 1);
    w.guest.put(ACTORS + 0x18, 0x77);
    vec3_at(w, ACTORS + 0x238, pos);
    w.guest.put(0x004e_3b44, 0x2_0000);
    w.guest.put(0x2_0000 + 16 + 8, 0x3_0000);
    w.guest.put(0x3_0000 + 0x5c, 1);
    w.guest.put(0x3_0000 + 0x60, BLOCK);
    w.guest.put16(BLOCK + 0x1c, flags);
}

#[test]
fn an_actor_with_no_movement_block_picks_nothing() {
    let mut w = world();
    actor(&mut w, [0.0; 3], 1);
    w.guest.put(0x3_0000 + 0x5c, 0);
    w.guest.put(0x3_0000 + 8, u32::MAX);
    assert!(!block_on(f26f990(&mut cx!(w), 0, 9, 1.0, 0xc000, 0)));
    assert!(!block_on(f26fc80(&mut cx!(w), 0, 0, 9, 1.0, 0xc000)));
    assert!(!block_on(f26fe90(&mut cx!(w), 0, 0, 9, 1.0, 0xc000)));
    assert!(w.guest.calls.is_empty());
}

#[test]
fn the_nearest_candidate_by_distance_to_its_point_is_chosen() {
    let mut w = world();
    actor(&mut w, [0.0; 3], 0x20);
    let far = segment([10.0, 0.0, 0.0], [1.0, 0.0, 0.0], 4.0);
    let near = segment([3.0, 0.0, 0.0], [0.0, 1.0, 0.0], 4.0);
    let mut down = segment([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 4.0);
    down[0x3c / 4 + 2] = (-1.0f32).to_bits();
    w.guest.answer = marker_answer(vec![(0x0f00_052a, vec![far, down, near])]);
    assert!(block_on(f26fc80(&mut cx!(w), 0, 0xd000, 9, 1.0, 0xc000)));
    assert_eq!(w.guest.word(0xc000 + 0x60), 3.0f32.to_bits());
    // The segment point goes out through 270130: a step along from the start, the segment's own x.
    assert_eq!(w.guest.word(0xd000), 3.0f32.to_bits());
    assert_eq!(w.guest.word(0xd004), 1.0f32.to_bits());
}

#[test]
fn the_nearest_whole_segment_is_chosen_by_the_third_gatherer() {
    let mut w = world();
    actor(&mut w, [4.0, 0.0, 0.0], 0x800);
    let along = segment([0.0, 5.0, 0.0], [1.0, 0.0, 0.0], 10.0);
    let point = segment([4.0, 3.0, 0.0], [1.0, 0.0, 0.0], 0.0);
    w.guest.answer = marker_answer(vec![(0x1100_052f, vec![along, point])]);
    assert!(block_on(f26fe90(&mut cx!(w), 0, 0, 9, 1.0, 0xc000)));
    assert_eq!(w.guest.word(0xc000 + 0x64), 3.0f32.to_bits());
    // The segment alone: 5 away, its nearest point straight across.
    w.guest.answer = marker_answer(vec![(0x1100_052f, vec![along])]);
    assert!(block_on(f26fe90(&mut cx!(w), 0, 0xd000, 9, 1.0, 0xc000)));
    assert_eq!(w.guest.word(0xc000 + 0x64), 5.0f32.to_bits());
    assert_eq!(w.guest.word(0xd000), 4.0f32.to_bits());
    assert_eq!(w.guest.word(0xd004), 5.0f32.to_bits());
}

#[test]
fn the_x87_picker_weighs_the_distance_and_hands_back_the_point() {
    let mut w = world();
    actor(&mut w, [4.0, 2.0, 0.0], 1);
    let mut one = segment([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 10.0);
    one[0x50 / 4] = 1.0f32.to_bits();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![one])]);
    assert!(block_on(f26f990(&mut cx!(w), 0, 9, 1.0, 0xc000, 0xd000)));
    assert_eq!(w.guest.word(0xc000 + 0x6c), 10.0f32.to_bits());
    assert_eq!(w.guest.word(0xd000), 4.0f32.to_bits());
    assert_eq!(w.guest.word(0xd004), 0);
    // A plane facing down is not a candidate.
    let mut down = one;
    down[0x3c / 4 + 2] = (-1.0f32).to_bits();
    w.guest.answer = marker_answer(vec![(0x0f00_0526, vec![down])]);
    assert!(!block_on(f26f990(&mut cx!(w), 0, 9, 1.0, 0xc100, 0)));
}

#[test]
fn the_reach_test_asks_each_pair_and_stops_at_the_first_no() {
    let mut w = world();
    vec3_at(&mut w, 0x4000, [0.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4100, [1.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4200, [0.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4300, [1.0, 0.0, 0.0]);
    w.guest.answer = Box::new(|addr: u32, _: &mut Args| if addr == 0xfa1a0 { Ret::al(true) } else { Ret::none() });
    assert!(block_on(f26f150(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 1);
    assert!(block_on(f26f150(&mut cx!(w), 1, 0x4000, 0x4200, 0x4100, 0x4300)));
    assert_eq!(w.guest.calls.len(), 3);
    // The second pair's call has its own order: the stack-1 point first.
    let last = &w.guest.calls[2].1;
    assert_eq!(last.mem[0].as_ref().map(|m| m.words[0]), Some(1.0f32.to_bits()));
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(!block_on(f26f150(&mut cx!(w), 1, 0x4000, 0x4200, 0x4100, 0x4300)));
    assert_eq!(w.guest.calls.len(), 4);
}

#[test]
fn a_rise_the_kinds_band_does_not_cover_is_a_no() {
    let mut w = world();
    table(&mut w, 6);
    vec3_at(&mut w, 0x4000, [0.0, 0.0, 0.0]);
    vec3_at(&mut w, 0x4100, [1.0, 0.0, 2.0]);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(true));
    // The band of kind 1 is zero: the test goes on.
    assert!(block_on(f26f150(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 1);
    // A band of 5 over a rise of 2 is above it: on.
    w.guest.putf(TABLE + 0x98 + 4, 5.0);
    assert!(block_on(f26f150(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 2);
    // A band of 1 under the rise: no, and nothing asked.
    w.guest.putf(TABLE + 0x98 + 4, 1.0);
    assert!(!block_on(f26f150(&mut cx!(w), 1, 0x4000, 0, 0x4100, 0)));
    assert_eq!(w.guest.calls.len(), 2);
}

/// The path state at `0x4_0000` with two records in a list and a point in sector 7.
fn walk(w: &mut World) {
    let state = 0x4_0000;
    let point = 0x5_0000;
    w.guest.put(state + 0x8c, 0xaaaa);
    for i in 0..4 {
        w.guest.put(state + 0x14 + 4 * i, 0x1000 + i);
    }
    let first = state + 0xb0;
    let second = first + 0x44;
    // The first record is the state's at sector 3: the hash slot of 3 (its low nine bits times 8) names it.
    w.guest.put(first + 8, 3);
    w.guest.put16(state + 0x120b6 + 2 * (3 << 3), 0);
    w.guest.put16(first + 2, 1);
    w.guest.put16(second + 2, 0xffff);
    w.guest.put(second + 8, 0x7a7a);
    for i in 0..4 {
        w.guest.put(first + 0x18 + 4 * i, 0x2000 + i);
        w.guest.put(second + 0x18 + 4 * i, 0x3000 + i);
    }
    // The second record's point is in sector 7: its sector word `+0x24` is the point's `+0xc`.
    w.guest.put16(second + 0x24, 7);
    w.guest.put16(point + 0xc, 7);
}

#[test]
fn a_walk_that_reaches_the_end_leaves_the_start() {
    let mut w = world();
    walk(&mut w);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(block_on(f270640(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
    assert_eq!(w.guest.byte(0x6_0000), 1);
    assert_eq!(w.guest.word(0x6_0100), 0x1000);
    assert_eq!(w.guest.word(0x6_010c), 0x1003);
    // The record is found by the port (`272700`); the trace is the one guest call.
    assert_eq!(w.guest.calls.len(), 1);
    let trace = &w.guest.calls[0].1;
    assert_eq!(trace.regs[0], 0x5_0000);
    assert_eq!(trace.regs[1], 0x4_0000 + 0xb0 + 0x44 + 0x18);
    assert_eq!(&trace.stack[..4], &[0xaaaa, 3, 0x7a7a, 0]);
}

#[test]
fn a_walk_stopped_by_the_trace_leaves_the_last_record_walked_to() {
    let mut w = world();
    walk(&mut w);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(true));
    assert!(block_on(f270640(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
    assert_eq!(w.guest.byte(0x6_0000), 0);
    assert_eq!(w.guest.word(0x6_0100), 0x2000);
    // A point in another sector stops at the first record too, with no trace.
    let mut w = world();
    walk(&mut w);
    w.guest.put16(0x5_0000 + 0xc, 8);
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(block_on(f270640(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
    assert_eq!(w.guest.byte(0x6_0000), 0);
    assert!(w.guest.calls.is_empty());
}

#[test]
fn a_state_with_no_record_for_the_sector_is_a_no() {
    let mut w = world();
    walk(&mut w);
    w.guest.put16(0x4_0000 + 0x120b6 + 2 * (3 << 3), 0xffff);
    assert!(!block_on(f270640(&mut cx!(w), 0x4_0000, 0x5_0000, 3, 0x6_0000, 0x6_0100)));
}

#[test]
fn the_frame_composes_the_node_with_the_look_and_writes_the_matrix_out() {
    let mut w = world();
    w.guest.put(0x0046_87b0, 0x7_0000);
    vec3_at(&mut w, 0xe000, [0.0, 1.0, 0.0]);
    vec3_at(&mut w, 0xe100, [5.0, 6.0, 7.0]);
    w.guest.answer = Box::new(|addr: u32, args: &mut Args| match addr {
        0x10f9b0 => {
            args.mem[0].as_mut().expect("the node block").words[0] = 11;
            Ret::al(true)
        }
        0x1420f0 => {
            args.mem[1].as_mut().expect("the look block").words[0] = 22;
            Ret::none()
        }
        0x142a60 => {
            let look = args.mem[0].as_ref().expect("the first matrix").words[0];
            let node = args.mem[1].as_ref().expect("the second matrix").words[0];
            args.mem[2].as_mut().expect("the out block").words[0] = look * 100 + node;
            Ret::none()
        }
        _ => Ret::none(),
    });
    assert!(block_on(f270240(&mut cx!(w), 1, 2, 0xe100, 0x77, 0xe000, 0xf000)));
    assert_eq!(w.guest.word(0xf000), 22 * 100 + 11);
    // The point and the origin reach `1420f0` as blocks: the point in `ecx`, the origin in `esi`.
    let look = &w.guest.calls[1].1;
    assert_eq!(look.regs[0], 0x7_0000);
    assert_eq!(look.mem[0].as_ref().map(|m| m.words[1]), Some(1.0f32.to_bits()));
    assert_eq!(look.mem[2].as_ref().map(|m| m.words[2]), Some(7.0f32.to_bits()));
    // No frame for the node: nothing is written.
    let mut w = world();
    w.guest.answer = Box::new(|_: u32, _: &mut Args| Ret::al(false));
    assert!(!block_on(f270240(&mut cx!(w), 1, 2, 0xe100, 0x77, 0xe000, 0xf000)));
    assert_eq!(w.guest.word(0xf000), 0);
}
