//! Differential cases for `swarms`. Each seeds one swarm in slot 0 with no objects, and one actor
//! that drives it; the object chain is the harness's to add per case (its bodies are the
//! object store's).

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Swarm};

use crate::seed;

/// A swarm in slot 0 and the actor in slot 0 that drives it.
fn swarm_and_actor(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let sw = f.ai.swarms.alloc(Swarm::default()).expect("room");
    let ah = f.ai.actors.alloc(Actor::default()).expect("room");
    let s = f.ai.swarms.get_mut(sw).expect("live");
    s.set_actor(ah.raw());
    s.set_object(u32::MAX);
    let a = f.ai.actors.get_mut(ah).expect("live");
    a.set_other(sw.raw());
    a.set_unit(u32::MAX);
    a.set_character(u32::MAX);
}

/// The swarm, its actor, the character with a `+0x68` block, the swarm's object with its block and a
/// target object (slot 1), the actor in mode `MODE` with kind `KIND` aimed at the target.
fn in_mode<const MODE: i8, const KIND: i8>(f: &mut Fixture) {
    let actor = seed::swarm_actor(f, true);
    let _object = seed::swarm_object(f, actor);
    let target = seed::object(f, 0, 0);
    seed::actor_mode(f, actor, MODE, KIND, target.raw());
}

/// As [`in_mode`], the object holds (block flag bit 0) and has a parent: the object's own mode, 4.
fn held_by_parent(f: &mut Fixture) {
    in_mode::<0, 0>(f);
    let object = f.objects.handle_at(0).expect("slot 0 is live");
    let parent = f.objects.handle_at(1).expect("slot 1 is live");
    seed::set_u8(f, object, seed::SWARM_BLOCK as u32, 1);
    seed::set_u32(f, object, 0x14, parent.raw());
}

/// As [`in_mode`], the block names a pending object (`+0x50`): the target's mode, 5, with the marker
/// kind (`+0x54`) 0 or 1.
fn pending_object<const MARKER: i16>(f: &mut Fixture) {
    in_mode::<0, 0>(f);
    let object = f.objects.handle_at(0).expect("slot 0 is live");
    let target = f.objects.handle_at(1).expect("slot 1 is live");
    seed::set_u32(f, object, seed::SWARM_BLOCK as u32 + 0x50, target.raw());
    seed::set_i16(f, object, seed::SWARM_BLOCK as u32 + 0x54, MARKER);
}

/// The character has no block at `+0x68`: the port stops after `1e4b50` finds none.
fn no_character_block(f: &mut Fixture) {
    let actor = seed::swarm_actor(f, false);
    let _object = seed::swarm_object(f, actor);
}

/// The object has no swarm block (its `+0x134` is not zero).
fn no_object_block(f: &mut Fixture) {
    in_mode::<0, 0>(f);
    let object = f.objects.handle_at(0).expect("slot 0 is live");
    seed::set_u32(f, object, 0x134, 1);
}

/// One swarm object with its block, the next-object link none, the block's point at (1, 2, 3).
fn one_object(f: &mut Fixture) {
    let actor = seed::swarm_actor(f, true);
    let object = seed::swarm_object(f, actor);
    let at = seed::SWARM_BLOCK as u32;
    seed::set_u32(f, object, at + 0xc, u32::MAX);
    for (i, v) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
        seed::set_u32(f, object, at + 0x14 + 4 * i as u32, v.to_bits());
    }
}

/// The object has a swarm block whose actor word (`+4`) is none: `28fc50` stops before it asks anything.
fn block_without_actor(f: &mut Fixture) {
    in_mode::<0, 0>(f);
    let object = f.objects.handle_at(0).expect("slot 0 is live");
    seed::set_u32(f, object, seed::SWARM_BLOCK as u32 + 4, u32::MAX);
}

/// The five spawners each busy (count 1), no first handle and no swarm.
fn spawners_busy(f: &mut Fixture) {
    swarm_and_actor(f);
    for s in f.ai.swarm_spawners.iter_mut() {
        s.set_first(u32::MAX);
        s.set_swarm(u32::MAX);
        s.set_count(1);
    }
}

/// As [`spawners_busy`], spawner 3 free (count 0): `290250` hands index 3 to `2902b0`, whose object word
/// (stack 2) is none.
fn spawner_three_free(f: &mut Fixture) {
    spawners_busy(f);
    f.ai.swarm_spawners[3].set_count(0);
}

/// The object `290b90` is given.
const SPAWNED_OBJECT: u32 = 0xe1e5_0007;

