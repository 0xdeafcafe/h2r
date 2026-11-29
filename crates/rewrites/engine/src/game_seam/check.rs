//! Row 20's seam, `0x138e40` (`game_over_check`), and the game-over record
//! both of rows 20 and 21 share (`sim_game::over::State`): on a host or
//! single machine, the game-over flag follows the players' globals; when it
//! is first set its countdown starts and the save-gate counter steps
//! (`0x123ed0`); when the countdown runs out the end byte `0x547f6f` is
//! set. `E` is `[0x4e6948]`, `P` is `[0x4e8c20]`:
//!
//! | Field | Guest |
//! |---|---|
//! | `over`, `left` | `E+0x1121`, `E+0x1124` |
//! | `ended` | `0x547f6f` |
//! | gate on, armed, slot, count | `0x4e3b62`, `0x4e3b63`, `0x4e3b64`, `0x4e607c` |
//! | `finished`, `faded`, `after` (row 21) | `E+0x1128`, `E+0x1129`, `E+0x112c` |
//!
//! [`inputs`] is `Env::check`. The row calls nothing in the guest.

use std::sync::Mutex;

use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use sim_game::over::{CheckInputs, State};

/// The row's guest entry.
pub const ENTRY: u32 = 0x0013_8e40;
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

/// What row 20 reads from the engine, the players' globals and the game
/// time. `None` on a client or a machine that is not a host or single
/// machine: the row returns before reading any more.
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

/// The record's fields from the guest, into `state`.
pub fn read(m: &dyn GuestMemory, state: &mut State) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    let next = State {
        over: m.u8(e.wrapping_add(OVER))?,
        left: m.i32(e.wrapping_add(LEFT))?,
        ended: m.u8(ENDED)?,
        gate_on: m.u8(GATE_ON)?,
        gate_armed: m.u8(GATE_ARMED)?,
        gate_slot: m.u16(GATE_SLOT)?,
        gate_count: m.u16(GATE_COUNT)?,
        finished: m.u8(e.wrapping_add(super::fade::OVER))?,
        faded: m.u8(e.wrapping_add(super::fade::FADED))?,
        after: m.i32(e.wrapping_add(super::fade::LEFT))?,
    };
    *state = next;
    Ok(())
}

/// The record and the rows' inputs into the store. A fault in the inputs
/// (no map loaded) is no inputs, so row 20 does nothing.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let check = inputs(m).ok().flatten();
    // The end fade's threshold is a constant of the image.
    let fade_at = m.f32(super::fade::FADE_AT).unwrap_or(0.0);
    let mut state = State::default();
    let got = read(m, &mut state);
    let mut g = sim_game::lock(g);
    g.env.check = check;
    g.env.fade_at = fade_at;
    got?;
    g.over = state;
    Ok(())
}

/// The record's fields back into the guest.
pub fn scatter(m: &mut dyn GuestMemory, state: &State) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    m.set_u8(e.wrapping_add(OVER), state.over)?;
    m.set_i32(e.wrapping_add(LEFT), state.left)?;
    m.set_u8(ENDED, state.ended)?;
    m.set_u8(GATE_ON, state.gate_on)?;
    m.set_u8(GATE_ARMED, state.gate_armed)?;
    m.set_u16(GATE_SLOT, state.gate_slot)?;
    m.set_u16(GATE_COUNT, state.gate_count)?;
    m.set_u8(e.wrapping_add(super::fade::OVER), state.finished)?;
    m.set_u8(e.wrapping_add(super::fade::FADED), state.faded)?;
    m.set_i32(e.wrapping_add(super::fade::LEFT), state.after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const E: u32 = 0x0063_4000;
    const P: u32 = 0x0063_6000;
    const T: u32 = 0x0063_7000;

    /// A host at 30 Hz with a 3 s countdown and a gate at 10 s.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(E, 0x2000).map(P, 0x100).map(T, 0x100).map(0x0045_d000, 0x1000).map(0x004e_3000, 0x4000);
        g.map(0x004f_5000, 0x1000).map(0x0054_7000, 0x1000);
        g.put_u32(ENGINE, E).put_u32(E + 8, 1).put_u8(E + 0xc, 1);
        g.put_u32(PLAYERS, P).put_u32(TIME, T);
        g.put_u16(T + 2, 30).put_f32(T + 4, 1.0 / 30.0).put_u32(T + 8, 100);
        g.put_f32(COUNTDOWN_SECONDS, 3.0).put_f32(TWO_32, 4_294_967_296.0).put_f32(GATE_SECONDS, 10.0);
        g
    }

    #[test]
    fn a_client_or_a_non_host_reads_nothing_more() {
        let mut g = guest();
        g.put_u8(E + 0xc, 4);
        assert!(inputs(&g).unwrap().is_none());
        g.put_u8(E + 0xc, 1).put_u32(E + 8, 2);
        assert!(inputs(&g).unwrap().is_none());
    }

    #[test]
    fn the_inputs_are_read_from_their_owners() {
        let mut g = guest();
        g.put_u8(E + 0x134, 1).put_u8(HELD, 1).put_u16(E + 0x132, 3).put_u8(P + 4, 1).put_u8(P + 5, 2);
        let i = inputs(&g).unwrap().unwrap();
        assert!(i.late_flag && i.held);
        assert_eq!((i.round_state, i.over_byte, i.late_over_byte, i.rate), (3, 1, 2, 30));
        assert_eq!((i.time_ticks, i.countdown_seconds, i.gate_seconds), (100, 3.0, 10.0));
    }

    #[test]
    fn import_and_scatter_move_both_rows_fields() {
        let mut g = guest();
        g.put_u8(E + OVER, 1).put_u32(E + LEFT, 7).put_u8(E + super::super::fade::FADED, 1).put_u32(E + super::super::fade::LEFT, 9);
        g.put_u16(GATE_COUNT, 3);
        let shared = Mutex::new(GameState::default());
        import(&g, &shared).unwrap();
        let state = sim_game::lock(&shared).over.clone();
        assert_eq!((state.over, state.left, state.faded, state.after, state.gate_count), (1, 7, 1, 9, 3));
        assert!(sim_game::lock(&shared).env.check.is_some());
        let mut out = guest();
        scatter(&mut out, &state).unwrap();
        let mut back = State::default();
        read(&out, &mut back).unwrap();
        assert_eq!(back, state);
    }

    #[test]
    fn no_inputs_when_the_engine_is_not_there() {
        let g = FakeGuest::new();
        let shared = Mutex::new(GameState::default());
        sim_game::lock(&shared).env.check = Some(CheckInputs::default());
        assert!(import(&g, &shared).is_err());
        assert!(sim_game::lock(&shared).env.check.is_none());
    }
}
