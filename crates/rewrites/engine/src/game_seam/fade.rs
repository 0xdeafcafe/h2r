//! Row 21's seam, `0x138eb0` (`script_globals_step` in the driver's table):
//! once the game is over, its after-game countdown falls, and when it is
//! first at or under `[0x45dc0c]` seconds the sound classes fade for the
//! end. The record is `sim_game::over::State`, imported and scattered with
//! row 20's ([`super::check`]). `E` is `[0x4e6948]`: `E+0x1128` the game is
//! over, `E+0x1129` the fade ran, `E+0x112c` the ticks left. The fade's
//! writes into the sound class rows ([`end_fade`]) are the row's callout
//! (`sim_game::rows::Callout::EndFade`), a named seam into the sound
//! subsystem's memory.

use guest_layout::memory::{GuestMemory, MemFault};

/// The row's guest entry.
pub const ENTRY: u32 = 0x0013_8eb0;
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::post_game::ENGINE;
/// `E+0x1128`: the game is over.
pub const OVER: u32 = 0x1128;
/// `E+0x1129`: the end fade ran.
pub const FADED: u32 = 0x1129;
/// `E+0x112c`: ticks left after the game's end.
pub const LEFT: u32 = 0x112c;
/// The game time pointer; `+4` is the tick length.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// Seconds left at which the end fade runs.
pub const FADE_AT: u32 = 0x0045_dc0c;

/// The end fade (`0x188cd0`): the sound classes' targets.
pub fn end_fade(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    crate::tick_phases::sound_classes::end_fade(m)
}
