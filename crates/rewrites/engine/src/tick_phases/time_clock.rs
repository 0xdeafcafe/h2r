//! Tick phase 23, `0x13c680` (`time_clock_13c680`): the timed block at
//! `[0x510c50]` steps by the tick length. A system over
//! [`sim_game::clock::State`] (docs/engine/sim-world.md, "The game
//! store"); this module is the retail layout. `B` is `[0x510c50]`, `L` the
//! tick length `[[0x510c54] + 4]`, `T` `[0x4e0350]`:
//!
//! | Field | Guest |
//! |---|---|
//! | `level`, `rising` | `B+0`, `B+4` |
//! | `slots` | four `i16` (row, ticks) pairs at `B+8` |
//! | `counting`, `countdown` | `B+0x18`, `B+0x1c` |
//!
//! The rows a slot names (`[T+0x1f4] + 36 * row`, `+0x1c` and `+0x20`) and
//! the table's row count (`[T+0x1f0]`) are the table's, read as inputs.
//! The phase calls nothing in the guest. A null block pointer leaves the
//! state alone (retail's first read of it faults).

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::clock::{Inputs, SLOTS, Slot, State};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_c680;
/// Nothing: the phase calls no function.
pub const GUEST_CALLS: &[u32] = &[];
/// The block's pointer.
pub const BLOCK: u32 = 0x0051_0c50;
/// The game time pointer; `+4` is the tick length.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// The table's pointer: `+0x1f0` the row count, `+0x1f4` the rows.
pub const TABLE: u32 = 0x004e_0350;
/// The level's top.
pub const ONE: u32 = 0x0045_dbc0;
const COUNTING: u32 = 0x18;
const COUNTDOWN: u32 = 0x1c;
const RISING: u32 = 4;
const SLOT_AT: u32 = 8;
const ROW_COUNT: u32 = 0x1f0;
const ROWS: u32 = 0x1f4;
const ROW: u32 = 36;

/// The block in the guest as typed state; `None` for a null block.
pub fn import(m: &dyn GuestMemory) -> Result<Option<State>, MemFault> {
    let b = m.u32(BLOCK)?;
    // Retail reads this first, so a null block faults there.
    let counting = m.u32(b.wrapping_add(COUNTING))?;
    if b == 0 {
        return Ok(None);
    }
    let mut state = State {
        counting,
        ..State::default()
    };
    state.level = m.u32(b)?;
    state.rising = m.u8(b.wrapping_add(RISING))?;
    state.countdown = m.u32(b.wrapping_add(COUNTDOWN))?;
    for (k, slot) in state.slots.iter_mut().enumerate() {
        let at = b.wrapping_add(SLOT_AT + 4 * k as u32);
        *slot = Slot {
            row: m.u16(at)?,
            ticks: m.u16(at.wrapping_add(2))?,
        };
    }
    Ok(Some(state))
}

/// The block's fields back into the guest.
pub fn scatter(m: &mut dyn GuestMemory, state: &State) -> Result<(), MemFault> {
    let b = m.u32(BLOCK)?;
    m.set_u32(b, state.level)?;
    m.set_u32(b.wrapping_add(COUNTING), state.counting)?;
    m.set_u32(b.wrapping_add(COUNTDOWN), state.countdown)?;
    for (k, slot) in state.slots.iter().enumerate() {
        let at = b.wrapping_add(SLOT_AT + 4 * k as u32);
        m.set_u16(at, slot.row)?;
        m.set_u16(at.wrapping_add(2), slot.ticks)?;
    }
    Ok(())
}

/// What the phase reads from the game time and the table, only as far as
/// `state` needs it: the tick length when the countdown runs, the level
/// moves or a slot is held; the level's top when it rises; the row count
/// and a row's words for each slot in range.
fn inputs(m: &dyn GuestMemory, state: &State) -> Result<Inputs, MemFault> {
    let time = m.u32(TIME)?;
    let held = state.slots.iter().any(|s| (s.row as i16) >= 0);
    let moves = state.counting != 0 || state.rising != 0 || f32::from_bits(state.level) > 0.0;
    let mut i = Inputs::default();
    if moves || held {
        i.tick_length = m.u32(time.wrapping_add(4))?;
    }
    if state.rising != 0 {
        i.one = m.u32(ONE)?;
    }
    if held {
        let table = m.u32(TABLE)?;
        i.row_count = m.i32(table.wrapping_add(ROW_COUNT))?;
        let rows = m.u32(table.wrapping_add(ROWS))?;
        for k in 0..SLOTS {
            let row = state.slots[k].row as i16;
            if row >= 0 && i32::from(row) < i.row_count {
                let at = rows.wrapping_add(ROW.wrapping_mul(row as u32));
                i.rows[k] = (m.u32(at.wrapping_add(0x1c))?, m.u32(at.wrapping_add(0x20))?);
            }
        }
    }
    Ok(i)
}

