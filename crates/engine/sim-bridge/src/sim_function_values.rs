//! The function values' typed entries, marked `replaces_guest`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Function values"):
//!
//! | Entry | In | Out | Kernel |
//! |---|---|---|---|
//! | `108d90` OBJECT_FUNCTION_IMPORT | stack: object, name; `ebx` value, `edi` active; `ret 8` | `al`; `xmm0` 0 when no level answers | `functions::values::import` |
//! | `ba8c0` OBJECT_FUNCTION_EVALUATE | `eax` record; stack: object, value out; `ret 8` | `al`; `xmm0` the value stored | `functions::values::evaluate` |
//! | `be8e0` OBJECT_CHANGE_COLORS | stack: object; `ret 4` | `al` | `functions::values::change_colors` |
//! | `bab40` OBJECT_FUNCTION_VALUE | stack: object, name, value out; `ret c` | `al`; `xmm0` the value where retail leaves it there; `ecx` the entry's with the result byte on top | `functions::values::value` |
//!
//! Each kernel keeps its callees as guest calls made at retail's `esp`, so
//! the frame slots a callee writes through a pointer lie where retail keeps
//! them. `108d90` stays a guest call from `ba8c0` and `bab40`: a feature's
//! `before` hook on it (`h1_script_builtins::flashlight`) runs around this
//! entry through its chain. `bab40` answers an export a registered game
//! evaluates (flag bit 31) through the map's function library
//! (`engine::sim_objects::functions::library::native_export`) in place of
//! `ba8c0`; one the library declines is a gap logged once, and `ba8c0`
//! answers it from its Halo 2 header. `13bb90` and `131c20` stay lifted.
//!
//! [`TYPED`] is this module's row in `crate::typed_entries::ALL`.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Regs, Ret};
use guest_layout::{Datum, points};
use hooks::Builder;
use sim_objects::callout::Callout;
use sim_objects::damage::guest::GuestMem;
use sim_objects::functions::values::{self, Answer, NativeExports, addr};

use crate::callouts::call;
use crate::typed_entries::TypedEntries;

/// The label of the entries.
pub const LABEL: &str = "function values: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 4] = [
    &points::OBJECT_FUNCTION_VALUE,
    &points::OBJECT_FUNCTION_EVALUATE,
    &points::OBJECT_FUNCTION_IMPORT,
    &points::OBJECT_CHANGE_COLORS,
];

/// The guest functions the kernels call by address. `108d90`'s level
/// handlers are indirect (the type table's slot `+4c`), named in
/// [`LEVEL_IMPORTS`].
pub const GUEST_CALLS: &[u32] =
    &[addr::OVERRIDE, addr::IMPORT, addr::VALUE, addr::EVALUATE, addr::FUNCTION, addr::INTERPOLATE_RGB];

/// The slot `+4c` handlers `108d90` reaches through the type table: the
/// base, unit, biped, vehicle, weapon, projectile, device and machine
/// levels' imports.
pub const LEVEL_IMPORTS: &[u32] = &[
    points::BASE_OBJECT_IMPORT.base,
    points::UNIT_FUNCTION_IMPORT.base,
    points::BIPED_FUNCTION_IMPORT.base,
    points::VEHICLE_FUNCTION_IMPORT.base,
    points::WEAPON_FUNCTION_IMPORT.base,
    points::PROJECTILE_FUNCTION_IMPORT.base,
    points::DEVICE_FUNCTION_IMPORT.base,
    points::MACHINE_FUNCTION_IMPORT.base,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries { entries: &[(LABEL, &REPLACED)], calls: &[GUEST_CALLS, LEVEL_IMPORTS], install };

/// The objects array's data pointer (`+44`).
const DATA: u32 = 0x44;

/// Guest memory and guest calls over an entry's context. A call is made at
/// the reserve its kernel gives (retail's `esp` at that call).
pub(crate) struct Host {
    cx: Cx,
}

impl Host {
    pub(crate) fn new(cx: &Cx) -> Self {
        Host { cx: cx.clone() }
    }

    fn word(&self, at: u32) -> u32 {
        self.cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("function values: read {at:#x}: {e:?}"))
    }
}

