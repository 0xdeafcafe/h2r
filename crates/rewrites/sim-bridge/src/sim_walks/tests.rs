//! The walks and the type update dispatch against the lifted originals on
//! one memory (`crate::lifted_diff`): `b6f10`, `b7060`, `b7150` and
//! `108c60`, every callee a stub that writes nothing. Needs the base XBE
//! (`H2_XBE`); without it the cases pass untested.

use super::*;
use crate::lifted_diff::{Case, Stub, check};
use guest_layout::entry::{Cx, Regs};
use guest_layout::object::header;

const ARRAY: u32 = 0x0060_0000;
const DATA_AT: u32 = 0x0060_1000;
const BITMAP_AT: u32 = 0x0060_2000;
const OWNER: u32 = 0x0060_3000;
const STATE: u32 = 0x0060_4000;
const BODIES: u32 = 0x0060_5000;
const BODY_STRIDE: u32 = 0x100;
const DESCRIPTOR: u32 = 0x0060_8000;
const LEVELS: u32 = 0x0060_9000;

const ELEMENT_SIZE: u32 = 0x24;
const HIGH_WATER: u32 = 0x38;
const DATA: u32 = 0x44;
const BITMAP: u32 = 0x48;
const LIST: u32 = 0x1d00;
const LIST_COUNT: u32 = 0x1d80;
const ACTIVE: u8 = header::ACTIVE | header::AWAKE;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn handle(slot: u32) -> u32 {
    ((0x8000 + slot) << 16) | slot
}

/// The pool: `high` slots, `live` occupied with their flags; the slots in
/// `skip` have body `+c0` bit 3. The list owner holds `list`.
fn pool(live: &[(u32, u8)], skip: &[u32], high: u32, list: &[u32]) -> Vec<(u32, Vec<u8>)> {
    let mut writes = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + ELEMENT_SIZE, le(12)),
        (ARRAY + HIGH_WATER, le(high)),
        (ARRAY + DATA, le(DATA_AT)),
        (ARRAY + BITMAP, le(BITMAP_AT)),
        (0x0051_07f0, le(OWNER)),
        (0x004d_e2f4, le(STATE)),
        (OWNER + LIST_COUNT, le(list.len() as u32)),
        (STATE, vec![0xff; 8]),
    ];
    let mut bitmap = vec![0u32; 4];
    for (i, &h) in list.iter().enumerate() {
        writes.push((OWNER + LIST + 4 * i as u32, le(handle(h))));
    }
    for &(slot, flags) in live {
        bitmap[(slot >> 5) as usize] |= 1 << (slot & 31);
        let mut header = vec![0u8; 12];
        header[..2].copy_from_slice(&(0x8000u16 + slot as u16).to_le_bytes());
        header[2] = flags;
        header[3] = 1;
        let body = BODIES + BODY_STRIDE * slot;
        header[8..12].copy_from_slice(&body.to_le_bytes());
        writes.push((DATA_AT + 12 * slot, header));
        let mut b = vec![0u8; 0xc4];
        b[0xc0] = if skip.contains(&slot) { 8 } else { 0 };
        writes.push((body, b));
    }
    writes.push((BITMAP_AT, bitmap.iter().flat_map(|w| w.to_le_bytes()).collect()));
    writes
}

fn stubs() -> Vec<Stub> {
    vec![
        Stub::new(0x000b_c470, 1, 4, 0x11),
        Stub::new(0x0010_9580, 1, 4, 0x12),
        Stub::new(0x000b_c820, 1, 4, 0x13),
        Stub::new(0x0010_9660, 0, 0, 0x14),
        Stub::new(0x000f_d910, 0, 0, 7),
        Stub::new(0x000b_83b0, 2, 8, 0x15),
        Stub::new(0x000b_8460, 2, 8, 0x16),
        Stub::new(0x000b_f380, 0, 0, 9),
    ]
}

fn pre(cx: Cx) -> EntryFuture {
    Box::pin(pre_entry(cx))
}
fn post(cx: Cx) -> EntryFuture {
    Box::pin(post_entry(cx))
}
fn finalize(cx: Cx) -> EntryFuture {
    Box::pin(finalize_entry(cx))
}
fn type_update(cx: Cx) -> EntryFuture {
    Box::pin(type_update_entry(cx))
}