/// As [`spawners_busy`], spawner 2 holds [`SPAWNED_OBJECT`] and the swarm in slot 0 (marked spawned), spawner 4
/// holds it with no swarm, spawner 1 holds another object.
fn spawners_hold_object(f: &mut Fixture) {
    spawners_busy(f);
    let sw = f.ai.swarms.handle_at(0).expect("slot 0 is live");
    f.ai.swarms.get_mut(sw).expect("live").set_spawned(1);
    let s = &mut f.ai.swarm_spawners[2];
    s.set_first(SPAWNED_OBJECT);
    s.set_swarm(sw.raw());
    s.set_count(3);
    f.ai.swarm_spawners[4].set_first(SPAWNED_OBJECT);
    f.ai.swarm_spawners[1].set_first(0xe1e5_0008);
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x28d930, "make the swarm array", seed: swarm_and_actor, args: Args::none(), compare: [Swarms, SwarmSpawners]),
        sim_ai::case!(0x28e160, "release an actor's swarm", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors, Swarms, Objects]),
        sim_ai::case!(0x28e200, "free an empty swarm", seed: swarm_and_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Swarms, SwarmSpawners]),
        sim_ai::case!(0x28e390, "take an object out of its swarm", seed: swarm_and_actor, args: Args::none().with_stack(0, 0).with_stack(1, u32::MAX).with_stack(2, 1).with_stack(3, 1), compare: [Ret, Actors, Swarms, Objects]),
        sim_ai::case!(0x28e600, "aim from the up vector", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Objects]),
        sim_ai::case!(0x28f3b0, "steer one object", seed: swarm_and_actor, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Actors, Objects, Rng]),
        sim_ai::case!(0x28f600, "control packet of an object", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Objects]),
        // eax: the actor; stack 0: the object. The seeds give the object its swarm block, a target
        // (slot 1) and the character its block at `+0x68` (`Fixture::tags`); the harness writes them
        // into the guest. The modes are the eight of the jump table at `0x28f0c0`.
        sim_ai::case!(0x28e770, "28e770, no object block", seed: no_object_block, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770, no character block", seed: no_character_block, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 0, home", seed: in_mode::<0, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 1, a target kind 0", seed: in_mode::<1, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 2, a target kind 1", seed: in_mode::<2, 1>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 3, follow", seed: in_mode::<3, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 4 set by the actor", seed: in_mode::<4, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 4 from the parent", seed: held_by_parent, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 5 set by the actor", seed: in_mode::<5, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 5, the pending object, marker 0", seed: pending_object::<0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 5, the pending object, marker 1", seed: pending_object::<1>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 5, the pending object, no marker", seed: pending_object::<2>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 6, keep away", seed: in_mode::<6, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 mode 7, aim", seed: in_mode::<7, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28e770, "28e770 a mode past the table", seed: in_mode::<8, 0>, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28f700, "a swarm's tick", seed: swarm_and_actor, args: Args::none().with_stack(0, 0), compare: [Actors, Swarms, Objects, Rng]),
        sim_ai::case!(0x28fdf0, "a swarm with no object", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Objects]),
        sim_ai::case!(0x28fdf0, "one object: its +0x20 word goes to none", seed: one_object, args: Args::none().with_reg(Reg::Eax, 0), compare: [Objects]),
        sim_ai::case!(0x28fc50, "an object with no swarm block", seed: no_object_block, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects]),
        sim_ai::case!(0x28fc50, "a block whose actor is none", seed: block_without_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edi, 0).with_stack(0, 0), compare: [Actors, Swarms, Objects]),
        sim_ai::case!(0x28fd90, "drop a prop reference from a swarm", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Esi, 0), compare: [Objects]),
        sim_ai::case!(0x28ff90, "idle packet for an object", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Objects]),
        sim_ai::case!(0x28fb50, "a swarm with no object", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Stack(0), &[0; 6]).with_stack(1, u32::MAX), compare: [Ret]),
        sim_ai::case!(0x28fb50, "the one object, not the given one", seed: one_object, args: Args::none().with_reg(Reg::Ecx, 0).with_mem(Slot::Stack(0), &[0, 0, 0, 0, 0, 0]).with_stack(1, u32::MAX), compare: [Ret, Mem]),
        sim_ai::case!(0x290040, "idle packets for a swarm", seed: swarm_and_actor, args: Args::none().with_reg(Reg::Eax, 0), compare: [Swarms, Objects]),
        // Stack 0 to 6: the character, the ticks, the object, the node, the part's two words, the location.
        sim_ai::case!(0x290250, "every spawner busy: eax is the count", seed: spawners_busy, args: Args::none().with_stack(0, u32::MAX).with_stack(2, u32::MAX), compare: [Ret, Swarms, SwarmSpawners, Rng]),
        sim_ai::case!(0x290250, "spawner 3 free, no object", seed: spawner_three_free, args: Args::none().with_stack(0, u32::MAX).with_stack(2, u32::MAX), compare: [Ret, Actors, Swarms, SwarmSpawners, Objects, Rng]),
        sim_ai::case!(0x290b90, "no spawner holds the object", seed: spawners_busy, args: Args::none().with_stack(0, SPAWNED_OBJECT), compare: [Swarms, SwarmSpawners]),
        sim_ai::case!(0x290b90, "two spawners let go, one swarm unmarked", seed: spawners_hold_object, args: Args::none().with_stack(0, SPAWNED_OBJECT), compare: [Swarms, SwarmSpawners]),
    ]
}
