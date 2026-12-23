//! Clip resolution in the animation graph: the element of a packed clip
//! `0x1daea0`, a slot's parent graph `0x1dafc0`, the alias step `0x1dd5d0`,
//! the weighted variant draw `0x1dd630` and the manager's remap `0x1cb3b0`.
//!
//! A packed clip is `(element << 16) | slot`; `0xffff` in a half names
//! nothing. The graph `G` is a tag's data: `+0x30` the element array (`0x6c`
//! bytes each), `+0x4c` the slot count and `+0x50` the slots (`0x20` bytes,
//! `+4` the parent graph's tag id). An element has `+0x1c` a weight, `+0x30`
//! its alias element and `+0x32` the next variant. Read from `h2 disasm`:
//!
//! | Function | Entry | Does |
//! |---|---|---|
//! | [`element_of`] | `1daea0(edx G; clip)`, `ret 4` | the element of `clip` in `G`, or in the slot's parent graph; the preload [`PRELOAD`] on a found element |
//! | [`parent_graph`] | `1dafc0(edx G, ecx slot)` | the slot's parent graph, 0 when none |
//! | [`alias_clip`] | `1dd5d0(ebx G, edi out; clip)`, `ret 4` | the element half replaced by the element's alias when it has one |
//! | [`choose_variant`] | `1dd630(G, out, clip, random_stream)`, `ret 0x10` | walks the variants of the aliased element, a draw of the stream against each weight |
//! | [`remap_clip`] | `1cb3b0(edi manager, esi out; clip)`, `ret 4` | `choose_variant` over the manager's graph, the stream `[manager+0x6c] >> 1 & 1` |
//!
//! The one guest call under them is the preload `1dd9d0(edx G; clip)`; it
//! is a declared callee of the rows that use these.

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::TAG_ENTRIES;
use guest_layout::tags::entry_layout;
use sim_tags::generated::layout::{Jmad, JmadAnimations as Clip, JmadInheritance};
use sim_core::det::comiss;

use crate::light_constants::{Error, X87};
use crate::players_phases::Host;

/// `1daea0`: the element of a packed clip.
pub const RESOLVE_ELEMENT: u32 = 0x001d_aea0;
/// `1dd9d0(edx G; clip)`, `ret 4`: the element's preload.
pub const PRELOAD: u32 = 0x001d_d9d0;
/// `1cb3b0`: the manager's clip remap.
pub const REMAP_CLIP: u32 = 0x001c_b3b0;
/// `1dd630`: the variant draw.
pub const CHOOSE_VARIANT: u32 = 0x001d_d630;

const NONE16: u16 = 0xffff;
const ONE: u32 = 0x0045_dbc0;
const DRAW_SCALE: u32 = 0x0045_dc50;
/// The random streams' pointer; the stream is `[ptr]` or `[ptr + 4]`.
const RANDOM: u32 = 0x004e_7408;
const CW: u16 = 0x027f;

fn fp<T>(what: &str, r: Result<T, Error>) -> T {
    r.unwrap_or_else(|e| panic!("graph clips: {what}: {e:?}"))
}

/// `1dafc0`: the parent graph of slot `slot` of `graph`, 0 for a slot past
/// the count or one with no parent.
pub fn parent_graph(m: &dyn GuestMemory, graph: u32, slot: i32) -> Result<u32, MemFault> {
    let graph = Jmad::at(graph);
    let count = m.i32(graph.addr_of(Jmad::INHERITANCE_COUNT))?;
    inherited_graph(|a| m.u32(a), graph, slot, count)
}

/// Shared with the register-level preload. It clears EAX after reading the
/// count, before it dereferences the slot. The comparison is signed.
pub(crate) fn inherited_graph<E>(
    read: impl Fn(u32) -> Result<u32, E>,
    graph: Jmad,
    slot: i32,
    count: i32,
) -> Result<u32, E> {
    let Some(parent) = inherited_tag(&read, graph, slot, count)? else {
        return Ok(0);
    };
    read(entry_layout::data_field(read(TAG_ENTRIES.base)?, parent))
}

/// Channel advance keeps its original tag table. Other callers reload
/// the table after resolving the parent, and only for a valid datum.
pub(crate) fn inherited_tag<E>(
    read: impl Fn(u32) -> Result<u32, E>,
    graph: Jmad,
    slot: i32,
    count: i32,
) -> Result<Option<u32>, E> {
    if slot >= count {
        return Ok(None);
    }
    let slots = read(graph.addr_of(Jmad::INHERITANCE))?;
    let row = slots.wrapping_add((slot as u32).wrapping_mul(JmadInheritance::SIZE));
    let parent = read(JmadInheritance::GRAPH.at(row))?;
    Ok((parent != u32::MAX).then_some(parent))
}

