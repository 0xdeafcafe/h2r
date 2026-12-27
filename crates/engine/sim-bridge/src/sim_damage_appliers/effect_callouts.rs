//! `dbfb0`, `dbc80`, `d8cb0` and `d9110` as typed entries over
//! `sim_objects::damage::{effects, body, shield_damage}`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Damage effect
//! callouts"). The kernels run on [`Rt`] at the entry's `ESP`.
//!
//! The Rust callers (`d5de0`, `d6800`, `d7b80`) still reach them as guest
//! calls, which these entries answer: `d8cb0` and `d9110` are the points
//! `BODY_DAMAGE` and `SHIELD_DAMAGE`, whose game-option hooks run around
//! the entries only on a guest call; `dbc80`'s kernel writes the entry
//! `ecx` where the stack probe left it, a word a Rust caller does not
//! hold.
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `d6660` data | `edx` record; stack: what | none |
//! | `d7b80` instance | `eax` record, `ecx` carry with last flag in `cl`, `esi` vector, stack: record, object, all ones three times, 0 | `eax` |
//! | `dbb40` levels | `eax` object | `eax` |
//! | `db810` regions | stack: object, index | `eax` |
//! | `1d1a20` record begin | `ebx` buffer; stack: record | none |
//! | `1d1b60` record end | `edi` record; stack: buffer | `eax` |
//! | `b7930` placement | `esi` placement; stack: what, object, 0 | none |
//! | `b9dd0` place | `eax` object, `esi` out | none |
//! | `ba1d0` orient | `eax` object, `ecx` out; stack: out | none |
//! | `b7b40` object new | stack: placement | `eax` |
//! | `1c3770` release | stack: object, 0 | none |
//! | `d5d20` norm | `eax` object; stack: word (`e-8` with its low byte set) | `xmm0` |
//! | `d5bc0` effect scale | `ecx`, `edx` the definition's `+40`, `+44`; stack: the row's `+10`, `+14` | `xmm0` |
//! | `b58c0` attach | stack: word, `0x40` | none |
//! | `1e9720` team rate | `eax` 1, `ecx` team | `xmm0` |
//! | `db110` object test | stack: object, 0, 0 | `al` |
//! | `d6800` depletion | stack: object, record `+8`, 1, the frame's flags `>> 10` | none |
//! | `1e4a10` actor definition | `ecx` the actor's `+54` | `eax` |
//! | `176780` effect | `edx` object, `ebx` record `+8`, `xmm0` 0; stack: effect, 0, 0, 0 | none |
//! | `d5d80` shield norm | `eax` object; stack: word (`e-8` with its low byte set) | `xmm0` |
//! | `188690` globals row | stack: the information's word `+cc` | `eax` |
//! | `d6a70` shield depleted | `edi` object | none |
//!
//! `d9020` and `db090` run inline in `d8cb0`'s kernel; `daaa0` is the Rust
//! `section::amount`.

use sim_objects::damage::{body, effects, shield_damage};

use super::callees::Rt;
use super::*;

/// The kernels' callees, for the lift's keep list.
pub(super) const EFFECTS_CALLS: &[u32] = effects::CALLS;
pub(super) const BODY_CALLS: &[u32] = body::CALLS;
pub(super) const SHIELD_CALLS: &[u32] = shield_damage::CALLS;

/// `dbfb0 (edi: object, esi: vector; stack: three flag bytes) -> eax`;
/// `ret 0c`.
pub(super) async fn pending_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let flags = [cx.arg(0)?, cx.arg(1)?, cx.arg(2)?];
    let mut rt = Rt::new(&cx, e.esp);
    let eax = effects::pending(&mut rt, e.esp, e.edi, e.esi, flags).await;
    Ok(Ret::new(eax, 0x0c))
}

/// `dbc80 (object, levels, regions) -> eax`; `ret 0c`.
pub(super) async fn section_effects_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, levels, regions) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    let eax = effects::section_effects(&mut rt, e.esp, e.ecx, object, levels, regions).await;
    Ok(Ret::new(eax, 0x0c))
}

/// `d8cb0 (edi: frame; stack: object, definition, record)`; `ret 0c`.
pub(super) async fn body_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, def, record) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?);
    let mut rt = Rt::new(&cx, e.esp);
    body::body_damage(&mut rt, e.esp, e.edi, object, def, record).await;
    Ok(Ret::new(0, 0x0c))
}

/// `d9110 (object, definition, record, frame)`; `ret 10`.
pub(super) async fn shield_entry(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (object, def, record, frame) = (cx.arg(0)?, cx.arg(1)?, cx.arg(2)?, cx.arg(3)?);
    let mut rt = Rt::new(&cx, e.esp);
    shield_damage::shield_damage(&mut rt, e.esp, object, def, record, frame).await;
    Ok(Ret::new(0, 0x10))
}

#[cfg(test)]
mod tests;
