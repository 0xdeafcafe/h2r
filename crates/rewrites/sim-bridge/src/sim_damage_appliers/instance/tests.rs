//! The typed `d7b80` against the lifted body on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else the tests pass without
//! running). The callees are stubs both sides see as calls; the damage
//! information is the Rust leaf on the typed side and the lifted `d5b60`
//! on the other, over one set of tags. `eax` is not compared: retail leaves
//! the last callee's in it and the callers ignore it. The stubs write the
//! frame's floats and flags and the byte `d9b60` sets, to take the paths
//! that read them.

use super::*;
use crate::lifted_diff::{STACK, Case, Stub, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY1: u32 = 0x0060_1000;
const BODY2: u32 = 0x0060_1400;
const TAGS: u32 = 0x0060_2000;
const DEF_BODY: u32 = 0x0060_2800;
const DEF_LINK: u32 = 0x0060_2c00;
const DEF_REC: u32 = 0x0060_3000;
const INFO: u32 = 0x0060_3400;
const SECTIONS: u32 = 0x0060_3800;
const PARTS: u32 = 0x0060_3a00;
const RECORDS: u32 = 0x0060_3c00;
const REC: u32 = 0x0060_4000;
const MODEREC: u32 = 0x0060_4400;
const OBJECT: u32 = 0xe200_0001;
const PARENT: u32 = 0xe200_0002;

/// Retail's locals: `ESP - 0x104` of the entry, as the harness runs it.
const LOCALS: u32 = STACK - INSTANCE_FRAME;
const FRAME_AT: u32 = LOCALS + FRAME;
const REPORT_AT: u32 = LOCALS + REPORT;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn block(len: usize, fields: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut b = vec![0u8; len];
    for (at, bytes) in fields {
        b[*at..*at + bytes.len()].copy_from_slice(bytes);
    }
    b
}

/// What one case varies in the world.
#[derive(Clone, Copy)]
struct W {
    rflags: u32,
    parent: bool,
    info: bool,
    kind: u8,
    body_flags: u16,
    shield: f32,
    f58: f32,
    byte68: u8,
    mode: u8,
    w7e: u16,
    w10: u16,
    damage_word: u16,
    damage_flags: u32,
    info_flags: u32,
    section_flags: u32,
    b4: u32,
    marker_owner: u32,
    fec: f32,
}

impl Default for W {
    fn default() -> Self {
        W {
            rflags: 1,
            parent: false,
            info: true,
            kind: 1,
            body_flags: 0,
            shield: 1.0,
            f58: 0.0,
            byte68: 1,
            mode: 0,
            w7e: 0xffff,
            w10: 0xffff,
            damage_word: 0,
            damage_flags: 0,
            info_flags: 0,
            section_flags: 0,
            b4: u32::MAX,
            marker_owner: u32::MAX,
            fec: 0.5,
        }
    }
}

fn world(w: &W) -> Vec<(u32, Vec<u8>)> {
    let body = |parent: u32| {
        block(
            0x200,
            &[
                (0x00, le(5)),
                (0x14, le(parent)),
                (0xaa, vec![w.kind]),
                (0xb4, le(w.b4)),
                (0xe8, le(w.shield.to_bits())),
                (0xec, le(w.fec.to_bits())),
                (0xf0, le(0.5f32.to_bits())),
                (0x10a, w.body_flags.to_le_bytes().to_vec()),
                (0x138, 0x1234u16.to_le_bytes().to_vec()),
                (0x13c, le(w.marker_owner)),
            ],
        )
    };
    let header = |b: u32| block(12, &[(3, vec![w.kind]), (8, le(b))]);
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12, header(BODY1)),
        (DATA_PTR + 24, header(BODY2)),
        (BODY1, body(if w.parent { PARENT } else { u32::MAX })),
        (BODY2, body(u32::MAX)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + (5 << 4) + 8, le(DEF_BODY)),
        (TAGS + (6 << 4) + 8, le(DEF_LINK)),
        (TAGS + (1 << 4) + 8, le(DEF_REC)),
        (DEF_BODY, block(0x100, &[(0x38, le(6))])),
        (DEF_LINK, block(0x100, &[(0x60, le(u32::from(w.info))), (0x64, le(INFO)), (0x5c, le(RECORDS))])),
        (DEF_REC, block(0x100, &[(0x10, w.damage_word.to_le_bytes().to_vec()), (0x14, le(w.damage_flags))])),
        (
            INFO,
            block(
                0x100,
                &[
                    (0x00, le(w.info_flags)),
                    (0x08, 0x0001u16.to_le_bytes().to_vec()),
                    (0xbc, le(2)),
                    (0xc0, le(SECTIONS)),
                    (0xc4, le(2)),
                    (0xc8, le(PARTS)),
                    (0xcc, 0x1111u16.to_le_bytes().to_vec()),
                    (0xce, 0x2222u16.to_le_bytes().to_vec()),
                ],
            ),
        ),
        (SECTIONS, block(0x100, &[(0x04, le(w.section_flags)), (0x38 + 4, le(w.section_flags ^ 0x100))])),
        (PARTS, block(0x40, &[(0x00, 0x0abcu16.to_le_bytes().to_vec()), (0x10, 0x0defu16.to_le_bytes().to_vec())])),
        (
            RECORDS,
            block(
                0x100,
                &[(0x06, 0u16.to_le_bytes().to_vec()), (0x10, 0x3333u16.to_le_bytes().to_vec()), (20 + 6, 1u16.to_le_bytes().to_vec()), (20 + 0x10, 0x4444u16.to_le_bytes().to_vec())],
            ),
        ),
        (
            REC,
            block(
                0x100,
                &[
                    (0x00, le(1)),
                    (0x04, le(w.rflags)),
                    (0x08, le(0xe300_0004)),
                    (0x0c, le(0x0ddd)),
                    (0x10, w.w10.to_le_bytes().to_vec()),
                    (0x58, le(w.f58.to_bits())),
                    (0x68, vec![w.byte68]),
                    (0x7e, w.w7e.to_le_bytes().to_vec()),
                ],
            ),
        ),
        (MODE, le(MODEREC)),
        (MODEREC, block(0x10, &[(0x0c, vec![w.mode])])),
    ]
}

