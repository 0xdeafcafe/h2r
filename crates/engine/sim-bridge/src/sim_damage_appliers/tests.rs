//! The typed `d6a70` against the lifted body on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else the test passes without
//! running). The callees are stubs both sides see as calls; the damage
//! information is the Rust leaf on the typed side and the lifted `d5b60`
//! on the other, over one set of tags.

use super::*;
use crate::lifted_diff::{Case, Stub, check};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const LINK_DEF: u32 = 0x0060_2900;
const INFO: u32 = 0x0060_3000;
const SECTIONS_AT: u32 = 0x0060_3400;
/// The body's section records (`+122` names them).
const RECORDS: u32 = 0x140;
/// The object: slot 1.
const OBJECT: u32 = 0xe200_0001;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn world(flags: u16, vitality: f32, with_info: bool, effect: u32, owner: u32) -> Vec<(u32, Vec<u8>)> {
    let mut body = vec![0u8; 0x140];
    body[..4].copy_from_slice(&le(5));
    body[0xe8..0xec].copy_from_slice(&vitality.to_bits().to_le_bytes());
    body[0xf4..0xf8].copy_from_slice(&le(0x3f80_0000));
    body[0x10a..0x10c].copy_from_slice(&flags.to_le_bytes());
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (BODY, body),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + (5 << 4) + 8, le(DEF)),
        (TAGS + (6 << 4) + 8, le(LINK_DEF)),
        (DEF + 0x38, le(6)),
        (LINK_DEF + 0x60, le(u32::from(with_info))),
        (LINK_DEF + 0x64, le(INFO)),
        (INFO + INFO_EFFECT, le(effect)),
        (OWNER, le(owner)),
    ]
}

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(shield_depleted(cx))
}

#[test]
fn the_typed_step_matches_the_lifted_one() {
    let stubs = [Stub::new(RECHARGE_EFFECT, 4, 16, 0x1111), Stub::new(SHIELD_EFFECT, 4, 16, 0x2222_3333)];
    for flags in [0u16, 0x8, 0x48, 0x100, 0xffff, 0x00f0] {
        for vitality in [0.0f32, 0.5, -1.0, f32::NAN, f32::INFINITY] {
            for with_info in [false, true] {
                let w = world(flags, vitality, with_info, 0x0e55, 0xfeed);
                let case = Case {
                    point: points::DAMAGE_SHIELD_DEPLETED.base,
                    writes: &w,
                    regs: Regs { edi: OBJECT, eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ..Default::default() },
                    stack: &[],
                    stubs: &stubs,
                    watch: &[(BODY + 0xe4, 0x5c)],
                };
                let name = format!("d6a70 flags {flags:#x} vitality {vitality} info {with_info}");
                if !check(&name, &case, &entry) {
                    return;
                }
            }
        }
    }
}

fn destroyed_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(destroyed_entry(cx))
}

/// What the destruction reads beside `d6a70`'s: the information's sections
/// (count `+bc`, records at `+c0`, `0x38` apiece), and the type byte. `dae60`
/// is lifted on one side and Rust on the other.
fn destroyed_world(kind: u8, flags: &[u8], count: i32, with_info: bool) -> Vec<(u32, Vec<u8>)> {
    let mut w = world(0, 0.0, with_info, 0, 0xfeed);
    w.push((BODY + 0xaa, vec![kind]));
    // `d6b60` finds no children and `e6460` nothing to leave.
    w.push((BODY + 0x10, le(u32::MAX)));
    w.push((DEF + 0x30c, le(u32::MAX)));
    w.push((INFO + 0xbc, le(count as u32)));
    w.push((INFO + 0xc0, le(SECTIONS_AT)));
    for (i, &f) in flags.iter().enumerate() {
        w.push((SECTIONS_AT + 0x38 * i as u32 + 4, vec![f]));
        // `dae60` runs as Rust on the typed side and lifted on the other:
        // the section's state count `+0c` (none here).
        w.push((SECTIONS_AT + 0x38 * i as u32 + 0x0c, le(0)));
    }
    // `dae60`'s: the body's section records (a signed offset at `+122`),
    // whose level byte `+2` it sets, and the image's 1.0.
    w.push((BODY + 0x122, 0x140u16.to_le_bytes().to_vec()));
    w.push((BODY + RECORDS, vec![0; 0x20]));
    w.push((sim_objects::damage::guest::ONE, 1.0f32.to_bits().to_le_bytes().to_vec()));
    w
}

