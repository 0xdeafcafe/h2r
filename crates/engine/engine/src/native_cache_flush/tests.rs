//! The flushes on a synthetic cache: the guest callees are played by the
//! test at each call, as retail's would answer.

use super::*;
use crate::sim_objects::frame;
use runtime::guest::Permissions;
use runtime::TransferAbi;

const STACK: u32 = 0x0010_0000;
const CALLER: u32 = 0x00de_ad00;
const ARRAY: u32 = 0x0020_0000;
const DATA: u32 = 0x0020_1000;
const RESOURCES: u32 = 0x0021_0000;
const OWNED_ARRAY: u32 = 0x0022_0000;
const OWNED_DATA: u32 = 0x0022_1000;
const PENDING_NODE: u32 = 0x0023_0000;
const COMPLETION: u32 = 0x0030_0000;

fn guest() -> (CpuAbi, Guest) {
    let mut g = Guest::new();
    g.map_zeroed(STACK - 0x1000, 0x2000, Permissions::RW).unwrap();
    g.map_zeroed(0x004e_0000, 0x10000, Permissions::RW).unwrap();
    g.map_zeroed(ARRAY, 0x40000, Permissions::RW).unwrap();
    let mut c = CpuAbi::default();
    c.esp = STACK;
    g.set_u32(c.esp, CALLER).unwrap();
    (c, g)
}

/// A data array at `array` with `used` set: `+0x24` 8-byte datums at
/// `data`, `+0x38` the count, `+0x48` the bitmap, `+0x29` its used byte;
/// datum `i` has salt `0x100 + i` and the resource at `RESOURCES + i * 0x40`.
fn array(g: &mut Guest, array: u32, data: u32, count: u32, used: &[u32]) {
    g.set_u8(array + 0x29, 1).unwrap();
    g.set_u32(array + 0x24, 8).unwrap();
    g.set_u32(array + 0x38, count).unwrap();
    g.set_u32(array + 0x44, data).unwrap();
    g.set_u32(array + 0x48, array + 0x100).unwrap();
    for &i in used {
        let word = array + 0x100 + (i >> 5) * 4;
        let bits = g.u32(word).unwrap();
        g.set_u32(word, bits | 1 << (i & 31)).unwrap();
        g.set_u16(data + i * 8, 0x100 + i as u16).unwrap();
        g.set_u32(data + i * 8 + 4, RESOURCES + i * 0x40).unwrap();
    }
}

/// What the test's callees saw.
#[derive(Default, Debug, PartialEq)]
struct Seen {
    deleted: Vec<(u32, u32)>,
    resets: Vec<u32>,
    unloaded: Vec<u32>,
    completions: Vec<(u32, u32)>,
    /// The resources locked, and the arguments after the resource of each.
    locks: Vec<u32>,
    /// What `0x1c290` saw in `xmm0`, and what `SetStipple` was handed.
    stipple_rows: Vec<f32>,
    stipples: Vec<u32>,
    /// The state resets called (`0x496a0`, `0x49740`).
    layer_resets: Vec<u32>,
}

/// Where the test's `0x1cfb0` finds its resource, and what the lock stores.
const FOUND: u32 = 0x004e_0100;
const LOCK_BITS: u32 = 0x1234_0000;
const LOCK_OUT: u32 = 0x77;

