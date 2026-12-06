//! Differential cases for `firing_positions`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};
use sim_ai::records::FiringSet;

use crate::seed::{self, CHAR, NONE};

/// An actor in slot 0 holding no firing set, and a firing set in slot 0.
fn actor_and_set(f: &mut Fixture) {
    seed::actor(f, NONE, CHAR);
    f.ai.actors.get_mut(f.ai.actors.handle_at(0).expect("seeded")).expect("live").set_o3f4(NONE);
    f.ai.firing_sets.alloc(FiringSet::default()).expect("room");
}

/// `actor_and_set`, the actor already holding the set.
fn holding(f: &mut Fixture) {
    actor_and_set(f);
    f.ai.actors.get_mut(f.ai.actors.handle_at(0).expect("seeded")).expect("live").set_o3f4(f.ai.firing_sets.handle_at(0).expect("seeded").raw());
}

/// The handle the seeded firing set has.
fn first_set() -> u32 {
    let mut f = Fixture::new();
    actor_and_set(&mut f);
    f.ai.firing_sets.handle_at(0).expect("seeded").raw()
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x26dbd0, "an actor takes a firing set", seed: actor_and_set, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, first_set()), compare: [Actors, FiringSets]),
        sim_ai::case!(0x26dbd0, "an actor that holds the set already", seed: holding, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, first_set()), compare: [Actors, FiringSets]),
        sim_ai::case!(0x26def0, "the word is the same", seed: actor_and_set, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 0), compare: [Actors]),
        sim_ai::case!(0x26def0, "a new word, no firing set held", seed: actor_and_set, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 5), compare: [Actors]),
    ]
}
