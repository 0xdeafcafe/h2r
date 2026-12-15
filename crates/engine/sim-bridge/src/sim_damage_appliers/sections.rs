//! `d9f70`, `da110`, `daaa0`, `dae60` and `d74e0` as typed entries over
//! `sim_objects::damage::{section, area_object}` (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Section states"). The kernels run on [`Rt`], the damage callees' host,
//! at the entry's `ESP`; the Rust callers (the update `d5de0`, the section
//! pass `d82e0`, the depletion `d6800`, the destruction `d6bc0` and the
//! area pass `d6c80`) run them directly, entered where their call would
//! have entered.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `ba690` regions | `eax` object, `ebx`, `edi`, `esi` three of `d9f70`'s slots; stack: the list's slot | the slots |
//! | `a8360` notice | `esi` object; stack: section, state, flag | none |
//! | `b58c0` attach | stack: word, `0x100` or `0x200` | none |
//! | `b9b90` replica settle | `edx` the body with `dl` 0; stack: object | none |
//! | `ba6f0` region state | stack: object, region, state, 0 | none |
//! | `d05c0` next child | `esi` iterator | `eax` |
//! | `b9c60` child release | `eax` child; stack: 0 | none |
//! | `d9d60` state effect | `eax` the flags `>> 20` (`al` bit 0), `ecx`, `edx` object; stack: effect, owner | none |
//! | `d9e70` spawn | `esi` owner, `edi` object; stack: two words, the information's byte `+11` | none |
//! | `100390`, `1003e0` barrel | `eax` weapon, `ecx` flag | none |
//! | `10d4e0` detached | `edx` object | none |
//! | `fc330` detonate | stack: object, 0, 0 | none |
//! | `db110` object test | stack: object, 0 or 1, 0 | `al` |
//! | `d6800` depletion | stack: object, owner, 1, 0 | none |
//! | `b9d20` root flag, `b8b70` announce, `bef30` wake | `eax` / `esi` object; stack: object, 1, 0, 0, 0 | `al` |
//! | `da860` regions | stack: information, entry, word, mask | none |
//! | `b7360`, the seat callback `[[0x467840]]`, `1e6980` request | `eax` child; stack: child, block; `eax` request, stack: two words | `al` |
//! | `d9ff0` end | `eax` object; stack: word | none |
//! | `d72e0` area test, `d73c0` mark | `eax` object; stack: record / `esi` byte; stack: object, record | `al` |
//! | `baff0` nearest | `eax` object, `ebx`, `edi` two vectors; stack: point | the vectors |
//! | `30bf0`, `322bd8`, `badc0` | `eax` vector / `st0` / `eax` object; stack: 3 | `xmm0` / `st0` / `eax` |
//! | `d6f90` blocked | `ebx` object, `esi` the nearest point; stack: record | `al` |
//! | `14de90`, `153d10`, `d7b80` | `eax` object / seven words / six words | `eax` / none / none |

use sim_objects::damage::{area_object, section};

use super::callees::Rt;
use super::*;

/// The section kernels' callees and the area kernel's, for the lift's keep
/// list.
pub(super) const CALLS: &[u32] = section::CALLS;
pub(super) const AREA_CALLS: &[u32] = area_object::CALLS;

/// `d9f70 (eax: section, ecx: state, edx: information; stack: object) ->
/// al`; `ret 4`.
pub(super) async fn check_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let object = cx.arg(0)?;
    let mut rt = Rt::new(&cx, e.esp);
    let ok = section::state_check(&mut rt, e.esp, e.eax, e.ecx, e.edx, object).await;
    Ok(Ret::new(u32::from(ok), 4))
}

/// `da110 (eax: state; information, object, owner, section, frame)`;
/// `ret 14`.
pub(super) async fn state_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (info, object, owner, index, frame) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?, cx.arg(4)?);
    let mut rt = Rt::new(&cx, e.esp);
    section::state(&mut rt, e.esp, e.eax, info, object, owner, index, frame).await;
    Ok(Ret::new(0, 0x14))
}

/// `daaa0 (information, object, owner, section, amount, frame)`; `ret 18`.
pub(super) async fn amount_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (info, object, owner, index) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let (amount, frame) = (f32::from_bits(cx.arg(4)?), cx.arg(5)?);
    let mut rt = Rt::new(&cx, e.esp);
    section::amount(&mut rt, e.esp, info, object, owner, index, amount, frame).await;
    Ok(Ret::new(0, 0x18))
}

/// `dae60 (information, object, owner, section, frame)`; `ret 14`.
pub(super) async fn effect_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (info, object, owner, index, frame) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?, cx.arg(4)?);
    let mut rt = Rt::new(&cx, e.esp);
    section::effect(&mut rt, e.esp, info, object, owner, index, frame).await;
    Ok(Ret::new(0, 0x14))
}

/// `d74e0 (record, object, walk)`; `ret 0c`.
pub(super) async fn area_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (record, object, walk) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    area_object::area_object(&mut rt, e.esp, record, object, walk).await;
    Ok(Ret::new(0, 0x0c))
}

/// Where a call with `args` stack arguments made below `low` enters: the
/// arguments and the return address beneath it.
pub(crate) fn entered_below(low: u32, args: u32) -> u32 {
    low.wrapping_sub(4 * args + 4)
}

#[cfg(test)]
mod tests;
