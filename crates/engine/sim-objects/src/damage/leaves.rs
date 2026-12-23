//! The damage group's section queries as typed functions (docs/engine/
//! lifted-to-rust-map.md, slice K; `sim_bridge::sim_damage_leaves` reads the
//! guest's memory and answers `eax`). Each is read at its address with
//! `h2 disasm`; none writes. They form one tree: [`check`] (`d5910`) asks
//! [`ready`] (`d59f0`), which asks [`section`] (`d58a0`, the section's
//! element), [`kind_live`] (`d5990`) and [`class`] (`d5a70`).
//!
//! Like the weapon leaves, each answers the full `eax` retail leaves:
//! `al` over the bytes the last instruction that wrote `eax` left.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d5b60` | `ecx` object or none | the damage information block, or 0 |
//! | `d5260` | `esi` index, `edx` kind | the kind's block element at the index, or 0 |
//! | `d58a0` | `eax` section record, stack: block base | the section's element in its kind's block, or 0 |
//! | `d5990` | `cl` kind, `edx` tag | `al` the kind counts for the tag |
//! | `d5a70` | `edx` section record | its class: 0, 1, 2, or none |
//! | `d59f0` | `esi` section record | 1 when the record is ready |
//! | `d5910` | `eax` section record, stack: flag | `al` the record passes |
//! | `d74b0` | `ecx` a block | `al` 1 when a listed record's byte `+40` is set |

use crate::weapon::leaves::with_low;

/// The "no object", "no word" handle.
pub const NONE: u32 = u32::MAX;
/// A word that names nothing.
const NO_WORD: u16 = 0xffff;
/// The highest object kind `d58a0` answers for (a creature).
const LAST_KIND: i8 = 12;
/// The kinds `d5990` counts as live without looking at the definition:
/// biped, vehicle, weapon, equipment, garbage, machine, control, crate and
/// creature.
const LIVE_KINDS: u32 = 0x199f;
/// The kind (scenery) `d5990` asks the definition about.
const LINKED_KIND: u32 = 1 << 6;
/// The kinds a record with a word `+2c` is classed 0 for: biped, vehicle,
/// weapon, equipment, garbage, crate and creature.
const UNCLASSED_KINDS: u32 = 0x181f;

/// The words of a kind's descriptor (`[0x468630 + kind * 4]`): the block's
/// offset from the base (`+a`), a second word that is none when the kind
/// has no block (`+c`) and the element's size (`+e`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub offset: u16,
    pub second: u16,
    pub size: i16,
}

/// A block's header: its element count (`+0`) and its data (`+4`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub count: i32,
    pub data: u32,
}

/// `d5b60 (object: ecx) -> eax`: the damage information of the object: its
/// definition's link (`+38`, none for no link) names a definition whose
/// block (`+60` count, `+64` data) is the information when it has an
/// element. `link` and `block` read the guest lazily, as retail does.
pub fn info(object: u32, link: impl FnOnce() -> u32, block: impl FnOnce(u32) -> Header) -> u32 {
    if object == NONE {
        return 0;
    }
    let link = link();
    if link == NONE {
        return 0;
    }
    let block = block(link);
    if block.count > 0 { block.data } else { 0 }
}

/// The element `index` of a block the descriptor places at `base +
/// offset`: its data plus `size * index`, or 0 for none, for an index
/// outside `0..count`, or when the descriptor's two words are none. The
/// shape `d5260` and `d58a0` share. `header` reads the block's header.
fn element(index: i32, d: Descriptor, base: u32, size: i32, header: impl FnOnce(u32) -> Header) -> u32 {
    if d.offset == NO_WORD || d.second == NO_WORD || index < 0 {
        return 0;
    }
    let block = header(base.wrapping_add(i32::from(d.offset as i16) as u32));
    if index > block.count.wrapping_sub(1) {
        return 0;
    }
    block.data.wrapping_add(size.wrapping_mul(index) as u32)
}

/// `d5260 (index: esi, kind: edx) -> eax`: [`element`] over the kind's
/// descriptor `d`, the base `[0x4e0350]`, and the element size the
/// descriptor holds. The descriptor's `+c` word is only tested against
/// none here.
pub fn block_element(index: i32, d: Descriptor, base: u32, header: impl FnOnce(u32) -> Header) -> u32 {
    element(index, d, base, i32::from(d.size), header)
}

/// The size of a section's element (`d58a0`'s `lea` of `index * 5 * 8`).
pub const SECTION_SIZE: i32 = 40;

