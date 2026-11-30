//! Differential cases for `lifecycle`: the AI's map slots (docs/rewrites/engine/world-teardown.md, lane L4).
//! Each compares the whole store and, through `Valid`, every array's valid byte.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::Args;
use sim_ai::records::Actor;

/// An enabled AI with an actor, so the new map has something to clear and the disposal has an
/// array to invalidate.
fn dirty(f: &mut Fixture) {
    f.ai.globals.set_enabled(1);
    f.ai.actors.alloc(Actor::default()).expect("room");
}

/// A multiplayer game (`[[0x4e6948]+8]` is 2) with an enabled, populated AI.
fn multiplayer(f: &mut Fixture) {
    dirty(f);
    f.engine_mode = 2;
}

/// The AI disabled: the disposal returns at once.
fn disabled(f: &mut Fixture) {
    f.ai.actors.alloc(Actor::default()).expect("room");
    f.ai.globals.set_enabled(0);
}

/// Arrays that an earlier disposal invalidated: the new map makes them valid again.
fn disposed(f: &mut Fixture) {
    dirty(f);
    f.ai.actors.set_valid(false);
    f.ai.props.set_valid(false);
    f.ai.squads.set_valid(false);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1c79e0, "multiplayer: only the enabled byte is cleared", seed: multiplayer, args: Args::none(), compare: [Globals, Actors, Valid]),
        sim_ai::case!(0x1c79e0, "campaign: the level's reset", seed: dirty, args: Args::none(), compare: [Globals, PlayerSlots, Actors, Swarms, Props, PropRefs, Tracks, Clumps, Joints, FiringSets, Flocks, CommandScripts, CsRecords, CsContext, ScriptGlobals, SwarmGlobals, FlockGlobals, Valid]),
        sim_ai::case!(0x1c79e0, "campaign: arrays disposed before come back valid", seed: disposed, args: Args::none(), compare: [Actors, Squads, Props, Valid]),
        sim_ai::case!(0x1c7b20, "enabled: the arrays stop being valid, the AI is disabled", seed: dirty, args: Args::none(), compare: [Globals, Actors, Swarms, Flocks, Squads, Vocalisations, Valid]),
        sim_ai::case!(0x1c7b20, "disabled: nothing changes", seed: disabled, args: Args::none(), compare: [Globals, Actors, Valid]),
        sim_ai::case!(0x1fb330, "the recorded array is valid and empty", seed: |f| f.ai.recorded.set_valid(false), args: Args::none(), compare: [Recorded, Valid]),
        sim_ai::case!(0x1fb350, "the recorded array stops being valid", seed: |_| {}, args: Args::none(), compare: [Recorded, Valid]),
    ]
}
