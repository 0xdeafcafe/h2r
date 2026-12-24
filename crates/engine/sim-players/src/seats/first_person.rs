//! First-person animation blend state.

pub mod block;

use std::cmp::Ordering;

use sim_objects::unit_slots::interpolation::Interpolation;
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

/// The first-person palette's crossfade timer: the animation interpolation
/// state (`unit_slots::interpolation::Interpolation`) without its curve
/// byte, which the block never reads or writes. Both tick counters are
/// signed in the retail arithmetic. The direction byte may also hold the
/// completion bit until the timer is restarted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PoseBlend {
    pub elapsed: i8,
    pub duration: i8,
    pub flags: u8,
}

impl PoseBlend {
    /// The same bytes as the interpolation state, with the curve byte 0.
    fn state(self) -> Interpolation {
        Interpolation { elapsed: self.elapsed, duration: self.duration, curve: 0, flags: self.flags }
    }

    fn of_state(state: Interpolation) -> Self {
        Self { elapsed: state.elapsed, duration: state.duration, flags: state.flags }
    }

    pub fn active(self) -> bool {
        self.state().live() && self.flags & 2 == 0
    }

    /// `0x1d9430(timer; seconds per tick)`: remaining time on a forward
    /// blend, or elapsed time on a reverse blend
    /// (`Interpolation::time_remaining`).
    pub fn time(self, seconds_per_tick: f32) -> f32 {
        self.state().time_remaining(seconds_per_tick)
    }

    /// Rebase a forward blend to the new duration while preserving its progress.
    /// The tick's x87 control word rounds the duration to nearest, ties to even.
    pub fn restart_forward(self, seconds: f32, ticks_per_second: i16) -> Self {
        self.restart(seconds, ticks_per_second, true)
    }

    /// `0x1d9240(timer; seconds, forward in bl)`, `ret 4`: start or rebase
    /// the timer for `seconds` at `ticks_per_second` (the game time's
    /// `(i16) +2`), as `Interpolation::set_status` does for every state.
    ///
    /// | Step | Guest |
    /// |---|---|
    /// | 1 | `ticks = seconds * ticks_per_second` (`mulss`), `fistp` under the tick's control word (round to nearest, ties to even; NaN and out of range give the integer indefinite), clamped to `1..=127`, less one: the duration |
    /// | 2 | a duration of 0 or less clears the timer: elapsed, duration and flags 0 |
    /// | 3 | a timer with a duration going the same way for the same duration is left as it is |
    /// | 4 | a timer with no duration starts at 1 going forward and at `duration - 1` going back |
    /// | 5 | otherwise it keeps its progress: `trunc(elapsed / max(old duration, 1) * (duration - 1))` (`cvttss2si`), under the new duration |
    ///
    /// The flags byte is rewritten to `forward as u8`: the completion bit
    /// does not survive a restart.
    pub fn restart(self, seconds: f32, ticks_per_second: i16, forward: bool) -> Self {
        Self::of_state(self.state().set_status(seconds, ticks_per_second, forward))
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
    /// The timer's steps written out in the guest's own SSE arithmetic
    /// (`Fp` under the game's control word, `fistp` as round-to-even), as the
    /// block's timer was stepped before it shared `Interpolation`: the
    /// oracle the shared kernel is held to.
    mod reference {
        use sim_core::det::{Fp, from_int};

        use super::PoseBlend;

        pub fn restart(timer: PoseBlend, seconds: f32, ticks_per_second: i16, forward: bool) -> PoseBlend {
            let mut fp = Fp::guest(0x1f80);
            let ticks = fp.mul(from_int(i32::from(ticks_per_second)), seconds.to_bits());
            let rounded = f32::from_bits(ticks).round_ties_even();
            let duration = if rounded >= 2_147_483_648.0 { 0 } else { ((rounded as i32).clamp(1, 127) - 1) as i8 };
            if duration == 0 {
                return PoseBlend::default();
            }
            if timer.duration != 0 && (timer.flags & 1 != 0) == forward && timer.duration == duration {
                return timer;
            }
            let elapsed = if timer.duration == 0 {
                if forward { 1 } else { duration - 1 }
            } else {
                let previous = i32::from(timer.duration).max(1);
                let fraction = fp.div(from_int(i32::from(timer.elapsed)), from_int(previous));
                let remaining = fp.mul(fraction, from_int(i32::from(duration) - 1));
                let value = f32::from_bits(remaining);
                let truncated = if value.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&value) {
                    i32::MIN
                } else {
                    value as i32
                };
                truncated as i8
            };
            PoseBlend { elapsed, duration, flags: u8::from(forward) }
        }

        pub fn time(timer: PoseBlend, seconds_per_tick: f32) -> f32 {
            if timer.duration == 0 {
                return 0.0;
            }
            let elapsed = i32::from(timer.elapsed);
            let ticks = if timer.flags & 1 != 0 { i32::from(timer.duration) - elapsed } else { elapsed };
            let mut fp = Fp::guest(0x1f80);
            f32::from_bits(fp.mul(from_int(ticks), seconds_per_tick.to_bits()))
        }
    }

    #[test]
    fn the_restart_is_the_interpolation_states_set_status_with_no_curve() {
        let started = blend(7, 29, 1).restart(0.5, 30, false);
        let shared = Interpolation { elapsed: 7, duration: 29, curve: 0, flags: 1 }.set_status(0.5, 30, false);
        assert_eq!(started, blend(shared.elapsed, shared.duration, shared.flags));
        assert_eq!(shared.curve, 0);
        // The curve byte of a state never leaves the timer's bytes.
        let curved = Interpolation { elapsed: 7, duration: 29, curve: 3, flags: 1 };
        assert_eq!(curved.set_status(0.5, 30, false).curve, 3);
        assert_eq!(blend(7, 29, 1).state().curve, 0);
    }

    #[test]
    fn the_restart_matches_the_guest_arithmetic_over_every_byte_pair() {
        let seconds = [
            0.0, -0.0, 0.01, 0.0166, 0.5, 1.0, 1.5, 2.5, 3.5, 4.2, 10.0, -1.0, 1.0e30, -1.0e30,
            f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MIN_POSITIVE,
        ];
        for elapsed in i8::MIN..=i8::MAX {
            for duration in [i8::MIN, -5, -1, 0, 1, 2, 29, 30, 126, 127] {
                for flags in [0u8, 1, 2, 3, 0x80] {
                    let timer = blend(elapsed, duration, flags);
                    for &s in &seconds {
                        for (rate, forward) in [(30, true), (30, false), (60, true), (1, false), (0, true), (-30, true)] {
                            assert_eq!(
                                timer.restart(s, rate, forward),
                                reference::restart(timer, s, rate, forward),
                                "{timer:?} {s} {rate} {forward}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_time_matches_the_guest_arithmetic_over_every_byte_pair() {
        for elapsed in i8::MIN..=i8::MAX {
            for duration in i8::MIN..=i8::MAX {
                for flags in [0u8, 1, 2, 3] {
                    let timer = blend(elapsed, duration, flags);
                    for dt in [1.0f32 / 30.0, 1.0 / 60.0, 0.0, 1.0] {
                        assert_eq!(
                            timer.time(dt).to_bits(),
                            reference::time(timer, dt).to_bits(),
                            "{timer:?} {dt}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_timer_is_active_while_it_runs_and_has_not_completed() {
        assert!(blend(5, 29, 1).active());
        assert!(blend(5, 29, 0).active());
        assert!(!blend(5, 29, 3).active());
        assert!(!blend(5, 0, 1).active());
        assert!(!PoseBlend::default().active());
    }
}
