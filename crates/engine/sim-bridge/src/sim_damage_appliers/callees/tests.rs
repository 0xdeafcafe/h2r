//! The typed `d9b60`, `dc230`, `d9490`, `d82e0` and `db210` against the
//! lifted bodies on one memory (`crate::lifted_diff`; needs `H2_XBE`, else
//! the tests pass without running). The leaf callees are stubs both sides
//! see as calls; the damage information is the Rust leaf on the typed side
//! and the lifted `d5b60` on the other, over one set of tags. `eax` is not
//! compared where retail leaves the last callee's in it and the callers
//! ignore it; `xmm0` is compared where the typed entry returns one. The
//! arc cosine `322bd8` returns on the x87, which a stub cannot, so the
//! `d82e0` cases keep it from being reached (no marker answers); the
//! kernel's cone test is the unit tests'.

use super::*;
use crate::lifted_diff::{Answer, Case, STACK, Stub, check_masked};
use sim_objects::damage::guest::{ONE, SMALL, ZERO};
use guest_layout::datum::layout::DATA;

const ARRAY: u32 = 0x0061_0000;
const DATA_PTR: u32 = 0x0061_0100;
const BODIES: u32 = 0x0061_1000;
const TAGS: u32 = 0x0061_2000;
const DEFS: u32 = 0x0061_3000;
const INFO: u32 = 0x0061_8000;
const SECTIONS: u32 = 0x0061_8200;
const ROWS: u32 = 0x0061_8400;
const TABLE: u32 = 0x0061_8800;
const LINKS: u32 = 0x0061_9000;
const REC: u32 = 0x0061_a000;
const BLOCK: u32 = 0x0061_a400;
const FRAME_AT: u32 = 0x0061_a800;
const REPORT_AT: u32 = 0x0061_ac00;
const SEED_PTR: u32 = 0x0061_b000;
const WORLD_AT: u32 = 0x0061_b100;
const RELATIONS: u32 = 0x0061_b200;
const SET: u32 = 0x0061_b400;
const EFFECTS: u32 = 0x0061_b800;
const BYTE_AT: u32 = 0x0061_bc00;
const MODEREC: u32 = 0x0061_bd00;
const GAME_TYPE: u32 = 0x0061_bd08;

const OBJECT: u32 = 0xe200_0001;
const NEXT: u32 = 0xe200_0002;
const CHILD: u32 = 0xe200_0003;

/// Memory both sides start from.
#[derive(Default)]
struct W(Vec<(u32, Vec<u8>)>);

impl W {
    fn u32(&mut self, at: u32, v: u32) -> &mut Self {
        self.0.push((at, v.to_le_bytes().to_vec()));
        self
    }
    fn u16(&mut self, at: u32, v: u16) -> &mut Self {
        self.0.push((at, v.to_le_bytes().to_vec()));
        self
    }
    fn u8(&mut self, at: u32, v: u8) -> &mut Self {
        self.0.push((at, vec![v]));
        self
    }
    fn f32(&mut self, at: u32, v: f32) -> &mut Self {
        self.u32(at, v.to_bits())
    }
    fn def(tag: u32) -> u32 {
        DEFS + tag * 0x400
    }
    fn body(slot: u32) -> u32 {
        BODIES + slot * 0x400
    }
    /// The object tables, tags 1 (the record), 5 and 6 (objects), 7 (the
    /// link definition whose block `d5b60` finds `INFO` in), and `n` objects.
    fn base(&mut self, kinds: [u8; 3]) -> &mut Self {
        // The image's constants the kernels read through guest memory
        // (`sim_objects::damage::guest::{ONE, ZERO, SMALL}`): 1.0, 0.0, 1e-4.
        self.f32(ONE, 1.0).f32(ZERO, 0.0).f32(SMALL, 1e-4);
        // `[0x45dc50]`, the range draw's scale (the image holds 0x37800080,
        // a hair over 1/65536): `d9b60` reads it when its range is not a point.
        self.u32(sim_objects::damage::scale::RANGE_SCALE, 0x3780_0080);
        self.u32(points::OBJECTS.base, ARRAY).u32(ARRAY + DATA, DATA_PTR).u32(points::TAG_ENTRIES.base, TAGS);
        for tag in [1u32, 5, 6, 7, 9] {
            self.u32(TAGS + (tag << 4) + 8, Self::def(tag));
        }
        for (i, kind) in kinds.into_iter().enumerate() {
            let slot = i as u32 + 1;
            let header = DATA_PTR + 12 * slot;
            self.u8(header + 3, kind).u32(header + 8, Self::body(slot));
            let b = Self::body(slot);
            self.u32(b, if slot == 2 { 6 } else { 5 }).u8(b + 0xaa, kind);
            for link in [0x0c, 0x10, 0x14] {
                self.u32(b + link, u32::MAX);
            }
        }
        // The information: the link definition's block holds one element.
        self.u32(Self::def(5) + 0x38, 7).u32(Self::def(6) + 0x38, 7);
        self.u32(Self::def(7) + 0x60, 1).u32(Self::def(7) + 0x64, INFO);
        self.u32(MODE, MODEREC).u8(MODEREC + 0x0c, 0).u32(GAME_TYPE, 0);
        self
    }
}

