//! Tick phase 21, `0x138eb0` (`script_globals_step` in the driver's
//! table): once the game is over, its after-game countdown falls, and when
//! it is first at or under `[0x45dc0c]` seconds the sound classes fade for
//! the end. A system over [`sim_game::over::State`] (docs/engine/sim-world.md,
//! "The phase stores"); this module is the retail layout. `E` is
//! `[0x4e6948]`: `E+0x1128` the game is over, `E+0x1129` the fade ran,
//! `E+0x112c` the ticks left. The fade's writes into the sound class rows
//! ([`super::sound_classes::end_fade`]) are a named seam into the sound
//! subsystem's memory.

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::over::{FadeInputs, State};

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

/// The phase's fields from the guest, into `state`.
pub fn import(m: &dyn GuestMemory, state: &mut State) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    state.finished = m.u8(e.wrapping_add(OVER))?;
    state.faded = m.u8(e.wrapping_add(FADED))?;
    state.after = m.i32(e.wrapping_add(LEFT))?;
    Ok(())
}

/// The phase's fields back into the guest.
pub fn scatter(m: &mut dyn GuestMemory, state: &State) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    m.set_u8(e.wrapping_add(OVER), state.finished)?;
    m.set_u8(e.wrapping_add(FADED), state.faded)?;
    m.set_i32(e.wrapping_add(LEFT), state.after)
}

/// What the phase reads from the game time and its constants: only when
/// the countdown is running and the fade has not run.
fn inputs(m: &dyn GuestMemory) -> Result<FadeInputs, MemFault> {
    let time = m.u32(TIME)?;
    Ok(FadeInputs {
        tick_length: m.f32(time.wrapping_add(4))?,
        fade_at: m.f32(FADE_AT)?,
    })
}

/// The phase on `m`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let mut state = sim_game::lock(&sim_game::GAME).over.clone();
    import(m, &mut state)?;
    if state.finished == 0 || state.after <= 0 {
        return Ok(());
    }
    let i = if state.faded == 0 {
        inputs(m)?
    } else {
        FadeInputs::default()
    };
    let due = state.fade(&i);
    scatter(m, &state)?;
    if due {
        super::sound_classes::end_fade(m)?;
        state.fade_done();
        scatter(m, &state)?;
    }
    sim_game::lock(&sim_game::GAME).over = state;
    Ok(())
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
    fn import_and_scatter_are_the_three_fields() {
        let g = guest(7, 1);
        let mut state = State::default();
        import(&g, &mut state).unwrap();
        assert_eq!((state.finished, state.faded, state.after), (1, 1, 7));
        let mut out = guest(0, 0);
        state.after = 3;
        scatter(&mut out, &state).unwrap();
        assert_eq!(
            (out.i32(E + LEFT).unwrap(), out.u8(E + FADED).unwrap()),
            (3, 1)
        );
    }

    #[test]
    fn not_over_does_nothing() {
        let mut g = guest(20, 0);
        g.put_u8(E + OVER, 0);
        step(&mut g).unwrap();
        assert_eq!(g.i32(E + LEFT).unwrap(), 20);
    }

    #[test]
    fn the_countdown_falls_and_the_fade_runs_once_through_the_seam() {
        assert_eq!(after(20, 0), (19, 0), "4.75 s left: no fade");
        assert_eq!(after(0, 0), (0, 0));
        assert_eq!(after(9, 0), (8, 1), "2 s left: at the threshold");
        assert_eq!(after(9, 1), (8, 1), "already faded");
    }

    #[test]
    fn a_nan_tick_length_never_fades() {
        let mut g = guest(5, 0);
        g.put_f32(T + 4, f32::NAN);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + FADED).unwrap(), 0);
    }
}
