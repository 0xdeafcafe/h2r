//! Differential cases for `actor_helpers` (lane 9): each function's early exit and the family that
//! follows it. No function of the module has an `ENTRIES` row yet, so the harness skips the cases
//! until the hooks lane adds them; the seeds are what the lifted function runs on then. The exception
//! is `1e28b0`, which the oracle calls through an entry of its own (`oracle::entry_of`): no hook
//! replaces it, and its cases run.

use std::collections::BTreeMap;

use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Actor;
use sim_ai::tags_l2::{CHAR_BLOCKS, CharImage, Lane2Tags, RawBlock};

use crate::seed::{self, NONE};

/// One live actor in slot 0, AI on, no unit, swarm, clump, character, references or layers.
fn bare(f: &mut Fixture) {
    f.ai.globals.set_on(1);
    f.ai.globals.set_enabled(1);
    let h =
        f.ai.actors
            .alloc(Actor::default())
            .expect("the array has room");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_unit(NONE);
    a.set_other(NONE);
    a.set_clump(NONE);
    a.set_character(NONE);
    a.set_prop_refs(NONE);
    a.set_o26c(NONE);
    a.set_command_script(NONE);
    a.set_o3f4(NONE);
    a.set_o3f8(NONE);
    a.set_stack_top(-1);
}

