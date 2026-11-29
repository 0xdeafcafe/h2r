//! Tick phase 21, `0x138eb0` (`script_globals_step` in the driver's
//! table), in Rust: once the game is over, its after-game countdown falls,
//! and when it is first at or under `[0x45dc0c]` seconds the sound classes
//! fade for the end ([`super::sound_classes::end_fade`]).
//!
//! The guest body, whole (`0x138eb0..0x138f07`). `E` is `[0x4e6948]`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `E+0x1128` clear, or `(i32) E+0x112c` at or under 0: return |
//! | 2 | `E+0x112c` falls by 1; `E+0x1129` set: return |
//! | 3 | `(f32) left * [[0x510c54] + 4]` (the tick length) over `[0x45dc0c]`, or unordered: return |
//! | 4 | `0x188cd0`, then `[E]+0x1129` = 1 (`E` read again) |

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_8eb0;
/// The phase and its callees call nothing in the guest.
pub const GUEST_CALLS: &[u32] = &[];
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::post_game::ENGINE;
/// `E+0x1128`: the game is over.
const OVER: u32 = 0x1128;
/// `E+0x1129`: the end fade ran.
const FADED: u32 = 0x1129;
/// `E+0x112c`: ticks left after the game's end.
const LEFT: u32 = 0x112c;
/// The game time pointer; `+4` is the tick length.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// Seconds left at which the end fade runs.
pub const FADE_AT: u32 = 0x0045_dc0c;

/// The phase on `m`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    if m.u8(e.wrapping_add(OVER))? == 0 {
        return Ok(());
    }
    let left = m.i32(e.wrapping_add(LEFT))?;
    if left <= 0 {
        return Ok(());
    }
    let faded = m.u8(e.wrapping_add(FADED))?;
    let left = left - 1;
    m.set_i32(e.wrapping_add(LEFT), left)?;
    if faded != 0 {
        return Ok(());
    }
    let time = m.u32(TIME)?;
    let at = m.f32(FADE_AT)?;
    let seconds = left as f32 * m.f32(time.wrapping_add(4))?;
    // `comiss at, seconds; jb`: on unless `at >= seconds`, ordered.
    if !(at >= seconds) {
        return Ok(());
    }
    super::sound_classes::end_fade(m)?;
    let e = m.u32(ENGINE)?;
    m.set_u8(e.wrapping_add(FADED), 1)
}

/// The phase in the driver.
pub async fn run(cx: &Cx, _reserve: u32) -> Result<(), EntryError> {
    cx.write(|m| step(m))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const E: u32 = 0x0063_0000;
    const T: u32 = 0x0063_2000;

    /// The game not over.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(ENGINE & !0xfff, 0x1000).map(E, 0x2000);
        g.put_u32(ENGINE, E);
    }

    /// Over, `left` ticks left, at 4 Hz, fading at 2 s; no game engine,
    /// so the fade itself writes nothing.
    fn guest(left: i32, faded: u8) -> FakeGuest {
        let mut g = FakeGuest::new();
        idle(&mut g);
        g.map(TIME & !0xfff, 0x1000)
            .map(T, 0x1000)
            .map(FADE_AT & !0xfff, 0x1000);
        g.map(crate::post_game::GAME & !0xfff, 0x1000)
            .map(crate::post_game::ENGINES & !0xfff, 0x1000);
        g.put_u32(crate::post_game::GAME, T);
        g.put_u32(TIME, T)
            .put_f32(T + 4, 0.25)
            .put_f32(FADE_AT, 2.0);
        g.put_u8(E + OVER, 1)
            .put_u32(E + LEFT, left as u32)
            .put_u8(E + FADED, faded);
        g
    }

    fn after(left: i32, faded: u8) -> (i32, u8) {
        let mut g = guest(left, faded);
        step(&mut g).unwrap();
        (g.i32(E + LEFT).unwrap(), g.u8(E + FADED).unwrap())
    }

    #[test]
    fn not_over_does_nothing() {
        let mut g = guest(20, 0);
        g.put_u8(E + OVER, 0);
        step(&mut g).unwrap();
        assert_eq!(g.i32(E + LEFT).unwrap(), 20);
    }

    #[test]
    fn the_countdown_falls_and_stops_at_zero() {
        assert_eq!(after(20, 0), (19, 0), "4.75 s left: no fade");
        assert_eq!(after(0, 0), (0, 0));
        assert_eq!(after(-3, 0), (-3, 0));
    }

    #[test]
    fn the_fade_runs_once_at_the_threshold() {
        assert_eq!(after(10, 0), (9, 0), "2.25 s left is over 2 s: 9 * 0.25");
        assert_eq!(after(9, 0), (8, 1), "2 s left: at the threshold");
        assert_eq!(after(9, 1), (8, 1), "already faded");
        assert_eq!(after(2, 0), (1, 1), "under the threshold");
    }

    #[test]
    fn a_nan_tick_length_never_fades() {
        let mut g = guest(5, 0);
        g.put_f32(T + 4, f32::NAN);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + FADED).unwrap(), 0);
    }
}
