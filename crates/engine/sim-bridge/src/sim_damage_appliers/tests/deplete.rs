//! The typed `d6800` against the lifted body (`crate::lifted_diff`; needs
//! `H2_XBE`). The callees are stubs; `d0690` answers no entry, so the
//! iterator's loop body is the kernel tests'. `d6a70` is the Rust step on the
//! typed side and the lifted one on the other.

use super::*;
use crate::lifted_diff::STACK;

fn deplete_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(deplete_entry(cx))
}

const MODE_RECORD: u32 = 0x0060_5000;
/// Slots 2 to 4 (two children and the parent) at `TREE + n * 0x400`.
const TREE: u32 = 0x0061_0000;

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
    w
}

#[test]
fn the_typed_depletion_matches_the_lifted_one() {
    let stubs = [
        Stub::new(0x000b_8b70, 0, 0, 0x0b8b),
        Stub::new(0x000b_58c0, 2, 8, 0x58c0),
        // `dae60` writes the record's words `dbc80` reads and the flag byte
        // `b8540` tests, at the frame's record (`STACK - 0x34`).
        Stub {
            effect: Some((STACK - 0x34 + 0x2c, 5)),
            second: Some((STACK - 0x34 + 0x30, 4)),
            ..Stub::new(SECTION_EFFECT, 5, 20, 0x2222)
        },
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
                watch: &[(BODY + 0xd0, 0x40), (TREE + 4 * 0x400 + 0x100, 0x20), (STACK - 0x34, 0x34)],
            };
            let name = format!("d6800 {what} notify {notify:#x} record {record:#x}");
            if !check(&name, &case, &deplete_entry_fn) {
                return;
            }
        }
    }
}