impl GuestMem for Host {
    fn read_u8(&self, at: u32) -> u8 {
        self.cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("function values: read {at:#x}: {e:?}"))
    }
    fn read_u16(&self, at: u32) -> u16 {
        self.cx.read(|m| m.u16(at)).unwrap_or_else(|e| panic!("function values: read {at:#x}: {e:?}"))
    }
    fn read_u32(&self, at: u32) -> u32 {
        self.word(at)
    }
    fn write_u8(&mut self, at: u32, v: u8) {
        self.cx.write(|m| m.write(at, &[v])).unwrap_or_else(|e| panic!("function values: write {at:#x}: {e:?}"));
    }
    fn write_u16(&mut self, at: u32, v: u16) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("function values: write {at:#x}: {e:?}"));
    }
    fn write_u32(&mut self, at: u32, v: u32) {
        self.cx.write(|m| m.write(at, &v.to_le_bytes())).unwrap_or_else(|e| panic!("function values: write {at:#x}: {e:?}"));
    }
    fn header(&self, h: Datum) -> u32 {
        let data = self.word(self.word(points::OBJECTS.base).wrapping_add(DATA));
        data.wrapping_add((h.raw() & 0xffff).wrapping_mul(12))
    }
    fn definition(&self, tag: u32) -> u32 {
        self.word(self.word(points::TAG_ENTRIES.base).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
    }
    fn info(&mut self, h: Datum) -> u32 {
        logging::gap!(0, "function values: no kernel here asks d5b60 (object {:#x})", h.raw())
    }
    fn enter(&mut self, _lowest: u32) {}
}

impl Callout for Host {
    async fn call(&mut self, what: &'static str, c: GuestCall) -> Regs {
        call(&self.cx, what, c).await
    }
}

impl NativeExports for Host {
    fn native_export(&mut self, object: u32, body: u32, definition: u32, index: u32) -> Option<(u32, u8)> {
        use engine::sim_objects::functions::library;
        match self.cx.read(|m| library::native_export(m, object, body, definition, index)) {
            Ok(answer) => answer,
            Err(why) => logging::gap!(
                None,
                "function value bab40: a native export declined ({why}); ba8c0 answers it from its Halo 2 header"
            ),
        }
    }
}

fn ret(a: Answer, pop: u16) -> Ret {
    Ret { eax: a.eax, pop, esi: None, xmm0: a.xmm0, ecx: None, tail: None }
}

/// `108d90 (object: stack 0, name: stack 1, value: ebx, active: edi) -> al`; `ret 8`.
pub async fn import_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, name) = (cx.arg(0)?, cx.arg(1)?);
    let mut host = Host::new(&cx);
    let a = values::import(&mut host, Datum(object), name, e.ebx, e.edi).await;
    Ok(ret(a, 8))
}

/// `ba8c0 (record: eax, object: stack 0, value out: stack 1) -> al`; `ret 8`.
pub async fn evaluate_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, out) = (cx.arg(0)?, cx.arg(1)?);
    let mut host = Host::new(&cx);
    let a = values::evaluate(&mut host, e.esp, e.eax, Datum(object), out).await;
    Ok(ret(a, 8))
}

/// `bab40 (object: stack 0, name: stack 1, value out: stack 2) -> al`; `ret c`.
/// Retail pops its saved `ecx`, whose top byte is the result byte at
/// `esp - 1`: `ecx` is the entry's with that byte on top.
pub async fn value_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, name, out) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut host = Host::new(&cx);
    let a = values::value(&mut host, e.esp, object, name, out).await;
    let result = cx.read(|m| m.u8(e.esp.wrapping_sub(1)))?;
    Ok(ret(a, 0x0c).with_ecx((e.ecx & 0x00ff_ffff) | u32::from(result) << 24))
}

/// `be8e0 (object: stack 0) -> al`; `ret 4`.
pub async fn change_colors_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut host = Host::new(&cx);
    let a = values::change_colors(&mut host, e.esp, Datum(object)).await;
    Ok(ret(a, 4))
}

/// The four run no guest body: [`REPLACED`]'s guest code is left out of
/// the lift.
fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::OBJECT_FUNCTION_VALUE, LABEL, |cx| -> EntryFuture { Box::pin(value_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(import_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_FUNCTION_EVALUATE, LABEL, |cx| -> EntryFuture { Box::pin(evaluate_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::OBJECT_CHANGE_COLORS, LABEL, |cx| -> EntryFuture { Box::pin(change_colors_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
