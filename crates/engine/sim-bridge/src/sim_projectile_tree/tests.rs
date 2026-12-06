//! The typed projectile tree entries against the lifted bodies on one
//! memory (`crate::lifted_diff`; needs `H2_XBE`, else each test passes
//! without running). Their guest callees are stubs; `eax` is compared
//! under a mask of none where the callers read nothing back.

use super::*;
use crate::lifted_diff::{Case, Stub, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::Regs;

pub(crate) const ARRAY: u32 = 0x0062_0000;
pub(crate) const DATA_PTR: u32 = 0x0062_0100;
pub(crate) const BODIES: u32 = 0x0062_1000;
pub(crate) const OBJECT: u32 = 0xe200_0001;
const OWNER: u32 = 0x0062_a000;
const POOL_DATA: u32 = 0x0062_a100;
const PARTS: u32 = 0x0062_b000;
const PART_OBJECTS: u32 = 0x0062_c000;
const VTABLES: u32 = 0x0062_d000;
const VEC: u32 = 0x0062_e000;
const POS: u32 = 0x0062_e100;
/// The virtual `+18` of part `i` is `KIND_FN + i`.
const KIND_FN: u32 = 0x0060_0000;

pub(crate) type Writes = Vec<(u32, Vec<u8>)>;

pub(crate) fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

pub(crate) fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

pub(crate) fn body(slot: u32) -> u32 {
    BODIES + slot * 0x400
}

/// One object (slot 1) of `kind` with its element handle, flags byte,
/// changed byte and replica word, and the element pool.
fn world(kind: u8, element: u32, flags: u8, changed: u8, replica: u32) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    let header = DATA_PTR + 12;
    put8(&mut w, header + 3, kind);
    put(&mut w, header + 8, body(1));
    let b = body(1);
    put(&mut w, b + sync::body::ELEMENT, element);
    put8(&mut w, b + sync::body::FLAGS, flags);
    put8(&mut w, b + sync::body::CHANGED, changed);
    put(&mut w, b + sync::body::REPLICA, replica);
    put(&mut w, sync::POOL, OWNER);
    put(&mut w, OWNER + 0x44, POOL_DATA);
    w
}

