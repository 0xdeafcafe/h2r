//! The animation graph lookups `112070` makes of the aim and look tracks:
//! `1daf30` (the blend screen an animation names) and `111590` (whether a
//! unit's channel animations allow a track), transcribed from `h2 disasm`,
//! with the clip lookup `1daea0` they share.
//!
//! A track key is the animation index in its high word (`ffff`: none) and
//! the parent graph's index in its low word (`ffff`: the graph itself). A
//! graph definition holds the animations (`+30`, `0x6c` bytes each), the
//! blend screens (`+28`, `0x1c` bytes each, the track at `+4`) and its
//! parent graphs (`+4c` count, `+50` records of `0x20` bytes with the
//! parent's tag at `+4`).
//!
//! | Retail | Reads | Guest call |
//! |---|---|---|
//! | `1daf30(eax graph; key) -> eax` | the animation's screen byte `+12`: none (`ff`) answers 0, else the screen's track | the preload `precache_animation` `1dd9d0` (`edx` graph, the key), before the lookup |
//! | `get_animation` `1daea0(edx graph; key) -> eax` | the animation | the preload, once an animation is found |
//! | `111590(eax unit; which) -> al` | the unit's block channel (`body + [body+12a]`: tag `+0`, key `+4`, index word `+6`), then the base channel (`U+9c`, key `U+a0`, index `U+a2`); the animation's mask word `+18` | the preload, through `1daea0` |
//!
//! The preload `1dd9d0` returns at once, touching nothing, when the byte
//! `[510c20]` or `[510c21]` is 0 (the cache is off or not live), and for a
//! key with no animation. The lookups make no call then, and
//! otherwise make the same call retail's make, with `edx` the graph the
//! lookup began with (not the parent) and the whole key on the stack: the
//! cold load the preload begins runs in the guest, or in the manager's Rust
//! body (`engine::sim_anim::manager`) where that is armed. The call is made
//! at retail's depth. `A` is the kernel's frame base (the caller's `ESP`
//! before it pushes the argument), and below it retail has pushed, for
//! `1daf30`, the argument, the return and four saved registers
//! ([`GRAPH_TRACK_DEPTH`], `0x18` under `A`); for `111590`, the argument,
//! the return, three saved registers, the key, `1daea0`'s return and its two
//! saved registers ([`ELEMENT_DEPTH`], `0x24`). The host is placed there for
//! the call and back at `A` after (`GuestMem::place`). The saved registers
//! and return addresses are not written: the preload reads none of them.
//!
//! A parent index the graph does not hold, and a parent whose tag is none,
//! name no graph: retail then reads the animation block from the null
//! graph's `+30` (the low page), and so does this, through [`GuestMem`].

use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::object_core::{ObjectCore, header_offset, slot_body};

use super::{Pose, channels_of};

/// `1dd9d0 (edx graph; key) -> al`; `ret 4`: the clip preload.
pub const PRELOAD: u32 = 0x001d_d9d0;
/// `[510c20]`: the animation cache is on. The preload does nothing when it is 0.
pub const CACHE_ON: u32 = 0x0051_0c20;
/// `[510c21]`: the animation cache is live. Read only when [`CACHE_ON`] is set.
pub const CACHE_LIVE: u32 = 0x0051_0c21;

/// The bytes retail has pushed under the kernel's frame base when `1daf30`
/// calls the preload: its argument and return, `ebx`, `ebp`, `esi`, `edi`.
pub const GRAPH_TRACK_DEPTH: u32 = 0x18;
/// The same when `1daea0` does, from `111590`: its argument and return,
/// `ebx`, `ebp`, `esi`, the key, `1daea0`'s return, `ebx`, `esi`.
pub const ELEMENT_DEPTH: u32 = 0x24;

/// The key word that names nothing.
const NONE: u16 = 0xffff;
/// An animation's size in the graph's animation block.
const ANIMATION_BYTES: u32 = 0x6c;
/// A blend screen's size, and where its track starts.
const SCREEN_BYTES: u32 = 0x1c;
const SCREEN_TRACK: u32 = 4;

guest_layout::layout! {
    /// The animation graph definition's fields the lookups read.
    pub struct Graph: 0x54 {
        /// The blend screens.
        SCREENS screens @ 0x28: u32,
        /// The animation block.
        ANIMATIONS animations @ 0x30: u32,
        /// The parent graphs' count.
        PARENT_COUNT parent_count @ 0x4c: i32,
        /// The parent graphs' records.
        PARENTS parents @ 0x50: u32,
    }
}

guest_layout::layout! {
    /// A parent graph's record.
    pub struct Parent: 0x20 {
        /// The parent's graph tag, `ffffffff` for none.
        TAG tag @ 0x04: u32,
    }
}

guest_layout::layout! {
    /// A graph's animation: the blend screen it names and the tracks it allows.
    pub struct Animation: 0x6c {
        /// The blend screen's index, `ff` for none.
        SCREEN screen @ 0x12: u8,
        /// Bit `n` allows track `n`.
        MASK mask @ 0x18: u16,
    }
}

