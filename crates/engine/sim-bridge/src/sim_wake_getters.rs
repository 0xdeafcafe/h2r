//! The wake leaves, the early-mover wake and the object getters as typed
//! entries marked `replaces_guest` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Wake leaves and getters"):
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `b7360` `OBJECT_WAKE` | `eax` object | `eax` | `wake::wake` | none |
//! | `baf80` `OBJECT_ROOT` | `ecx` object | `eax` root | `wake::root` | none |
//! | `bba20` `OBJECT_WAKE_FOR_POST` | `eax` object | `eax` | `wake::wake_for_post` | none |
//! | `bc7b0` `OBJECT_WAKE_CHILDREN` | stack: object; `ret 4` | `eax` | `wake::wake_children` | none |
//! | `109580` `OBJECT_EARLY_MOVER_WAKE` | stack: mover; `ret 4` | `eax` count | `wake::early_mover`, over [`Live`] | `bb050` |
//! | `b8bd0` `OBJECT_NODE_MATRIX` | `eax` object, stack: node; `ret 4` | `eax` | `object_getters::node_matrix` | none |
//! | `bf5a0` `OBJECT_HAS_ANIMATION` | `eax` object | `al` | `object_getters::has_animation` | none |
//! | `bfc90` `OBJECT_ATTACHED` | `ecx` object | `al` | `object_getters::attached` | none |
//! | `badc0` `OBJECT_GET_TYPED` | `eax` object, stack: types; `ret 4` | `eax` body or 0 | `object_getters::get_typed` | none |
//! | `bff10` `NODE_MASK_EMPTY` | `ecx` mask | `al` | `object_getters::mask_empty` | none |
//! | `bfe80` `NODE_MASK_INVERT` | `eax` mask | | `object_getters::mask_invert` | none |
//! | `bfed0` `NODE_MASK_TRIM` | `eax` bit count, `esi` mask | `eax` | `object_getters::mask_trim` | none |
//! | `bfe20` `NODE_MASK_SET` | `eax` word, `cl` bit, `dl` set | | `object_getters::mask_set` | none |
//! | `b6780` `ANIMATION_VALID` | `eax` record | `eax` | `object_getters::animation_valid` | none |
//!
//! Each makes retail's stores, the pushes below its entry `esp` included,
//! and answers retail's `eax` (its upper bytes too where retail sets only
//! `al`). `ecx`, `edx` and the flags are what the entry was called with or
//! what `bb050` left: no caller in the liveness scan
//! (docs/engine/sim-objects/object-update-liveness.md) reads them after
//! these. `109580` runs the stack probe `320560` inline (its three stores)
//! and the wakes as Rust; only the spatial visit is a guest call.

use std::future::Future;

use guest_layout::entry::{Cx, EntryError, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use hooks::Builder;
use sim_objects::object_getters::{self as getters, TrimStack, TypedStack};
use sim_objects::wake::{self as wakes, Stack, early_mover};

use crate::typed_entries::TypedEntries;

/// The label of the entries.
pub const LABEL: &str = "wake and getters: typed";

/// The points whose register-level bodies these replace.
pub const REPLACED: [&points::Point; 14] = [
    &points::ANIMATION_VALID,
    &points::OBJECT_WAKE,
    &points::OBJECT_NODE_MATRIX,
    &points::OBJECT_GET_TYPED,
    &points::OBJECT_ROOT,
    &points::OBJECT_WAKE_FOR_POST,
    &points::OBJECT_WAKE_CHILDREN,
    &points::OBJECT_HAS_ANIMATION,
    &points::OBJECT_ATTACHED,
    &points::NODE_MASK_SET,
    &points::NODE_MASK_INVERT,
    &points::NODE_MASK_TRIM,
    &points::NODE_MASK_EMPTY,
    &points::OBJECT_EARLY_MOVER_WAKE,
];

/// The guest functions the entries call.
pub const GUEST_CALLS: &[u32] = &[points::OBJECT_SPATIAL_VISIT.base];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS], install };

/// The leaf's frame: entered with `esp` at its return address.
fn stack(cx: &Cx) -> Stack {
    let e = cx.entry();
    Stack { esp: e.esp, ebx: e.ebx, esi: e.esi, edi: e.edi }
}

/// `b7360 (object: eax)`; `ret`.
pub async fn wake_entry(cx: Cx) -> EntryResult {
    let (object, s) = (cx.entry().eax, stack(&cx));
    let exit = cx.write(|m| wakes::wake(m, object, s))?;
    Ok(Ret::new(exit.eax, 0))
}

/// `baf80 (object: ecx) -> eax`; `ret`.
pub async fn root_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let exit = cx.read(|m| wakes::root(m, e.ecx, e.edx))?;
    Ok(Ret::new(exit.eax, 0))
}

/// `bba20 (object: eax)`; `ret`.
pub async fn wake_for_post_entry(cx: Cx) -> EntryResult {
    let (object, s) = (cx.entry().eax, stack(&cx));
    let exit = cx.write(|m| wakes::wake_for_post(m, object, s))?;
    Ok(Ret::new(exit.eax, 0))
}

