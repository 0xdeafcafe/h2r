//! Differential cases for `clumps`.

pub mod queries;
pub mod upkeep;

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::Args;
use sim_ai::records::Clump;

/// AI on and enabled, no clumps.
fn on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

/// `on`, one clump (slot 0) that is not active, with an age.
fn idle_clump(f: &mut Fixture) {
    on(f);
    let c = f.ai.clumps.alloc(Clump::default()).expect("room");
    f.ai.clumps.get_mut(c).expect("live").set_o1e(7);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x268510, "AI disabled: nothing is walked", seed: |f| { on(f); f.ai.globals.set_enabled(0); }, args: Args::none(), compare: [Clumps, Globals]),
        sim_ai::case!(0x268510, "no clumps", seed: on, args: Args::none(), compare: [Clumps, Globals]),
        sim_ai::case!(0x268510, "an inactive clump's age is cleared on an aging tick", seed: idle_clump, args: Args::none(), compare: [Clumps, Globals]),
    ]
}
