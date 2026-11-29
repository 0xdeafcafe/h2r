//! Differential cases for `perception`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Actor;

/// One actor, no command script, no clump, no prop references.
fn lone(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_command_script(u32::MAX);
    a.set_clump(u32::MAX);
    a.set_prop_refs(u32::MAX);
    a.set_team(-1);
    a.set_unit(u32::MAX);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x25aa10, "no command script", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x25aad0, "no command script", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Stack(0), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x25ab50, "none handle", seed: lone, args: Args::none().with_reg(Reg::Edx, u32::MAX), compare: [Ret]),
        sim_ai::case!(0x25aba0, "empty impulses", seed: lone, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors]),
        sim_ai::case!(0x25bba0, "state timer set", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 7), compare: [Actors]),
        sim_ai::case!(0x25bc20, "state timer set", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 7), compare: [Actors]),
        sim_ai::case!(0x25a130, "kind 0, the unit's own facing", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edx, u32::MAX).with_mem(Slot::Reg(Reg::Ecx), &[0, 0, 0, 0, 0, 0]), compare: [Mem]),
        sim_ai::case!(0x25ace0, "level not above the held one", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, u32::MAX).with_stack(0, 0).with_mem(Slot::Stack(1), &[0, 0]), compare: [Actors]),
        sim_ai::case!(0x25b620, "actor without a clump", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0).with_stack(0, 1), compare: [Actors]),
        sim_ai::case!(0x25b910, "reference is not the target", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0), compare: [Actors, Rng]),
        sim_ai::case!(0x25bf10, "teams apart", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edx, u32::MAX).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x25c050, "no target reference", seed: lone, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_reg(Reg::Ecx, 0), compare: [Actors, PlayerSlots]),
        sim_ai::case!(0x25c3e0, "the empty observation", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 27]), compare: [Mem]),
        sim_ai::case!(0x25c440, "the empty track block", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 46]), compare: [Mem]),
        sim_ai::case!(0x25c4e0, "reference with no track", seed: |_| {}, args: Args::none().with_reg(Reg::Eax, 0), compare: [Tracks, Props]),
        sim_ai::case!(0x25c170, "arrays made", seed: |_| {}, args: Args::none(), compare: [Props, PropRefs, Tracks]),
    ]
}
