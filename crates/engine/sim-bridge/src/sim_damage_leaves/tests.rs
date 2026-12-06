//! The typed damage leaves against the lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running). No callee is stubbed: the lifted `d5910` runs `d59f0`, `d58a0`,
//! `d5990` and `d5a70` itself, and the typed side runs the same tree in
//! Rust, so the whole tree is compared on `eax` and the bytes popped.
//!
//! Every case writes every word the typed side reads, since it faults on
//! the rest. Where retail leaves the caller's `eax` above its low byte the
//! case starts from a garbage `eax`.

use super::*;
use crate::lifted_diff::{Case, check};
use guest_layout::entry::{EntryFn, Regs};

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const DEF2: u32 = 0x0060_2c00;
const DESCS: u32 = 0x0060_3000;
const SECTION_BASE: u32 = 0x0060_4000;
const ELEMS: u32 = 0x0060_5000;
const RECORD: u32 = 0x0060_6000;
const BLOCK: u32 = 0x0060_8000;
const OBJECT: u32 = 0xe200_0001;
/// Tag 7 is the definition `DEF`, tag 9 its link `DEF2`, tag 0xa has no
/// entry.
const TAG: u32 = 0x4321_0007;
const LINK: u32 = 0x5555_0009;
const NONE: u32 = u32::MAX;
const JUNK: u32 = 0xdead_beef;

type Writes = Vec<(u32, Vec<u8>)>;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, le(v)));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

/// The arena, the tags, the 13 descriptors with `+c` word `word_c` each,
/// and the base global.
fn world(word_c: u16) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, BODY, TAG);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + 7 * 16 + 8, DEF);
    put(&mut w, TAGS + 9 * 16 + 8, DEF2);
    put(&mut w, TAGS + 0xa * 16 + 8, 0);
    for k in 0..13 {
        let d = DESCS + 0x20 * k;
        put(&mut w, DESCRIPTORS + 4 * k, d);
        put16(&mut w, d + 0xa, 0x10);
        put16(&mut w, d + 0xc, word_c);
        put16(&mut w, d + 0xe, 0x28);
    }
    put(&mut w, BASE, SECTION_BASE);
    w
}

fn run(name: &str, point: &points::Point, w: &Writes, regs: Regs, stack: &[u32], entry: &EntryFn) -> bool {
    let case = Case { point: point.base, writes: w, regs, stack, stubs: &[], watch: &[] };
    check(name, &case, entry)
}

fn e_info(cx: Cx) -> EntryFuture {
    Box::pin(info(cx))
}
fn e_block_element(cx: Cx) -> EntryFuture {
    Box::pin(block_element(cx))
}
fn e_section_entry(cx: Cx) -> EntryFuture {
    Box::pin(section_entry(cx))
}
fn e_kind_live(cx: Cx) -> EntryFuture {
    Box::pin(kind_live(cx))
}
fn e_class(cx: Cx) -> EntryFuture {
    Box::pin(section_class(cx))
}
fn e_ready(cx: Cx) -> EntryFuture {
    Box::pin(section_ready(cx))
}
fn e_check(cx: Cx) -> EntryFuture {
    Box::pin(section_check(cx))
}
fn e_any_set(cx: Cx) -> EntryFuture {
    Box::pin(any_set(cx))
}

