//! The command script leaves behind `cs_pause` (`0x277250`) and
//! `cs_move_in_direction` (`0x277120`): each fills in the current script's
//! command, and does nothing when no script is current.
use super::{Host, HostResult, NONE};
use hs::vm::fistp;

/// The record's kind word, parameter word, two reals and handle.
const KIND: u32 = 0x04;
const PARAMETER: u32 = 0x06;
const REAL: u32 = 0x08;
const BEARING: u32 = 0x0c;
const HANDLE: u32 = 0x28;
/// The kinds these store.
const PAUSE: u16 = 0;
const MOVE_IN_DIRECTION: u16 = 4;
/// The image's facing limits, in degrees: how far either side of straight
/// ahead still counts as ahead, and where each side ends.
const AHEAD_LIMIT: u32 = 0x0045_dfcc;
const RIGHT_LIMIT: u32 = 0x0045_dfc8;
const LEFT_LIMIT: u32 = 0x0045_dfc4;

/// What the two leaves need of the game.
pub trait CommandRecord {
    /// Store `bytes` at `at` in the current command script's record; false,
    /// storing nothing, when no script is current.
    fn command_store(&mut self, at: u32, bytes: &[u8]) -> HostResult<bool>;
    /// Game ticks a second.
    fn tick_rate(&mut self) -> HostResult<i16>;
    /// A constant of the image.
    fn constant(&mut self, at: u32) -> HostResult<u32>;
}

impl<H: Host + ?Sized> CommandRecord for H {
    fn command_store(&mut self, at: u32, bytes: &[u8]) -> HostResult<bool> {
        self.command_script_store(at, bytes)
    }

    fn tick_rate(&mut self) -> HostResult<i16> {
        self.ticks_per_second()
    }

    fn constant(&mut self, at: u32) -> HostResult<u32> {
        self.sound_word(at)
    }
}

/// Wait `seconds` (a real's bits), kept as a whole number of ticks.
pub fn pause<R: CommandRecord + ?Sized>(record: &mut R, seconds: u32) -> HostResult<()> {
    if !record.command_store(KIND, &PAUSE.to_le_bytes())? {
        return Ok(());
    }
    let ticks = f32::from(record.tick_rate()?) * f32::from_bits(seconds);
    let whole = fistp(ticks) as f32;
    record.command_store(REAL, &whole.to_bits().to_le_bytes())?;
    Ok(())
}

/// Move `distance` on `bearing` while facing `facing` degrees from it, all
/// reals' bits. The parameter word takes the facing's quarter: 0 ahead, 1
/// right, 2 left, 3 behind, and is left alone for a NaN.
pub fn move_in_direction<R: CommandRecord + ?Sized>(
    record: &mut R,
    bearing: u32,
    distance: u32,
    facing: u32,
) -> HostResult<()> {
    if !record.command_store(REAL, &distance.to_le_bytes())? {
        return Ok(());
    }
    record.command_store(KIND, &MOVE_IN_DIRECTION.to_le_bytes())?;
    record.command_store(HANDLE, &NONE.to_le_bytes())?;
    let facing = f32::from_bits(facing);
    let size = facing.abs();
    let ahead = f32::from_bits(record.constant(AHEAD_LIMIT)?);
    record.command_store(BEARING, &bearing.to_le_bytes())?;
    let quarter: u16 = if ahead >= size {
        0
    } else {
        let right = f32::from_bits(record.constant(RIGHT_LIMIT)?);
        if facing > 0.0 && right > facing {
            1
        } else if 0.0 > facing && facing > f32::from_bits(record.constant(LEFT_LIMIT)?) {
            2
        } else if size >= right {
            3
        } else {
            return Ok(());
        }
    };
    record.command_store(PARAMETER, &quarter.to_le_bytes())?;
    Ok(())
}
