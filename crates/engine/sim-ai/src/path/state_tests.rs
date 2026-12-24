//! Tests of the path state's storage: `272700`'s probe at retail's limits, the open list's order in either storage, and
//! the sector-graph search (`2715a0`) past retail's cost and record bounds, where the records are Rust-owned.

use std::collections::BTreeMap;

use sim_world::{Rng, Tick};

use super::*;
use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::{Host, HostFuture, Stores};
use crate::{Limits, path::build2::path_state_find};

const BSP: u32 = 0x0461_0000;
const ELEMENT: u32 = 0x0461_1000;
const SECTORS: u32 = 0x0461_2000;

type Answer = Box<dyn FnMut(u32, &mut Args) -> Ret + Send>;

/// Guest memory as bytes, and the calls that left the island (answered by `answer`).
struct Probe {
    mem: BTreeMap<u32, u8>,
    calls: Vec<u32>,
    answer: Answer,
}

impl Probe {
    fn new() -> Self {
        Self { mem: BTreeMap::new(), calls: Vec::new(), answer: Box::new(|_: u32, _: &mut Args| Ret::none()) }
    }
    fn u16(&self, at: u32) -> u16 {
        u16::from_le_bytes([self.mem.get(&at).copied().unwrap_or(0), self.mem.get(&(at + 1)).copied().unwrap_or(0)])
    }
    fn put(&mut self, at: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            self.mem.insert(at + i as u32, *b);
        }
    }
    fn put16(&mut self, at: u32, v: u16) {
        self.put(at, &v.to_le_bytes());
    }
    fn put32(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }
    fn putf(&mut self, at: u32, v: f32) {
        self.put32(at, v.to_bits());
    }
    /// A point of four words at `at`: `x` along the first axis, the sector word none.
    fn point(&mut self, at: u32, x: f32) {
        self.putf(at, x);
        self.putf(at + 4, 0.0);
        self.putf(at + 8, 0.0);
        self.put16(at + 0xc, 0xffff);
    }
    /// An empty retail hash.
    fn empty_hash(&mut self, b: u32) {
        for i in 0..0x1000 {
            self.put16(b + HASH + 2 * i, 0xffff);
        }
    }
}

impl Host for Probe {
    fn callout<'a>(&'a mut self, addr: u32, args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        self.calls.push(addr);
        let ret = (self.answer)(addr, args);
        Box::pin(async move { ret })
    }

    fn read_mem(&mut self, addr: u32, out: &mut [u8]) {
        for (i, b) in out.iter_mut().enumerate() {
            *b = self.mem.get(&(addr + i as u32)).copied().unwrap_or(0);
        }
    }

    fn write_mem(&mut self, addr: u32, bytes: &[u8]) {
        self.put(addr, bytes);
    }
}

/// Runs `$body` (which may `.await`) with `$cx` an `AiCx` over the probe `$p` and a store at `$limits`.
macro_rules! run {
    ($p:expr, $limits:expr, $cx:ident, $body:expr) => {{
        let mut ai = Ai::with_limits($limits);
        let mut objects = Objects::default();
        let players = Players::default();
        let game = Game::default();
        let nav = Nav::default();
        let tags = AiTags::default();
        let mut rng = Rng::new(1);
        let mut $cx = AiCx {
            ai: &mut ai,
            objects: &mut objects,
            players: &players,
            game: &game,
            rng: &mut rng,
            tick: Tick::new(100, 30),
            tags: &tags,
            nav: &nav,
            host: &mut $p,
        };
        crate::path::block_on(async { $body })
    }};
}

/// Raised limits: `records` records and a cost bound of a million.
fn wide_limits(records: usize) -> Limits {
    Limits { path_records: records, path_cost: 1_000_000, ..Limits::RETAIL }
}

#[test]
fn the_shape_is_retails_at_retails_limits() {
    let s = Shape::of(&Limits::RETAIL);
    assert_eq!((s.records, s.cost, s.hash, s.wide), (0x400, 0x7fff, 0x1000, false));
    assert_eq!(s.bucket(0x241), 0x41 << 3);
    assert_eq!(Shape::of(&Limits::GAME), s, "the game keeps retail's path state");
    let w = Shape::of(&wide_limits(0x800));
    assert_eq!((w.records, w.hash, w.wide), (0x800, 0x2000, true));
    assert_eq!(w.bucket(0x241), 0x241 << 3);
    assert!(Shape::of(&Limits { path_cost: 0x8000, ..Limits::RETAIL }).wide, "a wider cost alone is Rust-owned");
    assert_eq!(
        logging::gap::carry_on(|| Shape::of(&wide_limits(0x10_0000))).records,
        0xffff,
        "held to the header's word, a gap"
    );
}

