//! Differential cases for `targeting`.

use super::seed;
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Prop, PropRef, Track};
use sim_ai::tags::{AiTags, UnitWords};
use sim_ai::tags_l2::{CHAR_BLOCKS, CharImage, Lane2Tags, RawBlock};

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

fn first_object() -> u32 {
    seed::object(&mut Fixture::new(), 6, 0).raw()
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

/// `scored` with the definition (tag slot 0) float `+0xd0` at `fd0`, the reference's `+0x28` at `o28` and the
/// object holding no other object.
fn reported(f: &mut Fixture, fd0: f32, o28: f32) {
    scored(f);
    f.tags = AiTags::default().with_definition_fd0(0, fd0);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_o28(o28);
    let o = f.objects.handle_at(0).expect("slot 0 is live");
    seed::set_u32(f, o, 0xc8, u32::MAX);
}

/// `reported` with the actor's kind `+0x358` already 2 on the same object and its float `+0x394` 1000.
fn reported_again(f: &mut Fixture) {
    reported(f, 50.0, 1.0);
    let o = f.objects.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.handle_at(0).expect("seeded");
    let a = f.ai.actors.get_mut(a).expect("live");
    a.set_o358(2);
    a.set_o360(o.raw());
    a.set_o394(1000.0);
}

/// `scored` with the character `seed::CHAR` whose block at `+0x3c` has one element whose float `+0x64` is
/// `float`, and the reference's `+0x28` at `o28`.
fn moving(f: &mut Fixture, float: f32, o28: f32) {
    scored(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_character(seed::CHAR);
    let mut blocks = std::collections::BTreeMap::new();
    for &(off, stride) in CHAR_BLOCKS {
        blocks.insert(off, RawBlock { count: 0, stride, data: Vec::new() });
    }
    let mut data = vec![0u8; 0x70];
    data[0x64..0x68].copy_from_slice(&float.to_le_bytes());
    blocks.insert(0x3c, RawBlock { count: 1, stride: 0x70, data });
    f.tags.l2 = Lane2Tags::default().with_char(seed::CHAR, CharImage { parent: u32::MAX, blocks });
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    f.ai.prop_refs.get_mut(r).expect("live").set_o28(o28);
}

/// `scored` with the prop not hostile, the reference near (+0x28 is 1) and at byte `+0x27` 3.
fn near(f: &mut Fixture) {
    scored(f);
    let p = f.ai.props.handle_at(0).expect("seeded");
    f.ai.props.get_mut(p).expect("live").set_o23(0);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_o28(1.0);
    rr.set_o27(3);
}

/// The object's block of eight-byte elements (flag bit 2 of `+0x10a`, count 1 in `+0x120`, offset `+0x200`) whose
/// first element's word `+4` is `word`.
fn blocked(f: &mut Fixture, object: sim_world::Handle, word: i16) {
    seed::set_u8(f, object, 0x10a, 4);
    seed::set_i16(f, object, 0x120, 8);
    seed::set_i16(f, object, 0x122, 0x200);
    seed::set_i16(f, object, 0x204, word);
}

/// `scored`, the object a biped definition (tag slot 0: `+4` is 5, flag bit 7 set, rank 3) with no carrier.
fn unit_target(f: &mut Fixture) {
    scored(f);
    f.tags = AiTags::default().with_unit_words(0, UnitWords { f4: 5.0, d1ec: 0x80, w244: 3, wc2: 0 });
    let o = f.objects.handle_at(0).expect("slot 0 is live");
    seed::set_u32(f, o, 0x248, u32::MAX);
}

/// `unit_target`, the object moving (`+0x88` is 2).
fn moving_unit(f: &mut Fixture) {
    unit_target(f);
    let o = f.objects.handle_at(0).expect("slot 0 is live");
    seed::set_u32(f, o, 0x88, 2.0f32.to_bits());
}

/// `unit_target`, with the block `2651e0` finds a value in.
fn unit_in_block(f: &mut Fixture) {
    unit_target(f);
    let o = f.objects.handle_at(0).expect("slot 0 is live");
    blocked(f, o, 0x28);
}

/// The stack arguments: the actor (slot 0), then the reference (slot 0).
fn args() -> Args {
    Args::none().with_stack(0, 0).with_stack(1, 0)
}

/// `scored` with the actor active.
fn looking(f: &mut Fixture) {
    scored(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_active(1);
}

/// `looking`, the reference holding a track (slot 0) whose block's `+0x50` is none.
fn looking_tracked(f: &mut Fixture) {
    tracked(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_active(1);
}

/// `looking`, the reference's kind word (`+0x18`) set.
fn looking_kind(f: &mut Fixture, kind: i16) {
    looking(f);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    f.ai.prop_refs.get_mut(r).expect("live").set_o18(kind);
}

/// The arguments of `264330`: actor 0, reference 0, an eye of fourteen zero words, no second view, the flag.
fn looks(flag: u32) -> Args {
    Args::none().with_stack(0, 0).with_stack(1, 0).with_mem(Slot::Stack(2), &[0; 14]).with_stack(3, 0).with_stack(4, flag)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let one = f32::to_bits(1.0);
    vec![
        sim_ai::case!(0x264260, "facing straight at", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[f32::to_bits(-1.0), 0, 0]).with_stack(0, one), compare: [Ret]),
        sim_ai::case!(0x264260, "across", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[0, one, 0]).with_stack(0, f32::to_bits(2.0)), compare: [Ret]),
        sim_ai::case!(0x264260, "away", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[one, 0, 0]).with_mem(Slot::Reg(Reg::Ecx), &[one, 0, 0]).with_stack(0, one), compare: [Ret]),
        sim_ai::case!(0x265050, "the definition's margin is below the reference's float", seed: |f| reported(f, 0.0, 100.0), args: args(), compare: [Actors]),
        sim_ai::case!(0x265050, "a first report on the object", seed: |f| reported(f, 50.0, 1.0), args: args(), compare: [Actors, Rng]),
        sim_ai::case!(0x265050, "a report already held for the object", seed: reported_again, args: args(), compare: [Actors]),
        sim_ai::case!(0x265550, "a character without the movement block", seed: scored, args: args(), compare: [Ret, Actors]),
        sim_ai::case!(0x265550, "the float is too small for the reference", seed: |f| moving(f, 1.0, 100.0), args: args(), compare: [Ret, Actors]),
        sim_ai::case!(0x265550, "taking the reference", seed: |f| moving(f, 30.0, 1.0), args: args(), compare: [Ret, Actors, Rng]),
        sim_ai::case!(0x264940, "a hostile prop", seed: scored, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Props]),
        sim_ai::case!(0x264940, "a near prop that is not hostile", seed: near, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Props]),
        sim_ai::case!(0x2651e0, "no flag bit 2", seed: |f| { seed::object(f, 6, 0); }, args: Args::none().with_reg(Reg::Eax, first_object()).with_mem(Slot::Stack(0), &[7]), compare: [Ret, Mem]),
        sim_ai::case!(0x2651e0, "a first element with a value", seed: |f| { let o = seed::object(f, 6, 0); blocked(f, o, 0x28); }, args: Args::none().with_reg(Reg::Eax, first_object()).with_mem(Slot::Stack(0), &[7]), compare: [Ret, Mem]),
        sim_ai::case!(0x2651e0, "a first element with the value 0x7fff", seed: |f| { let o = seed::object(f, 6, 0); blocked(f, o, -8); }, args: Args::none().with_reg(Reg::Eax, first_object()).with_mem(Slot::Stack(0), &[7]), compare: [Ret, Mem]),
        sim_ai::case!(0x2651e0, "an element with no bits above the low three", seed: |f| { let o = seed::object(f, 6, 0); blocked(f, o, 5); }, args: Args::none().with_reg(Reg::Eax, first_object()).with_mem(Slot::Stack(0), &[7]), compare: [Ret, Mem]),
        sim_ai::case!(0x265290, "an object that does not move", seed: unit_target, args: args(), compare: [Ret, Actors]),
        sim_ai::case!(0x265290, "kind 3 taken", seed: moving_unit, args: args(), compare: [Ret, Actors, Rng]),
        sim_ai::case!(0x265290, "kind 4 taken", seed: unit_in_block, args: args(), compare: [Ret, Actors, Rng]),
        sim_ai::case!(0x265c30, "a reference with no track", seed: scored, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0).with_stack(1, 1), compare: [Tracks]),
        sim_ai::case!(0x265c30, "the time stamped", seed: tracked, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0).with_stack(1, 1), compare: [Tracks]),
        sim_ai::case!(0x265c30, "the stamp cleared", seed: tracked, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0).with_stack(1, 0), compare: [Tracks]),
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
        sim_ai::case!(0x264330, "an inactive actor", seed: scored, args: looks(0), compare: [Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x264330, "no track: the range alone", seed: looking, args: looks(0), compare: [Actors, Props, PropRefs, Tracks, Mem]),
        sim_ai::case!(0x264330, "no track, kind 4", seed: |f| looking_kind(f, 4), args: looks(1), compare: [Actors, Props, PropRefs, Tracks, Mem]),
        sim_ai::case!(0x264330, "a track at state 3, no flag", seed: looking_tracked, args: looks(0), compare: [Actors, Props, PropRefs, Tracks, Mem]),
        sim_ai::case!(0x264330, "a track at state 3 with the flag: the aim measures", seed: looking_tracked, args: looks(1), compare: [Actors, Props, PropRefs, Tracks, Mem]),
    ]
}
