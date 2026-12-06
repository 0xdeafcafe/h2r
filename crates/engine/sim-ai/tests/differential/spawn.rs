//! Differential cases for `spawn` (lane 8): each function's early exit or smallest path. No function of
//! the module has an `ENTRIES` row yet, so the harness skips the cases until the hooks lane adds them;
//! the character and scenario tags are guest data the harness writes from `Fixture::tags`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};

use crate::seed::NONE;

/// An AI that is on, with no actors, squads or objects.
fn empty(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1dfb90, "a character with no tag views", seed: empty, args: Args::none().with_stack(0, NONE), compare: [Ret, Actors, Globals]),
        sim_ai::case!(0x1e0160, "no squad, no unit", seed: empty, args: Args::none().with_reg(Reg::Eax, NONE).with_reg(Reg::Edx, NONE).with_stack(0, NONE).with_stack(1, 0), compare: [Ret, Actors, Squads, Objects]),
        sim_ai::case!(0x1e02f0, "no squad, no swarm", seed: empty, args: Args::none().with_reg(Reg::Eax, NONE).with_reg(Reg::Edx, NONE).with_stack(0, NONE).with_stack(1, NONE).with_stack(2, 0), compare: [Ret, Actors, Squads, Objects]),
        sim_ai::case!(0x1e04a0, "no weapon definitions", seed: empty, args: Args::none().with_reg(Reg::Eax, NONE).with_stack(0, NONE).with_stack(1, NONE).with_stack(2, NONE).with_stack(3, 0), compare: [Objects, Rng]),
        sim_ai::case!(0x1e06b0, "a character with no variants", seed: empty, args: Args::none().with_reg(Reg::Eax, NONE), compare: [Ret]),
        sim_ai::case!(0x1e0850, "a character with no block at +0x34", seed: empty, args: Args::none().with_stack(0, NONE).with_stack(1, NONE).with_stack(2, 0).with_stack(3, 0), compare: [Ret, Actors, Squads, Objects]),
        sim_ai::case!(0x1e0d50, "an actor with no unit takes none", seed: empty, args: Args::none().with_reg(Reg::Edi, NONE).with_stack(0, NONE), compare: [Actors, Objects]),
    ]
}
