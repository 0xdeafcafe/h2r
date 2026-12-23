//! `f6670` ([`sim_objects::vehicle_contact_sound`]) against the lifted body
//! on one memory (`crate::lifted_diff`; needs `H2_XBE`, else each test
//! passes without running). Every guest callee is a stub; what the
//! iterator and the marker lookup would leave in the frame (the index, the
//! marker, the vectors) is written into it first, on both sides, or by the
//! stubs' effects. The frame is compared where retail's locals lie.

use super::*;
use crate::lifted_diff::{Answer, Case, STACK, Stub, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use sim_objects::vehicle_contact_sound::{FRAME_BYTES, callee as c, global as g};

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const DEF2: u32 = 0x0064_2800;
const ROWS: u32 = 0x0064_2c00;
const CLOCK_AT: u32 = 0x0064_3000;
const TABLE_AT: u32 = 0x0064_3040;
const TABLE_ROWS: u32 = 0x0064_3400;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;
const TAG2: u32 = 0xe3e3_000a;
const NONE: u32 = u32::MAX;
/// The record's offset from the body (`+12a`).
const RECORD: u32 = 0x300;

type Writes = Vec<(u32, Vec<u8>)>;

fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn putf(w: &mut Writes, at: u32, v: f32) {
    put(w, at, v.to_bits());
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

async fn entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, flag) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    let al = vehicle_contact_sound::contact_sound(&mut rt, e.esp, object, flag).await;
    Ok(Ret::new(u32::from(al), 8))
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

/// What one case varies.
#[derive(Clone)]
struct Snd {
    def_flags: u8,
    flag: u32,
    ticks: u32,
    /// The iterator's indices, one per step; the marker it leaves.
    indices: Vec<u32>,
    marker: u32,
    /// The marker lookup's answer.
    found: u32,
    /// The iterator's id and the word at `l(88)`.
    id: u32,
    word: u16,
    /// The definition's rows: `(id, link, word)`.
    rows: Vec<(u32, u32, u16)>,
    /// The record's byte at `link * 8 + 1`.
    record_byte: u8,
    handle: u32,
    shape: u32,
    shape_ok: u32,
    probe: u32,
    /// The bytes at `+390 + index` and `+398 + index`.
    old: [u8; 2],
    sound: u32,
    quantised: Vec<u32>,
    floats: [f32; 4],
}

impl Snd {
    fn base() -> Snd {
        Snd {
            def_flags: 0,
            flag: 1,
            ticks: 5,
            indices: vec![0, 1],
            marker: 3,
            found: 1,
            id: 7,
            word: 0,
            rows: vec![(7, 0, 2)],
            record_byte: 5,
            handle: NONE,
            shape: 0,
            shape_ok: 1,
            probe: 1,
            old: [0x80, 0x40],
            sound: 0x1234,
            quantised: vec![0x55, 0x66],
            floats: [0.5, 0.25, 0.75, 2.0],
        }
    }
}

fn answers(v: &[(u32, Option<(u32, u32)>)]) -> &'static [Answer] {
    Box::leak(v.iter().map(|&(eax, effect)| Answer { eax, effect }).collect::<Vec<_>>().into_boxed_slice())
}

fn check(s: &Snd, what: &str) -> bool {
    let t = STACK - FRAME_BYTES;
    let l = |o: u32| t + o;
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, BODY, TAG);
    put16(&mut w, BODY + 0x12a, RECORD as u16);
    put16(&mut w, BODY + 0x118, 0x1f);
    put16(&mut w, BODY + 0x11a, 0x40);
    put(&mut w, BODY + 0xb4, s.handle);
    for (i, v) in [0.5f32, -0.25, 0.75].into_iter().enumerate() {
        putf(&mut w, BODY + 0x7c + 4 * i as u32, v);
    }
    for k in 0..4u32 {
        w.push((BODY + 0x390 + k, vec![s.old[0].wrapping_add(k as u8)]));
        w.push((BODY + 0x398 + k, vec![s.old[1].wrapping_add(k as u8 * 3)]));
    }
    w.push((BODY + 0x349, vec![0xaa]));
    put(&mut w, BODY + RECORD + 0x68, TAG2);
    for k in 0..4u32 {
        w.push((BODY + RECORD + 8 * k + 1, vec![s.record_byte.wrapping_add(k as u8)]));
    }
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    put(&mut w, TAGS + ((TAG2 & 0xffff) << 4) + 8, DEF2);
    w.push((DEF + 0x2ac, vec![s.def_flags]));
    put(&mut w, DEF + 0x2f0, s.rows.len() as u32);
    put(&mut w, DEF + 0x2f4, ROWS);
    put(&mut w, DEF + 0x288, s.sound);
    for (i, &(id, link, word)) in s.rows.iter().enumerate() {
        let r = ROWS + 0x4c * i as u32;
        put(&mut w, r + 0x44, id);
        put(&mut w, r + 0x48, link);
        put16(&mut w, r + 0x42, word);
    }
    put(&mut w, g::CLOCK, CLOCK_AT);
    put(&mut w, CLOCK_AT + 8, s.ticks);
    put(&mut w, g::SHAPES, TABLE_AT);
    put(&mut w, TABLE_AT + 0x44, TABLE_ROWS);
    let row = TABLE_ROWS + (s.handle & 0xffff).wrapping_mul(0xa0);
    if s.handle != NONE {
        put(&mut w, row + 4, 0x20);
        put(&mut w, row + 0x9c, s.shape);
    }
    putf(&mut w, 0x0045_dbc0, 1.0);
    putf(&mut w, 0x0045_dbd8, 0.0);
    putf(&mut w, g::BYTE_TO_LEVEL, 1.0 / 255.0);
    putf(&mut w, g::HALF, 0.5);
    putf(&mut w, g::SLIP_FLOOR, 0.125);
    putf(&mut w, g::SLIP_SCALE, 2.0);
    put(&mut w, g::SOUND_EAX, 0x111);
    put(&mut w, g::SOUND_ECX, 0x222);
    // What the iterator and the marker lookup leave in the frame.
    put(&mut w, l(0x60), s.id);
    put16(&mut w, l(0x88), s.word);
    for (i, v) in [s.floats[0], s.floats[1], s.floats[2]].into_iter().enumerate() {
        putf(&mut w, l(0x70 + 4 * i as u32), v);
        putf(&mut w, l(0xe8 + 4 * i as u32), v + 1.0);
    }
    putf(&mut w, l(0x44), s.floats[3]);

    let iterator: Vec<(u32, Option<(u32, u32)>)> = s
        .indices
        .iter()
        .map(|&i| (1, Some((l(0x7c), i))))
        .chain(std::iter::once((0, None)))
        .collect();
    let stubs = [
        Stub { second: Some((l(0x5c), s.marker)), script: answers(&iterator), ..Stub::new(c::NEXT_CONTACT, 0, 0, 0) },
        Stub { effect: Some((l(0x64), 0.5f32.to_bits())), second: Some((l(0x68), 0.25f32.to_bits())), ..Stub::new(c::FIND_MARKER, 3, 12, s.found) },
        Stub::new(c::SHAPE_TEST, 0, 0, s.shape_ok),
        Stub::new(c::GROUND_PROBE, 4, 16, s.probe),
        Stub { script: answers(&s.quantised.iter().map(|&q| (q, None)).collect::<Vec<_>>()), ..Stub::new(c::QUANTISE, 3, 12, 0) },
        Stub::new(c::PLAY_SOUND, 3, 12, 0),
        Stub::new(c::WAKE, 0, 0, 0),
    ];
    let case = Case {
        point: 0x000f_6670,
        writes: &w,
        regs: Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[OBJECT, s.flag],
        stubs: &stubs,
        watch: &[(t + 12, FRAME_BYTES - 12), (BODY + 0x340, 0x70)],
    };
    check_masked(&format!("f6670 {what}"), &case, &entry_fn, 0xff)
}

