//! Typed entries for the type function imports, part B: four slot `+4c`
//! handlers as typed entries marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Type function imports"):
//!
//! | Entry | Kernel | Guest calls |
//! |---|---|---|
//! | `ff5f0` `WEAPON_FUNCTION_IMPORT` | `sim_objects::weapon::import::weapon_import`, over [`Rt`] | `102070`, `10cf50`, `162b10`, `162b70` |
//! | `fbe70` `PROJECTILE_FUNCTION_IMPORT` | `sim_objects::projectile::import::projectile_import`, over [`Rt`] | none |
//! | `106d70` `DEVICE_FUNCTION_IMPORT` | `sim_objects::device::import::device_import`, over [`Rt`] | none |
//! | `11bd60` `MACHINE_FUNCTION_IMPORT` | `sim_objects::machine::import::machine_import`, over [`Rt`] | `1d3550` |
//!
//! Each is `(object: stack 0, name: stack 1, value out: stack 2, active
//! out: stack 3) -> al`; `ret 10`. The kernels read and write guest memory
//! directly, write the words retail pushes below the entry `ESP`, and make
//! their guest calls below that frame. The import dispatcher `108d90`
//! reaches all four through the descriptors' slot `+4c`, and the unit
//! import `c6b90` calls `ff5f0` directly; both reach these entries.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::device::import::device_import;
use sim_objects::machine::import::{self as machine, machine_import};
use sim_objects::projectile::import::projectile_import;
use sim_objects::weapon::import::{self as weapon, Saved, weapon_import};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

/// The label of the entries.
pub const LABEL: &str = "type function imports b: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 4] = [
    &points::WEAPON_FUNCTION_IMPORT,
    &points::PROJECTILE_FUNCTION_IMPORT,
    &points::DEVICE_FUNCTION_IMPORT,
    &points::MACHINE_FUNCTION_IMPORT,
];

/// The guest functions the kernels call.
pub const GUEST_CALLS: &[u32] = &[
    weapon::callee::TRIGGER_VALUE,
    weapon::callee::HELD_TEST,
    weapon::callee::MP_GATE,
    weapon::callee::MP_VALUE,
    machine::COMPONENT_IMPORT,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS], install };

/// The objects array's data pointer (`+44`).
const DATA: u32 = 0x44;

/// Guest memory over the entry's context, with the guest calls made below
/// the lowest frame entered.
pub(crate) struct Rt {
    cx: Cx,
    low: u32,
}

impl Rt {
    pub(crate) fn new(cx: &Cx) -> Self {
        Rt { cx: cx.clone(), low: cx.entry().esp }
    }

    fn word(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("type function imports: read {at:#x}: {e:?}"))
    }

    fn put(&mut self, at: u32, bytes: &[u8]) {
        self.cx.write(|m| m.write(at, bytes)).unwrap_or_else(|e| panic!("type function imports: write {at:#x}: {e:?}"));
    }
}

impl GuestMem for Rt {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("type function imports: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("type function imports: read {at:#x}: {e:?}"))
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
        logging::gap!(0, "type function imports: no kernel here asks d5b60 (object {:#x})", h.raw())
    }
    fn enter(&mut self, lowest: u32) {
        self.low = self.low.min(lowest);
    }
}

impl Callout for Rt {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        let reserve = self.cx.entry().esp.wrapping_sub(self.low);
        call(&self.cx, what, c.reserve(reserve)).await
    }
}

/// `ff5f0`; `ret 10`.
pub async fn weapon_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx);
    let saved = Saved { ebx: e.ebx, ebp: e.ebp, esi: e.esi, edi: e.edi };
    let eax = weapon_import(&mut rt, e.esp, saved).await;
    Ok(Ret::new(eax, 0x10))
}

/// `fbe70`; `ret 10`.
pub async fn projectile_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx);
    let eax = projectile_import(&mut rt, e.esp, e.ebx);
    Ok(Ret::new(eax, 0x10))
}

/// `106d70`; `ret 10`.
pub async fn device_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx);
    let eax = device_import(&mut rt, e.esp, e.ebx);
    Ok(Ret::new(eax, 0x10))
}

/// `11bd60`; `ret 10`.
pub async fn machine_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx);
    let eax = machine_import(&mut rt, e.esp, e.ebx, e.esi).await;
    Ok(Ret::new(eax, 0x10))
}

/// The four run no guest body: [`REPLACED`]'s guest code is left out of
/// the lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::WEAPON_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(weapon_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::PROJECTILE_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(projectile_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::DEVICE_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(device_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::MACHINE_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(machine_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
