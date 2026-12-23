//! What the dialogue tests share: the probe host's guest bytes, a world of stores to run a port
//! over, and the context a test runs it in. Each fixture keeps its own probe (the calls it answers)
//! and its own builders; only the plumbing is here.

use std::collections::BTreeMap;
use std::future::Future;
use std::task::{Context, Poll, Waker};

use sim_world::Rng;

use crate::cx::Objects;
use crate::store::Ai;
use crate::tags::AiTags;

/// A probe host's guest memory: a probe holds its bytes in a map and says where it is, and gets
/// the reads, the writes and the typed puts.
pub(super) trait GuestBytes {
    fn bytes(&mut self) -> &mut BTreeMap<u32, u8>;

    /// What the host's `read_mem` fills: the bytes at `addr`, zero where none were put.
    fn read_bytes(&mut self, addr: u32, out: &mut [u8]) {
        let bytes = self.bytes();
        for (i, b) in out.iter_mut().enumerate() {
            *b = bytes.get(&(addr + i as u32)).copied().unwrap_or(0);
        }
    }

    /// What the host's `write_mem` stores.
    fn write_bytes(&mut self, addr: u32, data: &[u8]) {
        let bytes = self.bytes();
        for (i, b) in data.iter().enumerate() {
            bytes.insert(addr + i as u32, *b);
        }
    }

    fn put32(&mut self, at: u32, v: u32) {
        self.write_bytes(at, &v.to_le_bytes());
    }

    fn put16(&mut self, at: u32, v: u16) {
        self.write_bytes(at, &v.to_le_bytes());
    }

    fn putf(&mut self, at: u32, v: f32) {
        self.put32(at, v.to_bits());
    }

    fn get32(&mut self, at: u32) -> u32 {
        let mut b = [0u8; 4];
        self.read_bytes(at, &mut b);
        u32::from_le_bytes(b)
    }
}

/// The stores a test runs a port over, and the probe host beside them.
pub(super) struct World<P> {
    pub ai: Ai,
    pub objects: Objects,
    pub rng: Rng,
    pub tags: AiTags,
    pub probe: P,
}

impl<P> World<P> {
    /// `ai` and `probe`, no objects, no tags and the generator at its first seed.
    pub fn from_parts(ai: Ai, probe: P) -> Self {
        World { ai, objects: Objects::default(), rng: Rng::new(1), tags: AiTags::default(), probe }
    }
}

/// Polls `f` to its end; the probe hosts answer at once, so it never waits.
pub(super) fn drive<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// Runs `$body` with the context `$cx` over the world `$w`: engine mode `$mode`, no players, no
/// nav, the tick 100 at 30 a second. `pairs: [..]` sets those team pair bits (`a * 16 + b` each)
/// in the game's pair table, the bits `1df560` reads through `bfe60` in mode 1; without it every
/// pair is clear.
macro_rules! with_engine_mode {
    ($w:expr, $mode:expr, $cx:ident, $body:expr) => {
        $crate::dialogue::test_support::with_engine_mode!($w, $mode, pairs: [], $cx, $body)
    };
    ($w:expr, $mode:expr, pairs: [$($pair:expr),* $(,)?], $cx:ident, $body:expr) => {{
        let w = &mut $w;
        let players = $crate::cx::Players::default();
        let mut game = $crate::cx::Game::default();
        game.inputs.engine = Some(sim_game::engine::Env { mode: $mode, ..Default::default() });
        $({
            let bit: usize = $pair;
            game.timers.pairs_b[bit >> 5] |= 1 << (bit & 31);
        })*
        let nav = $crate::nav::Nav::default();
        #[allow(unused_mut)]
        let mut $cx = $crate::cx::AiCx {
            ai: &mut w.ai,
            objects: &mut w.objects,
            players: &players,
            game: &game,
            rng: &mut w.rng,
            tick: sim_world::Tick::new(100, 30),
            tags: &w.tags,
            nav: &nav,
            host: &mut w.probe,
        };
        $crate::dialogue::test_support::drive(async { $body })
    }};
}

pub(super) use with_engine_mode;
