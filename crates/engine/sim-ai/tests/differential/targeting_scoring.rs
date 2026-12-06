//! Differential cases for `targeting::scoring` and `targeting::upkeep`. Every actor is slot 0, active, in no clump or
//! squad, with no unit, target, command script or prop references; a case that goes further than a function's first
//! exits seeds what that path reads.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};
use sim_ai::records::Actor;

const NONE: u32 = u32::MAX;

/// AI on and enabled, one active actor (slot 0) with nothing to look at.
fn actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_active(1);
    a.set_unit(NONE);
    a.set_clump(NONE);
    a.set_squad(NONE);
    a.set_prop_refs(NONE);
    a.set_character(NONE);
    a.set_command_script(NONE);
    a.set_o26c(NONE);
    a.set_o338(NONE);
    a.set_team(-1);
}

/// `actor`, but not active.
fn inactive(f: &mut Fixture) {
    actor(f);
    let h = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(h).expect("live").set_active(0);
}

/// `actor`, held at the level 1 with an alertness of 0.
fn level_one(f: &mut Fixture) {
    actor(f);
    let h = f.ai.actors.handle_at(0).expect("seeded");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_level2(1);
    a.set_o88(4);
}

/// `actor` on a team, with looks held from an earlier update.
fn looks(f: &mut Fixture) {
    actor(f);
    let h = f.ai.actors.handle_at(0).expect("seeded");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_o3dc(1);
    a.set_o3dd(1);
    a.set_o3de(1);
    a.set_o3df(1);
    a.set_o3e0(5);
    a.set_o3e2(5);
    a.set_o3d8(2.0);
    a.set_level2(3);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x264b50, "an inactive actor looks at nothing", seed: inactive, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 0).with_stack(3, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x265680, "no target kind", seed: actor, args: Args::none().with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x265bb0, "an actor with no references", seed: actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors, Tracks]),
        sim_ai::case!(0x265cb0, "an actor with no references", seed: actor, args: Args::none().with_reg(Reg::Ebx, 0), compare: [Actors, Tracks]),
        sim_ai::case!(0x2662f0, "an idle actor is held at 1", seed: actor, args: Args::none().with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x2662f0, "the held level counts a tick", seed: level_one, args: Args::none().with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x266540, "no target reference", seed: actor, args: Args::none().with_stack(0, 0), compare: [Actors, Props]),
    ]
}

pub fn upkeep_cases() -> Vec<Case> {
    use Cmp::*;
    vec![sim_ai::case!(0x267c50, "an actor with no team lets its looks go", seed: looks, args: Args::none().with_stack(0, 0), compare: [Actors])]
}
