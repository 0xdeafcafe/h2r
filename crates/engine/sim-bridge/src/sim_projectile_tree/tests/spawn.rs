//! `17c0e0` against the lifted body: the callees are stubs; what they
//! would leave in the frame (the markers, the object's vector, the cone
//! direction) is written into it first, on both sides.

use super::*;
use crate::lifted_diff::STACK;

fn spawn_fn(cx: Cx) -> EntryFuture {
    Box::pin(spawn_points(cx))
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

const TRAIL_OWNER: u32 = 0x0063_0000;
const TRAIL_DATA: u32 = 0x0063_0100;
const POINT_OWNER: u32 = 0x0063_0400;
const POINT_DATA: u32 = 0x0063_0500;
const SEED_OWNER: u32 = 0x0063_0800;
const WORLD_AT: u32 = 0x0063_0900;
const ROWS: u32 = 0x0063_0a00;
const TAG_TABLE: u32 = 0x0063_0c00;
const TRAIL_DEF: u32 = 0x0063_1000;
const OBJECT_DEF: u32 = 0x0063_1400;
const MARKER_ROWS: u32 = 0x0063_1800;
const EFFECT: u32 = 0xe100_0002;
const TRAIL: u32 = TRAIL_DATA + 2 * trail::TRAIL_SIZE;
const TRAIL_TAG: u32 = 0xe3e3_0005;
const OBJECT_TAG: u32 = 0xe3e3_0007;
const HEAD: u32 = 0xe400_0004;

fn point_at(index: u32) -> u32 {
    POINT_DATA + index * trail::POINT_SIZE
}

/// What one case varies.
#[derive(Clone, Copy)]
struct Spawn {
    flags: u16,
    head: u32,
    /// The marker's position equals the head point's.
    same: bool,
    markers: u32,
    world: u16,
    leaf: u32,
    handle: u32,
    count: u32,
    force: u8,
}

impl Spawn {
    const BASE: Spawn = Spawn { flags: 0, head: HEAD, same: false, markers: 2, world: 0x33, leaf: 5, handle: 3, count: 2, force: 0 };
}

fn spawn_world(s: &Spawn) -> Writes {
    let mut w = world(3, u32::MAX, 0, 0, u32::MAX);
    let b = body(1);
    put(&mut w, b, OBJECT_TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAG_TABLE);
    put(&mut w, TAG_TABLE + ((TRAIL_TAG & 0xffff) << 4) + 8, TRAIL_DEF);
    put(&mut w, TAG_TABLE + ((OBJECT_TAG & 0xffff) << 4) + 8, OBJECT_DEF);
    put(&mut w, OBJECT_DEF + 0x98, MARKER_ROWS);
    put(&mut w, MARKER_ROWS + 8, 0xbeef);
    put(&mut w, trail::TRAILS, TRAIL_OWNER);
    put(&mut w, TRAIL_OWNER + 0x44, TRAIL_DATA);
    put(&mut w, trail::POINTS, POINT_OWNER);
    put(&mut w, POINT_OWNER + 0x44, POINT_DATA);
    put(&mut w, trail::RANDOM, SEED_OWNER);
    put(&mut w, trail::WORLD, WORLD_AT);
    put(&mut w, WORLD_AT + 0x30, ROWS);
    put(&mut w, 0x004e_033c, WORLD_AT);
    for leaf in [5u32, 6] {
        put16(&mut w, ROWS + leaf * 8, 0x44);
    }
    put16(&mut w, trail::WORLD_WORD, s.world);
    for (at, v) in [(0x45dbc0u32, 1.0f32), (0x45dbdc, 1e-4)] {
        put(&mut w, at, v.to_bits());
    }
    // The trail: its tag, the object, marker index 0, scale 2, the head.
    put(&mut w, TRAIL + 4, TRAIL_TAG);
    put(&mut w, TRAIL + 8, OBJECT);
    put16(&mut w, TRAIL + 0x0c, 0);
    put(&mut w, TRAIL + 0x14, 2.0f32.to_bits());
    put(&mut w, TRAIL + 0x38, s.head);
    put16(&mut w, TRAIL_DEF + 2, s.flags);
    put(&mut w, TRAIL_DEF + 0x0c, 0x1111);
    put(&mut w, TRAIL_DEF + 8, 3.0f32.to_bits());
    put(&mut w, TRAIL_DEF + 0x10, 0.25f32.to_bits());
    put(&mut w, TRAIL_DEF + 0x14, 0.5f32.to_bits());
    // The head point and its position.
    let head = point_at(4);
    put(&mut w, head + 0x0c, 7.0f32.to_bits());
    put(&mut w, head + 0x34, u32::MAX);
    for j in 0..3u32 {
        let marker_pos = [4.0f32, 5.0, 6.0][j as usize];
        put(&mut w, head + 0x1c + 4 * j, if s.same { marker_pos } else { marker_pos + 1.0 }.to_bits());
        put(&mut w, head + 0x28 + 4 * j, (j as f32 + 0.5).to_bits());
    }
    // What the callees would leave in the frame.
    let f = STACK - trail::FRAME_BYTES;
    for i in 0..4u32 {
        let m = f + trail::slot::MARKERS + i * trail::MARKER_SIZE;
        for j in 0..3u32 {
            put(&mut w, m + 0x3c + 4 * j, (0.25 * (j + i) as f32).to_bits());
            put(&mut w, m + 0x60 + 4 * j, ([4.0f32, 5.0, 6.0][j as usize] + i as f32 * 0.5).to_bits());
        }
    }
    for j in 0..3u32 {
        put(&mut w, f + trail::slot::OBJECT + 4 * j, (10.0 * (j + 1) as f32).to_bits());
        put(&mut w, f + trail::slot::CONE + 4 * j, (0.1 + j as f32).to_bits());
    }
    w
}

fn spawn_check(s: &Spawn, what: &str) -> bool {
    use guest_layout::entry::f80_from_f32;
    let w = spawn_world(s);
    let stubs = [
        Stub::new(MARKERS, 3, 12, s.markers),
        Stub { st0: Some(f80_from_f32(0.75)), ..Stub::new(RANDOM, 2, 8, 0) },
        Stub::new(ALLOCATE, 0, 0, s.handle),
        Stub::new(CONE, 2, 8, 0),
        Stub::new(LOCATE, 0, 0, s.leaf),
        Stub::new(RELOCATE, 0, 0, 0),
        Stub::new(OBJECT_VECTOR, 1, 4, 0),
    ];
    let case = Case {
        point: points::TRAIL_SPAWN_POINTS.base,
        writes: &w,
        regs: Regs { eax: EFFECT, ..regs(0x77, 0x5678) },
        stack: &[s.count, u32::from(s.force)],
        stubs: &stubs,
        watch: &[(TRAIL_DATA, 4 * trail::TRAIL_SIZE), (POINT_DATA, 8 * trail::POINT_SIZE)],
    };
    check_masked(&format!("17c0e0 {what}"), &case, &spawn_fn, 0)
}

#[test]
fn the_typed_spawn_matches_the_lifted_one_over_counts_and_chains() {
    for count in [0u32, 1, 2, 3, 0x1_0002, 0xffff] {
        for force in [0u8, 1] {
            for head in [u32::MAX, HEAD] {
                for same in [false, true] {
                    let s = Spawn { count, force, head, same, ..Spawn::BASE };
                    if !spawn_check(&s, &format!("count {count:#x} force {force} head {head:#x} same {same}")) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_spawn_matches_the_lifted_one_over_markers_and_flags() {
    for markers in [0u32, 1, 3, 4, 0xffff, 0x1_0001] {
        for flags in [0u16, 8, 0x10, 0x18] {
            let s = Spawn { markers, flags, ..Spawn::BASE };
            if !spawn_check(&s, &format!("markers {markers:#x} flags {flags:#x}")) {
                return;
            }
        }
    }
}

#[test]
fn the_typed_spawn_matches_the_lifted_one_over_the_world_and_the_pool() {
    for world in [0xffffu16, 0x33] {
        for leaf in [u32::MAX, 5, 6] {
            for handle in [u32::MAX, 3, 0xe400_0003] {
                let s = Spawn { world, leaf, handle, ..Spawn::BASE };
                if !spawn_check(&s, &format!("world {world:#x} leaf {leaf:#x} handle {handle:#x}")) {
                    return;
                }
            }
        }
    }
}
