//! The typed `dbfb0`, `dbc80`, `d8cb0` and `d9110` against the lifted bodies on one
//! memory (`crate::lifted_diff`; needs `H2_XBE`, else the tests pass without
//! running). Every guest callee is a stub both sides see as a call, but the
//! stack probe `320560` under `dbc80`, the damage information `d5b60`, and
//! `d9020`, `db090` and `daaa0` under `d8cb0`, which run lifted on one side
//! and as Rust on the other. Each test runs seeded worlds (the seed names a
//! failing case) and holds the lifted side to the x87 stack it started
//! with. `eax` is compared whole for `dbfb0` and `dbc80` and not at all for
//! `d8cb0` and `d9110`, whose one caller reads none of it.

use super::*;
use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, check_balanced};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::Regs;
use sim_objects::damage::guest::{MODE_RECORD, ONE, SMALL, ZERO};
use sim_objects::damage::section;

const MAX: u32 = u32::MAX;
const ARRAY: u32 = 0x0066_0000;
const DATA_PTR: u32 = 0x0066_0100;
/// Slot `n`'s body at `BODIES + n * 0x400`.
const BODIES: u32 = 0x0066_1000;
const TAGS: u32 = 0x0066_3000;
/// Tag `t`'s definition at `DEFS + t * 0x400`.
const DEFS: u32 = 0x0066_4000;
const INFO: u32 = 0x0066_8000;
const SECTIONS: u32 = 0x0066_8400;
const GLOBALS_AT: u32 = 0x0066_8800;
const BLOCK: u32 = 0x0066_8a00;
const ROWS: u32 = 0x0066_8c00;
const VECTOR: u32 = 0x0066_9000;
const RECORDS_AT: u32 = 0x0066_9100;
const RECORD_DATA: u32 = 0x0066_9200;
const MODE_AT: u32 = 0x0066_9800;
const ACTORS_AT: u32 = 0x0066_9900;
const ACTOR_DATA: u32 = 0x0066_a000;
const ACTOR_DEF: u32 = 0x0066_9a00;
const TIME: u32 = 0x0066_9b00;
const FRAME: u32 = 0x0066_9c00;
const FIRST: u32 = 0x0066_9d00;
const DAMAGE_DEF: u32 = 0x0066_9e00;
const RECORD: u32 = 0x0066_b000;
const SEEDS: u32 = 300;

fn body(slot: u32) -> u32 {
    BODIES + slot * 0x400
}

