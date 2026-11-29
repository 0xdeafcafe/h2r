//! Differential cases for `flocks`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};
use sim_ai::records::Actor;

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

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        // eax: the wander at a block the harness seeds; edi: the output; bl: flat; stack: amp, lo, hi.
        sim_ai::case!(0x295600, "wander, flat", seed: |_| {}, args: Args::none().with_reg(Reg::Ebx, 1).with_stack(0, 1.0f32.to_bits()).with_stack(1, 1.0f32.to_bits()).with_stack(2, 2.0f32.to_bits()), compare: [Rng, Objects]),
        // The tables are static; the image's initialisers have set `[0x55e5b0]` to `[0x55e5b8]` by now.
        sim_ai::case!(0x292130, "the flock direction tables", seed: |_| {}, args: Args::none(), compare: [FlockTables]),
        sim_ai::case!(0x293830,"step every flock, none made", seed: active_actor, args: Args::none(), compare: [Flocks, Rng]),
        sim_ai::case!(0x295970, "reset the script globals", seed: active_actor, args: Args::none(), compare: [ScriptGlobals]),
        sim_ai::case!(0x295bd0, "pick actors for the scripts", seed: active_actor, args: Args::none().with_stack(0, 1), compare: [Rng, ScriptGlobals]),
        sim_ai::case!(0x2959c0, "script notice state", seed: active_actor, args: Args::none(), compare: [Rng, ScriptGlobals]),
    ]
}