/// `bc7b0 (object: stack 0)`; `ret 4`.
pub async fn wake_children_entry(cx: Cx) -> EntryResult {
    let (object, s) = (cx.arg(0)?, stack(&cx));
    let exit = cx.write(|m| wakes::wake_children(m, object, s))?;
    Ok(Ret::new(exit.eax, 4))
}

/// The live host of the early-mover wake: guest memory and `bb050`
/// through the entry's context.
pub struct Live {
    cx: Cx,
}

impl early_mover::Host for Live {
    fn mem<R>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> R) -> R {
        self.cx.write(f)
    }

    fn spatial_visit(&mut self, args: [u32; 7], reserve: u32) -> impl Future<Output = Result<u32, EntryError>> + Send {
        let call = GuestCall::new(points::OBJECT_SPATIAL_VISIT.base).args(args).reserve(reserve);
        let visit = self.cx.call_as("early mover wake: spatial visit bb050", call);
        async move { visit.await.map(|r| r.eax) }
    }
}

/// `109580 (mover: stack 0)`; `ret 4`.
pub async fn early_mover_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let frame = early_mover::Entry { esp: e.esp, ecx: e.ecx, ebx: e.ebx, ebp: e.ebp, esi: e.esi, edi: e.edi };
    let mut host = Live { cx };
    let count = early_mover::early_mover_wake(&mut host, frame).await?;
    Ok(Ret::new(count, 4))
}

/// `b8bd0 (object: eax, node: stack 0) -> eax`; `ret 4`.
pub async fn node_matrix_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    Ok(Ret::new(cx.read(|m| getters::node_matrix(m, e.eax, e.esp))?, 4))
}

/// `bf5a0 (object: eax) -> al`; `ret`.
pub async fn has_animation_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    Ok(Ret::new(cx.read(|m| getters::has_animation(m, e.eax))?, 0))
}

/// `bfc90 (object: ecx) -> al`; `ret`.
pub async fn attached_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    Ok(Ret::new(cx.read(|m| getters::attached(m, e.ecx, e.eax))?, 0))
}

/// `badc0 (object: eax, types: stack 0) -> eax`; `ret 4`.
pub async fn get_typed_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let s = TypedStack { esp: e.esp, esi: e.esi, edi: e.edi };
    Ok(Ret::new(cx.write(|m| getters::get_typed(m, e.eax, s))?, 4))
}

/// `bff10 (mask: ecx) -> al`; `ret`.
pub async fn mask_empty_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    Ok(Ret::new(cx.read(|m| getters::mask_empty(m, e.ecx))?, 0))
}

/// `bfe80 (mask: eax)`; `ret`. `eax` is the mask still.
pub async fn mask_invert_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    cx.write(|m| getters::mask_invert(m, e.eax))?;
    Ok(Ret::new(e.eax, 0))
}

/// `bfed0 (count: eax, mask: esi) -> eax`; `ret`. The direction flag is
/// clear at every call, as the ABI has it, so the clear runs upwards.
pub async fn mask_trim_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let s = TrimStack { esp: e.esp, ebx: e.ebx, edi: e.edi };
    Ok(Ret::new(cx.write(|m| getters::mask_trim(m, e.eax, e.esi, s))?, 0))
}

/// `bfe20 (word: eax, bit: cl, set: dl)`; `ret`. `eax` is the word still.
pub async fn mask_set_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    cx.write(|m| getters::mask_set(m, e.eax, e.ecx as u8, e.edx as u8 != 0))?;
    Ok(Ret::new(e.eax, 0))
}

/// `b6780 (record: eax) -> eax`; `ret`.
pub async fn animation_valid_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    Ok(Ret::new(u32::from(cx.read(|m| getters::animation_valid(m, e.eax))?), 0))
}

/// The fourteen run no guest body: [`REPLACED`]'s guest code is left out
/// of the lift.
pub(crate) fn install(b: &mut Builder) {
    macro_rules! entry {
        ($point:ident, $f:ident) => {
            b.raw().implement_async(&points::$point, LABEL, |cx| -> EntryFuture { Box::pin($f(cx)) }).replaces_guest();
        };
    }
    entry!(ANIMATION_VALID, animation_valid_entry);
    entry!(OBJECT_WAKE, wake_entry);
    entry!(OBJECT_NODE_MATRIX, node_matrix_entry);
    entry!(OBJECT_GET_TYPED, get_typed_entry);
    entry!(OBJECT_ROOT, root_entry);
    entry!(OBJECT_WAKE_FOR_POST, wake_for_post_entry);
    entry!(OBJECT_WAKE_CHILDREN, wake_children_entry);
    entry!(OBJECT_HAS_ANIMATION, has_animation_entry);
    entry!(OBJECT_ATTACHED, attached_entry);
    entry!(NODE_MASK_SET, mask_set_entry);
    entry!(NODE_MASK_INVERT, mask_invert_entry);
    entry!(NODE_MASK_TRIM, mask_trim_entry);
    entry!(NODE_MASK_EMPTY, mask_empty_entry);
    entry!(OBJECT_EARLY_MOVER_WAKE, early_mover_entry);
}

#[cfg(test)]
mod tests;