/// What the callees answer and write.
#[derive(Clone, Copy)]
struct S {
    scale: f32,
    byte: bool,
    team: u32,
    contact: u32,
    weight: f32,
    out: [f32; 3],
    flags: u32,
}

impl Default for S {
    fn default() -> Self {
        S { scale: 1.0, byte: false, team: 1, contact: 0, weight: 0.5, out: [0.0; 3], flags: 0 }
    }
}

fn stubs(s: &S) -> Vec<Stub> {
    let frame = |at: u32| FRAME_AT + at;
    vec![
        Stub { xmm0: s.scale.to_bits(), effect: s.byte.then_some((LOCALS + BYTE, 1)), ..Stub::new(SCALE, 1, 4, 0x1111) },
        Stub::new(END_MARKER, 2, 8, 0x2222),
        Stub::new(TEAM_TEST, 0, 0, s.team),
        Stub::new(CONTACT_TEST, 2, 8, s.contact),
        Stub { xmm0: s.weight.to_bits(), ..Stub::new(CHAIN_WEIGHT, 0, 0, 0x3333) },
        Stub::new(SHIELD_DEPLETED, 0, 0, 0x4444),
        Stub::new(DEPLETE, 4, 16, 0x5555),
        Stub::new(SHIELD_DAMAGE, 4, 16, 0x6666),
        Stub::new(NOTICE, 2, 8, 0x7777),
        Stub {
            effect: Some((frame(instance::frame::OUT_A), s.out[0].to_bits())),
            second: Some((frame(instance::frame::OUT_B), s.out[1].to_bits())),
            ..Stub::new(APPLY, 4, 16, 0x8888)
        },
        Stub { effect: Some((frame(instance::frame::FLAGS), s.flags)), second: Some((frame(instance::frame::OUT_C), s.out[2].to_bits())), ..Stub::new(BODY_DAMAGE, 3, 12, 0x9999) },
        Stub::new(PARENT_NOTICE, 0, 0, 0xaaaa),
        Stub::new(RECORD_EFFECT, 3, 12, 0xbbbb),
        Stub { effect: Some((REPORT_AT + 4, 0xff)), ..Stub::new(BUILD_REPORT, 1, 4, 0xcccc) },
        Stub::new(APPLY_REPORT, 1, 4, 0xdddd),
        Stub::new(FINISH, 1, 4, 0xeeee),
    ]
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry_guest(cx))
}