/// Run `body` from its entry to its return, answering each callout.
fn run(body: &Body, c: &mut CpuAbi, g: &mut Guest, used: &dyn Fn(u32, u32) -> bool) -> Seen {
    let mut seen = Seen::default();
    let mut pc = body.point.base;
    loop {
        let t: TransferAbi = body.segment(c, g, pc).unwrap();
        if t.kind == runtime::abi::RETURN {
            assert_eq!(t.target_pc, CALLER);
            return seen;
        }
        assert_eq!(t.kind, runtime::abi::CALL, "{pc:#x}");
        let site = frame::pop(c, g).unwrap();
        assert_eq!(site, t.resume_pc);
        match t.target_pc {
            DATUM_NEXT => {
                let (array, from) = (c.ecx, c.edx);
                let count = g.u32(array + 0x38).unwrap();
                c.eax = (from..count).find(|&i| used(array, i)).unwrap_or(u32::MAX);
            }
            DATUM_DELETE => seen.deleted.push((c.edx, c.eax)),
            ALLOCATOR_RESET => seen.resets.push(c.eax),
            RESOURCE_UNLOAD => {
                seen.unloaded.push(frame::pop(c, g).unwrap());
            }
            COMPLETION => {
                let a = frame::pop(c, g).unwrap();
                let b = frame::pop(c, g).unwrap();
                seen.completions.push((a, b));
                g.set_u32(PENDING, 0).unwrap();
            }
            RESOURCE_FIND => c.eax = g.u32(FOUND).unwrap(),
            SURFACE_LOCK => {
                let arg = |k: u32| g.u32(c.esp + 4 * k).unwrap();
                let (resource, bits, out) = (arg(0), arg(3), arg(4));
                assert_eq!((arg(1), arg(2)), (0, 0));
                seen.locks.push(resource);
                g.set_u32(bits, LOCK_BITS).unwrap();
                g.set_u32(out, LOCK_OUT).unwrap();
                c.esp += 0x20;
            }
            STIPPLE_ROW => {
                seen.stipple_rows.push(f32::from_le_bytes(c.xmm[0][..4].try_into().unwrap()));
                c.eax = 0x55;
            }
            STIPPLE_SET => seen.stipples.push(frame::pop(c, g).unwrap()),
            0x0004_96a0 | 0x0004_9740 => seen.layer_resets.push(t.target_pc),
            other => panic!("unexpected call {other:#x} from {pc:#x}"),
        }
        pc = site;
    }
}

#[test]
fn the_first_flush_runs_the_completions_and_deletes_every_entry() {
    let (mut c, mut g) = guest();
    array(&mut g, ARRAY, DATA, 40, &[1, 33]);
    for i in [1u32, 33] {
        g.set_u8(RESOURCES + i * 0x40 + 0xf, 0xff).unwrap();
    }
    g.set_u32(ENTRIES, ARRAY).unwrap();
    g.set_u32(ALLOCATOR, 0x0012_3450).unwrap();
    g.set_u32(PENDING, PENDING_NODE).unwrap();
    g.set_u32(PENDING_NODE + 8, 7).unwrap();
    g.set_u32(PENDING_NODE + 0x10, 9).unwrap();
    g.set_u32(PENDING_NODE + 0x18, COMPLETION).unwrap();
    (c.esi, c.ebx, c.ebp) = (0x51, 0x52, 0x53);
    let seen = run(&BODIES[0], &mut c, &mut g, &|_, _| unreachable!("the first flush scans its bitmap itself"));
    assert_eq!(seen.completions, vec![(7, 9)]);
    assert_eq!(seen.resets, vec![0x0012_3450]);
    assert_eq!(seen.deleted, vec![(ARRAY, 0x101 << 16 | 1), (ARRAY, 0x121 << 16 | 33)]);
    for i in [1u32, 33] {
        assert_eq!(g.u8(RESOURCES + i * 0x40 + 0xf).unwrap(), 0xfb);
    }
    assert_eq!((c.esi, c.ebx, c.ebp, c.esp), (0x51, 0x52, 0x53, STACK + 4));
}

#[test]
fn the_second_flush_resets_its_allocator_and_deletes_every_entry() {
    let (mut c, mut g) = guest();
    array(&mut g, ARRAY, DATA, 4, &[0, 2]);
    g.set_u32(SECOND_ENTRIES, ARRAY).unwrap();
    g.set_u32(SECOND_ALLOCATOR, 0x0045_6780).unwrap();
    for i in [0u32, 2] {
        g.set_u8(RESOURCES + i * 0x40 + 0x1f, 0xff).unwrap();
    }
    (c.esi, c.edi) = (0x61, 0x62);
    let used = |_: u32, i: u32| i == 0 || i == 2;
    let seen = run(&BODIES[1], &mut c, &mut g, &used);
    assert_eq!(seen.resets, vec![0x0045_6780]);
    assert_eq!(seen.deleted, vec![(ARRAY, 0x100 << 16), (ARRAY, 0x102 << 16 | 2)]);
    for i in [0u32, 2] {
        assert_eq!(g.u8(RESOURCES + i * 0x40 + 0x1f).unwrap(), 0xfb);
    }
    assert_eq!((c.esi, c.edi, c.esp), (0x61, 0x62, STACK + 4));
}

