//! The scenery update `10a2f0` as typed Rust over typed guest callouts
//! (docs/engine/sim-objects/object-update.md, "Typed guest callouts"), replacing the
//! register-level body that was `engine::sim_objects::scenery`.
//!
//! The kernel is `sim_objects::scenery::update`, `async` over
//! [`SceneryHost`]. [`SceneryCalls`] is the live host: it reads the body
//! and its animation block through the entry's [`Cx`] and makes each
//! callout one awaited guest call ([`crate::callouts`]).
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `1cb710` animation advance | `esi` the block, stack: `0xbf600` (a function pointer), object, 0, 0, 0 | `eax` |
//! | `1dd9d0` graph preload (inside the lookup) | `edx` the definition, stack: the block's `+4` dword | |
//! | `bba20` OBJECT_WAKE_FOR_POST | `eax` object | `eax` |
//!
//! The animation lookup `1daea0` is `sim_anim::graph_resolve::element`,
//! run here with the preload `1dd9d0` as its one callout.
//!
//! The lifted C is `/Volumes/Builds/h2recomp/image/src/shard_0010a.c`
//! (the caller) and `shard_001cb.c` (`1cb710`).

use guest_layout::RecordImage;
use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_anim::graph_resolve::{ElementHost, element};
use sim_objects::ObjectCore;
use sim_objects::scenery::{self, AnimationBlock, Lookup, SceneryHost};

use crate::callouts::call;

/// The label of the entry.
pub const LABEL: &str = "scenery: typed";

/// The animation advance (`ret 14`).
const ADVANCE: u32 = 0x001c_b710;
/// The function pointer `10a2f0` passes the advance as its first argument.
const ADVANCE_CALLBACK: u32 = 0x000b_f600;
/// The graph's resource preload `1daea0` makes of a found element (`edx`
/// the definition, one stack argument, `ret 4`).
const PRELOAD: u32 = 0x001d_d9d0;
/// The lookup answer's frame count.
const FRAMES: u32 = 0x14;
const WAKE: u32 = points::OBJECT_WAKE_FOR_POST.base;

/// The live host: the body read through the entry's `Cx`.
pub struct SceneryCalls {
    pub cx: Cx,
    pub body: u32,
}

impl SceneryCalls {
    fn block_at(&self) -> u32 {
        self.body.wrapping_add(self.manager() as i32 as u32)
    }
}

/// `1daea0`'s reads and its one callout, over the entry's `Cx`.
struct GraphCalls {
    cx: Cx,
}

impl ElementHost for GraphCalls {
    fn u32(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("scenery: animation lookup: read {at:#x}: {e:?}"))
    }

    async fn preload(&mut self, definition: u32, key: u32) {
        call(&self.cx, "graph preload 1dd9d0", GuestCall::new(PRELOAD).edx(definition).args([key])).await;
    }
}

impl SceneryHost for SceneryCalls {
    fn body(&self) -> u32 {
        self.body
    }

    fn manager(&self) -> i16 {
        let at = ObjectCore::ANIMATION_MANAGER.at(self.body);
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("scenery: read {at:#x}: {e:?}")) as i16
    }

    fn block(&self) -> AnimationBlock {
        let at = self.block_at();
        let bytes = self
            .cx
            .read(|m| m.bytes(at, AnimationBlock::SIZE))
            .unwrap_or_else(|e| panic!("scenery: read the animation block at {at:#x}: {e:?}"));
        AnimationBlock::from_retail(&bytes)
    }

    fn definition(&self, tag: u32) -> u32 {
        self.cx
            .read(|m| -> Result<u32, guest_layout::memory::MemFault> {
                let entries = m.u32(points::TAG_ENTRIES.base)?;
                m.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
            })
            .unwrap_or_else(|e| panic!("scenery: the tag {tag:#x}'s definition: {e:?}"))
    }

    async fn advance(&mut self, object: u32) -> u32 {
        let block = self.block_at();
        call(
            &self.cx,
            "animation advance 1cb710",
            GuestCall::new(ADVANCE).esi(block).args([ADVANCE_CALLBACK, object, 0, 0, 0]),
        )
        .await
        .eax
    }

    async fn lookup(&mut self, definition: u32, key: u32) -> Lookup {
        let eax = element(&mut GraphCalls { cx: self.cx.clone() }, definition, key).await;
        // A null answer is read by retail through the low page: no frames.
        let at = eax.wrapping_add(FRAMES);
        let frames = if eax == 0 {
            0
        } else {
            self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("scenery: read {at:#x}: {e:?}")) as i16
        };
        Lookup { eax, frames }
    }

    async fn wake(&mut self, object: u32) -> u32 {
        call(&self.cx, "wake for post bba20", GuestCall::new(WAKE).eax(object)).await.eax
    }
}

/// `10a2f0 (object: stack 0) -> al`; `ret 4`.
pub async fn update_entry(cx: Cx) -> EntryResult {
    let object = cx.arg(0)?;
    let body = cx.read(|m| -> Result<u32, guest_layout::memory::MemFault> {
        let array = m.u32(points::OBJECTS.base)?;
        let data = m.u32(array.wrapping_add(DATA))?;
        m.u32(data.wrapping_add((object & 0xffff) * 12 + 8))
    })?;
    let mut host = SceneryCalls { cx: cx.clone(), body };
    let out = scenery::update(&mut host, object).await;
    Ok(Ret::new(out.eax(), 4))
}

/// The points whose register-level bodies this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::SCENERY_UPDATE];

/// The guest functions the entry calls out to, and the callback it hands
/// the advance. Declared so the lift keeps them
/// (docs/recompiler/emit/lift-pruning.md, "The replaced list").
pub const GUEST_CALLS: &[u32] = &[ADVANCE, ADVANCE_CALLBACK, PRELOAD, WAKE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::SCENERY_UPDATE, LABEL, |cx| -> EntryFuture { Box::pin(update_entry(cx)) }).replaces_guest();
}

#[cfg(test)]
mod tests;
