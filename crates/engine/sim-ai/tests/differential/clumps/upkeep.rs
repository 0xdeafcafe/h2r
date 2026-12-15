//! Differential cases for `clumps::upkeep`. Clumps and actors are named by their slot (handle word 0), the way the
//! retail indexes them; a prop is never seeded, so no case depends on a salt.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Clump};
use sim_ai::tags_l2::{BspSound, Lane2Tags};

const NONE: u32 = u32::MAX;

/// AI on and enabled.
fn on(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
}

/// `on`, one active clump (slot 0) with no props and no actors.
fn one_clump(f: &mut Fixture) {
    on(f);
    let h = f.ai.clumps.alloc(Clump::default()).expect("room");
    let c = f.ai.clumps.get_mut(h).expect("live");
    c.set_first_prop(NONE);
    c.set_first_actor(NONE);
    c.set_active(1);
    c.set_o24(1);
    c.set_o34(NONE);
    c.set_o38(NONE);
    c.set_o2c(50.0);
}

/// `one_clump`, and one actor (slot 0) that is in it by slot, alone at (2, 4, 6).
fn actor_in(f: &mut Fixture) {
    one_clump(f);
    let ch = f.ai.clumps.handle_at(0).expect("seeded");
    let h = f.ai.actors.alloc(Actor::default()).expect("room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_active(1);
    a.set_clump(0);
    a.set_next_in_clump(NONE);
    a.set_prop_refs(NONE);
    a.set_unit(NONE);
    a.set_other(NONE);
    a.set_o26c(NONE);
    a.set_o338(NONE);
    a.set_character(NONE);
    a.set_command_script(NONE);
    a.set_o254(-1);
    a.set_o238([2.0, 4.0, 6.0]);
    let c = f.ai.clumps.get_mut(ch).expect("live");
    c.set_first_actor(0);
    c.set_count(1);
}

/// `actor_in`, and the clump's slot named by the actor is the one it is in; the clump is not active.
fn actor_in_inactive(f: &mut Fixture) {
    actor_in(f);
    let ch = f.ai.clumps.handle_at(0).expect("seeded");
    f.ai.clumps.get_mut(ch).expect("live").set_active(0);
}

/// `one_clump`, and a second clump (slot 1) with numbers to merge.
fn two_clumps(f: &mut Fixture) {
    one_clump(f);
    let h = f.ai.clumps.alloc(Clump::default()).expect("room");
    let c = f.ai.clumps.get_mut(h).expect("live");
    c.set_first_prop(NONE);
    c.set_first_actor(NONE);
    c.set_o2c(80.0);
    c.set_o30(2);
    c.set_o34(9);
    c.set_o26(3);
    c.set_o28(11);
}

/// `one_clump` and a structure bsp of two clusters with no rows.
fn with_bsp(f: &mut Fixture) {
    one_clump(f);
    f.tags.l2 = Lane2Tags::default().with_bsp_sound(BspSound { clusters: 2, fine: None, coarse: None, rows: Vec::new(), ..Default::default() });
}

/// The three floats of a position as the words a pointer block holds.
fn position(x: f32, y: f32, z: f32) -> [u32; 3] {
    [x.to_bits(), y.to_bits(), z.to_bits()]
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x2683f0, "an actor with no perception block", seed: actor_in, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ebx, 0).with_stack(0, 0), compare: [Ret]),
        sim_ai::case!(0x2684f0, "an actor with no reference", seed: actor_in, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x268700, "a clump with no props", seed: one_clump, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps, Props]),
        sim_ai::case!(0x2687a0, "an active actor stamps the tick", seed: actor_in, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps]),
        sim_ai::case!(0x2687a0, "an inactive clump is left alone", seed: actor_in_inactive, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps]),
        sim_ai::case!(0x268810, "wake", seed: actor_in_inactive, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps]),
        sim_ai::case!(0x268840, "one clump, one actor", seed: actor_in, args: Args::none(), compare: [Clumps, Actors, Globals]),
        sim_ai::case!(0x268900, "the centre of one actor", seed: actor_in, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps]),
        sim_ai::case!(0x268900, "no actors", seed: one_clump, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps]),
        sim_ai::case!(0x2689d0, "no actors", seed: one_clump, args: Args::none(), compare: [Clumps, Actors]),
        sim_ai::case!(0x268bb0, "an actor at the centre", seed: actor_in, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x268c60, "the told tick", seed: one_clump, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps]),
        sim_ai::case!(0x268c90, "a clump with no actors is freed", seed: one_clump, args: Args::none(), compare: [Clumps, Globals]),
        sim_ai::case!(0x269040, "a new clump", seed: on, args: Args::none().with_mem(Slot::Stack(0), &position(1.0, 2.0, 3.0)).with_stack(1, 4), compare: [Ret, Clumps]),
        sim_ai::case!(0x2691b0, "a clump with no props or actors", seed: one_clump, args: Args::none().with_stack(0, 0), compare: [Clumps]),
        sim_ai::case!(0x269250, "an actor joins an empty clump", seed: actor_joins, args: Args::none().with_stack(0, 0).with_stack(1, 0), compare: [Clumps, Actors, Props, PropRefs]),
        sim_ai::case!(0x2694d0, "the actor leaves", seed: actor_in, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edx, 0), compare: [Clumps, Actors]),
        sim_ai::case!(0x269580, "two clumps with no props", seed: two_clumps, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 1), compare: [Clumps]),
        sim_ai::case!(0x269870, "a clump with no actors or props", seed: with_bsp, args: Args::none().with_reg(Reg::Eax, 0), compare: [Clumps, Props]),
        sim_ai::case!(0x269da0, "the larger score first", seed: on, args: Args::none().with_mem(Slot::Stack(0), &[0, 0, 5, NONE]).with_mem(Slot::Stack(1), &[0, 0, 3, NONE]), compare: [Ret]),
        sim_ai::case!(0x269da0, "equal scores: one with a prop last", seed: on, args: Args::none().with_mem(Slot::Stack(0), &[0, 0, 3, 7]).with_mem(Slot::Stack(1), &[0, 0, 3, NONE]), compare: [Ret]),
    ]
}

/// `one_clump` and one actor (slot 0) that is in no clump, with no references.
fn actor_joins(f: &mut Fixture) {
    actor_in(f);
    let ch = f.ai.clumps.handle_at(0).expect("seeded");
    let ah = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.clumps.get_mut(ch).expect("live").set_first_actor(NONE);
    f.ai.clumps.get_mut(ch).expect("live").set_count(0);
    f.ai.actors.get_mut(ah).expect("live").set_clump(NONE);
}
