//! Tick phase 2, `0x138db0` (`input_random`): on a machine in mode 1 with
//! the game running, each of the update record's 16 action slots whose bit
//! is set steps the shared seed once per its stick code.
//!
//! The system is `sim_world::Rng::draw_sticks` (docs/engine/sim-world.md,
//! "RNG"). This module is its import and scatter: the gates in the engine's
//! globals, the slot mask and the sticks in the update record, and the seed
//! word `[[0x4e7408]]` the stream is loaded from and stored back to. The
//! guest body (`0x138db0..0x138e3d`) calls nothing. `E` is `[0x4e6948]`,
//! `R` the update record (`EBX`):
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | `E` 0, `E+0x1120` clear, or `E+8` not 1: return |
//! | 2 | the seed word's place `[0x4e7408]`, read once |
//! | 3 | for slot `i` in `0..16` with bit `i` of `R+8` set: `y = R+0x14+0x5c*i`, `x = y-4` |
//! | 4 | the stream steps [`sim_world::rng::stick_draws`] times per slot and is stored |

use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_world::Rng;

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0013_8db0;
/// Nothing: the phase calls no function.
pub const GUEST_CALLS: &[u32] = &[];
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::game_seam::engine::ENGINE;
/// `E+0x1120`: the game is running.
const RUNNING: u32 = 0x1120;
/// `E+8`: the machine's mode; 1 steps the seed.
const MODE: u32 = 8;
/// The shared seeds' pointer.
pub const SEEDS: u32 = guest_layout::points::RANDOM_SEEDS.base;
/// `R+8`: the record's slot mask.
const MASK: u32 = 8;
/// `R+0x14`: slot 0's `y`; `x` is the word before it.
const FIRST: u32 = 0x14;
/// A slot's stride in the record.
const SLOT: u32 = 0x5c;
const SLOTS: u32 = 16;

/// The gates and the sticks of the set slots, `(x, y)` in slot order:
/// `None` when a gate is closed. The stream's address comes with them.
fn import(m: &dyn GuestMemory, record: u32) -> Result<Option<(u32, Vec<(f32, f32)>)>, MemFault> {
    let e = m.u32(ENGINE)?;
    if e == 0 || m.u8(e.wrapping_add(RUNNING))? == 0 || m.u32(e.wrapping_add(MODE))? != 1 {
        return Ok(None);
    }
    let seeds = m.u32(SEEDS)?;
    let mask = m.u32(record.wrapping_add(MASK))?;
    let mut sticks = Vec::new();
    for i in (0..SLOTS).filter(|i| mask & (1 << i) != 0) {
        let at = record.wrapping_add(FIRST + SLOT * i);
        sticks.push((m.f32(at.wrapping_sub(4))?, m.f32(at)?));
    }
    Ok(Some((seeds, sticks)))
}

/// The phase on `m`, `record` the update record. A fault is the guest's own.
pub fn step(m: &mut dyn GuestMemory, record: u32) -> Result<(), MemFault> {
    let Some((seeds, sticks)) = import(m, record)? else {
        return Ok(());
    };
    if sticks.is_empty() {
        return Ok(());
    }
    let mut rng = Rng::new(m.u32(seeds)?);
    rng.draw_sticks(sticks);
    m.set_u32(seeds, rng.state())
}

/// The phase in the driver.
pub async fn run(cx: &Cx, _reserve: u32, record: u32) -> Result<(), EntryError> {
    cx.write(|m| step(m, record))?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const E: u32 = 0x0064_0000;
    const SEED: u32 = 0x0064_2000;
    const R: u32 = 0x0064_4000;

    /// No engine globals, or (another phase's idle) globals with the game
    /// not running: the pointer is left as it is.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(ENGINE & !0xfff, 0x1000);
    }

    fn guest(mode: u32, mask: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(R, 0x1000);
        g.put_u32(ENGINE, E)
            .put_u8(E + RUNNING, 1)
            .put_u32(E + MODE, mode);
        g.put_u32(SEEDS, SEED).put_u32(SEED, 7);
        g.put_u32(R + MASK, mask);
        g
    }

    fn slot(g: &mut FakeGuest, i: u32, x: f32, y: f32) {
        g.put_f32(R + FIRST + SLOT * i - 4, x)
            .put_f32(R + FIRST + SLOT * i, y);
    }

    #[test]
    fn idle_does_nothing() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        step(&mut g, R).unwrap();
    }

    #[test]
    fn only_mode_one_with_the_game_running_imports() {
        let g = guest(2, 1);
        assert_eq!(import(&g, R).unwrap(), None);
        let mut g = guest(1, 1);
        g.put_u8(E + RUNNING, 0);
        assert_eq!(import(&g, R).unwrap(), None);
        let mut g = guest(1, 1);
        g.put_u32(ENGINE, 0);
        assert_eq!(import(&g, R).unwrap(), None);
    }

    #[test]
    fn the_set_slots_import_their_sticks_in_order() {
        let mut g = guest(1, 1 << 0 | 1 << 3 | 1 << 15);
        slot(&mut g, 0, 1.0, 2.0);
        slot(&mut g, 1, 9.0, 9.0);
        slot(&mut g, 3, -1.0, -2.0);
        slot(&mut g, 15, 0.5, 0.25);
        let (seeds, sticks) = import(&g, R).unwrap().unwrap();
        assert_eq!(seeds, SEED);
        assert_eq!(sticks, [(1.0, 2.0), (-1.0, -2.0), (0.5, 0.25)]);
    }

    #[test]
    fn the_stream_is_stored_back_stepped() {
        let mut g = guest(1, 1 << 0 | 1 << 3 | 1 << 15);
        slot(&mut g, 0, 1.0, 1.0);
        slot(&mut g, 3, -1.0, -1.0);
        slot(&mut g, 15, 0.0, 0.0);
        step(&mut g, R).unwrap();
        let mut want = Rng::new(7);
        want.step(5 + 10 + 8);
        assert_eq!(g.u32(SEED).unwrap(), want.state());
    }

    #[test]
    fn no_set_slot_leaves_the_seed_unwritten() {
        let mut g = guest(1, 0);
        step(&mut g, R).unwrap();
        assert_eq!(g.u32(SEED).unwrap(), 7);
    }
}
