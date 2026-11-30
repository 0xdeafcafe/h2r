//! Row 2, `input_random` (`0x00138db0`): the guest side of the `World` row.
//! On a machine in mode 1 with the game running, each of the update
//! record's 16 action slots whose bit is set steps the shared seed once per
//! its stick code. The system is `sim_players::input_random` over the
//! world's [`sim_world::Rng`] (docs/rewrites/sim-world/sim-world.md, "RNG"); this module
//! is the seam around it. `E` is `[0x4e6948]`; `R` the update record, whose
//! mask and sticks are the world's [`sim_world::TickInput`]
//! ([`super::tick_input`]), not read here:
//!
//! | Step | Guest | Seam |
//! |---|---|---|
//! | 1 | `E` 0, `E+0x1120` clear, or `E+8` not 1: return | [`enter`]: no input, the stream untouched |
//! | 2 | the seed word's place `[0x4e7408]`, read once | [`enter`] |
//! | 3 | for slot `i` in `0..16` with bit `i` of `R+8` set: `y = R+0x14+0x5c*i`, `x = y-4` | [`enter`]: `TickInput::sticks`, in slot order |
//! | 4 | the stream steps `sim_world::rng::stick_draws` times per slot and is stored | the row; [`leave`] stores it |
//!
//! The guest body (`0x138db0..0x138e3d`) calls nothing, so the row has no callee.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_world::{Rng, World};

/// The row's guest entry.
pub const ENTRY: u32 = 0x0013_8db0;
/// The game engine globals pointer.
pub const ENGINE: u32 = crate::game_seam::engine::ENGINE;
/// `E+0x1120`: the game is running.
const RUNNING: u32 = 0x1120;
/// `E+8`: the machine's mode; 1 steps the seed.
const MODE: u32 = 8;
/// The shared seeds' pointer.
pub const SEEDS: u32 = guest_layout::points::RANDOM_SEEDS.base;
/// Before the row: the gates, then the sticks of the set slots of
/// `world.input` (the tick's [`sim_world::TickInput`]) into its `random`
/// and, when there is a stick, the stream from the guest's seed word. A
/// closed gate leaves no sticks and the stream as it is.
pub fn enter(m: &dyn GuestMemory, world: &mut World) -> Result<(), MemFault> {
    world.input.random = None;
    let e = m.u32(ENGINE)?;
    if e == 0 || m.u8(e.wrapping_add(RUNNING))? == 0 || m.u32(e.wrapping_add(MODE))? != 1 {
        return Ok(());
    }
    let seeds = m.u32(SEEDS)?;
    let sticks = world.input.sticks();
    if !sticks.is_empty() {
        world.rng = Rng::new(m.u32(seeds)?);
    }
    world.input.random = Some(sticks);
    Ok(())
}

/// After the row: the stream back into the guest's seed word, when the row
/// stepped it.
pub fn leave(world: &World, m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    if world.input.random.as_ref().is_some_and(|sticks| !sticks.is_empty()) {
        let seeds = m.u32(SEEDS)?;
        m.set_u32(seeds, world.rng.state())?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use sim_players::input_random::{READS, ROW, RandomInput, WRITES, input_random};
    use sim_world::Access;

    const E: u32 = 0x0064_0000;
    const SEED: u32 = 0x0064_2000;
    const R: u32 = 0x0064_4000;
    /// `R+8`: the record's slot mask.
    const MASK: u32 = 8;
    /// `R+0x14`: slot 0's `y`; `x` is the word before it.
    const FIRST: u32 = 0x14;
    /// A slot's stride in the record.
    const SLOT: u32 = 0x5c;

    /// The tick's input from the record, then the row's seam over it: the
    /// envelope's order.
    fn enter_from(g: &FakeGuest, w: &mut World) -> Result<(), MemFault> {
        w.input = super::super::tick_input::import(g, R)?;
        enter(g, w)
    }

    /// No engine globals: the row's gate is closed.
    pub(crate) fn idle(g: &mut FakeGuest) {
        g.map(ENGINE & !0xfff, 0x1000);
    }

    fn guest(mode: u32, mask: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(R, 0x1000);
        g.put_u32(ENGINE, E).put_u8(E + RUNNING, 1).put_u32(E + MODE, mode);
        g.put_u32(SEEDS, SEED).put_u32(SEED, 7);
        g.put_u32(R + MASK, mask);
        g
    }

    fn slot(g: &mut FakeGuest, i: u32, x: f32, y: f32) {
        g.put_f32(R + FIRST + SLOT * i - 4, x).put_f32(R + FIRST + SLOT * i, y);
    }

    /// The row over the world's input: the same stream the system steps.
    fn step(world: &mut World) {
        let input = world.input.random.clone().map(|sticks| RandomInput { sticks });
        input_random(&mut Access::new(world, ROW, READS, WRITES), input.as_ref());
    }

    #[test]
    fn idle_does_nothing() {
        let mut g = FakeGuest::new();
        idle(&mut g);
        let mut w = World::new(1);
        enter(&g, &mut w).unwrap();
        assert_eq!(w.input.random, None);
        leave(&w, &mut g).unwrap();
    }

    #[test]
    fn only_mode_one_with_the_game_running_imports() {
        let mut w = World::new(1);
        enter_from(&guest(2, 1), &mut w).unwrap();
        assert_eq!(w.input.random, None);
        let mut g = guest(1, 1);
        g.put_u8(E + RUNNING, 0);
        enter_from(&g, &mut w).unwrap();
        assert_eq!(w.input.random, None);
        let mut g = guest(1, 1);
        g.put_u32(ENGINE, 0);
        enter_from(&g, &mut w).unwrap();
        assert_eq!(w.input.random, None);
    }

    #[test]
    fn the_set_slots_import_their_sticks_in_order() {
        let mut g = guest(1, 1 << 0 | 1 << 3 | 1 << 15);
        slot(&mut g, 0, 1.0, 2.0);
        slot(&mut g, 1, 9.0, 9.0);
        slot(&mut g, 3, -1.0, -2.0);
        slot(&mut g, 15, 0.5, 0.25);
        let mut w = World::new(1);
        enter_from(&g, &mut w).unwrap();
        assert_eq!(w.input.random, Some(vec![(1.0, 2.0), (-1.0, -2.0), (0.5, 0.25)]));
        assert_eq!(w.rng.state(), 7, "the stream is the guest's seed word");
    }

    #[test]
    fn the_stream_is_stored_back_stepped() {
        let mut g = guest(1, 1 << 0 | 1 << 3 | 1 << 15);
        slot(&mut g, 0, 1.0, 1.0);
        slot(&mut g, 3, -1.0, -1.0);
        slot(&mut g, 15, 0.0, 0.0);
        let mut w = World::new(1);
        enter_from(&g, &mut w).unwrap();
        step(&mut w);
        leave(&w, &mut g).unwrap();
        let mut want = Rng::new(7);
        want.step(5 + 10 + 8);
        assert_eq!(g.u32(SEED).unwrap(), want.state());
    }

    #[test]
    fn no_set_slot_leaves_the_seed_unwritten() {
        let mut g = guest(1, 0);
        let mut w = World::new(99);
        enter_from(&g, &mut w).unwrap();
        step(&mut w);
        leave(&w, &mut g).unwrap();
        assert_eq!(g.u32(SEED).unwrap(), 7);
        assert_eq!(w.rng.state(), 99, "the world's stream is not read from the guest");
    }
}
