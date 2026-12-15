//! The typed entry for object creation `b7b40` (`CREATURE_PROBE_OBJECT_NEW`),
//! marked `replaces_guest` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Object creation"). It runs `sim_objects::object_new` over [`Host`],
//! which makes each of the kernel's 35 guest calls below the frame retail
//! has pushed by then (`b8`, then `ebx`, `ebp`, `esi`, `edi` saved as the
//! body reaches its pushes), so each callee starts at retail's `ESP` and
//! the pointers it gets into the frame are retail's.
//!
//! | Entry | In | Out | Kernel | Guest calls |
//! |---|---|---|---|---|
//! | `b7b40` (`CREATURE_PROBE_OBJECT_NEW`) | stack: placement; `ret 4` | `eax` the handle, or none | `object_new` | `sim_objects::object_new::GUEST_CALLS` |
//!
//! Every caller reaches it through the hook: the lifted guest callers, the
//! register-level bodies and the Rust kernels that make it a guest call
//! (the barrel spawn, the AI spawn, the creature probe).

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::object_new::{self, Entry};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

#[cfg(test)]
mod tests;

/// The label of the entry.
pub const LABEL: &str = "object new: typed";

/// The point whose lifted body this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::CREATURE_PROBE_OBJECT_NEW];

/// The guest functions the kernel calls.
pub const GUEST_CALLS: &[u32] = &object_new::GUEST_CALLS;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS], install };

/// The objects array's and a tag entry's data pointer.
const DATA: u32 = 0x44;

/// Guest memory over the entry's context; each guest call is made with
/// `ESP` at `low`, the lowest frame address the kernel has pushed.
pub(crate) struct Host {
    cx: Cx,
    low: u32,
}

impl GuestMem for Host {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("object new: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("object new: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("object new: read {at:#x}: {e:?}"))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("object new: write {at:#x}: {e:?}"));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("object new: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("object new: write {at:#x}: {e:?}"));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.read_u32(self.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.read_u32(self.read_u32(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, h: Datum) -> u32 {
        // The kernel calls `d5b60` as a guest call with its registers.
        logging::gap!(0, "object new: the kernel asks d5b60 through no host method (object {:#x})", h.raw())
    }
    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
}

impl Callout for Host {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
}

/// `b7b40 (placement) -> eax`; `ret 4`.
pub async fn object_new_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    // Fault here, not in the kernel, when the argument is not readable.
    cx.arg(0)?;
    let mut host = Host { cx: cx.clone(), low: e.esp };
    let entry = Entry { esp: e.esp, ebx: e.ebx, ebp: e.ebp, esi: e.esi, edi: e.edi };
    let eax = object_new::object_new(&mut host, entry).await;
    Ok(Ret::new(eax, 4))
}

/// The entry runs no guest body.
fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::CREATURE_PROBE_OBJECT_NEW, LABEL, |cx| -> EntryFuture { Box::pin(object_new_entry(cx)) })
        .replaces_guest();
}
