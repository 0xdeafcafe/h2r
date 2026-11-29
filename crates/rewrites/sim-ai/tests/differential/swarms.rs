//! Differential cases for `swarms`. Each seeds one swarm in slot 0 with no objects, and one actor
//! that drives it; the object chain is the harness's to add per case (its bodies are the
//! object store's).

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};
use sim_ai::records::{Actor, Swarm};

/// A swarm in slot 0 and the actor in slot 0 that drives it.
fn swarm_and_actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let sw = f.ai.swarms.alloc(Swarm::default()).expect("room");
    let ah = f.ai.actors.alloc(Actor::default()).expect("room");
    let s = f.ai.swarms.get_mut(sw).expect("live");
    s.set_actor(ah.raw());
    s.set_object(u32::MAX);
    let a = f.ai.actors.get_mut(ah).expect("live");
    a.set_other(sw.raw());
    a.set_unit(u32::MAX);
    a.set_character(u32::MAX);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x28d930, "make the swarm array", seed: swarm_and_actor, args: Args::none(), compare: [Swarms, SwarmSpawners]),
        sim_ai::case!(0x28e160, "release an actor's swarm", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors, Swarms, Objects]),
        sim_ai::case!(0x28e200, "free an empty swarm", seed: swarm_and_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Swarms, SwarmSpawners]),
        sim_ai::case!(0x28e390, "take an object out of its swarm", seed: swarm_and_actor, args: Args::none().with_stack(0, 0).with_stack(1, u32::MAX).with_stack(2, 1).with_stack(3, 1), compare: [Ret, Actors, Swarms, Objects]),
        sim_ai::case!(0x28e600, "aim from the up vector", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Objects]),
        sim_ai::case!(0x28f3b0, "steer one object", seed: swarm_and_actor, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Actors, Objects, Rng]),
        sim_ai::case!(0x28f600, "control packet of an object", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Objects]),
        // eax: the actor; stack 0: the object. The harness gives the object its swarm block and the character its 0x68 block.
        sim_ai::case!(0x28e770, "a swarm object's state machine", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28f700, "a swarm's tick", seed: swarm_and_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28fd90, "drop a prop reference from a swarm", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Esi, 0), compare: [Objects]),
        sim_ai::case!(0x28ff90, "idle packet for an object", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Objects]),
        sim_ai::case!(0x290040, "idle packets for a swarm", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Swarms, Objects]),
    ]
}
