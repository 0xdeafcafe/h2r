//! Differential cases for `store`: the allocation's init, from a store the harness has dirtied.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::Args;
use sim_ai::records::Actor;

/// A store with an actor and set globals, so the init has something to clear.
fn dirty(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    f.ai.actors.alloc(Actor::default()).expect("room");
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1c7790, "allocate the AI", seed: dirty, args: Args::none(), compare: [Globals, PlayerSlots, Actors, Swarms, SwarmSpawners, FlockGlobals, ScriptGlobals]),
        sim_ai::case!(0x1c7fa0, "zero globals, empty slots", seed: dirty, args: Args::none(), compare: [Globals, PlayerSlots]),
        sim_ai::case!(0x1dfae0, "make the actor array", seed: dirty, args: Args::none(), compare: [Actors, PathRefs, SightCache]),
    ]
}
