//! First-person animation blend state.

pub mod block;

use std::cmp::Ordering;

use sim_core::det::{Fp, from_int};

use sim_world::Handle;

use crate::PlayersState;

/// The local player inputs to the first-person tick.
#[derive(Clone, Copy)]
pub struct LocalPlayer {
    pub unit: Handle,
    pub selection: i8,
}

impl LocalPlayer {
    pub fn from_store(players: &PlayersState, user: usize) -> Option<Self> {
        if players.globals.addr == 0 {
            return None;
        }
        let index = players.globals.record.local_users()[user];
        if index == u32::MAX {
            return None;
        }
        let handle = players.players.handle_at(index as u16)?;
        let player = players.players.get(handle)?;
        Some(Self {
            unit: Handle::from_raw(player.unit()),
            selection: player.state() as i8,
        })
    }

    /// Engine mode 2 uses the alternate model selections for the first two
    /// player states. All other selection bytes retain their signed value.
    pub fn model_selection(self, engine_mode: u32) -> i32 {
        if engine_mode == 2 && matches!(self.selection, 0 | 1) {
            return i32::from(self.selection) + 2;
        }
        i32::from(self.selection)
    }
}

/// Map the player model selection back to the weapon tag's variant index.
pub fn weapon_model_index(engine_mode: u32, selection: u32) -> u32 {
    if engine_mode == 2 && matches!(selection, 2 | 3) {
        selection - 2
    } else {
        selection
    }
}

/// `cvttss2si`: truncate toward zero; NaN and out-of-range values give the
/// integer indefinite.
fn truncate(value: f32) -> i32 {
    if value.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&value) {
        i32::MIN
    } else {
        value as i32
    }
}

/// The first-person palette's crossfade timer. Both tick counters are
/// signed in the retail arithmetic. The direction byte may also hold the
/// completion bit until the timer is restarted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PoseBlend {
    pub elapsed: i8,
    pub duration: i8,
    pub flags: u8,
}

impl PoseBlend {
    pub fn active(self) -> bool {
        self.duration != 0 && self.flags & 2 == 0
    }

    /// Remaining time on a forward blend, or elapsed time on a reverse blend.
    pub fn time(self, seconds_per_tick: f32) -> f32 {
        if self.duration == 0 {
            return 0.0;
        }
        let elapsed = i32::from(self.elapsed);
        let ticks = if self.flags & 1 != 0 {
            i32::from(self.duration) - elapsed
        } else {
            elapsed
        };
        let mut fp = Fp::guest(0x1f80);
        f32::from_bits(fp.mul(from_int(ticks), seconds_per_tick.to_bits()))
    }

    /// Rebase a forward blend to the new duration while preserving its progress.
    /// The tick's x87 control word rounds the duration to nearest, ties to even.
    pub fn restart_forward(self, seconds: f32, ticks_per_second: i16) -> Self {
        self.restart(seconds, ticks_per_second, true)
    }

    /// `0x1d9240(timer; seconds, forward in bl)`, `ret 4`: start or rebase
    /// the timer for `seconds` at `ticks_per_second` (the game time's
    /// `(i16) +2`).
    ///
    /// | Step | Guest |
    /// |---|---|
    /// | 1 | `ticks = seconds * ticks_per_second` (`mulss`), `fistp` under the tick's control word (round to nearest, ties to even), clamped to `1..=127`, less one: the duration |
    /// | 2 | a duration of 0 or less clears the timer: elapsed, duration and flags 0 |
    /// | 3 | a timer with a duration going the same way for the same duration is left as it is |
    /// | 4 | a timer with no duration starts at 1 going forward and at `duration - 1` going back |
    /// | 5 | otherwise it keeps its progress: `trunc(elapsed / max(old duration, 1) * (duration - 1))` (`cvttss2si`), under the new duration |
    ///
    /// The flags byte is rewritten to `forward as u8`: the completion bit
    /// does not survive a restart.
    pub fn restart(self, seconds: f32, ticks_per_second: i16, forward: bool) -> Self {
        let mut fp = Fp::guest(0x1f80);
        let ticks = fp.mul(from_int(i32::from(ticks_per_second)), seconds.to_bits());
        let rounded = f32::from_bits(ticks).round_ties_even();
        let duration = if rounded >= 2_147_483_648.0 {
            // Masked FISTP produces the integer indefinite outside its range.
            0
        } else {
            ((rounded as i32).clamp(1, 127) - 1) as i8
        };
        if duration == 0 {
            return Self {
                elapsed: 0,
                duration: 0,
                flags: 0,
            };
        }
        if self.duration != 0 && (self.flags & 1 != 0) == forward && self.duration == duration {
            return self;
        }
        let elapsed = if self.duration == 0 {
            if forward { 1 } else { duration - 1 }
        } else {
            let previous = i32::from(self.duration).max(1);
            let fraction = fp.div(from_int(i32::from(self.elapsed)), from_int(previous));
            let remaining = fp.mul(fraction, from_int(i32::from(duration) - 1));
            truncate(f32::from_bits(remaining)) as i8
        };
        Self {
            elapsed,
            duration,
            flags: u8::from(forward),
        }
    }

