//! The typed `d6800` against the lifted body (`crate::lifted_diff`; needs
//! `H2_XBE`). The callees are stubs; `d0690` answers no entry, so the
//! iterator's loop body is the kernel tests'. `d6a70`, `dae60` and `da110` are the
//! Rust kernels on the typed side and the lifted bodies on the other.

use super::*;
use crate::lifted_diff::STACK;

fn deplete_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(deplete_entry(cx))
}

const MODE_RECORD: u32 = 0x0060_5000;
/// Slots 2 to 4 (two children and the parent) at `TREE + n * 0x400`.
const TREE: u32 = 0x0061_0000;
/// The sections' one state (`0x50` bytes) and the information's regions
/// (`0x14` bytes apiece, the key at `+4`).
const STATES: u32 = 0x0060_3800;
const REGIONS_AT: u32 = 0x0060_3900;
const REGION_KEY: u32 = 0x0bad_0001;

/// The world: slot 1 the object (flags, type byte, attach word, first
/// child, parent), slots 2 and 3 its children, slot 4 the parent.
#[derive(Clone, Copy)]
struct Deplete {
    mode: u8,
    flags: u16,
    kind: u8,
    attach: u32,
    child: bool,
    child_kind: u8,
    child_word: u16,
    parent: bool,
    parent_flags: u16,
    parent_kind: u8,
    with_info: bool,
    section_flags: &'static [u8],
}

fn deplete_world(d: &Deplete) -> Vec<(u32, Vec<u8>)> {
    let mut w = destroyed_world(d.kind, d.section_flags, d.section_flags.len() as i32, d.with_info);
    w.push((BODY + 0x10a, d.flags.to_le_bytes().to_vec()));
    w.push((BODY + 0xd4, le(d.attach)));
    w.push((BODY + 0x10, le(if d.child { 0xe200_0002 } else { u32::MAX })));
    w.push((BODY + 0x14, le(if d.parent { 0xe200_0004 } else { u32::MAX })));
    w.push((MODE, le(MODE_RECORD)));
    w.push((MODE_RECORD + 0xc, vec![d.mode]));
    for n in 2..5u32 {
        let at = TREE + n * 0x400;
        w.push((DATA_PTR + 12 * n + 8, le(at)));
        let next = if n == 2 { 0xe200_0003 } else { u32::MAX };
        w.push((at + 0x0c, le(next)));
        w.push((at + 0x10, le(u32::MAX)));
        w.push((at + 0xaa, vec![if n == 4 { d.parent_kind } else { d.child_kind }]));
        w.push((at + 0x1fc, d.child_word.to_le_bytes().to_vec()));
        if n == 4 {
            w.push((at + 0x10a, d.parent_flags.to_le_bytes().to_vec()));
        }
    }
    // `dae60` and the `da110` it runs: each section has one state, at
    // threshold 0 with no draw, side or delay, whose kill flag (`0x80`)
    // sets the record's bit 2 (outside mode 4; `b9d20` and `b8b70` in it)
    // and whose region key, the information's first region (case 1),
    // sets bit 0 of its low mask at `+2c`. No region state, effect,
    // spawn, seats or end; the object's header type byte is a biped's.
    for i in 0..d.section_flags.len() as u32 {
        w.push((SECTIONS_AT + 0x38 * i + 0x0c, le(1)));
        w.push((SECTIONS_AT + 0x38 * i + 0x10, le(STATES)));
    }
    let mut state = vec![0u8; 0x50];
    state[2..4].copy_from_slice(&1u16.to_le_bytes());
    state[4..8].copy_from_slice(&le(0x80));
    state[0x10..0x14].copy_from_slice(&le(u32::MAX));
    state[0x18..0x1c].copy_from_slice(&le(u32::MAX));
    state[0x20..0x24].copy_from_slice(&le(u32::MAX));
    state[0x3c..0x40].copy_from_slice(&le(REGION_KEY));
    w.push((STATES, state));
    w.push((INFO + 0xe0, le(1)));
    w.push((INFO + 0xe4, le(REGIONS_AT)));
    w.push((REGIONS_AT, vec![0; 0x14]));
    w.push((REGIONS_AT + 4, le(REGION_KEY)));
    w.push((DATA_PTR + 12 + 3, vec![0]));
    w
}

