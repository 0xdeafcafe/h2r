//! The guest the path build's and the hints' unit tests run on: memory of bytes, the calls that left the AI and an
//! answer for each, and the AI globals' row the band and jump tests read.

use std::collections::HashMap;

use sim_world::Rng;

use crate::cx::{Game, Objects, Players};
use crate::entry::{Args, Ret};
use crate::nav::Nav;
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x::obj::Marker;
use crate::x::{Host, HostFuture, Stores};

pub(crate) type Answer = Box<dyn FnMut(u32, &mut Args) -> Ret + Send>;

/// The guest: its memory, the calls that left the AI and how each is answered.
pub(crate) struct Guest {
    pub(crate) mem: HashMap<u32, u8>,
    pub(crate) calls: Vec<(u32, Args)>,
    pub(crate) answer: Answer,
}

impl Guest {
    pub(crate) fn new() -> Self {
        Self { mem: HashMap::new(), calls: Vec::new(), answer: Box::new(|_: u32, _: &mut Args| Ret::none()) }
    }

    pub(crate) fn put(&mut self, at: u32, v: u32) {
        for (i, b) in v.to_le_bytes().iter().enumerate() {
            self.mem.insert(at + i as u32, *b);
        }
    }

    pub(crate) fn put16(&mut self, at: u32, v: u16) {
        for (i, b) in v.to_le_bytes().iter().enumerate() {
            self.mem.insert(at + i as u32, *b);
        }
    }

    pub(crate) fn putf(&mut self, at: u32, v: f32) {
        self.put(at, v.to_bits());
    }

    pub(crate) fn word(&self, at: u32) -> u32 {
        let b = |i: u32| self.mem.get(&(at + i)).copied().unwrap_or(0);
        u32::from_le_bytes([b(0), b(1), b(2), b(3)])
    }

    pub(crate) fn byte(&self, at: u32) -> u8 {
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

pub(crate) struct World {
    pub(crate) ai: Ai,
    pub(crate) objects: Objects,
    pub(crate) rng: Rng,
    pub(crate) tags: AiTags,
    pub(crate) nav: Nav,
    pub(crate) players: Players,
    pub(crate) game: Game,
    pub(crate) guest: Guest,
}

pub(crate) fn world() -> World {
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

/// An `AiCx` over a [`World`].
macro_rules! cx {
    ($w:expr) => {
        $crate::cx::AiCx {
            ai: &mut $w.ai,
            objects: &mut $w.objects,
            players: &$w.players,
            game: &$w.game,
            rng: &mut $w.rng,
            tick: sim_world::Tick::new(0, 30),
            tags: &$w.tags,
            nav: &$w.nav,
            host: &mut $w.guest,
        }
    };
}
pub(crate) use cx;

/// `[0x4e034c]`: the AI globals.
pub(crate) const TABLE_AT: u32 = 0x004e_034c;
pub(crate) const GLOBALS: u32 = 0x1000;
pub(crate) const TABLE: u32 = 0x2000;

/// The globals' row with `count` rows; the tests put the numbers.
pub(crate) fn table(w: &mut World, count: u32) {
    w.guest.put(TABLE_AT, GLOBALS);
    w.guest.put(GLOBALS + 0xc8, count);
    w.guest.put(GLOBALS + 0xcc, TABLE);
}

pub(crate) fn vec3_at(w: &mut World, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        w.guest.putf(at + 4 * i as u32, c);
    }
}

/// Answers `b8d30`: the markers of each group, as many as the room asks for.
pub(crate) fn marker_answer(groups: Vec<(u32, Vec<Marker>)>) -> Answer {
    Box::new(move |addr: u32, args: &mut Args| {
        if addr != 0xb8d30 {
            return Ret::none();
        }
        let name = args.stack[1];
        let room = args.stack[2] as usize;
        let Some((_, markers)) = groups.iter().find(|(m, _)| *m == name) else {
            return Ret::eax(0);
        };
        let mem = args.mem[0].as_mut().expect("the records block");
        let n = markers.len().min(room);
        for (i, r) in markers.iter().take(n).enumerate() {
            mem.words[i * 28..(i + 1) * 28].copy_from_slice(r);
        }
        Ret::eax(n as u32)
    })
}
