//! The typed `d72e0`, `d73c0`, `d6f90`, `d9e70`, `d9ff0`, `da860` and `d7ae0`
//! against the lifted bodies on one memory (`crate::lifted_diff`; needs
//! `H2_XBE`, else the tests pass without running). Every guest callee is a
//! stub both sides see as a call, but the perpendicular `11d000` and the draw
//! `259a0`, which run lifted on one side and as Rust on the other. Each
//! test runs seeded worlds (the seed names a failing case) drawn from the
//! values that steer the branches, and holds the lifted side to the x87
//! stack it started with (`check_balanced`). `eax` is compared on `al` for
//! `d72e0` and `d73c0`, whole for `d6f90` and `d7ae0`, and not at all for
//! the three whose callers read none of it.

use super::*;
use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, check_balanced};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::Regs;
use sim_objects::damage::guest::{MODE_RECORD, ONE, SMALL, ZERO};
use sim_objects::damage::scale::{RANDOM, RANGE_SCALE};

const MAX: u32 = u32::MAX;
const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
/// Slot `n`'s body at `BODIES + n * 0x400`.
const BODIES: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_3000;
/// Tag `t`'s definition at `DEFS + t * 0x200`.
const DEFS: u32 = 0x0064_4000;
const RECORD: u32 = 0x0064_6000;
/// In another 64 KiB page than the headers: `d72e0` hands the team test
/// its pointer's high half when it read it.
const MODE_AT: u32 = 0x0065_0200;
const SEED_AT: u32 = 0x0064_6300;
const FOUND: u32 = 0x0064_6400;
const SLOT: u32 = 0x0064_6600;
const NEAR: u32 = 0x0064_6700;
const OWNER: u32 = 0x0064_6800;
const BLOCKS: u32 = 0x0064_7000;
const ENTRIES: u32 = 0x0064_7400;
const INFO: u32 = 0x0064_7800;
const LIST: u32 = 0x0064_7c00;
const STATE: u32 = 0x0064_7e00;
const MASK: u32 = 0x0064_7f00;
const KEY: u32 = 0x0bad_00c0;
const END_WORD: u32 = 0x4848;
const SEEDS: u32 = 300;

fn body(slot: u32) -> u32 {
    BODIES + slot * 0x400
}

fn def(tag: u32) -> u32 {
    DEFS + tag * 0x200
}

fn handle(slot: u32) -> u32 {
    0xe200_0000 | slot
}

#[derive(Default)]
struct W(Vec<(u32, Vec<u8>)>);

impl W {
    fn u32(&mut self, at: u32, v: u32) -> &mut Self {
        self.0.push((at, v.to_le_bytes().to_vec()));
        self
    }
    fn u16(&mut self, at: u32, v: u16) -> &mut Self {
        self.0.push((at, v.to_le_bytes().to_vec()));
        self
    }
    fn u8(&mut self, at: u32, v: u8) -> &mut Self {
        self.0.push((at, vec![v]));
        self
    }
    fn f32(&mut self, at: u32, v: f32) -> &mut Self {
        self.u32(at, v.to_bits())
    }
    fn zero(&mut self, at: u32, len: u32) -> &mut Self {
        self.0.push((at, vec![0; len as usize]));
        self
    }
}

const FLOATS: [u32; 6] = [0, 0x3f00_0000, 0x3f80_0000, 0x4000_0000, 0xbf80_0000, 0x3e80_0000];

/// The tables, slots 1 to 3 (slot 1 the object, tag 5; slots 2 and 3 its
/// children, tag 6), the record (tag 1), the mode and the stream.
fn base(w: &mut W, r: &mut Rng) {
    w.f32(ONE, 1.0).f32(ZERO, 0.0).f32(SMALL, 1.0e-4).u32(RANGE_SCALE, 0x3780_0080);
    w.u32(RANDOM, SEED_AT).u32(SEED_AT, r.next());
    w.u32(points::OBJECTS.base, ARRAY).u32(ARRAY + DATA, DATA_PTR).u32(points::TAG_ENTRIES.base, TAGS);
    for tag in [1u32, 5, 6, 7] {
        w.u32(TAGS + (tag << 4) + 8, def(tag)).zero(def(tag), 0x100);
    }
    for slot in 1..4u32 {
        let header = DATA_PTR + 12 * slot;
        w.u32(header, 0).u32(header + 8, body(slot));
        w.zero(body(slot), 0x200).u32(body(slot), if slot == 1 { 5 } else { 6 });
        w.u32(body(slot) + 0x0c, MAX).u32(body(slot) + 0x10, MAX).u32(body(slot) + 0x14, MAX).u32(body(slot) + 0x13c, MAX);
    }
    w.u32(MODE_RECORD, MODE_AT).u32(MODE_AT + 8, r.pick(&[1, 2])).u8(MODE_AT + 0x0c, 0);
    w.zero(RECORD, 0x80).u32(RECORD, 1).u32(RECORD + 4, r.pick(&[0, 0x40]));
    w.u32(RECORD + 0x0c, r.pick(&[handle(1), MAX])).u16(RECORD + 0x10, r.next() as u16).u32(RECORD + 0x18, r.pick(&[MAX, 0x1818]));
    w.zero(FOUND, 0x140).u32(FOUND + 0x13c, r.pick(&[MAX, 5]));
}

