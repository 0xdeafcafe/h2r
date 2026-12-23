//! Loading widget progress (0x2c52e7). The widget publishes a rate-limited
//! fraction at 0x509334. Its XMM0 return is the target before that limit.
//!
//! Retail paces the widget by the menu music fade length (`wigl +0x1c0`,
//! read by 0x235ca9): it limits each progress step (0x2c530c), weighs 30%
//! of the target by the fade (0x235ce6, called at 0x2c53e1), starts the
//! fade during a copy (0x235c8e) and holds the campaign start until the
//! fade ends (0x235cbf through 0x14a217, called at 0x2c54f8). With
//! `load.fast-fade` on ([`FAST_FADE`]) those four read [`paced`] instead:
//! the shorter of the scenario's length and [`FAST_FADE_MS`]. The menu
//! music's stop then fades over that length too
//! (`sim_bridge::sim_sound::entries::hasten_loop_stop`), not its track's
//! own fade-out.

mod cache;

use super::ui_overlay::shared_globals;
use sim_tags::generated::layout::Wigl;
use guest_layout::global::UI_MUSIC_STATE;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;
use sim_bridge::sim_sound::clock::system_time;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

const INITIAL: u32 = 0x0050_9330;
const FRACTION: u32 = 0x0050_9334;
const STAMP: u32 = 0x0050_9338;

/// The host feature: on by default; `H2_FEATURES=-load.fast-fade` paces
/// the widget by the scenario's fade, as retail does.
pub(super) const FAST_FADE: &str = "load.fast-fade";

/// The menu music fade the widget waits for with [`FAST_FADE`] on,
/// milliseconds: short, so the level starts as soon as it is loaded, but
/// a fade, not a cut.
pub(super) const FAST_FADE_MS: i32 = 500;

static FAST: AtomicBool = AtomicBool::new(false);

/// [`FAST_FADE`] as the build placed it.
pub(super) fn fast_fade() -> bool {
    FAST.load(Ordering::Relaxed)
}

/// The fade length the widget paces by: the scenario's (`span`), or with
/// `fast` the shorter of it and [`FAST_FADE_MS`].
pub(super) fn paced(span: i32, fast: bool) -> i32 {
    if fast && span > FAST_FADE_MS {
        FAST_FADE_MS
    } else {
        span
    }
}

/// The shared UI tag (`wigl`) as 0x148350 returns it, through the
/// overlay's lookup. Retain read faults.
fn wigl(m: &dyn GuestMemory) -> Result<Option<Wigl>, MemFault> {
    struct Read<'a>(&'a dyn GuestMemory, Cell<Option<MemFault>>);
    impl scene_extract::GuestRead for Read<'_> {
        fn read_u32(&self, at: u32) -> Option<u32> {
            self.0.u32(at).map_err(|e| self.1.set(Some(e))).ok()
        }
    }
    let reader = Read(m, Cell::new(None));
    shared_globals(&reader).ok_or_else(|| {
        reader.1.get().unwrap_or(MemFault {
            addr: u32::MAX,
            len: 4,
            write: false,
        })
    })
}

/// 0x235ca9 reads the music fade duration from the current scenario's wigl.
fn duration(m: &dyn GuestMemory) -> Result<i32, MemFault> {
    match wigl(m)? {
        None => Ok(0),
        Some(wigl) => m.i32(wigl.addr_of(Wigl::MUSIC_FADE_TIME)),
    }
}

/// With `fast`, the menu music's looping sound tag (`wigl +0x1bc`, read
/// by 0x235b46, the one the music controller starts and stops) and the
/// fade its stop takes instead of its track's: [`FAST_FADE_MS`], when that
/// is shorter than the scenario's fade. None when nothing is shortened.
pub(super) fn hastened_stop(m: &dyn GuestMemory, fast: bool) -> Result<Option<(u32, u32)>, MemFault> {
    let Some(wigl) = wigl(m)? else {
        return Ok(None);
    };
    let scenario = m.i32(wigl.addr_of(Wigl::MUSIC_FADE_TIME))?;
    let span = paced(scenario, fast);
    let tag = m.u32(wigl.addr_of(Wigl::LOOPING_SOUND))?;
    Ok((span != scenario && tag != u32::MAX).then_some((tag, span as u32)))
}

/// The estimated copy time left, and the fade length 0x235c4a compares it
/// with ([`paced`]).
pub(super) fn fade_estimate(m: &dyn GuestMemory, path: u32, fast: bool) -> Result<(i32, i32), MemFault> {
    let span = paced(duration(m)?, fast);
    Ok((cache::remaining_ms(m, path)?, span))
}

/// 0x235cbf on the music controller 0x54e7e0 (0x14a217's body): the music
/// is stopped (`+8` 0, no sound at `+0x10`) and more than the fade length
/// ([`paced`]) has passed since its stop (`+0x14`), compared unsigned as
/// its `cmp`/`sbb` do.
pub(super) fn fade_complete(m: &dyn GuestMemory, fast: bool) -> Result<bool, MemFault> {
    let music = UI_MUSIC_STATE.base;
    if m.u32(music + 8)? != 0 || m.u32(music + 0x10)? != u32::MAX {
        return Ok(false);
    }
    let span = paced(duration(m)?, fast);
    let elapsed = system_time(m)?.wrapping_sub(m.u32(music + 0x14)?);
    Ok((span as u32) < elapsed)
}

fn update(m: &mut dyn GuestMemory, raw: f32, fast: bool) -> Result<(f32, u32), MemFault> {
    let scenario = duration(m)?;
    let span = paced(scenario, fast) as f32;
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
        if paced(scenario, fast) != scenario {
            logging::info!(
                target: "loading",
                "load.fast-fade: the widget paces by a {FAST_FADE_MS} ms menu music fade, not the scenario's {scenario} ms; the level starts once loaded"
            );
        }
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
/// `fast` is [`FAST_FADE`]; off, every step is retail's.
pub(super) fn advance(m: &mut dyn GuestMemory, path: u32, fast: bool) -> Result<(f32, u32), MemFault> {
    let raw = cache::fraction(&*m, path)?;
    update(m, raw, fast)
}

pub(super) fn place(b: &mut hooks::Builder<'_>) {
    FAST.store(b.switches().feature(FAST_FADE, true), Ordering::Relaxed);
    b.raw()
        .implement(
            &points::UI_LOADING_PROGRESS,
            "campaign loading progress",
            |cpu, ctx, _| {
                let rt = std::sync::Arc::clone(ctx.runtime());
                let mut m = rt.memory();
                let path = m.u32(cpu.esp.wrapping_add(4))?;
                let (target, eax) = advance(&mut *m, path, fast_fade())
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
