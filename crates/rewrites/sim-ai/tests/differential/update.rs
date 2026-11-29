//! Differential cases for `update`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::Args;

/// AI on and enabled, the player slots empty.
fn ai_on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1c81c0, "player slots, nobody near", seed: ai_on, args: Args::none(), compare: [PlayerSlots, Objects]),
        sim_ai::case!(0x1c83c0, "the update, AI on", seed: ai_on, args: Args::none(), compare: [Globals, Actors, PlayerSlots, Objects, Rng]),
    ]
}
