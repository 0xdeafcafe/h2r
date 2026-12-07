//! The day/night cycle (docs/extensions/agent/agent-api-render-passes.md,
//! "The day/night cycle"): a render-only clock that walks the live sun round a
//! 24-hour day on the game's ticks. The `sun.cycle_period` (minutes of game
//! time a day takes; 0, the default: no cycle) and `sun.cycle_start` (the
//! hour it starts at) render params write it; [`crate::sun_live::direction`]
//! and [`crate::sun_live::scale`] read it. While it runs it wins over the
//! live sun's yaw, pitch and sweep (`render.sun`, the `sun_*` script
//! builtins); stopped, they draw as before.
//!
//! The day's shape ([`pose`]) is the one Studio's timeline draws: sunrise
//! at 06:00 due +x (yaw 0), noon at 12:00 overhead, sunset at 18:00 due -x
//! (yaw 180), the yaw linear in the hour and the pitch a sine, below the
//! horizon at night. Between 06:00 and 18:00 it is Studio's Sun strip's
//! time slider (`studio::play::sun::time_to_sun`) at `(hour - 6) / 12`.

use std::sync::Mutex;

use serde_json::{Value, json};

/// The hour the sun rises (on the horizon, yaw [`YAW_RISE`]).
pub const SUNRISE: f32 = 6.0;
/// The hour the sun sets (yaw [`YAW_SET`]).
pub const SUNSET: f32 = 18.0;
/// The yaw at sunrise and sunset (degrees, about z from +x).
pub const YAW_RISE: f32 = 0.0;
pub const YAW_SET: f32 = 180.0;
/// The pitch at sunrise and sunset, and at noon (degrees).
pub const PITCH_LOW: f32 = -10.0;
pub const PITCH_HIGH: f32 = 90.0;
/// The pitch span over which the sun's light fades in after sunrise and out
/// before sunset: none at [`PITCH_LOW`], full this many degrees above it.
pub const FADE_DEGREES: f32 = 12.0;

/// The sun at one hour of the day: yaw and pitch in degrees, and `light`,
/// the share of its strength (0 at night, 1 by day).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub yaw: f32,
    pub pitch: f32,
    pub light: f32,
}

/// The sun at `hour` (any number; wrapped to 0..24). The yaw runs linearly
/// at 15 degrees an hour from [`YAW_RISE`] at [`SUNRISE`] (wrapped to
/// 0..360); the pitch is [`PITCH_LOW`] plus a sine of amplitude
/// `PITCH_HIGH - PITCH_LOW` peaking at noon, held to -90..90.
pub fn pose(hour: f32) -> Pose {
    let h = if hour.is_finite() { hour.rem_euclid(24.0) } else { 12.0 };
    let t = (h - SUNRISE) / (SUNSET - SUNRISE);
    let yaw = (YAW_RISE + (YAW_SET - YAW_RISE) * t).rem_euclid(360.0);
    let pitch = (PITCH_LOW + (PITCH_HIGH - PITCH_LOW) * (std::f32::consts::PI * t).sin()).clamp(-90.0, 90.0);
    let k = ((pitch - PITCH_LOW) / FADE_DEGREES).clamp(0.0, 1.0);
    Pose { yaw, pitch, light: k * k * (3.0 - 2.0 * k) }
}

/// The hour a cycle that started at `start` stands at after `elapsed`
/// seconds of game time, a day taking `period_minutes`; a period of 0 or
/// less stands still at `start`. Wrapped to 0..24.
pub fn hour_at(start: f32, period_minutes: f32, elapsed: f32) -> f32 {
    let start = if start.is_finite() { start } else { 12.0 };
    if !(period_minutes.is_finite() && period_minutes > 0.0) {
        return start.rem_euclid(24.0);
    }
    (start + 24.0 * elapsed.max(0.0) / (period_minutes * 60.0)).rem_euclid(24.0)
}

/// The cycle's state: its period, the hour it stood at on tick `anchor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    /// Minutes of game time a day takes; 0: no cycle.
    pub period: f32,
    pub start: f32,
    pub anchor: u32,
}

impl Cycle {
    pub const fn new() -> Self {
        Self { period: 0.0, start: 12.0, anchor: 0 }
    }

    pub fn running(&self) -> bool {
        self.period > 0.0
    }

    /// The hour at game tick `now` (a tick before the anchor, as after a
    /// map change restarts the count, reads as the anchor).
    pub fn hour(&self, now: u32) -> f32 {
        let elapsed = now.saturating_sub(self.anchor) as f32 / crate::sun_live::TICKS_PER_SECOND;
        hour_at(self.start, self.period, elapsed)
    }

