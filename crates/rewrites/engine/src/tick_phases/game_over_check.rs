//! Tick phase 20, `0x138e40` (`game_over_check`): on a host or single
//! machine, the game-over flag follows the players' globals; when it is
//! first set its countdown starts and the save-gate counter steps
//! (`0x123ed0`); when the countdown runs out the end byte `0x547f6f` is
//! set. A system over [`sim_game::over::State`] (docs/engine/sim-world.md,
//! "The phase stores"); this module is the retail layout: [`inputs`] reads
//! what other subsystems own, [`import`] and [`scatter`] move the phase's
//! fields. `E` is `[0x4e6948]`, `P` is `[0x4e8c20]`:
//!
//! | Field | Guest |
//! |---|---|
//! | `over`, `left` | `E+0x1121`, `E+0x1124` |
//! | `ended` | `0x547f6f` |
//! | gate on, armed, slot, count | `0x4e3b62`, `0x4e3b63`, `0x4e3b64`, `0x4e607c` |
//!
//! It calls nothing in the guest.

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::over::{CheckInputs, State};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_8e40;
/// Nothing: every callee is ported.
pub const GUEST_CALLS: &[u32] = &[];
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::post_game::ENGINE;
/// The players' globals pointer.
pub const PLAYERS: u32 = 0x004e_8c20;
/// The game time pointer.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// `E+0x1121`: the game is over.
pub const OVER: u32 = 0x1121;
/// `E+0x1124`: ticks left in the after-game countdown.
pub const LEFT: u32 = 0x1124;
/// The countdown's length in seconds.
pub const COUNTDOWN_SECONDS: u32 = 0x0045_dbf0;
/// The byte set when the countdown runs out.
pub const ENDED: u32 = 0x0054_7f6f;
/// `0x1388a0`'s byte.
pub const HELD: u32 = 0x004f_55e7;
/// `0x123ed0`'s globals.
pub const GATE_ON: u32 = 0x004e_3b62;
pub const GATE_ARMED: u32 = 0x004e_3b63;
pub const GATE_SLOT: u32 = 0x004e_3b64;
pub const GATE_SINCE: u32 = 0x004e_6078;
pub const GATE_COUNT: u32 = 0x004e_607c;
/// `fild`'s unsigned correction (`2^32`).
pub const TWO_32: u32 = 0x0045_dbb8;
/// The gate's seconds.
pub const GATE_SECONDS: u32 = 0x0045_dc18;

/// What the phase reads from the engine, the players' globals and the game
/// time. `None` on a client or a machine that is not a host or single
/// machine: the phase returns before reading any more.
pub fn inputs(m: &dyn GuestMemory) -> Result<Option<CheckInputs>, MemFault> {
    let e = m.u32(ENGINE)?;
    let mode = m.u32(e.wrapping_add(8))?;
    let kind = m.u8(e.wrapping_add(0xc))?;
    if mode != 1 || kind == 4 {
        return Ok(None);
    }
    let p = m.u32(PLAYERS)?;
    let t = m.u32(TIME)?;
    Ok(Some(CheckInputs {
        mode,
        kind,
        late_flag: m.u8(e.wrapping_add(0x134))? != 0,
        held: m.u8(HELD)? != 0,
        round_state: m.u16(e.wrapping_add(0x132))? as i16,
        over_byte: m.u8(p.wrapping_add(4))?,
        late_over_byte: m.u8(p.wrapping_add(5))?,
        rate: m.u16(t.wrapping_add(2))? as i16,
        countdown_seconds: m.f32(COUNTDOWN_SECONDS)?,
        time_ticks: m.i32(t.wrapping_add(8))?,
        tick_length: m.f32(t.wrapping_add(4))?,
        two_32: m.f32(TWO_32)?,
        gate_seconds: m.f32(GATE_SECONDS)?,
        gate_since: m.i32(GATE_SINCE)?,
    }))
}

/// The phase's fields from the guest, into `state`.
pub fn import(m: &dyn GuestMemory, state: &mut State) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    state.over = m.u8(e.wrapping_add(OVER))?;
    state.left = m.i32(e.wrapping_add(LEFT))?;
    state.ended = m.u8(ENDED)?;
    state.gate_on = m.u8(GATE_ON)?;
    state.gate_armed = m.u8(GATE_ARMED)?;
    state.gate_slot = m.u16(GATE_SLOT)?;
    state.gate_count = m.u16(GATE_COUNT)?;
    Ok(())
}

