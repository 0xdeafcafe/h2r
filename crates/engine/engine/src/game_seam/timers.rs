//! Row 19's seam, `0x1df500` (`state_4f55ec_update`): the repeating timers
//! in the table at `[0x4f55ec]` as `sim_game::timers::State`. The AI's
//! notice of a fired pair (`0x1c9830`) is the row's callee
//! ([`super::rows::AI_NOTICE`]), called after each timer that fires as the
//! guest does.
//!
//! `S` is `[0x4f55ec]`, `(i16) S` the timer count, timer `i` at
//! `S + 4 + 0x14 * i`: `+0` and `+2` the pair, `+6` the period, `+0xa` the
//! value, `+0xb` fired, `+0xc` repeats, `+0xe` ticks left. The two 16x16
//! pair tables are at `S + 0xa4` and `S + 0xc4`, so the table holds
//! [`MAX_TIMERS`] timers; a count past that panics by name.

use std::sync::Mutex;

use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use sim_game::timers::{self, MAX_TIMERS, PAIR_WORDS, Timer};

/// The row's guest entry.
pub const ENTRY: u32 = 0x001d_f500;
/// The table pointer.
pub const TABLE: u32 = 0x004f_55ec;
/// The timer's fire, ported ([`timers::State::fire`]).
pub const FIRE: u32 = 0x001d_f9c0;
/// The AI's notice of a fired pair (owned by the AI).
pub const AI_NOTICE: u32 = 0x001c_9830;
/// The AI's notice is the AI lane's.
pub const GUEST_CALLS: &[u32] = &[AI_NOTICE];
pub const STRIDE: u32 = 0x14;
const FIRST: u32 = 4;
/// The two bit tables in `S`.
const PAIRS_A: u32 = 0xa4;
const PAIRS_B: u32 = 0xc4;
/// The stack at the AI call below the driver's reserve: the row's return
/// slot, its `esi` and `edi`, the fire's three arguments and return slot,
/// and the fire's `esi`.
pub const FRAME: u32 = 4 + 8 + 12 + 4 + 4;

/// The address of timer `i` in the table at `s`.
pub fn timer_at(s: u32, i: usize) -> u32 {
    s.wrapping_add(FIRST + STRIDE * i as u32)
}

/// The table in the guest as typed state. A count at or under 0 is no
/// timers.
pub fn read(m: &dyn GuestMemory) -> Result<timers::State, MemFault> {
    let s = m.u32(TABLE)?;
    let n = (m.u16(s)? as i16).max(0) as usize;
    assert!(n <= MAX_TIMERS, "state_4f55ec: {n} timers run into the pair tables at S+0xa4");
    let mut state = timers::State::default();
    for i in 0..n {
        let at = timer_at(s, i);
        state.timers.push(Timer {
            a: m.u16(at)? as i16,
            b: m.u16(at.wrapping_add(2))? as i16,
            target: m.u16(at.wrapping_add(4))? as i16,
            period: m.u16(at.wrapping_add(6))?,
            ba: m.u8(at.wrapping_add(8))?,
            ab: m.u8(at.wrapping_add(9))?,
            value: m.u8(at.wrapping_add(0xa))?,
            fired: m.u8(at.wrapping_add(0xb))?,
            repeats: m.u16(at.wrapping_add(0xc))?,
            left: m.u16(at.wrapping_add(0xe))?,
            stamp: m.u32(at.wrapping_add(0x10))?,
        });
    }
    for k in 0..PAIR_WORDS {
        let off = 4 * k as u32;
        state.pairs_a[k] = m.u32(s.wrapping_add(PAIRS_A + off))?;
        state.pairs_b[k] = m.u32(s.wrapping_add(PAIRS_B + off))?;
    }
    Ok(state)
}

/// The table into the store.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let state = read(m)?;
    let table = m.u32(TABLE)?;
    let mut g = sim_game::lock(g);
    g.timers = state;
    g.env.timer_table = table;
    Ok(())
}