    /// A new period from tick `now`: a running cycle carries on from the
    /// hour it is at, so the sun does not jump. Not finite or 0 and below:
    /// off, standing at that hour.
    pub fn set_period(&mut self, minutes: f32, now: u32) {
        self.start = self.hour(now);
        self.anchor = now;
        self.period = if minutes.is_finite() && minutes > 0.0 { minutes } else { 0.0 };
    }

    /// The hour the cycle stands at from tick `now` (not finite: noon).
    pub fn set_start(&mut self, hour: f32, now: u32) {
        self.start = if hour.is_finite() { hour.rem_euclid(24.0) } else { 12.0 };
        self.anchor = now;
    }

    /// The sun at tick `now` while the cycle runs.
    pub fn pose_at(&self, now: u32) -> Option<Pose> {
        self.running().then(|| pose(self.hour(now)))
    }

    /// What `render.sun` answers as `cycle`.
    pub fn json(&self, now: u32) -> Value {
        json!({"running": self.running(), "period_minutes": self.period, "hour": self.hour(now)})
    }
}

impl Default for Cycle {
    fn default() -> Self {
        Self::new()
    }
}

static CYCLE: Mutex<Cycle> = Mutex::new(Cycle::new());

fn cycle() -> std::sync::MutexGuard<'static, Cycle> {
    CYCLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The `sun.cycle_period` param's setter: minutes a day takes (0: off).
pub fn set_period_minutes(minutes: f32) {
    let now = crate::sun_live::tick();
    cycle().set_period(minutes, now);
}

/// The `sun.cycle_start` param's setter: the hour (0 to 24) from now.
pub fn set_start_hour(hour: f32) {
    let now = crate::sun_live::tick();
    cycle().set_start(hour, now);
}

/// The sun now while the cycle runs, else `None`.
pub fn pose_now() -> Option<Pose> {
    let now = crate::sun_live::tick();
    let mut c = cycle();
    if now < c.anchor {
        // The game's tick count went back (a new map): carry on from here.
        let hour = c.hour(c.anchor);
        c.set_start(hour, now);
    }
    c.pose_at(now)
}

/// The cycle as `render.sun` answers it.
pub fn json_now() -> Value {
    cycle().json(crate::sun_live::tick())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_rises_peaks_and_sets_on_the_hours() {
        let p = pose(6.0);
        assert_eq!((p.yaw, p.pitch, p.light), (0.0, PITCH_LOW, 0.0));
        let p = pose(12.0);
        assert!((p.yaw - 90.0).abs() < 1e-4 && (p.pitch - PITCH_HIGH).abs() < 1e-4 && p.light == 1.0, "{p:?}");
        let p = pose(18.0);
        assert!((p.yaw - 180.0).abs() < 1e-4 && (p.pitch - PITCH_LOW).abs() < 1e-3, "{p:?}");
        let p = pose(0.0);
        assert!((p.yaw - 270.0).abs() < 1e-4 && p.pitch == -90.0 && p.light == 0.0, "{p:?}");
        assert_eq!(pose(24.0), pose(0.0));
        assert_eq!(pose(-6.0), pose(18.0));
    }

    #[test]
    fn the_cycle_walks_a_day_per_period_and_carries_on_when_retimed() {
        assert_eq!(hour_at(6.0, 0.0, 1000.0), 6.0);
        // 24 minutes a day: an hour a minute.
        assert!((hour_at(6.0, 24.0, 60.0) - 7.0).abs() < 1e-4);
        assert!((hour_at(23.0, 24.0, 120.0) - 1.0).abs() < 1e-4, "wraps past midnight");
        let mut c = Cycle::new();
        assert!(c.pose_at(100).is_none());
        c.set_start(6.0, 0);
        c.set_period(24.0, 0);
        let tick = (60.0 * crate::sun_live::TICKS_PER_SECOND) as u32;
        assert!((c.hour(tick) - 7.0).abs() < 1e-4);
        c.set_period(48.0, tick);
        assert!((c.hour(tick) - 7.0).abs() < 1e-4, "a new period keeps the hour");
        assert!((c.hour(tick * 3) - 8.0).abs() < 1e-4);
        c.set_period(0.0, tick * 3);
        assert!(c.pose_at(tick * 9).is_none());
        assert!((c.hour(tick * 9) - 8.0).abs() < 1e-4, "stopped, it stands");
    }
}
