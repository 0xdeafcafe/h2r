//! Differential cases for `path::build2`: the path state's setup (`271300`, `2713c0`, `2713f0`), the best record for a
//! key (`270750`), the search (`2715a0`, `271630`) over the lifted callees, and the record at a sector (`272700`).
//!
//! The state, the pathfinding element and the out blocks are guest memory a case seeds ([`Fixture::raw`]); the level is
//! one square sector, as in `search.rs`. Every point carries the sector word `0xffff` (none), so no frame is used.
//! The words a case leaves as the stack held them are masked: the high half of a record's point's last dword.

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Entry, Reg, Ret, RetKind, Sig, Slot};

/// `272740` runs under native callers only. This gives the oracle retail's registers for it.
pub fn attractor_entries(addr: u32) -> Option<Entry> {
    fn vector(cx: &mut sim_ai::AiCx<'_>, at: u32) -> [f32; 3] {
        std::array::from_fn(|i| f32::from_bits(cx.mem_u32(at.wrapping_add(4 * i as u32))))
    }

    (addr == 0x272740).then(|| {
        Entry::new(addr, Sig::new(&[Reg::Eax, Reg::Edx, Reg::Esi, Reg::Ecx], 0, RetKind::None), |cx, args| {
            Box::pin(async move {
                let (start, end, near) = (vector(cx, args.eax()), vector(cx, args.edx()), vector(cx, args.esi()));
                let out = sim_ai::path::build2::closest_point_to_attractor(start, end, near);
                for (i, v) in out.into_iter().enumerate() {
                    cx.set_mem_u32(args.ecx() + 4 * i as u32, v.to_bits());
                }
                Ret::none()
            })
        })
    })
}

/// The out blocks of `270750`: the cost, the near distance and the direction.
const OUT: u32 = RAW_BASE;
const ELEMENT: u32 = RAW_BASE + 0x1000;
const SECTORS: u32 = RAW_BASE + 0x2000;
/// The structure bsp (`[0x4e0348]`): `+0xc4` a count and `+0xc8` the element.
const BSP: u32 = RAW_BASE + 0x6000;
/// A point of four words, a request of 20 words and a constraint of 7: inputs of `271300`.
const POINT: u32 = RAW_BASE + 0x7000;
const REQUEST: u32 = RAW_BASE + 0x7100;
const CONSTRAINT: u32 = RAW_BASE + 0x7200;
const MOVEMENT: u32 = RAW_BASE + 0x7300;
/// The path state: `0x14200` bytes.
const STATE: u32 = RAW_BASE + 0x10000;
const STATE_BYTES: usize = 0x14200;
const NONE: u16 = 0xffff;

struct Block {
    at: u32,
    bytes: Vec<u8>,
}