#[test]
fn the_second_flush_with_no_allocator_does_nothing() {
    let (mut c, mut g) = guest();
    c.esi = 0x61;
    let seen = run(&BODIES[1], &mut c, &mut g, &|_, _| unreachable!());
    assert_eq!(seen, Seen::default());
    assert_eq!((c.esi, c.esp), (0x61, STACK + 4));
}

#[test]
fn an_owners_unload_takes_only_its_resources() {
    let (mut c, mut g) = guest();
    const OWNER: u32 = 5;
    // Owned entries: datum `i`'s `+8` is its resource; 1 is the owner's.
    g.set_u8(OWNED_ARRAY + 0x29, 1).unwrap();
    g.set_u32(OWNED_ARRAY + 0x24, 0x10).unwrap();
    g.set_u32(OWNED_ARRAY + 0x38, 3).unwrap();
    g.set_u32(OWNED_ARRAY + 0x44, OWNED_DATA).unwrap();
    for i in 0..3u32 {
        let resource = RESOURCES + 0x1000 + i * 0x40;
        g.set_u32(OWNED_DATA + i * 0x10 + 8, resource).unwrap();
        g.set_u32(resource + 0x18, if i == 1 { OWNER } else { 9 }).unwrap();
    }
    g.set_u32(OWNED, OWNED_ARRAY).unwrap();
    // Cache entries: 0 and 3 belong to the owner.
    array(&mut g, ARRAY, DATA, 4, &[0, 2, 3]);
    for i in [0u32, 2, 3] {
        g.set_u32(RESOURCES + i * 0x40 + 0x18, if i == 2 { 9 } else { OWNER }).unwrap();
    }
    g.set_u32(SECOND_ENTRIES, ARRAY).unwrap();
    (c.ebx, c.esi, c.edi) = (OWNER, 0x71, 0x72);
    let used = |a: u32, i: u32| if a == OWNED_ARRAY { i < 3 } else { matches!(i, 0 | 2 | 3) };
    let seen = run(&BODIES[2], &mut c, &mut g, &used);
    assert_eq!(seen.unloaded, vec![RESOURCES + 0x1000 + 0x40]);
    assert_eq!(seen.deleted, vec![(ARRAY, 0x100 << 16), (ARRAY, 0x103 << 16 | 3)]);
    assert_eq!((c.ebx, c.esi, c.edi, c.esp), (OWNER, 0x71, 0x72, STACK + 4));
}

#[test]
fn the_table_takes_every_body() {
    for body in BODIES {
        assert!(TABLE.index(body.point.base).is_some(), "{}", body.point.name);
    }
}

fn body(point: &points::Point) -> &'static Body {
    BODIES.iter().find(|b| b.point.base == point.base).unwrap()
}

/// The palette globals mapped over a fresh guest.
fn palette_guest() -> (CpuAbi, Guest) {
    let (c, mut g) = guest();
    g.map_zeroed(0x0046_7000, 0x2000, Permissions::RW).unwrap();
    g.map_zeroed(0x0048_4000, 0x2000, Permissions::RW).unwrap();
    g.map_zeroed(0x0050_9000, 0x1000, Permissions::RW).unwrap();
    (c, g)
}