fn regs() -> Regs {
    Regs { eax: 0xdead_beef, ecx: 0x1234_5678, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn run(name: &str, w: &W, regs: Regs, stack: &[u32], stubs: &[Stub], watch: &[(u32, u32)], mask: u32, entry: &guest_layout::entry::EntryFn, point: u32) -> bool {
    let case = Case { point, writes: &w.0, regs, stack, stubs, watch };
    check_balanced(name, &case, entry, mask)
}

// ---- d72e0 ----

fn test_fn(cx: Cx) -> EntryFuture {
    Box::pin(test_entry(cx))
}

#[test]
fn the_typed_area_test_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x0072_e000);
        let mut w = W::default();
        base(&mut w, &mut r);
        let b = body(1);
        w.u8(DATA_PTR + 12 + 2, r.pick(&[0, 0, 0x10]) as u8).u32(b + 4, r.pick(&[0, 0, 1]));
        w.u8(b + 0xaa, r.pick(&[0, 1, 2, 12]) as u8).u32(b + 0x13c, r.pick(&[MAX, 0xe001_0001])).u16(b + 0x138, r.next() as u16);
        let mut flags = 0;
        for bit in [1u32, 8, 0x8000] {
            if r.next() % 2 == 0 {
                flags |= bit;
            }
        }
        w.u32(def(1) + 0x0c, r.pick(&[0, 0, 2])).u32(def(1) + 0x14, flags);
        let stubs = [Stub::new(area_test::LOOKUP, 1, 4, r.pick(&[0, FOUND])), Stub::new(area_test::TEAM, 0, 0, r.pick(&[0, 1, 0x100]))];
        let regs = Regs { eax: handle(1), ..regs() };
        let name = format!("d72e0 seed {seed}");
        if !run(&name, &w, regs, &[RECORD], &stubs, &[], 0xff, &test_fn, points::DAMAGE_AREA_TEST.base) {
            return;
        }
    }
}

// ---- d73c0 ----

fn mark_fn(cx: Cx) -> EntryFuture {
    Box::pin(mark_entry(cx))
}

#[test]
fn the_typed_area_mark_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x0073_c000);
        let mut w = W::default();
        base(&mut w, &mut r);
        w.f32(area_test::MARK_SCALE, f32::from_bits(r.pick(&[0x3f80_0000, 0x3f00_0000, 0x4000_0000])));
        w.u32(SLOT, r.pick(&[0, 1, 1, 0x100]));
        w.u8(body(1) + 0xaa, r.pick(&[0, 12, 12]) as u8).u32(def(5) + 0xbc, r.pick(&[0, 2, 2]));
        w.u32(def(1) + 0x14, r.pick(&[0, 0x1000, 0x1000, 0x1400]));
        let stubs = [Stub { xmm0: r.pick(&FLOATS), ..Stub::new(area_test::DIFFICULTY, 1, 4, 0x9700) }];
        let regs = Regs { esi: SLOT, ..regs() };
        // The slot, the stream, and the object's argument slot the
        // difficulty's answer is written over.
        let watch = [(SLOT, 4), (SEED_AT, 4), (STACK + 4, 8)];
        let name = format!("d73c0 seed {seed}");
        if !run(&name, &w, regs, &[handle(1), RECORD], &stubs, &watch, 0xff, &mark_fn, points::DAMAGE_AREA_MARK.base) {
            return;
        }
    }
}

// ---- d6f90 ----

fn blocked_fn(cx: Cx) -> EntryFuture {
    Box::pin(blocked_entry(cx))
}

const fn casts(fail: usize) -> [Answer; 8] {
    let mut a = [Answer { eax: 0x0101, effect: None }; 8];
    if fail < 8 {
        a[fail] = Answer { eax: 0x0200, effect: None };
    }
    a
}

