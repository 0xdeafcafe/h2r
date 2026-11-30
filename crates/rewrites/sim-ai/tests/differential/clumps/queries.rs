//! Differential cases for `clumps::queries`. None of these functions has an entry, so the harness counts and skips
//! them; the cases hold the seeds and arguments the entry would be driven with, and `src/clumps/queries/tests.rs`
//! runs the ports over the same seeds.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Clump, Prop, PropRef};

use crate::seed;

const NONE: u32 = u32::MAX;

/// AI on and enabled.
fn on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

/// `on`, one clump (slot 0) stamped at tick 0, team 2, with its byte `+0x30` set.
fn aged(f: &mut Fixture) {
    on(f);
    let c = f.ai.clumps.alloc(Clump::default()).expect("room");
    let c = f.ai.clumps.get_mut(c).expect("live");
    c.set_team(2);
    c.set_o30(1);
}

/// `on`, two clumps of team 3 (slots 0 and 1), clump 1 holding a prop (slot 1) of object 5 that has one reference
/// (slot 0) in state 1 held by actor 9; slot 0 of the props is the prop asking, of the same object.
fn two_clumps(f: &mut Fixture) {
    on(f);
    for _ in 0..2 {
        let c = f.ai.clumps.alloc(Clump::default()).expect("room");
        let c = f.ai.clumps.get_mut(c).expect("live");
        c.set_team(3);
        c.set_first_prop(NONE);
        c.set_first_actor(NONE);
    }
    for object in [5u32, 5] {
        let p = f.ai.props.alloc(Prop::default()).expect("room");
        let p = f.ai.props.get_mut(p).expect("live");
        p.set_object(object);
        p.set_next(NONE);
        p.set_first_ref(NONE);
    }
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let r = f.ai.prop_refs.get_mut(r).expect("live");
    r.set_actor(9);
    r.set_o24(1);
    r.set_next_of_prop(NONE);
    let p1 = f.ai.props.handle_at(1).expect("seeded");
    f.ai.props.get_mut(p1).expect("live").set_first_ref(0);
    let c1 = f.ai.clumps.handle_at(1).expect("seeded");
    f.ai.clumps.get_mut(c1).expect("live").set_first_prop(1);
}

/// `two_clumps` with an object (slot 0, kind 0) the props name, so `26ba60` reads its body.
fn with_object(f: &mut Fixture) {
    two_clumps(f);
    let o = seed::object(f, 0, 0).raw();
    for i in 0..2 {
        let p = f.ai.props.handle_at(i).expect("seeded");
        f.ai.props.get_mut(p).expect("live").set_object(o);
    }
}

/// `with_object` with the actors of clump 0 chained: actor 0 holds the reference (slot 0) in state 1.
fn with_actor(f: &mut Fixture) {
    with_object(f);
    let a = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(a).expect("live");
    a.set_next_in_clump(NONE);
    a.set_o338(0);
    a.set_prop_refs(0);
    let c0 = f.ai.clumps.handle_at(0).expect("seeded");
    f.ai.clumps.get_mut(c0).expect("live").set_first_actor(0);
}

