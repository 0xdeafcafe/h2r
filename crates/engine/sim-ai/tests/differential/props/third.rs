//! Differential cases for `props::third` (`261280` to `2628f0`). The cases that need the scenario's firing sets
//! stop before them (a key or a block of none, a squad that holds nothing); the ones that reach them are the
//! harness's to seed with the scenario once it lays the blocks out.

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Squad;

use crate::seed::{self, CHAR, NONE};

/// An actor in slot 0 with no unit, no squad, no firing set and no held position.
fn actor(f: &mut Fixture) {
    let h = seed::actor(f, NONE, CHAR);
    let a = f.ai.actors.get_mut(h).expect("live");
    a.bytes[0x30..0x34].copy_from_slice(&NONE.to_le_bytes());
    a.bytes[0x3f4..0x3f8].copy_from_slice(&NONE.to_le_bytes());
    a.bytes[0x418..0x41c].copy_from_slice(&NONE.to_le_bytes());
    a.bytes[0x26c..0x270].copy_from_slice(&NONE.to_le_bytes());
}

/// `actor`, holding the position `key`.
fn holding(f: &mut Fixture) {
    actor(f);
    let h = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(h).expect("live").bytes[0x418..0x41c].copy_from_slice(&7u32.to_le_bytes());
}

/// `actor`, with one of its four recent positions the key 5.
fn remembering(f: &mut Fixture) {
    actor(f);
    let h = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(h).expect("live").bytes[0x408..0x40c].copy_from_slice(&5u32.to_le_bytes());
}

/// `actor`, in a squad that holds its own positions, a count of minus one.
fn squad_without(f: &mut Fixture) {
    actor(f);
    let sq = f.ai.squads.alloc(Squad::default()).expect("room");
    let s = f.ai.squads.get_mut(sq).expect("live");
    s.bytes[0x80..0x84].copy_from_slice(&0u32.to_le_bytes());
    s.bytes[0x30] = 0xff;
    let h = f.ai.actors.handle_at(0).expect("seeded");
    f.ai.actors.get_mut(h).expect("live").bytes[0x30..0x34].copy_from_slice(&sq.raw().to_le_bytes());
}

/// The handle of the actor in slot 0.
fn first() -> u32 {
    let mut f = Fixture::new();
    actor(&mut f);
    f.ai.actors.handle_at(0).expect("seeded").raw()
}

