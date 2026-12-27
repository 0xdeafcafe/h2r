//! Typed entries for the type function imports, part A, marked
//! `replaces_guest` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Function imports"):
//!
//! | Entry | Point | Kernel | Guest calls |
//! |---|---|---|---|
//! | `bcc20` | `BASE_OBJECT_IMPORT` | `sim_objects::base_import::base_import` | `b8bd0`, `bff60`, `c18e0`, `1588b0` |
//! | `c6b90` | `UNIT_FUNCTION_IMPORT` | `sim_objects::unit_import::unit_import` (`d1410` inline) | `d1210`, `ff5f0`, `1c6e30` |
//! | `d1410` | `UNIT_IMPORT_ANIMATION` | `sim_objects::unit_import::unit_animation` | `1c6e30` |
//! | `de3b0` | `BIPED_FUNCTION_IMPORT` | `sim_objects::biped_import::biped_import` | none |
//!
//! Each kernel reads and writes guest memory through `Rt` (the unit
//! callouts' host) and makes its guest calls at the `ESP` retail's call
//! gives, below the frame retail keeps. The slot `+4c` imports return `al`
//! (the unit's and biped's whole `eax` as retail leaves it); `d1410`
//! returns `xmm0`.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_objects::{base_import, biped_import, unit_import};

use crate::sim_units::kernels::Rt;
use crate::typed_entries::TypedEntries;

/// The label of the entries.
pub const LABEL: &str = "type function imports a: typed";

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 4] = [
    &points::BASE_OBJECT_IMPORT,
    &points::UNIT_FUNCTION_IMPORT,
    &points::UNIT_IMPORT_ANIMATION,
    &points::BIPED_FUNCTION_IMPORT,
];

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[base_import::GUEST_CALLS, unit_import::GUEST_CALLS],
    install,
};

/// `bcc20 (object, name, value, active) -> al`; `ret 10`.
pub async fn base_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, name, value, active) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let mut rt = Rt::new(&cx, e.esp);
    let al = base_import::base_import(&mut rt, e.esp, object, name, value, active, || {
        cx.calendar().expect("clock imports require the installed kernel calendar")
    }).await;
    Ok(Ret::new(u32::from(al), 16))
}

/// `c6b90 (object, name, value, active) -> al`; `ret 10`.
pub async fn unit_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, name, value, active) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let mut rt = Rt::new(&cx, e.esp);
    let eax = unit_import::unit_import(&mut rt, e.esp, object, name, value, active).await;
    Ok(Ret::new(eax, 16))
}

/// `d1410 (unit: eax) -> xmm0`; `ret`. `eax` is the caller's: no caller
/// reads what retail leaves there.
pub async fn animation_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let v = unit_import::unit_animation(&mut rt, e.esp, e.eax).await;
    Ok(Ret::new(e.eax, 0).with_xmm0(v))
}

/// `de3b0 (object, name, value, active) -> al`; `ret 10`.
pub async fn biped_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, name, value, active) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let mut rt = Rt::new(&cx, e.esp);
    let eax = biped_import::biped_import(&mut rt, e.esp, object, name, value, active);
    Ok(Ret::new(eax, 16))
}

/// The four run no guest body: [`REPLACED`]'s guest code is left out of
/// the lift.
pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::BASE_OBJECT_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(base_entry(cx)) }).replaces_guest();
    b.raw().implement_async(&points::UNIT_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(unit_entry(cx)) }).replaces_guest();
    b.raw()
        .implement_async(&points::UNIT_IMPORT_ANIMATION, LABEL, |cx| -> EntryFuture { Box::pin(animation_entry(cx)) })
        .replaces_guest();
    b.raw().implement_async(&points::BIPED_FUNCTION_IMPORT, LABEL, |cx| -> EntryFuture { Box::pin(biped_entry(cx)) }).replaces_guest();
}

#[cfg(test)]
mod tests;
