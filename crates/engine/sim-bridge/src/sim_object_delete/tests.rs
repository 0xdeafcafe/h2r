//! The object delete group's typed entries against their lifted bodies
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running): `b8540` alone, and `b83b0` and `b8460` over seeded trees of
//! up to seven objects, where the lifted side runs the lifted `b8540` and
//! the recursion in the original trees, widget deletes and script variable
//! clears. The typed side runs the corresponding kernels. Every
//! other callee is a stub on both sides; the callee log (target, the
//! registers the typed call sets, the stack arguments), `eax`, the bytes
//! popped and every header and body are compared.
//!
//! The seeds pick the tree's shape, the answers of `b9ce0` and `b9d20`,
//! each object's type (6 on some), link byte, flag words, attachment and
//! owner, the network mode (4 on half), `top`, and the `eax` of the
//! callees whose `eax` the entries return.

use super::*;
use crate::lifted_diff::{Case, Rng, Stub, Writes, check, put};
use guest_layout::datum::layout::DATA as ARRAY_DATA;
use sim_objects::functions::evaluator::SCRIPT_VARIABLES;
use sim_objects::object_delete::callee as a;

const ARRAY: u32 = 0x0064_0000;
const DATA_PTR: u32 = 0x0064_0100;
const BODIES: u32 = 0x0064_1000;
const BODY_STRIDE: u32 = 0x400;
const BODY_LEN: u32 = 0x100;
const GLOBALS_AT: u32 = 0x0064_3000;
const VARIABLES: u32 = 0x0064_4000;
const NONE: u32 = u32::MAX;

fn handle(i: u32) -> u32 {
    0xe200_0000 | i
}

fn body_at(i: u32) -> u32 {
    BODIES + i * BODY_STRIDE
}

/// A seeded tree of `n` objects (slots 1 to `n`, the root 1), and what the
/// stubs answer.
struct World {
    w: Writes,
    n: u32,
    rng: Rng,
}

fn world(seed: u32) -> World {
    let mut rng = Rng::new(seed);
    let mut w = Writes::new();
    let n = 1 + rng.next() % 7;
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + ARRAY_DATA, DATA_PTR);
    put(&mut w, points::GAME_GLOBALS.base, GLOBALS_AT);
    let mode = if rng.next() & 1 == 0 { 4 } else { rng.next() as u8 % 4 };
    w.push((GLOBALS_AT + 0x0c, vec![mode]));
    for (i, target) in sim_objects::object_delete::global::CALLBACKS.iter().enumerate() {
        put(&mut w, sim_objects::object_delete::global::CALLBACK_TABLE + 4 * i as u32, *target);
    }
    // Each object's parent is an earlier one; children listed in slot order.
    let parents: Vec<u32> = (0..=n).map(|i| if i < 2 { NONE } else { 1 + rng.next() % (i - 1) }).collect();
    for i in 1..=n {
        let header = DATA_PTR + 12 * i;
        let kind = if rng.next() % 4 == 0 { 6 } else { rng.next() as u8 % 13 };
        w.push((header, vec![i as u8, 0xe2, rng.next() as u8 & 0xef, kind]));
        put(&mut w, header + 4, rng.next());
        let body = body_at(i);
        put(&mut w, header + 8, body);
        let bytes: Vec<u8> = (0..BODY_LEN).map(|_| rng.next() as u8).collect();
        w.push((body, bytes));
        put(&mut w, body + 0xdc, NONE);
        let children: Vec<u32> = (1..=n).filter(|&c| parents[c as usize] == i).collect();
        put(&mut w, body + 0x10, children.first().map_or(NONE, |&c| handle(c)));
        let siblings: Vec<u32> = match parents[i as usize] {
            NONE => vec![],
            p => (1..=n).filter(|&c| parents[c as usize] == p).collect(),
        };
        let next = siblings.iter().position(|&c| c == i).and_then(|k| siblings.get(k + 1));
        put(&mut w, body + 0x0c, next.map_or(NONE, |&c| handle(c)));
        let parent = if rng.next() & 1 == 0 { NONE } else { handle(1 + rng.next() % n) };
        put(&mut w, body + 0x14, parent);
        let owner = if rng.next() & 1 == 0 { NONE } else { handle(1 + rng.next() % n) };
        put(&mut w, body + 0xd4, owner);
        w.push((body + 0xaa, vec![rng.next() as u8 % 13]));
        w.push((body + 0xaf, vec![[0xff, 0x05, 0x85][rng.next() as usize % 3]]));
    }
    // Slot values must survive a clear. Include first and last slots,
    // a stale handle at the same index, free slots and other live owners.
    put(&mut w, SCRIPT_VARIABLES, VARIABLES);
    w.push((VARIABLES, vec![0x5a; 0x280]));
    for row in 0..32 {
        let owner = match row {
            0 | 31 => handle(1),
            1 => handle(1) ^ 0x10000,
            2 => NONE,
            _ => handle(1 + row % n),
        };
        put(&mut w, VARIABLES + 0x280 + 4 * row, owner);
    }
    World { w, n, rng }
}

