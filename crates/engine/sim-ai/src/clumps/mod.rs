//! Clumps (lane 2): `268000` to `26c000`.

pub mod queries;
pub mod membership;
pub mod upkeep;

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::l2;
use crate::x;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[(0x268510, "clumps::clumps_update")];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// The next live clump after slot `last` (all ones for none yet), in slot order: retail's datum
/// iterator over the clump array's used bits.
fn next_clump(cx: &AiCx, last: i32) -> Option<Handle> {
    let mut i = last + 1;
    while i >= 0 && (i as u32) < cx.ai.clumps.high_water() {
        if let Some(h) = cx.ai.clumps.handle_at(i as u16) {
            return Some(h);
        }
        i += 1;
    }
    None
}

/// `268510` (no arguments): the clump maintenance, row 3's third system. A period is the tick rate
/// (`a`) and a tenth of it (`b`), each as `cvtsi2ss` and `fistp` make them. Every `b` ticks of the
/// tick count that is not a multiple of `a`, each live clump is aged: an active one (byte `+0x1c`) whose
/// age word (`+0x1e`) is the globals' dword `+0x18` is not aged but given the three passes `269870`,
/// `26a210` and `26b290` (the first such one only, in slot order) and its age cleared; any other
/// active one's age takes one more, and the largest age is kept in the globals' `+0x18` at the end;
/// an inactive one's age is cleared. At a multiple of `a` each active clump is handled (`268700`) and then `268840` runs.
/// A period of zero (a tick rate under ten) is retail's divide fault, and stops by name.
pub async fn clumps_update(cx: &mut AiCx<'_>) {
    let a = l2::ticks(cx, 1.0) as i16 as i32;
    // `[0x45dc68]` is 0.1.
    let b = l2::ticks(cx, f32::from_bits(0x3dcc_cccd)) as i16 as i32;
    let mut last = -1;
    while cx.ai.globals.enabled() != 0 {
        let Some(h) = next_clump(cx, last) else { break };
        last = i32::from(h.index());
        if l2::clump(cx.ai, h.raw()).active() != 0 {
            x::ai::clump_remove_dead_references(cx, h.raw()).await;
        }
    }
    let tick = cx.tick.tick as i32;
    if a == 0 {
        panic!("sim-ai: clumps (0x268510): the maintenance period is zero at a tick rate of {}", cx.tick.rate_hz);
    }
    if tick.wrapping_rem(a) == 0 {
        x::ai::clumps_update_state(cx).await;
        return;
    }
    if b == 0 {
        panic!("sim-ai: clumps (0x268510): the aging period is zero at a tick rate of {}", cx.tick.rate_hz);
    }
    if tick.wrapping_rem(b) != 0 {
        return;
    }
    let mut oldest: i16 = 0;
    let mut done = false;
    let mut last = -1;
    while cx.ai.globals.enabled() != 0 {
        let Some(h) = next_clump(cx, last) else { break };
        last = i32::from(h.index());
        let (active, age) = {
            let c = l2::clump(cx.ai, h.raw());
            (c.active(), c.o1e())
        };
        if active == 0 {
            l2::clump_mut(cx.ai, h.raw()).set_o1e(0);
            continue;
        }
        if i32::from(age) as u32 == cx.ai.globals.o18() && !done {
            x::ai::clump_update_perception(cx, h.raw()).await;
            x::ai::clump_refresh_props(cx, h.raw()).await;
            x::ai::clump_update_behavior_state(cx, h.raw()).await;
            l2::clump_mut(cx.ai, h.raw()).set_o1e(0);
            done = true;
            continue;
        }
        let next = age.wrapping_add(1);
        l2::clump_mut(cx.ai, h.raw()).set_o1e(next);
        if next > oldest {
            oldest = next;
        }
    }
    cx.ai.globals.set_o18(i32::from(oldest) as u32);
}

#[cfg(test)]
mod tests;