fn run(name: &str, point: u32, writes: Vec<(u32, Vec<u8>)>, f: fn(Cx) -> EntryFuture) {
    let stubs = stubs();
    let case = Case {
        point,
        writes: &writes,
        regs: Regs { eax: 0x1111, ecx: 0x2222, edx: 0x3333, ebx: 0x4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
        stack: &[],
        stubs: &stubs,
        watch: &[(DATA_AT, 12 * 64), (STATE, 8)],
    };
    check(name, &case, &f);
}

#[test]
fn the_pre_walk_matches_the_lifted_b6f10() {
    let cases: [(&str, Vec<(u32, u8)>, Vec<u32>, u32, Vec<u32>); 5] = [
        ("empty", vec![], vec![], 0, vec![]),
        ("list only", vec![(1, ACTIVE), (2, ACTIVE | header::POST)], vec![], 3, vec![1, 2]),
        (
            "mixed headers",
            vec![(0, ACTIVE), (1, ACTIVE | header::NEW), (2, header::ACTIVE), (3, ACTIVE | header::POST), (33, ACTIVE), (40, ACTIVE)],
            vec![3],
            41,
            vec![3, 33],
        ),
        ("a word boundary", vec![(31, ACTIVE), (32, ACTIVE), (63, ACTIVE)], vec![], 64, vec![]),
        ("a list entry that is not live", vec![(5, ACTIVE)], vec![], 6, vec![9, 5]),
    ];
    for (name, live, skip, high, list) in cases {
        run(&format!("b6f10 {name}"), 0x000b_6f10, pool(&live, &skip, high, &list), pre);
    }
}

#[test]
fn the_post_walk_matches_the_lifted_b7060() {
    let cases: [(&str, Vec<(u32, u8)>, Vec<u32>, u32, Vec<u32>); 4] = [
        ("empty", vec![], vec![], 0, vec![]),
        ("list only", vec![(1, header::POST), (2, header::POST | header::NEW)], vec![], 3, vec![1, 2, 7]),
        (
            "mixed headers",
            vec![(0, header::POST), (1, ACTIVE), (2, header::POST | header::NEW), (3, header::POST), (33, header::POST)],
            vec![3],
            34,
            vec![0],
        ),
        ("a word boundary", vec![(31, header::POST), (32, header::POST), (63, header::POST)], vec![], 64, vec![]),
    ];
    for (name, live, skip, high, list) in cases {
        run(&format!("b7060 {name}"), 0x000b_7060, pool(&live, &skip, high, &list), post);
    }
}

#[test]
fn the_finalize_walk_matches_the_lifted_b7150() {
    let new = ACTIVE | header::NEW;
    let cases: [(&str, Vec<(u32, u8)>); 4] = [
        ("empty", vec![]),
        ("new objects", vec![(0, new), (1, new | header::DEFER), (2, new | header::POST), (3, new | header::DELETE)]),
        ("deletes", vec![(1, header::DELETE), (2, header::DELETE | header::DEFER), (33, header::DELETE | ACTIVE)]),
        ("a word boundary", vec![(31, new), (32, header::DELETE), (63, header::DEFER | ACTIVE)]),
    ];
    for (name, live) in cases {
        let high = live.iter().map(|&(s, _)| s + 1).max().unwrap_or(0);
        run(&format!("b7150 {name}"), 0x000b_7150, pool(&live, &[], high, &[]), finalize);
    }
}

#[test]
fn the_type_update_matches_the_lifted_108c60() {
    const SLOT_A: u32 = 0x0010_0010;
    const SLOT_B: u32 = 0x0010_0020;
    for (name, levels) in [
        ("no levels", vec![]),
        ("a slot", vec![SLOT_A]),
        ("a null slot between", vec![SLOT_A, 0, SLOT_B]),
    ] {
        let mut writes = pool(&[(4, ACTIVE)], &[], 5, &[]);
        let body = BODIES + BODY_STRIDE * 4;
        writes.push((body + 0xaa, vec![2]));
        writes.push((0x0046_8630 + 8, le(DESCRIPTOR)));
        for (i, slot) in levels.iter().enumerate() {
            let level = LEVELS + 0x100 * i as u32;
            writes.push((DESCRIPTOR + 0x84 + 4 * i as u32, le(level)));
            writes.push((level + 0x40, le(*slot)));
        }
        writes.push((DESCRIPTOR + 0x84 + 4 * levels.len() as u32, le(0)));
        let stubs = [Stub::new(SLOT_A, 1, 4, 0x1), Stub::new(SLOT_B, 1, 4, 0x4)];
        let case = Case {
            point: 0x0010_8c60,
            writes: &writes,
            regs: Regs { eax: 0x1111, ecx: 0x2222, edx: 0x3333, ebx: 0x4444, ebp: 0x5555, esi: 0x6666, edi: 0x7777, ..Default::default() },
            stack: &[handle(4)],
            stubs: &stubs,
            watch: &[],
        };
        check(&format!("108c60 {name}"), &case, &type_update);
    }
}
