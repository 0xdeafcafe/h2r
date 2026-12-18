//! Differential cases for `path::search`: the path request `270930` and, through it, its island
//! (`270d90`, `26f3f0`, `270400`, the smoothing and the route search over the lifted callees).
//!
//! The state, the pathfinding element and the answer block are guest memory a case seeds
//! ([`Fixture::raw`]); the level is one square sector, so the lifted `26ccb0`, `26c590` and `26c4e0` trace over a
//! real graph. The answer block and the state are compared whole but for the words retail leaves as its
//! stack held them: the two pad words of each 28-byte waypoint.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg};

/// The answer block.
pub(super) const OUT: u32 = RAW_BASE;
/// The pathfinding element, and its arrays.
pub(super) const ELEMENT: u32 = RAW_BASE + 0x1000;
pub(super) const SECTORS: u32 = RAW_BASE + 0x2000;
pub(super) const LINKS: u32 = RAW_BASE + 0x3000;
pub(super) const VERTICES: u32 = RAW_BASE + 0x4000;
pub(super) const HINTS: u32 = RAW_BASE + 0x5000;
/// The structure bsp (`[0x4e0348]`): `+0xc4` a count and `+0xc8` the element.
pub(super) const BSP: u32 = RAW_BASE + 0x6000;
/// The path state: `0x14200` bytes.
pub(super) const STATE: u32 = RAW_BASE + 0x10000;
pub(super) const STATE_BYTES: usize = 0x14200;
pub(super) const NONE: u16 = 0xffff;

/// A block of guest bytes with typed puts.
pub(super) struct Block {
    at: u32,
    bytes: Vec<u8>,
}