fn regs(eax: u32, edx: u32) -> Regs {
    Regs { eax, ecx: 0x1234, edx, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn replica_fn(cx: Cx) -> EntryFuture {
    Box::pin(replica_physics(cx))
}

fn sync_fn(cx: Cx) -> EntryFuture {
    Box::pin(component_sync(cx))
}

#[test]
fn the_typed_replica_physics_matches_the_lifted_one() {
    let stubs = [Stub::new(ELEMENT_RELEASE, 0, 0, 0), Stub::new(MARK_CHANGED, 0, 0, 0), Stub::new(UPDATE_FLAG, 2, 8, 0)];
    for kind in [0u8, 1, 2, 3, 4, 5, 6, 7, 11, 12, 13, 35, 255] {
        for flags in [0u8, 0x40, 0xff, 0xbf] {
            for element in [u32::MAX, 3, 0x1_0003] {
                for keep in [0u32, 1, 0x100, 5] {
                    for (changed, replica) in [(0u8, u32::MAX), (3, 0x55)] {
                        let w = world(kind, element, flags, changed, replica);
                        let case = Case {
                            point: points::CREATURE_PROBE_REPLICA_PHYSICS.base,
                            writes: &w,
                            regs: regs(0x77, keep),
                            stack: &[OBJECT],
                            stubs: &stubs,
                            watch: &[(body(1), 0x100)],
                        };
                        let name = format!("b9b90 type {kind} flags {flags:#x} element {element:#x} keep {keep:#x} replica {replica:#x}");
                        if !check_masked(&name, &case, &replica_fn, 0) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// An object (slot 1) of `kind` with element 2: the element's flags, named
/// part, and `count` parts, each with its own byte and a virtual `+18`
/// function (`KIND_FN + i`).
fn element_world(kind: u8, flags: u32, named: u8, bytes: &[u8]) -> Writes {
    let mut w = world(kind, 2, 0, 0, u32::MAX);
    let e = POOL_DATA + 2 * sync::ELEMENT_SIZE;
    put(&mut w, e + 4, flags);
    put8(&mut w, e + 0x18, named);
    put(&mut w, e + 0x70, PARTS);
    put(&mut w, e + 0x74, bytes.len() as u32);
    for (i, &byte) in bytes.iter().enumerate() {
        let i = i as u32;
        let p = PART_OBJECTS + i * 0x100;
        put(&mut w, PARTS + i * sync::PART_SIZE + 0x40, p);
        put8(&mut w, p + 0x40, byte);
        put(&mut w, p + 0x3c, p + 0x80);
        put(&mut w, p + 0x80, VTABLES + i * 0x40);
        put(&mut w, VTABLES + i * 0x40 + 0x18, KIND_FN + i);
    }
    w
}

#[test]
fn the_typed_component_sync_matches_the_lifted_one_over_every_part() {
    for count in [0usize, 1, 3] {
        for bytes in [[0u8, 0, 0], [0, 1, 0], [1, 0, 0]] {
            for answers in [[1u32, 1, 1], [1, 6, 1], [6, 6, 6]] {
                for (wants, release, flags) in [(1u32, 0u8, 0x20u32), (0, 0, 0x20), (1, 1, 0x20), (1, 1, 0)] {
                    for (vector, position) in [(0u32, 0u32), (VEC, 0), (VEC, POS), (0, POS)] {
                        let w = element_world(0, flags, 0, &bytes[..count]);
                        let stubs = [
                            Stub::new(ELEMENT_WANTS, 0, 0, wants),
                            Stub::new(SYNC_VECTOR, 1, 4, 0),
                            Stub::new(SYNC_POSITION, 1, 4, 0),
                            Stub::new(ELEMENT_RELEASE, 0, 0, 0),
                            Stub::new(KIND_FN, 0, 0, answers[0]),
                            Stub::new(KIND_FN + 1, 0, 0, answers[1]),
                            Stub::new(KIND_FN + 2, 0, 0, answers[2]),
                        ];
                        let case = Case {
                            point: points::PROJECTILE_COMPONENT_SYNC.base,
                            writes: &w,
                            regs: Regs { ebx: vector, ..regs(OBJECT, 0x5678) },
                            stack: &[position, u32::from(release)],
                            stubs: &stubs,
                            watch: &[(POOL_DATA, 0x400)],
                        };
                        let name = format!("1c4b00 loop count {count} bytes {bytes:?} answers {answers:?} wants {wants} release {release} flags {flags:#x}");
                        if !check_masked(&name, &case, &sync_fn, 0) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_component_sync_matches_the_lifted_one_over_the_named_part() {
    for named in [0u8, 1, 2, 3, 0x7f, 0x80, 0xff] {
        for count in [0usize, 1, 3] {
            for bytes in [[0u8, 0, 0], [0, 1, 0], [1, 0, 0]] {
                for skipped in [0u32, 1] {
                    for (release, flags) in [(0u8, 0x20u32), (1, 0x20), (1, 0)] {
                        for (vector, position) in [(0u32, 0u32), (VEC, POS)] {
                            let w = element_world(1, flags, named, &bytes[..count]);
                            let stubs = [
                                Stub::new(ELEMENT_WANTS, 0, 0, 1),
                                Stub::new(PART_SKIPPED, 0, 0, skipped),
                                Stub::new(SYNC_VECTOR, 1, 4, 0),
                                Stub::new(SYNC_POSITION, 1, 4, 0),
                                Stub::new(ELEMENT_RELEASE, 0, 0, 0),
                            ];
                            let case = Case {
                                point: points::PROJECTILE_COMPONENT_SYNC.base,
                                writes: &w,
                                regs: Regs { ebx: vector, ..regs(OBJECT, 0x5678) },
                                stack: &[position, u32::from(release)],
                                stubs: &stubs,
                                watch: &[(POOL_DATA, 0x400)],
                            };
                            let name = format!("1c4b00 named {named:#x} count {count} bytes {bytes:?} skipped {skipped} release {release} flags {flags:#x}");
                            if !check_masked(&name, &case, &sync_fn, 0) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn collide_fn(cx: Cx) -> EntryFuture {
    Box::pin(collide(cx))
}

const ENTRIES: u32 = 0x0062_f000;
const DEFINITION: u32 = 0x0062_f400;
const UP_AT: u32 = 0x0062_f800;
const FALLBACK_AT: u32 = 0x0062_f810;
const TO: u32 = 0x0062_f900;
const RECORD: u32 = 0x0062_fa00;
const TAG: u32 = 0xe3e3_0007;

/// An object (slot 1) of definition `TAG` at `pos`, moving to `to`.
fn collide_world(pos: [f32; 3], to: [f32; 3], radius: f32, mark: u32) -> Writes {
    let mut w = world(5, u32::MAX, 0, 0, u32::MAX);
    let b = body(1);
    put(&mut w, b, TAG);
    for i in 0..3u32 {
        put(&mut w, b + 0x64 + 4 * i, pos[i as usize].to_bits());
        put(&mut w, TO + 4 * i, to[i as usize].to_bits());
    }
    put(&mut w, b + 0xc4, mark);
    put(&mut w, b + 0x140, 0x42);
    put(&mut w, points::TAG_ENTRIES.base, ENTRIES);
    put(&mut w, ENTRIES + ((TAG & 0xffff) << 4) + 8, DEFINITION);
    put(&mut w, DEFINITION + 0xc8, radius.to_bits());
    put(&mut w, 0x0045_dbdc, 1e-4f32.to_bits());
    put(&mut w, 0x0046_87b0, UP_AT);
    put(&mut w, 0x0046_87ac, FALLBACK_AT);
    for (i, (u, f)) in [(0.0f32, 1.0f32), (0.0, 0.0), (1.0, 0.0)].into_iter().enumerate() {
        put(&mut w, UP_AT + 4 * i as u32, u.to_bits());
        put(&mut w, FALLBACK_AT + 4 * i as u32, f.to_bits());
    }
    w
}

#[test]
fn the_typed_collision_matches_the_lifted_one() {
    use crate::lifted_diff::STACK;
    let moves: [([f32; 3], [f32; 3]); 6] = [
        ([0.0, 0.0, 0.0], [3.0, 0.0, 0.0]),
        ([1.0, 2.0, 3.0], [1.5, -2.0, 7.0]),
        ([0.0, 0.0, 0.0], [0.0, 0.0, 3.0]),
        ([1.0, 1.0, 1.0], [1.0, 1.0, 1.0]),
        ([0.0, 0.0, 0.0], [f32::NAN, 1.0, 0.0]),
        ([0.25, 0.5, 0.75], [1e-5, 1e5, -3.5]),
    ];
    for (pos, to) in moves {
        for radius in [0.5f32, 1e-5, 1e-4, f32::NAN, 0.0, -1.0] {
            for mark in [u32::MAX, 5] {
                for sweep in [0u32, 1] {
                    for length in [0.0f32, 2.0, f32::NAN, -0.0] {
                        let w = collide_world(pos, to, radius, mark);
                        let stubs = [
                            Stub::new(SWEEP, 6, 24, sweep),
                            Stub { xmm0: length.to_bits(), ..Stub::new(NORMALIZE, 0, 0, 0) },
                        ];
                        let case = Case {
                            point: points::PROJECTILE_COLLIDE.base,
                            writes: &w,
                            regs: Regs { ecx: OBJECT, edi: TO, ..regs(0x77, 0x5678) },
                            stack: &[RECORD],
                            stubs: &stubs,
                            watch: &[(STACK - 0x34, 0x34), (body(1), 0x200)],
                        };
                        let name = format!("fc030 pos {pos:?} to {to:?} radius {radius} mark {mark:#x} sweep {sweep} length {length}");
                        if !check_masked(&name, &case, &collide_fn, 0xff) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

mod spawn;
mod target;
mod ends;
mod hit;