#[test]
fn the_typed_depletion_matches_the_lifted_one() {
    let stubs = [
        Stub::new(0x000b_8b70, 0, 0, 0x0b8b),
        Stub::new(0x000b_58c0, 2, 8, 0x58c0),
        // `da110`'s notice and root flag (under `dae60`, which with `da110`
        // writes the record's words `dbc80` reads and the flag byte `b8540`
        // tests, at the frame's record `STACK - 0x34`).
        Stub::new(sim_objects::damage::section::STATE_NOTICE, 3, 0xc, 0xa836),
        Stub::new(sim_objects::damage::section::ROOT_FLAG, 0, 0, 0x9d00),
        Stub::new(0x000d_bfb0, 3, 12, 0xbf),
        Stub::new(0x000d_0620, 0, 0, 0x0620),
        Stub::new(0x000d_0690, 0, 0, 0),
        Stub::new(0x000b_7360, 0, 0, 0x7360),
        Stub::new(0x000d_bc80, 3, 12, 0xbc80),
        Stub::new(FINISH, 1, 4, 0x5555_6666),
        Stub::new(RECHARGE_EFFECT, 4, 16, 0x1111),
        Stub::new(SHIELD_EFFECT, 4, 16, 0x2222_3333),
    ];
    let base = Deplete {
        mode: 0,
        flags: 0,
        kind: 1,
        attach: u32::MAX,
        child: true,
        child_kind: 0,
        child_word: 5,
        parent: false,
        parent_flags: 0,
        parent_kind: 1,
        with_info: true,
        section_flags: &[2, 0, 3],
    };
    let variants = [
        ("plain", base),
        ("already depleted", Deplete { flags: 4, ..base }),
        ("mode 4", Deplete { mode: 4, parent: true, parent_flags: 0x1000, ..base }),
        ("attach word", Deplete { attach: 0x0102, ..base }),
        ("no info", Deplete { with_info: false, ..base }),
        ("not a unit", Deplete { kind: 0, ..base }),
        ("unset child word", Deplete { child_word: 0xffff, ..base }),
        ("child kind 1", Deplete { child_kind: 1, ..base }),
        ("no child", Deplete { child: false, ..base }),
        ("parent", Deplete { parent: true, parent_flags: 0x1000, ..base }),
        ("parent bit 12 clear", Deplete { parent: true, parent_flags: 0x0fff, ..base }),
        ("parent kind 2", Deplete { parent: true, parent_flags: 0x1000, parent_kind: 2, ..base }),
        ("parent kind 33", Deplete { parent: true, parent_flags: 0x1000, parent_kind: 33, ..base }),
        ("no sections", Deplete { section_flags: &[], ..base }),
    ];
    for (what, d) in &variants {
        let w = deplete_world(d);
        for (notify, record) in [(0u32, 0u32), (1, 0), (1, 1), (0x100, 0x100), (0xffff_ff01, 0x1234_5601)] {
            let case = Case {
                point: points::DAMAGE_DEPLETE.base,
                writes: &w,
                regs: Regs { eax: 0xdead_beef, ecx: 0x1234, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() },
                stack: &[OBJECT, 0x77_0000, notify, record],
                stubs: &stubs,
                watch: &[(BODY, 8), (BODY + 0xd0, 0x40), (BODY + RECORDS, 0x20), (TREE + 4 * 0x400 + 0x100, 0x20), (STACK - 0x34, 0x34)],
            };
            let name = format!("d6800 {what} notify {notify:#x} record {record:#x}");
            if !check(&name, &case, &deplete_entry_fn) {
                return;
            }
        }
    }
}
