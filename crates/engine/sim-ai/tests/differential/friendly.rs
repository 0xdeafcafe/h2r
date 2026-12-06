//! Differential cases for `friendly`. The objects a case names (a biped for `df5f0` to place) are
//! the harness's to add, as in `swarms`; the actors and the clump are seeded here.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Clump};

/// Two actors in one clump, slot 0 and slot 1, each driving the unit in object slot 0 and 1; the
/// first is the one the checks run for. The team is none, so the players are not listed.
fn clump_mates(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let clump = f.ai.clumps.alloc(Clump::default()).expect("room");
    let first = f.ai.actors.alloc(Actor::default()).expect("room");
    let second = f.ai.actors.alloc(Actor::default()).expect("room");
    f.ai.clumps.get_mut(clump).expect("live").set_first_actor(first.raw());
    for (h, unit, next) in [(first, 0u32, second.raw()), (second, 1, u32::MAX)] {
        let a = f.ai.actors.get_mut(h).expect("live");
        a.set_clump(clump.raw());
        a.set_unit(unit);
        a.set_next_in_clump(next);
        a.set_o26c(u32::MAX);
        a.set_prop_refs(u32::MAX);
        a.set_team(-1);
    }
}

/// One actor with no clump, no prop reference and no team: the list is empty.
fn lone_actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_clump(u32::MAX);
    a.set_prop_refs(u32::MAX);
    a.set_team(-1);
}

fn vec3(x: f32, y: f32, z: f32) -> [u32; 3] {
    [x.to_bits(), y.to_bits(), z.to_bits()]
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        // esi: the element (ten words, written); edi: the object; stack 0: the prop reference.
        sim_ai::case!(0x1c8940, "a candidate for an object", seed: lone_actor, args: Args::none().with_reg(Reg::Edi, 0).with_stack(0, u32::MAX).with_mem(Slot::Reg(Reg::Esi), &[0; 10]), compare: [Mem]),
        // stack 0: the actor; 1: the limit; 2: the output (two elements of ten words).
        sim_ai::case!(0x1c89b0, "friendlies of a lone actor", seed: lone_actor, args: Args::none().with_stack(0, 0).with_stack(1, 2).with_mem(Slot::Stack(2), &[0; 20]), compare: [Ret, Mem]),
        sim_ai::case!(0x1c89b0, "friendlies from the clump, limit one", seed: clump_mates, args: Args::none().with_stack(0, 0).with_stack(1, 1).with_mem(Slot::Stack(2), &[0; 20]), compare: [Ret, Mem, Objects]),
        // eax: the direction; ecx: the actor; stack 0: the object to leave out, 1: the origin, 2: the tag out.
        sim_ai::case!(0x1c8d20, "ray past a lone actor", seed: lone_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, u32::MAX).with_mem(Slot::Reg(Reg::Eax), &vec3(0.0, 0.0, -1.0)).with_mem(Slot::Stack(1), &vec3(0.0, 0.0, 1.0)).with_mem(Slot::Stack(2), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x1c8d20, "ray past the clump mates", seed: clump_mates, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, u32::MAX).with_mem(Slot::Reg(Reg::Eax), &vec3(1.0, 0.0, 0.0)).with_mem(Slot::Stack(1), &vec3(0.0, 0.0, 1.0)).with_mem(Slot::Stack(2), &[0]), compare: [Ret, Mem, Objects]),
        // eax: the velocity; ecx: the actor; edx: the start; stack: time, gravity, the object to pass, the flag.
        sim_ai::case!(0x1c9290, "arc of a lone actor", seed: lone_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 1.0f32.to_bits()).with_stack(1, (-9.8f32).to_bits()).with_stack(2, u32::MAX).with_stack(3, 0).with_mem(Slot::Reg(Reg::Eax), &vec3(3.0, 0.0, 2.0)).with_mem(Slot::Reg(Reg::Edx), &vec3(0.0, 0.0, 1.0)), compare: [Ret, Mem]),
        sim_ai::case!(0x1c9290, "arc, flagged, short time", seed: lone_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0.1f32.to_bits()).with_stack(1, (-9.8f32).to_bits()).with_stack(2, u32::MAX).with_stack(3, 1).with_mem(Slot::Reg(Reg::Eax), &vec3(0.0, 3.0, 0.0)).with_mem(Slot::Reg(Reg::Edx), &vec3(1.0, 1.0, 1.0)), compare: [Ret, Mem]),
    ]
}
