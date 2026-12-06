//! Differential cases for `firing_positions::eval` (`26c120` to `26d570`).

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::PropRef;

use crate::seed::{self, CHAR, NONE};

/// An actor in slot 0 with no unit.
fn bare(f: &mut Fixture) {
    seed::actor(f, NONE, CHAR);
}

/// An actor in slot 0 whose unit is a biped (kind 0).
fn biped(f: &mut Fixture) {
    let unit = seed::object(f, 0, 0);
    seed::actor(f, unit.raw(), CHAR);
}

/// An actor in slot 0 whose unit is a vehicle (kind 1).
fn vehicle(f: &mut Fixture) {
    let unit = seed::object(f, 1, 0);
    seed::actor(f, unit.raw(), CHAR);
}

/// A prop reference in slot 0 of kind 0 to no object.
fn reference(f: &mut Fixture) {
    f.ai.prop_refs.alloc(PropRef::default()).expect("room");
}

/// One object of kind 1.
fn one_object(f: &mut Fixture) {
    seed::object(f, 1, 0);
}

/// One object of kind 0.
fn one_biped(f: &mut Fixture) {
    seed::object(f, 0, 0);
}

fn nothing(_: &mut Fixture) {}

fn fl(v: f32) -> u32 {
    v.to_bits()
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let point = [fl(1.0), fl(2.0), fl(3.0)];
    let plane = [fl(0.0), fl(0.0), fl(1.0), fl(2.0)];
    vec![
        sim_ai::case!(0x26c120, "an actor with no unit can report", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26c120, "a vehicle's actor can report", seed: vehicle, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26c120, "a biped's actor asks 26be60", seed: biped, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26c240, "no actor behind the object: its place is made", seed: one_object, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Reg(Reg::Eax), &[0; 27]), compare: [Mem]),
        sim_ai::case!(0x26c2d0, "a reference of kind 0 takes the cast down from its point", seed: reference, args: Args::none().with_reg(Reg::Eax, 0), compare: [PropRefs, Props]),
        sim_ai::case!(0x26c380, "a ray above the limit is none", seed: nothing, args: Args::none().with_stack(5, fl(-1.0)), compare: [Ret]),
        sim_ai::case!(0x26c380, "a ray that starts after the limit is none", seed: nothing, args: Args::none().with_stack(4, fl(1.0)), compare: [Ret]),
        sim_ai::case!(0x26c4e0, "a point to itself keeps its raw direction", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &point).with_mem(Slot::Reg(Reg::Ecx), &point).with_mem(Slot::Reg(Reg::Esi), &[0; 9]), compare: [Ret, Mem]),
        sim_ai::case!(0x26cbe0, "a point to itself is clear at once", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &point).with_mem(Slot::Reg(Reg::Ecx), &point), compare: [Ret]),
        sim_ai::case!(0x26d0e0, "a position is cast down", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &point).with_mem(Slot::Reg(Reg::Edx), &[0; 4]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d100, "no out point: the sector only", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[fl(0.0), fl(0.0), fl(1.0)]).with_mem(Slot::Stack(0), &point), compare: [Ret]),
        sim_ai::case!(0x26d290, "a point to itself is clear with the word", seed: nothing, args: Args::none().with_reg(Reg::Edi, 7).with_mem(Slot::Reg(Reg::Ecx), &point).with_mem(Slot::Reg(Reg::Edx), &point).with_mem(Slot::Reg(Reg::Ebx), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d370, "a ray down to the plane", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &plane).with_mem(Slot::Reg(Reg::Edx), &[fl(0.0), fl(0.0), fl(-1.0)]).with_mem(Slot::Reg(Reg::Esi), &[fl(0.0), fl(0.0), fl(5.0)]).with_mem(Slot::Stack(0), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d370, "a ray along the plane is none", seed: nothing, args: Args::none().with_mem(Slot::Reg(Reg::Ecx), &plane).with_mem(Slot::Reg(Reg::Edx), &[fl(1.0), fl(0.0), fl(0.0)]).with_mem(Slot::Reg(Reg::Esi), &[fl(0.0), fl(0.0), fl(5.0)]).with_mem(Slot::Stack(0), &[0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26d3f0, "an object with no cluster makes no set", seed: one_object, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26d500, "a unit whose definition has no block makes no set", seed: one_biped, args: Args::none().with_reg(Reg::Edx, 0), compare: [Ret, FiringSets]),
        sim_ai::case!(0x26d570, "an object with no cluster makes no set", seed: one_object, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret, FiringSets]),
    ]
}