#[test]
fn the_typed_destruction_matches_the_lifted_one() {
    let stubs = [
        Stub::new(DEPLETE, 4, 16, 0x1111),
        Stub::new(FINISH, 1, 4, 0x5555_6666),
    ];
    for kind in [0u8, 1, 0xff] {
        for with_info in [false, true] {
            for (flags, count) in [(&[][..], 0i32), (&[8u8][..], 1), (&[0u8, 8, 0xf7, 0xff][..], 4), (&[8u8, 8][..], -1), (&[0u8][..], 1)] {
                let w = destroyed_world(kind, flags, count, with_info);
                let case = Case {
                    point: points::DAMAGE_DESTROYED.base,
                    writes: &w,
                    regs: Regs { eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
                    stack: &[OBJECT],
                    stubs: &stubs,
                    watch: &[(BODY + 0xaa, 1), (BODY + RECORDS, 0x20)],
                };
                let name = format!("d6bc0 kind {kind} info {with_info} flags {flags:?} count {count}");
                if !check(&name, &case, &destroyed_entry_fn) {
                    return;
                }
            }
        }
    }
}

const CHILD_BODIES: u32 = 0x0060_4000;

/// An object tree in slots 1 to 4: the body of slot `n` at `CHILD_BODIES +
/// n * 0x100`, its first child at `+10` and next sibling at `+0c`.
fn tree(first: [u32; 5], next: [u32; 5]) -> Vec<(u32, Vec<u8>)> {
    let mut w = vec![(points::OBJECTS.base, le(ARRAY)), (ARRAY + DATA, le(DATA_PTR))];
    for n in 1..5u32 {
        let handle = |s: u32| if s == 0 { u32::MAX } else { 0xe200_0000 | s };
        w.push((DATA_PTR + 12 * n + 8, le(CHILD_BODIES + n * 0x100)));
        w.push((CHILD_BODIES + n * 0x100 + 0x10, le(handle(first[n as usize]))));
        w.push((CHILD_BODIES + n * 0x100 + 0x0c, le(handle(next[n as usize]))));
    }
    w
}

fn children_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(children_detached(cx))
}

#[test]
fn the_typed_child_walk_matches_the_lifted_one() {
    // (first child, next sibling) per slot; 0 is none.
    let shapes: [([u32; 5], [u32; 5]); 4] = [
        ([0; 5], [0; 5]),
        ([0, 2, 0, 0, 0], [0; 5]),
        ([0, 2, 0, 4, 0], [0, 0, 3, 0, 0]),
        ([0, 2, 3, 0, 0], [0, 0, 4, 0, 0]),
    ];
    for (shape, (first, next)) in shapes.iter().enumerate() {
        for tests in [[0u32; 4], [1, 0, 1, 0], [0, 1, 0, 1], [0x0102_0301; 4]] {
            let mut w = tree(*first, *next);
            // The child test reads nothing: it is a stub whose answer depends on the child.
            let stubs: Vec<Stub> = vec![Stub::new(CHILD_TEST, 1, 4, tests[0])];
            let _ = &mut w;
            let case = Case {
                point: points::DAMAGE_CHILDREN_DETACHED.base,
                writes: &w,
                regs: Regs { eax: 0xdead_beef, ecx: 1, edx: 2, ebx: 3, esi: 4, edi: 5, ..Default::default() },
                stack: &[OBJECT],
                stubs: &stubs,
                watch: &[],
            };
            if !check(&format!("d6b60 shape {shape} test {:#x}", tests[0]), &case, &children_entry_fn) {
                return;
            }
        }
    }
}

fn unit_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(unit_destroyed_entry(cx))
}

#[test]
fn the_typed_unit_destruction_matches_the_lifted_one() {
    let stubs = [Stub::new(PLACE, 0, 0, 0x77), Stub::new(SPAWN, 3, 12, 0x1e0f_1e0f)];
    for leaves in [u32::MAX, 4, 0] {
        for flags in [0u32, 0x100, 0xffff_feff, 0x1234_5700, 0x0000_0101] {
            for word in [0u16, 0xffff, 7] {
                let mut w = world(0, 0.0, false, 0, 0xfeed);
                w.push((DEF + 0x30c, le(leaves)));
                w.push((DEF + 0x1f0, le(flags)));
                w.push((DEF + 0x310, word.to_le_bytes().to_vec()));
                let case = Case {
                    point: points::DAMAGE_UNIT_DESTROYED.base,
                    writes: &w,
                    regs: Regs { eax: 0xdead_beef, ecx: 1, edx: 2, ebx: 3, esi: 4, edi: 5, ..Default::default() },
                    stack: &[OBJECT],
                    stubs: &stubs,
                    watch: &[],
                };
                let name = format!("e6460 leaves {leaves:#x} flags {flags:#x} word {word:#x}");
                if !check(&name, &case, &unit_entry_fn) {
                    return;
                }
            }
        }
    }
}

mod deplete;