#[test]
fn the_information_matches_the_lifted_one() {
    for link in [NONE, LINK] {
        for count in [0u32, 1, 3, u32::MAX] {
            let mut w = world(0x10);
            put(&mut w, DEF + 0x38, link);
            put(&mut w, DEF2 + 0x60, count);
            put(&mut w, DEF2 + 0x64, 0xabcd_0000);
            for ecx in [OBJECT, NONE] {
                let regs = Regs { ecx, eax: JUNK, ..Default::default() };
                if !run(&format!("d5b60 {link:#x} {count} {ecx:#x}"), &points::DAMAGE_INFO, &w, regs, &[], &e_info) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_block_element_matches_the_lifted_one() {
    for index in [0xffff_ffffu32, 0, 1, 2, 3, 0x7fff_ffff] {
        for offset in [0x20u16, 0xffff, 0, 0xfff0] {
            for second in [0x10u16, 0xffff] {
                for (count, size) in [(0u32, 8u16), (2, 8), (3, 0x28), (3, 0xfffc), (0x8000_0000, 8)] {
                    let mut w = world(0x10);
                    // Kind 5's descriptor.
                    let d = DESCS + 0x20 * 5;
                    put16(&mut w, d + 0xa, offset);
                    put16(&mut w, d + 0xc, second);
                    put16(&mut w, d + 0xe, size);
                    for at in [SECTION_BASE + 0x20, SECTION_BASE, SECTION_BASE.wrapping_sub(0x10)] {
                        put(&mut w, at, count);
                        put(&mut w, at + 4, ELEMS);
                    }
                    let regs = Regs { esi: index, edx: 5, eax: JUNK, ..Default::default() };
                    if !run(&format!("d5260 {index:#x} {offset:#x} {second:#x} {count:#x} {size:#x}"), &points::DAMAGE_BLOCK_ELEMENT, &w, regs, &[], &e_block_element) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_section_element_matches_the_lifted_one() {
    for index in [0xffffu16, 0xfffe, 0, 1, 2, 5] {
        for kind in [0xffu8, 0, 4, 12, 13] {
            for word_c in [0x10u16, 0xffff] {
                for count in [0u32, 2, 3] {
                    let mut w = world(word_c);
                    put16(&mut w, RECORD, index);
                    put8(&mut w, RECORD + 0x2e, kind);
                    put(&mut w, SECTION_BASE + 0x10, count);
                    put(&mut w, SECTION_BASE + 0x14, ELEMS);
                    let regs = Regs { eax: RECORD, ..Default::default() };
                    if !run(&format!("d58a0 {index:#x} {kind:#x} {word_c:#x} {count}"), &points::DAMAGE_SECTION_ENTRY, &w, regs, &[SECTION_BASE], &e_section_entry) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_kind_test_matches_the_lifted_one() {
    for kind in [0u32, 5, 6, 7, 9, 12, 13, 38, 0xff] {
        for tag in [TAG, 0x4321_000a] {
            for link in [NONE, LINK] {
                for count in [0u32, 1, u32::MAX] {
                    let mut w = world(0x10);
                    put(&mut w, DEF + 0x38, link);
                    put(&mut w, DEF2 + 0x60, count);
                    let regs = Regs { ecx: 0x1234_5600 | kind, edx: tag, eax: JUNK, ..Default::default() };
                    if !run(&format!("d5990 {kind} {tag:#x} {link:#x} {count}"), &points::DAMAGE_KIND_LIVE, &w, regs, &[], &e_kind_live) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn the_class_matches_the_lifted_one() {
    for b30 in [0u8, 1, 2, 3, 0xff] {
        for b2f in [0u8, 1, 2, 0xff] {
            for w2c in [0xffffu16, 5] {
                for kind in [0u8, 5, 6, 12, 38] {
                    let mut w = Writes::new();
                    put8(&mut w, RECORD + 0x30, b30);
                    put8(&mut w, RECORD + 0x2f, b2f);
                    put16(&mut w, RECORD + 0x2c, w2c);
                    put8(&mut w, RECORD + 0x2e, kind);
                    let regs = Regs { edx: RECORD, eax: JUNK, ..Default::default() };
                    if !run(&format!("d5a70 {b30} {b2f} {w2c:#x} {kind}"), &points::DAMAGE_SECTION_CLASS, &w, regs, &[], &e_class) {
                        return;
                    }
                }
            }
        }
    }
}

/// A record with the fields the ready test and the check read, over a
/// block of three elements whose tags are `element_tag`.
struct Record {
    flags: u8,
    word_2: u16,
    index: u16,
    kind: u8,
    element_tag: u32,
    b30: u8,
    b2f: u8,
    word_2c: u16,
    word_26: u16,
    global: u16,
}

impl Record {
    fn writes(&self) -> Writes {
        let mut w = world(0x10);
        put8(&mut w, RECORD + 4, self.flags);
        put16(&mut w, RECORD + 2, self.word_2);
        put16(&mut w, RECORD, self.index);
        put8(&mut w, RECORD + 0x2e, self.kind);
        put8(&mut w, RECORD + 0x30, self.b30);
        put8(&mut w, RECORD + 0x2f, self.b2f);
        put16(&mut w, RECORD + 0x2c, self.word_2c);
        put16(&mut w, RECORD + 0x26, self.word_26);
        put16(&mut w, GLOBAL, self.global);
        put(&mut w, SECTION_BASE + 0x10, 3);
        put(&mut w, SECTION_BASE + 0x14, ELEMS);
        for i in 0..3 {
            put(&mut w, ELEMS + 40 * i + 4, self.element_tag);
        }
        // Kind 6's chain: the tag's definition links to one with a block.
        put(&mut w, DEF + 0x38, LINK);
        put(&mut w, DEF2 + 0x60, 1);
        w
    }
}

#[test]
fn the_ready_test_matches_the_lifted_one() {
    for flags in [0u8, 1] {
        for word_2 in [0xffffu16, 3] {
            for index in [0u16, 0xffff, 5] {
                for kind in [4u8, 6, 0xff] {
                    for element_tag in [NONE, TAG] {
                        for (b30, b2f) in [(0u8, 0u8), (0, 1), (1, 0)] {
                            let r = Record { flags, word_2, index, kind, element_tag, b30, b2f, word_2c: 5, word_26: 0, global: 3 };
                            let regs = Regs { esi: RECORD, eax: JUNK, ..Default::default() };
                            let name = format!("d59f0 {flags} {word_2:#x} {index:#x} {kind:#x} {element_tag:#x} {b30} {b2f}");
                            if !run(&name, &points::DAMAGE_SECTION_READY, &r.writes(), regs, &[], &e_ready) {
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
fn the_check_matches_the_lifted_one() {
    for flag in [0u32, 1, 2] {
        for flags in [0u8, 1] {
            for b30 in [2u8, 0] {
                for word_26 in [0u16, 0x00ff, 0x0108] {
                    for word_2c in [0xffffu16, 7, 0x0107] {
                        for word_2 in [0xffffu16, 4] {
                            for global in [3u16, 0x0107] {
                                let r = Record { flags, word_2, index: 0, kind: 4, element_tag: TAG, b30, b2f: 0, word_2c, word_26, global };
                                let regs = Regs { eax: RECORD, ..Default::default() };
                                let name = format!("d5910 {flag} {flags} {b30} {word_26:#x} {word_2c:#x} {word_2:#x} {global:#x}");
                                if !run(&name, &points::DAMAGE_SECTION_CHECK, &r.writes(), regs, &[flag], &e_check) {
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

#[test]
fn the_any_set_test_matches_the_lifted_one() {
    for count in [0u32, 1, 3, u32::MAX] {
        for pattern in [[0u8, 0, 0], [0, 0, 1], [1, 0, 0], [0, 0xff, 0]] {
            let mut w = Writes::new();
            put(&mut w, BLOCK + 0x74, count);
            put(&mut w, BLOCK + 0x70, BLOCK + 0x100);
            for (i, byte) in pattern.iter().enumerate() {
                let element = 0x0060_9000 + 0x100 * i as u32;
                put(&mut w, BLOCK + 0x100 + 0x40 + 0x60 * i as u32, element);
                put8(&mut w, element + 0x40, *byte);
            }
            let regs = Regs { ecx: BLOCK, eax: JUNK, ..Default::default() };
            if !run(&format!("d74b0 {count} {pattern:?}"), &points::DAMAGE_ANY_SET, &w, regs, &[], &e_any_set) {
                return;
            }
        }
    }
}