#[test]
fn a_palette_bind_stores_a_new_slot_once() {
    let (mut c, mut g) = palette_guest();
    g.set_u32(PALETTE_COUNT, 3).unwrap();
    g.set_u32(PALETTE_LAST, u32::MAX).unwrap();
    g.set_u32(PALETTE_STAGES + 8, u32::MAX).unwrap();
    (c.esi, c.edi) = (1, 2);
    run(body(&points::PALETTE_BIND), &mut c, &mut g, &|_, _| false);
    assert_eq!(g.u32(PALETTE_STAGES + 8).unwrap(), 1);
    assert_eq!(g.u32(PALETTE_LAST).unwrap(), 1);
    // The same slot again changes nothing.
    c.esp = STACK;
    run(body(&points::PALETTE_BIND), &mut c, &mut g, &|_, _| false);
    assert_eq!((g.u32(PALETTE_STAGES + 8).unwrap(), g.u32(PALETTE_LAST).unwrap()), (1, 1));
    // A slot past the count and a negative one change nothing either.
    for slot in [3u32, u32::MAX] {
        c.esi = slot;
        c.esp = STACK;
        g.set_u32(PALETTE_STAGES + 8, 7).unwrap();
        g.set_u32(PALETTE_LAST, 7).unwrap();
        run(body(&points::PALETTE_BIND), &mut c, &mut g, &|_, _| false);
        assert_eq!((g.u32(PALETTE_STAGES + 8).unwrap(), g.u32(PALETTE_LAST).unwrap()), (7, 7), "{slot:#x}");
    }
}

#[test]
fn the_scene_reset_clears_the_stages_and_fills_the_slots() {
    let (mut c, mut g) = palette_guest();
    // Instance table `0x300000`: structure-bsp 1's slot `+0x1c` names tag instance 2.
    g.map_zeroed(0x0030_0000, 0x4000, Permissions::RW).unwrap();
    g.set_u16(BSP_INDEX, 1).unwrap();
    g.set_u32(SCENE_GLOBALS, 0x0030_0000).unwrap();
    g.set_u32(0x0030_0000 + 0x214, 0x0030_1000).unwrap();
    g.set_u32(0x0030_1000 + 0x44 + 0x1c, 2).unwrap();
    g.set_u32(TAG_INSTANCES, 0x0030_2000).unwrap();
    // Instance 2 -> group at `0x303000`: one group list of two palettes at `0x303100`.
    g.set_u32(0x0030_2000 + 0x20 + 8, 0x0030_3000).unwrap();
    g.set_u32(0x0030_3000 + 0x80, 1).unwrap();
    g.set_u32(0x0030_3000 + 0x84, 0x0030_3100).unwrap();
    g.set_u32(0x0030_3100 + 8, 2).unwrap();
    g.set_u32(0x0030_3100 + 0xc, 0x8000_1000).unwrap();
    for stage in 0..4 {
        g.set_u32(PALETTE_STAGES + 4 * stage, 5).unwrap();
    }
    run(body(&points::SCENE_PALETTES_RESET), &mut c, &mut g, &|_, _| false);
    assert_eq!(g.u32(PALETTE_STAGES).unwrap(), u32::MAX);
    assert_eq!(g.u32(PALETTE_LAST).unwrap(), u32::MAX);
    assert_eq!(g.u32(PALETTE_COUNT).unwrap(), 2);
    for n in 0..2u32 {
        let slot = 0x0048_4dd8 + 12 * n;
        assert_eq!(g.u32(slot - 4).unwrap(), 0x0000_1000 + n * 0x400);
        assert_eq!(g.u32(slot - 8).unwrap(), 0x0003_0001);
        assert_eq!(g.u32(slot).unwrap(), 0);
    }

    // A second group fills the remaining slots without overwriting the next word.
    g.set_u32(0x0030_3000 + 0x80, 2).unwrap();
    g.set_u32(0x0030_3100 + 0x68 + 8, 32).unwrap();
    g.set_u32(0x0030_3100 + 0x68 + 0xc, 0x8001_0000).unwrap();
    g.set_u32(0x0048_4f50, 0xfeed_beef).unwrap();
    c.esp = STACK;
    run(body(&points::SCENE_PALETTES_RESET), &mut c, &mut g, &|_, _| false);
    assert_eq!(g.u32(PALETTE_COUNT).unwrap(), 32);
    assert_eq!(g.u32(0x0048_4dd4 + 31 * 12).unwrap(), 0x10000 + 29 * 0x400);
    assert_eq!(g.u32(0x0048_4f50).unwrap(), 0xfeed_beef);
}

