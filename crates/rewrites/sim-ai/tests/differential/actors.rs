//! Differential cases for `actors`. Every case seeds one actor in slot 0 (the functions index
//! by the handle's low word, so `eax` is 0 or the handle's index) and compares the actors and the
//! stores the function writes.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};
use sim_ai::records::Actor;

/// One live actor in slot 0, AI on and enabled.
fn one_actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    f.ai.actors.alloc(Actor::default()).expect("the array has room");
}

/// One active actor with a unit set, as `1e46c0`'s active-only pass finds it.
fn active_actor(f: &mut Fixture) {
    one_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_active(1);
    a.set_unit(u32::MAX);
    a.set_other(u32::MAX);
    a.set_character(u32::MAX);
    a.set_clump(u32::MAX);
}

/// An active actor with `o7` set and no unit.
fn other_object_actor(f: &mut Fixture) {
    active_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_o7(1);
}

fn actor_in_eax() -> Args {
    Args::none().with_reg(Reg::Eax, 0)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1df5d0, "team relation, a team none", seed: active_actor, args: Args::none().with_reg(Reg::Ecx, 0xffff).with_reg(Reg::Esi, 1), compare: [Ret]),
        sim_ai::case!(0x1e46c0, "next active actor", seed: active_actor, args: Args::none(), compare: [Ret, Actors]),
        sim_ai::case!(0x1e13f0, "actor without a unit or swarm", seed: active_actor, args: actor_in_eax(), compare: [Ret]),
        sim_ai::case!(0x1e1740, "clear +0x3cc, then the layers", seed: active_actor, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x1e1a00, "delete an actor", seed: active_actor, args: Args::none().with_stack(0, 0).with_stack(1, 1), compare: [Actors, Globals, Props, PropRefs, Tracks, Clumps, Joints, ScriptGlobals]),
        sim_ai::case!(0x1e2150, "drop a prop reference", seed: active_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, 0), compare: [Actors, Swarms, Objects]),
        sim_ai::case!(0x1e1f20, "held weapon, no unit", seed: active_actor, args: actor_in_eax(), compare: [Ret]),
        sim_ai::case!(0x1e22d0, "reset an actor's tables", seed: active_actor, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x1e2a90, "weapon upkeep, no unit", seed: active_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Clumps, Rng, Objects]),
        sim_ai::case!(0x1e2f50, "pick actors and update", seed: active_actor, args: Args::none(), compare: [Actors, Globals, Rng, Objects, Swarms, Clumps]),
        sim_ai::case!(0x1e31b0, "idle packet for a unit", seed: active_actor, args: Args::none().with_reg(Reg::Edi, 0), compare: [Objects]),
        sim_ai::case!(0x1e3240, "teardown", seed: active_actor, args: Args::none(), compare: [Actors, Objects, Swarms]),
        sim_ai::case!(0x1e34e0, "full update of an updating actor", seed: active_actor, args: actor_in_eax(), compare: [Actors, Globals, Rng, Objects]),
        sim_ai::case!(0x1e35f0, "prelude of an actor", seed: active_actor, args: actor_in_eax(), compare: [Ret, Actors, Globals, Objects]),
        // Stack 0: the actor. One that holds the other object only (`o7`, no unit): the upkeep and the tail.
        // The unit path is the harness's to seed with a unit, a vehicle and the scenario's blocks.
        sim_ai::case!(0x1e3b60, "behaviour update, other-object path", seed: other_object_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e36d0, "count the timers", seed: active_actor, args: actor_in_eax(), compare: [Actors]),
        sim_ai::case!(0x1e3790, "notice counters", seed: active_actor, args: actor_in_eax(), compare: [Actors, Globals]),
        sim_ai::case!(0x1e3860, "reset the control block", seed: active_actor, args: actor_in_eax(), compare: [Actors]),
        sim_ai::case!(0x1e4390, "unit control, no unit", seed: active_actor, args: actor_in_eax(), compare: [Actors, Objects]),
        sim_ai::case!(0x1e4b50, "stance block", seed: active_actor, args: Args::none().with_reg(Reg::Ebx, 0), compare: [Ret]),
        sim_ai::case!(0x1e5280, "character weapon block", seed: active_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x1e53e0, "character block 3c", seed: active_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Ret]),
    ]
}