fn run(name: &str, writes: &[(u32, Vec<u8>)], regs: Regs, stack: &[u32], stubs: &[Stub], watch: &[(u32, u32)], mask: u32, entry: &guest_layout::entry::EntryFn, point: u32) -> bool {
    let case = Case { point, writes, regs, stack, stubs, watch };
    check_masked(name, &case, entry, mask)
}

fn regs() -> Regs {
    Regs { eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

// ---- dc230 ----

fn weight_fn(cx: Cx) -> EntryFuture {
    Box::pin(weight_entry(cx))
}

#[test]
fn the_typed_weight_matches_the_lifted_one() {
    for kinds in [[0u8, 0, 0], [1, 1, 0], [3, 0, 0], [0, 3, 0], [0, 12, 0]] {
        for idx in [0u16, 1, 0xffff] {
            for key_hit in [false, true] {
                for rec_flags in [0u32, 0x2000] {
                    for count in [0u32, 2] {
                        let mut w = W::default();
                        w.base(kinds);
                        w.u16(W::body(1) + 0x1fc, idx);
                        w.u32(REC, 1).u32(W::def(1) + 0x14, rec_flags).f32(W::def(1) + 0x44, 3.0);
                        w.u32(W::def(6) + 0x1cc, TABLE).u32(TABLE + 4, 77).u32(TABLE + 0xb0 + 4, 78);
                        w.u32(INFO + 0xd8, count).u32(INFO + 0xdc, ROWS);
                        w.u32(ROWS, 5).u32(ROWS + 0x14, if key_hit { 78 } else { 99 }).f32(ROWS + 0x14 + 4, 0.5);
                        w.u32(ROWS + 4, 0);
                        let regs = Regs { eax: OBJECT, ecx: NEXT, edx: REC, ..regs() };
                        let name = format!("dc230 kinds {kinds:?} idx {idx:#x} hit {key_hit} flags {rec_flags:#x} count {count}");
                        if !run(&name, &w.0, regs, &[], &[], &[(REC, 4)], 0, &weight_fn, points::DAMAGE_CHAIN_WEIGHT.base) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

// ---- d9490 ----

fn build_fn(cx: Cx) -> EntryFuture {
    Box::pin(build_entry(cx))
}

#[test]
fn the_typed_report_matches_the_lifted_one() {
    for kind in [0u8, 1, 3, 12] {
        for fb in [0u32, 1, 4, 8, 0x10, 0x40, 0x80, 0x200, 0x3d5] {
            for rflags in [0u32, 1, 0x10, 0x80, 0x2000, 0x2091] {
                for f18 in [0.0f32, 0.5, -1.0, f32::NAN] {
                    let mut w = W::default();
                    w.base([kind, 0, 0]);
                    for i in 0..0x90u32 {
                        w.u8(REC + i, (i * 7 + 3) as u8);
                    }
                    w.u32(REC + 4, rflags);
                    for i in 0..0x40u32 {
                        w.u8(FRAME_AT + i, (i * 5 + 1) as u8);
                    }
                    w.u32(FRAME_AT + 0x30, fb).f32(FRAME_AT + 0x18, f18);
                    for i in 0..0x54u32 {
                        w.u8(REPORT_AT + i, 0xee);
                    }
                    let regs = Regs { eax: REPORT_AT, edi: FRAME_AT, esi: REC, ..regs() };
                    let stubs = [Stub::new(UNIT_REPORT, 4, 16, 1), Stub::new(SPECIAL_REPORT, 1, 4, 2)];
                    let name = format!("d9490 kind {kind} frame {fb:#x} record {rflags:#x} f18 {f18}");
                    if !run(&name, &w.0, regs, &[OBJECT], &stubs, &[(REPORT_AT, 0x54)], 0, &build_fn, points::DAMAGE_REPORT_BUILD.base) {
                        return;
                    }
                }
            }
        }
    }
}

// ---- d9b60 ----

fn scale_fn(cx: Cx) -> EntryFuture {
    Box::pin(scale_entry(cx))
}

#[test]
fn the_typed_scale_matches_the_lifted_one() {
    for (a, b) in [(1.0f32, 1.0f32), (1.0, 3.0), (f32::NAN, 1.0), (0.0, 0.0)] {
        for owner in [u32::MAX, 0xe200_0002] {
            for actor in [u32::MAX, 5] {
                for game_type in [0u32, 1] {
                    for word in [0xffffu16, 3, 0x20] {
                        for set_bit in [false, true] {
                            for relation_table in [false, true] {
                                let mut w = W::default();
                                w.base([0, 0, 0]);
                                w.u32(REC, 1).u32(REC + 0x0c, owner).u16(REC + 0x10, word).f32(REC + 0x54, 0.25).f32(REC + 0x5c, 2.0).u32(REC + 8, 0x33);
                                w.f32(BLOCK + 0x0c, 3.0).f32(BLOCK + 0x10, a).f32(BLOCK + 0x14, b);
                                w.u32(sim_objects::damage::scale::RANDOM, SEED_PTR).u32(SEED_PTR, 0x1234_5678);
                                w.u32(W::body(2) + 0x24c, u32::MAX).u32(W::body(2) + 0x12c, actor).u16(W::body(2) + 0x138, 0);
                                w.u32(W::body(1) + 0x134, 0x8000_0000);
                                // `d7ae0` (lifted on one side, Rust on the other): the
                                // table's count and element size, the victim's salt, and
                                // the `+13c` of the body the lookup answers.
                                w.u32(ARRAY + 0x38, 8).u32(ARRAY + 0x24, 12).u16(DATA_PTR + 12, 0xe200).u32(W::body(2) + 0x13c, 0xe001_0007);
                                w.u32(GAME_TYPE, game_type);
                                w.u32(sim_objects::damage::scale::WORLD, WORLD_AT).u32(WORLD_AT + 0xc14, 1);
                                w.u32(sim_objects::damage::scale::RELATION_TABLE + 4, u32::from(relation_table));
                                w.u32(sim_objects::damage::scale::DIFFICULTY_SET, SET - 0xc4);
                                let bit = i32::from(word as i16) * 16 + 1;
                                if set_bit && (0..16).contains(&i32::from(word as i16)) {
                                    w.u32(SET + (bit as u32 / 32) * 4, 1 << (bit % 32));
                                }
                                let regs = Regs { eax: REC, ecx: BLOCK, ebx: OBJECT, ..regs() };
                                let stubs = [
                                    Stub { xmm0: 0, ..Stub::new(LOOKUP, 1, 4, W::body(2)) },
                                    Stub::new(AI_MODIFIER, 1, 4, 0),
                                    Stub { xmm0: 0.5f32.to_bits(), ..Stub::new(RELATION, 0, 0, 0) },
                                    Stub { xmm0: 0.75f32.to_bits(), ..Stub::new(DIFFICULTY, 1, 4, 0) },
                                ];
                                let name = format!("d9b60 range {a}..{b} owner {owner:#x} actor {actor:#x} type {game_type} word {word:#x} set {set_bit} table {relation_table}");
                                if !run(&name, &w.0, regs, &[BYTE_AT], &stubs, &[(BYTE_AT, 4), (REC + 0x68, 1), (SEED_PTR, 4)], 0, &scale_fn, points::DAMAGE_SCALE.base) {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---- d82e0 ----

fn apply_fn(cx: Cx) -> EntryFuture {
    Box::pin(apply_entry(cx))
}

/// The links are asked for a marker no one answers (the arc cosine is the
/// unit tests'); the children are told in full.
#[test]
fn the_typed_section_pass_matches_the_lifted_one() {
    for with_info in [false, true] {
        for link in [false, true] {
            for count in [0u32, 1, 3] {
                for child in [false, true] {
                    for child_flags in [0u32, 1 << 26, (1 << 26) | 0x100] {
                        for child_byte in [0u8, 0x80] {
                            for mode in [0u8, 4] {
                                let mut w = W::default();
                                w.base([0, 0, 0]);
                                w.u32(REC, 1);
                                w.u32(W::def(5) + 0x38, if link { 9 } else { u32::MAX });
                                w.u32(W::def(9) + 0x68, count).u32(W::def(9) + 0x6c, LINKS);
                                for i in 0..3u32 {
                                    w.u32(LINKS + i * 0x1c, 100 + i).u16(LINKS + i * 0x1c + 0x0c, if i == 1 { 0xffff } else { 0 });
                                }
                                w.u32(INFO + 0xbc, 1).u32(INFO + 0xc0, SECTIONS).f32(SECTIONS + 8, 2.0);
                                if child {
                                    w.u32(W::body(1) + 0x10, CHILD);
                                    let cb = W::body(3);
                                    w.u32(cb + 4, child_flags).u8(cb + 0x10a, child_byte);
                                }
                                w.u8(MODEREC + 0x0c, mode);
                                if !with_info {
                                    w.u32(W::def(7) + 0x60, 0);
                                }
                                for i in 0..0x34u32 {
                                    w.u8(FRAME_AT + i, 0);
                                }
                                let stack = [REC, 0x1234, OBJECT, FRAME_AT];
                                let stubs = [
                                    Stub::new(MARKER, 3, 12, 0),
                                    Stub::new(UNIT_REPORT, 4, 16, 1),
                                    Stub::new(SPECIAL_REPORT, 1, 4, 2),
                                    Stub::new(APPLY_REPORT_AT, 1, 4, 3),
                                    Stub::new(DELETE_AT, 1, 4, 4),
                                ];
                                let name = format!("d82e0 info {with_info} link {link} count {count} child {child} flags {child_flags:#x} byte {child_byte:#x} mode {mode}");
                                if !run(&name, &w.0, regs(), &stack, &stubs, &[(REC, 0x90)], 0, &apply_fn, points::DAMAGE_SECTION_PASS.base) {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---- db210 ----

fn notice_fn(cx: Cx) -> EntryFuture {
    Box::pin(notice_entry(cx))
}

/// `d05c0`, `d7b80` and the team test are stubs both sides see as calls.
/// `d05c0` steps the object's children in the frame's iterator: it answers
/// the two units, writing each at the iterator's `+4`, then none (the
/// vehicle pass's nested calls, whose iterators lie lower, get none).
const FIRST_ITERATOR: u32 = STACK - NOTICE_FRAME + notice::local::ITERATOR;
static CHILDREN: [Answer; 3] = [
    Answer { eax: 1, effect: Some((FIRST_ITERATOR + 4, NEXT)) },
    Answer { eax: 1, effect: Some((FIRST_ITERATOR + 4, CHILD)) },
    Answer { eax: 0, effect: None },
];

#[test]
fn the_typed_notice_matches_the_lifted_one() {
    for rule in [0u32, 1, 8, 9] {
        for section in [0u16, 0xffff] {
            for count in [0u32, 1] {
                for key in [77u32, 78] {
                    for at in [1.0f32, 3.0] {
                        for team in [0u32, 1] {
                            for vehicle in [false, true] {
                                let mut w = W::default();
                                w.base([0, if vehicle { 1 } else { 0 }, 0]);
                                w.u32(REC, 1).u32(REC + 4, 0x11).f32(REC + 0x5c, 5.0).u32(REC + 0x18, u32::MAX).u32(REC + 0x0c, NEXT).u16(REC + 0x10, 3);
                                w.u32(W::def(1) + 0x14, rule).f32(W::def(1) + 0x48, 2.0).f32(W::def(1) + 0x4c, 4.0);
                                w.u32(W::def(5) + 0x1cc, TABLE).u32(TABLE + 4, 77);
                                w.u32(INFO + 0xd8, count).u32(INFO + 0xdc, ROWS);
                                w.u32(ROWS, key).f32(ROWS + 8, 2.0).f32(ROWS + 0x0c, 1.0).f32(ROWS + 0x10, 3.0);
                                // The object (slot 1) has the child (slot 2), which has one (slot 3).
                                w.u32(W::body(1) + 0x10, NEXT).u32(W::body(2) + 0x10, CHILD);
                                w.u16(W::body(2) + 0x1fc, section).f32(W::body(2) + 0x30, at);
                                w.u16(W::body(3) + 0x1fc, section).f32(W::body(3) + 0x30, at);
                                if vehicle {
                                    w.u32(W::def(6) + 0x38, 9).u32(W::def(9) + 0x60, 1).u32(W::def(9) + 0x64, INFO).u32(W::def(6) + 0x1cc, TABLE);
                                    w.u32(W::def(9) + 0x60, 1);
                                }
                                let stubs = [Stub::new(INSTANCE, 6, 24, 1), Stub::new(TEAM, 0, 0, team), Stub { script: &CHILDREN, ..Stub::new(CHILD_STEP, 0, 0, 0) }];
                                let name = format!("db210 rule {rule:#x} section {section:#x} count {count} key {key} at {at} team {team} vehicle {vehicle}");
                                if !run(&name, &w.0, regs(), &[REC, OBJECT], &stubs, &[(REC, 0x90)], 0, &notice_fn, points::DAMAGE_NOTICE.base) {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let _ = (STACK, EFFECTS, RELATIONS);
}
