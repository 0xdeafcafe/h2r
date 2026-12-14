//! The level's key filter pass `0x001eece0` against the lifted guest:
//! seeded key arrays over an invented structure (surfaces, breakable bits,
//! instances), `live_keys::filter_only` (the filtering, no held-face gate,
//! and no face appended: the return address is the harness's). The array
//! bytes, its size, the registers and the flags are compared; `eax` and the
//! stack below the entry are the declared scratch. A key the port does not
//! answer (type 0, 6 or 7) must decline and write nothing.
use super::*;

const ARRAY: u32 = 0x0063_6200;
const DATA: u32 = 0x0063_7000;
const SHAPE: u32 = 0x0063_6400;
const HEADER: u32 = 0x0068_0000;
const SURFACES: u32 = 0x0068_1000;
const BITS: u32 = 0x0068_2000;
const STRUCT: u32 = 0x0068_3000;
const INSTANCES: u32 = 0x0068_4000;
const DEFINITIONS: u32 = 0x0068_5000;
const SURFACES_5: u32 = 0x0068_6000;

/// The structure BSP and the active structure, the breakable bits and
/// their index (the level's data words the filter reads).
const STRUCTURE_BSP: u32 = 0x004e_0340;
const STRUCTURE_POINTER: u32 = 0x004e_0348;
const BREAKABLE_BITS: u32 = 0x004e_d280;
const BREAKABLE_INDEX: u32 = 0x0046_86c4;

const LEVEL_KEYS: Entry = Entry {
    point: &points::HAVOK_LEVEL_KEYS,
    eax: 0,
    dead: (0x400, 8),
};

/// Sixteen surfaces from `at`: a flags byte (breakable or not) at `+4` and
/// a breakable index byte at `+5`.
fn surfaces(m: &mut Ram<'_>, rng: &mut Rng, at: u32) {
    for i in 0..16 {
        let flags = if rng.chance(2) { 8 } else { 0 };
        m.word(at + 8 * i + 4, flags | rng.below(256) << 8);
    }
}

/// An invented level: random surfaces, random breakable bits, four
/// instances of three definitions.
fn level(m: &mut Ram<'_>, rng: &mut Rng) {
    m.word(STRUCTURE_BSP, HEADER);
    m.word(HEADER + 0x2c, SURFACES);
    surfaces(m, rng, SURFACES);
    m.word(BREAKABLE_BITS, BITS);
    m.word(BREAKABLE_INDEX, rng.below(4));
    for i in 0..0x80 {
        m.word(BITS + 4 * i, rng.next());
    }
    m.word(STRUCTURE_POINTER, STRUCT);
    m.word(STRUCT + 0x144, INSTANCES);
    m.word(STRUCT + 0x13c, DEFINITIONS);
    for i in 0..4 {
        m.word(INSTANCES + 0x58 * i + 0x34, rng.below(3));
    }
    for d in 0..3 {
        m.word(DEFINITIONS + 0xc8 * d + 0x9c, SURFACES_5 + 0x100 * d);
        surfaces(m, rng, SURFACES_5 + 0x100 * d);
    }
}

/// A key of type 1, 2 or 5 over the invented level; now and then one the
/// port declines (type 0, 6 or 7).
fn key(rng: &mut Rng) -> u32 {
    match rng.below(24) {
        0 => rng.below(1 << 29),
        1 => 6 << 29 | rng.below(1 << 16),
        2 => 7 << 29 | rng.below(1 << 16),
        3..=10 => 1 << 29 | rng.below(16),
        11..=15 => 2 << 29 | rng.below(1 << 16) | rng.below(1 << 13) << 16,
        _ => 5 << 29 | rng.below(4) | rng.below(16) << 16,
    }
}

fn setup<'a>(image: &'a [u8], rng: &mut Rng) -> (CpuAbi, Ram<'a>) {
    let mut m = fresh(image);
    level(&mut m, rng);
    m.store(DATA, &vec![0xcd; 0x100]);
    let size = rng.below(13);
    for i in 0..size {
        m.word(DATA + 4 * i, key(rng));
    }
    let flags = if rng.chance(2) { 0x8000_0000 } else { 0 };
    m.word(ARRAY, DATA);
    m.word(ARRAY + 4, size);
    m.word(ARRAY + 8, (size + rng.below(4)) | flags);
    m.word(STACK, HARNESS_EXIT);
    m.word(STACK + 4, SHAPE);
    let mut c = entry_cpu(rng, LEVEL_KEYS.point.base);
    c.esi = ARRAY;
    (c, m)
}

#[test]
#[ignore = "needs the XBE"]
fn level_keys_filter_matches_the_guest() {
    with_oracle("level key filter differential test", |oracle, image| {
        const CASES: u32 = 800;
        let mut native = 0;
        for n in 0..CASES {
            let mut rng =
                Rng(0x3c6e_f372_fe94_f82b ^ u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let (c, m) = setup(image, &mut rng);
            let ok = check(
                oracle,
                &LEVEL_KEYS,
                &c,
                &m,
                |c, g, _| sim_collision_bridge::mopp::live_keys::filter_only(c, g),
                None,
                &format!("case {n}"),
            );
            native += u32::from(ok);
        }
        report("level key filter", native, CASES);
    });
}
