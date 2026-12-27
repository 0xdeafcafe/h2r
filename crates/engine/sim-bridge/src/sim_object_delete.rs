//! The object delete group as typed entries marked `replaces_guest`
//! (docs/engine/sim-objects/object-update-entries.md, "Walk callouts"):
//!
//! | Entry | In | Out | Kernel |
//! |---|---|---|---|
//! | `b83b0` `OBJECT_DELETE_TREE` | stack: object, top; `ret 8` | `eax` none | `object_delete::delete_tree` |
//! | `b8460` `OBJECT_FREE_TREE` | stack: object, top; `ret 8` | `eax` of `bc300` | `object_delete::free_tree` |
//! | `b8540` `OBJECT_DELETE` | stack: object; `ret 4` | script variable scan result | `object_delete::delete` |
//!
//! Each kernel runs over [`Rt`], guest memory over the entry's context.
//! Widget deletion and script variable clearing use the live data arrays.
//! The remaining callees
//! (`object_delete::{GUEST_CALLS, TREE_GUEST_CALLS, FREE_GUEST_CALLS}`)
//! are guest calls, each made at the `ESP` retail's call gives it. The
//! walks' finalize, `object_new` and every port that deletes an object
//! reach these entries as guest calls.
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL`.
use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, GuestMemory, MemFault, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::object_delete::{self, FREE_GUEST_CALLS, GUEST_CALLS, TREE_GUEST_CALLS};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

#[cfg(test)]
mod tests;

/// The label of the entries.
pub const LABEL: &str = "object delete: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 3] = [&points::OBJECT_DELETE_TREE, &points::OBJECT_FREE_TREE, &points::OBJECT_DELETE];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[GUEST_CALLS, TREE_GUEST_CALLS, FREE_GUEST_CALLS],
    install,
};

/// The objects array's data pointer (`+44`).
const DATA: u32 = 0x44;

/// Guest memory over the entry's context. A guest call goes at the frame
/// the kernel entered last: [`GuestMem::enter`] sets it, so a tree's call
/// after a child returns goes at the tree's own frame, as retail's does.
pub(crate) struct Rt {
    cx: Cx,
    low: u32,
}

impl Rt {
    pub(crate) fn new(cx: &Cx) -> Self {
        Rt { cx: cx.clone(), low: cx.entry().esp }
    }
}

impl GuestMem for Rt {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("object delete: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("object delete: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("object delete: read {at:#x}: {e:?}"))
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("object delete: write {at:#x}: {e:?}"));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("object delete: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("object delete: write {at:#x}: {e:?}"));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.read_u32(self.read_u32(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.read_u32(self.read_u32(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, _h: Datum) -> u32 {
        logging::gap!(0, "object delete: no kernel of the delete group asks d5b60")
    }
    fn enter(&mut self, lowest: u32) {
        self.low = lowest;
    }
}

impl object_delete::DeleteHost for Rt {
    fn with_memory<T>(&mut self, f: impl FnOnce(&mut dyn GuestMemory) -> Result<T, MemFault>) -> T {
        self.cx.write(f).expect("object delete data arrays")
    }
}

impl Callout for Rt {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
}

/// `b8540 (object: stack 0)`; `ret 4`.
pub async fn delete_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx);
    // The delete leaves `ebx` alone, so its report sees the caller's.
    let eax = object_delete::delete(&mut rt, e.esp, object, e.ebx).await;
    Ok(Ret::new(eax, 4))
}

/// `b83b0 (object: stack 0, top: stack 1)`; `ret 8`. `top` is never read.
pub async fn delete_tree_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx);
    let eax = object_delete::delete_tree(&mut rt, e.esp, object).await;
    Ok(Ret::new(eax, 8))
}

/// `b8460 (object: stack 0, top: stack 1)`; `ret 8`. `top` is the low
/// byte (`mov al, [esp+18h]`).
pub async fn free_tree_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, top) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx);
    let eax = object_delete::free_tree(&mut rt, e.esp, object, top & 0xff != 0).await;
    Ok(Ret::new(eax, 8))
}

/// The three run no guest body: [`REPLACED`]'s guest code is left out of
/// the lift.
fn install(b: &mut Builder) {
    b.raw().implement_async(&points::OBJECT_DELETE_TREE, LABEL, |cx| -> EntryFuture { Box::pin(delete_tree_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECT_FREE_TREE, LABEL, |cx| -> EntryFuture { Box::pin(free_tree_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::OBJECT_DELETE, LABEL, |cx| -> EntryFuture { Box::pin(delete_entry(cx)) }).replaces_guest();
}
