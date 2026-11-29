//! Differential cases for `targeting`.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Prop, PropRef, Track};

/// One actor (slot 0, AI on), one hostile prop (slot 0) and one reference to it (slot 0, kind 1,
/// state 1, no track) whose object is a biped; no weapon, no target.
fn scored(f: &mut Fixture) {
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
    let o = seed::object(f, 0, 0);
    let p = f.ai.props.alloc(Prop::default()).expect("room");
    f.ai.props.get_mut(p).expect("live").set_o23(1);
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_prop(0);
    rr.set_track(u32::MAX);
    rr.set_object(o.raw());
    rr.set_next(u32::MAX);
    rr.set_o18(1);
    rr.set_o24(1);
}

fn with_prop(f: &mut Fixture, set: fn(&mut Prop)) {
    scored(f);
    let p = f.ai.props.handle_at(0).expect("seeded");
    set(f.ai.props.get_mut(p).expect("live"));
}

fn with_actor(f: &mut Fixture, set: fn(&mut Actor)) {
    scored(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    set(f.ai.actors.get_mut(a).expect("live"));
}

fn with_ref(f: &mut Fixture, set: fn(&mut PropRef)) {
    scored(f);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    set(f.ai.prop_refs.get_mut(r).expect("live"));
}

/// `scored`, the reference holding a track (slot 0) whose block's `+0x50` is none, the reference in state 3.
fn tracked(f: &mut Fixture) {
    scored(f);
    f.ai.tracks.alloc(Track::default()).expect("room");
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_track(0);
    rr.set_o24(3);
    let t = f.ai.tracks.handle_at(0).expect("seeded");
    let track = f.ai.tracks.get_mut(t).expect("live");
    track.bytes[0x70 + 0x50..0x70 + 0x54].copy_from_slice(&u32::MAX.to_le_bytes());
}

/// `tracked`, the track block's float at `+0x60` set.
fn tracked_with(f: &mut Fixture, v: f32) {
    tracked(f);
    let t = f.ai.tracks.handle_at(0).expect("seeded");
    f.ai.tracks.get_mut(t).expect("live").bytes[0x70 + 0x60..0x70 + 0x64].copy_from_slice(&v.to_le_bytes());
}

/// The stack arguments: the actor (slot 0), then the reference (slot 0).
fn args() -> Args {
    Args::none().with_stack(0, 0).with_stack(1, 0)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let one = f32::to_bits(1.0);
    vec![
        sim_ai::case!(0x264260, "facing straight at", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[f32::to_bits(-1.0), 0, 0]).with_stack(0, one), compare: [Ret]),
        sim_ai::case!(0x264260, "across", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[0, one, 0]).with_stack(0, f32::to_bits(2.0)), compare: [Ret]),
        sim_ai::case!(0x264260, "away", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[one, 0, 0]).with_stack(0, one), compare: [Ret]),
        sim_ai::case!(0x265d30, "the prop is ignored (+0x26)", seed: |f| with_prop(f, |p| p.set_o26(1)), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "a prop that is not hostile", seed: |f| with_prop(f, |p| p.set_o23(0)), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "a reference in state 0", seed: |f| with_ref(f, |r| r.set_o24(0)), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "a reference of kind 2", seed: |f| with_ref(f, |r| r.set_o18(2)), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "an observation seen long ago", seed: |f| with_prop(f, |p| { p.bytes[0x58 + 0x5e] = 1; p.bytes[0x58 + 0x5c..0x58 + 0x5e].copy_from_slice(&0x7fffu16.to_le_bytes()); }), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "an actor with +7 set", seed: |f| with_actor(f, |a| a.set_o7(1)), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "an actor holding the observed target", seed: |f| with_actor(f, |a| { a.set_o269(1); a.set_o26c(0) }), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "the actor's own target at level 5 with the bonus byte", seed: |f| with_actor(f, |a| { a.set_o7(1); a.set_o338(0); a.set_level2(5); a.set_o354(1) }), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "the observation's +0x67 byte", seed: |f| with_prop(f, |p| p.bytes[0x58 + 0x67] = 1), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "a track with no object, state 3", seed: tracked, args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "a track whose float +0x60 is 20", seed: |f| tracked_with(f, 20.0), args: args(), compare: [Ret]),
        sim_ai::case!(0x265d30, "a track whose float +0x60 is negative", seed: |f| tracked_with(f, -1.0), args: args(), compare: [Ret]),
    ]
}
