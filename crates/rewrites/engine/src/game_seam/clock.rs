//! Row 23's seam, `0x13c680` (`time_clock_13c680`): the timed block at
//! `[0x510c50]` as `sim_game::clock::State`, and the inputs the row reads
//! (docs/rewrites/sim-world/sim-world.md, "Store slots"). `B` is `[0x510c50]`, `T`
//! `[0x4e0350]`:
//!
//! | Field | Guest |
//! |---|---|
//! | `level`, `rising` | `B+0`, `B+4` |
//! | `slots` | four `i16` (row, ticks) pairs at `B+8` |
//! | `counting`, `countdown` | `B+0x18`, `B+0x1c` |
//!
//! The rows a slot names (`[T+0x1f4] + 36 * row`, `+0x1c` and `+0x20`) and
//! the table's row count (`[T+0x1f0]`) are `Env`'s, read only as far as the
//! slots held need them. A null block pointer is `Env::block` false: the
//! row leaves the state alone.

use std::sync::Mutex;

use guest_layout::memory::{GuestMemory, MemFault};
use sim_game::GameState;
use sim_game::clock::{SLOTS, Slot, State};

/// The row's guest entry.
pub const ENTRY: u32 = 0x0013_c680;
/// The block's pointer.
pub const BLOCK: u32 = 0x0051_0c50;
/// The game time pointer; `+4` is the tick length.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// The table's pointer: `+0x1f0` the row count, `+0x1f4` the rows.
pub const TABLE: u32 = 0x004e_0350;
/// The level's top.
pub const ONE: u32 = 0x0045_dbc0;
pub const COUNTING: u32 = 0x18;
pub const COUNTDOWN: u32 = 0x1c;
pub const RISING: u32 = 4;
pub const SLOT_AT: u32 = 8;
pub const ROW_COUNT: u32 = 0x1f0;
pub const ROWS: u32 = 0x1f4;
pub const ROW: u32 = 36;

/// The block and its row inputs from the guest, into the store. A null
/// block is `Env::block` false and the state kept.
pub fn import(m: &dyn GuestMemory, g: &Mutex<GameState>) -> Result<(), MemFault> {
    let b = m.u32(BLOCK)?;
    if b == 0 {
        sim_game::lock(g).env.block = false;
        return Ok(());
    }
    let mut state = State {
        counting: m.u32(b.wrapping_add(COUNTING))?,
        level: m.u32(b)?,
        rising: m.u8(b.wrapping_add(RISING))?,
        countdown: m.u32(b.wrapping_add(COUNTDOWN))?,
        ..State::default()
    };
    for (k, slot) in state.slots.iter_mut().enumerate() {
        let at = b.wrapping_add(SLOT_AT + 4 * k as u32);
        *slot = Slot { row: m.u16(at)?, ticks: m.u16(at.wrapping_add(2))? };
    }
    let held = state.slots.iter().any(|s| (s.row as i16) >= 0);
    let mut row_count = 0;
    let mut rows = [(0, 0); SLOTS];
    if held {
        let table = m.u32(TABLE)?;
        row_count = m.i32(table.wrapping_add(ROW_COUNT))?;
        let base = m.u32(table.wrapping_add(ROWS))?;
        for k in 0..SLOTS {
            let row = state.slots[k].row as i16;
            if row >= 0 && i32::from(row) < row_count {
                let at = base.wrapping_add(ROW.wrapping_mul(row as u32));
                rows[k] = (m.u32(at.wrapping_add(0x1c))?, m.u32(at.wrapping_add(0x20))?);
            }
        }
    }
    // The level's top is a constant of the image.
    let one = m.u32(ONE).unwrap_or(0);
    let mut g = sim_game::lock(g);
    g.clock = state;
    g.env.block = true;
    g.env.one = one;
    g.env.row_count = row_count;
    g.env.rows = rows;
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const B: u32 = 0x0065_0000;
    const T: u32 = 0x0065_2000;
    const R: u32 = 0x0065_3000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(B, 0x100).map(BLOCK & !0xfff, 0x1000).map(TABLE & !0xfff, 0x1000).map(T, 0x1000).map(R, 0x1000);
        g.map(ONE & !0xfff, 0x1000);
        g.put_u32(BLOCK, B).put_u32(TABLE, T).put_f32(ONE, 1.0);
        for k in 0..4 {
            g.put_u32(B + SLOT_AT + 4 * k, u32::MAX);
        }
        g.put_u32(T + ROW_COUNT, 3).put_u32(T + ROWS, R);
        g.put_f32(R + 2 * ROW + 0x1c, 0.25).put_f32(R + 2 * ROW + 0x20, 0.5);
        g
    }

    #[test]
    fn import_reads_the_block_and_the_rows_the_slots_name() {
        let mut g = guest();
        g.put_u16(B + SLOT_AT, 2).put_u16(B + SLOT_AT + 2, 1).put_u8(B + RISING, 1).put_f32(B, 0.5);
        let shared = Mutex::new(GameState::default());
        import(&g, &shared).unwrap();
        let s = sim_game::lock(&shared);
        assert_eq!(s.clock.slots[0], Slot { row: 2, ticks: 1 });
        assert_eq!(s.clock.slots[1], Slot::default());
        assert!(s.env.block);
        assert_eq!((s.env.row_count, s.env.rows[0]), (3, (0.25f32.to_bits(), 0.5f32.to_bits())));
        assert_eq!(s.env.one, 1.0f32.to_bits());
    }

    #[test]
    fn idle_reads_no_table() {
        let mut g = guest();
        g.put_u32(TABLE, 0);
        let shared = Mutex::new(GameState::default());
        import(&g, &shared).unwrap();
        assert_eq!(sim_game::lock(&shared).env.row_count, 0, "no slot is held, so no table is read");
    }

    #[test]
    fn a_null_block_is_no_block() {
        let mut g = guest();
        g.put_u32(BLOCK, 0);
        let shared = Mutex::new(GameState::default());
        sim_game::lock(&shared).env.block = true;
        import(&g, &shared).unwrap();
        assert!(!sim_game::lock(&shared).env.block);
    }

    #[test]
    fn scatter_writes_the_fields_the_row_owns() {
        let mut g = guest();
        let state = State {
            level: 1.0f32.to_bits(),
            counting: 1,
            countdown: 2.0f32.to_bits(),
            slots: [Slot { row: 2, ticks: 5 }; SLOTS],
            ..State::default()
        };
        scatter(&mut g, &state).unwrap();
        let shared = Mutex::new(GameState::default());
        import(&g, &shared).unwrap();
        let mut back = sim_game::lock(&shared).clock.clone();
        back.rising = state.rising;
        assert_eq!(back, state);
    }
}
