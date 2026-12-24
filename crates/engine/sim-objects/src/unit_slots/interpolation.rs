//! The animation interpolation state: the four-byte timer a unit's pose
//! keeps for its seat, blend, look and aim (`Pose` `+80`, `+88`, `+8c`,
//! `+90`), stepped by `set_status` (`1d9240`) and read as a ratio by
//! `get_ratio` (`1d9370`) and `get_time_remaining` (`1d9430`), transcribed
//! from `h2 disasm`.
//!
//! | Byte | Field | |
//! |---|---|---|
//! | `+0` | `elapsed` (`i8`) | ticks into the interpolation |
//! | `+1` | `duration` (`i8`) | 0: idle, the ratio is 0 |
//! | `+2` | [`Curve`] | `get_ratio` reads it; `set_status` never writes it |
//! | `+3` | `flags` | bit 0 forward |
//!
//! The kernels take plain values: [`Interpolation::ratio`] the curve
//! coefficients ([`Coefficients`]), [`Interpolation::set_status`] the game
//! time's ticks per second. [`read`], [`ratio_at`], [`set_status_at`] and
//! [`Coefficients::read`] are the guest edges. Retail's float steps are
//! scalar SSE over small integers and finite coefficients, so the `f32`
//! operations in retail's order give its results; the tick count's
//! `fistp` rounds under the game's x87 control word, through [`X87`].

use guest_layout::{GameTime, Off};
use sim_core::det::{Fp, X87, from_int};

use crate::damage::guest::{GuestMem, ONE};
use crate::fields::Fields;

use super::CONTROL_WORD;

/// `+0`: the ticks elapsed.
const ELAPSED: Off<i8> = Off::new(0);
/// `+1`: the duration in ticks, 0 when idle.
const DURATION: Off<i8> = Off::new(1);
/// `+2`: the curve.
const CURVE: Off<u8> = Off::new(2);
/// `+3`: bit 0 forward.
const FLAGS: Off<u8> = Off::new(3);

/// The `.rdata` coefficients of the eased curves.
pub mod global {
    /// `ease_in_ease_out` (`10e8e0`)'s `t^2` coefficient.
    pub const EASE_SQUARE: u32 = 0x0045_dbd4;
    /// `ease_in_ease_out`'s `t^3` coefficient.
    pub const EASE_CUBE: u32 = 0x0045_dc0c;
    /// `ease_in_ease_out_heavy` (`1d9670`)'s `t^3` coefficient.
    pub const HEAVY_CUBE: u32 = 0x0045_dc00;
    /// `ease_in_ease_out_heavy`'s `t^4` coefficient.
    pub const HEAVY_FOURTH: u32 = 0x0045_dbf8;
    /// `ease_in_ease_out_heavy`'s `t^5` coefficient.
    pub const HEAVY_FIFTH: u32 = 0x0045_dbfc;
}

/// How [`Interpolation::ratio`] shapes the linear ratio `t`: the curve
/// byte less one indexes a four-way table, anything else is linear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    Linear,
    /// 1: `ease_in_ease_out` (`10e8e0`), `a t^2 - b t^3`.
    EaseInOut,
    /// 2: `ease_in_ease_out_heavy` (`1d9670`), `e t^5 - d t^4 + c t^3`.
    EaseInOutHeavy,
    /// 3: `1 - (t - 1)^2`.
    EaseOut,
    /// 4: `1 - (1 - t)^3`.
    EaseOutCubic,
}

impl Curve {
    /// The curve byte: `movsx`, `dec`, then an unsigned `cmp 3`.
    pub fn of(byte: u8) -> Self {
        match byte {
            1 => Curve::EaseInOut,
            2 => Curve::EaseInOutHeavy,
            3 => Curve::EaseOut,
            4 => Curve::EaseOutCubic,
            _ => Curve::Linear,
        }
    }
}

/// The constants [`Interpolation::ratio`] reads: `one` (`[45dbc0]`) and the
/// eased curves' coefficients ([`global`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefficients {
    pub one: f32,
    pub ease_square: f32,
    pub ease_cube: f32,
    pub heavy_cube: f32,
    pub heavy_fourth: f32,
    pub heavy_fifth: f32,
}

impl Coefficients {
    /// The coefficients from the image.
    pub fn read<H: GuestMem + ?Sized>(h: &H) -> Self {
        Coefficients {
            one: h.f32_at(ONE),
            ease_square: h.f32_at(global::EASE_SQUARE),
            ease_cube: h.f32_at(global::EASE_CUBE),
            heavy_cube: h.f32_at(global::HEAVY_CUBE),
            heavy_fourth: h.f32_at(global::HEAVY_FOURTH),
            heavy_fifth: h.f32_at(global::HEAVY_FIFTH),
        }
    }
}

/// One interpolation state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interpolation {
    pub elapsed: i8,
    pub duration: i8,
    pub curve: u8,
    pub flags: u8,
}

/// `v` clamped to `[0, one]`: below zero is `+0`, above `one` is `one`.
fn clamp(v: f32, one: f32) -> f32 {
    if 0.0 > v {
        0.0
    } else if v > one {
        one
    } else {
        v
    }
}

/// The tick count to nearest, ties to even, as the game's x87 control
/// word rounds it (`fld dword; fistp dword`): NaN and out of range give the
/// integer indefinite.
fn nearest_ticks(ticks: f32) -> i32 {
    let f = X87::new(CONTROL_WORD);
    f.fist32(f.load32(ticks.to_bits()))
}

impl Interpolation {
    /// Whether a duration is running (the byte `+1` callers test as live).
    pub fn live(self) -> bool {
        self.duration != 0
    }

