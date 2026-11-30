//! The effect event clock's leaves as guest entries (docs/rewrites/sim-effects/effects-parts.md,
//! "The event clock"): the next event `0x179190`, the event start `0x1782a0`
//! and the particle systems' clock `0x17add0`. The kernels are
//! `sim_effects::event`, over the guest's memory; the update `0x1792b0`
//! (`engine::sim_effects::events`) reaches them through these points, and
//! so does every lifted caller (the effect's creation starts its first
//! event). None makes a guest call. The stream chooser `0x177c20` is the
//! kernels' own step; its address has no entry.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `179190` | stack 0: the effect's datum; `ret 4` | `eax` the event |
//! | `1782a0` | `edx` the effect's handle, `di` the event | `eax` as it was |
//! | `17add0` | `edx` the effect's datum | `eax` as it was |
//!
//! Retail leaves `ecx`, `edx`, the flags and `xmm0` to `xmm3` as the last
//! instruction did; no caller reads them, so they are not reproduced.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points;
use hooks::Builder;
use sim_effects::event;

/// The label of the entries.
pub const LABEL: &str = "effect event clock: typed";

/// `179190 (effect: stack 0) -> eax`.
pub async fn next_event_entry(cx: Cx) -> EntryResult {
    let effect = cx.arg(0)?;
    let next = cx.write(|m| event::next_event(m, effect))?;
    Ok(Ret::new(next, 4))
}

/// `1782a0 (edx: handle, di: event)`.
pub async fn start_event_entry(cx: Cx) -> EntryResult {
    let regs = cx.entry();
    cx.write(|m| event::start_event(m, regs.edx, regs.edi as u16 as i16))?;
    Ok(Ret::new(regs.eax, 0))
}

/// `17add0 (edx: the effect's datum)`.
pub async fn beams_entry(cx: Cx) -> EntryResult {
    let regs = cx.entry();
    cx.write(|m| event::beams(m, regs.edx))?;
    Ok(Ret::new(regs.eax, 0))
}

/// The points whose bodies these replace.
pub const REPLACED: [&points::Point; 3] =
    [&points::EFFECT_NEXT_EVENT, &points::EFFECT_START_EVENT, &points::EFFECT_EVENT_BEAMS];

pub(crate) fn install(b: &mut Builder) {
    b.raw()
        .implement_async(&points::EFFECT_NEXT_EVENT, LABEL, |cx| -> EntryFuture { Box::pin(next_event_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::EFFECT_START_EVENT, LABEL, |cx| -> EntryFuture { Box::pin(start_event_entry(cx)) })
        .replaces_guest();
    b.raw()
        .implement_async(&points::EFFECT_EVENT_BEAMS, LABEL, |cx| -> EntryFuture { Box::pin(beams_entry(cx)) })
        .replaces_guest();
}

#[cfg(test)]
mod tests;