static ALL_HIT: [Answer; 8] = casts(8);
static FIRST_BACK_CLEAR: [Answer; 8] = casts(1);
static LAST_BACK_CLEAR: [Answer; 8] = casts(7);
static OUT_CLEAR: [Answer; 8] = casts(2);
static FIRST_CLEAR: [Answer; 8] = casts(0);

#[test]
fn the_typed_area_blocked_matches_the_lifted_one() {
    let f = STACK - area_test::BLOCKED_FRAME;
    let result = f + 0x4c;
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x006f_9000);
        let mut w = W::default();
        base(&mut w, &mut r);
        w.u8(body(1) + 0xaa, r.pick(&[0, 1, 1, 2]) as u8).f32(def(1) + 0x18, f32::from_bits(r.pick(&[0, 0x3f00_0000, 0x4000_0000])));
        // Slot 1's parent chain: none, or slot 2 under slot 3.
        if r.next() % 2 == 0 {
            w.u32(body(1) + 0x14, handle(2)).u32(body(2) + 0x14, handle(3));
        }
        for k in 0..3u32 {
            w.f32(RECORD + 0x30 + 4 * k, r.float()).f32(NEAR + 4 * k, r.float());
        }
        let script: &'static [Answer] = match r.next() % 5 {
            0 => &ALL_HIT,
            1 => &FIRST_BACK_CLEAR,
            2 => &LAST_BACK_CLEAR,
            3 => &FIRST_CLEAR,
            _ => &OUT_CLEAR,
        };
        // The frame, and the hit the casts leave in the result.
        w.zero(f, area_test::BLOCKED_FRAME);
        for k in 0..3u32 {
            w.f32(result + 8 + 4 * k, r.float());
        }
        let stubs = [
            Stub { script, ..Stub::new(area_test::CAST, 6, 0x18, 0) },
            Stub::new(area_test::NORMALIZE, 0, 0, 0x0bf0),
            Stub::new(area_test::ROOT, 0, 0, r.pick(&[MAX, handle(3)])),
        ];
        let regs = Regs { ebx: handle(1), esi: NEAR, ..regs() };
        // The offset, the perpendicular and the cross product, the delta
        // and the hit, and the result's cleared word.
        let watch = [(f + 8, 0x0c), (f + 0x1c, 0x18), (f + 0x34, 0x18), (result + 0x24, 2), (SEED_AT, 4)];
        let name = format!("d6f90 seed {seed}");
        if !run(&name, &w, regs, &[RECORD], &stubs, &watch, MAX, &blocked_fn, points::DAMAGE_AREA_BLOCKED.base) {
            return;
        }
    }
}

// ---- d9e70 ----

fn spawn_fn(cx: Cx) -> EntryFuture {
    Box::pin(spawn_entry(cx))
}

#[test]
fn the_typed_state_spawn_matches_the_lifted_one() {
    let f = STACK - state_tail::SPAWN_FRAME;
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x009e_7000);
        let mut w = W::default();
        base(&mut w, &mut r);
        w.zero(f, state_tail::SPAWN_FRAME);
        w.u32(OWNER, r.next()).u32(OWNER + 4, r.next()).u32(OWNER + 8, r.next());
        let marker = r.pick(&[MAX, 0, 0x55]);
        let stubs = [
            Stub::new(state_tail::MARKER, 3, 0x0c, r.pick(&[0, 1, 0x1_0000])),
            Stub::new(state_tail::DATA_INIT, 1, 4, 0x6660),
            // The place writes two of the words copied into the record.
            Stub { effect: Some((f + 0xf0, r.next())), second: Some((f + 0xd0, r.next())), ..Stub::new(state_tail::PLACE, 0, 0, 0xa300) },
            Stub::new(state_tail::AREA, 2, 8, 0x6c80),
        ];
        let byte = r.next() & 0x3f;
        let regs = Regs { esi: OWNER, edi: handle(1), ecx: r.pick(&[byte, 0x0100 | byte]), ..regs() };
        let watch = [(f + 8, 0x88), (SEED_AT, 4)];
        let name = format!("d9e70 seed {seed} marker {marker:#x}");
        if !run(&name, &w, regs, &[0x0077_0077, marker, byte], &stubs, &watch, 0, &spawn_fn, points::DAMAGE_STATE_SPAWN.base) {
            return;
        }
    }
}

// ---- d9ff0 ----

fn end_fn(cx: Cx) -> EntryFuture {
    Box::pin(end_entry(cx))
}

