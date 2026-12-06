//! Differential cases for `actors`. Every case seeds one actor in slot 0 (the functions index
//! by the handle's low word, so `eax` is 0 or the handle's index) and compares the actors and the
//! stores the function writes.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg};
use sim_ai::records::{Actor, Prop, PropRef, Track};

use crate::seed::{self, CHAR, NONE, VEHICLE_DEF};

/// One live actor in slot 0, AI on and enabled.
fn one_actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    f.ai.actors.alloc(Actor::default()).expect("the array has room");
}

/// One active actor with a unit set, as `1e46c0`'s active-only pass finds it.
fn active_actor(f: &mut Fixture) {
    one_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_active(1);
    a.set_unit(u32::MAX);
    a.set_other(u32::MAX);
    a.set_character(u32::MAX);
    a.set_clump(u32::MAX);
    // No behaviour layers (`+0x190` below zero): a default actor has one, whose hooks the harness has no
    // behaviour table for.
    a.set_stack_top(-1);
}

/// An active actor and the unit object in slot 0 (`OBJECT0`) that `1e31b0` hands its idle packet.
fn idle_unit(f: &mut Fixture) {
    active_actor(f);
    seed::object(f, 0, 0);
}

/// An active actor that holds no prop references.
fn no_refs(f: &mut Fixture) {
    active_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_prop_refs(u32::MAX);
}

/// An active actor with `o7` set and no unit.
fn other_object_actor(f: &mut Fixture) {
    active_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_o7(1);
}

/// A unit on foot (biped, no parent) driven by the actor in slot 0 as a character whose `+0x34`
/// block has `FLAGS` (negative: no such block anywhere in its chain).
fn foot<const FLAGS: i64>(f: &mut Fixture) {
    let unit = seed::object(f, 0, 0);
    seed::actor(f, unit.raw(), CHAR);
    let flags = if FLAGS < 0 { None } else { Some(FLAGS as u32) };
    f.tags = std::mem::take(&mut f.tags).with_character(CHAR, seed::character(flags));
}