#[test]
fn the_record_at_a_sector_is_probed_from_its_low_nine_bits() {
    const B: u32 = 0x0470_0000;
    let mut p = Probe::new();
    p.empty_hash(B);
    // Sectors 0x41 and 0x241 share a bucket: the second takes the next slot. Eight sectors whose low nine bits are
    // 0x1ff fill that bucket (the last eight slots), and a ninth wraps to slot 0.
    let mut seeded = vec![(0u32, 0x41u32, 0x208u32), (1, 0x241, 0x209)];
    seeded.extend((0..8).map(|k| (2 + k, 0x1ff + 0x200 * k, 0xff8 + k)));
    seeded.push((10, 0x11ff, 0));
    for (i, sector, slot) in seeded {
        p.put32(guest_record(B, i) + 8, sector);
        p.put16(B + HASH + 2 * slot, i as u16);
    }
    let found = run!(p, Limits::RETAIL, cx, {
        [0x41, 0x241, 0x1ff, 0xfff, 0x11ff, 0x441, 0x7].map(|key| path_node_from_hash_table(&mut cx, B, key))
    });
    assert_eq!(found, [0, 1, 2, 9, 10, 0xffff, 0xffff]);
    assert!(p.calls.is_empty());
}

/// Pushes `keys` (record `i` with `keys[i]`) and pops every entry as `271630` does: the records in the order they come.
fn pops(p: &mut Probe, limits: Limits, b: u32, keys: &[i32]) -> Vec<u32> {
    run!(*p, limits, cx, {
        set_open_count(&mut cx, b, 1);
        for (i, k) in keys.iter().enumerate() {
            push(&mut cx, b, i as u32, *k);
        }
        let mut out = Vec::new();
        while open_count(&mut cx, b) > 1 {
            let (node, _) = open_entry(&mut cx, b, 1);
            set_open_at(&mut cx, b, node, NONE);
            let count = open_count(&mut cx, b) - 1;
            set_open_count(&mut cx, b, count);
            if count > 1 {
                let (n, k) = open_entry(&mut cx, b, count);
                set_open_entry(&mut cx, b, 1, n, k);
                sift_down(&mut cx, b, 1);
            }
            out.push(node);
        }
        out
    })
}

#[test]
fn the_wide_open_list_keeps_retails_order_and_ties() {
    const B: u32 = 0x0471_0000;
    forget(B);
    let keys = [50, 20, 20, 90, -5, 20, 70, 0, 20, 33, 33, -5];
    let retail = pops(&mut Probe::new(), Limits::RETAIL, 0x0472_0000, &keys);
    let wide = pops(&mut Probe::new(), wide_limits(0x800), B, &keys);
    assert_eq!(retail, wide);
    assert_eq!(retail.len(), keys.len());
    forget(B);
}

#[test]
fn a_wide_open_list_holds_keys_past_a_word() {
    const B: u32 = 0x0473_0000;
    forget(B);
    let keys = [0x9_0000, 0x7fff, 0x1_0000, 3];
    assert_eq!(pops(&mut Probe::new(), wide_limits(0x800), B, &keys), [3, 1, 2, 0]);
    forget(B);
}

/// A path state at `b` over a level of one sector: the start at the origin in sector 0, a goal at `x` units east in
/// sector `goal`, and the search's limit on the best (`+0x6c`).
fn level(p: &mut Probe, b: u32, goal: u32, x: f32, limit: f32) {
    p.put32(0x004e_0348, BSP);
    p.put32(BSP + 0xc4, 1);
    p.put32(BSP + 0xc8, ELEMENT);
    p.put32(ELEMENT, 1);
    p.put32(ELEMENT + 4, SECTORS);
    p.put16(SECTORS, 0);
    p.putf(b, 0.3);
    p.point(b + 0x14, 0.0);
    p.putf(b + 0x1c, 1.0);
    p.put32(b + 0x24, 0);
    p.put(b + 0x54, &[1]);
    p.point(b + 0x58, x);
    p.put32(b + 0x68, goal);
    p.putf(b + 0x6c, limit);
    p.put32(b + 0x8c, ELEMENT);
    p.empty_hash(b);
}

