//! The damage group's section queries as typed entries (docs/engine/
//! lifted-to-rust-map.md, slice K), over `sim_objects::damage::leaves`:
//! `d5b60`, `d5260`, `d58a0`, `d5990`, `d5a70`, `d59f0`, `d5910` and
//! `d74b0`. They call no guest code: `d5910` asks `d59f0`, which asks
//! `d58a0`, `d5990` and `d5a70`, as one tree of Rust, and each entry is
//! also what the lifted callers reach through the hook.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `d5b60` | `ecx` object | `eax` the damage information, or 0 |
//! | `d5260` | `esi` index, `edx` kind | `eax` the block element, or 0 |
//! | `d58a0` | `eax` record, stack: base | `eax` the section element, or 0 |
//! | `d5990` | `cl` kind, `edx` tag | `al` |
//! | `d5a70` | `edx` record | `eax` the class |
//! | `d59f0` | `esi` record | `eax` 0 or 1 |
//! | `d5910` | `eax` record, stack: flag | `al` |
//! | `d74b0` | `ecx` block | `al` |
//!
//! The tables are the game's: the kinds' descriptors at `[0x468630]`, the
//! block base `[0x4e0350]` and the word `[0x4686c4]`. The objects and tags
//! are read from the arena as in `sim_weapon_leaves`.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use guest_layout::Fault;
use hooks::Builder;
use sim_objects::damage::leaves::{self, Descriptor, Header, Section};

/// The label of the entries.
pub const LABEL: &str = "damage leaves: typed";

/// The kinds' descriptor pointers: 13 dwords.
const DESCRIPTORS: u32 = 0x0046_8630;
/// The section blocks' base.
const BASE: u32 = 0x004e_0350;
/// The word the records compare with, and whose low byte is a bit index.
const GLOBAL: u32 = 0x0046_86c4;

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 8] = [
    &points::DAMAGE_INFO,
    &points::DAMAGE_BLOCK_ELEMENT,
    &points::DAMAGE_SECTION_ENTRY,
    &points::DAMAGE_KIND_LIVE,
    &points::DAMAGE_SECTION_CLASS,
    &points::DAMAGE_SECTION_READY,
    &points::DAMAGE_SECTION_CHECK,
    &points::DAMAGE_ANY_SET,
];

fn read<T>(cx: &Cx, what: &str, f: impl FnOnce(&dyn GuestMemory) -> Result<T, Fault>) -> T {
    cx.read(f).unwrap_or_else(|e| panic!("damage leaves: {what}: {e:?}"))
}

/// The body of `object`: `[[objects] + 0x44] + (object & ffff) * 12 + 8`.
fn body(m: &dyn GuestMemory, object: u32) -> Result<u32, Fault> {
    let array = m.u32(points::OBJECTS.base)?;
    let data = m.u32(array.wrapping_add(DATA))?;
    m.u32(data.wrapping_add((object & 0xffff) * 12).wrapping_add(8))
}

/// The tag's definition: `[[tags] + (tag & ffff) * 16 + 8]`.
fn definition_of(m: &dyn GuestMemory, tag: u32) -> Result<u32, Fault> {
    let entries = m.u32(points::TAG_ENTRIES.base)?;
    m.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

fn header(cx: &Cx, what: &str, block: u32) -> Header {
    read(cx, what, |m| Ok(Header { count: m.u32(block)? as i32, data: m.u32(block.wrapping_add(4))? }))
}

fn descriptor_at(m: &dyn GuestMemory, kind: u32) -> Result<u32, Fault> {
    m.u32(DESCRIPTORS.wrapping_add(kind.wrapping_mul(4)))
}

/// `d58a0` over the record, with `base` as its stack argument.
pub(crate) fn section_of(cx: &Cx, what: &str, record: u32, base: u32) -> u32 {
    let (index, kind) = read(cx, what, |m| Ok((m.u16(record)?, m.u8(record.wrapping_add(0x2e))? as i8)));
    leaves::section(
        index,
        kind,
        |k| read(cx, what, |m| m.u16(descriptor_at(m, k)?.wrapping_add(0xc))),
        base,
        |block| header(cx, what, block),
    )
}

/// `d59f0` over the record.
pub(crate) fn ready_of(cx: &Cx, record: u32) -> u32 {
    let what = "d59f0";
    let (flags, word_2, kind) = read(cx, what, |m| {
        Ok((m.u8(record.wrapping_add(4))?, m.u16(record.wrapping_add(2))?, m.u8(record.wrapping_add(0x2e))?))
    });
    leaves::ready(
        flags,
        word_2,
        || {
            let base = read(cx, what, |m| m.u32(BASE));
            let element = section_of(cx, what, record, base);
            if element == 0 {
                return false;
            }
            let tag = read(cx, what, |m| m.u32(element.wrapping_add(4)));
            tag != leaves::NONE && kind_live_of(cx, what, 0, kind, tag) as u8 != 0
        },
        || class_of(cx, what, record),
    )
}

/// `d5990`'s chain: the tag's definition, its link, and the link's count.
pub(crate) fn kind_live_of(cx: &Cx, what: &str, eax_in: u32, kind: u8, tag: u32) -> u32 {
    leaves::kind_live(eax_in, kind, || {
        read(cx, what, |m| {
            let entries = m.u32(points::TAG_ENTRIES.base)?;
            let definition = m.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))?;
            if definition == 0 {
                return Ok(None);
            }
            let link = m.u32(definition.wrapping_add(0x38))?;
            if link == leaves::NONE {
                return Ok(None);
            }
            let linked = definition_of(m, link)?;
            Ok(Some((linked, m.u32(linked.wrapping_add(0x60))? as i32)))
        })
    })
}