    pub fn accepts(self, seconds: f32, seconds_per_tick: f32) -> bool {
        matches!(
            seconds.partial_cmp(&self.time(seconds_per_tick)),
            Some(Ordering::Greater | Ordering::Equal)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blend(elapsed: i8, duration: i8, flags: u8) -> PoseBlend {
        PoseBlend { elapsed, duration, flags }
    }

    #[test]
    fn a_stopped_timer_starts_at_either_end() {
        let stopped = PoseBlend::default();
        assert_eq!(stopped.restart(1.0, 30, true), blend(1, 29, 1));
        assert_eq!(stopped.restart(1.0, 30, false), blend(28, 29, 0));
        assert_eq!(stopped.restart_forward(1.0, 30), blend(1, 29, 1));
    }

    #[test]
    fn a_duration_of_zero_clears_the_timer() {
        assert_eq!(blend(5, 29, 3).restart(0.0, 30, true), PoseBlend::default());
        assert_eq!(blend(5, 29, 1).restart(0.01, 30, false), PoseBlend::default());
        assert_eq!(blend(5, 29, 1).restart(-1.0, 30, true), PoseBlend::default());
        assert_eq!(blend(5, 29, 1).restart(f32::NAN, 30, true), PoseBlend::default());
        assert_eq!(blend(5, 29, 1).restart(1.0e30, 30, true), PoseBlend::default());
    }

    #[test]
    fn the_duration_is_clamped_and_rounds_to_even() {
        assert_eq!(PoseBlend::default().restart(10.0, 30, true).duration, 126);
        assert_eq!(PoseBlend::default().restart(2.5, 1, true).duration, 1);
        assert_eq!(PoseBlend::default().restart(3.5, 1, true).duration, 3);
        assert_eq!(PoseBlend::default().restart(1.5, 1, true).duration, 1);
    }

    #[test]
    fn the_same_direction_and_duration_is_left_alone() {
        let running = blend(5, 29, 1);
        assert_eq!(running.restart(1.0, 30, true), running);
        // The completion bit rides along until the timer is rebased.
        let finished = blend(29, 29, 3);
        assert_eq!(finished.restart(1.0, 30, true), finished);
        let back = blend(5, 29, 0);
        assert_eq!(back.restart(1.0, 30, false), back);
    }

    #[test]
    fn a_running_timer_keeps_its_progress() {
        assert_eq!(blend(10, 29, 1).restart(1.0, 30, false), blend(9, 29, 0));
        assert_eq!(blend(10, 29, 1).restart(0.5, 30, true), blend(4, 14, 1));
        assert_eq!(blend(10, 29, 3).restart(0.5, 30, true), blend(4, 14, 1));
        assert_eq!(blend(-3, 29, 0).restart(0.5, 30, false), blend(-1, 14, 0));
    }

    #[test]
    fn the_time_is_the_remaining_or_elapsed_ticks() {
        let dt = 1.0f32 / 30.0;
        assert_eq!(blend(5, 29, 1).time(dt), 24.0 * dt);
        assert_eq!(blend(5, 29, 0).time(dt), 5.0 * dt);
        assert_eq!(PoseBlend::default().time(dt), 0.0);
        assert!(blend(5, 29, 1).accepts(24.0 * dt, dt));
        assert!(!blend(5, 29, 1).accepts(23.0 * dt, dt));
    }
}
