//! The typed entry for the vehicle function import, marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Type function imports"):
//!
//! | Entry | Kernel | Guest calls |
//! |---|---|---|
//! | `f6d10` `VEHICLE_FUNCTION_IMPORT` | `sim_objects::vehicle::import::vehicle_import`, over [`Rt`] | `d1210`, `f5d70`, `e6fe0`, `f78e0`, `f78b0`, `24590`, `f8070`, `11d580` |
//!
//! `(object: stack 0, name: stack 1, value out: stack 2, active out: stack
//! 3) -> al`; `ret 10`. The kernel reads and writes guest memory directly,
//! writes the words retail keeps below the entry `ESP` (`E-28`..`E-1`) and
//! over the object's and name's argument slots, and sets each guest call's
//! reserve itself, so the call starts at the `ESP` retail's gives (below
//! the words retail pushed for a later call). The import dispatcher
//! `108d90` reaches it through the `vehi` descriptor's slot `+4c`.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::vehicle::import::{self as import, Saved, vehicle_import};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

/// The label of the entry.
pub const LABEL: &str = "vehicle function import: typed";

/// The point whose lifted body this replaces.
pub const REPLACED: [&points::Point; 1] = [&points::VEHICLE_FUNCTION_IMPORT];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[import::GUEST_CALLS], install };

/// The objects array's data pointer (`+44`).
const DATA: u32 = 0x44;

/// Guest memory over the entry's context; each guest call goes out with
/// the reserve the kernel set.
pub(crate) struct Rt {
    cx: Cx,
}

impl Rt {
    pub(crate) fn new(cx: &Cx) -> Self {
        Rt { cx: cx.clone() }
    }

    fn word(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("vehicle function import: read {at:#x}: {e:?}"))
    }

    fn put(&mut self, at: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(at, bytes)).unwrap_or_else(|e| panic!("vehicle function import: write {at:#x}: {e:?}"));
    }
}

impl GuestMem for Rt {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("vehicle function import: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("vehicle function import: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.word(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.put(at, &[v]);
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.put(at, &v.to_le_bytes());
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.word(self.word(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.word(self.word(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, h: Datum) -> u32 {
        logging::gap!(0, "vehicle function import: the kernel never asks d5b60 (object {:#x})", h.raw())
    }
    /// The kernel sets each call's reserve from the `ESP` retail's call
    /// gives.
    fn enter(&mut self, _lowest: u32) {}
}

impl Callout for Rt {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        call(&self.cx, what, c).await
    }
}

/// `f6d10`; `ret 10`.
pub async fn vehicle_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx);
    let saved = Saved { ebx: e.ebx, ebp: e.ebp, esi: e.esi, edi: e.edi };
    let eax = vehicle_import(&mut rt, e.esp, saved).await;
    Ok(Ret::new(eax, 0x10))
}

/// It runs no guest body: [`REPLACED`]'s guest code is left out of the
/// lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::VEHICLE_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(vehicle_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
