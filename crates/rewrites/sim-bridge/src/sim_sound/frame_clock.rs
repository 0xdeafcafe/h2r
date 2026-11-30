//! The sound clock outside gameplay ticks
//! (docs/rewrites/sim-sound/sound-instances.md, "Frames without a tick").
//!
//! Retail steps the sounds in the frame service (`0x125b40`: the loops
//! `0x21b0e0`, the ends `0x1290d0`), so a loading screen and a menu whose
//! game time is not running still start and end sounds. The table steps in
//! the tick's sound phase, and the tick number only moves while game time
//! runs. In a frame with no running game time the clock adds the wall time
//! elapsed (the kernel's tick count, as `0x1269f0` reads it) in ticks to the
//! game's tick number, so starts, ends and the loops' segments advance and
//! the frame service runs the phase.
//!
//! The offset is wall-driven, so it only exists while no game runs. It is
//! zero while game time runs once the table holds nothing the offset
//! stamped, so a recorded run's table hashes the same on every host.

use std::sync::Mutex;

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points;

use super::clock::system_time;

/// The sim's tick rate.
pub const TICKS_PER_SECOND: u64 = 30;

/// The ticks added to the game's tick number, and the wall time between.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameClock {
    offset: u32,
    /// Milliseconds times the tick rate not yet a whole tick.
    carry: u64,
    last_ms: Option<u32>,
}

impl FrameClock {
    pub const fn new() -> Self {
        Self { offset: 0, carry: 0, last_ms: None }
    }

    /// The ticks added to the game's tick number.
    pub fn offset(&self) -> u32 {
        self.offset
    }

    /// A frame at `now_ms`. The wall time since the last frame is added
    /// when `accrues` (no game time running, sound not paused); either way
    /// the frame is the next one's start.
    pub fn advance(&mut self, now_ms: u32, accrues: bool) {
        let last = self.last_ms.replace(now_ms);
        let Some(last) = last.filter(|_| accrues) else {
            self.carry = 0;
            return;
        };
        self.carry += u64::from(now_ms.wrapping_sub(last)) * TICKS_PER_SECOND;
        self.offset = self.offset.wrapping_add((self.carry / 1000) as u32);
        self.carry %= 1000;
    }

    /// Game time runs and nothing holds a stamp: back to the game's ticks.
    pub fn settle(&mut self) {
        self.offset = 0;
        self.carry = 0;
    }
}

static CLOCK: Mutex<FrameClock> = Mutex::new(FrameClock::new());

fn lock() -> std::sync::MutexGuard<'static, FrameClock> {
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The ticks the frame clock adds to the game's tick number now.
pub fn offset() -> u32 {
    lock().offset()
}

/// The offset set to `ticks` with no wall time pending: the state a
/// recorded tick had (the parity oracle's, `parity_trace::Tick::frame_offset`).
pub fn set_offset(ticks: u32) {
    let mut c = lock();
    c.offset = ticks;
    c.carry = 0;
}

/// Back to zero, with no frame seen (a fresh run).
pub fn reset() {
    *lock() = FrameClock::new();
}

/// Game time runs: its record is initialised (`+0`) and not paused (`+1`
/// is the paused byte: `0x18fa3c` sets it with the sound pause
/// `0x125a90(0)`, `0x1482db` clears it with the resume `0x125a90(1)`, and
/// `0x146840` is the paused test that `0x125b98` and `levels::mix_frame`
/// make).
pub fn game_running(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let game_time = m.u32(points::GAME_TIME.base)?;
    Ok(m.u8(game_time)? != 0 && m.u8(game_time.wrapping_add(1))? == 0)
}