/// The phase on `m`. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let Some(mut state) = import(m)? else {
        return Ok(());
    };
    let i = inputs(m, &state)?;
    state.step(&i);
    scatter(m, &state)?;
    sim_game::lock(&sim_game::GAME).clock = state;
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

    const B: u32 = 0x0065_0000;
    const G: u32 = 0x0065_1000;
    const T: u32 = 0x0065_2000;
    const R: u32 = 0x0065_3000;

    /// A block with no countdown, at level 0 and falling, all slots -1.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(B, 0x100)
            .map(BLOCK & !0xfff, 0x1000)
            .map(TABLE & !0xfff, 0x1000)
            .map(T, 0x1000);
        g.map(TIME & !0xfff, 0x1000);
        g.put_u32(BLOCK, B).put_u32(TABLE, T);
        for k in 0..4 {
            g.put_u32(B + SLOT_AT + 4 * k, u32::MAX);
        }
    }

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(G, 0x10).put_u32(TIME, G).put_f32(G + 4, 0.25);
        idle(&mut g);
        g.put_f32(ONE, 1.0);
        g.map(R, 0x1000)
            .put_u32(T + ROW_COUNT, 3)
            .put_u32(T + ROWS, R);
        // Row 2: 0.5 + 0.25 s.
        g.put_f32(R + 2 * ROW + 0x1c, 0.25)
            .put_f32(R + 2 * ROW + 0x20, 0.5);
        g
    }

    #[test]
    fn idle_does_nothing_and_reads_no_time() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        step(&mut g).unwrap();
        assert_eq!(g.u32(B).unwrap(), 0);
        assert_eq!(g.u32(B + SLOT_AT).unwrap(), u32::MAX);
    }

    #[test]
    fn import_reads_the_block_and_the_rows_are_inputs() {
        let mut g = guest();
        g.put_u16(B + SLOT_AT, 2)
            .put_u16(B + SLOT_AT + 2, 1)
            .put_u8(B + RISING, 1)
            .put_f32(B, 0.5);
        let state = import(&g).unwrap().unwrap();
        assert_eq!(state.slots[0], Slot { row: 2, ticks: 1 });
        assert_eq!(state.slots[1], Slot::default());
        let i = inputs(&g, &state).unwrap();
        assert_eq!(
            (i.row_count, i.rows[0]),
            (3, (0.25f32.to_bits(), 0.5f32.to_bits()))
        );
        assert_eq!(
            (i.one, i.tick_length),
            (1.0f32.to_bits(), 0.25f32.to_bits())
        );
    }

    #[test]
    fn the_level_ramps_and_clamps_through_the_guest() {
        let mut g = guest();
        g.put_u8(B + RISING, 1).put_f32(B, 0.9);
        step(&mut g).unwrap();
        assert_eq!(g.f32(B).unwrap(), 1.0);
    }

    #[test]
    fn a_slot_expires_at_its_rows_length_through_the_guest() {
        let mut g = guest();
        g.put_u16(B + SLOT_AT, 2).put_u16(B + SLOT_AT + 2, 1);
        g.put_u16(B + SLOT_AT + 4, 3).put_u16(B + SLOT_AT + 6, 9);
        step(&mut g).unwrap();
        assert_eq!(g.u16(B + SLOT_AT + 2).unwrap(), 2, "0.5 s is under 0.75 s");
        assert_eq!(
            (
                g.u16(B + SLOT_AT + 4).unwrap(),
                g.u16(B + SLOT_AT + 6).unwrap()
            ),
            (3, 9),
            "no row 3"
        );
        step(&mut g).unwrap();
        assert_eq!(
            (g.u16(B + SLOT_AT).unwrap(), g.u16(B + SLOT_AT + 2).unwrap()),
            (0xffff, 0xffff)
        );
    }
}
