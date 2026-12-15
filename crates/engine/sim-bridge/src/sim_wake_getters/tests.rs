//! The wake and getter entries against their lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running), each over seeded worlds: an objects pool of [`SLOTS`] slots
//! whose salts, header flags, types and body fields are drawn from the
//! seed, with the parents, first children and next siblings of a random
//! forest. Each case compares `eax`, the bytes popped, the callee log, the
//! headers, the bodies and the stack below the entry (the pushes, and the
//! frames of the calls between the leaves).
//!
//! `109580` stubs only `bb050` (seven arguments, `ret 1c`, the count in
//! `ax` under junk): the lifted side runs the stack probe `320560` and the
//! wakes itself, the typed side its inline probe stores and the Rust
//! wakes. The visit's results are written into the frame's buffer up
//! front. The stack slot of `bb050`'s return address is not compared (the
//! harness writes its own there).

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check, put};
use guest_layout::entry::{EntryFn, Regs};

const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_0100;
const BODIES: u32 = 0x0060_1000;
const BODY_SIZE: u32 = 0x200;
const MASK: u32 = 0x0060_3000;
const RECORD: u32 = 0x0060_3100;
const SLOTS: u32 = 8;
const NONE: u32 = u32::MAX;
const SEEDS: u32 = 64;

/// Header flags.
const ACTIVE: u8 = 0x01;
const CHILD: u8 = 0x80;

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn header(slot: u32) -> u32 {
    DATA + 12 * slot
}

fn body(slot: u32) -> u32 {
    BODIES + BODY_SIZE * slot
}

/// A seeded pool: its writes and each slot's handle.
struct World {
    w: Writes,
    handles: Vec<u32>,
}

fn world(rng: &mut Rng) -> World {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x24, 12);
    put(&mut w, ARRAY + 0x38, SLOTS);
    put(&mut w, ARRAY + 0x44, DATA);
    let mut handles = Vec::new();
    let mut parents = Vec::new();
    for slot in 0..SLOTS {
        let salt = 0x8000 | (rng.next() & 0x7fff);
        handles.push((salt << 16) | slot);
        parents.push(if slot > 0 && rng.next() % 3 != 0 { Some(rng.next() % slot) } else { None });
    }
    let mut first = vec![NONE; SLOTS as usize];
    let mut next = vec![NONE; SLOTS as usize];
    // Children in slot order: each new child goes at the head.
    for slot in (0..SLOTS).rev() {
        if let Some(p) = parents[slot as usize] {
            next[slot as usize] = first[p as usize];
            first[p as usize] = handles[slot as usize];
        }
    }
    for slot in 0..SLOTS {
        let (h, b) = (header(slot), body(slot));
        let parent = parents[slot as usize];
        let mut flags = (rng.next() & 0x1f) as u8;
        if rng.next() % 4 != 0 {
            flags |= ACTIVE;
        }
        if parent.is_some() {
            flags |= CHILD;
        }
        let kind = rng.pick(&[0, 1, 2, 3, 4, 5, 6, 9, 12]) as u8;
        put(&mut w, h, (u32::from(kind) << 24) | (u32::from(flags) << 16) | (handles[slot as usize] >> 16));
        put(&mut w, h + 4, rng.next());
        put(&mut w, h + 8, b);
        put(&mut w, b, rng.next());
        put(&mut w, b + 0x0c, next[slot as usize]);
        put(&mut w, b + 0x10, first[slot as usize]);
        put(&mut w, b + 0x14, parent.map_or(NONE, |p| handles[p as usize]));
        for off in [0x28, 0x2c, 0x30, 0x34, 0x38, 0x3c] {
            put(&mut w, b + off, rng.float().to_bits());
        }
        put8(&mut w, b + 0xb3, rng.pick(&[0, 0, 1, 0x80]) as u8);
        put(&mut w, b + 0xb8, rng.next());
        put8(&mut w, b + 0xc0, rng.pick(&[0, 0, 4, 0xfb, 0xff]) as u8);
        put16(&mut w, b + 0x116, (rng.next() & 0x3ff) as u16);
        put16(&mut w, b + 0x12a, rng.pick(&[0xffff, 0xffff, 0, 7]) as u16);
    }
    World { w, handles }
}

/// The pool, the bodies and the stack under the entry.
const WATCH: [(u32, u32); 3] = [(DATA, 12 * SLOTS), (BODIES, BODY_SIZE * SLOTS), (STACK - 0x100, 0x100)];