impl Block {
    pub(super) fn new(at: u32, len: usize) -> Self {
        Self { at, bytes: vec![0; len] }
    }
    pub(super) fn u8(&mut self, o: usize, v: u8) {
        self.bytes[o] = v;
    }
    pub(super) fn u16(&mut self, o: usize, v: u16) {
        self.bytes[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    pub(super) fn u32(&mut self, o: usize, v: u32) {
        self.bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    pub(super) fn f32(&mut self, o: usize, v: f32) {
        self.u32(o, v.to_bits());
    }
    pub(super) fn vec3(&mut self, o: usize, v: [f32; 3]) {
        for (i, c) in v.into_iter().enumerate() {
            self.f32(o + 4 * i, c);
        }
    }
    pub(super) fn put(self, f: &mut Fixture) {
        f.raw.push((self.at, self.bytes));
    }
}

/// What a record of the state's list holds, from `+0xb0 + 0x44 * i`.
#[derive(Clone, Copy)]
pub(super) struct Record {
    pub(super) next: u16,
    pub(super) tag: u32,
    pub(super) kind: u16,
    pub(super) index: u32,
    pub(super) point: [f32; 3],
    pub(super) leg: u16,
}

/// The level: one walkable sector, a square of side 40 round the origin, its four vertices and the links
/// between them, and one hint of kind 3 (which no leg reads).
pub(super) fn sector(f: &mut Fixture) {
    // No moving frames are attached to a static pathfinding sector.
    for entry in 0..sim_ai::records::PathRefs::COUNT as i32 {
        f.ai.path_refs.set_object(entry, u32::MAX);
    }
    let mut e = Block::new(ELEMENT, 0x60);
    e.u32(0, 1);
    e.u32(4, SECTORS);
    e.u32(8, 4);
    e.u32(0xc, LINKS);
    e.u32(0x28, 4);
    e.u32(0x2c, VERTICES);
    e.u32(0x38, 1);
    e.u32(0x3c, HINTS);
    e.put(f);
    let mut s = Block::new(SECTORS, 8);
    s.u16(0, 1);
    s.u16(2, NONE);
    s.u32(4, 0);
    s.put(f);
    let corners = [[-20.0, -20.0, 0.0], [20.0, -20.0, 0.0], [20.0, 20.0, 0.0], [-20.0, 20.0, 0.0]];
    let mut v = Block::new(VERTICES, 48);
    for (i, c) in corners.into_iter().enumerate() {
        v.vec3(12 * i, c);
    }
    v.put(f);
    let mut l = Block::new(LINKS, 64);
    for i in 0..4usize {
        let o = 16 * i;
        l.u16(o, i as u16);
        l.u16(o + 2, ((i + 1) % 4) as u16);
        l.u16(o + 4, 0x80);
        l.u16(o + 6, NONE);
        l.u16(o + 8, NONE);
        l.u16(o + 0xa, NONE);
        l.u16(o + 0xc, 0);
        l.u16(o + 0xe, NONE);
    }
    l.put(f);
    let mut h = Block::new(HINTS, 20);
    h.u16(0, 3);
    h.u16(2, NONE);
    h.put(f);
    let mut b = Block::new(BSP, 0x100);
    b.u32(0xc4, 1);
    b.u32(0xc8, ELEMENT);
    b.put(f);
    let mut g = Block::new(0x004e_0348, 4);
    g.u32(0, BSP);
    g.put(f);
    // No bsp is loaded: `11bed0` answers none.
    let mut g = Block::new(0x0046_86c4, 4);
    g.u32(0, u32::MAX);
    g.put(f);
}

/// Path smoothing can search for nearby objects even in an empty level.
/// A zero head points back to slot zero. Both lists must end at NONE.
pub(super) fn level(f: &mut Fixture) {
    sector(f);
    super::objects::lists(f, &[]);
}

/// The state: awake, the goal 10 units east, no hash entries, and `records` from the first.
pub(super) fn state(f: &mut Fixture, awake: bool, limit: f32, first: u16, cost: f32, records: &[Record]) {
    let mut b = Block::new(STATE, STATE_BYTES);
    b.f32(0, 0.3);
    b.vec3(0x14, [0.0, 0.0, 0.0]);
    b.u16(0x20, 0);
    b.u8(0x54, u8::from(awake));
    b.vec3(0x58, [10.0, 0.0, 0.0]);
    b.u16(0x64, 0);
    b.u32(0x68, 0x1234);
    b.f32(0x6c, limit);
    b.u32(0x8c, ELEMENT);
    b.u16(0x90, first);
    b.f32(0x94, cost);
    for i in 0..4096 {
        b.u16(0x120b6 + 2 * i, NONE);
    }
    for (i, r) in records.iter().enumerate() {
        let o = 0xb0 + 0x44 * i;
        b.u16(o + 2, r.next);
        b.u32(o + 8, r.tag);
        b.u16(o + 0x10, r.kind);
        b.u32(o + 0x14, r.index);
        b.vec3(o + 0x18, r.point);
        b.u16(o + 0x3e, r.leg);
    }
    b.put(f);
    Block::new(OUT, 0x100).put(f);
}

pub(super) fn pad_masks(f: &mut Fixture) {
    // The two pad words of each 28-byte waypoint of the answer block.
    for i in 0..4 {
        let w = OUT + 0x30 + 0x1c * i;
        f.raw_masks.push((w + 0xa, 2));
        f.raw_masks.push((w + 0x1a, 2));
    }
}

pub(super) fn args() -> Args {
    Args::none().with_reg(Reg::Eax, STATE).with_stack(0, u32::MAX).with_stack(1, OUT)
}

fn asleep(f: &mut Fixture) {
    level(f);
    state(f, false, 0.0, NONE, 0.0, &[]);
    pad_masks(f);
}

fn no_record(f: &mut Fixture) {
    level(f);
    state(f, true, 0.0, NONE, 0.0, &[]);
    pad_masks(f);
}

/// One record of kind 3 (which asks no corner and no edge) at the goal, in the start's sector: `270d90` makes one leg of it.
fn one_leg(f: &mut Fixture) {
    level(f);
    state(f, true, 5.0, 0, 1.0, &[Record { next: NONE, tag: 0x42, kind: 3, index: 0, point: [10.0, 0.0, 0.0], leg: 0 }]);
    pad_masks(f);
}

/// Two records, both of a kind that asks nothing, on legs 0 and 1.
fn two_legs(f: &mut Fixture) {
    level(f);
    state(
        f,
        true,
        5.0,
        0,
        1.0,
        &[
            Record { next: 1, tag: 0x41, kind: 3, index: 0, point: [5.0, 0.0, 0.0], leg: 0 },
            Record { next: NONE, tag: 0x42, kind: 3, index: 0, point: [10.0, 0.0, 0.0], leg: 1 },
        ],
    );
    pad_masks(f);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let mut cases = vec![
        sim_ai::case!(0x270930, "a state that is not awake leaves the block", seed: asleep, args: args(), compare: [Ret, Raw]),
        sim_ai::case!(0x270930, "no record to start from", seed: no_record, args: args(), compare: [Ret, Raw]),
        sim_ai::case!(0x270930, "one record makes one leg", seed: one_leg, args: args(), compare: [Ret, Raw]),
        sim_ai::case!(0x270930, "two records make two legs", seed: two_legs, args: args(), compare: [Ret, Raw]),
    ];
    cases.extend(super::objects::cases());
    cases
}
