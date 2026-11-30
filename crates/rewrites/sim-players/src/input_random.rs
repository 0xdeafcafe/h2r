//! Tick row 2, `input_random` (`0x00138db0`), as a system over the World
//! (docs/rewrites/sim-world/sim-world-design.md, "End-state rows"): it reads the tick's
//! input and writes the shared random stream, so its sets are `input` and
//! `rng`. In mode 1 with the game running, each of the update record's 16
//! action slots whose bit is set steps the stream once per its stick code
//! (4 to 10 draws, [`sim_world::rng::stick_draws`]).
//!
//! The row does not address guest memory. Its input is [`RandomInput`]: the
//! sticks of the set slots in slot order, `None` while a gate is closed
//! (the game engine is not running, or its mode is not 1). The driver builds
//! it from the update record and the game's globals (until `TickInput` and
//! the game store own those); it keeps the stream equal to the guest's seed
//! word `[[0x4e7408]]` around the row while the arena still holds that word.

use sim_world::{Access, StoreId, StoreSet};

/// The row's name in `engine::sim_tick::SYSTEMS`.
pub const ROW: &str = "input_random";
/// The stores the row reads.
pub const READS: StoreSet = StoreSet::of(&[StoreId::Input]);
/// The stores the row writes.
pub const WRITES: StoreSet = StoreSet::of(&[StoreId::Rng]);

/// Action slots in the update record.
pub const SLOTS: u32 = 16;

/// What the row reads of the tick's input: the sticks `(x, y)` of the slots
/// whose bit is set in the record's mask, in slot order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RandomInput {
    pub sticks: Vec<(f32, f32)>,
}

impl RandomInput {
    /// The set slots of `mask` (bit `i` for slot `i`, the rest of the bits
    /// ignored), each read with `stick(slot)`.
    pub fn from_mask(mask: u32, mut stick: impl FnMut(u32) -> (f32, f32)) -> Self {
        Self { sticks: (0..SLOTS).filter(|i| mask & (1 << i) != 0).map(&mut stick).collect() }
    }
}

/// The row. `input` is `None` while a gate is closed: the stream is left
/// as it is. With no stick the stream is not touched either.
pub fn input_random(a: &mut Access<'_>, input: Option<&RandomInput>) {
    let Some(input) = input.filter(|i| !i.sticks.is_empty()) else {
        return;
    };
    a.write(StoreId::Rng).rng.draw_sticks(input.sticks.iter().copied());
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_world::{Rng, World};

    fn run(world: &mut World, input: Option<&RandomInput>) {
        input_random(&mut Access::new(world, ROW, READS, WRITES), input);
    }

    /// The set slots draw in slot order, each stick's code from its signs:
    /// the draws are the lifted phase's (`engine/tests/tick_phases_differential.rs`,
    /// `input_random_matches_lifted`, checks the same stream against `0x138db0`).
    #[test]
    fn the_set_slots_step_the_stream_in_slot_order() {
        let sticks = [(1.0, 1.0), (9.0, 9.0), (-1.0, -1.0), (9.0, 9.0), (0.0, 0.0)];
        let input = RandomInput::from_mask(1 << 0 | 1 << 2 | 1 << 4, |i| sticks[i as usize]);
        assert_eq!(input.sticks, [(1.0, 1.0), (-1.0, -1.0), (0.0, 0.0)]);
        let mut w = World::new(7);
        run(&mut w, Some(&input));
        let mut want = Rng::new(7);
        want.step(5 + 10 + 8);
        assert_eq!(w.rng.state(), want.state());
    }

    #[test]
    fn a_closed_gate_or_no_set_slot_leaves_the_stream() {
        let mut w = World::new(7);
        run(&mut w, None);
        run(&mut w, Some(&RandomInput::default()));
        assert_eq!(w.rng.state(), 7);
    }

    #[test]
    fn a_nan_stick_is_neither_sign() {
        let input = RandomInput { sticks: vec![(f32::NAN, f32::NAN)] };
        let mut w = World::new(3);
        run(&mut w, Some(&input));
        let mut want = Rng::new(3);
        want.step(8);
        assert_eq!(w.rng.state(), want.state());
    }

    #[test]
    #[should_panic(expected = "writes store rng")]
    fn the_row_cannot_write_a_store_it_did_not_declare() {
        let mut w = World::new(1);
        let mut a = Access::new(&mut w, ROW, READS, StoreSet::EMPTY);
        input_random(&mut a, Some(&RandomInput { sticks: vec![(1.0, 1.0)] }));
    }
}