impl Block {
    fn new(at: u32, len: usize) -> Self {
        Self { at, bytes: vec![0; len] }
    }
    fn u8(&mut self, o: usize, v: u8) {
        self.bytes[o] = v;
    }
    fn u16(&mut self, o: usize, v: u16) {
        self.bytes[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, o: usize, v: u32) {
        self.bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, o: usize, v: f32) {
        self.u32(o, v.to_bits());
    }
    /// A point of four words: three floats and the sector word `0xffff`.
    fn point(&mut self, o: usize, v: [f32; 3]) {
        for (i, c) in v.into_iter().enumerate() {
            self.f32(o + 4 * i, c);
        }
        self.u16(o + 0xc, NONE);
    }
    fn put(self, f: &mut Fixture) {
        f.raw.push((self.at, self.bytes));
    }
}

/// The element: one sector (flags 0x1000), no links, no hints, and the bsp that holds it.
fn level(f: &mut Fixture) {
    let mut e = Block::new(ELEMENT, 0x60);
    e.u32(0, 1);
    e.u32(4, SECTORS);
    e.put(f);
    let mut s = Block::new(SECTORS, 8);
    s.u16(0, 0x1000);
    s.put(f);
    let mut b = Block::new(BSP, 0x100);
    b.u32(0xc4, 1);
    b.u32(0xc8, ELEMENT);
    b.put(f);
    let mut g = Block::new(0x004e_0348, 4);
    g.u32(0, BSP);
    g.put(f);
}

/// One record of the state's list, from `+0xb0 + 0x44 * i`.
#[derive(Clone, Copy)]
struct Record {
    prev: u16,
    next: u16,
    sector: u32,
    point: [f32; 3],
    step: f32,
    cost: f32,
}

/// The state with `records` and the hash entry of each, the extra goal `extra` and the goal if `goal`.
fn state(f: &mut Fixture, records: &[Record], extra: bool, goal: Option<f32>) {
    let mut b = Block::new(STATE, STATE_BYTES);
    b.f32(0, 0.3);
    b.point(0x14, [0.0, 0.0, 0.0]);
    b.u32(0x24, 0);
    if goal.is_some() {
        b.u8(0x54, 1);
    }
    b.point(0x58, [10.0, 0.0, 0.0]);
    b.u32(0x68, 7);
    b.f32(0x6c, goal.unwrap_or(0.0));
    b.u32(0x8c, ELEMENT);
    b.u16(0x90, NONE);
    b.f32(0x94, f32::MAX);
    b.f32(0x98, f32::MAX);
    if extra {
        b.u8(0x28, 1);
        b.u8(0x44, 1);
        b.point(0x2c, [3.0, 1.0, 0.0]);
        b.f32(0x3c, 2.0);
    }
    for i in 0..4096 {
        b.u16(0x120b6 + 2 * i, NONE);
    }
    for (i, r) in records.iter().enumerate() {
        let o = 0xb0 + 0x44 * i;
        b.u16(o, r.prev);
        b.u16(o + 2, r.next);
        b.u32(o + 8, r.sector);
        b.point(o + 0x18, r.point);
        b.f32(o + 0x28, r.step);
        b.f32(o + 0x2c, 1.5);
        b.f32(o + 0x30, r.cost);
        b.u16(o + 0x40, NONE);
        // The hash: the sector's low nine bits times eight is the slot.
        b.u16(0x120b6 + 2 * (((r.sector & 0x1ff) << 3) as usize), i as u16);
    }
    b.put(f);
    Block::new(OUT, 0x40).put(f);
    level(f);
}

fn chain() -> [Record; 2] {
    [
        Record { prev: NONE, next: 1, sector: 0x41, point: [1.0, 2.0, 0.0], step: 0.5, cost: 2.0 },
        Record { prev: 0, next: NONE, sector: 0x42, point: [4.0, 2.0, 0.0], step: 0.9, cost: 5.0 },
    ]
}

fn none(f: &mut Fixture) {
    state(f, &[], false, None);
    probe(f);
}

fn plain(f: &mut Fixture) {
    state(f, &chain(), false, None);
    probe(f);
}

fn with_extra(f: &mut Fixture) {
    state(f, &chain(), true, None);
    probe(f);
}

/// The point `270750` is asked about, 5 units east.
fn probe(f: &mut Fixture) {
    let mut p = Block::new(POINT, 16);
    p.point(0, [5.0, 0.0, 0.0]);
    p.put(f);
}

fn best_args(key: u32, near: u32, dir: u32) -> Args {
    Args::none()
        .with_reg(Reg::Eax, POINT)
        .with_reg(Reg::Edx, key)
        .with_reg(Reg::Ecx, STATE)
        .with_stack(0, OUT)
        .with_stack(1, near)
        .with_stack(2, dir)
}

/// `271300`'s inputs: a request of 20 words, a constraint and the movement words.
fn setup_inputs(f: &mut Fixture) {
    level(f);
    let mut s = Block::new(STATE, STATE_BYTES);
    s.u8(0x54, 1);
    s.u16(0xae, 9);
    s.u16(0x110b0, 9);
    s.u8(0xac, 1);
    s.u16(0x14188, 5);
    s.put(f);
    let mut r = Block::new(REQUEST, 80);
    for i in 0..20 {
        r.u32(4 * i, 0x1111_0000 + i as u32);
    }
    r.put(f);
    let mut c = Block::new(CONSTRAINT, 28);
    for i in 0..7 {
        c.u32(4 * i, 0x2222_0000 + i as u32);
    }
    c.put(f);
    let mut m = Block::new(MOVEMENT, 28);
    for i in 0..7 {
        m.u32(4 * i, 0x3333_0000 + i as u32);
    }
    m.put(f);
}

fn setup_args(constraint: u32, movement: u32) -> Args {
    Args::none()
        .with_reg(Reg::Eax, STATE)
        .with_reg(Reg::Ecx, constraint)
        .with_reg(Reg::Ebx, movement)
        .with_stack(0, REQUEST)
        .with_stack(1, 0x5555)
}

fn goal_inputs(f: &mut Fixture) {
    let mut g = Block::new(POINT, 16);
    g.point(0, [7.0, 8.0, 9.0]);
    g.put(f);
    Block::new(STATE, STATE_BYTES).put(f);
}

fn goal_args() -> Args {
    let mut a = Args::none().with_reg(Reg::Eax, POINT).with_reg(Reg::Ecx, STATE).with_stack(0, 0x77);
    a.xmm0 = 12.5f32.to_bits();
    a
}

/// Small blocks laid over the state, from its own offsets.
fn patch(f: &mut Fixture, at: u32, fill: impl FnOnce(&mut Block)) {
    let mut b = Block::new(STATE + at, 0x20);
    fill(&mut b);
    b.put(f);
}

/// The start: the sector, the start's `+0x1c`, a goal 10 units east or none.
fn start(f: &mut Fixture, goal: bool, sector: u32, high: f32) {
    state(f, &[], false, goal.then_some(1000.0));
    patch(f, 0x14, |b| b.point(0, [1.0, 2.0, 0.0]));
    patch(f, 0x1c, |b| b.f32(0, high));
    patch(f, 0x24, |b| b.u32(0, sector));
    patch(f, 0x58, |b| b.point(0, [11.0, 2.0, 0.0]));
}

fn start_plain(f: &mut Fixture) {
    start(f, false, 0, 1.0);
}

fn start_goal(f: &mut Fixture) {
    start(f, true, 0, 1.0);
}

fn start_outside(f: &mut Fixture) {
    start(f, false, 5, 1.0);
}

fn start_low(f: &mut Fixture) {
    start(f, false, 0, -2000.0);
}

fn start_far(f: &mut Fixture) {
    start(f, true, 0, 1.0);
    patch(f, 0x58, |b| b.point(0, [5000.0, 0.0, 0.0]));
}

fn no_element(f: &mut Fixture) {
    start(f, false, 0, 1.0);
    patch(f, 0x8c, |b| b.u32(0, 0));
}

fn state_args() -> Args {
    Args::none().with_reg(Reg::Esi, STATE)
}

fn search_args() -> Args {
    Args::none().with_reg(Reg::Eax, STATE)
}

fn loop_args() -> Args {
    Args::none().with_stack(0, STATE)
}

fn masks(f: &mut Fixture) {
    // The high half of the last dword of a record's point: the stack's, in retail.
    for i in 0..64u32 {
        f.raw_masks.push((STATE + 0xb0 + 0x44 * i + 0x26, 2));
    }
}

fn start_masked(f: &mut Fixture) {
    start_plain(f);
    masks(f);
}

fn start_goal_masked(f: &mut Fixture) {
    start_goal(f);
    masks(f);
}

/// `272740`: a segment and the point it is measured from.
fn segment_args(start: [f32; 3], end: [f32; 3], near: [f32; 3]) -> Args {
    let words = |v: [f32; 3]| v.map(f32::to_bits);
    Args::none()
        .with_mem(Slot::Reg(Reg::Eax), &words(start))
        .with_mem(Slot::Reg(Reg::Edx), &words(end))
        .with_mem(Slot::Reg(Reg::Esi), &words(near))
        .with_mem(Slot::Reg(Reg::Ecx), &[0; 3])
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x270750, "no record for the key: the largest cost and a zero direction", seed: none, args: best_args(0x41, OUT + 0x10, OUT + 0x20), compare: [Ret, Raw]),
        sim_ai::case!(0x270750, "no record for the key and no optional block", seed: none, args: best_args(0x41, 0, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x270750, "a record, no optional block", seed: plain, args: best_args(0x42, 0, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x270750, "a record, its near distance", seed: plain, args: best_args(0x42, OUT + 0x10, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x270750, "a record with an extra goal: the nearest point and its distance", seed: with_extra, args: best_args(0x42, OUT + 0x10, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x270750, "the chain walked back to the direction", seed: plain, args: best_args(0x42, OUT + 0x10, OUT + 0x20), compare: [Ret, Raw]),
        sim_ai::case!(0x270750, "the chain's first record has the direction", seed: plain, args: best_args(0x41, OUT + 0x10, OUT + 0x20), compare: [Ret, Raw]),
        sim_ai::case!(0x271300, "a constraint and movement words", seed: setup_inputs, args: setup_args(CONSTRAINT, MOVEMENT), compare: [Ret, Raw]),
        sim_ai::case!(0x271300, "no constraint and no movement words", seed: setup_inputs, args: setup_args(0, 0), compare: [Ret, Raw]),
        sim_ai::case!(0x2713c0, "the goal, its word and limit", seed: goal_inputs, args: goal_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2713f0, "no element", seed: no_element, args: state_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2713f0, "a sector outside the element", seed: start_outside, args: state_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2713f0, "a start no higher than -1000", seed: start_low, args: state_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2713f0, "a goal too far for the integer cost", seed: start_far, args: state_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2713f0, "the first record with no goal", seed: start_masked, args: state_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2713f0, "the first record with a goal is the best", seed: start_goal_masked, args: state_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2715a0, "no first record: the retry counter starts at 0x20", seed: no_element, args: search_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2715a0, "no first record: the counter counts up", seed: counting, args: search_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x2715a0, "no first record: the counter wraps to 0", seed: wrapping, args: search_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x271630, "an open list of one entry has nothing to expand", seed: start_masked, args: loop_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x271630, "a popped record at the goal's sector is the best", seed: reaches_goal, args: loop_args(), compare: [Ret, Raw]),
        sim_ai::case!(0x272740, "a point on the segment", seed: |_| {}, args: segment_args([3.5, 1.1, 0.2], [5.7, 1.3, -0.1], [3.0, 1.0, 0.3]), compare: [Mem]),
        sim_ai::case!(0x272740, "before the start: the end", seed: |_| {}, args: segment_args([1.0, 1.1, 0.0], [2.5, 1.5, 0.0], [3.0, 1.0, 0.3]), compare: [Mem]),
        sim_ai::case!(0x272740, "past the end: the end", seed: |_| {}, args: segment_args([9.0, 1.1, 0.0], [9.5, 1.5, 0.1], [3.0, 1.0, 0.3]), compare: [Mem]),
        sim_ai::case!(0x272740, "a segment with no length: the start", seed: |_| {}, args: segment_args([4.0, 1.1, 0.0], [4.0, 1.1, 0.0], [3.0, 1.0, 0.3]), compare: [Mem]),
        sim_ai::case!(0x272740, "a length that is not a number: the start", seed: |_| {}, args: segment_args([4.0, 1.1, 0.0], [f32::NAN, 1.1, 0.0], [3.0, 1.0, 0.3]), compare: [Mem]),
        sim_ai::case!(0x272700, "a sector's record in its own slot", seed: plain, args: record_args(0x42), compare: [Ret, Raw]),
        sim_ai::case!(0x272700, "no record for the sector", seed: plain, args: record_args(0x43), compare: [Ret, Raw]),
        sim_ai::case!(0x272700, "an empty hash", seed: none, args: record_args(0x41), compare: [Ret, Raw]),
        sim_ai::case!(0x272700, "a shared bucket: the next slot", seed: shared_bucket, args: record_args(0x241), compare: [Ret, Raw]),
        sim_ai::case!(0x272700, "a shared bucket, no record: the probe stops at none", seed: shared_bucket, args: record_args(0x441), compare: [Ret, Raw]),
        sim_ai::case!(0x272700, "the probe wraps from the last slot to the first", seed: wrapping_probe, args: record_args(0x11ff), compare: [Ret, Raw]),
    ]
}

/// `272700`'s registers: `edx` the state, `esi` the sector.
fn record_args(sector: u32) -> Args {
    Args::none().with_reg(Reg::Edx, STATE).with_reg(Reg::Esi, sector)
}

/// The hash laid over the state's: every slot none but `slots`, each (slot, record).
fn hash(f: &mut Fixture, slots: &[(usize, u16)]) {
    let mut h = Block::new(STATE + 0x120b6, 0x2000);
    for i in 0..0x1000 {
        h.u16(2 * i, NONE);
    }
    for &(slot, record) in slots {
        h.u16(2 * slot, record);
    }
    h.put(f);
}

/// Records at sectors 0x41 and 0x241, which share the bucket at slot 0x208: the second takes slot 0x209.
fn shared_bucket(f: &mut Fixture) {
    let mut rs = chain();
    rs[1].sector = 0x241;
    state(f, &rs, false, None);
    hash(f, &[(0x208, 0), (0x209, 1)]);
}

/// Eight records fill the bucket of sector 0x1ff (slots 0xff8 to 0xfff) and a ninth at sector 0x11ff, whose bucket
/// that is, wraps to slot 0.
fn wrapping_probe(f: &mut Fixture) {
    let rs: Vec<Record> = (0..9u32)
        .map(|k| Record { prev: NONE, next: NONE, sector: if k < 8 { 0x1ff + 0x200 * k } else { 0x11ff }, point: [k as f32, 0.0, 0.0], step: 0.5, cost: 1.0 })
        .collect();
    state(f, &rs, false, None);
    let slots: Vec<(usize, u16)> = (0..9).map(|k| (if k < 8 { 0xff8 + k } else { 0 }, k as u16)).collect();
    hash(f, &slots);
}

fn counting(f: &mut Fixture) {
    no_element(f);
    patch(f, 0x70, |b| b.u16(0, 5));
}

fn wrapping(f: &mut Fixture) {
    no_element(f);
    patch(f, 0x70, |b| b.u16(0, 0x20));
}

/// A first record at the goal's sector, already on the open list: the loop pops it and stops.
fn reaches_goal(f: &mut Fixture) {
    start_goal(f);
    masks(f);
    patch(f, 0x68, |b| b.u32(0, 0x41));
    patch(f, 0xae, |b| b.u16(0, 1));
    patch(f, 0xb0 + 8, |b| b.u32(0, 0x41));
    patch(f, 0x110b0, |b| {
        b.u16(0, 2);
        b.u16(6, 0);
        b.u16(8, 0);
    });
}