fn run(name: &str, w: &W, s: &S, stack: [u32; 6]) -> bool {
    let writes = world(w);
    let stubs = stubs(s);
    let case = Case {
        point: points::DAMAGE_INSTANCE.base,
        writes: &writes,
        regs: Regs { eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
        stack: &stack,
        stubs: &stubs,
        watch: &[(REC, 0x90), (BODY1 + 0xb0, 0x70), (BODY2 + 0xb0, 0x70), (FRAME_AT, FRAME_BYTES as u32), (REPORT_AT + 4, 4)],
    };
    check_masked(name, &case, &entry_fn, 0)
}

const ARGS: [u32; 6] = [REC, OBJECT, 0, 0, 0xffff, 0];

#[test]
fn the_typed_instance_matches_the_lifted_one_across_flags_chains_and_kinds() {
    for rflags in [0u32, 1, 4, 0x100, 0x1100, 0x200, 0xa5, 0x24, 0x20] {
        for parent in [false, true] {
            for info in [false, true] {
                for kind in [0u8, 1, 2] {
                    for mode in [0u8, 4] {
                        let w = W { rflags, parent, info, kind, mode, ..W::default() };
                        let name = format!("d7b80 flags {rflags:#x} parent {parent} info {info} kind {kind} mode {mode}");
                        if !run(&name, &w, &S::default(), ARGS) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_instance_matches_the_lifted_one_across_scales_and_teams() {
    for scale in [1.0f32, 0.0, f32::NAN, 0.5, -1.0] {
        for byte68 in [0u8, 1] {
            for f58 in [0.0f32, 0.25] {
                for w10 in [0xffffu16, 7] {
                    for team in [0u32, 1] {
                        for rflags in [5u32, 0x100, 0x85] {
                            let w = W { rflags, byte68, f58, w10, ..W::default() };
                            let s = S { scale, team, byte: team == 0, ..S::default() };
                            let name = format!("d7b80 scale {scale} b68 {byte68} f58 {f58} w10 {w10:#x} team {team} flags {rflags:#x}");
                            if !run(&name, &w, &s, ARGS) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_instance_matches_the_lifted_one_for_the_contact_and_the_depletion() {
    for damage_word in [2u16, 0] {
        for contact in [0u32, 1] {
            for team in [0u32, 1] {
                for body_flags in [0u16, 0x80, 0x4, 0x4000] {
                    for kind in [0u8, 1] {
                        let w = W { rflags: 0x4, damage_word, body_flags, kind, w10: 3, ..W::default() };
                        let s = S { contact, team, ..S::default() };
                        let name = format!("d7b80 damage word {damage_word} contact {contact} team {team} body flags {body_flags:#x} kind {kind}");
                        if !run(&name, &w, &s, ARGS) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_instance_matches_the_lifted_one_for_the_applys_leavings() {
    for out in [[0.0f32; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [2.0, 1.0, 0.5], [0.5, 1.0, 2.0], [f32::NAN, 0.0, 0.0]] {
        for fec in [-1.0f32, 0.5, 2.0, f32::NAN] {
            for flags in [0u32, 4, 0x20, 0x200] {
                for parent in [false, true] {
                    for b4 in [u32::MAX, 0] {
                        let w = W { fec, parent, b4, rflags: 0x101, ..W::default() };
                        let s = S { out, flags, ..S::default() };
                        let name = format!("d7b80 out {out:?} fec {fec} flags {flags:#x} parent {parent} b4 {b4:#x}");
                        if !run(&name, &w, &s, ARGS) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_instance_matches_the_lifted_one_for_the_stack_words() {
    for node in [0u32, 1, 0xffff, 5, 0x8000, 0x1_0001] {
        for part in [0u32, 0xfffe, 3] {
            for marker in [0xffffu32, 0, 1, 0xffff_0001] {
                for extra in [0u32, 0x1234_5678] {
                    for section_flags in [0u32, 0x100] {
                        let w = W { section_flags, rflags: 0x100, ..W::default() };
                        let name = format!("d7b80 node {node:#x} part {part:#x} marker {marker:#x} extra {extra:#x} section {section_flags:#x}");
                        if !run(&name, &w, &S::default(), [REC, OBJECT, node, part, marker, extra]) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_typed_instance_matches_the_lifted_one_for_a_pending_marker_and_the_records_words() {
    for w7e in [0xffffu16, 0x0123] {
        for marker_owner in [u32::MAX, 0xe400_0001] {
            for kind in [0u8, 1, 2] {
                for scale in [0.0f32, 1.0] {
                    for fec in [0.5f32, 0.0] {
                        let w = W { w7e, marker_owner, kind, rflags: 0x100, fec, ..W::default() };
                        let s = S { scale, ..S::default() };
                        let name = format!("d7b80 pending {w7e:#x} owner {marker_owner:#x} kind {kind} scale {scale}");
                        if !run(&name, &w, &s, ARGS) {
                            return;
                        }
                    }
                }
            }
        }
    }
}
