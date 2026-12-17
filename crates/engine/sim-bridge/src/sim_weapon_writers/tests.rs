//! The typed weapon writers against the lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running). Every guest callee is a stub both sides see as a call, so the
//! callout log (registers and stack words) and the watched body are
//! compared along with `eax`. A case writes every word the typed side reads,
//! since it faults on the rest.

use super::*;
use crate::lifted_diff::{Case, Stub, check};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{EntryFn, Regs};

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
/// Past the third magazine's record (`+244`, `0x10` bytes), whose hold words
/// (`+250`, `+252`) the fill writes.
const BODY_SIZE: usize = 0x254;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const MAGAZINES: u32 = 0x0060_3000;
/// The weapon: slot 1.
const WEAPON: u32 = 0xe200_0001;
const TAG: u32 = 0x1234_0007;
const JUNK: u32 = 0xdead_beef;

type Writes = Vec<(u32, Vec<u8>)>;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// What a case varies.
#[derive(Clone)]
struct Scene {
    kind: u16,
    barrels: u32,
    /// The body's flags `+12c`.
    flags: u32,
    /// The magazines' state words, rounds words, and the idle bytes.
    states: [i16; 3],
    rounds: [i16; 3],
    idle: (u8, u8, u32),
    /// The magazine records' flags, capacity, per-fill and effects.
    mag: (u8, i16, i16, u32, u32),
    barrel_flags: u8,
}

impl Scene {
    fn new() -> Self {
        Scene { kind: 0, barrels: 2, flags: 0, states: [0; 3], rounds: [0; 3], idle: (0, 0, 0), mag: (0, 6, 3, 0xe1, 0xe2), barrel_flags: 0 }
    }
}

fn world(s: &Scene) -> Writes {
    let mut body = vec![0u8; BODY_SIZE];
    body[..4].copy_from_slice(&le(TAG));
    body[0x12c..0x130].copy_from_slice(&le(s.flags));
    body[0x178..0x17c].copy_from_slice(&le(s.idle.2));
    body[0x1a8] = s.barrel_flags;
    body[0x1a8 + 0x34] = s.barrel_flags ^ 0x81;
    body[0x20c] = s.idle.0;
    body[0x218] = s.idle.1;
    for i in 0..3 {
        let at = 0x224 + 0x10 * i;
        body[at..at + 2].copy_from_slice(&s.states[i].to_le_bytes());
        body[at + 8..at + 10].copy_from_slice(&s.rounds[i].to_le_bytes());
    }
    let mut w: Writes = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        // The header of slot 1: flags, kind, cluster, size, body address.
        (DATA_PTR + 12 + 2, vec![0, 0]),
        (DATA_PTR + 12 + 4, vec![0, 0]),
        (DATA_PTR + 12 + 6, (BODY_SIZE as u16).to_le_bytes().to_vec()),
        (DATA_PTR + 12 + 8, le(BODY)),
        (BODY, body),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + 7 * 16 + 8, le(DEF)),
        (DEF + 0x292, s.kind.to_le_bytes().to_vec()),
        (DEF + 0x2c4, le(MAGAZINES)),
        (DEF + 0x2d0, le(s.barrels)),
    ];
    for i in 0..3u32 {
        let r = MAGAZINES + 0x5c * i;
        w.push((r, vec![s.mag.0]));
        w.push((r + 0xa, s.mag.1.to_le_bytes().to_vec()));
        w.push((r + 0x14, s.mag.2.to_le_bytes().to_vec()));
        w.push((r + 0x38, le(s.mag.3 + i)));
        w.push((r + 0x48, le(s.mag.4 + i)));
    }
    w
}

const WATCH: &[(u32, u32)] = &[(BODY + 0x12c, 0x128)];

fn stubs(count: u32, notify: u32, effect: u32, replicate: u32) -> Vec<Stub> {
    vec![
        Stub::new(ROUNDS, 2, 8, count),
        Stub { ecx_out: Some(0x1058b0), ..Stub::new(SET_STATE, 3, 12, 0x1111) },
        Stub { check_live_in: true, ..Stub::new(NOTIFY, 2, 8, notify) },
        Stub::new(START_EFFECT, 3, 12, effect),
        Stub::new(ROUNDS_CHANGED, 2, 8, 0x2222),
        Stub::new(REPLICATE, 0, 0, replicate),
    ]
}

fn run(name: &str, point: &points::Point, w: &Writes, regs: Regs, stack: &[u32], st: &[Stub], entry: &EntryFn) -> bool {
    let case = Case { point: point.base, writes: w, regs, stack, stubs: st, watch: WATCH };
    check(name, &case, entry)
}

fn e_mark_4(cx: Cx) -> EntryFuture {
    Box::pin(barrel_mark_4(cx))
}
fn e_mark_20(cx: Cx) -> EntryFuture {
    Box::pin(barrel_mark_20(cx))
}
fn e_start(cx: Cx) -> EntryFuture {
    Box::pin(magazine_start(cx))
}
fn e_fill(cx: Cx) -> EntryFuture {
    Box::pin(magazine_fill(cx))
}
fn e_begin(cx: Cx) -> EntryFuture {
    Box::pin(magazine_begin(cx))
}