/// Distinct junk in every register an entry may push or read.
fn regs(rng: &mut Rng) -> Regs {
    Regs {
        eax: rng.next(),
        ecx: rng.next(),
        edx: rng.next(),
        ebx: rng.next(),
        ebp: rng.next(),
        esi: rng.next(),
        edi: rng.next(),
        ..Default::default()
    }
}

fn run(name: &str, point: &points::Point, w: &Writes, regs: Regs, stack: &[u32], watch: &[(u32, u32)], entry: &EntryFn) -> bool {
    let case = Case { point: point.base, writes: w, regs, stack, stubs: &[], watch };
    check(name, &case, entry)
}

/// A slot's handle, or none one time in `none_in`.
fn object(rng: &mut Rng, world: &World, none_in: u32) -> u32 {
    if none_in != 0 && rng.next() % none_in == 0 { NONE } else { world.handles[(rng.next() % SLOTS) as usize] }
}

/// The header `b7360` reads for a none handle (index `ffff`), present on
/// both sides.
fn none_header(w: &mut Writes) {
    w.push((header(0xffff), vec![0; 12]));
}

#[test]
fn the_typed_wake_matches_b7360() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let mut world = world(&mut rng);
        none_header(&mut world.w);
        let regs = Regs { eax: object(&mut rng, &world, 8), ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(wake_entry(cx)) };
        if !run(&format!("b7360 seed {seed}"), &points::OBJECT_WAKE, &world.w, regs, &[], &WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_root_matches_baf80() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let world = world(&mut rng);
        let regs = Regs { ecx: object(&mut rng, &world, 8), ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(root_entry(cx)) };
        if !run(&format!("baf80 seed {seed}"), &points::OBJECT_ROOT, &world.w, regs, &[], &WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_wake_for_post_matches_bba20() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let world = world(&mut rng);
        let regs = Regs { eax: object(&mut rng, &world, 0), ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(wake_for_post_entry(cx)) };
        if !run(&format!("bba20 seed {seed}"), &points::OBJECT_WAKE_FOR_POST, &world.w, regs, &[], &WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_wake_children_matches_bc7b0() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let world = world(&mut rng);
        let arg = object(&mut rng, &world, 0);
        let regs = regs(&mut rng);
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(wake_children_entry(cx)) };
        if !run(&format!("bc7b0 seed {seed}"), &points::OBJECT_WAKE_CHILDREN, &world.w, regs, &[arg], &WATCH, f) {
            return;
        }
    }
}

/// `109580`'s frame below the entry, `E` = [`STACK`].
const FRAME: u32 = early_mover::FRAME;

#[test]
fn the_typed_early_mover_wake_matches_109580() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let mut world = world(&mut rng);
        let mover = object(&mut rng, &world, 0);
        let count = rng.next() % 7;
        for i in 0..count {
            // Any slot, under any salt: the wake reads no salt.
            let slot = rng.next() % SLOTS;
            put(&mut world.w, STACK - (FRAME - 4) + 4 * i, (rng.next() & 0xffff_0000) | slot);
        }
        let visit = Stub::new(points::OBJECT_SPATIAL_VISIT.base, 7, 0x1c, (rng.next() & 0xffff_0000) | count);
        let regs = regs(&mut rng);
        let watch = [
            WATCH[0],
            WATCH[1],
            // Below the visit's return address: the wakes' frames.
            (STACK - 0x1200, 0x1200 - (FRAME + 0x28)),
            // The visit's arguments up to the entry: the pushes, the
            // count, the buffer and the probe's stores.
            (STACK - (FRAME + 0x24), FRAME + 0x24),
        ];
        let case = Case { point: points::OBJECT_EARLY_MOVER_WAKE.base, writes: &world.w, regs, stack: &[mover], stubs: &[visit], watch: &watch };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(early_mover_entry(cx)) };
        if !check(&format!("109580 seed {seed}"), &case, f) {
            return;
        }
    }
}