fn def(tag: u32) -> u32 {
    DEFS + tag * 0x400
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

/// The tables and slots 1 to 3 (slot 1 the object, tag 5; the others tag
/// 6); tag 5's `+38` names tag 7, whose `+60`/`+64` give `d5b60` the
/// information.
fn base(w: &mut W, r: &mut Rng) {
    w.f32(ONE, 1.0).f32(ZERO, 0.0).f32(SMALL, 1.0e-4);
    w.u32(points::OBJECTS.base, ARRAY).u32(ARRAY + DATA, DATA_PTR).u32(points::TAG_ENTRIES.base, TAGS);
    for tag in [5u32, 6, 7] {
        w.u32(TAGS + (tag << 4) + 8, def(tag)).zero(def(tag), 0x300);
    }
    for slot in 1..4u32 {
        w.u32(DATA_PTR + 12 * slot, 0).u32(DATA_PTR + 12 * slot + 8, body(slot));
        w.zero(body(slot), 0x300).u32(body(slot), if slot == 1 { 5 } else { 6 });
    }
    w.u32(def(5) + 0x38, r.pick(&[7, 7, 7, MAX])).u32(def(7) + 0x60, r.pick(&[0, 1, 1])).u32(def(7) + 0x64, INFO);
    w.zero(INFO, 0x100);
    w.u32(MODE_RECORD, MODE_AT).u32(MODE_AT + 8, r.pick(&[1, 1, 2])).u8(MODE_AT + 0x0c, 0);
}

fn regs() -> Regs {
    Regs { eax: 0xdead_beef, ecx: 0x1234_5678, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

#[allow(clippy::too_many_arguments)]
fn run(name: &str, w: &W, regs: Regs, stack: &[u32], stubs: &[Stub], watch: &[(u32, u32)], mask: u32, entry: &guest_layout::entry::EntryFn, point: u32) -> bool {
    let case = Case { point, writes: &w.0, regs, stack, stubs, watch };
    check_balanced(name, &case, entry, mask)
}

// ---- dbfb0 ----

fn pending_fn(cx: Cx) -> EntryFuture {
    Box::pin(pending_entry(cx))
}

#[test]
fn the_typed_pending_damage_matches_the_lifted_one() {
    let s = STACK - effects::PENDING_FRAME;
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x00db_fb00);
        let mut w = W::default();
        base(&mut w, &mut r);
        w.u8(body(1) + 0x10a, r.pick(&[0, 0, 0, 4, 0xfb]) as u8);
        w.u32(effects::GLOBALS, GLOBALS_AT).u32(GLOBALS_AT + 0x144, BLOCK).u32(BLOCK + 0x14, r.pick(&[0x0e11_0005, 0x0e11_0005, MAX]));
        w.zero(s, effects::PENDING_FRAME);
        for k in 0..3u32 {
            w.u32(VECTOR + 4 * k, r.next());
        }
        let vector = r.pick(&[0, VECTOR]);
        let stubs = [
            // The record's flag word as the data step leaves it.
            Stub { effect: Some((s + 4, r.next())), ecx_out: Some(0xffff), ..Stub::new(effects::DATA_INIT, 1, 4, 0x6660) },
            Stub { check_live_in: true, ..Stub::new(effects::INSTANCE, 6, 0x18, r.next()) },
        ];
        let flags = [r.pick(&[0, 1, 0x100]), r.pick(&[0, 1, 0xff00]), r.pick(&[0, 0x80, 0x200])];
        let regs = Regs { edi: handle(1), esi: vector, ..regs() };
        let name = format!("dbfb0 seed {seed}");
        if !run(&name, &w, regs, &flags, &stubs, &[(s, effects::PENDING_FRAME)], MAX, &pending_fn, points::DAMAGE_PENDING.base) {
            return;
        }
    }
}

// ---- dbc80 ----

fn effects_fn(cx: Cx) -> EntryFuture {
    Box::pin(section_effects_entry(cx))
}

const fn masks(kept: u32, then: u32) -> [Answer; 3] {
    [Answer { eax: kept, effect: None }, Answer { eax: then, effect: None }, Answer { eax: MAX, effect: None }]
}

/// `db810`'s answers: the regions kept, then the masks the made objects
/// clear (the last all ones, so the loop ends).
static KEEP_NONE: [Answer; 3] = masks(0, MAX);
static KEEP_SOME: [Answer; 3] = masks(0x0000_0005, 0x0000_0003);
static KEEP_HIGH: [Answer; 3] = masks(0x8000_0010, 0x0000_0001);

#[test]
fn the_typed_section_effects_match_the_lifted_one() {
    let s = STACK - effects::EFFECTS_FRAME;
    let bytes = body(1) + 0x200;
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x00db_c800);
        let mut w = W::default();
        base(&mut w, &mut r);
        let b = body(1);
        w.u32(INFO + 0xe0, r.pick(&[0, 3, 7, 18])).u16(b + 0xe0, r.next() as u16).u16(b + 0xe2, r.next() as u16);
        w.u32(b + 0xb4, r.pick(&[MAX, 0x0002, 0x7702])).u32(def(5) + 0x40, r.pick(&[MAX, 0x0999_0006, 0x0999_0006]));
        let n = r.pick(&[0, 1, 3, 6, 6]);
        w.u16(b + 0x118, (n * 10 + r.pick(&[0, 9])) as u16).u16(b + 0x11a, 0x200);
        w.zero(bytes, 0x60);
        for i in 0..n {
            w.u8(bytes + i, r.pick(&[0xff, 0, 2, 0]) as u8);
        }
        for at in [0x28u32, 0x2c, 0x70, 0x74, 0x78, 0x7c, 0x80, 0x84] {
            w.u32(b + at, r.next());
        }
        w.u32(effects::RECORDS, RECORDS_AT).u32(RECORDS_AT + 0x44, RECORD_DATA);
        w.u32(body(2) + 0xb4, r.pick(&[MAX, 3]));
        w.zero(s + 0x24, 0xc4);
        let script: &'static [Answer] = match r.next() % 3 {
            0 => &KEEP_NONE,
            1 => &KEEP_SOME,
            _ => &KEEP_HIGH,
        };
        let stubs = [
            Stub::new(effects::LEVELS, 0, 0, r.next()),
            Stub { script, ..Stub::new(effects::REGION_MASK, 2, 8, 0) },
            Stub::new(effects::RECORD_BEGIN, 1, 4, 0x1a20),
            Stub::new(effects::RECORD_END, 1, 4, r.next()),
            // The placement's own words and the place's point.
            Stub { effect: Some((s + 0x24 + 0x10, r.next())), ..Stub::new(effects::PLACEMENT_NEW, 3, 0x0c, 0x7930) },
            Stub { effect: Some((s + 0x40, r.next())), ..Stub::new(effects::PLACE, 0, 0, 0x9dd0) },
            Stub { effect: Some((s + 0x64, r.next())), ..Stub::new(effects::ORIENT, 1, 4, 0xa1d0) },
            Stub::new(effects::OBJECT_NEW, 1, 4, r.pick(&[MAX, handle(2)])),
            Stub::new(effects::RELEASE, 2, 8, r.next()),
        ];
        let levels = r.pick(&[0, 0x0005, 0xffff_0000, 0x0001_00ff]);
        let regions = r.pick(&[0, 0x0003, 0x8000_0002]);
        let regs = Regs { ecx: r.next(), ..regs() };
        // The probe's words, the placement, the body's words and region bytes.
        let watch = [(STACK - 8, 8), (s + 0x24, 0xc4), (b + 0xe0, 4), (bytes, 0x60)];
        let name = format!("dbc80 seed {seed} n {n}");
        if !run(&name, &w, regs, &[handle(1), levels, regions], &stubs, &watch, MAX, &effects_fn, points::DAMAGE_SECTION_EFFECTS.base) {
            return;
        }
    }
}

