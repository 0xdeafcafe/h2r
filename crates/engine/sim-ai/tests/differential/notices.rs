//! Differential cases for `notices`: the level's init and the player slot lookups.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Actor;

/// A store with an actor and set globals, so the reset has something to clear.
fn dirty(f: &mut Fixture) {
    f.ai.globals.set_enabled(1);
    f.ai.actors.alloc(Actor::default()).expect("room");
}

/// Slot 0 holds a player, slot 1 none.
fn one_player(f: &mut Fixture) {
    let mut s = f.ai.player_slots.slot(0);
    s.set_player(0x8000_0001);
    f.ai.player_slots.set_slot(0, &s);
    let mut s = f.ai.player_slots.slot(1);
    s.set_player(u32::MAX);
    f.ai.player_slots.set_slot(1, &s);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1c79f6, "reset the AI for a level", seed: dirty, args: Args::none(), compare: [Globals, PlayerSlots, Actors, Swarms, Props, PropRefs, Tracks, Clumps, Joints, FiringSets, Flocks, CommandScripts, CsRecords, CsContext, ScriptGlobals, SwarmGlobals, FlockGlobals]),
        sim_ai::case!(0x1c8010, "level defaults", seed: dirty, args: Args::none(), compare: [Globals, PlayerSlots]),
        sim_ai::case!(0x1c80f0, "add a player to the first free slot", seed: one_player, args: Args::none().with_reg(Reg::Esi, 0x8000_0002), compare: [PlayerSlots]),
        sim_ai::case!(0x1c9500, "unit of another team", seed: dirty, args: Args::none().with_reg(Reg::Ecx, u32::MAX).with_stack(0, 0).with_stack(1, 1), compare: [Ret, Actors, Objects]),
        sim_ai::case!(0x1c95d0, "damage notice, AI off", seed: |_| {}, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 3).with_stack(3, 0.5f32.to_bits()), compare: [Actors, Props, Objects]),
        sim_ai::case!(0x1c9a00, "refresh the props of each actor", seed: dirty, args: Args::none(), compare: [Props, PropRefs, Tracks]),
        sim_ai::case!(0x1c9580, "carrier of an object", seed: dirty, args: Args::none().with_reg(Reg::Edi, u32::MAX).with_stack(0, 1), compare: [Ret]),
        sim_ai::case!(0x1c8180, "find a player's slot by handle", seed: one_player, args: Args::none().with_reg(Reg::Ebx, 0x8000_0001), compare: [Ret]),
        sim_ai::case!(0x1c9c80, "hurt notice, AI off", seed: |_| {}, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edx, 0).with_stack(0, 3).with_stack(1, 0.5f32.to_bits()).with_stack(2, 0).with_stack(3, 0), compare: [Props, PropRefs, Tracks, PlayerSlots, Objects]),
        // No prop references: the walk of `1ca2d0` ends at once, with none (the holder's handle).
        sim_ai::case!(0x1ca2d0, "no prop references, flag clear", seed: dirty, args: Args::none().with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x1ca2d0, "no prop references, flag set", seed: dirty, args: Args::none().with_stack(0, 1), compare: [Ret]),
        sim_ai::case!(0x1ca630, "no holder: false, the out word kept", seed: dirty, args: Args::none().with_mem(Slot::Stack(0), &[0x1234_5678]), compare: [Ret, Mem]),
        sim_ai::case!(0x1ca670, "no holder with the flag", seed: dirty, args: Args::none(), compare: [Ret]),
        sim_ai::case!(0x1c8150, "find a player's slot", seed: one_player, args: Args::none().with_reg(Reg::Edx, 0x8000_0001), compare: [Ret]),
    ]
}
