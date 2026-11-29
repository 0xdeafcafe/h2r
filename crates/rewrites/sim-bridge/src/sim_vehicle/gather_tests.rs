//! `205be0` ([`sim_objects::vehicle_gather`]) against the lifted body on
//! one memory (`crate::lifted_diff`; needs `H2_XBE`, else each test passes
//! without running). Every guest callee is a stub; what a callee would leave
//! in the frame (the velocity, the marker block) and in the buffer (the
//! world matrix) is written into it first, on both sides. The frame and the
//! buffer are compared.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Regs, Ret};
use sim_objects::vehicle_gather::{FRAME_BYTES, addr as a};

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODY: u32 = 0x0064_1000;
const TAGS: u32 = 0x0064_2000;
const DEF: u32 = 0x0064_2400;
const ARR1: u32 = 0x0064_2800;
const ARR2: u32 = 0x0064_2c00;
const SHAPE: u32 = 0x0064_3000;
const TABLE_AT: u32 = 0x0064_3100;
const ROWS: u32 = 0x0064_3400;
const REC1: u32 = 0x0064_4000;
const REC2: u32 = 0x0064_4100;
const NODE: u32 = 0x0064_4200;
const BUF: u32 = 0x0064_8000;
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0xe3e3_0009;
const HANDLE: u32 = 0x0000_0003;
const NONE: u32 = u32::MAX;

type Writes = Vec<(u32, Vec<u8>)>;

fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn putf(w: &mut Writes, at: u32, v: f32) {
    put(w, at, v.to_bits());
}

async fn entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (buffer, object) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    let al = vehicle_gather::gather(&mut rt, e.esp, buffer, object).await;
    Ok(Ret::new(u32::from(al), 8))
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

#[derive(Clone)]
struct G {
    handle: u32,
    def_flags: u8,
    row_count: u32,
    count1: u32,
    count2: u32,
    /// The matrix's first word.
    matrix0: f32,
    /// The second array's rows: `(flags, link, word)`.
    rows: Vec<(u32, u32, u16)>,
    body_bit: u8,
    record_byte: u8,
    shape_word: u32,
    shape_flags: u8,
    finish: u32,
    word: u16,
    value: u32,
}

impl G {
    fn base() -> G {
        G {
            handle: HANDLE,
            def_flags: 0,
            row_count: 2,
            count1: 2,
            count2: 2,
            matrix0: 1.0,
            rows: vec![(0x30, 1, 2), (0x20, NONE, 0)],
            body_bit: 0x20,
            record_byte: 5,
            shape_word: 0x77,
            shape_flags: 1,
            finish: 0,
            word: 0,
            value: 0x3f00_0000,
        }
    }
}