guest_layout::layout! {
    /// A channel's binding: its graph tag, lookup key and animation index.
    pub struct Binding: 8 {
        /// The graph tag.
        TAG tag @ 0x00: u32,
        /// The lookup key.
        KEY key @ 0x04: u32,
        /// The animation index, the key's high word.
        INDEX index @ 0x06: u16,
    }
}

/// The graph a key's low word names: the definition itself for `ffff`, else
/// the parent that index holds in `graph`, or 0 for no graph (an index at
/// or over the count, a parent whose tag is none). The index is signed.
fn parent_graph<H: GuestMem>(h: &H, graph: u32, parent: u16) -> u32 {
    if parent == NONE {
        return graph;
    }
    let index = i32::from(parent as i16);
    if index >= h.field(graph, Graph::PARENT_COUNT) {
        return 0;
    }
    let record = h.field(graph, Graph::PARENTS).wrapping_add((index as u32) << 5);
    match h.field(record, Parent::TAG) {
        u32::MAX => 0,
        tag => h.definition(tag),
    }
}

/// The animation record `clip` names in `graph`'s block (signed index).
fn animation<H: GuestMem>(h: &H, graph: u32, clip: u16) -> u32 {
    h.field(graph, Graph::ANIMATIONS).wrapping_add((i32::from(clip as i16) as u32).wrapping_mul(ANIMATION_BYTES))
}

/// `1dd9d0 (edx graph; key)`: nothing when the cache is off or not live
/// (the second byte read only when the first is set), else the guest call.
async fn preload<H: Callout>(h: &mut H, a: u32, depth: u32, graph: u32, key: u32) {
    if h.read_u8(CACHE_ON) == 0 || h.read_u8(CACHE_LIVE) == 0 {
        return;
    }
    h.place(a.wrapping_sub(depth));
    h.call("animation graph preload 1dd9d0", GuestCall::new(PRELOAD).edx(graph).args([key])).await;
    h.place(a);
}

/// `1daea0 (edx graph; key) -> eax`: the animation a key names, or 0. A
/// found animation is preloaded (`1dd9d0`, on the graph the lookup began
/// with) before it is answered. `a` is the kernel's frame base.
pub async fn element<H: Callout>(h: &mut H, a: u32, graph: u32, key: u32) -> u32 {
    let clip = (key >> 16) as u16;
    if clip == NONE {
        return 0;
    }
    let found = animation(h, parent_graph(h, graph, key as u16), clip);
    if found != 0 {
        preload(h, a, ELEMENT_DEPTH, graph, key).await;
    }
    found
}

/// `1daf30 (eax graph; key) -> eax`: the blend screen's track the key's
/// animation names, or 0 for no animation or no screen. The preload runs
/// first, for any key with an animation. `a` is the kernel's frame
/// base (the module's depth note).
pub async fn graph_track<H: Callout>(h: &mut H, a: u32, graph: u32, key: u32) -> u32 {
    let clip = (key >> 16) as u16;
    if clip == NONE {
        return 0;
    }
    preload(h, a, GRAPH_TRACK_DEPTH, graph, key).await;
    let graph = parent_graph(h, graph, key as u16);
    match h.field(animation(h, graph, clip), Animation::SCREEN) {
        u8::MAX => 0,
        screen => h
            .field(graph, Graph::SCREENS)
            .wrapping_add((i32::from(screen as i8) as u32).wrapping_mul(SCREEN_BYTES))
            .wrapping_add(SCREEN_TRACK),
    }
}

/// Whether the animation a channel binding names (its graph tag and key)
/// allows the track `which`: `1daea0`, then the mask word's bit `which & 1f`.
async fn allows<H: Callout>(h: &mut H, a: u32, binding: u32, which: u32) -> bool {
    let graph = h.definition(h.field(binding, Binding::TAG));
    let key = h.field(binding, Binding::KEY);
    let found = element(h, a, graph, key).await;
    found != 0 && (1u32 << (which & 31)) & u32::from(h.field(found, Animation::MASK)) != 0
}

/// `111590 (eax unit; which) -> al`; `ret 4`: 1, unless the unit's block
/// channel or its base channel names an animation whose mask allows the
/// track `which`. The base channel is looked up (and preloaded) even when
/// the block channel has allowed it.
pub async fn track_gate<H: Callout>(h: &mut H, a: u32, unit: u32, which: u32) -> u8 {
    let body = slot_body(h, header_offset(unit));
    let block = (h.field(body, ObjectCore::ANIMATION_MANAGER) as i32 as u32).wrapping_add(body);
    let part = channels_of(h, body);
    let mut gate = 1;
    if h.field(block, Binding::INDEX) != NONE && allows(h, a, block, which).await {
        gate = 0;
    }
    let base = part.wrapping_add(Pose::BASE.offset);
    if h.field(base, Binding::INDEX) != NONE && allows(h, a, base, which).await {
        return 0;
    }
    gate
}

#[cfg(test)]
mod tests;