/// `bare`, active, with a float `+0x4cc`.
fn distance_seed(f: &mut Fixture) {
    bare(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_o4cc(0.7);
}

/// `bare`, as a swarm's actor (`+7` set, no swarm).
fn swarm_actor(f: &mut Fixture) {
    bare(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_o7(1);
}

/// `bare`, active, with a goal position held (`+0x5d0` set, `+0x5ec` the vector).
fn goal_seed(f: &mut Fixture) {
    bare(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_o5d0(1);
    a.set_o5ec([0.0, 0.0, 2.0]);
}

/// A unit that is not a biped or vehicle (kind 5), the first object of the table.
fn plain_object(f: &mut Fixture) {
    seed::object(f, 5, 0);
}

/// A biped (kind 0) whose actor word `+0x12c` is set.
fn biped_object(f: &mut Fixture) {
    let o = seed::object(f, 0, 0);
    seed::set_u32(f, o, 0x12c, 0x1234);
}

/// An address no seed maps: a stun that returns early must not read through it.
const UNMAPPED: u32 = 0xdead_0000;

/// `bare` with the AI enabled, the character `seed::CHAR` whose block at `+0x3c` has a limit of 1.0 at `+0x50`, and
/// the first object (a biped) whose actor word `+0x12c` is that actor.
pub fn stunnable(f: &mut Fixture) {
    bare(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    f.ai.actors.get_mut(h).expect("live").set_character(seed::CHAR);
    let mut blocks = BTreeMap::new();
    for &(off, stride) in CHAR_BLOCKS {
        blocks.insert(off, RawBlock { count: 0, stride, data: Vec::new() });
    }
    let mut data = vec![0u8; 0x70];
    data[0x50..0x54].copy_from_slice(&1.0f32.to_le_bytes());
    blocks.insert(0x3c, RawBlock { count: 1, stride: 0x70, data });
    f.tags.l2 = Lane2Tags::default().with_char(seed::CHAR, CharImage { parent: u32::MAX, blocks });
    let o = seed::object(f, 0, 0);
    seed::set_u32(f, o, 0x12c, h.raw());
}

/// The arguments of a stun (`1e28b0`, `1c9e10`): `who` in `eax`, `edi` pointing at `direction` (or at no mapped
/// memory when there is none, which the function must not read) and the amount in `xmm0`.
pub fn stun_args(who: u32, direction: Option<[f32; 3]>, amount: f32) -> Args {
    let args = Args::none().with_reg(Reg::Eax, who);
    let mut args = match direction {
        Some(d) => args.with_mem(Slot::Reg(Reg::Edi), &d.map(f32::to_bits)),
        None => args.with_reg(Reg::Edi, UNMAPPED),
    };
    args.xmm0 = amount.to_bits();
    args
}

/// The first object of the table, as a raw handle.
const OBJECT0: u32 = 0xe26f_0000;

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    vec![
        sim_ai::case!(0x1e1150, "a team on an actor with no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 5), compare: [Actors, Objects]),
        sim_ai::case!(0x1e11b0, "the same state again", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0), compare: [Ret, Actors, Globals]),
        sim_ai::case!(0x1e1250, "no unit to let go of", seed: bare, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e12b0, "no live object", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Stack(0), &[0; 4]), compare: [Ret]),
        sim_ai::case!(0x1e17d0, "a reference held nowhere", seed: bare, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 9), compare: [Actors]),
        sim_ai::case!(0x1e18f0, "no unit to tell", seed: bare, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, NONE).with_stack(0, 0).with_stack(1, NONE), compare: [Actors]),
        sim_ai::case!(0x1e1de0, "an inactive actor", seed: bare, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x1e1e50, "no target reference", seed: bare, args: Args::none().with_stack(0, 0).with_mem(Slot::Stack(1), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x1e1fd0, "no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e2030, "no weapon", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e20b0, "no character", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e28b0, "no character", seed: bare, args: { let mut a = Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &[0, 0x4040_0000, 0x4080_0000]); a.xmm0 = 2.0f32.to_bits(); a }, compare: [Actors]),
        // The stun's limit is 1.0 (`stunnable`); an amount that does not pass it returns before `edi` is read.
        sim_ai::case!(0x1e28b0, "an amount above the limit", seed: stunnable, args: stun_args(0, Some([0.0, 3.0, 4.0]), 2.0), compare: [Actors]),
        sim_ai::case!(0x1e28b0, "a direction with no length", seed: stunnable, args: stun_args(0, Some([0.0; 3]), 3.0), compare: [Actors]),
        sim_ai::case!(0x1e28b0, "an amount equal to the limit, edi unmapped", seed: stunnable, args: stun_args(0, None, 1.0), compare: [Actors]),
        sim_ai::case!(0x1e28b0, "an amount that is not a number, edi unmapped", seed: stunnable, args: stun_args(0, None, f32::NAN), compare: [Actors]),
        sim_ai::case!(0x1e2930, "a zero definition float", seed: |f| { plain_object(f); f.tags = sim_ai::tags::AiTags::default().with_definition_fd0(0, 0.0); }, args: Args::none().with_reg(Reg::Ecx, OBJECT0).with_stack(0, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x1e2990, "a swarm actor with no swarm", seed: swarm_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 1), compare: [Actors]),
        sim_ai::case!(0x1e2a00, "a swarm actor with no swarm, kept", seed: swarm_actor, args: Args::none().with_reg(Reg::Edi, 0).with_reg(Reg::Eax, 1).with_stack(0, 1), compare: [Actors]),
        sim_ai::case!(0x1e32e0, "no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 1), compare: [Ret, Objects]),
        sim_ai::case!(0x1e3370, "no goal", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ecx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x1e3370, "a held goal position is normalised", seed: goal_seed, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ecx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x1e3400, "a squad word of none, no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, NONE), compare: [Actors]),
        sim_ai::case!(0x1e3480, "a biped's actor", seed: biped_object, args: Args::none().with_reg(Reg::Ecx, OBJECT0), compare: [Ret]),
        sim_ai::case!(0x1e3480, "a scenery object has none", seed: plain_object, args: Args::none().with_reg(Reg::Ecx, OBJECT0), compare: [Ret]),
        sim_ai::case!(0x1e3920, "a float of its own", seed: distance_seed, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x1e3a00, "a plain object's view", seed: plain_object, args: Args::none().with_reg(Reg::Edi, OBJECT0).with_mem(Slot::Stack(0), &[0; 14]), compare: [Mem]),
        sim_ai::case!(0x1e3b00, "a plain object's position", seed: plain_object, args: Args::none().with_reg(Reg::Esi, OBJECT0).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Mem]),
        sim_ai::case!(0x1e4220, "the flag on", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 1), compare: [Actors]),
        sim_ai::case!(0x1e4220, "the flag off", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0), compare: [Actors]),
        sim_ai::case!(0x1e4260, "bit 1 set", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors]),
        sim_ai::case!(0x1e4290, "set with no target", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 1), compare: [Actors]),
        sim_ai::case!(0x1e4290, "cleared", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x1e4310, "no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret, Actors]),
        sim_ai::case!(0x1e4570, "no notice", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x1e4650, "a swarm actor stores the flag", seed: swarm_actor, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Edx, 1), compare: [Actors, Objects]),
        sim_ai::case!(0x1e49d0, "no character", seed: bare, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e4a10, "no character", seed: bare, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e4a50, "no character", seed: bare, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e4a90, "no character", seed: bare, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e4ad0, "no character", seed: bare, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e4b10, "no character", seed: bare, args: Args::none().with_reg(Reg::Ecx, NONE), compare: [Ret]),
        sim_ai::case!(0x1e4be0, "no character", seed: bare, args: Args::none().with_reg(Reg::Ebx, 0), compare: [Ret]),
    ]
}