    /// Whether bit 0 of the flags is set.
    pub fn forward(self) -> bool {
        self.flags & 1 != 0
    }

    /// `get_ratio` (`1d9370 (eax state) -> xmm0`): 0 when idle; else
    /// `t = elapsed / max(duration, one)` shaped by the [`Curve`], clamped
    /// to `[0, one]` (the eased curves clamp their own result first).
    ///
    /// `t` is a small integer over one at least and the coefficients are
    /// finite, so no step meets a NaN or leaves the normal range and
    /// retail's scalar SSE gives the `f32` operations' results, in the
    /// order written.
    pub fn ratio(self, k: &Coefficients) -> f32 {
        if self.duration == 0 {
            return 0.0;
        }
        let one = k.one;
        let duration = f32::from(self.duration);
        let t = f32::from(self.elapsed) / if duration > one { duration } else { one };
        let shaped = match Curve::of(self.curve) {
            Curve::Linear => t,
            Curve::EaseInOut => clamp(t * t * k.ease_square - t * t * t * k.ease_cube, one),
            Curve::EaseInOutHeavy => {
                let cube = t * t * t;
                let fourth = cube * t;
                let fifth = fourth * t;
                clamp(fifth * k.heavy_fifth - fourth * k.heavy_fourth + cube * k.heavy_cube, one)
            }
            Curve::EaseOut => one - (t - one) * (t - one),
            Curve::EaseOutCubic => {
                let rest = one - t;
                one - rest * rest * rest
            }
        };
        clamp(shaped, one)
    }

    /// `get_time_remaining` (`1d9430 (ecx state; seconds per tick) -> xmm0`):
    /// 0 when idle, else the ticks left going forward (`duration - elapsed`)
    /// or the ticks elapsed going back, as seconds: the tick count (an
    /// integer, so exact) times `seconds_per_tick`, under the game's SSE
    /// control word.
    pub fn time_remaining(self, seconds_per_tick: f32) -> f32 {
        if self.duration == 0 {
            return 0.0;
        }
        let elapsed = i32::from(self.elapsed);
        let ticks = if self.forward() { i32::from(self.duration) - elapsed } else { elapsed };
        let mut fp = Fp::guest(0x1f80);
        f32::from_bits(fp.mul(from_int(ticks), seconds_per_tick.to_bits()))
    }

    /// `set_status` (`1d9240 (ecx state, bl forward; seconds)`; `ret 4`):
    /// start or rebase the state for `seconds` at `ticks_per_second`.
    ///
    /// | Step | Guest |
    /// |---|---|
    /// | 1 | `ticks_per_second * seconds`, to nearest ([`nearest_ticks`]), clamped to `1..=127`, less one: the duration |
    /// | 2 | a duration of 0 clears the state: elapsed, duration and flags 0 |
    /// | 3 | a running state going the same way for the same duration is left as it is |
    /// | 4 | an idle state starts at 1 forward, at `duration - 1` back |
    /// | 5 | a running state keeps its progress: `elapsed / max(old, 1) * (duration - 1)`, toward zero |
    ///
    /// The flags byte becomes `forward as u8`; the curve byte is kept. The
    /// progress is of small integers over one at least: its `f32` steps
    /// round as SSE rounds them, within the truncation's range, and the
    /// elapsed byte is the truncation's low byte.
    pub fn set_status(self, seconds: f32, ticks_per_second: i16, forward: bool) -> Self {
        let duration = (nearest_ticks(f32::from(ticks_per_second) * seconds).clamp(1, 127) - 1) as i8;
        if duration == 0 {
            return Interpolation { elapsed: 0, duration: 0, flags: 0, ..self };
        }
        if self.duration != 0 && self.forward() == forward && self.duration == duration {
            return self;
        }
        let elapsed = if self.duration == 0 {
            if forward { 1 } else { duration - 1 }
        } else {
            let old = f32::from(self.duration);
            let old = if old > 1.0 { old } else { 1.0 };
            // `cvttss2si`, then the low byte (`mov [ecx], al`).
            (f32::from(self.elapsed) / old * f32::from(duration - 1)) as i32 as i8
        };
        Interpolation { elapsed, duration, flags: u8::from(forward), ..self }
    }
}

/// The state at `at`.
pub fn read<H: GuestMem + ?Sized>(h: &H, at: u32) -> Interpolation {
    Interpolation {
        elapsed: h.field(at, ELAPSED),
        duration: h.field(at, DURATION),
        curve: h.field(at, CURVE),
        flags: h.field(at, FLAGS),
    }
}

/// `get_ratio` of the state at `at`.
pub fn ratio_at<H: GuestMem + ?Sized>(h: &H, at: u32) -> f32 {
    read(h, at).ratio(&Coefficients::read(h))
}

/// `set_status` of the state at `at`, at the game time's ticks per second
/// (`[[510c54] + 2]`). Retail writes elapsed, duration and flags on every
/// path but the untouched one, and never the curve; a state left as it
/// was is not written.
pub fn set_status_at<H: GuestMem + ?Sized>(h: &mut H, at: u32, seconds: f32, forward: bool) {
    let time = h.read_u32(guest_layout::global::GAME_TIME.base);
    let rate = h.field(time, GameTime::TICK_RATE);
    let old = read(h, at);
    let new = old.set_status(seconds, rate, forward);
    if new == old {
        return;
    }
    h.set_field(at, DURATION, new.duration);
    h.set_field(at, ELAPSED, new.elapsed);
    h.set_field(at, FLAGS, new.flags);
}

#[cfg(test)]
#[path = "interpolation_tests.rs"]
mod tests;