#[test]
fn a_cache_entry_is_blocked_by_flag_1_and_free_when_unkept() {
    let (mut c, mut g) = guest();
    let data = 0x0024_0000;
    g.map_zeroed(data, 0x1000, Permissions::RW).unwrap();
    g.set_u32(CACHE_ARRAY, ARRAY).unwrap();
    g.set_u32(ARRAY + 0x44, data).unwrap();
    // Entry 1 (40 bytes in): flag 1 set.
    g.set_u8(data + 40 + 2, 1).unwrap();
    g.set_u32(c.esp + 4, 1).unwrap();
    run(body(&points::CACHE_ENTRY_BLOCKED), &mut c, &mut g, &|_, _| false);
    assert_eq!(c.eax & 0xff, 1);
    // Entry 2: no flags, resource slot -1: free.
    (c.esp, c.eax) = (STACK, 0xffff);
    g.set_u32(c.esp + 4, 2).unwrap();
    g.set_u32(data + 80 + 0xc, u32::MAX).unwrap();
    run(body(&points::CACHE_ENTRY_BLOCKED), &mut c, &mut g, &|_, _| false);
    assert_eq!(c.eax & 0xff, 0);
}

#[test]
fn releasing_a_free_cache_entry_clears_its_slot_and_deletes_the_datum() {
    let (mut c, mut g) = guest();
    let data = 0x0024_0000;
    let list = 0x0024_0800;
    g.map_zeroed(data, 0x1000, Permissions::RW).unwrap();
    g.set_u32(CACHE_ARRAY, ARRAY).unwrap();
    g.set_u32(ARRAY + 0x44, data).unwrap();
    // Entry 1: unkept (`+0xc` is -1), slot 0 of a list at `list`.
    let entry = data + 40;
    g.set_u32(entry + 0xc, u32::MAX).unwrap();
    g.set_u32(entry + 4, 0).unwrap();
    g.set_u32(entry + 0x10, list).unwrap();
    for off in [0x54, 0x50, 0x70] {
        g.set_u32(list + off, 9).unwrap();
    }
    g.set_u32(c.esp + 4, 0x0123_0001).unwrap();
    (c.ebx, c.ebp, c.esi, c.edi) = (1, 2, 3, 4);
    let seen = run(body(&points::CACHE_ENTRY_RELEASE), &mut c, &mut g, &|_, _| false);
    assert_eq!(seen.deleted, vec![(ARRAY, 0x0123_0001)]);
    assert_eq!(g.u32(list + 0x28).unwrap(), u32::MAX);
    assert_eq!(g.u32(list + 0x40).unwrap(), 0);
    for off in [0x54, 0x50, 0x70] {
        assert_eq!(g.u32(list + off).unwrap(), 0);
    }
    assert_eq!((c.ebx, c.ebp, c.esi, c.edi, c.esp), (1, 2, 3, 4, STACK + 8));
}

#[test]
fn the_resource_list_walks_report_nothing_in_use() {
    let (mut c, mut g) = guest();
    c.eax = 0x1234_5601;
    run(body(&points::RESOURCE_LIST_BUSY), &mut c, &mut g, &|_, _| false);
    assert_eq!(c.eax, 0x1234_5600);
    assert_eq!(c.esp, STACK + 8);
    c.esp = STACK;
    run(body(&points::RESOURCE_LIST_BLOCK), &mut c, &mut g, &|_, _| false);
    assert_eq!(c.esp, STACK + 4);
}

#[test]
fn a_resource_lock_locks_with_no_block_and_returns_the_bits() {
    let (mut c, mut g) = guest();
    g.set_u32(FOUND, 0x4242).unwrap();
    let out = ARRAY + 0x30000;
    g.set_u32(c.esp + 4, 0).unwrap();
    g.set_u32(c.esp + 8, out).unwrap();
    (c.ebx, c.esi, c.edi) = (0x11, 0x12, 0x13);
    let seen = run(body(&points::RESOURCE_LOCK), &mut c, &mut g, &|_, _| false);
    assert_eq!(seen.locks, vec![0x4242]);
    assert_eq!(g.u32(out).unwrap(), LOCK_OUT);
    assert_eq!((c.eax, c.edx), (LOCK_BITS, LOCK_OUT));
    assert_eq!((c.ebx, c.esi, c.edi, c.esp), (0x11, 0x12, 0x13, STACK + 12));
}

