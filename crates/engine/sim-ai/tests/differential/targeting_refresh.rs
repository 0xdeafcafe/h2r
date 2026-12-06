//! Differential cases for `targeting::refresh`.
//!
//! The functions that take floats in `xmm` registers (`263d70`, `263740`, `263810`) have no argument slot for them
//! in `Args`; their cases run with the registers the fixture leaves, so they check the paths that do not depend
//! on a particular float.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Prop, PropRef};

/// One actor (slot 0, AI on, unit none) with one prop (slot 0) and a reference to it (slot 0, kind 1, state
/// `state`, no track) on its chain; the reference's object is a biped.
fn chained(f: &mut Fixture, state: i16) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_unit(u32::MAX);
    a.set_clump(u32::MAX);
    a.set_prop_refs(0);
    a.set_command_script(u32::MAX);
    a.set_squad(u32::MAX);
    a.set_character(u32::MAX);
    a.set_o26c(u32::MAX);
    a.set_o338(u32::MAX);
    a.set_team(-1);
    a.set_slots_5c([u32::MAX; 8]);
    let o = seed::object(f, 0, 0);
    f.ai.props.alloc(Prop::default()).expect("room");
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_prop(0);
    rr.set_track(u32::MAX);
    rr.set_object(o.raw());
    rr.set_next(u32::MAX);
    rr.set_o18(1);
    rr.set_o24(state);
}

fn with_actor(f: &mut Fixture, set: fn(&mut Actor)) {
    chained(f, 1);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    set(f.ai.actors.get_mut(a).expect("live"));
}

fn with_ref(f: &mut Fixture, set: fn(&mut PropRef)) {
    chained(f, 1);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    set(f.ai.prop_refs.get_mut(r).expect("live"));
}

/// The actor (slot 0) in `eax`.
fn actor_eax() -> Args {
    Args::none().with_reg(Reg::Eax, 0)
}

/// The reference (slot 0) in `esi`.
fn ref_esi() -> Args {
    Args::none().with_reg(Reg::Esi, 0)
}

/// `263810`'s arguments with the mode `mode`: a view of fourteen zero words, a point, the actor, no vector, selector 0,
/// no flag, no byte.
fn look(mode: u32) -> Args {
    Args::none()
        .with_mem(Slot::Reg(Reg::Eax), &[0; 14])
        .with_mem(Slot::Reg(Reg::Ecx), &[0; 3])
        .with_stack(0, 0)
        .with_stack(1, 0)
        .with_stack(2, 0)
        .with_stack(3, mode)
        .with_stack(4, 0)
        .with_stack(5, 0)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let none = u32::MAX;
    vec![
        sim_ai::case!(0x262a30, "a key no actor holds", seed: |_| {}, args: Args::none().with_stack(0, 0x0001_0002), compare: [Ret]),
        sim_ai::case!(0x262b40, "no key", seed: |_| {}, args: Args::none().with_stack(0, none), compare: [Ret]),
        sim_ai::case!(0x262b40, "a firing position of the scenario", seed: |_| {}, args: Args::none().with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x262b40, "a dynamic position of no set", seed: |_| {}, args: Args::none().with_stack(0, 0x8000_0000), compare: [Ret]),
        sim_ai::case!(0x262a90, "no key", seed: |_| {}, args: Args::none().with_stack(0, none).with_mem(Slot::Stack(1), &[0, 0, 0]).with_mem(Slot::Stack(2), &[0, 0, 0]), compare: [Ret, Mem]),
        sim_ai::case!(0x262a90, "a position of the scenario", seed: |_| {}, args: Args::none().with_stack(0, 0).with_mem(Slot::Stack(1), &[0, 0, 0]).with_mem(Slot::Stack(2), &[0, 0, 0]), compare: [Ret, Mem]),
        sim_ai::case!(0x262af0, "no key", seed: |_| {}, args: Args::none().with_stack(0, none).with_mem(Slot::Stack(1), &[0, 0, 0]).with_mem(Slot::Reg(Reg::Edi), &[0, 0, 0]), compare: [Ret, Mem]),
        sim_ai::case!(0x262af0, "a position of the scenario, no up", seed: |_| {}, args: Args::none().with_stack(0, 0).with_mem(Slot::Stack(1), &[0, 0, 0]).with_reg(Reg::Edi, 0), compare: [Ret, Mem]),
        sim_ai::case!(0x263d30, "a quiet actor", seed: |f| chained(f, 1), args: actor_eax(), compare: [Ret]),
        sim_ai::case!(0x263d30, "update level 4", seed: |f| with_actor(f, |a| a.set_update_level(4)), args: actor_eax(), compare: [Ret]),
        sim_ai::case!(0x263d30, "level 3", seed: |f| with_actor(f, |a| a.set_level2(3)), args: actor_eax(), compare: [Ret]),
        sim_ai::case!(0x2631f0, "the first below the second", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(0), &[0, 1]).with_mem(Slot::Stack(1), &[0, 2]), compare: [Ret]),
        sim_ai::case!(0x2631f0, "equal", seed: |_| {}, args: Args::none().with_mem(Slot::Stack(0), &[0, 2]).with_mem(Slot::Stack(1), &[0, 2]), compare: [Ret]),
        sim_ai::case!(0x263670, "a countdown of one", seed: |f| with_ref(f, |r| r.bytes[0x1e] = 1), args: ref_esi(), compare: [PropRefs, Props, Tracks]),
        sim_ai::case!(0x263670, "no countdown", seed: |f| chained(f, 1), args: ref_esi(), compare: [PropRefs, Props, Tracks]),
        sim_ai::case!(0x263d70, "an actor with no perception block", seed: |f| chained(f, 1), args: actor_eax().with_mem(Slot::Stack(0), &[0]).with_mem(Slot::Stack(1), &[0]), compare: [Mem]),
        sim_ai::case!(0x263740, "an actor with no perception block", seed: |f| chained(f, 1), args: Args::none().with_stack(0, 0), compare: [Mem]),
        sim_ai::case!(0x263810, "a mode past 1", seed: |f| chained(f, 1), args: look(2), compare: [Ret, Mem]),
        sim_ai::case!(0x263810, "an actor with no perception block", seed: |f| chained(f, 1), args: look(0), compare: [Ret, Mem]),
        sim_ai::case!(0x263210, "one reference with no track", seed: |f| chained(f, 1), args: Args::none().with_stack(0, 0), compare: [Actors, PropRefs, Tracks, Rng]),
        sim_ai::case!(0x263210, "a reference in state 0", seed: |f| chained(f, 0), args: Args::none().with_stack(0, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x262ba0, "a reference at state 1", seed: |f| chained(f, 1), args: actor_eax(), compare: [Actors, Props, PropRefs, Tracks, Rng]),
        sim_ai::case!(0x262ba0, "a reference at state 0", seed: |f| chained(f, 0), args: actor_eax(), compare: [Actors, Props, PropRefs, Tracks, Rng]),
        sim_ai::case!(0x262ba0, "a selected actor", seed: |f| with_actor(f, |a| a.set_selected(1)), args: actor_eax(), compare: [Actors, Props, PropRefs, Tracks, Rng]),
        sim_ai::case!(0x264210, "a reference with no track", seed: |f| chained(f, 1), args: ref_esi().with_reg(Reg::Edi, 0), compare: [Actors, PropRefs, Tracks, Mem]),
    ]
}