#[test]
fn the_barrel_marks_match_the_lifted_ones() {
    for (point, entry) in [(&points::WEAPON_BARREL_MARK_4, &e_mark_4 as &EntryFn), (&points::WEAPON_BARREL_MARK_20, &e_mark_20)] {
        for barrels in [0u32, 1, 2] {
            for barrel in [0i32, 1, 2, 3] {
                for flags in [0u8, 0xff, 0x24, 0x10] {
                    let w = world(&Scene { barrels, barrel_flags: flags, ..Scene::new() });
                    let regs = Regs { eax: WEAPON, ecx: barrel as u32, ..Default::default() };
                    let name = format!("{} barrels {barrels} barrel {barrel} flags {flags:#x}", point.name);
                    if !run(&name, point, &w, regs, &[], &[], entry) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn a_negative_barrel_answers_as_the_lifted_one_does_when_it_is_refused() {
    // A negative index passes the signed count test and writes before the
    // body; the typed side panics by name instead, so only the refused
    // side (a barrel at or past the count) is compared.
    let w = world(&Scene { barrels: -1i32 as u32, ..Scene::new() });
    let regs = Regs { eax: 0xe200_0001, ecx: 0, ..Default::default() };
    run("100390 negative count", &points::WEAPON_BARREL_MARK_4, &w, regs, &[], &[], &e_mark_4);
}

/// The magazine word as the stack holds it: junk above the index.
fn word(index: i32, junk: bool) -> u32 {
    if junk { 0xabcd_0000 | index as u16 as u32 } else { index as u32 }
}

#[test]
fn the_magazine_start_matches_the_lifted_one() {
    for kind in [0u16, 1] {
        for state in [-1i16, 0, 1, 2, 3, 4, 5, 6, 0x100] {
            for idle in [(0u8, 0u8, 0u32), (1, 0, 0), (0, 1, 0), (0, 0, 5)] {
                for (count, rounds, capacity) in [(0u32, 0i16, 6i16), (0xffff_ffff, 0, 6), (3, 0, 6), (3, 6, 6), (3, 7, 6), (0x0102_0305, 2, 6), (1, -1, 0)] {
                    for index in [0i32, 1, 2] {
                        let mut states = [0i16; 3];
                        let mut r = [0i16; 3];
                        states[index as usize] = state;
                        r[index as usize] = rounds;
                        let s = Scene { kind, states, rounds: r, idle, mag: (0, capacity, 3, 0xe1, 0xe2), ..Scene::new() };
                        let w = world(&s);
                        let st = stubs(count, 0x0a0b_0c0d, 0x1234_5678, 0x99);
                        let regs = Regs { edi: JUNK, ..Default::default() };
                        let name = format!("102a80 kind {kind} state {state} idle {idle:?} count {count:#x} rounds {rounds} index {index}");
                        if !run(&name, &points::WEAPON_MAGAZINE_START, &w, regs, &[WEAPON, word(index, index == 1)], &st, &e_start) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_magazine_fill_matches_the_lifted_one() {
    for flags in [0u32, 8, 0xff] {
        for (mag_flags, capacity, per_fill) in [(0u8, 6i16, 3i16), (1, 6, 3), (0, 2, 8), (0, 0, 3), (1, -1, 3), (0, 6, -2)] {
            for count in [0u32, 1, 2, 5, 0xffff_ffff, 0x0001_0005] {
                for rounds in [0i16, 1, 4, 6, -1] {
                    for index in [0i32, 1, 2] {
                        let mut r = [0i16; 3];
                        r[index as usize] = rounds;
                        let s = Scene { flags, rounds: r, mag: (mag_flags, capacity, per_fill, 0xe1, 0xe2), ..Scene::new() };
                        let w = world(&s);
                        let st = stubs(count, 0x0a0b_0c0d, 0x1234_5678, 0x99);
                        let regs = Regs { edi: word(index, index == 2), ..Default::default() };
                        let name = format!("102b90 flags {flags:#x} mag {mag_flags}/{capacity}/{per_fill} count {count:#x} rounds {rounds} index {index}");
                        if !run(&name, &points::WEAPON_MAGAZINE_FILL, &w, regs, &[WEAPON], &st, &e_fill) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_magazine_begin_matches_the_lifted_one() {
    for state in [-1i16, 0, 1, 2, 3, 4, 5, 6, 0x100] {
        for idle in [(0u8, 0u8, 0u32), (1, 0, 0), (0, 1, 0), (0, 0, 5)] {
            for index in [0i32, 1, 2] {
                let mut states = [0i16; 3];
                states[index as usize] = state;
                let s = Scene { states, idle, ..Scene::new() };
                let w = world(&s);
                let st = stubs(1, 0x0a0b_0c0d, 0x1234_5678, 0x99);
                let regs = Regs { edi: WEAPON, ..Default::default() };
                let name = format!("102cc0 state {state} idle {idle:?} index {index}");
                if !run(&name, &points::WEAPON_MAGAZINE_BEGIN, &w, regs, &[word(index, index == 1)], &st, &e_begin) {
                    return;
                }
            }
        }
    }
}