/// One sound service frame. Returns true when the frame is outside game
/// time and the sound clock is not paused: the service then runs the sound
/// phase itself, as retail's frame did. `silent` is whether the table holds
/// no sound, loop or start.
pub fn frame(m: &dyn GuestMemory, silent: bool) -> Result<bool, MemFault> {
    let now = system_time(m)?;
    let globals = m.u32(points::SOUND_GLOBALS.base)?;
    let paused = globals != 0 && m.u8(globals.wrapping_add(0x7b))? != 0;
    let running = game_running(m)?;
    let mut clock = lock();
    if running {
        clock.advance(now, false);
        if silent {
            clock.settle();
        }
        return Ok(false);
    }
    clock.advance(now, !paused);
    Ok(!paused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn wall_time_adds_whole_ticks_and_keeps_the_rest() {
        let mut c = FrameClock::new();
        c.advance(1000, true);
        assert_eq!(c.offset(), 0, "the first frame only starts the clock");
        c.advance(1016, true);
        c.advance(1033, true);
        assert_eq!(c.offset(), 0, "33 ms is under one tick (33.3 ms)");
        c.advance(1034, true);
        assert_eq!(c.offset(), 1);
        c.advance(2034, true);
        assert_eq!(c.offset(), 31, "a second is 30 ticks");
    }

    #[test]
    fn a_frame_that_does_not_accrue_adds_nothing_and_restarts_the_clock() {
        let mut c = FrameClock::new();
        c.advance(0, true);
        c.advance(500, false);
        assert_eq!(c.offset(), 0);
        c.advance(533, true);
        assert_eq!(c.offset(), 0, "the paused half second is not added");
        c.advance(600, true);
        assert_eq!(c.offset(), 3, "500 to 600 ms is three ticks");
    }

    #[test]
    fn the_offset_settles_to_the_games_ticks() {
        let mut c = FrameClock::new();
        c.advance(0, true);
        c.advance(3000, true);
        assert_eq!(c.offset(), 90);
        c.settle();
        assert_eq!(c, FrameClock { last_ms: Some(3000), ..FrameClock::new() });
    }

    const GAME_TIME: u32 = 0x0060_0000;
    const KE_TICK: u32 = 0x0070_0000;
    const GLOBALS: u32 = 0x0071_0000;

    fn world(running: bool, paused: bool, ms: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u32(points::GAME_TIME.base, GAME_TIME)
            .put_u8(GAME_TIME, u8::from(running))
            .put_u8(GAME_TIME + 1, 0)
            .put_u32(super::super::clock::TICK_COUNT_IMPORT, KE_TICK)
            .put_u32(KE_TICK, ms)
            .put_u32(points::SOUND_GLOBALS.base, GLOBALS)
            .put_u8(GLOBALS + 0x7b, u8::from(paused));
        g
    }

    /// Byte 1 is the paused byte: gameplay has it clear. Read as "running",
    /// every gameplay frame moved the sound clock on wall time and ran the
    /// phase a second time, which freed live loops and silenced the game.
    #[test]
    fn game_time_runs_while_its_paused_byte_is_clear() {
        let mut g = world(true, false, 0);
        assert_eq!(game_running(&g), Ok(true));
        g.put_u8(GAME_TIME + 1, 1);
        assert_eq!(game_running(&g), Ok(false), "paused game time");
        g.put_u8(GAME_TIME, 0).put_u8(GAME_TIME + 1, 0);
        assert_eq!(game_running(&g), Ok(false), "no game time");
    }

    /// Menus and loading run no game time: the frame runs the phase and
    /// the clock moves, the case that left the menu and the loading screen
    /// silent. The global clock is this test's alone.
    #[test]
    fn a_frame_with_no_running_game_time_runs_the_phase_and_moves_the_clock() {
        reset();
        assert_eq!(frame(&world(false, false, 10_000), false), Ok(true));
        assert_eq!(frame(&world(false, false, 10_100), false), Ok(true));
        assert_eq!(offset(), 3, "100 ms is three ticks");
        assert_eq!(frame(&world(false, true, 10_300), false), Ok(false), "a paused sound clock holds");
        assert_eq!(offset(), 3);
        assert_eq!(frame(&world(true, false, 10_400), false), Ok(false), "game time's own tick runs the phase");
        assert_eq!(offset(), 3, "a sound the offset stamped keeps it");
        assert_eq!(frame(&world(true, false, 10_500), true), Ok(false));
        assert_eq!(offset(), 0, "an empty table goes back to the game's ticks");
        reset();
    }
}
