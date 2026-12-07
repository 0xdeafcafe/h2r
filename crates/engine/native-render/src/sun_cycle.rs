//! The day's shape Studio's Environment timeline draws
//! (docs/apps/studio/light-lens.md, "Environment"): sunrise at 06:00 due +x
//! (yaw 0), noon at 12:00 overhead, sunset at 18:00 due -x (yaw 180), the
//! yaw linear in the hour and the pitch a sine, below the horizon at night.
//! Between 06:00 and 18:00 it is Studio's Sun strip's time slider
//! (`studio::play::sun::time_to_sun`) at `(hour - 6) / 12`. The game's own
//! clock is `sun.time` on the map's world ([`crate::day_cycle`]).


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
    fn the_clock_walks_a_day_per_period() {
        assert_eq!(hour_at(6.0, 0.0, 1000.0), 6.0);
        // 24 minutes a day: an hour a minute.
        assert!((hour_at(6.0, 24.0, 60.0) - 7.0).abs() < 1e-4);
        assert!((hour_at(23.0, 24.0, 120.0) - 1.0).abs() < 1e-4, "wraps past midnight");
    }
}
