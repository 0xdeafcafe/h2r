//! The game's clock: the tick count and the rate the tick runs at
//! (docs/engine/sim-world/sim-world-design.md, "Stores"). The driver's [`Tick`]
//! is the truth for a row's tick; the store keeps the last one a row saw, so
//! a save carries the clock and a restore resumes it.

use sim_world::{Reader, Record, RestoreError, Tick, Writer};

/// Default simulation frequency. Replay and host clocks can supply their own rate.
pub const TICK_RATE_HZ: u32 = 30;

/// Seconds per simulation step, rounded once at single precision.
pub fn tick_length(rate_hz: u32) -> f32 {
    1.0 / rate_hz as f32
}

/// The tick count and the rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// The tick the last row ran in.
    pub tick: u32,
    /// Ticks per second.
    pub rate_hz: u32,
}

impl Clock {
    /// The clock as of `t`.
    pub fn of(t: &Tick) -> Self {
        Self { tick: t.tick, rate_hz: t.rate_hz }
    }
}

impl Record for Clock {
    fn write(&self, w: &mut Writer) {
        w.u32(self.tick);
        w.u32(self.rate_hz);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self { tick: r.u32()?, rate_hz: r.u32()? })
    }
}

/// Read the signed game time without sampling the rate or advancing the clock.
/// The active clock may change between queries, so resolve it once per read.
pub fn game_time_get<S: TickSource>(source: &mut S) -> Result<i32, S::Error> {
    let clock = source.active_clock()?;
    Ok(source.tick_count(clock)? as i32)
}

/// Partial clock access for readers that only need the tick count.
pub trait TickSource {
    type Handle;
    type Error;

    fn active_clock(&mut self) -> Result<Self::Handle, Self::Error>;
    fn tick_count(&mut self, clock: Self::Handle) -> Result<u32, Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_round_trips_and_follows_the_tick() {
        let c = Clock::of(&Tick::new(7, 30));
        assert_eq!(c, Clock { tick: 7, rate_hz: 30 });
        let mut w = Writer::new();
        c.write(&mut w);
        let bytes = w.finish();
        assert_eq!(Clock::read(&mut Reader::new(&bytes)), Ok(c));
    }
}
