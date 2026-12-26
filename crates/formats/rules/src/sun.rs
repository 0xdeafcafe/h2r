//! The match's clock: the hour the sun stands at and how fast it moves.
//! See docs/formats/rules/rules-world-api.md, "Time of day".
//!
//! Two things set one: the game type's settings (`time_of_day`,
//! `day_night`, `day_length`) and a script (`set_time_of_day`), whose clock
//! stands over the settings' until `reset_time_of_day()` or the round's
//! end. It is whole-number arithmetic over the game tick, so every machine
//! that knows the clock reads the same hour from it and none is sent the
//! time each tick.

use crate::caps::TICKS_PER_SECOND;
use crate::ty::fixed;

/// A whole day in 16.16 clock hours.
pub const DAY: i32 = 24 * fixed::ONE;
/// The fastest the sun moves either way, in clock hours a minute of play: a
/// day in twenty-four seconds.
pub const MAX_SPEED: i32 = 60 * fixed::ONE;
/// The minutes a day takes when the settings name an hour and no length: a
/// clock hour a minute.
pub const DAY_MINUTES: i32 = 24;
/// What `time_of_day()` reads when the match keeps the map's own light.
pub const AS_THE_MAP: i32 = -fixed::ONE;

const TICKS_A_MINUTE: i64 = 60 * TICKS_PER_SECOND as i64;

/// A clock: `hour` at game tick `since`, moving `speed` clock hours a minute
/// of play (both 16.16; a speed of 0 stands still).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sun {
    pub hour: i32,
    pub speed: i32,
    pub since: u32,
}

impl Sun {
    /// A clock at `hour` (0 to 24, 24 being midnight) from tick `since`, its
    /// speed held to [`MAX_SPEED`]; `None` for an hour outside the day.
    pub fn new(hour: i32, speed: i32, since: u32) -> Option<Sun> {
        (0..=DAY).contains(&hour).then(|| Sun {
            hour: hour % DAY,
            speed: speed.clamp(-MAX_SPEED, MAX_SPEED),
            since,
        })
    }

    /// The clock the game type's settings ask for, from the match's first
    /// tick: `hour` is `time_of_day` (0, the map's own light, has none),
    /// `moving` `day_night` and `minutes` `day_length` (0 is
    /// [`DAY_MINUTES`]).
    pub fn of_settings(hour: i32, moving: bool, minutes: i32) -> Option<Sun> {
        if !(1..=24).contains(&hour) {
            return None;
        }
        let speed = if moving { Self::speed_of(minutes) } else { 0 };
        Self::new(fixed::from_int(hour), speed, 0)
    }

    /// The speed of a day of `minutes` minutes of play, in 16.16 clock hours
    /// a minute.
    pub fn speed_of(minutes: i32) -> i32 {
        let minutes = if minutes > 0 { minutes } else { DAY_MINUTES };
        (DAY / minutes).min(MAX_SPEED)
    }

    /// Whether the fields are a clock [`Sun::new`] makes: what a saved state
    /// or a cue must hold.
    pub fn fits(&self) -> bool {
        (0..DAY).contains(&self.hour) && (-MAX_SPEED..=MAX_SPEED).contains(&self.speed)
    }

    /// The hour at game tick `tick`, 0 up to 24 (16.16). A tick before the
    /// clock's own reads its first hour.
    pub fn at(&self, tick: u32) -> i32 {
        let run = i64::from(self.speed) * i64::from(tick.saturating_sub(self.since)) / TICKS_A_MINUTE;
        (i64::from(self.hour) + run).rem_euclid(i64::from(DAY)) as i32
    }

    /// The same clock counted from `tick`.
    pub fn from(&self, tick: u32) -> Sun {
        Sun { hour: self.at(tick), speed: self.speed, since: tick }
    }

    /// The hour in clock hours, for a renderer.
    pub fn hours(&self, tick: u32) -> f32 {
        self.at(tick) as f32 / fixed::ONE as f32
    }

    /// The speed in clock hours a second of play, for a renderer.
    pub fn hours_a_second(&self) -> f32 {
        self.speed as f32 / fixed::ONE as f32 / 60.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i32 = fixed::ONE;

    #[test]
    fn a_still_clock_holds_its_hour_and_a_moving_one_runs_past_midnight() {
        let dusk = Sun::of_settings(19, false, 10).unwrap();
        assert_eq!((dusk.at(0), dusk.at(100_000)), (19 * H, 19 * H));
        // A 24-minute day is an hour a minute, 1800 ticks.
        let moving = Sun::of_settings(22, true, 0).unwrap();
        assert_eq!(moving.speed, H);
        assert_eq!((moving.at(1800), moving.at(3 * 1800)), (23 * H, H));
        // Ten minutes for a whole day comes back to the same hour.
        let quick = Sun::of_settings(6, true, 10).unwrap();
        assert!((quick.at(10 * 1800) - 6 * H).abs() < H / 1000);
        assert_eq!(moving.hours(1800), 23.0);
        assert!((moving.hours_a_second() - 1.0 / 60.0).abs() < 1e-6);
    }

    #[test]
    fn the_map_keeps_its_light_with_no_hour_set() {
        assert_eq!(Sun::of_settings(0, true, 10), None);
        assert_eq!(Sun::of_settings(25, false, 0), None);
        assert_eq!(Sun::of_settings(24, false, 0).unwrap().at(0), 0, "midnight is 0");
    }

    #[test]
    fn a_clock_is_held_to_the_day_and_the_fastest_speed() {
        assert_eq!(Sun::new(-1, 0, 0), None);
        assert_eq!(Sun::new(DAY + 1, 0, 0), None);
        let fast = Sun::new(DAY, i32::MAX, 5).unwrap();
        assert_eq!((fast.hour, fast.speed), (0, MAX_SPEED));
        assert!(fast.fits());
        assert!(!Sun { hour: DAY, ..fast }.fits() && !Sun { speed: MAX_SPEED + 1, ..fast }.fits());
        // Backwards, and over a very long match.
        let back = Sun::new(H, -H, 0).unwrap();
        assert_eq!(back.at(2 * 1800), 23 * H);
        assert!((0..DAY).contains(&fast.at(u32::MAX)));
    }

    #[test]
    fn counting_from_a_later_tick_keeps_the_hour() {
        let clock = Sun::of_settings(9, true, 48).unwrap();
        let later = clock.from(5000);
        for tick in [5000, 9000, 60_000] {
            assert!((later.at(tick) - clock.at(tick)).abs() <= 1, "tick {tick}");
        }
        assert_eq!(later.at(0), later.hour, "a tick before its own reads the first hour");
    }
}
