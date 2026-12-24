//! Differential cases for `perception`.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use super::seed;
use crate::oracle::{PROP_REF_RECORD, SOUND_BSP};
use sim_ai::records::{Actor, Clump, CommandScript, Prop, PropRef, Squad, Track};

/// One actor, no command script, no clump, no prop references.
fn lone(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_command_script(u32::MAX);
    a.set_squad(u32::MAX);
    a.set_clump(u32::MAX);
    a.set_prop_refs(u32::MAX);
    a.set_team(-1);
    a.set_unit(u32::MAX);
}

/// `lone` with no target reference (`+0x26c` none): where `25c050` returns before it reads the unit.
fn no_target(f: &mut Fixture) {
    lone(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_o26c(u32::MAX);
}

/// `lone`, one prop (slot 0) and one reference to it (slot 0): kind 1, no track, no object, state 0.
fn with_ref(f: &mut Fixture) {
    lone(f);
    f.ai.props.alloc(Prop::default()).expect("room");
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_prop(0);
    rr.set_track(u32::MAX);
    rr.set_object(u32::MAX);
    rr.set_next(u32::MAX);
    rr.set_o18(1);
}

/// `with_ref`, the actor's eight reference slots all none.
fn slots_free(f: &mut Fixture) {
    with_ref(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_slots_5c([u32::MAX; 8]);
}

/// `with_ref`, the actor's slot 0 holding a reference that is not live (slot 7, nothing there).
fn slot_dead(f: &mut Fixture) {
    slots_free(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    let mut slots = [u32::MAX; 8];
    slots[0] = 0xdead_0007;
    f.ai.actors.get_mut(a).expect("live").set_slots_5c(slots);
}

/// One inactive actor and the track-making stamp (`[globals+0x370]`) long past: `25db60` walks the
/// actors three times and lets go of nothing.
fn stale_actor(f: &mut Fixture) {
    lone(f);
    f.ai.globals.set_o370(u32::MAX);
}

/// The raw handle of the first object a seed allocates (the table's first salt, `"ob" | 0x8000`, slot 0).
const OBJECT0: u32 = 0xe26f_0000;

/// `with_ref`, the actor chained to the reference (state 1), a unit object (slot 0) whose actor
/// (`+0x12c`, what `1e3480` answers) is the actor, and the reference's object that object.
fn ref_to_object(f: &mut Fixture) {
    with_ref(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_prop_refs(0);
    let o = seed::object(f, 0, 0);
    seed::set_u32(f, o, 0x12c, a.raw());
    set_ref_state(f, 1);
    set_ref_object(f, o.raw());
}

fn set_ref_state(f: &mut Fixture, state: i16) {
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    f.ai.prop_refs.get_mut(r).expect("live").set_o24(state);
}

fn set_ref_object(f: &mut Fixture, object: u32) {
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    f.ai.prop_refs.get_mut(r).expect("live").set_object(object);
}

/// The prop's flag `+0x22` set, and its actor: the object's actor (1) or none (2).
fn set_prop_owner(f: &mut Fixture, which: u8) {
    let a = f.ai.actors.handle_at(0).expect("seeded");
    let p = f.ai.props.handle_at(0).expect("seeded");
    let p = f.ai.props.get_mut(p).expect("live");
    p.set_o22(1);
    p.set_actor(if which == 1 { a.raw() } else { u32::MAX });
}

/// `with_ref`, with a track (slot 0) the reference holds and the actor chained to the reference.
fn with_track(f: &mut Fixture) {
    with_ref(f);
    f.ai.tracks.alloc(Track::default()).expect("room");
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_track(0);
    rr.set_o24(3);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_prop_refs(0);
}

/// `with_track`, and a second prop (slot 1, state 1), track (slot 1, its block byte `+0x88` 7) and
/// reference (slot 1, at 3): the record the pointer cases name, which is not slot 0 and whose
/// answers differ from slot 0's.
fn two_refs(f: &mut Fixture) {
    with_track(f);
    let p = f.ai.props.alloc(Prop::default()).expect("room");
    f.ai.props.get_mut(p).expect("live").set_o4(1);
    let t = f.ai.tracks.alloc(Track::default()).expect("room");
    sim_ai::l2::track_block_mut(f.ai.tracks.get_mut(t).expect("live"))[0x88] = 7;
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_prop(1);
    rr.set_track(1);
    rr.set_object(u32::MAX);
    rr.set_next(u32::MAX);
    rr.set_o18(1);
    rr.set_o24(3);
}

/// Three clusters, a fine audibility element (pairs 0-1, 0-2, 1-2: bits 0b101, bytes 0, 0xff, 7) and a coarse table.
fn bsp_fine(f: &mut Fixture) {
    use sim_ai::tags_l2::{BspSound, FineAudibility, Lane2Tags};
    let fine = FineAudibility { near: 2.0, far: 40.0, bits: vec![0b101], distance: vec![0, 0xff, 7], ..Default::default() };
    f.tags.l2 = Lane2Tags::default().with_bsp_sound(BspSound { clusters: 3, fine: Some(fine), coarse: Some(vec![0x00, 0x85, 0x03]), rows: Vec::new(), ..Default::default() });
}

/// As `bsp_fine`, with no audibility element.
fn bsp_coarse(f: &mut Fixture) {
    use sim_ai::tags_l2::{BspSound, Lane2Tags};
    f.tags.l2 = Lane2Tags::default().with_bsp_sound(BspSound { clusters: 3, fine: None, coarse: Some(vec![0x00, 0x85, 0x03]), rows: Vec::new(), ..Default::default() });
}

/// The handle of the first object a fresh fixture allocates.
fn first_object() -> u32 {
    seed::object(&mut Fixture::new(), 6, 0).raw()
}

/// `with_ref` and a clump (slot 0) whose first prop is the prop of the reference; the prop is object 5.
fn with_clump(f: &mut Fixture) {
    with_ref(f);
    let p = f.ai.props.handle_at(0).expect("seeded");
    let prop = f.ai.props.get_mut(p).expect("live");
    prop.set_object(5);
    prop.set_next(u32::MAX);
    let c = f.ai.clumps.alloc(Clump::default()).expect("room");
    f.ai.clumps.get_mut(c).expect("live").set_first_prop(0);
}

/// The parent chain must end at NONE even when the perception block is absent.
fn no_perception(f: &mut Fixture) {
    lone(f);
    use sim_ai::tags_l2::{CharImage, Lane2Tags};
    f.tags.l2 = Lane2Tags::default().with_char(seed::CHAR, CharImage { parent: u32::MAX, ..Default::default() });
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_character(seed::CHAR);
}

/// The tags `267550` to `267680` read: a character in slot 7 whose element float is 2.0, the globals floats
/// 1.0 and 0.5, and the definition in slot 0 with `+0x238` 1.0.
fn hold_tags(f: &mut Fixture) {
    use sim_ai::tags::{AiTags, CharacterTag};
    use sim_ai::tags_l2::{CharImage, Lane2Tags};
    let tag = CharacterTag { general_f8: Some(2.0), ..CharacterTag::default() };
    f.tags = AiTags::default().with_character(seed::CHAR, tag).with_hold(Some((1.0, 0.5))).with_definition_f238(0, 1.0);
    f.tags.l2 = Lane2Tags::default().with_char(seed::CHAR, CharImage { parent: u32::MAX, ..Default::default() });
}

/// `with_ref`, the actor with that character, the hold tags, and an object of kind 0 the reference holds.
fn with_hold(f: &mut Fixture) {
    with_ref(f);
    hold_tags(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_character(seed::CHAR);
    let o = seed::object(f, 0, 0);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    f.ai.prop_refs.get_mut(r).expect("live").set_object(o.raw());
    let p = f.ai.props.handle_at(0).expect("seeded");
    f.ai.props.get_mut(p).expect("live").set_actor(0);
}

fn unseated(f: &mut Fixture) {
    with_hold(f);
    let unit = sim_world::Handle::from_raw(OBJECT0);
    seed::set_u32(f, unit, 0x13c, u32::MAX);
    seed::set_u32(f, unit, 0x12c, u32::MAX);
}

/// `with_clump`, the prop hostile (`+0x23`).
fn with_hostile_clump(f: &mut Fixture) {
    with_clump(f);
    let p = f.ai.props.handle_at(0).expect("seeded");
    f.ai.props.get_mut(p).expect("live").set_o23(1);
}

/// The hostile notice reads the observed object's view immediately.
fn hostile_notice(f: &mut Fixture) {
    with_hostile_clump(f);
    let object = seed::object(f, 6, 0);
    set_ref_object(f, object.raw());
    let p = f.ai.props.handle_at(0).expect("seeded");
    f.ai.props.get_mut(p).expect("live").set_object(object.raw());
}

fn reported_notice(f: &mut Fixture) {
    hostile_notice(f);
    let p = f.ai.props.alloc(Prop::default()).expect("room");
    let source = f.ai.props.get_mut(p).expect("live");
    source.set_object(OBJECT0);
    source.set_next(u32::MAX);
    source.bytes[0x58..0x5c].copy_from_slice(&12u32.to_le_bytes());
    source.bytes[0x5c..0x60].copy_from_slice(&3.0f32.to_le_bytes());
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let report = f.ai.prop_refs.get_mut(r).expect("live");
    report.set_prop(1);
    report.set_object(OBJECT0);
    report.set_track(u32::MAX);
    report.set_next(u32::MAX);
    report.set_o18(1);
    report.set_o1a(3);
}

fn newer_report(f: &mut Fixture) {
    reported_notice(f);
    let p = f.ai.props.handle_at(0).expect("seeded");
    let target = f.ai.props.get_mut(p).expect("live");
    target.set_o23(0);
    target.set_o25(1);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    f.ai.prop_refs.get_mut(r).expect("live").set_o24(3);
}

/// One actor and one tracked object in a clump. Terminate both prop lists.
fn with_clump_track(f: &mut Fixture) {
    with_track(f);
    let object = seed::object(f, 6, 0).raw();
    let p = f.ai.props.handle_at(0).expect("seeded");
    let prop = f.ai.props.get_mut(p).expect("live");
    prop.set_object(object);
    prop.set_next(u32::MAX);
    prop.set_first_ref(0);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_object(object);
    rr.set_next_of_prop(u32::MAX);
    let c = f.ai.clumps.alloc(Clump::default()).expect("room");
    f.ai.clumps.get_mut(c).expect("live").set_first_prop(0);
    f.ai.clumps.get_mut(c).expect("live").set_first_actor(0);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_clump(0);
    f.ai.actors.get_mut(a).expect("live").set_next_in_clump(u32::MAX);
}

/// `with_ref` with the actor in a squad (slot 0) and the prop asking for it (`+0x25`).
fn with_squad(f: &mut Fixture) {
    with_ref(f);
    f.ai.squads.alloc(Squad::default()).expect("room");
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_squad(0);
    let p = f.ai.props.handle_at(0).expect("seeded");
    f.ai.props.get_mut(p).expect("live").set_o25(1);
}

/// `with_ref` with the reference of kind 7.
fn with_kind7(f: &mut Fixture) {
    with_ref(f);
    let r = f.ai.prop_refs.handle_at(0).expect("seeded");
    f.ai.prop_refs.get_mut(r).expect("live").set_o18(7);
}

/// `with_kind7`, the actor at level 3.
fn with_level3(f: &mut Fixture) {
    with_kind7(f);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_level2(3);
}

/// `lone` with a command script (slot 0) the actor runs; its object (`+0xb0`) none, then `set` on its bytes.
fn with_script(f: &mut Fixture, set: fn(&mut [u8])) {
    lone(f);
    let c = f.ai.command_scripts.alloc(CommandScript::default()).expect("room");
    let cs = f.ai.command_scripts.get_mut(c).expect("live");
    cs.bytes[0xb0..0xb4].copy_from_slice(&u32::MAX.to_le_bytes());
    cs.bytes[0x94..0x98].copy_from_slice(&u32::MAX.to_le_bytes());
    set(&mut cs.bytes);
    let a = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(a).expect("live").set_command_script(0);
}

/// A view of `0x69c` bytes as words with one disc (radius 2) at the origin, the candidates not retired.
fn view_disc() -> Vec<u32> {
    let mut b = vec![0u8; 0x69c];
    b[0x14] = 1;
    b[0x70..0x74].copy_from_slice(&1u32.to_le_bytes());
    b[0x74..0x78].copy_from_slice(&2.0f32.to_le_bytes());
    b.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().expect("four bytes"))).collect()
}

/// As `view_disc`, the disc's place far from the candidate.
fn view_far_disc() -> Vec<u32> {
    let mut w = view_disc();
    w[0x78 / 4] = 100.0f32.to_bits();
    w
}

/// One candidate of `0x78` bytes as words: live (`+0x4c`), its key none and its place (1, 0, 0).
fn live_candidate() -> Vec<u32> {
    let mut b = [0u8; 0x78];
    b[0x4c] = 1;
    b[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    b[0xc..0x10].copy_from_slice(&1.0f32.to_le_bytes());
    b.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().expect("four bytes"))).collect()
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
        sim_ai::case!(0x25c050, "no target reference", seed: no_target, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_reg(Reg::Ecx, 0), compare: [Actors, PlayerSlots]),
        sim_ai::case!(0x25c3e0, "the empty observation", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 27]), compare: [Mem]),
        sim_ai::case!(0x25c440, "the empty track block", seed: |_| {}, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 46]), compare: [Mem]),
        sim_ai::case!(0x25c4e0, "reference with no track", seed: with_ref, args: Args::none().with_reg(Reg::Eax, 0), compare: [Tracks, Props]),
        sim_ai::case!(0x25c780, "a reference held in an actor slot", seed: with_track, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25c820, "reference without a track", seed: with_ref, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [PropRefs, Tracks]),
        sim_ai::case!(0x25c820, "reference with a track", seed: with_track, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25c860, "reference already at 3", seed: with_track, args: Args::none().with_reg(Reg::Eax, 0), compare: [PropRefs, Tracks]),
        sim_ai::case!(0x25cca0, "word is not 3", seed: with_ref, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x25d510, "reference with a track", seed: with_track, args: Args::none().with_reg(Reg::Eax, 0), compare: [Tracks]),
        sim_ai::case!(0x25d510, "no references", seed: lone, args: Args::none().with_reg(Reg::Eax, 0), compare: [Tracks]),
        sim_ai::case!(0x25d580, "reference with a track", seed: with_track, args: Args::none().with_stack(0, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25d610, "prop not at state 1", seed: with_ref, args: Args::none().with_reg(Reg::Ecx, PROP_REF_RECORD), compare: [Ret]),
        sim_ai::case!(0x25d610, "prop at state 1, kind row 1", seed: |f| { with_ref(f); let p = f.ai.props.handle_at(0).expect("seeded"); f.ai.props.get_mut(p).expect("live").set_o4(1); }, args: Args::none().with_reg(Reg::Ecx, PROP_REF_RECORD), compare: [Ret]),
        sim_ai::case!(0x25d670, "no track: the prop's block", seed: with_ref, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x25d690, "a track: its block", seed: with_track, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x25d700, "no track", seed: with_ref, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x25d740, "a track", seed: with_track, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x25c570, "a free slot takes the reference and a new track", seed: slots_free, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0).with_stack(1, 3), compare: [Ret, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25c570, "a slot holding a dead reference is taken", seed: slot_dead, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0).with_stack(1, 3), compare: [Ret, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25db60, "ran within the last tick: nothing", seed: lone, args: Args::none(), compare: [Ret, Globals, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25db60, "an inactive actor with no references", seed: stale_actor, args: Args::none(), compare: [Ret, Globals, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25d770, "the reference holds the object", seed: ref_to_object, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, OBJECT0), compare: [Ret, Objects]),
        sim_ai::case!(0x25d770, "the reference is below state 1", seed: |f| { ref_to_object(f); set_ref_state(f, 0); }, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, OBJECT0), compare: [Ret, Objects]),
        sim_ai::case!(0x25d770, "another object, the prop's flag clear", seed: |f| { ref_to_object(f); set_ref_object(f, u32::MAX); }, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, OBJECT0), compare: [Ret, Objects]),
        sim_ai::case!(0x25d770, "another object, the prop's actor owns it", seed: |f| { ref_to_object(f); set_ref_object(f, u32::MAX); set_prop_owner(f, 1); }, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, OBJECT0), compare: [Ret, Objects]),
        sim_ai::case!(0x25d770, "another object, the prop's actor is none", seed: |f| { ref_to_object(f); set_ref_object(f, u32::MAX); set_prop_owner(f, 2); }, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, OBJECT0), compare: [Ret, Objects]),
        sim_ai::case!(0x25d770, "no references",
 seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, u32::MAX), compare: [Ret]),
        sim_ai::case!(0x25d970, "reference below 3", seed: with_ref, args: Args::none().with_reg(Reg::Eax, PROP_REF_RECORD), compare: [Ret]),
        sim_ai::case!(0x25d970, "reference at 3 with a track", seed: with_track, args: Args::none().with_reg(Reg::Eax, PROP_REF_RECORD), compare: [Ret]),
        // The record's pointer, not its handle: retail's `[ecx+0x18]` and `[eax+0x24]` read the record itself.
        sim_ai::case!(0x25d610, "record 1: its prop at state 1", seed: two_refs, args: Args::none().with_reg(Reg::Ecx, PROP_REF_RECORD | 1), compare: [Ret]),
        sim_ai::case!(0x25d970, "record 1: a track whose byte is set", seed: two_refs, args: Args::none().with_reg(Reg::Eax, PROP_REF_RECORD | 1), compare: [Ret]),
        sim_ai::case!(0x25da00, "record 1: a track whose byte is 7", seed: two_refs, args: Args::none().with_reg(Reg::Eax, PROP_REF_RECORD | 1), compare: [Ret]),
        sim_ai::case!(0x25da00, "record 0: a track whose byte is clear", seed: two_refs, args: Args::none().with_reg(Reg::Eax, PROP_REF_RECORD), compare: [Ret]),
        sim_ai::case!(0x25d9b0, "no track", seed: with_ref, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x25d9b0, "a track", seed: with_track, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x25da00, "reference below 3", seed: with_ref, args: Args::none().with_reg(Reg::Eax, PROP_REF_RECORD), compare: [Ret]),
        sim_ai::case!(0x25da00, "reference at 3 with a track", seed: with_track, args: Args::none().with_reg(Reg::Eax, PROP_REF_RECORD), compare: [Ret]),
        sim_ai::case!(0x25da40, "no track", seed: with_ref, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x25dac0, "reference with a track", seed: with_track, args: Args::none().with_stack(0, 0), compare: [Ret, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25dd20, "the low byte", seed: |_| {}, args: Args::none().with_stack(0, 0x1234), compare: [Ret]),
        sim_ai::case!(0x25dd50, "no candidates", seed: lone, args: Args::none().with_stack(0, 0).with_stack(2, 0).with_mem(Slot::Stack(1), &[0; 0x69c / 4]).with_mem(Slot::Stack(3), &[0; 30]), compare: [Mem]),
        sim_ai::case!(0x25dd50, "a dead candidate is left alone", seed: lone, args: Args::none().with_stack(0, 0).with_stack(2, 1).with_mem(Slot::Stack(1), &[0; 0x69c / 4]).with_mem(Slot::Stack(3), &[0; 30]), compare: [Mem]),
        sim_ai::case!(0x25dd50, "a live candidate and a disc", seed: lone, args: Args::none().with_stack(0, 0).with_stack(2, 1).with_mem(Slot::Stack(1), &view_disc()).with_mem(Slot::Stack(3), &live_candidate()), compare: [Mem]),
        sim_ai::case!(0x25dd50, "a live candidate outside every disc", seed: lone, args: Args::none().with_stack(0, 0).with_stack(2, 1).with_mem(Slot::Stack(1), &view_far_disc()).with_mem(Slot::Stack(3), &live_candidate()), compare: [Mem]),
        sim_ai::case!(0x25dd30, "equal keys", seed: |_| {}, args: Args::none().with_stack(0, 7).with_stack(1, 7), compare: [Ret]),
        sim_ai::case!(0x249c20, "the same cluster", seed: bsp_fine, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, 1).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249c20, "a clear pair", seed: bsp_fine, args: Args::none().with_reg(Reg::Eax, 2).with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249c20, "a deafened pair", seed: bsp_fine, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249c20, "no element: the coarse top bit", seed: bsp_coarse, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 1).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249d60, "the same cluster", seed: bsp_fine, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, 1).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249d60, "byte 0xff", seed: bsp_fine, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 2).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249d60, "a byte between the bounds", seed: bsp_fine, args: Args::none().with_reg(Reg::Eax, 2).with_reg(Reg::Ecx, 1).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249d60, "no element: the coarse byte", seed: bsp_coarse, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249ed0, "a pair, either order", seed: bsp_coarse, args: Args::none().with_reg(Reg::Eax, 2).with_reg(Reg::Ecx, 1).with_reg(Reg::Edi, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x249ed0, "the same cluster", seed: bsp_coarse, args: Args::none().with_reg(Reg::Eax, 1).with_reg(Reg::Ecx, 1).with_reg(Reg::Edi, SOUND_BSP), compare: [Ret]),
        sim_ai::case!(0x26b230, "the clump's prop of the object", seed: with_clump, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edi, 5), compare: [Ret]),
        sim_ai::case!(0x26b230, "no prop of the object", seed: with_clump, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edi, 6), compare: [Ret]),
        sim_ai::case!(0x2641c0, "the actor's own block", seed: lone, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ecx), &[0; 14]).with_mem(Slot::Stack(0), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x2640c0, "an object without a parent", seed: |f| { seed::object(f, 6, 0); }, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[0; 14]).with_stack(0, first_object()), compare: [Mem]),
        sim_ai::case!(0x263ed0, "no perception block for the character", seed: no_perception, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ecx), &[0; 3]).with_mem(Slot::Reg(Reg::Edx), &[0; 14]).with_mem(Slot::Stack(0), &[u32::MAX, 0]).with_stack(1, 0).with_stack(2, 0), compare: [Ret]),
        sim_ai::case!(0x25ac00, "an actor without a unit", seed: with_track, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, 0), compare: [Actors, Props, PropRefs, Tracks, Rng]),
        sim_ai::case!(0x25af70, "a reference that is not the target", seed: with_track, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x25ccd0, "an object, no view", seed: |f| { seed::object(f, 6, 0); }, args: Args::none().with_mem(Slot::Stack(0), &[0; 27]).with_stack(1, first_object()).with_stack(2, 0), compare: [Ret, Mem]),
        sim_ai::case!(0x25ccd0, "clump refresh preserves both tail bytes", seed: |f| { seed::object(f, 6, 0); }, args: {
            let mut words = [0; 27];
            words[26] = 0x5ca7_0000;
            Args::none().with_mem(Slot::Stack(0), &words).with_stack(1, first_object()).with_stack(2, u32::MAX)
        }, compare: [Ret, Mem]),
        sim_ai::case!(0x267550, "an actor over the globals float", seed: with_hold, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x2675b0, "a reference whose prop has an actor", seed: with_hold, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x2675f0, "a unit with an occupant", seed: with_hold, args: Args::none().with_reg(Reg::Eax, first_object()), compare: [Ret]),
        sim_ai::case!(0x267680, "a reference to a biped", seed: with_hold, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x26b7a0, "a hostile prop in a clump, first time", seed: with_hostile_clump, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0).with_stack(0, 0).with_mem(Slot::Stack(1), &[0]).with_mem(Slot::Stack(2), &[0]).with_mem(Slot::Stack(3), &[0]), compare: [Ret, Mem, Props, Clumps]),
        sim_ai::case!(0x26b7a0, "a prop that is not hostile", seed: with_clump, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0).with_stack(0, 0).with_mem(Slot::Stack(1), &[0]).with_mem(Slot::Stack(2), &[0]).with_mem(Slot::Stack(3), &[0]), compare: [Ret, Mem, Props, Clumps]),
        sim_ai::case!(0x25d810, "a none object", seed: lone, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_stack(0, 0).with_stack(1, 1), compare: [Ret]),
        sim_ai::case!(0x25d810, "the actor's reference to its object", seed: with_ref, args: Args::none().with_reg(Reg::Eax, 5).with_stack(0, 0).with_stack(1, 0), compare: [Ret, Props, PropRefs]),
        sim_ai::case!(0x25d020, "first notice at the reporting reference's level", seed: reported_notice, args: Args::none().with_stack(0, 0).with_stack(1, OBJECT0).with_stack(2, 2).with_stack(3, 0).with_stack(4, u32::MAX).with_stack(5, 1), compare: [Ret, Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x25d020, "a newer report from a distinct prop", seed: newer_report, args: Args::none().with_stack(0, 0).with_stack(1, OBJECT0).with_stack(2, 0).with_stack(3, 0).with_stack(4, u32::MAX).with_stack(5, 1), compare: [Ret, Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x25d020, "none object, none reference", seed: lone, args: Args::none().with_stack(0, 0).with_stack(1, u32::MAX).with_stack(2, 0).with_stack(3, u32::MAX).with_stack(4, 0).with_stack(5, u32::MAX), compare: [Ret, Actors, PropRefs]),
        sim_ai::case!(0x25d020, "a reference at state 1: the end", seed: |f| { with_ref(f); let r = f.ai.prop_refs.handle_at(0).expect("seeded"); f.ai.prop_refs.get_mut(r).expect("live").set_o24(1); }, args: Args::none().with_stack(0, 0).with_stack(1, u32::MAX).with_stack(2, 0).with_stack(3, 0).with_stack(4, 0).with_stack(5, u32::MAX), compare: [Ret, Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x25d020, "a tracked reference at state 3, mode 0", seed: |f| { with_track(f); let r = f.ai.prop_refs.handle_at(0).expect("seeded"); f.ai.prop_refs.get_mut(r).expect("live").set_o24(3); }, args: Args::none().with_stack(0, 0).with_stack(1, u32::MAX).with_stack(2, 0).with_stack(3, 0).with_stack(4, 0).with_stack(5, u32::MAX), compare: [Ret, Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x25c230, "a reference at state 1", seed: |f| { with_ref(f); let r = f.ai.prop_refs.handle_at(0).expect("seeded"); f.ai.prop_refs.get_mut(r).expect("live").set_o24(1); }, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 3), compare: [Ret, Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x25c230, "first notice of a kind 1 prop", seed: |f| { with_hold(f); let p = f.ai.props.handle_at(0).expect("seeded"); f.ai.props.get_mut(p).expect("live").set_o2(1); }, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 3), compare: [Ret, Actors, Props, PropRefs, Tracks, Mem]),
        sim_ai::case!(0x25c230, "first notice of a kind 4 prop: the observation", seed: |f| { with_hold(f); let p = f.ai.props.handle_at(0).expect("seeded"); f.ai.props.get_mut(p).expect("live").set_o2(4); }, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 3), compare: [Ret, Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x25bcb0, "a none object", seed: lone, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_reg(Reg::Ecx, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25bcf0, "no reference, no other actor", seed: lone, args: Args::none().with_reg(Reg::Ecx, u32::MAX).with_reg(Reg::Edx, u32::MAX).with_stack(0, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25bcf0, "a reference to a prop that is not hostile, its object unseated", seed: unseated, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, u32::MAX).with_stack(0, 0), compare: [Actors, PropRefs, Props]),
        sim_ai::case!(0x25bcf0, "a hostile prop reference", seed: hostile_notice, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, u32::MAX).with_stack(0, 0), compare: [Actors, PropRefs, Props]),
        sim_ai::case!(0x25c3a0, "a reference below state 1", seed: with_hold, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, 3), compare: [Ret, Actors, Props, PropRefs, Tracks]),
        sim_ai::case!(0x25c3a0, "a reference at state 1: a track made", seed: |f| { with_hold(f); let r = f.ai.prop_refs.handle_at(0).expect("seeded"); f.ai.prop_refs.get_mut(r).expect("live").set_o24(1); }, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, 3), compare: [Ret, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25ae40, "no flag, byte +0x27 zero: the state word is set", seed: with_ref, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0).with_stack(1, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25ae40, "the flag and kind 1: no perception block", seed: with_hold, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0).with_stack(1, 1), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25d420, "a none reference", seed: lone, args: Args::none().with_reg(Reg::Ecx, u32::MAX).with_reg(Reg::Ebx, 1).with_stack(0, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25d420, "a reference with no track", seed: with_ref, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Ebx, 3).with_stack(0, 0), compare: [Actors, PropRefs, Tracks, Props]),
        sim_ai::case!(0x25d420, "a tracked reference in a single-actor clump, kind 1", seed: with_clump_track, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Ebx, 1).with_stack(0, 0), compare: [Actors, PropRefs, Tracks, Props]),
        sim_ai::case!(0x25c170, "replace populated prop, reference and track arrays", seed: with_track, args: Args::none(), compare: [Props, PropRefs, Tracks]),
        sim_ai::case!(0x25b120, "no flag, no track", seed: with_ref, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x25b120, "the prop asks: the squad is marked", seed: with_squad, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 0), compare: [Actors, Squads]),
        sim_ai::case!(0x25b120, "a track never told takes the tick and sets the flag, kind 7 at level 3", seed: |f| { with_level3(f); f.ai.tracks.alloc(Track::default()).expect("room"); let r = f.ai.prop_refs.handle_at(0).expect("seeded"); f.ai.prop_refs.get_mut(r).expect("live").set_track(0); f.ai.tracks.get_mut(f.ai.tracks.handle_at(0).expect("seeded")).expect("live").bytes[0x84..0x88].copy_from_slice(&u32::MAX.to_le_bytes()); }, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 0), compare: [Actors, Tracks]),
        sim_ai::case!(0x25b120, "the flag, kind 7 at level 3", seed: with_level3, args: Args::none().with_stack(0, 0).with_stack(1, 0).with_stack(2, 1), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25b440, "an actor at level 3 is left alone", seed: with_level3, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25b440, "no reference of kind 1: level 3 and the behaviour told", seed: with_kind7, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25a380, "no command script", seed: lone, args: Args::none().with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x25a380, "a script past state 1", seed: |f| with_script(f, |b| b[0x30] = 2), args: Args::none().with_stack(0, 0), compare: [Actors, CommandScripts]),
        sim_ai::case!(0x25a380, "the flag +0x45: the actor's bytes", seed: |f| with_script(f, |b| b[0x45] = 1), args: Args::none().with_stack(0, 0), compare: [Actors, CommandScripts]),
        sim_ai::case!(0x25a380, "a first target of kind 1", seed: |f| with_script(f, |b| { b[0x46] = 1; b[0x48] = 1; b[0x4c] = 0x34; b[0x4d] = 0x12; }), args: Args::none().with_stack(0, 0), compare: [Actors, CommandScripts]),
        sim_ai::case!(0x25a380, "a first target of kind 3: the facing", seed: |f| with_script(f, |b| { b[0x46] = 1; b[0x48] = 3; }), args: Args::none().with_stack(0, 0), compare: [Actors, CommandScripts]),
        sim_ai::case!(0x25a380, "state 1, no second target: the facing, +0x80 clear", seed: |f| with_script(f, |b| b[0x30] = 1), args: Args::none().with_stack(0, 0), compare: [Actors, CommandScripts]),
        sim_ai::case!(0x25a380, "the second target of kind 3: the facing and +0x44d", seed: |f| with_script(f, |b| { b[0x52] = 1; b[0x54] = 3; b[0x50] = 7; b[0x5c] = 9; }), args: Args::none().with_stack(0, 0), compare: [Actors, CommandScripts]),
        sim_ai::case!(0x25a380, "the floats +0x68 and +0x70 and the word +0x94", seed: |f| with_script(f, |b| { b[0x6c] = 1; b[0x70..0x74].copy_from_slice(&1.5f32.to_le_bytes()); b[0x64] = 1; b[0x68..0x6c].copy_from_slice(&2.5f32.to_le_bytes()); b[0x94] = 5; b[0x95] = 0; b[0x96] = 0; b[0x97] = 0; }), args: Args::none().with_stack(0, 0), compare: [Actors, CommandScripts]),
        sim_ai::case!(0x25a380, "the countdown raised", seed: |f| with_script(f, |b| b[0x83] = 1), args: Args::none().with_stack(0, 0), compare: [Actors, Globals]),
        sim_ai::case!(0x25b6b0, "a reference to a biped: nothing", seed: |f| { with_hold(f); }, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25b9f0, "no reference, no vector", seed: lone, args: Args::none().with_reg(Reg::Ebx, u32::MAX).with_stack(0, 0).with_stack(1, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25b9f0, "a hostile reference with a track: the track's direction", seed: |f| { with_track(f); let p = f.ai.props.handle_at(0).expect("seeded"); f.ai.props.get_mut(p).expect("live").set_o23(1); }, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0).with_stack(1, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25b9f0, "a reference that is not hostile: the state word", seed: with_ref, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0).with_stack(1, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x25c9d0, "the actor at level 1: not looked at", seed: |f| { with_ref(f); let a = f.ai.actors.handle_at(0).expect("seeded"); f.ai.actors.get_mut(a).expect("live").set_update_level(1); }, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, 0).with_stack(0, 0).with_stack(1, 0).with_stack(2, 0).with_stack(3, 0).with_stack(4, 0), compare: [Ret]),
        sim_ai::case!(0x25cb60, "kind 1: noticed", seed: lone, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_reg(Reg::Edx, 1).with_stack(0, 0).with_stack(1, 0).with_stack(2, 0).with_stack(3, 0).with_stack(4, 0), compare: [Ret]),
        sim_ai::case!(0x26c180, "the place already taken: nothing", seed: |f| { lone(f); let a = f.ai.actors.handle_at(0).expect("seeded"); f.ai.actors.get_mut(a).expect("live").set_o278(1); }, args: Args::none().with_reg(Reg::Edx, 0), compare: [Actors]),
        sim_ai::case!(0x26c180, "no object, no unit: the position is copied and the fields cleared", seed: |f| { lone(f); let a = f.ai.actors.handle_at(0).expect("seeded"); let a = f.ai.actors.get_mut(a).expect("live"); a.set_o26c(u32::MAX); a.set_o238([1.0, 2.0, 3.0]); }, args: Args::none().with_reg(Reg::Edx, 0), compare: [Actors]),
        sim_ai::case!(0x25cb60, "a none object",seed: lone, args: Args::none().with_reg(Reg::Eax, u32::MAX).with_reg(Reg::Edx, 3).with_stack(0, 0).with_stack(1, 0).with_stack(2, 0).with_stack(3, 0).with_stack(4, 0), compare: [Ret]),
    ]
}