/// The phase's fields back into the guest.
pub fn scatter(m: &mut dyn GuestMemory, state: &State) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    m.set_u8(e.wrapping_add(OVER), state.over)?;
    m.set_i32(e.wrapping_add(LEFT), state.left)?;
    m.set_u8(ENDED, state.ended)?;
    m.set_u8(GATE_ON, state.gate_on)?;
    m.set_u8(GATE_ARMED, state.gate_armed)?;
    m.set_u16(GATE_SLOT, state.gate_slot)?;
    m.set_u16(GATE_COUNT, state.gate_count)
}

/// The phase on `m`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let Some(i) = inputs(m)? else { return Ok(()) };
    let mut state = sim_game::lock(&sim_game::GAME).over.clone();
    import(m, &mut state)?;
    state.check(&i);
    scatter(m, &state)?;
    sim_game::lock(&sim_game::GAME).over = state;
    Ok(())
}

/// The phase in the driver.
pub async fn run(cx: &Cx, _reserve: u32, _record: u32) -> Result<(), EntryError> {
    cx.write(|m| step(m))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const E: u32 = 0x0063_4000;
    const P: u32 = 0x0063_6000;
    const T: u32 = 0x0063_7000;

    /// Not a host or single machine (`E+8` not 1): the phase returns at
    /// once, as every other phase's layout here expects of `E+8`.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(E, 0x2000);
        g.put_u32(ENGINE, E).put_u32(E + 8, 0);
    }

    /// A host at 30 Hz with a 3 s countdown and a gate at 10 s.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(E, 0x2000)
            .map(P, 0x100)
            .map(T, 0x100)
            .map(0x0045_d000, 0x1000)
            .map(0x004e_3000, 0x4000);
        g.map(0x004f_5000, 0x1000).map(0x0054_7000, 0x1000);
        g.put_u32(ENGINE, E).put_u32(E + 8, 1).put_u8(E + 0xc, 1);
        g.put_u32(PLAYERS, P).put_u32(TIME, T);
        g.put_u16(T + 2, 30)
            .put_f32(T + 4, 1.0 / 30.0)
            .put_u32(T + 8, 100);
        g.put_f32(COUNTDOWN_SECONDS, 3.0)
            .put_f32(TWO_32, 4_294_967_296.0)
            .put_f32(GATE_SECONDS, 10.0);
        g
    }

    #[test]
    fn a_client_or_a_non_host_reads_nothing_more() {
        let mut g = guest();
        g.put_u8(E + 0xc, 4);
        assert!(inputs(&g).unwrap().is_none());
        g.put_u8(E + 0xc, 1).put_u32(E + 8, 2);
        assert!(inputs(&g).unwrap().is_none());
        assert_eq!(g.u8(E + OVER).unwrap(), 0);
    }

    #[test]
    fn the_inputs_are_read_from_their_owners() {
        let mut g = guest();
        g.put_u8(E + 0x134, 1)
            .put_u8(HELD, 1)
            .put_u16(E + 0x132, 3)
            .put_u8(P + 4, 1)
            .put_u8(P + 5, 2);
        let i = inputs(&g).unwrap().unwrap();
        assert!(i.late_flag && i.held);
        assert_eq!(
            (i.round_state, i.over_byte, i.late_over_byte, i.rate),
            (3, 1, 2, 30)
        );
        assert_eq!(
            (i.time_ticks, i.countdown_seconds, i.gate_seconds),
            (100, 3.0, 10.0)
        );
    }

    #[test]
    fn the_game_ending_scatters_the_countdown_and_steps_it() {
        let mut g = guest();
        g.put_u8(P + 4, 1);
        step(&mut g).unwrap();
        assert_eq!(g.u8(E + OVER).unwrap(), 1);
        assert_eq!(
            g.i32(E + LEFT).unwrap(),
            89,
            "fistp(30 * 3) less this tick's step"
        );
        g.put_u32(E + LEFT, 1);
        step(&mut g).unwrap();
        assert_eq!((g.i32(E + LEFT).unwrap(), g.u8(ENDED).unwrap()), (0, 1));
    }

    #[test]
    fn the_flag_clears_with_the_players_globals() {
        let mut g = guest();
        g.put_u8(E + OVER, 1).put_u32(E + LEFT, 7);
        step(&mut g).unwrap();
        assert_eq!((g.u8(E + OVER).unwrap(), g.i32(E + LEFT).unwrap()), (0, 7));
    }

    #[test]
    fn the_gate_is_imported_and_scattered_with_the_flag() {
        let mut g = guest();
        g.put_u8(P + 4, 1)
            .put_u8(GATE_ON, 1)
            .put_u8(GATE_ARMED, 1)
            .put_u32(GATE_SINCE, 99)
            .put_u16(GATE_SLOT, 1);
        step(&mut g).unwrap();
        assert_eq!(
            g.u16(GATE_COUNT).unwrap(),
            1,
            "the first end steps the gate"
        );
    }
}