#[test]
fn the_typed_node_matrix_matches_b8bd0() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let world = world(&mut rng);
        let regs = Regs { eax: object(&mut rng, &world, 0), ..regs(&mut rng) };
        let node = (rng.next() & 0xffff_0000) | rng.pick(&[0, 1, 5, 0x7f, 0xffff, 0x8000]);
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(node_matrix_entry(cx)) };
        if !run(&format!("b8bd0 seed {seed}"), &points::OBJECT_NODE_MATRIX, &world.w, regs, &[node], &WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_animation_test_matches_bf5a0() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let world = world(&mut rng);
        let regs = Regs { eax: object(&mut rng, &world, 0), ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(has_animation_entry(cx)) };
        if !run(&format!("bf5a0 seed {seed}"), &points::OBJECT_HAS_ANIMATION, &world.w, regs, &[], &WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_attachment_test_matches_bfc90() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let world = world(&mut rng);
        let regs = Regs { ecx: object(&mut rng, &world, 4), ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(attached_entry(cx)) };
        if !run(&format!("bfc90 seed {seed}"), &points::OBJECT_ATTACHED, &world.w, regs, &[], &WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_lookup_matches_badc0() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let mut world = world(&mut rng);
        // A free slot: salt 0.
        put16(&mut world.w, header(SLOTS - 1), 0);
        let live = object(&mut rng, &world, 0);
        let handle = match rng.next() % 6 {
            0 => NONE,
            1 => live ^ 0x0001_0000,
            2 => (live & 0xffff_0000) | (SLOTS + rng.next() % 4),
            3 => (live & 0xffff_0000) | 0xffff,
            4 => (live & 0xffff_0000) | (SLOTS - 1),
            _ => live,
        };
        let any = rng.next();
        let types = rng.pick(&[u32::MAX, 0, 1, 2, 4, 0x1003, any]);
        let regs = Regs { eax: handle, ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(get_typed_entry(cx)) };
        if !run(&format!("badc0 seed {seed}"), &points::OBJECT_GET_TYPED, &world.w, regs, &[types], &WATCH, f) {
            return;
        }
    }
}

/// A node mask at [`MASK`] (and the word before it, which a trim of 0
/// bits writes back), each word zero or not.
fn mask(rng: &mut Rng) -> Writes {
    let mut w = Writes::new();
    for i in 0..9 {
        let any = rng.next();
        put(&mut w, MASK - 4 + 4 * i, rng.pick(&[0, 0, u32::MAX, any]));
    }
    w
}

const MASK_WATCH: [(u32, u32); 2] = [(MASK - 4, 0x24), (STACK - 0x10, 0x10)];

#[test]
fn the_typed_empty_test_matches_bff10() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let w = mask(&mut rng);
        let regs = Regs { ecx: MASK, ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(mask_empty_entry(cx)) };
        if !run(&format!("bff10 seed {seed}"), &points::NODE_MASK_EMPTY, &w, regs, &[], &MASK_WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_invert_matches_bfe80() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let w = mask(&mut rng);
        let regs = Regs { eax: MASK, ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(mask_invert_entry(cx)) };
        if !run(&format!("bfe80 seed {seed}"), &points::NODE_MASK_INVERT, &w, regs, &[], &MASK_WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_trim_matches_bfed0() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let w = mask(&mut rng);
        let count = match seed {
            0 => 0,
            1 => 256,
            2 => 32,
            3 => 255,
            _ => rng.next() % 257,
        };
        let regs = Regs { eax: count, esi: MASK, ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(mask_trim_entry(cx)) };
        if !run(&format!("bfed0 seed {seed} count {count}"), &points::NODE_MASK_TRIM, &w, regs, &[], &MASK_WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_bit_set_matches_bfe20() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let w = mask(&mut rng);
        let word = MASK + 4 * (rng.next() % 8);
        let ecx = (rng.next() & 0xffff_ff00) | (rng.next() & 0xff);
        let edx = (rng.next() & 0xffff_ff00) | rng.pick(&[0, 0, 1, 0x80]);
        let regs = Regs { eax: word, ecx, edx, ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(mask_set_entry(cx)) };
        if !run(&format!("bfe20 seed {seed}"), &points::NODE_MASK_SET, &w, regs, &[], &MASK_WATCH, f) {
            return;
        }
    }
}

#[test]
fn the_typed_record_test_matches_b6780() {
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        put(&mut w, RECORD, rng.pick(&[NONE, 0, 7]));
        put(&mut w, RECORD + 4, (rng.pick(&[0xffff, 0, 3]) << 16) | (rng.next() & 0xffff));
        put(&mut w, RECORD + 0x68, rng.pick(&[NONE, NONE, 0, 9]));
        let regs = Regs { eax: RECORD, ..regs(&mut rng) };
        let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(animation_valid_entry(cx)) };
        if !run(&format!("b6780 seed {seed}"), &points::ANIMATION_VALID, &w, regs, &[], &MASK_WATCH, f) {
            return;
        }
    }
}
