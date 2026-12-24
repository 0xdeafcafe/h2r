//! Differential cases for `actor_helpers`. The oracle calls internal actor helpers through
//! `actor_entries` and supplies its own entry for the stun at `1e28b0`.

use std::collections::BTreeMap;

use sim_ai::case::{Case, Cmp, Fixture, RAW_BASE};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::{Actor, Swarm};
use sim_ai::tags_l2::{CHAR_BLOCKS, CharImage, Lane2Tags, RawBlock};

use crate::seed::{self, NONE};

/// Exercise the same calls as the AI callers, including the recent-key cases in `props::third`.
pub(crate) fn actor_entries(addr: u32) -> Option<sim_ai::entry::Entry> {
    use sim_ai::entry::{Entry, Ret, RetKind, Sig};
    use sim_ai::x::ai;
    use sim_world::Handle;

    Some(match addr {
        0x1e1150 => Entry::new(addr, Sig::new(&[Reg::Eax, Reg::Ecx], 0, RetKind::None), |cx, args| {
            Box::pin(async move {
                ai::actor_set_team(cx, Handle::from_raw(args.eax()), args.ecx() as u16).await;
                Ret::none()
            })
        }),
        0x1e1250 => Entry::new(addr, Sig::new(&[], 1, RetKind::None), |cx, args| {
            Box::pin(async move {
                ai::actor_detach_from_unit(cx, Handle::from_raw(args.stack(0))).await;
                Ret::none()
            })
        }),
        0x1e17d0 => Entry::new(addr, Sig::new(&[Reg::Ebx], 1, RetKind::None), |cx, args| {
            Box::pin(async move {
                ai::actor_handle_deleted_object(cx, args.ebx(), args.stack(0)).await;
                Ret::none()
            })
        }),
        0x1e18f0 => Entry::new(addr, Sig::new(&[Reg::Ecx, Reg::Edx], 2, RetKind::None), |cx, args| {
            Box::pin(async move {
                ai::actor_handle_weapon_trade(cx, args.ecx(), args.edx(), [args.stack(0), args.stack(1)]).await;
                Ret::none()
            })
        }),
        0x1e1de0 => Entry::new(addr, Sig::new(&[Reg::Ecx], 0, RetKind::Al), |cx, args| {
            Box::pin(async move { Ret::al(ai::actor_in_combat(cx, Handle::from_raw(args.ecx())).await) })
        }),
        0x1e2030 => Entry::new(addr, Sig::new(&[Reg::Eax], 0, RetKind::Al), |cx, args| {
            Box::pin(async move { Ret::al(ai::actor_has_ranged_weapon(cx, Handle::from_raw(args.eax())).await) })
        }),
        0x1e2990 => Entry::new(addr, Sig::new(&[Reg::Ecx], 1, RetKind::None), |cx, args| {
            Box::pin(async move {
                ai::actor_erase(cx, args.ecx(), args.stack(0)).await;
                Ret::none()
            })
        }),
        0x1e3480 => Entry::new(addr, Sig::new(&[Reg::Ecx], 0, RetKind::Eax), |cx, args| {
            Box::pin(async move { Ret::eax(sim_ai::actor_helpers::actor_index_from_object(cx, args.ecx())) })
        }),
        0x1e3a00 => Entry::new(addr, Sig::new(&[Reg::Edi], 1, RetKind::None), |cx, args| {
            Box::pin(async move {
                let at = args.stack(0);
                let mut block = std::array::from_fn(|i| cx.mem_u32(at + 4 * i as u32));
                ai::actor_input_sample_position(cx, args.edi(), &mut block).await;
                for (i, word) in block.into_iter().enumerate() {
                    cx.set_mem_u32(at + 4 * i as u32, word);
                }
                Ret::none()
            })
        }),
        0x1e4290 => Entry::new(addr, Sig::new(&[Reg::Eax], 1, RetKind::None), |cx, args| {
            Box::pin(async move {
                ai::actor_unit_control_boost(cx, Handle::from_raw(args.eax()), args.stack(0) as u8 != 0).await;
                Ret::none()
            })
        }),
        0x262890 => Entry::new(addr, Sig::new(&[Reg::Eax], 1, RetKind::Al), |cx, args| {
            Box::pin(async move {
                Ret::al(ai::actor_firing_position_discarded(cx, Handle::from_raw(args.eax()), args.stack(0)).await)
            })
        }),
        _ => return None,
    })
}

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

