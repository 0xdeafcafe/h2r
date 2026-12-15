//! The typed re-create pass against the lifted `d5640` on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running), for scenarios within retail's per-type limits: the lifted side
//! lays its mask out from the image's own table at `0x44074c`, the typed
//! side from `Limits::RETAIL` and the counts, and the two must make the
//! same objects in the same order. `bf380`, `18e470` and `bf0f0` are
//! stubs; the iterator `baeb0` and the palette and readiness leaves run
//! lifted on one side and in Rust on the other.
//!
//! The past-the-limit cases, which retail answers by spilling into the next
//! type's bits, are `sim_objects::placement_respawn`'s own tests.

use super::*;
use crate::lifted_diff::{Case, Stub, Writes, check, put};
use guest_layout::entry::Regs;
use map::limits::{OBJECT_TYPES, PLACEMENT_BLOCKS};

const SCNR: u32 = 0x0060_0000;
const ARRAY: u32 = 0x0060_1000;
const SLOTS: u32 = 0x0060_1100;
const BODIES: u32 = 0x0060_2000;
const POOL_AT: u32 = 0x0060_3000;
const PALETTES: u32 = 0x0060_4000;
/// Each type's records, `0x8000` apart.
const RECORDS: u32 = 0x0061_0000;
const JUNK: u32 = 0xdead_beef;

/// Retail's descriptors (`h2 disasm 0x468630`): their addresses and the
/// placement block, palette and stride words at `+a`.
const DESCRIPTORS: [(u32, [u16; 3]); OBJECT_TYPES] = [
    (0x0046_7a78, [0x60, 0x68, 0x54]),
    (0x0046_7b40, [0x70, 0x78, 0x54]),
    (0x0046_7cd0, [0x90, 0x98, 0x54]),
    (0x0046_7d98, [0x80, 0x88, 0x38]),
    (0x0046_7e60, [0xffff, 0xffff, 0xffff]),
    (0x0046_7f28, [0xffff, 0xffff, 0xffff]),
    (0x0046_7ff0, [0x50, 0x58, 0x5c]),
    (0x0046_8310, [0xa8, 0xb0, 0x48]),
    (0x0046_83d8, [0xb8, 0xc0, 0x44]),
    (0x0046_84a0, [0xc8, 0xd0, 0x54]),
    (0x0046_80b8, [0xd8, 0xe0, 0x50]),
    (0x0046_8180, [0x328, 0x330, 0x4c]),
    (0x0046_8568, [0x368, 0x370, 0x34]),
];

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn stride(t: usize) -> u32 {
    u32::from(DESCRIPTORS[t].1[2])
}

fn record(t: usize, i: u32) -> u32 {
    RECORDS + t as u32 * 0x8000 + i * stride(t)
}

/// One placement: its fields as `d5640` and its leaves read them.
#[derive(Clone, Copy)]
struct Placement {
    palette: u16,
    name: u16,
    flags: u8,
    word_26: u16,
    word_2c: u16,
    byte_2f: u8,
    byte_30: u8,
}

/// Unnamed, no palette entry, made whatever its readiness.
const PLAIN: Placement = Placement { palette: 0xffff, name: 0xffff, flags: 0, word_26: 0, word_2c: 0xffff, byte_2f: 0, byte_30: 0 };

/// A live object: its slot's salt, its source, type and placement index.
struct Object {
    salt: u16,
    source: u8,
    object_type: u8,
    index: i16,
}

/// The world: the scenario, its blocks of `blocks[t]` placements, the
/// palettes, the descriptors and the objects.
fn world(blocks: &[Vec<Placement>; OBJECT_TYPES], objects: &[Object], tags: &[u32]) -> Writes {
    let mut w = Writes::new();
    put(&mut w, respawn::addr::SCENARIO, SCNR);
    put(&mut w, respawn::addr::POOL, POOL_AT);
    put16(&mut w, respawn::addr::GLOBAL, 3);
    w.push((SCNR, vec![0; 0x400]));
    for (t, (at, words)) in DESCRIPTORS.iter().enumerate() {
        put(&mut w, respawn::addr::DESCRIPTORS + 4 * t as u32, *at);
        for (k, v) in words.iter().enumerate() {
            put16(&mut w, at + 0xa + 2 * k as u32, *v);
        }
        let Some(block) = PLACEMENT_BLOCKS[t] else { continue };
        assert_eq!(u32::from(words[0]), block);
        put(&mut w, SCNR + block, blocks[t].len() as u32);
        put(&mut w, SCNR + block + 4, record(t, 0));
        // One palette per type: entry `k` names `tags[k]`.
        let palette = PALETTES + t as u32 * 0x100;
        put(&mut w, SCNR + u32::from(words[1]), tags.len() as u32);
        put(&mut w, SCNR + u32::from(words[1]) + 4, palette);
        for (k, tag) in tags.iter().enumerate() {
            w.push((palette + 40 * k as u32, vec![0; 40]));
            put(&mut w, palette + 40 * k as u32 + 4, *tag);
        }
        for (i, p) in blocks[t].iter().enumerate() {
            let r = record(t, i as u32);
            w.push((r, vec![0; stride(t) as usize]));
            put16(&mut w, r, p.palette);
            put16(&mut w, r + 2, p.name);
            put8(&mut w, r + 4, p.flags);
            put16(&mut w, r + 0x26, p.word_26);
            put16(&mut w, r + 0x2c, p.word_2c);
            put8(&mut w, r + 0x2e, t as u8);
            put8(&mut w, r + 0x2f, p.byte_2f);
            put8(&mut w, r + 0x30, p.byte_30);
        }
    }
    put(&mut w, respawn::addr::OBJECTS, ARRAY);
    w.push((ARRAY, vec![0; 0x48]));
    put(&mut w, ARRAY + 0x38, objects.len() as u32);
    put(&mut w, ARRAY + 0x44, SLOTS);
    for (slot, o) in objects.iter().enumerate() {
        let header = SLOTS + 12 * slot as u32;
        let body = BODIES + 0x100 * slot as u32;
        w.push((header, vec![0; 12]));
        put16(&mut w, header, o.salt);
        put8(&mut w, header + 3, o.object_type);
        put(&mut w, header + 8, body);
        w.push((body, vec![0; 0x100]));
        put16(&mut w, body + 0x1a, o.index as u16);
        put8(&mut w, body + 0xaa, o.object_type);
        put8(&mut w, body + 0xab, o.source);
    }
    w
}

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(respawn_entry(cx))
}