/// A unit on foot whose actor is in region 3 of a bsp with the cluster byte `BYTE` there and four
/// planes, the third of which has no word (-1).
fn foot_in_region<const BYTE: u8>(f: &mut Fixture) {
    foot::<0>(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_o254(3);
    let plane = |n: f32| [n, 0.5, -0.25, 1.0];
    f.tags = std::mem::take(&mut f.tags).with_bsp(
        vec![0xff, 0xff, 0xff, BYTE],
        vec![(0, plane(1.0)), (0, plane(0.0)), (-1, plane(2.0)), (0, plane(-1.0))],
    );
}

/// The actor's unit drives a vehicle of kind `KIND` and definition flags `FLAGS`: the vehicle's
/// carrier is the unit and the unit's parent is the vehicle.
fn driver<const FLAGS: u32, const KIND: i16>(f: &mut Fixture) {
    let unit = seed::object(f, 0, 0);
    let vehicle = seed::object(f, 1, VEHICLE_DEF);
    seed::set_u32(f, unit, 0x14, vehicle.raw());
    seed::set_u32(f, vehicle, 0x248, unit.raw());
    seed::actor(f, unit.raw(), CHAR);
    f.tags = std::mem::take(&mut f.tags)
        .with_character(CHAR, seed::character(Some(0)))
        .with_vehicle(VEHICLE_DEF, FLAGS, KIND, vec![0, 0]);
}

/// The actor's unit sits in seat `SEAT` of a vehicle whose carrier is none and whose `+0x24c` is
/// the unit; the seat's flags are `SEAT_FLAGS`.
fn seated<const SEAT: i16, const SEAT_FLAGS: u32>(f: &mut Fixture) {
    let unit = seed::object(f, 0, 0);
    let vehicle = seed::object(f, 1, VEHICLE_DEF);
    seed::set_u32(f, unit, 0x14, vehicle.raw());
    seed::set_i16(f, unit, 0x1fc, SEAT);
    seed::set_u32(f, vehicle, 0x248, NONE);
    seed::set_u32(f, vehicle, 0x24c, unit.raw());
    seed::actor(f, unit.raw(), CHAR);
    f.tags = std::mem::take(&mut f.tags)
        .with_character(CHAR, seed::character(Some(0)))
        .with_vehicle(VEHICLE_DEF, 0, 0, vec![0, SEAT_FLAGS]);
}

/// The actor's unit is itself a vehicle (kind 1).
fn vehicle_unit(f: &mut Fixture) {
    let unit = seed::object(f, 1, VEHICLE_DEF);
    seed::set_u32(f, unit, 0x248, unit.raw());
    seed::actor(f, unit.raw(), CHAR);
    f.tags = std::mem::take(&mut f.tags)
        .with_character(CHAR, seed::character(Some(0)))
        .with_vehicle(VEHICLE_DEF, 0x100, 0, vec![0]);
}

fn actor_in_eax() -> Args {
    Args::none().with_reg(Reg::Eax, 0)
}

/// One actor with no behaviour layers (`+0x190` below zero), no swarm and no prop references: what
/// `1e23c0` clears and walks past.
fn reset_actor(f: &mut Fixture) {
    one_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_stack_top(-1);
    a.set_other(u32::MAX);
    a.set_prop_refs(u32::MAX);
    hold_no_position(a);
}

/// `reset_actor`, with a prop (slot 0), a reference to it that holds a track (slot 0), and the actor
/// chained to the reference.
fn reset_actor_with_track(f: &mut Fixture) {
    reset_actor(f);
    f.ai.props.alloc(Prop::default()).expect("room");
    f.ai.tracks.alloc(Track::default()).expect("room");
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_prop(0);
    rr.set_track(0);
    rr.set_object(u32::MAX);
    rr.set_next(u32::MAX);
    rr.set_o18(1);
    let a = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(a).expect("live").set_prop_refs(0);
}

/// The character tag `CHAR` with a `+0x34` block whose first dword is 5.
fn character_with_block(f: &mut Fixture) {
    f.tags = std::mem::take(&mut f.tags).with_character(CHAR, seed::character(Some(5)));
}

/// The raw handle of the first object a seed allocates (the table's first salt, slot 0).
const OBJECT0: u32 = 0xe26f_0000;
/// `[0x4687a4]` points here: the zero vector `1e2570`'s callee `25b9f0` reads (the image's data).
const ZERO_VECTOR_PTR: u32 = 0x0044_0af4;

/// The actor holds no sight-cache position (`+0x418` none): `1e22d0`'s `2628f0` otherwise lets the zero a
/// default actor holds go through the cache, which the harness does not lay out.
fn hold_no_position(a: &mut Actor) {
    a.bytes[0x418..0x41c].copy_from_slice(&u32::MAX.to_le_bytes());
}

/// An actor `1e1500` resets: no behaviour layers, no swarm, no prop references, no target.
fn reset_idle(f: &mut Fixture) {
    reset_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_unit(u32::MAX);
    a.set_o3f8(u32::MAX);
    a.set_o3f4(u32::MAX);
}

/// `reset_idle` with a target (`+0x3f8`) and no `+0x3f4`: let go without the callee `26dc20`.
fn reset_with_target(f: &mut Fixture) {
    reset_idle(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_o3f8(5);
    a.set_o3fc(7);
}

/// `reset_actor_with_track` for an actor with no unit and no swarm: `1e1500` clears and gives up.
fn reset_refs_no_unit(f: &mut Fixture) {
    reset_actor_with_track(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_unit(u32::MAX);
    a.set_o3f8(u32::MAX);
    a.set_o3f4(u32::MAX);
}

/// A unit on foot driven by the actor (`foot`), no layers, no references, no target: the reset goes
/// through to the location (`11bed0`, answered by the lifted image).
fn reset_unit(f: &mut Fixture) {
    foot::<0>(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_stack_top(-1);
    a.set_prop_refs(u32::MAX);
    hold_no_position(a);
    a.set_o3f8(u32::MAX);
    a.set_o3f4(u32::MAX);
}

/// An active actor hurt by the first object (slot 0), which its reference (slot 0, kind 1, state 1,
/// no track) already names; the reference's prop is slot 0.
fn hurt_by_object(f: &mut Fixture) {
    active_actor(f);
    seed::object(f, 0, 0);
    f.ai.props.alloc(Prop::default()).expect("room");
    let r = f.ai.prop_refs.alloc(PropRef::default()).expect("room");
    let rr = f.ai.prop_refs.get_mut(r).expect("live");
    rr.set_prop(0);
    rr.set_track(u32::MAX);
    rr.set_object(OBJECT0);
    rr.set_next(u32::MAX);
    rr.set_o18(1);
    rr.set_o24(1);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_prop_refs(0);
}

/// `active_actor`, its damage stamp (`+0x308`) none.
fn hurt_stamp_none(f: &mut Fixture) {
    active_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_o308(u32::MAX);
}

/// `1e2570`'s stack: the actor, `kind`, `carrier`, `amount`, and the vector the callee reads.
fn hurt_args(kind: u32, carrier: u32, amount: f32) -> Args {
    Args::none().with_stack(0, 0).with_stack(1, kind).with_stack(2, carrier).with_stack(3, amount.to_bits()).with_stack(4, ZERO_VECTOR_PTR)
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1e23c0, "reset an actor with no references", seed: reset_actor, args: Args::none().with_stack(0, 0), compare: [Actors, PropRefs, Tracks]),
        sim_ai::case!(0x1e23c0, "reset an actor whose reference has a track", seed: reset_actor_with_track, args: Args::none().with_stack(0, 0), compare: [Actors, PropRefs, Tracks, Props]),
        sim_ai::case!(0x1e1500, "no unit or swarm: false after the clear", seed: reset_idle, args: Args::none().with_stack(0, 0), compare: [Ret, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x1e1500, "the target is let go", seed: reset_with_target, args: Args::none().with_stack(0, 0), compare: [Ret, Actors, PropRefs, Tracks]),
        sim_ai::case!(0x1e1500, "a reference with a track is cleared", seed: reset_refs_no_unit, args: Args::none().with_stack(0, 0), compare: [Ret, Actors, PropRefs, Tracks, Props]),
        sim_ai::case!(0x1e1500, "a unit on foot: located again", seed: reset_unit, args: Args::none().with_stack(0, 0), compare: [Ret, Actors, PropRefs, Tracks, Objects]),
        sim_ai::case!(0x1e2570, "no carrier, no damage", seed: active_actor, args: hurt_args(0, NONE, 0.0), compare: [Actors, Props, PropRefs, Tracks, Objects]),
        sim_ai::case!(0x1e2570, "no carrier, damage noted on the actor", seed: active_actor, args: hurt_args(0, NONE, 0.5), compare: [Actors, Props, PropRefs, Tracks, Objects]),
        sim_ai::case!(0x1e2570, "no carrier, stamp none", seed: hurt_stamp_none, args: hurt_args(0, NONE, 0.5), compare: [Actors, Objects]),
        sim_ai::case!(0x1e2570, "kind 0xb with no unit", seed: active_actor, args: hurt_args(0xb, NONE, 0.0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e2570, "hurt by an object the actor has a reference to", seed: hurt_by_object, args: hurt_args(1, OBJECT0, 0.5), compare: [Actors, Props, PropRefs, Tracks, Objects]),
        sim_ai::case!(0x1e2570, "hurt by an object, no damage", seed: hurt_by_object, args: hurt_args(1, OBJECT0, 0.0), compare: [Actors, Props, PropRefs, Tracks, Objects]),
        sim_ai::case!(0x1e4990, "no character tag", seed: |_| {}, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e4990, "a character with a +0x34 block", seed: character_with_block, args: Args::none().with_reg(Reg::Ecx, CHAR), compare: [Ret]),
        sim_ai::case!(0x1df5d0, "team relation, a team none", seed: active_actor, args: Args::none().with_reg(Reg::Ecx, 0xffff).with_reg(Reg::Esi, 1), compare: [Ret]),
        sim_ai::case!(0x1e46c0, "next active actor", seed: active_actor, args: Args::none(), compare: [Ret, Actors]),
        sim_ai::case!(0x1e13f0, "actor without a unit or swarm", seed: active_actor, args: actor_in_eax(), compare: [Ret]),
        sim_ai::case!(0x1e1740, "clear +0x3cc, then the layers", seed: active_actor, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x1e1a00, "delete an actor", seed: active_actor, args: Args::none().with_stack(0, 0).with_stack(1, 1), compare: [Actors, Globals, Props, PropRefs, Tracks, Clumps, Joints, ScriptGlobals]),
        sim_ai::case!(0x1e2150, "drop a prop reference", seed: active_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, 0), compare: [Actors, Swarms, Objects]),
        sim_ai::case!(0x1e1f20, "held weapon, no unit", seed: active_actor, args: actor_in_eax(), compare: [Ret]),
        sim_ai::case!(0x1e22d0, "reset an actor's tables", seed: active_actor, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x1e2a90, "weapon upkeep, no unit", seed: active_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Clumps, Rng, Objects]),
        sim_ai::case!(0x1e2f50, "pick actors and update", seed: active_actor, args: Args::none(), compare: [Actors, Globals, Rng, Objects, Swarms, Clumps]),
        sim_ai::case!(0x1e31b0, "idle packet for a unit", seed: idle_unit, args: Args::none().with_reg(Reg::Edi, OBJECT0), compare: [Objects]),
        sim_ai::case!(0x1e3240, "teardown", seed: active_actor, args: Args::none(), compare: [Actors, Objects, Swarms]),
        sim_ai::case!(0x1e34e0, "full update of an updating actor", seed: active_actor, args: actor_in_eax(), compare: [Actors, Globals, Rng, Objects]),
        sim_ai::case!(0x1e35f0, "prelude of an actor", seed: active_actor, args: actor_in_eax(), compare: [Ret, Actors, Globals, Objects]),
        // Stack 0: the actor. The first holds the other object only (`o7`, no unit): the upkeep and the
        // tail. The rest are the unit path: the harness writes the seeded objects, the character's
        // blocks and the tags `AiTags` stands for (`Fixture::tags`) into the guest.
        sim_ai::case!(0x1e3b60, "behaviour update, other-object path", seed: other_object_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "unit on foot, character flags 0", seed: foot::<0>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "unit on foot, character drives (flags bit 1)", seed: foot::<2>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "unit on foot, no +0x34 block", seed: foot::<-1>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "region plane none (0xff)", seed: foot_in_region::<0xff>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "region plane 0, no sign bit", seed: foot_in_region::<0x00>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "region plane 0, sign bit", seed: foot_in_region::<0x80>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "region plane 1, sign bit", seed: foot_in_region::<0x81>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "region plane whose word is -1", seed: foot_in_region::<0x82>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "drives a turret (kind 6)", seed: driver::<0x0800, 6>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "drives, no flags", seed: driver::<0x0000, 1>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "drives, bit 11, a jeep", seed: driver::<0x0800, 1>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "drives, bit 11, a flier", seed: driver::<0x0800, 5>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "drives, bits 11 and 12", seed: driver::<0x1800, 1>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "drives, bits 11, 12 and 13", seed: driver::<0x3800, 1>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "drives, bits 11 and 13", seed: driver::<0x2800, 1>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "rides seat 1, flags 0", seed: seated::<1, 0>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "rides seat 1, flags bit 11", seed: seated::<1, 0x800>, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e3b60, "the unit is a vehicle that aims (bit 8)", seed: vehicle_unit, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e36d0, "count the timers", seed: active_actor, args: actor_in_eax(), compare: [Actors]),
        sim_ai::case!(0x1e3790, "notice counters", seed: active_actor, args: actor_in_eax(), compare: [Actors, Globals]),
        sim_ai::case!(0x1e3860, "reset the control block", seed: active_actor, args: actor_in_eax(), compare: [Actors]),
        sim_ai::case!(0x1e4390, "unit control, a unit on foot", seed: foot::<0>, args: actor_in_eax(), compare: [Actors, Objects]),
        sim_ai::case!(0x1e4b50, "stance block", seed: active_actor, args: Args::none().with_reg(Reg::Ebx, 0), compare: [Ret]),
        sim_ai::case!(0x1e5280, "character weapon block", seed: active_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x1e53e0, "character block 3c", seed: active_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x1e4500, "level 5: left alone", seed: one_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 5), compare: [Actors]),
        sim_ai::case!(0x1e4500, "level 3: stored", seed: one_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 3), compare: [Actors]),
        sim_ai::case!(0x1e4500, "level 0: references let go", seed: no_refs, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x1e4500, "level 2: tracks marked", seed: no_refs, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 2), compare: [Actors, PropRefs, Tracks]),
    ]
}