/// Erasure runs the full actor teardown. Empty joint, squad and sight-cache slots are all -1.
fn erase_swarm_actor(f: &mut Fixture) {
    swarm_actor(f);
    let h = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let a = f.ai.actors.get_mut(h).expect("live");
    a.set_joint_refs([0xff; 0x30]);
    a.set_squad(NONE);
    a.bytes[0x418..0x41c].copy_from_slice(&NONE.to_le_bytes());
}

/// 1e2990 saves the swarm handle before 1e1a00 detaches the actor. The subsequent
/// 28e200 must still free that swarm and clear the spawner's reference to it.
fn spawned_empty_swarm(f: &mut Fixture) {
    erase_swarm_actor(f);
    let actor = f.ai.actors.handle_at(0).expect("live");
    let mut swarm = Swarm::default();
    swarm.set_actor(actor.raw());
    swarm.set_object(NONE);
    swarm.set_spawned(1);
    let swarm = f.ai.swarms.alloc(swarm).expect("room");
    f.ai.actors.get_mut(actor).expect("live").set_other(swarm.raw());
    f.ai.swarm_spawners[3].set_swarm(swarm.raw());
}

/// The swarm owns the chain head. Each creature's block holds its actor and the next object.
fn live_swarm(f: &mut Fixture) {
    let actor = seed::swarm_actor(f, false);
    let a = f.ai.actors.get_mut(actor).expect("live");
    a.set_o7(1);
    let swarm = sim_world::Handle::from_raw(a.other());
    let first = seed::object(f, 12, 0);
    let second = seed::object(f, 12, 0);
    let s = f.ai.swarms.get_mut(swarm).expect("live");
    s.set_object(first.raw());
    s.set_objects(2);
    for (object, next) in [(first, second.raw()), (second, NONE)] {
        seed::set_i16(f, object, 0x13a, seed::SWARM_BLOCK);
        seed::set_u32(f, object, seed::SWARM_BLOCK as u32 + 4, actor.raw());
        seed::set_u32(f, object, seed::SWARM_BLOCK as u32 + 0xc, next);
    }
}

/// A controlled biped with no children, other controllers, inventory or occupied seats.
fn controlled_unit(f: &mut Fixture) {
    bare(f);
    let actor = f.ai.actors.handle_at(0).expect("slot 0 is live");
    let unit = seed::object(f, 0, 0);
    f.ai.actors.get_mut(actor).expect("live").set_unit(unit.raw());
    seed::set_u32(f, unit, 0x12c, actor.raw());
    seed::set_u32(f, unit, 0x134, 3);
    for at in [0x10, 0x130, 0x13c, 0x218, 0x21c, 0x220, 0x224, 0x248, 0x24c] {
        seed::set_u32(f, unit, at, NONE);
    }
    seed::set_u8(f, unit, 0x212, 0xff);
    f.tags = std::mem::take(&mut f.tags).with_definition_f238(0, 0.0);
}

fn armed_unit(f: &mut Fixture) {
    controlled_unit(f);
    let unit = f.objects.handle_at(0).expect("live");
    let definition = 0xe003_0003;
    let weapon = seed::object(f, 2, definition);
    seed::set_u8(f, unit, 0x212, 2);
    seed::set_u32(f, unit, 0x218 + 4 * 2, weapon.raw());
    f.tags = std::mem::take(&mut f.tags).with_definition_fd0(definition, 0.0);
}

