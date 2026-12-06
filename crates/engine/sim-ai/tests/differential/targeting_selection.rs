//! Differential cases for `targeting::selection` (lane 24). None of its functions is an entry (their callers
//! are the AI's own), so the harness counts and skips them; the cases stand for the day one is hooked.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Prop, PropRef, Track};

const NONE: u32 = u32::MAX;

/// One actor (slot 0, AI on, no unit, no target), one hostile prop (slot 0) and one reference to it (slot 0, kind 1,
/// state 3) holding a track (slot 0) whose block is all zero.
fn tracked(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_unit(NONE);
    a.set_clump(NONE);
    a.set_prop_refs(0);
    a.set_command_script(NONE);
    a.set_squad(NONE);
    a.set_character(NONE);
    a.set_o26c(NONE);
    a.set_o338(NONE);
    a.set_team(-1);
    let o = seed::object(f, 0, 0);
    let p = f.ai.props.alloc(Prop::default()).expect("room");
    let prop = f.ai.props.get_mut(p).expect("live");
    prop.set_o23(1);
    prop.set_actor(NONE);
    prop.set_object(o.raw());
    f.ai.tracks.alloc(Track::default()).expect("room");
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_prop(0);
    rr.set_track(0);
    rr.set_object(o.raw());
    rr.set_next(NONE);
    rr.set_o18(1);
    rr.set_o24(3);
    rr.set_o27(1);
    rr.set_o28(5.0);
}

fn with_ref(f: &mut Fixture, set: fn(&mut PropRef)) {
    tracked(f);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    set(f.ai.prop_refs.get_mut(r).expect("live"));
}

fn with_block(f: &mut Fixture, at: usize, bytes: &[u8]) {
    tracked(f);
    let t = f.ai.tracks.handle_at(0).expect("seeded");
    f.ai.tracks.get_mut(t).expect("live").bytes[0x70 + at..0x70 + at + bytes.len()].copy_from_slice(bytes);
}

fn with_prop(f: &mut Fixture, set: fn(&mut Prop)) {
    tracked(f);
    let p = f.ai.props.handle_at(0).expect("seeded");
    set(f.ai.props.get_mut(p).expect("live"));
}

