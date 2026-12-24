//! Unit tests for `props::first`: guest memory in a map, the candidates and the context set up byte by byte.

use std::collections::BTreeMap;
use std::task::{Context, Poll, Waker};

use sim_game::GameState;
use sim_players::PlayersState;
use sim_world::Tick;

use super::*;
use crate::Nav;
use crate::case::Fixture;
use crate::entry::Args;
use crate::x::{Host, HostFuture, Stores};

const CTX: u32 = 0x1000;
const ELEMS: u32 = 0x4000;

/// Guest memory in a map, zero where unwritten; a callout is a test failure.
#[derive(Default)]
struct MemHost {
    mem: BTreeMap<u32, u8>,
}

impl Host for MemHost {
    fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut Args, _st: Stores<'a>) -> HostFuture<'a> {
        panic!("props::first test: unexpected callout {addr:#x}")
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

fn drive<T>(f: impl std::future::Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// The guest memory a test sets up and reads back.
struct Mem(MemHost);

impl Mem {
    fn new() -> Mem {
        Mem(MemHost::default())
    }

    fn put(&mut self, at: u32, v: u32) {
        self.0.write_mem(at, &v.to_le_bytes());
    }

    fn put_f(&mut self, at: u32, v: f32) {
        self.put(at, v.to_bits());
    }

    fn put_8(&mut self, at: u32, v: u8) {
        self.0.write_mem(at, &[v]);
    }

    fn f(&mut self, at: u32) -> f32 {
        let mut b = [0u8; 4];
        self.0.read_mem(at, &mut b);
        f32::from_le_bytes(b)
    }

    fn b(&mut self, at: u32) -> u8 {
        let mut b = [0u8; 1];
        self.0.read_mem(at, &mut b);
        b[0]
    }

    /// Runs `body` over a context whose host is this memory.
    fn run(&mut self, body: impl FnOnce(&mut AiCx<'_>)) {
        let mut f = Fixture::new();
        let players = PlayersState::default();
        let game = GameState::default();
        let nav = Nav::default();
        let mut cx = AiCx {
            ai: &mut f.ai,
            objects: &mut f.objects,
            players: &players,
            game: &game,
            rng: &mut f.rng,
            tick: Tick::new(7, 30),
            tags: &f.tags,
            nav: &nav,
            host: &mut self.0,
        };
        body(&mut cx);
    }
}

/// A live candidate `i` with the score `score`.
fn live(m: &mut Mem, i: u32, score: f32) -> u32 {
    let e = ELEMS + i * STRIDE;
    m.put_8(e + 0x4c, 1);
    m.put_f(e + 0x54, score);
    e
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

#[test]
fn a_distance_costs_a_twentieth_a_metre() {
    let mut m = Mem::new();
    let e = live(&mut m, 0, 1.0);
    m.put_f(e + 0x28, 10.0);
    let dead = ELEMS + STRIDE;
    m.put_f(dead + 0x28, 10.0);
    m.put_f(dead + 0x54, 1.0);
    m.run(|cx| pre_evaluator_postsearch(cx, 0, CTX, 2, ELEMS));
    near(m.f(e + 0x54), 5.0);
    near(m.f(dead + 0x54), 1.0);
}

#[test]
fn no_count_scores_nothing() {
    let mut m = Mem::new();
    let e = live(&mut m, 0, 1.0);
    m.put_f(e + 0x28, 10.0);
    m.run(|cx| pre_evaluator_postsearch(cx, 0, CTX, 0, ELEMS));
    near(m.f(e + 0x54), 1.0);
    m.run(|cx| pre_evaluator_postsearch(cx, 0, CTX, -3, ELEMS));
    near(m.f(e + 0x54), 1.0);
}

#[test]
fn the_reach_adds_what_the_distance_leaves() {
    let mut m = Mem::new();
    m.put_f(CTX + 0x18, 10.0);
    let e = live(&mut m, 0, 0.0);
    m.put_f(e + 0x18, 4.0);
    m.run(|cx| pre_evaluator_guard(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 4.8);
}

#[test]
fn a_handle_that_differs_is_rejected_and_dropped() {
    let mut m = Mem::new();
    m.put_8(CTX + 0x68c, 1);
    let e = live(&mut m, 0, 0.0);
    m.put_8(e + 6, 7);
    m.put_8(CTX + 0x68e, 7);
    m.put(e, 0x2000);
    m.put_8(0x2010, 3);
    m.put_8(CTX + 0x690, 4);
    m.run(|cx| pre_evaluator_guard(cx, 0, CTX, 1, ELEMS));
    assert_eq!((m.b(e + 0x4d), m.b(e + 0x4c)), (1, 0));
    m.put_8(e + 0x4c, 1);
    m.put_8(e + 0x4d, 0);
    m.put_8(0x2010, 4);
    m.run(|cx| pre_evaluator_guard(cx, 0, CTX, 1, ELEMS));
    assert_eq!((m.b(e + 0x4d), m.b(e + 0x4c)), (0, 1));
    m.put_8(CTX + 0x14, 1);
    m.put_8(0x2010, 9);
    m.run(|cx| pre_evaluator_guard(cx, 0, CTX, 1, ELEMS));
    assert_eq!((m.b(e + 0x4d), m.b(e + 0x4c)), (1, 1));
}

#[test]
fn a_low_bound_over_a_distance_skips_the_candidate() {
    let mut m = Mem::new();
    m.put(CTX + 0x684, 3);
    m.put(CTX + 0x688, 30);
    let e = live(&mut m, 0, 0.0);
    m.put_f(e + 0x28, 40.0);
    m.put_f(e + 0x2c, 40.0);
    m.run(|cx| pre_evaluator_uncover(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 10.0);
    let skipped = live(&mut m, 1, 0.0);
    m.put_f(skipped + 0x28, 2.0);
    m.put_f(skipped + 0x2c, 40.0);
    m.run(|cx| pre_evaluator_uncover(cx, 0, CTX, 2, ELEMS));
    near(m.f(skipped + 0x54), 0.0);
    m.put_f(e + 0x54, 0.0);
    m.put(CTX + 0x688, 0);
    m.run(|cx| pre_evaluator_uncover(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 20.0);
}

#[test]
fn the_dot_scales_the_score() {
    let mut m = Mem::new();
    let e = live(&mut m, 0, 2.0);
    m.put_f(e + 0x34, -0.5);
    m.put_f(CTX + 0x66c, 1.0);
    m.run(|cx| pre_evaluator_hint_plane(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 2.0);
    m.put_8(CTX + 0x618, 1);
    m.put_8(CTX + 0x54, 1);
    m.put_8(CTX + 0x668, 1);
    m.run(|cx| pre_evaluator_hint_plane(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 1.0);
}

#[test]
fn reaches_grade_the_distance() {
    let mut m = Mem::new();
    m.put_f(CTX + 8, 5.0);
    m.put_f(CTX + 0x18, 20.0);
    let e = live(&mut m, 0, 0.0);
    m.put_f(e + 0x18, 1.0);
    m.run(|cx| pre_evaluator_panic(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 0.0);
    m.put_f(e + 0x18, 7.5);
    m.run(|cx| pre_evaluator_panic(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 4.0);
}

#[test]
fn under_a_half_the_reach_rejects() {
    let mut m = Mem::new();
    m.put_8(CTX + 0x618, 1);
    m.put_f(CTX + 0x61c, 10.0);
    let e = live(&mut m, 0, 0.0);
    m.put_f(e + 0x2c, 1.0);
    m.run(|cx| pre_evaluator_hide(cx, 0, CTX, 1, ELEMS));
    assert_eq!((m.b(e + 0x4d), m.b(e + 0x4c)), (1, 0));
    m.put_8(e + 0x4c, 1);
    m.put_8(e + 0x4d, 0);
    m.put_f(e + 0x2c, 8.0);
    m.run(|cx| pre_evaluator_hide(cx, 0, CTX, 1, ELEMS));
    near(m.f(e + 0x54), 8.0);
    assert_eq!((m.b(e + 0x4d), m.b(e + 0x4c)), (0, 1));
}

#[test]
fn a_context_that_asks_for_nothing_leaves_the_candidates() {
    let mut m = Mem::new();
    let e = live(&mut m, 0, 3.0);
    m.run(|cx| drive(pre_evaluator_cornering(cx, 0, CTX, 1, ELEMS)));
    near(m.f(e + 0x54), 3.0);
    m.put_8(CTX + 0x5b, 1);
    m.run(|cx| drive(pre_evaluator_combatmove(cx, 0, CTX, 1, ELEMS)));
    near(m.f(e + 0x54), 3.0);
}