#[test]
fn a_resource_lock_of_no_resource_returns_zero() {
    let (mut c, mut g) = guest();
    g.set_u32(FOUND, 0).unwrap();
    g.set_u32(c.esp + 4, 3).unwrap();
    (c.ebx, c.esi, c.edi) = (0x11, 0x12, 0x13);
    let seen = run(body(&points::RESOURCE_LOCK), &mut c, &mut g, &|_, _| false);
    assert!(seen.locks.is_empty());
    assert_eq!((c.eax, c.ebx, c.esi, c.edi, c.esp), (0, 0x11, 0x12, 0x13, STACK + 12));
}

/// The layer end's globals mapped over a fresh guest: the stipple 1.0, the
/// tolerance 0.001, a layer and a bound word.
fn layer_guest(layer: u32, stipple: f32) -> (CpuAbi, Guest) {
    let (c, mut g) = palette_guest();
    g.map_zeroed(0x0045_d000, 0x1000, Permissions::RW).unwrap();
    g.map_zeroed(0x004b_8000, 0x1000, Permissions::RW).unwrap();
    g.set_u32(FLOAT_ONE, 1.0f32.to_bits()).unwrap();
    g.set_u32(FLOAT_TOLERANCE, 0.001f32.to_bits()).unwrap();
    g.set_u32(LAYER_STIPPLE, stipple.to_bits()).unwrap();
    g.set_u32(LAYER_CURRENT, layer).unwrap();
    g.set_u32(LAYER_BOUND, 9).unwrap();
    g.set_u32(PALETTE_STAGES, 5).unwrap();
    (c, g)
}

#[test]
fn a_layer_end_clears_the_stage_palette_with_no_set_palette() {
    let (mut c, mut g) = layer_guest(3, 1.0);
    let seen = run(body(&points::LAYER_END), &mut c, &mut g, &|_, _| false);
    assert_eq!(seen, Seen::default());
    assert_eq!(g.u32(PALETTE_STAGES).unwrap(), u32::MAX);
    assert_eq!((g.u32(LAYER_CURRENT).unwrap(), g.u32(LAYER_BOUND).unwrap()), (0, u32::MAX));
    assert_eq!(c.esp, STACK + 4);
}

#[test]
fn a_layer_end_runs_the_reset_its_layer_picks() {
    for (layer, want) in [(10u32, vec![0x0004_96a0]), (11, vec![0x0004_9740]), (4, vec![]), (16, vec![]), (17, vec![]), (2, vec![])] {
        let (mut c, mut g) = layer_guest(layer, 1.0);
        let seen = run(body(&points::LAYER_END), &mut c, &mut g, &|_, _| false);
        assert_eq!(seen.layer_resets, want, "layer {layer}");
        assert_eq!(g.u32(PALETTE_STAGES).unwrap(), 5, "layer {layer}");
        assert_eq!((g.u32(LAYER_CURRENT).unwrap(), g.u32(LAYER_BOUND).unwrap()), (0, u32::MAX), "layer {layer}");
    }
}

#[test]
fn a_layer_end_sets_a_stipple_that_is_not_one() {
    let (mut c, mut g) = layer_guest(4, 0.5);
    let seen = run(body(&points::LAYER_END), &mut c, &mut g, &|_, _| false);
    assert_eq!(seen.stipple_rows, vec![1.0]);
    assert_eq!(seen.stipples, vec![0x55]);
    assert_eq!(g.u32(LAYER_STIPPLE).unwrap(), 1.0f32.to_bits());
    // Within the tolerance it is left alone.
    let (mut c, mut g) = layer_guest(4, 1.0005);
    let seen = run(body(&points::LAYER_END), &mut c, &mut g, &|_, _| false);
    assert!(seen.stipples.is_empty());
    assert_eq!(g.u32(LAYER_STIPPLE).unwrap(), 1.0005f32.to_bits());
}
