//! Differential cases for `flocks`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Flock};

/// AI on, and one active actor with no character.
fn active_actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_active(1);
    a.set_character(u32::MAX);
    a.set_unit(u32::MAX);
}

/// One flock with no definition: a step leaves it as it is.
fn flock_without_definition(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.flocks.alloc(Flock::default()).expect("room");
    let flock = f.ai.flocks.get_mut(h).expect("live");
    flock.set_definition(-1);
    flock.set_first_object(u32::MAX);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        // eax: the wander at a block the harness seeds; edi: the output; bl: flat; stack: amp, lo, hi.
        sim_ai::case!(0x295600, "wander, flat", seed: |_| {}, args: Args::none().with_reg(Reg::Ebx, 1).with_stack(0, 1.0f32.to_bits()).with_stack(1, 1.0f32.to_bits()).with_stack(2, 2.0f32.to_bits()), compare: [Rng, Objects]),
        // The tables are static; the image's initialisers have set `[0x55e5b0]` to `[0x55e5b8]` by now.
        sim_ai::case!(0x292130, "the flock direction tables", seed: |_| {}, args: Args::none(), compare: [FlockTables]),
        // ebx: the flock. The scenario's flock block and the objects a flock holds are the harness's to add.
        sim_ai::case!(0x293b30, "step a flock without a definition", seed: flock_without_definition, args: Args::none().with_reg(Reg::Ebx, 0), compare: [Flocks, Objects, Rng]),
        // edx: the iterator, two words (next, current); the first is none, so nothing is yielded.
        sim_ai::case!(0x2955b0, "the end of a flock's chain", seed: flock_without_definition, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[u32::MAX, 0]), compare: [Ret, Mem]),
        sim_ai::case!(0x293830, "step every flock, none made", seed: active_actor, args: Args::none(), compare: [Flocks, Rng]),
        sim_ai::case!(0x295970, "reset the script globals", seed: active_actor, args: Args::none(), compare: [ScriptGlobals]),
        sim_ai::case!(0x295bd0, "pick actors for the scripts", seed: active_actor, args: Args::none().with_stack(0, 1), compare: [Rng, ScriptGlobals]),
        sim_ai::case!(0x2959c0, "script notice state", seed: active_actor, args: Args::none(), compare: [Rng, ScriptGlobals]),
    ]
}