/// The fields the table owns, back into the guest: each timer's pair, target, period,
/// flags, value, fired, repeats, ticks left and stamp, the count, and both pair tables.
pub fn scatter(m: &mut dyn GuestMemory, state: &timers::State) -> Result<(), MemFault> {
    let s = m.u32(TABLE)?;
    m.set_u16(s, state.timers.len() as u16)?;
    for (i, t) in state.timers.iter().enumerate() {
        let at = timer_at(s, i);
        m.set_u16(at, t.a as u16)?;
        m.set_u16(at.wrapping_add(2), t.b as u16)?;
        m.set_u16(at.wrapping_add(4), t.target as u16)?;
        m.set_u16(at.wrapping_add(6), t.period)?;
        m.set_u8(at.wrapping_add(8), t.ba)?;
        m.set_u8(at.wrapping_add(9), t.ab)?;
        m.set_u32(at.wrapping_add(0x10), t.stamp)?;
        m.set_u8(at.wrapping_add(0xa), t.value)?;
        m.set_u8(at.wrapping_add(0xb), t.fired)?;
        m.set_u16(at.wrapping_add(0xc), t.repeats)?;
        m.set_u16(at.wrapping_add(0xe), t.left)?;
    }
    for k in 0..PAIR_WORDS {
        let off = 4 * k as u32;
        m.set_u32(s.wrapping_add(PAIRS_A + off), state.pairs_a[k])?;
        m.set_u32(s.wrapping_add(PAIRS_B + off), state.pairs_b[k])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const S: u32 = 0x0063_8000;

    fn guest(n: u16) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(S, 0x1000).map(TABLE & !0xfff, 0x1000);
        g.put_u32(TABLE, S).put_u16(S, n);
        for i in 0..u32::from(n) {
            let at = S + 4 + STRIDE * i;
            g.put_u16(at, i as u16 + 1).put_u16(at + 2, 9).put_u16(at + 6, 7);
            g.put_u8(at + 0xa, 1).put_u16(at + 0xc, 2).put_u16(at + 0xe, 3);
        }
        g.put_u32(S + PAIRS_A + 4, 0xaa).put_u32(S + PAIRS_B + 8, 0xbb);
        g
    }

    #[test]
    fn import_reads_the_table_and_the_pair_tables() {
        let g = guest(2);
        let shared = Mutex::new(GameState::default());
        import(&g, &shared).unwrap();
        let s = sim_game::lock(&shared);
        assert_eq!(s.timers.timers.len(), 2);
        assert_eq!(s.timers.timers[1], Timer { a: 2, b: 9, period: 7, value: 1, fired: 0, repeats: 2, left: 3, ..Timer::default() });
        assert_eq!((s.timers.pairs_a[1], s.timers.pairs_b[2]), (0xaa, 0xbb));
    }

    #[test]
    fn a_count_at_or_under_zero_is_no_timers() {
        let mut g = guest(0);
        g.put_u16(S, 0xffff);
        assert!(read(&g).unwrap().timers.is_empty());
    }

    #[test]
    #[should_panic(expected = "9 timers run into the pair tables")]
    fn a_count_past_the_table_panics_by_name() {
        let g = guest(9);
        let _ = read(&g);
    }

    #[test]
    fn scatter_writes_what_the_row_owns_and_import_reads_it_back() {
        let mut g = guest(2);
        let mut state = read(&g).unwrap();
        state.timers[0].left = 1;
        state.timers[1].fired = 1;
        state.pairs_a[0] = 5;
        state.pairs_b[7] = 6;
        scatter(&mut g, &state).unwrap();
        assert_eq!(read(&g).unwrap(), state);
    }

    /// The bug of Cairo and Outskirts: the AI's team tests read a default game store, so after the
    /// script's `(ai_allegiance player human)` every pair still stood apart and the marines shot
    /// the player. The AI's view of the store (`game_seam::ai_view`) holds the pair the guest's
    /// `1df6c0` set, and the AI's `bfe60` bit for it is set (allied, `1df560` false).
    #[test]
    fn the_ai_view_holds_the_pair_an_allegiance_set() {
        use crate::game_seam::engine::tests::{E, guest as game};
        const PLAYER: i16 = 0;
        const HUMAN: i16 = 1;
        let mut g = game();
        g.map(S, 0x1000).map(TABLE & !0xfff, 0x1000);
        g.put_u32(TABLE, S).put_u32(E + 8, 1);
        let before = crate::game_seam::ai_view(&g).unwrap();
        assert!(!bit(&before.timers.pairs_b, PLAYER * 16 + HUMAN), "no allegiance before the script");
        // What `2742f0` -> `1df6c0` leaves in the guest's table.
        let mut state = timers::State::default();
        let _ = sim_ai::pair_timers::game_allegiance_create(&mut state, 1, &sim_ai::limits::Limits::RETAIL, PLAYER, HUMAN, 0, 0, -1, u16::MAX);
        scatter(&mut g, &state).unwrap();
        let view = crate::game_seam::ai_view(&g).unwrap();
        assert_eq!(view.inputs.engine.map(|e| e.mode), Some(1));
        assert_eq!(view.timers, state, "the AI reads the live table, not a default store");
        assert!(bit(&view.timers.pairs_b, PLAYER * 16 + HUMAN) && bit(&view.timers.pairs_b, HUMAN * 16 + PLAYER));
        // Outside the campaign the tests take no matrix: a missing table is no fault.
        let mut m = game();
        m.put_u32(E + 8, 2);
        assert_eq!(crate::game_seam::ai_view(&m).unwrap().timers, timers::State::default());
    }

    fn bit(words: &[u32; PAIR_WORDS], index: i16) -> bool {
        words[(index >> 5) as usize] >> (index & 31) & 1 != 0
    }
}