fn trade_without_unit(f: &mut Fixture) {
    bare(f);
    // 1e190f reads the player array's data pointer even when no notice will be sent.
    f.raw.push((guest_layout::global::PLAYERS.base, RAW_BASE.to_le_bytes().to_vec()));
    let mut header = vec![0; 0x48];
    header[0x44..].copy_from_slice(&(RAW_BASE + 0x50).to_le_bytes());
    f.raw.push((RAW_BASE, header));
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

fn view_object(f: &mut Fixture) {
    let o = seed::object(f, 5, 0);
    // With no physics component, ba1d0 reads the velocity from the object itself.
    seed::set_u32(f, o, 0xb4, NONE);
    seed::set_u32(f, o, 0x28, 0x1234_5678);
    seed::set_u32(f, o, 0x2c, 0x7654_3210);
    for (i, at) in [0x64, 0x68, 0x6c, 0x70, 0x74, 0x78, 0x88, 0x8c, 0x90].into_iter().enumerate() {
        seed::set_u32(f, o, at, (i as f32 + 0.5).to_bits());
    }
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
        sim_ai::case!(0x1e1150, "the unit takes the actor's team", seed: controlled_unit, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0xabcd_0005), compare: [Actors, Objects]),
        sim_ai::case!(0x1e1150, "the team reaches both swarm creatures", seed: live_swarm, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 5), compare: [Actors, Swarms, Objects]),
        sim_ai::case!(0x1e11b0, "the same state again", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0), compare: [Ret, Actors, Globals]),
        sim_ai::case!(0x1e1250, "no unit to let go of", seed: bare, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e1250, "release the controlled biped", seed: controlled_unit, args: Args::none().with_stack(0, 0), compare: [Actors, Objects]),
        sim_ai::case!(0x1e12b0, "no live object", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Stack(0), &[0; 4]), compare: [Ret]),
        sim_ai::case!(0x1e17d0, "a reference held nowhere", seed: bare, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 9), compare: [Actors]),
        sim_ai::case!(0x1e17d0, "clear a target and its flags", seed: |f| {
            bare(f);
            let h = f.ai.actors.handle_at(0).expect("live");
            let a = f.ai.actors.get_mut(h).expect("live");
            a.set_o26c(9);
            a.set_o266(1);
            a.set_o267(1);
            a.set_o270(7);
        }, args: Args::none().with_reg(Reg::Ebx, 0).with_stack(0, 9), compare: [Actors]),
        sim_ai::case!(0x1e18f0, "no unit to tell", seed: trade_without_unit, args: Args::none().with_reg(Reg::Ecx, 0).with_reg(Reg::Edx, NONE).with_stack(0, 0).with_stack(1, NONE), compare: [Actors, Raw]),
        sim_ai::case!(0x1e1de0, "an inactive actor", seed: bare, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x1e1de0, "active at the twenty-second limit", seed: |f| {
            bare(f);
            let h = f.ai.actors.handle_at(0).expect("live");
            let a = f.ai.actors.get_mut(h).expect("live");
            a.set_active(1);
            a.set_o328(3);
            a.set_o306(600);
        }, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret, Actors]),
        sim_ai::case!(0x1e1e50, "no target reference", seed: bare, args: Args::none().with_stack(0, 0).with_mem(Slot::Stack(1), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x1e1fd0, "no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e2030, "no weapon", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e2030, "a ranged weapon in slot two", seed: armed_unit, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret, Actors, Objects]),
        sim_ai::case!(0x1e20b0, "no character", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Ret]),
        sim_ai::case!(0x1e28b0, "no character", seed: bare, args: { let mut a = Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Edi), &[0, 0x4040_0000, 0x4080_0000]); a.xmm0 = 2.0f32.to_bits(); a }, compare: [Actors]),
        // The stun's limit is 1.0 (`stunnable`); an amount that does not pass it returns before `edi` is read.
        sim_ai::case!(0x1e28b0, "an amount above the limit", seed: stunnable, args: stun_args(0, Some([0.0, 3.0, 4.0]), 2.0), compare: [Actors]),
        sim_ai::case!(0x1e28b0, "a direction with no length", seed: stunnable, args: stun_args(0, Some([0.0; 3]), 3.0), compare: [Actors]),
        sim_ai::case!(0x1e28b0, "an amount equal to the limit, edi unmapped", seed: stunnable, args: stun_args(0, None, 1.0), compare: [Actors]),
        sim_ai::case!(0x1e28b0, "an amount that is not a number, edi unmapped", seed: stunnable, args: stun_args(0, None, f32::NAN), compare: [Actors]),
        sim_ai::case!(0x1e2930, "a zero definition float", seed: |f| { plain_object(f); f.tags = sim_ai::tags::AiTags::default().with_definition_fd0(0, 0.0); }, args: Args::none().with_reg(Reg::Ecx, OBJECT0).with_stack(0, 0), compare: [Actors, PropRefs]),
        sim_ai::case!(0x1e2990, "a swarm actor with no swarm", seed: erase_swarm_actor, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 1), compare: [Actors, Objects, Rng]),
        sim_ai::case!(0x1e2990, "erase the actor and its spawned swarm", seed: spawned_empty_swarm, args: Args::none().with_reg(Reg::Ecx, 0).with_stack(0, 0), compare: [Actors, Swarms, SwarmSpawners, Objects, Rng]),
        sim_ai::case!(0x1e2a00, "a swarm actor with no swarm, kept", seed: swarm_actor, args: Args::none().with_reg(Reg::Edi, 0).with_reg(Reg::Eax, 1).with_stack(0, 1), compare: [Actors]),
        sim_ai::case!(0x1e32e0, "no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 1), compare: [Ret, Objects]),
        sim_ai::case!(0x1e3370, "no goal", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ecx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x1e3370, "a held goal position is normalised", seed: goal_seed, args: Args::none().with_reg(Reg::Eax, 0).with_mem(Slot::Reg(Reg::Ecx), &[0; 3]), compare: [Ret, Mem]),
        sim_ai::case!(0x1e3400, "a squad word of none, no unit", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, NONE), compare: [Actors]),
        sim_ai::case!(0x1e3480, "a biped's actor", seed: biped_object, args: Args::none().with_reg(Reg::Ecx, OBJECT0), compare: [Ret]),
        sim_ai::case!(0x1e3480, "the swarm block's actor", seed: live_swarm, args: Args::none().with_reg(Reg::Ecx, OBJECT0), compare: [Ret, Swarms, Objects]),
        sim_ai::case!(0x1e3480, "a scenery object has none", seed: plain_object, args: Args::none().with_reg(Reg::Ecx, OBJECT0), compare: [Ret]),
        sim_ai::case!(0x1e3920, "a float of its own", seed: distance_seed, args: Args::none().with_reg(Reg::Ecx, 0), compare: [Ret]),
        sim_ai::case!(0x1e3a00, "a plain object's view", seed: view_object, args: Args::none().with_reg(Reg::Edi, OBJECT0).with_mem(Slot::Stack(0), &[0; 14]), compare: [Mem, Objects]),
        sim_ai::case!(0x1e3b00, "a plain object's position", seed: plain_object, args: Args::none().with_reg(Reg::Esi, OBJECT0).with_mem(Slot::Reg(Reg::Edi), &[0; 3]), compare: [Mem]),
        sim_ai::case!(0x1e4220, "the flag on", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 1), compare: [Actors]),
        sim_ai::case!(0x1e4220, "the flag off", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_reg(Reg::Ecx, 0), compare: [Actors]),
        sim_ai::case!(0x1e4260, "bit 1 set", seed: bare, args: Args::none().with_reg(Reg::Eax, 0), compare: [Actors]),
        sim_ai::case!(0x1e4290, "set with no target", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 1), compare: [Actors]),
        sim_ai::case!(0x1e4290, "cleared", seed: bare, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0), compare: [Actors]),
        sim_ai::case!(0x1e4290, "a zero low byte clears only boost", seed: |f| {
            bare(f);
            let h = f.ai.actors.handle_at(0).expect("live");
            f.ai.actors.get_mut(h).expect("live").set_o810(0x8000_0802);
        }, args: Args::none().with_reg(Reg::Eax, 0).with_stack(0, 0x100), compare: [Actors]),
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