const STUBS: &[Stub] = &[
    Stub::new(respawn::addr::COLLECT, 0, 0, 0x1111),
    Stub::new(respawn::addr::COMPACT, 0, 0, 0x2222),
    Stub::new(respawn::addr::CREATE, 5, 0x14, 0x3333),
];

fn run(name: &str, w: &Writes) -> bool {
    let regs = Regs { eax: JUNK, ecx: JUNK, edx: JUNK, ebx: JUNK, esi: JUNK, edi: JUNK, ..Default::default() };
    let case = Case { point: points::OBJECT_PLACEMENTS_RESPAWN.base, writes: w, regs, stack: &[], stubs: STUBS, watch: &[] };
    check(name, &case, &entry)
}

fn empty() -> [Vec<Placement>; OBJECT_TYPES] {
    std::array::from_fn(|_| Vec::new())
}

#[test]
fn an_empty_scenario_collects_and_compacts_per_type() {
    run("d5640 empty", &world(&empty(), &[], &[]));
}

/// Bipeds and vehicles at their retail limits (128 and 256): a biped from
/// placement 127, vehicles from placements 3 and 100, and a placed weapon,
/// whose index is not kept (-1), so it marks vehicle 255's bit as retail
/// does. A dead slot and a dynamic object mark nothing.
#[test]
fn a_retail_sized_scenario_makes_what_the_lifted_pass_makes() {
    let mut b = empty();
    b[0] = vec![PLAIN; 128];
    b[1] = vec![PLAIN; 256];
    b[2] = vec![PLAIN; 4];
    b[6] = vec![PLAIN, Placement { name: 0, ..PLAIN }, PLAIN];
    let objects = [
        Object { salt: 0xe001, source: 1, object_type: 0, index: 127 },
        Object { salt: 0xe002, source: 0, object_type: 1, index: 3 },
        Object { salt: 0, source: 1, object_type: 1, index: 7 },
        Object { salt: 0xe004, source: 1, object_type: 1, index: 100 },
        Object { salt: 0xe005, source: 1, object_type: 2, index: -1 },
        Object { salt: 0xe006, source: 2, object_type: 6, index: 2 },
    ];
    run("d5640 retail-sized", &world(&b, &objects, &[]));
}

/// Each of the placement's tests: its flags, the `+30` byte's word-`+26`
/// bit, the `+2c` word against `[4686c4]`, readiness by class, and a
/// palette entry whose kind counts (crates, `0x199f`) or whose tag is none.
#[test]
fn each_placement_test_matches_the_lifted_pass() {
    let mut b = empty();
    b[3] = vec![
        Placement { flags: 1, ..PLAIN },
        Placement { byte_30: 2, word_26: 1 << 3, ..PLAIN },
        Placement { byte_30: 2, word_26: 1, ..PLAIN },
    ];
    b[7] = vec![
        Placement { word_2c: 3, ..PLAIN },
        Placement { word_2c: 5, byte_2f: 0, ..PLAIN },
        Placement { word_2c: 5, byte_30: 1, ..PLAIN },
        Placement { word_2c: 5, byte_2f: 1, ..PLAIN },
    ];
    b[11] = vec![Placement { palette: 0, ..PLAIN }, Placement { palette: 1, ..PLAIN }, Placement { palette: 2, ..PLAIN }];
    let objects = [Object { salt: 0xe001, source: 1, object_type: 11, index: 2 }];
    run("d5640 tests", &world(&b, &objects, &[u32::MAX, 0x1234_0005]));
}