// ---- d8cb0 ----

fn body_fn(cx: Cx) -> EntryFuture {
    Box::pin(body_entry(cx))
}

const FLOATS: [u32; 7] = [0, 0x3f00_0000, 0x3f80_0000, 0x4000_0000, 0xbf80_0000, 0x3e80_0000, 0x7fc0_0000];

#[test]
fn the_typed_body_damage_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x00d8_cb00);
        let mut w = W::default();
        base(&mut w, &mut r);
        let b = body(1);
        // `daaa0`'s: the body's section count `+120` and records at `+122`,
        // the span floor, the level scale and the game time.
        w.f32(section::SPAN_FLOOR, 1.0).f32(section::LEVEL_SCALE, 16.0);
        w.u32(section::GAME_TIME, TIME).u16(TIME + 2, 30);
        w.u16(b + 0x120, r.pick(&[0, 0x10]) as u16).u16(b + 0x122, 0x200).zero(b + 0x200, 0x10);
        w.u8(b + 0xaa, r.pick(&[0, 0, 1, 2]) as u8).f32(b + 0xe4, f32::from_bits(r.pick(&FLOATS))).f32(b + 0xec, r.float());
        w.u16(b + 0x10a, r.pick(&[0, 0, 4, 0x80, 0x4000, 0x0484]) as u16).u32(b + 0x12c, r.pick(&[MAX, 0x0003]));
        w.u16(b + 0x138, r.pick(&[0, 3, 0xffff]) as u16).u32(b + 0x13c, r.pick(&[MAX, 0x0001])).u32(b + 0xd4, r.pick(&[MAX, 0x0042]));
        w.u32(def(5) + 0x260, r.pick(&[MAX, 0x0e22_0008]));
        // The instance's frame, its section pointer and the information.
        w.zero(FRAME, 0x34).u32(FRAME, r.pick(&[0, FIRST, FIRST])).u32(FRAME + 4, INFO).f32(FRAME + 0x1c, r.float()).u32(FRAME + 0x30, r.next());
        w.u16(FIRST + 6, r.pick(&[0, 1, 0xffff, 5]) as u16);
        w.u8(INFO, r.pick(&[0, 0x20, 0x80, 0xa0]) as u8).u16(INFO + 8, r.pick(&[0, 1, 0xffff]) as u16).u32(INFO + 0xbc, r.pick(&[0, 2, 2]));
        w.u32(INFO + 0xc0, SECTIONS).f32(INFO + 0x2c, r.float()).f32(INFO + 0x30, r.float());
        w.zero(SECTIONS, 0x70);
        for i in 0..2u32 {
            w.u8(SECTIONS + 0x38 * i + 4, r.pick(&[0, 1, 0x80, 0x81]) as u8).f32(SECTIONS + 0x38 * i + 8, f32::from_bits(r.pick(&FLOATS)));
            w.f32(SECTIONS + 0x38 * i + 0x24, r.float());
        }
        w.zero(DAMAGE_DEF, 0x50).u16(DAMAGE_DEF + 2, r.pick(&[0, 1]) as u16).u8(DAMAGE_DEF + 4, r.pick(&[0, 2, 0x20, 0x22]) as u8);
        w.u32(DAMAGE_DEF + 0x40, r.next()).u32(DAMAGE_DEF + 0x44, r.next());
        w.zero(RECORD, 0x90).u8(RECORD + 4, r.pick(&[0, 1]) as u8).u16(RECORD + 0x7c, r.pick(&[0xffff, 0, 1, 4]) as u16).u8(RECORD + 0x84, r.next() as u8);
        w.u32(body::global::GLOBALS, GLOBALS_AT).u32(GLOBALS_AT + 0x150, r.pick(&[0, 3])).u32(GLOBALS_AT + 0x154, ROWS);
        for i in 0..3u32 {
            w.u32(ROWS + 0xb4 * i + 0x10, r.next()).u32(ROWS + 0xb4 * i + 0x14, r.next());
        }
        w.u32(body::global::ACTORS, ACTORS_AT).u32(ACTORS_AT + 0x44, ACTOR_DATA).u32(ACTOR_DATA + 3 * 0x888 + 0x54, r.next());
        w.f32(ACTOR_DEF + 0x40, r.float()).f32(body::global::EFFECT_FLOOR, 0.5);
        // What the stack holds at `e-8`, the high bytes `d5d20` is handed.
        w.u32(STACK - 8, r.pick(&[0, 0xabcd_ef00]));
        let float = |r: &mut Rng| r.float().to_bits();
        let stubs = [
            Stub { xmm0: float(&mut r), ..Stub::new(body::callee::NORM, 1, 4, 0x5d20) },
            Stub { xmm0: float(&mut r), ..Stub::new(body::callee::EFFECT_SCALE, 2, 8, 0x5bc0) },
            Stub::new(body::callee::ATTACH, 2, 8, 0x58c0),
            Stub { xmm0: r.pick(&FLOATS), ..Stub::new(body::callee::TEAM_RATE, 0, 0, 0x9720) },
            Stub::new(body::callee::OBJECT_TEST, 3, 0x0c, r.pick(&[0, 1, 0x100])),
            Stub::new(body::callee::DEPLETE, 4, 0x10, 0x6800),
            // 1e4a10 never touches XMM0. A null result keeps the original stun time.
            Stub { preserve_xmm0: true, ..Stub::new(body::callee::ACTOR_DEFINITION, 0, 0, r.pick(&[0, ACTOR_DEF])) },
            Stub::new(body::callee::RECHARGE_EFFECT, 4, 0x10, 0x6780),
        ];
        let regs = Regs { edi: FRAME, ..regs() };
        // The frame, the body's vitality, ticks and flags, its section
        // records, and the record's byte.
        let watch = [(FRAME, 0x34), (b + 0xe0, 0x30), (b + 0x200, 0x10), (RECORD + 0x84, 1), (STACK + 8, 4)];
        let name = format!("d8cb0 seed {seed}");
        if !run(&name, &w, regs, &[handle(1), DAMAGE_DEF, RECORD], &stubs, &watch, 0, &body_fn, points::BODY_DAMAGE.base) {
            return;
        }
    }
}

