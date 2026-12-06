//! Differential cases for `clumps::membership`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Clump, Prop, PropRef};

const NONE: u32 = u32::MAX;

/// AI on and enabled, no clumps.
fn on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

/// `on`, one clump (slot 0) of state 1 with no props and no actors.
fn clump(f: &mut Fixture) {
    on(f);
    let h = f.ai.clumps.alloc(Clump::default()).expect("room");
    let c = f.ai.clumps.get_mut(h).expect("live");
    c.set_first_prop(NONE);
    c.set_first_actor(NONE);
    c.set_o24(2);
    c.set_o26(1);
}

/// `clump`, with two props (slots 0 and 1, the second first in the chain).
fn props(f: &mut Fixture) {
    clump(f);
    let a = f.ai.props.alloc(Prop::default()).expect("room");
    let b = f.ai.props.alloc(Prop::default()).expect("room");
    let pa = f.ai.props.get_mut(a).expect("live");
    pa.set_next(NONE);
    pa.set_first_ref(NONE);
    pa.set_oc(1);
    let pb = f.ai.props.get_mut(b).expect("live");
    pb.set_next(a.raw());
    pb.set_first_ref(NONE);
    pb.set_oc(5);
    let ch = f.ai.clumps.handle_at(0).expect("live");
    f.ai.clumps.get_mut(ch).expect("live").set_first_prop(b.raw());
}

/// `props`, with a reference (slot 0) to the first prop whose chain links are none.
fn with_reference(f: &mut Fixture) {
    props(f);
    let mut r = PropRef::default();
    r.set_actor(NONE);
    r.set_prop(0);
    r.set_prev(NONE);
    r.set_next(NONE);
    r.set_prev_of_prop(NONE);
    r.set_next_of_prop(NONE);
    r.set_track(NONE);
    let r = f.ai.prop_refs.alloc(r).expect("room");
    let ph = f.ai.props.handle_at(0).expect("live");
    f.ai.props.get_mut(ph).expect("live").set_first_ref(r.raw());
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x269de0, "no object: nothing is judged", seed: clump, args: Args::none().with_stack(0, NONE).with_mem(Slot::Stack(2), &[0; 100 * 4]).with_mem(Slot::Stack(3), &[0]), compare: [Mem, Globals]),
        sim_ai::case!(0x269e60, "an object that is not there: the block is zeroed", seed: clump, args: Args::none().with_stack(2, NONE).with_stack(4, 1).with_mem(Slot::Stack(3), &[7; 4]), compare: [Ret, Mem]),
        sim_ai::case!(0x26a210, "a clump with no props", seed: clump, args: Args::none().with_reg(Reg::Eax, 0), compare: [Props, PropRefs]),
        sim_ai::case!(0x26a310, "a prop of an object with no rule", seed: props, args: Args::none().with_reg(Reg::Ecx, 1), compare: [Props, Objects]),
        sim_ai::case!(0x26a480, "a limit above every prop's level lets go of all", seed: props, args: Args::none().with_stack(0, 9), compare: [Ret, Props, PropRefs, Clumps, Tracks]),
        sim_ai::case!(0x26a480, "a limit below every prop's level lets go of none", seed: props, args: Args::none().with_stack(0, 0), compare: [Ret, Props, Clumps]),
        sim_ai::case!(0x26a4f0, "a level below the clump's limit", seed: clump, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Ret, Props, Clumps]),
        sim_ai::case!(0x26a4f0, "room for a prop", seed: clump, args: Args::none().with_stack(0, 0).with_stack(1, 3), compare: [Ret, Props, Clumps]),
        sim_ai::case!(0x26a740, "an object that is not there", seed: clump, args: Args::none(), compare: [Ret, Props, Clumps]),
        sim_ai::case!(0x26a780, "a block of a missing object", seed: clump, args: Args::none().with_mem(Slot::Reg(Reg::Ebx), &[1, 0, 0]), compare: [Ret, Props, Clumps]),
        sim_ai::case!(0x26a7d0, "a prop copied onto another", seed: props, args: Args::none().with_reg(Reg::Edx, 1), compare: [Props]),
        sim_ai::case!(0x26a860, "a prop copied for the clump", seed: props, args: Args::none(), compare: [Ret, Props, Clumps]),
        sim_ai::case!(0x26a8d0, "a reference to a prop", seed: props, args: Args::none(), compare: [Ret, PropRefs]),
        sim_ai::case!(0x26a960, "a prop linked into a clump with no actors", seed: props, args: Args::none().with_stack(0, 1), compare: [Props, PropRefs, Clumps]),
        sim_ai::case!(0x26aa40, "a reference put at the head of an actor's", seed: with_reference, args: Args::none(), compare: [Actors, PropRefs]),
        sim_ai::case!(0x26aaf0, "a prop with a reference is taken from its clump", seed: with_reference, args: Args::none(), compare: [Props, PropRefs, Clumps, Tracks]),
        sim_ai::case!(0x26abd0, "a reference leaves its actor's chain", seed: with_reference, args: Args::none(), compare: [Actors, PropRefs]),
        sim_ai::case!(0x26ac60, "a reference leaves its prop's chain", seed: with_reference, args: Args::none(), compare: [Props, PropRefs]),
        sim_ai::case!(0x26ace0, "an actor with no clump", seed: clump, args: Args::none().with_stack(1, 1), compare: [Ret, Props, PropRefs, Clumps]),
        sim_ai::case!(0x26add0, "a prop that is wanted", seed: props, args: Args::none(), compare: [Ret]),
        sim_ai::case!(0x26ae30, "no clump holds the object", seed: props, args: Args::none(), compare: [Props, PropRefs, Clumps, Tracks]),
        sim_ai::case!(0x26b120, "no prop of the object", seed: props, args: Args::none().with_reg(Reg::Edi, 3), compare: [Ret]),
        sim_ai::case!(0x26b1d0, "an actor with no references", seed: clump, args: Args::none(), compare: [Actors, PropRefs]),
        sim_ai::case!(0x26b290, "a clump with no actors", seed: clump, args: Args::none(), compare: [Clumps]),
    ]
}