/// Both lookup and preload sign-extend the element half before indexing.
/// Only -1 skips the array read.
pub(crate) fn element_at<E>(
    read: impl FnOnce(u32) -> Result<u32, E>,
    graph: u32,
    index: u16,
) -> Result<u32, E> {
    if index == NONE16 {
        return Ok(0);
    }
    let elements = read(Jmad::ANIMATIONS.at(graph))?;
    Ok(elements.wrapping_add((index as i16 as u32).wrapping_mul(Clip::SIZE)))
}

fn links(m: &dyn GuestMemory, clip: u32) -> Result<(u16, u16), MemFault> {
    Ok((m.u16(Clip::LINKED_ANIMATION_A.at(clip))?, m.u16(Clip::LINKED_ANIMATION_B.at(clip))?))
}

/// `1daea0` before the preload: the element of `clip` in `graph`, or in the
/// parent graph of the clip's slot; 0 for a clip with no element.
pub fn element_of(m: &dyn GuestMemory, graph: u32, clip: u32) -> Result<u32, MemFault> {
    let (element, slot) = ((clip >> 16) as u16, clip as u16);
    if element == NONE16 {
        return Ok(0);
    }
    let owner = if slot == NONE16 { graph } else { parent_graph(m, graph, i32::from(slot as i16))? };
    element_at(|a| m.u32(a), owner, element)
}

/// `1daea0`: [`element_of`], then the preload for an element found.
pub async fn resolve_element(cx: &impl Host, below: u32, graph: u32, clip: u32) -> Result<u32, EntryError> {
    let element = cx.read(|m| element_of(m, graph, clip))?;
    if element != 0 {
        cx.call(GuestCall::new(PRELOAD).reserve(below).edx(graph).args([clip])).await?;
    }
    Ok(element)
}

/// `1dd5d0`: `clip` with its element half replaced by the element's alias
/// (`+0x30`) when the element has an alias or a next variant and the alias
/// is set. The element is resolved, and so preloaded, twice.
pub async fn alias_clip(cx: &impl Host, below: u32, graph: u32, clip: u32) -> Result<u32, EntryError> {
    if (clip >> 16) as u16 == NONE16 {
        return Ok(clip);
    }
    let first = resolve_element(cx, below, graph, clip).await?;
    let (alias, next) = cx.read(|m| links(m, first))?;
    if alias == NONE16 && next == NONE16 {
        return Ok(clip);
    }
    let second = resolve_element(cx, below, graph, clip).await?;
    let alias = cx.read(|m| m.u16(Clip::LINKED_ANIMATION_A.at(second)))?;
    if alias == NONE16 {
        return Ok(clip);
    }
    Ok(u32::from(alias) << 16 | (clip & 0xffff))
}

/// The draw: the stream's next value (`seed * 0x19660d + 0x3c6ef35f`, its
/// top half) scaled to a binary32 through the x87 (`fild`, `fmul`, `fstp`).
fn draw(cx: &impl Host, stream: bool) -> Result<u32, MemFault> {
    let (seed, scale) = cx.write(|m| -> Result<_, MemFault> {
        let streams = m.u32(RANDOM)?;
        let at = if stream { streams } else { streams.wrapping_add(4) };
        let seed = m.u32(at)?.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
        m.set_u32(at, seed)?;
        Ok((seed >> 16, m.u32(DRAW_SCALE)?))
    })?;
    // The top half is never negative, so the sign fix-up `fadd [45dbb8]` of
    // the guest is never taken.
    let mut x = X87::new(CW);
    fp("draw", x.fild(seed as i32));
    fp("draw", x.fmul_m(scale));
    Ok(fp("draw", x.fstp_m32()))
}