/// A table entry of floats for the callbacks, at `Stack(2)`: `+8`, `+0xc` and `+0x14` as given.
fn block(at8: f32, atc: f32, at14: f32) -> Vec<u32> {
    [0.0f32, 0.0, at8, atc, 0.0, at14].iter().map(|f| f.to_bits()).collect()
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let zero = block(0.0, 1.0, 0.0);
    let busy = block(1.0, 1.0, 1.0);
    vec![
        sim_ai::case!(0x26b630, "the clump's actor count is cleared", seed: aged, args: Args::none().with_stack(0, 0), compare: [Ret, Clumps]),
        sim_ai::case!(0x26b660, "a clump stamped at tick 0 is young at tick 0", seed: aged, args: Args::none().with_stack(0, 0), compare: [Ret, Clumps]),
        sim_ai::case!(0x26b6b0, "the float at +8 is zero", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(2), &zero), compare: [Ret]),
        sim_ai::case!(0x26b6b0, "the float at +8 is not", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(2), &busy), compare: [Ret]),
        sim_ai::case!(0x26b6e0, "the float at +0xc is above zero", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(2), &busy), compare: [Ret]),
        sim_ai::case!(0x26b700, "the first float is zero", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(2), &zero), compare: [Ret]),
        sim_ai::case!(0x26b700, "neither is", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(2), &busy), compare: [Ret]),
        sim_ai::case!(0x26b750, "the float at +0x14 is above zero", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(2), &busy), compare: [Ret]),
        sim_ai::case!(0x26b770, "a clump is stamped", seed: aged, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps]),
        sim_ai::case!(0x26b770, "none is not", seed: aged, args: Args::none().with_reg(Reg::Eax, NONE), compare: [Clumps]),
        sim_ai::case!(0x26b8a0, "a held reference of another holder", seed: two_clumps, args: Args::none().with_reg(Reg::Ecx, 1).with_reg(Reg::Ebx, 3), compare: [Ret]),
        sim_ai::case!(0x26b8a0, "the holder's own reference", seed: two_clumps, args: Args::none().with_reg(Reg::Ecx, 1).with_reg(Reg::Ebx, 9), compare: [Ret]),
        sim_ai::case!(0x26b900, "the other clump holds the object's prop", seed: two_clumps, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 9).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x26b900, "the prop itself is held", seed: two_clumps, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, 3).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x26ba40, "no clump takes it", seed: two_clumps, args: Args::none().with_reg(Reg::Ecx, NONE).with_stack(0, 3).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x26ba40, "a clump", seed: two_clumps, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 3).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x26ba60, "no clump", seed: with_object, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 3).with_stack(1, NONE), compare: [Ret]),
        sim_ai::case!(0x26ba60, "a team that is not the side", seed: with_object, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 3).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x26ba60, "the clump's actor holds a reference", seed: with_actor, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 3).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x26bc60, "two clumps of one side", seed: two_clumps, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26bc60, "the AI off", seed: |f| { two_clumps(f); f.ai.globals.set_enabled(0); }, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26bda0, "the first actor", seed: with_actor, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Stack(0), &[0, 0]), compare: [Mem]),
        sim_ai::case!(0x26bdd0, "the end of the chain", seed: with_actor, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[0, NONE]), compare: [Ret, Mem]),
        sim_ai::case!(0x26bdd0, "an actor", seed: with_actor, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[0, 0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26be00, "the actor's first reference", seed: with_actor, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Stack(0), &[0, 0]), compare: [Mem]),
        sim_ai::case!(0x26be30, "the end of the chain", seed: with_actor, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[0, NONE]), compare: [Ret, Mem]),
        sim_ai::case!(0x26be30, "a reference", seed: with_actor, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[0, 0]), compare: [Ret, Mem]),
        sim_ai::case!(0x26be60, "a biped in state 1", seed: |f| { let o = seed::object(f, 0, 0); seed::set_u8(f, o, 0x3dc, 1); seed::set_u8(f, o, 0x348, 1); }, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26be60, "any other", seed: |f| { seed::object(f, 0, 0); }, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26bf10, "a biped with a place", seed: |f| { let o = seed::object(f, 0, 0); seed::set_u32(f, o, 0x354, 0); }, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x26bf10, "a biped without", seed: |f| { let o = seed::object(f, 0, 0); seed::set_u32(f, o, 0x354, NONE); seed::set_u32(f, o, 0x350, 7); }, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x26bf10, "a vehicle", seed: |f| { seed::object(f, 0xc, 0); }, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x26bf10, "any other kind", seed: |f| { seed::object(f, 6, 0); }, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x26bfa0, "a biped's place", seed: |f| { seed::object(f, 0, 0); }, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Stack(0), &[NONE]).with_mem(Slot::Stack(1), &[0; 4]), compare: [Mem]),
        sim_ai::case!(0x26bfa0, "a vehicle's place", seed: |f| { seed::object(f, 1, 0); }, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Stack(0), &[NONE]).with_mem(Slot::Stack(1), &[0; 4]), compare: [Mem]),
        sim_ai::case!(0x26bfa0, "any other kind, no pathfinding element", seed: |f| { seed::object(f, 6, 0); }, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Stack(0), &[NONE]).with_mem(Slot::Stack(1), &[0; 4]), compare: [Mem]),
    ]
}