/// `d58a0 (record: eax, base: stack 0) -> eax`. A record's word `+0` is
/// its index (none: 0), its signed byte `+2e` the kind, which must be 0 to
/// 12 for the table to answer. The block's offset is the descriptor's
/// `+c` word, from `base`; the element is 40 bytes. `descriptor` answers
/// the kind's `+c` word.
pub fn section(
    index_word: u16,
    kind: i8,
    descriptor: impl FnOnce(u32) -> u16,
    base: u32,
    header: impl FnOnce(u32) -> Header,
) -> u32 {
    if index_word == NO_WORD || !(0..=LAST_KIND).contains(&kind) {
        return 0;
    }
    let word = descriptor(kind as u32);
    // Retail tests the one word and uses it as the offset.
    let d = Descriptor { offset: word, second: word, size: SECTION_SIZE as i16 };
    element(i32::from(index_word as i16), d, base, SECTION_SIZE, header)
}

/// `d5990 (kind: cl, tag: edx) -> al`: 1 for the kinds in `0x199f`; for
/// kind 6, whether the definition the tag's definition links to (`+38`)
/// has a block (`+60` above zero); 0 otherwise. `chain` answers that
/// definition's address and count, or `None` for no definition or no link.
/// `eax_in` is what the caller held, which the low byte replaces, except
/// for the definition's address a chain answers.
pub fn kind_live(eax_in: u32, kind: u8, chain: impl FnOnce() -> Option<(u32, i32)>) -> u32 {
    let bit = 1u32 << (kind & 31);
    if bit & LIVE_KINDS != 0 {
        return with_low(eax_in, 1);
    }
    if bit & LINKED_KIND == 0 {
        return with_low(eax_in, 0);
    }
    match chain() {
        None => with_low(eax_in, 0),
        Some((definition, count)) => with_low(definition, (count > 0) as u8),
    }
}

/// `d5a70 (record: edx) -> eax`: the record's class, from its signed bytes
/// `+30` and `+2f`, its word `+2c` and its kind byte `+2e`: 0, 1, 2 or none.
pub const fn class(byte_30: i8, byte_2f: i8, word_2c: u16, kind: u8) -> u32 {
    match byte_30 {
        0 => match byte_2f {
            0 => 1,
            1 => {
                if word_2c == NO_WORD || (1u32 << (kind & 31)) & UNCLASSED_KINDS != 0 { 0 } else { 1 }
            }
            _ => NONE,
        },
        1 => 0,
        2 => 2,
        _ => NONE,
    }
}

/// `d59f0 (record: esi) -> eax` (exactly 0 or 1): the record is ready when
/// its flags (`+4`) bit 0 is clear and either its element's kind is live
/// (`live`, asked only when the word `+2` is none, else counted as live)
/// or its class is not 1 (a record with a word `+2` has no class test).
pub fn ready(flags: u8, word_2: u16, live: impl FnOnce() -> bool, class: impl FnOnce() -> u32) -> u32 {
    let unset = !flags & 1 != 0;
    let live = if word_2 != NO_WORD { true } else { live() };
    let other = if word_2 == NO_WORD { class() != 1 } else { true };
    u32::from(unset && (live || other))
}

/// The fields of a section record `d5910` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub byte_30: u8,
    pub word_26: u16,
    pub word_2c: u16,
    pub word_2: u16,
    /// `[0x4686c4]`: a word to compare `+2c` with, and its low byte a bit
    /// index into `+26`.
    pub global: u16,
}

/// `d5910 (record: eax, flag: stack 0) -> al`; `ret 4`. A record passes
/// when its flags (`flags`, byte `+4`) have bit 0 clear or the stack's
/// `flag` has bit 0 set, and then: for a record whose byte `+30` is 2,
/// bit `global` of its word `+26`; else when its word `+2c` is none or
/// is `global`, or its word `+2` is set, or it is ready (`ready`, `d59f0`).
/// `eax_in` is the record's address; `eax` holds what retail's last
/// instruction wrote.
pub fn check(
    eax_in: u32,
    flags: u8,
    flag: u8,
    section: impl FnOnce() -> Section,
    ready: impl FnOnce() -> u32,
) -> u32 {
    if !flags & 1 == 0 && flag & 1 == 0 {
        return with_low(eax_in, 0);
    }
    let s = section();
    if s.byte_30 == 2 {
        let bit = 1u32 << (s.global as u8 & 31);
        let word = u32::from(s.word_26);
        return with_low(word, (word & bit != 0) as u8);
    }
    // `mov ax, [esi + 2c]`: the word replaces the low half of `eax`.
    let high = (eax_in & 0xffff_0000) | u32::from(s.word_2c);
    if s.word_2 != NO_WORD {
        return with_low(high, 1);
    }
    let r = ready();
    let near = s.word_2c == NO_WORD || s.word_2c == s.global;
    if r as u8 != 0 || near { with_low(r, 1) } else { r }
}

/// `d74b0 (block: ecx) -> al`: 1 when, in the block's `count` (`+74`,
/// signed) records, one has its byte `+40` set. `eax_in` is the caller's.
pub fn any_set(eax_in: u32, count: i32, byte: impl Fn(i32) -> u8) -> u32 {
    with_low(eax_in, (0..count).any(|i| byte(i) != 0) as u8)
}

#[cfg(test)]
mod tests;