/// `1dd630`: the variant of `clip` the draw selects. A clip with no element
/// half is returned as it is. Otherwise the clip is aliased, and while the
/// element's weight is below one and it has a next variant, the draw is
/// compared with the weight and the walk moves to the next variant. The
/// element of the result is preloaded when it names one.
pub async fn choose_variant(
    cx: &impl Host,
    below: u32,
    graph: u32,
    clip: u32,
    stream: bool,
) -> Result<u32, EntryError> {
    let element = (clip >> 16) as u16;
    if element == NONE16 {
        return Ok(clip);
    }
    let first = resolve_element(cx, below, graph, clip).await?;
    let (alias, next) = cx.read(|m| links(m, first))?;
    if alias == NONE16 && next == NONE16 {
        return finish(cx, below, graph, clip, element).await;
    }
    let slot = clip as u16;
    let owner = if slot == NONE16 {
        graph
    } else {
        cx.read(|m| parent_graph(m, graph, i32::from(slot as i16)))?
    };
    let mut clip = alias_clip(cx, below, graph, clip).await?;
    let mut element = (clip >> 16) as u16;
    let mut current = cx.read(|m| element_at(|a| m.u32(a), owner, element))?;
    let weight = cx.read(|m| m.u32(Clip::ANIMATION_WEIGHT.at(current)))?;
    // `comiss 1.0, weight; jbe`: no draw unless one is above the weight.
    let one = cx.read(|m| m.u32(ONE))?;
    if comiss(one, weight) != Some(std::cmp::Ordering::Greater) {
        return finish(cx, below, graph, clip, element).await;
    }
    let drawn = draw(cx, stream)?;
    let mut next = cx.read(|m| m.u16(Clip::LINKED_ANIMATION_B.at(current)))?;
    while next != NONE16 {
        let weight = cx.read(|m| m.u32(Clip::ANIMATION_WEIGHT.at(current)))?;
        // `jae`: the weight is not below the draw.
        if matches!(
            comiss(weight, drawn),
            Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
        ) {
            break;
        }
        element = cx.read(|m| m.u16(Clip::LINKED_ANIMATION_B.at(current)))?;
        clip = u32::from(element) << 16 | (clip & 0xffff);
        current = cx.read(|m| element_at(|a| m.u32(a), owner, element))?;
        next = cx.read(|m| m.u16(Clip::LINKED_ANIMATION_B.at(current)))?;
    }
    finish(cx, below, graph, clip, element).await
}

/// `1dd630`'s last step: the preload of the result's element when it names
/// one.
async fn finish(cx: &impl Host, below: u32, graph: u32, clip: u32, element: u16) -> Result<u32, EntryError> {
    if element != NONE16 {
        cx.call(GuestCall::new(PRELOAD).reserve(below).edx(graph).args([clip])).await?;
    }
    Ok(clip)
}

/// `1cb3b0`: the manager's remap of `clip`. A manager with no graph, or a
/// graph tag that is not loaded, returns it as it is; otherwise it is
/// [`choose_variant`] over the graph, on the stream the manager's flag
/// (`+0x6c`, bit 1) names.
pub async fn remap_clip(cx: &impl Host, below: u32, manager: u32, clip: u32) -> Result<u32, EntryError> {
    if (clip >> 16) as u16 == NONE16 {
        return Ok(clip);
    }
    let (handle, flags, tags) = cx.read(|m| -> Result<_, MemFault> {
        Ok((m.u32(manager.wrapping_add(0x68))?, m.u8(manager.wrapping_add(0x6c))?, m.u32(TAG_ENTRIES.base)?))
    })?;
    let graph = cx.read(|m| m.u32(entry_layout::data_field(tags, handle)))?;
    if graph == 0 {
        return Ok(clip);
    }
    choose_variant(cx, below, graph, clip, (flags >> 1) & 1 != 0).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_absent_element_skips_the_array_read() {
        assert_eq!(element_at(Err, 0x1000, NONE16), Ok(0));
        assert_eq!(element_at(Err, 0x1000, 0xfffe), Err(0x1030));
        let before = element_at(|_| Ok::<_, u32>(0x1000), 0x2000, 0xfffe);
        assert_eq!(before, Ok(0x1000 - 2 * 0x6c));
    }

    #[test]
    fn inheritance_uses_a_signed_slot_and_an_unsigned_tag_index() {
        let graph = Jmad::at(0x1000);
        assert_eq!(inherited_graph(Err, graph, 1, 1), Ok(0));
        let read = |address| match address {
            0x1050 => Ok(0x2000),
            0x1fc4 => Ok(0xe300_fffe),
            a if a == TAG_ENTRIES.base => Ok(0x3000),
            other => Err(other),
        };
        assert_eq!(inherited_graph(read, graph, -2, 1), Err(0x3000 + 0xfffe * 16 + 8));
    }
}