fn check(g: &G, what: &str) -> bool {
    let t = STACK - 0x8 - FRAME_BYTES + 8;
    let l = |o: u32| t + o;
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, BODY, TAG);
    put(&mut w, BODY + 0xb4, g.handle);
    put(&mut w, BODY + 0x118, 0x32);
    put(&mut w, BODY + 0x11a, 0x300);
    w.push((BODY + 0x348, vec![g.body_bit]));
    for i in 0..3u32 {
        putf(&mut w, BODY + 0x1b0 + 4 * i, 1.5 - i as f32);
    }
    for k in 0..4u32 {
        w.push((BODY + 0x300 + 10 + 8 * k + 1, vec![g.record_byte.wrapping_add(k as u8 * 40)]));
    }
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + ((TAG & 0xffff) << 4) + 8, DEF);
    let dp = DEF + 0x2ac;
    w.push((dp, vec![g.def_flags]));
    put(&mut w, dp + 0x3c, g.count1);
    put(&mut w, dp + 0x40, ARR1);
    put(&mut w, dp + 0x44, g.count2);
    put(&mut w, dp + 0x48, ARR2);
    put(&mut w, dp + 0x4c, g.finish);
    put(&mut w, dp + 0x50, SHAPE);
    for k in 0..4u32 {
        put(&mut w, ARR1 + 0x4c * k, 0x1000 + k);
    }
    for (k, &(flags, link, word)) in g.rows.iter().enumerate() {
        let r = ARR2 + 0x4c * k as u32;
        put(&mut w, r, 0x2000 + k as u32);
        put(&mut w, r + 4, flags);
        w.push((r + 0x42, word.to_le_bytes().to_vec()));
        put(&mut w, r + 0x48, link);
    }
    w.push((SHAPE + 0x3c, vec![g.shape_flags]));
    for i in 0..6u32 {
        put(&mut w, SHAPE + 0x48 + 4 * i, g.shape_word + i);
    }
    put(&mut w, a::ROWS, TABLE_AT);
    put(&mut w, TABLE_AT + 0x44, ROWS);
    let row = ROWS + HANDLE * 0xa0;
    put(&mut w, row + 0x74, g.row_count);
    put(&mut w, row + 0x70, REC1);
    put(&mut w, REC1 + 0x40, REC2);
    put(&mut w, REC2 + 0x3c, NODE);
    for i in 0..3u32 {
        put(&mut w, NODE + 0x70 + 4 * i, 0x4000_0000 + i);
    }
    putf(&mut w, 0x0045_dbc0, 1.0);
    // The world matrix `ba160` leaves, and what the lookups leave.
    putf(&mut w, BUF + 8, g.matrix0);
    for i in 1..13u32 {
        putf(&mut w, BUF + 8 + 4 * i, 0.25 * i as f32 - 1.0);
    }
    for i in 0..3u32 {
        putf(&mut w, l(0x20 + 4 * i), 0.5 + i as f32);
        putf(&mut w, l(0x64 + 4 * i), 7.0 + i as f32);
        putf(&mut w, l(0x98 + 4 * i), 9.0 - i as f32);
    }
    w.push((l(0x38), g.word.to_le_bytes().to_vec()));

    let stubs = [
        Stub::new(a::ROOT_VELOCITY, 1, 4, 0),
        Stub::new(a::ROW_PREPARE, 0, 0, 0),
        Stub { xmm0: g.value, ..Stub::new(a::ROW_VALUE, 0, 0, 0) },
        Stub::new(a::WORLD_MATRIX, 1, 4, 0),
        Stub::new(a::NORMALIZE, 0, 0, 0),
        Stub::new(a::MARKER, 3, 12, 1),
        Stub::new(a::ROW_FINISH, 0, 0, 0),
        Stub::new(a::ROW_PLACE, 0, 0, 0),
    ];
    let case = Case {
        point: 0x0020_5be0,
        writes: &w,
        regs: Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &[BUF, OBJECT],
        stubs: &stubs,
        watch: &[(t, FRAME_BYTES), (BUF, 0x1000)],
    };
    check_masked(&format!("205be0 {what}"), &case, &entry_fn, 0xff)
}

#[test]
fn the_typed_gather_matches_the_lifted_one_over_the_gates() {
    for handle in [NONE, HANDLE] {
        for def_flags in [0u8, 1, 0xfe] {
            for row_count in [0u32, 1, 2, 0xffff_ffff] {
                let g = G { handle, def_flags, row_count, ..G::base() };
                if !check(&g, &format!("handle {handle:#x} flags {def_flags:#x} rows {row_count:#x}")) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_gather_matches_the_lifted_one_over_the_arrays() {
    for count1 in [0u32, 1, 3, 0xffff_ffff] {
        for count2 in [0u32, 1, 2, 0xffff_ffff] {
            for matrix0 in [1.0f32, 2.0, 0.0, f32::NAN] {
                let g = G { count1, count2, matrix0, ..G::base() };
                if !check(&g, &format!("counts {count1:#x} {count2:#x} matrix {matrix0}")) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_gather_matches_the_lifted_one_over_the_rows_and_the_shape() {
    for rows in [vec![(0u32, NONE, 0u16)], vec![(0x30, 1, 2), (0x20, NONE, 0)], vec![(0x10, 0, 0x10), (0x20, 3, 0xfff0)], vec![(0x30, 2, 0)]] {
        for body_bit in [0u8, 0x20, 0xdf] {
            for record_byte in [0u8, 5, 0x80, 0xff] {
                for (finish, shape_flags, word) in [(0u32, 1u8, 0u16), (1, 0, 1), (1, 1, 0), (1, 0xff, 3)] {
                    let g = G { rows: rows.clone(), body_bit, record_byte, finish, shape_flags, word, count2: 2, ..G::base() };
                    if !check(&g, &format!("rows {rows:x?} bit {body_bit:#x} byte {record_byte:#x} finish {finish} {shape_flags:#x} word {word}")) {
                        return;
                    }
                }
            }
        }
    }
}