#[test]
fn the_typed_f6670_matches_the_lifted_one_over_the_gate_and_the_flag() {
    for def_flags in [0u8, 1, 0xfe, 0xff] {
        for flag in [0u32, 1, 0x100, 0x1ff, 0xffff_ffff] {
            let s = Snd { def_flags, flag, ..Snd::base() };
            if !check(&s, &format!("def flags {def_flags:#x} flag {flag:#x}")) {
                return;
            }
        }
    }
}

#[test]
fn the_typed_f6670_matches_the_lifted_one_over_the_steps() {
    for indices in [vec![], vec![0], vec![0, 1, 2], vec![3, 0]] {
        for marker in [0u32, 3, NONE] {
            for found in [0u32, 1, 2, 0x1_0001] {
                for flag in [0u32, 1] {
                    let s = Snd { indices: indices.clone(), marker, found, flag, ..Snd::base() };
                    if !check(&s, &format!("indices {indices:?} marker {marker:#x} found {found:#x} flag {flag}")) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_f6670_matches_the_lifted_one_over_the_rows() {
    for rows in [vec![], vec![(7u32, NONE, 0u16)], vec![(7, 0, 2)], vec![(9, 1, 1), (7, 2, 0x10)], vec![(7, 3, 0xfff0)]] {
        for record_byte in [0u8, 5, 0x7f, 0x80, 0xff] {
            for word in [0u16, 1, 0x100] {
                let s = Snd { rows: rows.clone(), record_byte, word, ..Snd::base() };
                if !check(&s, &format!("rows {rows:?} byte {record_byte:#x} word {word:#x}")) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_f6670_matches_the_lifted_one_over_the_levels() {
    let floats = [[0.5f32, 0.25, 0.75, 2.0], [0.0, 0.0, 0.0, 0.0], [f32::NAN, 1.0, 1.0, 1.0], [-1.0, 0.5, 4.0, -3.0]];
    for flag in [0u32, 1] {
        for ticks in [0u32, 1, 4, 7, 0xffff_fffe] {
            for handle in [NONE, 1, 0x1_0002] {
                for (shape, shape_ok, probe) in [(0u32, 1u32, 1u32), (0x99, 0, 0), (0x99, 1, 1), (0x99, 0x100, 0x100)] {
                    for old in [[0xffu8, 0xff], [0x80, 0x40], [0, 0]] {
                        let f = floats[(ticks as usize + handle as usize) % floats.len()];
                        let s = Snd { flag, ticks, handle, shape, shape_ok, probe, old, floats: f, ..Snd::base() };
                        if !check(&s, &format!("flag {flag} ticks {ticks:#x} handle {handle:#x} shape {shape:#x}/{shape_ok:#x}/{probe:#x} old {old:x?}")) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_f6670_matches_the_lifted_one_over_the_slip_and_the_sound() {
    for sound in [NONE, 0x1234] {
        for quantised in [vec![0x55u32, 0x66], vec![0x80, 0x80], vec![0u32], vec![0x1_0080]] {
            for flag in [0u32, 1] {
                for old in [[0x80u8, 0x66], [0x40, 0x80]] {
                    let s = Snd { sound, quantised: quantised.clone(), flag, old, ..Snd::base() };
                    if !check(&s, &format!("sound {sound:#x} quantised {quantised:x?} flag {flag} old {old:x?}")) {
                        return;
                    }
                }
            }
        }
    }
}