fn watch(n: u32) -> Vec<(u32, u32)> {
    let mut v = vec![(DATA_PTR + 12, 12 * n), (VARIABLES, 0x300)];
    v.extend((1..=n).map(|i| (body_at(i), BODY_LEN)));
    v
}

/// The delete's callees, `b9ce0` and `b9d20` answering by the seed.
fn delete_stubs(rng: &mut Rng) -> Vec<Stub> {
    let al = |r: u32| [0, 1, 0x100, 0x2201][r as usize % 4];
    vec![
        Stub::new(a::EXEMPT, 0, 0, al(rng.next())),
        Stub::new(a::REPORTED, 0, 0, al(rng.next())),
        Stub::new(a::REPORT, 5, 20, 0),
        Stub::new(a::MARK, 0, 0, 0),
        Stub::new(a::TYPE6, 1, 4, 0),
        Stub::new(a::BODY, 0, 0, 0),
        Stub::new(a::LINK, 1, 4, 0),
        Stub::new(a::UNLINK, 1, 4, 0),
        Stub::new(a::WAKE, 2, 8, 0),
        Stub::new(a::CELLS, 0, 0, 0),
    ]
}

fn regs() -> Regs {
    Regs { eax: 0x77, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn delete_fn(cx: Cx) -> EntryFuture {
    Box::pin(delete_entry(cx))
}

fn delete_tree_fn(cx: Cx) -> EntryFuture {
    Box::pin(delete_tree_entry(cx))
}

fn free_tree_fn(cx: Cx) -> EntryFuture {
    Box::pin(free_tree_entry(cx))
}

fn check_delete(seed: u32) -> bool {
    let World { w, n, mut rng } = world(seed);
    let stubs = delete_stubs(&mut rng);
    let watch = watch(n);
    let object = handle(1 + rng.next() % n);
    let case = Case { point: a::DELETE, writes: &w, regs: regs(), stack: &[object], stubs: &stubs, watch: &watch };
    check(&format!("delete seed {seed}"), &case, &delete_fn)
}

fn check_delete_tree(seed: u32) -> bool {
    let World { w, n, mut rng } = world(seed);
    let mut stubs = delete_stubs(&mut rng);
    stubs.extend(sim_objects::object_delete::global::CALLBACKS.iter().map(|&t| Stub::new(t, 1, 4, rng.next())));
    stubs.push(Stub::new(a::KEEP_UNIT, 0, 0, rng.next()));
    stubs.push(Stub::new(a::KEEP_ATTACHED, 0, 0, rng.next()));
    let watch = watch(n);
    let case = Case { point: a::DELETE_TREE, writes: &w, regs: regs(), stack: &[handle(1), rng.next()], stubs: &stubs, watch: &watch };
    check(&format!("delete tree seed {seed}"), &case, &delete_tree_fn)
}

/// The original image dispatches all three delete functions from its
/// widget table. A fourth node has no payload. Poisoning tests that the
/// next link was captured before deletion, including across a bitmap word.
fn widgets(w: &mut Writes, watch: &mut Vec<(u32, u32)>, seed: u32) {
    use guest_layout::datum::{flags, layout};
    use sim_objects::object_storage::{OBJECT_STATE, STATE_ARRAYS};

    const LIST: u32 = 0x0065_0000;
    let list_data = LIST + 0x100;
    let pool = |i: u32| LIST + (i + 1) * 0x4000;
    let poison = if seed & 1 == 0 { flags::DEBUG_FILL } else { 0 };
    let mut array = |addr, stride, count, high, live, bits: u32| {
        let span = 0x100 + stride * high;
        w.push((addr, vec![0; span as usize]));
        watch.push((addr, span));
        put(w, addr + layout::ELEMENT_SIZE, stride);
        put(w, addr + layout::MAXIMUM_COUNT, count);
        w.push((addr + layout::VALID, vec![1, poison]));
        put(w, addr + layout::FREE_SCAN_START, high);
        put(w, addr + layout::HIGH_WATER, high);
        put(w, addr + layout::ACTIVE_COUNT, live);
        put(w, addr + layout::DATA, addr + 0x100);
        put(w, addr + layout::BITMAP, addr + 0x80);
        put(w, addr + 0x80, bits);
    };
    array(LIST, 12, 64, 34, 4, 0b110);
    for (i, state) in STATE_ARRAYS.iter().enumerate() {
        array(pool(i as u32), state.array.element, state.array.count, 2, 2, 3);
    }
    put(w, OBJECT_STATE.global, LIST);
    put(w, LIST + 0x84, 3);
    put(w, body_at(1) + 0xdc, handle(33));
    for (index, kind, payload, next) in [
        (33, 0u32, handle(1), handle(1)),
        (1, 1, handle(1), handle(32)),
        (32, 2, handle(1), handle(2)),
        (2, 0xffff, NONE, NONE),
    ] {
        let node = list_data + index * 12;
        put(w, node, (kind << 16) | 0xe200);
        put(w, node + 4, payload);
        put(w, node + 8, next);
    }
    for (i, state) in STATE_ARRAYS.iter().enumerate() {
        let addr = pool(i as u32);
        put(w, state.global, addr);
        put(w, addr + 0x100, 0xe201);
        put(w, addr + 0x100 + state.array.element, 0xe200);
    }
    match seed % 3 {
        0 => put(w, STATE_ARRAYS[2].global, 0),
        1 => w.push((pool(2) + layout::VALID, vec![0])),
        _ => {}
    }
}

fn check_free_tree(seed: u32, with_widgets: bool) -> bool {
    let World { mut w, n, mut rng } = world(seed);
    let mut stubs: Vec<Stub> = [a::DETACH, a::DEACTIVATE, a::EFFECTS, a::PRESSURE, a::PHYSICS, a::OVERFLOW, a::TYPE_FREE]
        .iter()
        .map(|&t| Stub::new(t, 0, 0, rng.next()))
        .collect();
    stubs.push(Stub::new(a::WORLD_OUT, 1, 4, rng.next()));
    stubs.push(Stub::new(a::BODY_FREE, 1, 4, rng.next()));
    let mut watch = watch(n);
    if with_widgets {
        widgets(&mut w, &mut watch, seed);
    }
    // `top`: only its low byte counts.
    let top = [0, 1, 0x100, 0xffff_ff01][rng.next() as usize % 4];
    let case = Case { point: a::FREE_TREE, writes: &w, regs: regs(), stack: &[handle(1), top], stubs: &stubs, watch: &watch };
    check(&format!("free tree seed {seed}"), &case, &free_tree_fn)
}

#[test]
fn the_typed_object_delete_matches_the_lifted_one() {
    for seed in 1..=64 {
        if !check_delete(seed) {
            return;
        }
    }
}

#[test]
fn the_typed_delete_tree_matches_the_lifted_one() {
    for seed in 1..=96 {
        if !check_delete_tree(seed) {
            return;
        }
    }
}

#[test]
fn the_typed_free_tree_matches_the_lifted_one() {
    for seed in 1..=96 {
        if !check_free_tree(seed, false) {
            return;
        }
    }
}

#[test]
fn widget_chains_match_the_original_free_tree() {
    // All combinations of debug fill and absent, invalid or live liquid.
    for seed in 1..=6 {
        if !check_free_tree(seed, true) {
            return;
        }
    }
}

#[test]
fn clearing_object_variables_matches_the_original_scan() {
    fn clear(cx: Cx) -> EntryFuture {
        Box::pin(async move {
            let e = cx.entry();
            let result = object_delete::function_variables::clear_all(&mut Rt::new(&cx), Datum(e.edx));
            Ok(Ret::new(result.unwrap_or(e.eax), 0))
        })
    }

    for (object, flags) in [(NONE, 0xff), (handle(1), 0xfc), (handle(1), 0xff), (handle(1) ^ 0x10000, 2)] {
        let World { mut w, n, .. } = world(1);
        w.push((body_at(1) + 0xc1, vec![flags]));
        let case = Case {
            point: 0x0010_ace0,
            writes: &w,
            regs: Regs { edx: object, ..regs() },
            stack: &[],
            stubs: &[],
            watch: &watch(n),
        };
        if !check(&format!("clear variables {object:#x} flags {flags:#x}"), &case, &clear) {
            return;
        }
    }
}