// ---- d9110 ----

fn shield_fn(cx: Cx) -> EntryFuture {
    Box::pin(shield_entry(cx))
}

#[test]
fn the_typed_shield_damage_matches_the_lifted_one() {
    for seed in 0..SEEDS {
        let mut r = Rng::new(seed ^ 0x00d9_1100);
        let mut w = W::default();
        base(&mut w, &mut r);
        let b = body(1);
        w.u32(section::GAME_TIME, TIME).u16(TIME + 2, 30);
        w.u8(b + 0xaa, r.pick(&[0, 0, 1, 2]) as u8).f32(b + 0xf0, f32::from_bits(r.pick(&FLOATS)));
        w.u16(b + 0x10a, r.pick(&[0, 0, 0, 2, 8, 0x10, 0x80, 0x0a]) as u16).u32(b + 0x12c, r.pick(&[MAX, 0x0003]));
        w.u16(b + 0x104, r.pick(&[0, 0x7fff, 12]) as u16).u32(b + 0xd4, r.pick(&[MAX, 0x0042]));
        w.zero(FRAME, 0x34).u32(FRAME + 4, INFO).f32(FRAME + 0x1c, r.float()).u32(FRAME + 0x30, r.next());
        w.u16(INFO + 0xcc, r.pick(&[0, 1, 0xffff]) as u16).f32(INFO + 0x94, r.float()).f32(INFO + 0x98, r.float());
        w.f32(INFO + 0xa0, r.float()).u32(INFO + 0xa8, r.pick(&[MAX, 0x0e33_0009]));
        w.zero(DAMAGE_DEF, 0x50).u16(DAMAGE_DEF, r.pick(&[0, 3, 3]) as u16).u16(DAMAGE_DEF + 2, r.pick(&[0, 1]) as u16);
        w.u32(DAMAGE_DEF + 0x40, r.next()).u32(DAMAGE_DEF + 0x44, r.next());
        w.zero(RECORD, 0x90).u8(RECORD + 0x68, r.pick(&[0, 0, 1]) as u8);
        w.zero(ROWS, 0xb4 * 2);
        for i in 0..2u32 {
            w.u32(ROWS + 0xb4 * i + 0x10, r.next()).u32(ROWS + 0xb4 * i + 0x14, r.next());
        }
        w.u32(body::global::ACTORS, ACTORS_AT).u32(ACTORS_AT + 0x44, ACTOR_DATA).u32(ACTOR_DATA + 3 * 0x888 + 0x54, r.next());
        w.f32(ACTOR_DEF + 0x48, r.float());
        w.u32(STACK - 8, r.pick(&[0, 0xabcd_ef00]));
        let float = |r: &mut Rng| r.float().to_bits();
        let stubs = [
            Stub { xmm0: float(&mut r), ..Stub::new(shield_damage::NORM, 1, 4, 0x5d80) },
            Stub::new(shield_damage::ROW, 1, 4, r.pick(&[0, ROWS, ROWS + 0xb4])),
            Stub { xmm0: r.pick(&FLOATS), ..Stub::new(shield_damage::EFFECT_SCALE, 2, 8, 0x5bc0) },
            Stub::new(shield_damage::SHIELD_DEPLETED, 0, 0, 0x6a70),
            Stub::new(shield_damage::RECHARGE_EFFECT, 4, 0x10, 0x6780),
            // As for body damage, the lookup preserves the fallback time in XMM0.
            Stub { preserve_xmm0: true, ..Stub::new(shield_damage::ACTOR_DEFINITION, 0, 0, r.pick(&[0, ACTOR_DEF])) },
            Stub::new(shield_damage::ATTACH, 2, 8, 0x58c0),
        ];
        // The frame, the body's shield, ticks and flags, and the argument
        // slots the stun time's product and ticks are left in.
        let watch = [(FRAME, 0x34), (b + 0xf0, 4), (b + 0x104, 8), (STACK + 8, 8)];
        let name = format!("d9110 seed {seed}");
        if !run(&name, &w, regs(), &[handle(1), DAMAGE_DEF, RECORD, FRAME], &stubs, &watch, 0, &shield_fn, points::SHIELD_DAMAGE.base) {
            return;
        }
    }
}