/// The handle of the squad in slot 0.
fn squad() -> u32 {
    let mut f = Fixture::new();
    squad_without(&mut f);
    f.ai.squads.handle_at(0).expect("seeded").raw()
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x262640, "the pair's block has bit 15 set", seed: |_| {}, args: Args::none().with_reg(Reg::Ecx, 1).with_reg(Reg::Edx, 0).with_stack(0, 0x8001_0000), compare: [Ret]),
        sim_ai::case!(0x262640, "a block of none", seed: |_| {}, args: Args::none().with_reg(Reg::Ecx, 0xffff).with_reg(Reg::Edx, 0).with_stack(0, 0xffff_0000), compare: [Ret]),
        sim_ai::case!(0x262640, "another block", seed: |_| {}, args: Args::none().with_reg(Reg::Ecx, 2).with_reg(Reg::Edx, 0).with_stack(0, 0x0001_0000), compare: [Ret]),
        sim_ai::case!(0x262800, "a key of none", seed: actor, args: Args::none().with_reg(Reg::Eax, first()).with_reg(Reg::Ebx, 1).with_stack(0, NONE), compare: [Actors]),
        sim_ai::case!(0x262800, "a new key takes the next slot", seed: actor, args: Args::none().with_reg(Reg::Eax, first()).with_reg(Reg::Ebx, 1).with_stack(0, 5), compare: [Actors]),
        sim_ai::case!(0x262800, "a key it has, flag clear", seed: remembering, args: Args::none().with_reg(Reg::Eax, first()).with_reg(Reg::Ebx, 0).with_stack(0, 5), compare: [Actors]),
        sim_ai::case!(0x262890, "a key of none", seed: actor, args: Args::none().with_reg(Reg::Eax, first()).with_stack(0, NONE), compare: [Ret]),
        sim_ai::case!(0x262890, "a recent key", seed: remembering, args: Args::none().with_reg(Reg::Eax, first()).with_stack(0, 5), compare: [Ret]),
        sim_ai::case!(0x262890, "a key it does not have", seed: remembering, args: Args::none().with_reg(Reg::Eax, first()).with_stack(0, 6), compare: [Ret]),
        sim_ai::case!(0x2623a0, "no query", seed: actor, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, first()).with_stack(1, 0).with_stack(2, NONE), compare: [Ret]),
        sim_ai::case!(0x2624d0, "a key with no position", seed: actor, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[0; 30]).with_stack(0, NONE), compare: [Ret, Mem]),
        sim_ai::case!(0x262590, "an actor with no squad", seed: actor, args: Args::none().with_reg(Reg::Eax, first()).with_stack(0, 0).with_stack(1, 1), compare: [Ret]),
        sim_ai::case!(0x262180, "a block of none", seed: actor, args: Args::none().with_stack(0, first()).with_stack(1, NONE).with_stack(2, 0).with_mem(Slot::Stack(3), &[0; 60]).with_mem(Slot::Stack(4), &[0]).with_stack(5, 4).with_stack(6, 0).with_stack(7, 1), compare: [Ret, Mem]),
        sim_ai::case!(0x262180, "an element of none", seed: actor, args: Args::none().with_stack(0, first()).with_stack(1, 0).with_stack(2, NONE).with_mem(Slot::Stack(3), &[0; 60]).with_mem(Slot::Stack(4), &[0]).with_stack(5, 4).with_stack(6, 0).with_stack(7, 2), compare: [Ret, Mem]),
        sim_ai::case!(0x261ec0, "a squad that holds its own positions, a count of minus one", seed: squad_without, args: Args::none().with_stack(0, first()).with_stack(1, squad()).with_mem(Slot::Stack(2), &[0; 60]).with_mem(Slot::Stack(3), &[0]).with_stack(4, 4).with_stack(5, 0), compare: [Ret, Mem]),
        sim_ai::case!(0x261d20, "no squad and no firing set", seed: actor, args: Args::none().with_stack(0, first()).with_mem(Slot::Stack(1), &[0; 60]).with_stack(2, 4).with_stack(3, 0), compare: [Ret, Mem]),
        sim_ai::case!(0x2613d0, "a key with no position", seed: actor, args: Args::none().with_reg(Reg::Eax, first()).with_stack(0, NONE).with_stack(1, 0), compare: [Ret]),
        sim_ai::case!(0x261280, "nothing settled, nothing held", seed: actor, args: Args::none().with_mem(Slot::Reg(Reg::Eax), &[0; 470]).with_stack(0, first()).with_stack(1, 0).with_mem(Slot::Stack(2), &[0]).with_stack(3, 0).with_mem(Slot::Stack(4), &[1]), compare: [Ret, Mem, Actors]),
        sim_ai::case!(0x261510, "a query of kind 4", seed: actor, args: Args::none().with_stack(0, first()).with_mem(Slot::Stack(1), &{ let mut q = [0u32; 470]; q[0] = 4; q }), compare: [Mem]),
        sim_ai::case!(0x2626b0, "a key of none lets go", seed: holding, args: Args::none().with_stack(0, first()).with_stack(1, NONE).with_stack(2, NONE).with_stack(3, 0).with_stack(4, 0).with_stack(5, 0), compare: [Ret, Actors, SightCache]),
        sim_ai::case!(0x2628f0, "a key of none, nothing held", seed: actor, args: Args::none().with_stack(0, first()).with_stack(1, NONE), compare: [Actors, SightCache]),
        sim_ai::case!(0x2628f0, "a key of none lets the held position go", seed: holding, args: Args::none().with_stack(0, first()).with_stack(1, NONE), compare: [Actors, SightCache]),
    ]
}
