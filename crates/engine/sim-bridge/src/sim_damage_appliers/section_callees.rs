//! `d72e0`, `d73c0`, `d6f90`, `d9e70`, `d9ff0`, `da860` and `d7ae0` as typed
//! entries over `sim_objects::damage::{area_test, state_tail, owner_chain}`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Area object tests",
//! "State change callees" and "Damage instance callees"). The kernels run
//! on [`Rt`] at the entry's `ESP`. Their only Rust callers are the kernels
//! `d74e0` (the first three), `da110` (the next three) and `d9b60`
//! (`d7ae0`), which run them directly; no lifted function calls them, so
//! the entries serve a guest call from elsewhere.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `badc0` lookup | `eax` object; stack: 3 | `eax` |
//! | `1df560` team | `ecx`, `esi` (high halves as retail left them) | `al` |
//! | `1e9700` difficulty | stack: 8 | `xmm0` |
//! | `30bf0` normalise | `eax` vector | none read |
//! | `1697c0` cast | stack: flags, start, delta, ignore, the record's `+18`, result | `al` |
//! | `baf80` root | `ecx` object | `eax` |
//! | `b8d30` marker | `ecx` with `cl` 0, `ebx` buffer; stack: object, marker, 1 | `ax` |
//! | `d6660` data | `edx` record; stack: what | none |
//! | `ba300` place | `eax` the record's `+1c`, `ecx` object | none |
//! | `d6c80` area pass | stack: record, all ones | none |
//! | `d6bc0` destroyed | stack: child | none |
//!
//! The perpendicular `11d000` is the Rust leaf
//! (`sim_objects::projectile_leaves::perpendicular`). `d6c80` and `d6bc0`
//! are typed entries over hosts of their own, not `Callout` kernels, so the
//! kernels reach them as guest calls.

use sim_objects::damage::{area_test, owner_chain, state_tail};

use super::callees::Rt;
use super::*;

/// The kernels' callees, for the lift's keep list.
pub(super) const AREA_TEST_CALLS: &[u32] = area_test::CALLS;
pub(super) const STATE_TAIL_CALLS: &[u32] = state_tail::CALLS;
pub(super) const OWNER_CHAIN_CALLS: &[u32] = owner_chain::CALLS;

/// `d72e0 (eax: object; stack: record) -> al`; `ret 4`.
pub(super) async fn test_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let record = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let hit = area_test::test(&mut rt, e.esp, e.eax, record).await;
    Ok(Ret::new(u32::from(hit), 4))
}

/// `d73c0 (esi: slot; stack: object, record) -> al`; `ret 8`.
pub(super) async fn mark_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, record) = (cx.arg(0)?, cx.arg(1)?);
    let mut rt = Rt::new(&cx, e.esp);
    let marked = area_test::mark(&mut rt, e.esp, e.esi, object, record).await;
    Ok(Ret::new(u32::from(marked), 8))
}

/// `d6f90 (ebx: object, esi: nearest; stack: record) -> eax`; `ret 4`.
pub(super) async fn blocked_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let record = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let eax = area_test::blocked(&mut rt, e.esp, e.ebx, e.esi, record).await;
    Ok(Ret::new(eax, 4))
}

/// `d9e70 (esi: owner, edi: object, ecx; stack: what, marker, byte)`;
/// `ret 0c`.
pub(super) async fn spawn_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (what, marker, byte) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    state_tail::spawn(&mut rt, e.esp, e.esi, e.edi, e.ecx, what, marker, byte as u8).await;
    Ok(Ret::new(0, 0x0c))
}

/// `d9ff0 (eax: object; stack: word)`; `ret 4`.
pub(super) async fn end_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let word = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    state_tail::end(&mut rt, e.esp, e.eax, word).await;
    Ok(Ret::new(0, 4))
}

/// `da860 (information, entry, word, mask)`; `ret 10`.
pub(super) async fn regions_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (info, entry, word, mask) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let mut rt = Rt::new(&cx, e.esp);
    state_tail::regions(&mut rt, e.esp, info, entry, word, mask);
    Ok(Ret::new(0, 0x10))
}

/// `d7ae0 (eax: object) -> eax`.
pub(super) async fn owner_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let mut rt = Rt::new(&cx, e.esp);
    let eax = owner_chain::owner_chain(&mut rt, e.esp, e.eax).await;
    Ok(Ret::new(eax, 0))
}

#[cfg(test)]
mod tests;
