//! Loading widget progress (0x2c52e7). The widget publishes a rate-limited
//! fraction at 0x509334. Its XMM0 return is the target before that limit.

mod cache;

use super::ui_overlay::bitmaps::shared_globals;
use guest_layout::global::UI_MUSIC_STATE;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use sim_bridge::sim_sound::clock::system_time;
use std::cell::Cell;

const INITIAL: u32 = 0x0050_9330;
const FRACTION: u32 = 0x0050_9334;
const STAMP: u32 = 0x0050_9338;

/// 0x235ca9 reads the music fade duration from the current scenario's wigl.
/// Retain read faults when using the overlay's shared tag lookup.
fn duration(m: &dyn GuestMemory) -> Result<i32, MemFault> {
    struct Read<'a>(&'a dyn GuestMemory, Cell<Option<MemFault>>);
    impl scene_extract::GuestRead for Read<'_> {
        fn read_u32(&self, at: u32) -> Option<u32> {
            self.0.u32(at).map_err(|e| self.1.set(Some(e))).ok()
        }
    }
    let reader = Read(m, Cell::new(None));
    let tag = shared_globals(&reader).ok_or_else(|| {
        reader.1.get().unwrap_or(MemFault {
            addr: u32::MAX,
            len: 4,
            write: false,
        })
    })?;
    match tag {
        None | Some(0) => Ok(0),
        Some(wigl) => m.i32(wigl.wrapping_add(0x1c0)),
    }
}

pub(super) fn fade_estimate(m: &dyn GuestMemory, path: u32) -> Result<(i32, i32), MemFault> {
    let span = duration(m)?;
    Ok((cache::remaining_ms(m, path)?, span))
}

fn update(m: &mut dyn GuestMemory, raw: f32) -> Result<(f32, u32), MemFault> {
    let span = duration(m)? as f32;
    let now = system_time(m)?;
    let elapsed = now.wrapping_sub(m.u32(STAMP)?);
    m.set_u32(STAMP, now)?;
    // This division is x87. The music fraction below rounds elapsed to
    // single precision first (0x235d2e), then divides with SSE.
    let step = if span > 0.0 {
        (f64::from(elapsed) / f64::from(span)) as f32
    } else {
        1.0
    };
    let mut initial = m.f32(INITIAL)?;
    if initial < 0.0 {
        initial = raw;
        m.set_f32(INITIAL, initial)?;
    }
    let left = 1.0 - initial;
    let normalized = if left <= 0.001 {
        1.0
    } else {
        let clipped = if initial > raw {
            initial
        } else if raw > 1.0 {
            1.0
        } else {
            raw
        };
        ((clipped - initial) / left).clamp(0.0, 1.0)
    };
    let music = UI_MUSIC_STATE.base;
    let (music_fraction, eax) = if m.u32(music + 8)? == 0 && m.u32(music + 0x10)? == u32::MAX {
        let elapsed = system_time(m)?.wrapping_sub(m.u32(music + 0x14)?);
        (
            if span > 1.0 {
                (elapsed as f32 / span).clamp(0.0, 1.0)
            } else {
                0.0
            },
            elapsed,
        )
    } else {
        (0.0, now)
    };
    let target = 0.3 * music_fraction + 0.7 * normalized;
    let shown = m.f32(FRACTION)?;
    if target >= shown {
        m.set_f32(FRACTION, target.min(shown + step))?;
    }
    Ok((target, eax))
}

/// One tick of 0x2c52e7 for the scenario path at `path`: the published
/// fraction advances and the pre-limit target and EAX are returned.
pub(super) fn advance(m: &mut dyn GuestMemory, path: u32) -> Result<(f32, u32), MemFault> {
    let raw = cache::fraction(&*m, path)?;
    update(m, raw)
}

pub(super) fn place(b: &mut hooks::Builder<'_>) {
    b.raw()
        .implement(
            &points::UI_LOADING_PROGRESS,
            "campaign loading progress",
            |cpu, ctx, _| {
                let rt = std::sync::Arc::clone(ctx.runtime());
                let mut m = rt.memory();
                let path = m.u32(cpu.esp.wrapping_add(4))?;
                let (target, eax) = advance(&mut *m, path)
                    .map_err(|e| runtime::GuestFault {
                        addr: e.addr,
                        len: e.len as usize,
                        access: if e.write {
                            runtime::guest::Access::Write
                        } else {
                            runtime::guest::Access::Read
                        },
                        reason: runtime::guest::FaultReason::Unmapped,
                    })?;
                cpu.eax = eax;
                cpu.xmm[0] = u128::from(target.to_bits()).to_le_bytes();
                m.ret(cpu, 4)
            },
        )
        .replaces_guest();
}

#[cfg(test)]
mod tests;