/// `tracked`, the actor's driver flag set (`+0x30c`) with the player slot 0 and the tick count at the first limit.
fn driver(f: &mut Fixture) {
    tracked(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    let a = f.ai.actors.get_mut(a).expect("live");
    a.set_o30c(1);
    a.set_o310(0);
}

/// The stack argument every actor-step case passes: the actor in slot 0.
fn actor0() -> Args {
    Args::none().with_stack(0, 0)
}

/// A block of `n` zero words.
fn zeros(n: usize) -> Vec<u32> {
    vec![0; n]
}

fn bits(v: f32) -> u32 {
    v.to_bits()
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x266640, "an actor with no references", seed: |f| { tracked(f); let a = f.ai.actors.handle_at(0).expect("seeded"); f.ai.actors.get_mut(a).expect("live").set_prop_refs(NONE) }, args: actor0(), compare: [Actors]),
        sim_ai::case!(0x266640, "a hostile reference with a track", seed: tracked, args: actor0(), compare: [Actors, Tracks, Rng]),
        sim_ai::case!(0x266640, "a reference whose observation is not seen", seed: |f| with_ref(f, |r| r.set_o24(0)), args: actor0(), compare: [Actors, Tracks]),
        sim_ai::case!(0x266640, "a track scoring above zero becomes the target", seed: |f| with_block(f, 0x3c, &1.5f32.to_le_bytes()), args: actor0(), compare: [Actors, Tracks, PropRefs]),
        sim_ai::case!(0x266640, "a driver facing the actor at the first limit", seed: driver, args: actor0(), compare: [Actors, Rng]),
        sim_ai::case!(0x267180, "a reference at state 0", seed: |f| with_ref(f, |r| r.set_o24(0)), args: Args::none().with_reg(Reg::Edi, 0), compare: [Ret, Tracks]),
        sim_ai::case!(0x267180, "a reference of kind 2", seed: |f| with_ref(f, |r| r.set_o18(2)), args: Args::none().with_reg(Reg::Edi, 0), compare: [Ret, Tracks]),
        sim_ai::case!(0x267180, "the track's byte +0x2a", seed: |f| with_block(f, 0x2a, &[1]), args: Args::none().with_reg(Reg::Edi, 0), compare: [Ret, Tracks]),
        sim_ai::case!(0x267180, "state 1, near", seed: |f| with_ref(f, |r| { r.set_o24(1); r.set_o28(0.5) }), args: Args::none().with_reg(Reg::Edi, 0), compare: [Ret, Tracks]),
        sim_ai::case!(0x267180, "state 2, far, the weaker track byte", seed: |f| with_ref(f, |r| { r.set_o24(2); r.set_o28(20.0) }), args: Args::none().with_reg(Reg::Edi, 0), compare: [Ret, Tracks]),
        sim_ai::case!(0x267180, "state 3, the track's byte +0x69", seed: |f| with_block(f, 0x69, &[1]), args: Args::none().with_reg(Reg::Edi, 0), compare: [Ret, Tracks]),
        sim_ai::case!(0x267180, "state 3, nothing noticed lately", seed: tracked, args: Args::none().with_reg(Reg::Edi, 0), compare: [Ret, Tracks]),
        sim_ai::case!(0x2672e0, "a block already above one", seed: |f| with_block(f, 0x54, &2.0f32.to_le_bytes()), args: Args::none().with_mem(Slot::Reg(Reg::Eax), &zeros(0x2d)).with_stack(0, 0), compare: [Mem, Tracks]),
        sim_ai::case!(0x2672e0, "the reference is near and the block's byte +0x39 is 3", seed: |f| with_block(f, 0x39, &[3]), args: Args::none().with_mem(Slot::Reg(Reg::Eax), &zeros(0x2d)).with_stack(0, 0), compare: [Mem, Tracks]),
        sim_ai::case!(0x2672e0, "the target is below the float", seed: tracked, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 0x2d]).with_stack(0, 0), compare: [Mem, Tracks]),
        sim_ai::case!(0x267370, "no unit", seed: |_| {}, args: actor0().with_stack(0, NONE), compare: [Ret]),
        sim_ai::case!(0x267370, "an object that is neither a biped nor a vehicle", seed: |f| { seed::object(f, 2, 0); }, args: actor0(), compare: [Ret]),
        sim_ai::case!(0x267370, "a unit with bit 2 of +0x10a", seed: |f| { let o = seed::object(f, 0, 0); seed::set_u8(f, o, 0x10a, 4); }, args: actor0(), compare: [Ret]),
        sim_ai::case!(0x2676d0, "an actor with no unit", seed: tracked, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x267700, "a prop with an actor", seed: |f| with_prop(f, |p| p.set_actor(0)), args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edx), &zeros(0x31)).with_mem(Slot::Reg(Reg::Edi), &zeros(0x2d)).with_stack(0, 0), compare: [Mem, Tracks]),
        sim_ai::case!(0x267770, "a first target", seed: tracked, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Tracks]),
        sim_ai::case!(0x267770, "no target", seed: tracked, args: Args::none().with_reg(Reg::Eax, NONE).with_stack(0, 0), compare: [Actors, Tracks]),
        sim_ai::case!(0x267840, "a prop whose byte +0x22 is set", seed: |f| with_prop(f, |p| p.set_o22(1)), args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0).with_mem(Slot::Stack(1), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x267840, "a prop whose byte +0x25 is clear and has no actor", seed: tracked, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0).with_mem(Slot::Stack(1), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x267840, "a prop of an object that has no driver", seed: |f| with_prop(f, |p| p.set_o25(1)), args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0).with_mem(Slot::Stack(1), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x267a80, "a direction of no length", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[bits(1.0), 0, 0]).with_mem(Slot::Reg(Reg::Esi), &[0; 3]).with_mem(Slot::Reg(Reg::Edi), &[0; 3]).with_mem(Slot::Reg(Reg::Ecx), &[bits(9.0)]).with_stack(0, 0), compare: [Ret, Mem]),
        sim_ai::case!(0x267a80, "the point lies along the direction", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[bits(10.0), 0, 0]).with_mem(Slot::Reg(Reg::Esi), &[0; 3]).with_mem(Slot::Reg(Reg::Edi), &[bits(1.0), 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[bits(9.0)]).with_stack(0, 0), compare: [Ret, Mem]),
        sim_ai::case!(0x267a80, "the point lies behind", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[bits(-10.0), 0, 0]).with_mem(Slot::Reg(Reg::Esi), &[0; 3]).with_mem(Slot::Reg(Reg::Edi), &[bits(1.0), 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[bits(9.0)]).with_stack(0, 0), compare: [Ret, Mem]),
        sim_ai::case!(0x267a80, "the point is raised above the line, the vector asked for", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[bits(10.0), 0, bits(0.5)]).with_mem(Slot::Reg(Reg::Esi), &[0; 3]).with_mem(Slot::Reg(Reg::Edi), &[bits(1.0), 0, 0]).with_mem(Slot::Stack(0), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x267a80, "the point is far off the line in z", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Edx), &[bits(10.0), 0, bits(5.0)]).with_mem(Slot::Reg(Reg::Esi), &[0; 3]).with_mem(Slot::Reg(Reg::Edi), &[bits(1.0), 0, 0]).with_stack(0, 0), compare: [Ret, Mem]),
    ]
}
