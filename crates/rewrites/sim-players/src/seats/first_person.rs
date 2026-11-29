//! First-person animation blend state.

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
        if self.flags & 1 != 0 && self.duration == duration {
            return self;
        }
        let elapsed = if self.duration == 0 {
            1
        } else {
            let previous = i32::from(self.duration).max(1);
            let fraction = fp.div(from_int(i32::from(self.elapsed)), from_int(previous));
            let remaining = fp.mul(fraction, from_int(i32::from(duration) - 1));
            f32::from_bits(remaining) as i32 as i8
        };
        Self {
            elapsed,
            duration,
            flags: 1,
        }
    }

    pub fn accepts(self, seconds: f32, seconds_per_tick: f32) -> bool {
        matches!(
            seconds.partial_cmp(&self.time(seconds_per_tick)),
            Some(Ordering::Greater | Ordering::Equal)
        )
    }
}