/// `272020` over a corridor: the `i`th record expanded (the records come in order along it) has one way out, to
/// sector `i + 1` at `(i + 1) * step` units east, until sector `last`.
fn corridor(step: f32, last: u32) -> Answer {
    let mut asked = 0u32;
    Box::new(move |addr: u32, args: &mut Args| {
        if addr != 0x272020 {
            return Ret::none();
        }
        asked += 1;
        if asked > last {
            return Ret::eax(0);
        }
        let e = &mut args.mem[0].as_mut().expect("the edge block").words[..12];
        e[0] = asked;
        e[1] = 1;
        e[2] = 0xffff;
        e[3] = 0;
        e[4] = (asked as f32 * step).to_bits();
        e[5] = 0;
        e[6] = 0;
        e[7] = 0xffff;
        e[8..12].fill(0);
        Ret::eax(1)
    })
}

#[test]
fn a_search_longer_than_a_word_of_cost_finds_its_goal_under_a_wide_limit() {
    const B: u32 = 0x0474_0000;
    // Ten steps of 400 units: every record's cost is 40000 (ten times the walk plus the rest to the goal).
    let (n, step) = (10u32, 400.0f32);
    let mut retail = Probe::new();
    level(&mut retail, B + 0x10_0000, n, n as f32 * step, 100.0);
    retail.answer = corridor(step, n);
    assert!(!run!(retail, Limits::RETAIL, cx, path_state_find(&mut cx, B + 0x10_0000).await), "retail refuses the first record");
    assert!(retail.calls.is_empty());
    assert_eq!(retail.u16(B + 0x10_0000 + 0x70), 0x20, "the retry counter starts");

    forget(B);
    let mut p = Probe::new();
    level(&mut p, B, n, n as f32 * step, 100.0);
    p.answer = corridor(step, n);
    let limits = Limits { path_cost: 1_000_000, ..Limits::RETAIL };
    let (found, count, best, cost) = run!(p, limits, cx, {
        let found = path_state_find(&mut cx, B).await;
        let best = index_of_word(super::super::gm::r16(&mut cx, B + 0x90));
        (found, count(&mut cx, B), best, cost(&mut cx, B, best))
    });
    assert!(found);
    assert_eq!((count, best), (n + 1, n), "a record a sector, the goal's the best");
    assert_eq!(cost, 40_000);
    assert_eq!(p.calls.len(), n as usize, "one 272020 a record before the goal");
    assert_eq!(p.u16(B + COUNT), n as u16 + 1, "the header has the count");
    assert_eq!(p.u16(B + HASH + 2 * (5 << 3)), 0xffff, "the guest's hash is not the wide state's");
    forget(B);
}

#[test]
fn a_search_past_retails_records_finds_its_goal_under_a_wide_limit() {
    const B: u32 = 0x0476_0000;
    // 0x500 steps of one unit: each sector one record, more than retail's 0x400.
    let n = 0x500u32;
    let mut retail = Probe::new();
    level(&mut retail, B + 0x10_0000, n, n as f32, 0.5);
    retail.answer = corridor(1.0, n);
    let retail_found = run!(retail, Limits::RETAIL, cx, path_state_find(&mut cx, B + 0x10_0000).await);
    assert!(!retail_found, "the records run out short of the goal");
    assert_eq!(retail.u16(B + 0x10_0000 + COUNT), 0x400);

    forget(B);
    let mut p = Probe::new();
    level(&mut p, B, n, n as f32, 0.5);
    p.answer = corridor(1.0, n);
    let (found, count, best, back) = run!(p, wide_limits(0x800), cx, {
        let found = path_state_find(&mut cx, B).await;
        let best = index_of_word(super::super::gm::r16(&mut cx, B + 0x90));
        // The goal's record leads back through every sector to the first.
        let mut steps = 0;
        let mut at = best;
        while parent(&mut cx, B, at) != NONE {
            at = parent(&mut cx, B, at);
            steps += 1;
        }
        (found, count(&mut cx, B), best, steps)
    });
    assert!(found);
    assert_eq!((count, best, back), (n + 1, n, n));
    assert_eq!(p.u16(B + COUNT), n as u16 + 1);
    forget(B);
}
