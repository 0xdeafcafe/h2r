//! The typed `d6c80` against the lifted body (`crate::lifted_diff`; needs
//! `H2_XBE`, else the test passes without running). The callees are stubs:
//! `bb050` answers a count and writes the list's first two words, `badc0`
//! one pointer, `d74e0`'s area test no hit (`d74e0` is lifted on one side
//! and Rust on the other), so the victim list, the table walk and the copy
//! are compared through the callouts' arguments and the frame.

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::Regs;
use sim_objects::damage::area_object::{AREA_MARK, AREA_TEST};

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const RECORD: u32 = 0x0060_3000;
const TABLE: u32 = 0x0060_4000;
const ELEMENTS: u32 = 0x0060_4400;
const BITS: u32 = 0x0060_4200;
const MODE_RECORD: u32 = 0x0060_5000;
const FOUND: u32 = 0x0060_5400;
/// Body of slot `n` at `BODIES + n * 0x400`.
const BODIES: u32 = 0x0061_0000;
/// Where the frame's list lies for the harness's stack: `push ebp`, `and
/// esp, -8`, `sub esp, 1b4`, three pushes, then `+c0`.
const STACK_LIST: u32 = ((STACK - 4) & !7) - LOCALS + LIST;
/// The skip argument.
const SKIP: u32 = 0xe200_0003;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn handle(slot: u32) -> u32 {
    0xe200_0000 | slot
}

fn float(v: f32) -> Vec<u8> {
    le(v.to_bits())
}

#[derive(Clone, Copy)]
struct World {
    defn: [f32; 4],
    flags: u32,
    /// The proximity slots' objects (slot numbers; 0 for no element) and
    /// which bits are live.
    slots: [u32; 4],
    live: u32,
    mode: u8,
    found_slot: u32,
}

fn world(w: &World) -> Vec<(u32, Vec<u8>)> {
    let mut out = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + (5 << 4) + 8, le(DEF)),
        (DEF + 0x04, float(w.defn[0])),
        (DEF + 0x58, float(w.defn[1])),
        (DEF + 0x68, float(w.defn[2])),
        (DEF + 0x64, float(w.defn[3])),
        (DEF + 0x0c, le(w.flags)),
        (RECORD, le(5)),
        (RECORD + 4, le(0)),
        (RECORD + 0x1c, float(1.0)),
        (RECORD + 0x24, float(0.5)),
        (RECORD + 0x28, float(0.25)),
        (RECORD + 0x2c, float(-2.0)),
        (RECORD + 0x84, le(0x1234_5678)),
        (PROXIMITY, le(TABLE)),
        (TABLE + 0x38, le(4)),
        (TABLE + 0x24, le(0x40)),
        (TABLE + 0x44, le(ELEMENTS)),
        (TABLE + 0x48, le(BITS)),
        (BITS, le(w.live)),
        (MODE, le(MODE_RECORD)),
        (MODE_RECORD + 0xc, vec![w.mode]),
        (FOUND + 0x13c, le(w.found_slot)),
    ];
    for (i, &slot) in w.slots.iter().enumerate() {
        let at = ELEMENTS + 0x40 * i as u32;
        out.push((at + 0x2c, le(if slot == 0 { u32::MAX } else { handle(slot) })));
    }
    // Slots 1 to 6: a body each; slot 6 is slot 5's parent, nothing else has one.
    for n in 1..7u32 {
        let body = BODIES + n * 0x400;
        out.push((DATA_PTR + 12 * n + 8, le(body)));
        out.push((body + 0x14, le(if n == 5 { handle(6) } else { u32::MAX })));
        let x = [1.0f32, 5.0, 6.0, 40.0, 7.0, 6.5][n as usize - 1];
        out.push((body + 0x30, float(x)));
        out.push((body + 0x34, float(0.0)));
        out.push((body + 0x38, float(0.5)));
        out.push((body + 0x3c, float(0.5)));
    }
    out
}

fn entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry(cx))
}

#[test]
fn the_typed_area_pass_matches_the_lifted_one() {
    let defs: [[f32; 4]; 4] = [[1.0, 2.0, 3.0, 3.0], [1.0, 2.0, 3.0, 12.0], [9.0, 2.0, 3.0, 12.0], [f32::NAN, 2.0, 3.0, 12.0]];
    for defn in defs {
        for flags in [0u32, 2, 0xffff_fffd] {
            for slots in [[0u32; 4], [1, 2, 4, 5], [4, 0, 5, 6], [2, 2, 2, 2]] {
                for live in [0u32, 0b1111, 0b1010] {
                    for mode in [0u8, 4] {
                        for found_slot in [u32::MAX, 7] {
                            for (count, words) in [(0u32, [0u32; 2]), (1, [handle(1), 0]), (2, [handle(2), SKIP]), (2, [SKIP, handle(4)])] {
                                let w = World { defn, flags, slots, live, mode, found_slot };
                                let writes = world(&w);
                                // `bb050`'s list: the frame's first two words.
                                let stubs = [
                                    Stub {
                                        effect: Some((STACK_LIST, words[0])),
                                        second: Some((STACK_LIST + 4, words[1])),
                                        ..Stub::new(QUERY, 7, 28, count)
                                    },
                                    Stub::new(LOOKUP, 1, 4, FOUND),
                                    // `d74e0` runs as Rust on the typed side and lifted on
                                    // the other; its area test answers no hit, so it asks
                                    // the mark and returns (its own tests are `sections`').
                                    Stub::new(AREA_TEST, 1, 4, 0),
                                    Stub::new(AREA_MARK, 2, 8, 0),
                                    Stub::new(AFTER, 1, 4, 0),
                                ];
                                let case = Case {
                                    point: points::DAMAGE_AREA_APPLY.base,
                                    writes: &writes,
                                    regs: Regs { eax: 0xdead_beef, ecx: 1, edx: 2, ebx: 3, esi: 4, edi: 5, ebp: 6, ..Default::default() },
                                    stack: &[RECORD, SKIP],
                                    stubs: &stubs,
                                    watch: &[(RECORD, 0x88), (STACK_LIST - 0x88 - 8, 0x88 + 8 + 0x100)],
                                };
                                let name = format!("d6c80 {defn:?} flags {flags:#x} slots {slots:?} live {live:#b} mode {mode} found {found_slot:#x} count {count}");
                                if !check(&name, &case, &entry_fn) {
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