/// `d5a70` over the record.
fn class_of(cx: &Cx, what: &str, record: u32) -> u32 {
    let (b30, b2f, w2c, kind) = read(cx, what, |m| {
        Ok((
            m.u8(record.wrapping_add(0x30))? as i8,
            m.u8(record.wrapping_add(0x2f))? as i8,
            m.u16(record.wrapping_add(0x2c))?,
            m.u8(record.wrapping_add(0x2e))?,
        ))
    });
    leaves::class(b30, b2f, w2c, kind)
}

/// `d5b60` over the object: the damage information, or 0. The typed damage
/// update (`sim_damage_update`) asks it as a function, not a guest call.
pub fn info_of(cx: &Cx, object: u32) -> u32 {
    leaves::info(
        object,
        || read(cx, "d5b60", |m| m.u32(definition_of(m, m.u32(body(m, object)?)?)?.wrapping_add(0x38))),
        |link| {
            read(cx, "d5b60", |m| {
                let d = definition_of(m, link)?;
                Ok(Header { count: m.u32(d.wrapping_add(0x60))? as i32, data: m.u32(d.wrapping_add(0x64))? })
            })
        },
    )
}

/// `d5b60 (object: ecx) -> eax`.
pub async fn info(cx: Cx) -> EntryResult {
    let object = cx.entry().ecx;
    Ok(Ret::new(info_of(&cx, object), 0))
}

/// `d5260 (index: esi, kind: edx) -> eax`.
pub async fn block_element(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let d = read(&cx, "d5260", |m| {
        let at = descriptor_at(m, e.edx)?;
        Ok(Descriptor { offset: m.u16(at.wrapping_add(0xa))?, second: m.u16(at.wrapping_add(0xc))?, size: m.u16(at.wrapping_add(0xe))? as i16 })
    });
    let eax = leaves::block_element(e.esi as i32, d, read(&cx, "d5260", |m| m.u32(BASE)), |block| header(&cx, "d5260", block));
    Ok(Ret::new(eax, 0))
}

/// `d58a0 (record: eax, base: stack 0) -> eax`; `ret 4`.
pub async fn section_entry(cx: Cx) -> EntryResult {
    let record = cx.entry().eax;
    let base = cx.arg(0)?;
    Ok(Ret::new(section_of(&cx, "d58a0", record, base), 4))
}

/// `d5990 (kind: cl, tag: edx) -> al`.
pub async fn kind_live(cx: Cx) -> EntryResult {
    let e = cx.entry();
    Ok(Ret::new(kind_live_of(&cx, "d5990", e.eax, e.ecx as u8, e.edx), 0))
}

/// `d5a70 (record: edx) -> eax`.
pub async fn section_class(cx: Cx) -> EntryResult {
    let record = cx.entry().edx;
    Ok(Ret::new(class_of(&cx, "d5a70", record), 0))
}

/// `d59f0 (record: esi) -> eax`.
pub async fn section_ready(cx: Cx) -> EntryResult {
    let record = cx.entry().esi;
    Ok(Ret::new(ready_of(&cx, record), 0))
}

/// `d5910 (record: eax, flag: stack 0) -> al`; `ret 4`.
pub async fn section_check(cx: Cx) -> EntryResult {
    let record = cx.entry().eax;
    let flag = cx.arg(0)? as u8;
    let flags = read(&cx, "d5910", |m| m.u8(record.wrapping_add(4)));
    let eax = leaves::check(
        record,
        flags,
        flag,
        || {
            read(&cx, "d5910", |m| {
                Ok(Section {
                    byte_30: m.u8(record.wrapping_add(0x30))?,
                    word_26: m.u16(record.wrapping_add(0x26))?,
                    word_2c: m.u16(record.wrapping_add(0x2c))?,
                    word_2: m.u16(record.wrapping_add(2))?,
                    global: m.u16(GLOBAL)?,
                })
            })
        },
        || ready_of(&cx, record),
    );
    Ok(Ret::new(eax, 4))
}

/// `d74b0 (block: ecx) -> al`.
pub async fn any_set(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (count, array) = read(&cx, "d74b0", |m| Ok((m.u32(e.ecx.wrapping_add(0x74))? as i32, m.u32(e.ecx.wrapping_add(0x70))?)));
    let eax = leaves::any_set(e.eax, count, |i| {
        read(&cx, "d74b0", |m| {
            let element = array.wrapping_add(0x40).wrapping_add((i as u32).wrapping_mul(0x60));
            m.u8(m.u32(element)?.wrapping_add(0x40))
        })
    });
    Ok(Ret::new(eax, 0))
}

macro_rules! boxed {
    ($f:path) => {
        |cx: Cx| -> EntryFuture { Box::pin($f(cx)) }
    };
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::DAMAGE_INFO, LABEL, boxed!(info)).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_BLOCK_ELEMENT, LABEL, boxed!(block_element)).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_ENTRY, LABEL, boxed!(section_entry)).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_KIND_LIVE, LABEL, boxed!(kind_live)).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_CLASS, LABEL, boxed!(section_class)).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_READY, LABEL, boxed!(section_ready)).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_SECTION_CHECK, LABEL, boxed!(section_check)).replaces_guest();
    b.raw().implement_async(&points::DAMAGE_ANY_SET, LABEL, boxed!(any_set)).replaces_guest();
}

#[cfg(test)]
mod tests;