#[test]
fn the_typed_state_end_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x009f_f000);
        let mut w = W::default();
        base(&mut w, &mut r);
        w.u32(def(5) + 0x38, r.pick(&[MAX, 7, 7]));
        w.u32(def(7) + 0x50, r.pick(&[0, 1, 2])).u32(def(7) + 0x54, BLOCKS).zero(BLOCKS, 2 * 0x38).zero(ENTRIES, 0x100);
        for j in 0..2u32 {
            w.u32(BLOCKS + j * 0x38 + 0x1c, r.pick(&[0, 1, 3])).u32(BLOCKS + j * 0x38 + 0x20, ENTRIES + j * 0x80);
            for k in 0..3u32 {
                let at = ENTRIES + j * 0x80 + k * 0x10;
                w.u32(at, r.pick(&[END_WORD, END_WORD, 0x77])).u32(at + 0x0c, r.pick(&[MAX, 6, 5]));
            }
        }
        // Slot 1's children, slots 2 and 3.
        w.u32(body(1) + 0x10, r.pick(&[MAX, handle(2), handle(2)])).u32(body(2) + 0x0c, handle(3));
        w.u32(body(2) + 4, r.pick(&[0, 1 << 26])).u32(body(3) + 4, r.pick(&[0, 1 << 26])).u32(body(3), r.pick(&[5, 6]));
        let stubs = [Stub::new(state_tail::DESTROYED, 1, 4, 0x6bc0)];
        let regs = Regs { eax: handle(1), ..regs() };
        let name = format!("d9ff0 seed {seed}");
        if !run(&name, &w, regs, &[END_WORD], &stubs, &[], 0, &end_fn, points::DAMAGE_STATE_END.base) {
            return;
        }
    }
}

// ---- da860 ----

fn regions_fn(cx: Cx) -> EntryFuture {
    Box::pin(regions_entry(cx))
}

#[test]
fn the_typed_state_regions_match_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x00a8_6000);
        let mut w = W::default();
        base(&mut w, &mut r);
        let n = r.pick(&[0, 1, 3, 4, 5, 7, 9]);
        w.zero(INFO, 0x100).u32(INFO + 0xe0, n).u32(INFO + 0xe4, LIST).zero(LIST, 9 * 0x14);
        for i in 0..9u32 {
            w.u32(LIST + i * 0x14 + 8, r.pick(&[KEY, KEY, 5])).u32(LIST + i * 0x14 + 0x0c, r.pick(&FLOATS));
        }
        w.zero(STATE, 0x50).u32(STATE + 0x3c, KEY).u32(MASK, r.next());
        let (any, high) = (r.next(), 0xffff_0000 | (r.next() & 0x55));
        let word = r.pick(&[0, any, high]);
        // The mask, the stream and the information's argument slot the
        // draw is written over.
        let watch = [(MASK, 4), (SEED_AT, 4), (STACK + 4, 16)];
        let name = format!("da860 seed {seed} count {n} word {word:#x}");
        if !run(&name, &w, regs(), &[INFO, STATE, word, MASK], &[], &watch, 0, &regions_fn, points::DAMAGE_STATE_REGIONS.base) {
            return;
        }
    }
}

// ---- d7ae0 ----

fn owner_fn(cx: Cx) -> EntryFuture {
    Box::pin(owner_entry(cx))
}

#[test]
fn the_typed_owner_chain_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x007a_e000);
        let mut w = W::default();
        base(&mut w, &mut r);
        // The table's count and element size, each slot's salt and type
        // byte, and a chain: slot 1 under slot 2 under slot 3, or less.
        w.u32(ARRAY + 0x38, r.pick(&[2, 4, 4])).u32(ARRAY + 0x24, 12);
        for slot in 1..4u32 {
            let header = DATA_PTR + 12 * slot;
            w.u16(header, r.pick(&[0xe200, 0xe200, 0, 0x1200]) as u16).u8(header + 3, r.pick(&[0, 1, 2, 2]) as u8);
        }
        w.u32(body(1) + 0x14, r.pick(&[MAX, handle(2)])).u32(body(2) + 0x14, r.pick(&[MAX, handle(3)]));
        let stubs = [Stub::new(owner_chain::callee::LOOKUP, 1, 4, r.pick(&[0, FOUND, FOUND]))];
        let object = r.pick(&[handle(1), handle(1), MAX]);
        let regs = Regs { eax: object, ..regs() };
        let name = format!("d7ae0 seed {seed}");
        if !run(&name, &w, regs, &[], &stubs, &[], MAX, &owner_fn, points::DAMAGE_OWNER_CHAIN.base) {
            return;
        }
    }
}
