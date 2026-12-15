//! Actor layers, descriptor stamps and impulse scratch against the retail image.

use crate::seed::{self, NONE};
use sim_ai::case::{Case, Cmp, Fixture};
use sim_ai::entry::{Args, Reg, Slot};
use sim_ai::records::Squad;

fn actor(f: &mut Fixture) {
    let actor = seed::actor(f, NONE, seed::CHAR);
    f.tags = std::mem::take(&mut f.tags).with_character(seed::CHAR, seed::character(None));
    let squad = f.ai.squads.alloc(Squad::default()).unwrap();
    f.ai.squads
        .get_mut(squad)
        .unwrap()
        .set_behaviours([u32::MAX; 5]);
    let a = f.ai.actors.get_mut(actor).unwrap();
    a.set_squad(squad.raw());
    a.set_command_script(NONE);
    a.set_o26c(NONE);
    a.set_level2(4);
    a.set_o267(1);
    // Action 2 has no enter, tick or control callbacks.
    a.set_stack_top(0);
    a.bytes[0x90] = 2;
    a.bytes[0x1c4..0x1e8].fill(0xff);
    f.raw.push((0x46f348, vec![0xff; 8]));
    f.raw.push((0x4ee4ec, vec![0x77; 4]));
    f.raw.push((0x557c40, vec![0; 20]));
    f.raw.push((0x4f09c8, vec![0x55; 0x98]));
    f.raw.push((0x47e0d0 + 8, vec![0xfe; 8]));
}

fn impulses(f: &mut Fixture) {
    actor(f);
    let h = f.ai.actors.handle_at(0).unwrap();
    let a = f.ai.actors.get_mut(h).unwrap();
    for (i, (id, priority)) in [(7, 2), (9, 1), (7, 3)].into_iter().enumerate() {
        let at = 0x1c4 + i * 12;
        a.bytes[at..at + 12].copy_from_slice(&[5, 0, 4, 0, id, 0, 8, 0, 2, 0, priority, 0]);
        let slot = if i == 2 { 131 } else { 0 } + u32::from(id);
        f.raw.push((0x4ee4f0 + slot * 24, vec![0x77; 24]));
    }
}

pub fn cases() -> Vec<Case> {
    use Cmp::*;
    let push = Args::none()
        .with_reg(Reg::Ebx, 0)
        .with_stack(1, 1)
        .with_mem(Slot::Stack(2), &[0x77777777; 16]);
    let queue = Args::none()
        .with_stack(0, 9)
        .with_stack(1, 5)
        .with_stack(2, 2)
        .with_stack(3, 7)
        .with_stack(4, NONE)
        .with_stack(5, 3);
    let mut out = vec![
        sim_ai::case!(0x1a6f70, "mark the active stack", seed: actor, args: Args::none(), compare: [Raw]),
        sim_ai::case!(0x1a6fe0, "find an active action", seed: actor, args: Args::none().with_reg(Reg::Edi, 2), compare: [Ret]),
        sim_ai::case!(0x1a7ad0, "actor and target levels", seed: actor, args: Args::none(), compare: [Ret]),
        sim_ai::case!(0x1a7b30, "squad mask", seed: actor, args: Args::none().with_mem(Slot::Reg(Reg::Edi), &[0; 5]), compare: [Mem]),
        sim_ai::case!(0x1a7cc0, "active action ages duplicate impulses", seed: impulses, args: Args::none(), compare: [Actors, Raw]),
        sim_ai::case!(0x1a7cc0, "disabled layer backs out without aging", seed: |f| {
            impulses(f);
            let h = f.ai.actors.handle_at(0).unwrap();
            f.ai.actors.get_mut(h).unwrap().bytes[0x92] = 1;
        }, args: Args::none(), compare: [Actors, Raw]),
        sim_ai::case!(0x1a8080, "select the child layer", seed: actor, args: Args::none().with_reg(Reg::Edx, 2), compare: [Ret]),
        sim_ai::case!(0x1a80e0, "replace the root and copy the request", seed: actor, args: push, compare: [Actors, Ret, Mem]),
        sim_ai::case!(0x1a8220, "replace only the lowest priority", seed: impulses, args: queue, compare: [Actors, Ret]),
        sim_ai::case!(0x1a82d0, "action with no control callback", seed: actor, args: Args::none(), compare: [Actors]),
        sim_ai::case!(0x1a8320, "action with no movement callback", seed: actor, args: Args::none(), compare: [Actors]),
    ];
    out.extend(callback_cases());
    out
}

/// Seed the active layer with nonzero fields so a partial write cannot
/// accidentally pass by overwriting its neighbours with zeroes.
fn active<const ID: u8>(f: &mut Fixture) {
    use sim_ai::records::{PropRef, Swarm};
    let unit = seed::object(f, 0, 0);
    seed::set_u32(f, unit, 0x134, 0xffff_ffff);
    seed::set_i16(f, unit, 0x346, 0x300);
    seed::set_i16(f, unit, 0x336, 7);
    seed::set_u32(f, unit, 0x30, 2.0f32.to_bits());
    let h = seed::actor(f, unit.raw(), seed::CHAR);
    let swarm = f.ai.swarms.alloc(Swarm::default()).unwrap();
    f.ai.swarms.get_mut(swarm).unwrap().set_o1c(15);
    let mut reference = PropRef::default();
    reference.set_o24(2);
    reference.set_o28(1.25);
    let target = f.ai.prop_refs.alloc(reference).unwrap();
    let a = f.ai.actors.get_mut(h).unwrap();
    a.set_other(swarm.raw());
    a.set_o338(target.raw());
    a.set_o26c(target.raw());
    a.set_level2(3);
    a.set_o5ac(unit.raw());
    a.set_o50c(1);
    a.set_o504(if ID == 130 { 2 } else { 1 });
    a.set_o3e0(24);
    a.set_stack_top(0);
    a.bytes[0x90] = ID;
    a.bytes[0x9c..0xd0].fill(0x51);
    a.bytes[0x290..0x294].copy_from_slice(&1.0f32.to_le_bytes());
    a.bytes[0xa0..0xa4].copy_from_slice(&0.5f32.to_le_bytes());
    a.bytes[0x402..0x44a].fill(0x55);
    a.bytes[0x488] = 2;
    if ID == 17 {
        a.bytes[0xa2] = 0;
        a.bytes[0xaa..0xac].fill(0xff);
    }
    if ID == 21 {
        a.bytes[0xa0] = 1;
        a.bytes[0xa1] = 0;
    }
}

fn request(id: u32) -> Args {
    Args::none()
        .with_stack(1, id)
        .with_mem(Slot::Stack(2), &[0x7777_7777; 16])
}

fn controls<const ID: u8>(name: &'static str) -> Case {
    sim_ai::case!(0x1a8320, name, seed: active::<ID>, args: Args::none(), compare: [Cmp::Actors])
}

fn callback_cases() -> Vec<Case> {
    use Cmp::*;
    let mut out = vec![
        controls::<5>("follow a direct target"),
        controls::<6>("low level takes priority two"),
        sim_ai::case!(0x1a8320, "level seven follows a target", seed: |f| {
            active::<6>(f);
            let h = f.ai.actors.handle_at(0).unwrap();
            f.ai.actors.get_mut(h).unwrap().set_level2(7);
        }, args: Args::none(), compare: [Actors]),
        sim_ai::case!(0x1a8320, "look at a tracked target in state six", seed: |f| {
            active::<45>(f);
            let mut t = sim_ai::records::Track::default();
            t.bytes[0x70] = 6;
            let track = f.ai.tracks.alloc(t).unwrap();
            let h = f.ai.prop_refs.handle_at(0).unwrap();
            f.ai.prop_refs.get_mut(h).unwrap().set_track(track.raw());
        }, args: Args::none(), compare: [Actors]),
        sim_ai::case!(0x1a8320, "positive position count without a track", seed: |f| {
            active::<45>(f);
            let h = f.ai.prop_refs.handle_at(0).unwrap();
            f.ai.prop_refs.get_mut(h).unwrap().set_track(NONE);
            let h = f.ai.actors.handle_at(0).unwrap();
            f.ai.actors.get_mut(h).unwrap().set_o358(2);
        }, args: Args::none(), compare: [Actors]),
        sim_ai::case!(0x1a82d0, "remember the position key in the next slot", seed: |f| {
            active::<81>(f);
            let h = f.ai.actors.handle_at(0).unwrap();
            let a = f.ai.actors.get_mut(h).unwrap();
            a.set_o504(2);
            a.set_o3fe(3);
            a.bytes[0x418..0x41c].copy_from_slice(&0x12345678u32.to_le_bytes());
        }, args: Args::none(), compare: [Actors]),
        sim_ai::case!(0x1a80e0, "inherit a clump timer except the actor's own", seed: clump, args: request(112), compare: [Actors, Ret, Mem]),
        sim_ai::case!(0x1a80e0, "a missing clump refuses the action", seed: active::<2>, args: request(112), compare: [Actors, Ret, Mem]),
        sim_ai::case!(0x1a80e0, "response copies direction and draws one duration", seed: |f| response(f, 1.25, 0.0), args: request(128), compare: [Actors, Ret, Mem, Rng]),
        sim_ai::case!(0x1a80e0, "an invalid upper bound draws nothing", seed: |f| response(f, 0.0, 0.0), args: request(128), compare: [Actors, Ret, Mem, Rng]),
        sim_ai::case!(0x1a80e0, "character duration rounds ties to even", seed: |f| response(f, 1.0, 0.75), args: request(121), compare: [Actors, Ret, Mem]),
        sim_ai::case!(0x1a80e0, "nonpositive duration selects five seconds", seed: |f| response(f, 1.0, -1.0), args: request(121), compare: [Actors, Ret, Mem]),
        controls::<9>("look at an object position"),
        controls::<10>("follow a prop of kind two"),
        controls::<12>("pose from a layer vector"),
        controls::<16>("clear the timed flags"),
        controls::<17>("consume a pending request"),
        controls::<21>("target at the lower time boundary"),
        controls::<44>("unit state seven"),
        controls::<80>("explicit direction"),
        controls::<81>("look at priority three"),
        controls::<89>("clear a look request"),
        controls::<107>("set both target flags"),
        controls::<108>("face forward"),
        controls::<109>("set only the first target flag"),
        controls::<115>("target request one"),
        controls::<116>("target request three"),
        controls::<118>("target request six"),
        controls::<119>("pose from the actor direction"),
        controls::<128>("pose above the facing threshold"),
        controls::<129>("priority four follows a direct target"),
        controls::<130>("follow the second layer vector"),
        sim_ai::case!(0x1a82d0, "wrap a layer timer", seed: active::<17>, args: Args::none(), compare: [Actors]),
        sim_ai::case!(0x1a80e0, "reject without clearing the old layer", seed: |f| {
            active::<12>(f);
            let h = f.ai.actors.handle_at(0).unwrap();
            f.ai.actors.get_mut(h).unwrap().set_o225(1);
        }, args: request(42), compare: [Actors, Objects, Ret, Mem]),
        sim_ai::case!(0x1a80e0, "clear the unit flag on exit", seed: active::<12>, args: request(2), compare: [Actors, Objects, Ret, Mem]),
        sim_ai::case!(0x1a80e0, "reset the swarm on exit", seed: active::<118>, args: request(2), compare: [Actors, Swarms, Ret, Mem]),
    ];
    for (id, name) in [
        (5, "initialise from the actor position key"),
        (6, "clear a previous target"),
        (10, "draw two independent durations"),
        (14, "reset position keys"),
        (15, "round random seconds before ticks"),
        (42, "accept and reset position keys"),
        (44, "duration in the high word"),
        (99, "select from a target"),
        (102, "reset target and mark the actor"),
        (119, "duration in the low word"),
        (124, "remember the tick and target"),
        (130, "clear the explicit direction flags"),
    ] {
        out.push(sim_ai::case!(0x1a80e0, name, seed: active::<2>, args: request(id), compare: [Actors, Ret, Mem, Rng]));
    }
    out
}

fn response(f: &mut Fixture, upper: f32, duration: f32) {
    use sim_ai::tags_l2::{CharImage, Lane2Tags, RawBlock};
    active::<2>(f);
    let mut data = vec![0; 0x70];
    data[0x54..0x58].copy_from_slice(&0.25f32.to_le_bytes());
    data[0x58..0x5c].copy_from_slice(&upper.to_le_bytes());
    let mut time = vec![0; 12];
    time[8..].copy_from_slice(&duration.to_le_bytes());
    let blocks = [
        (
            0x3c,
            RawBlock {
                count: 1,
                stride: 0x70,
                data,
            },
        ),
        (
            0xc4,
            RawBlock {
                count: 1,
                stride: 12,
                data: time,
            },
        ),
    ]
    .into_iter()
    .collect();
    f.tags.l2 = Lane2Tags::default().with_char(
        seed::CHAR,
        CharImage {
            parent: NONE,
            blocks,
        },
    );
    let h = f.ai.actors.handle_at(0).unwrap();
    let a = f.ai.actors.get_mut(h).unwrap();
    a.set_o318(1.5);
    a.set_o3b8(1);
    a.set_o3bc(0.75);
    a.set_o3c0([0.25, -0.75, -0.5]);
}

fn clump(f: &mut Fixture) {
    use sim_ai::records::Clump;
    active::<112>(f);
    let first = f.ai.actors.handle_at(0).unwrap();
    let mut group = Clump::default();
    group.set_first_actor(first.raw());
    let c = f.ai.clumps.alloc(group).unwrap();
    let head = f.ai.actors.get_mut(first).unwrap();
    head.set_clump(c.raw());
    head.bytes[0x9c..0x9e].copy_from_slice(&300i16.to_le_bytes());
    let mut prev = first;
    for (id, ticks) in [(112, 17i16), (2, 99), (112, 38), (112, -1)] {
        let h = seed::actor(f, NONE, seed::CHAR);
        f.ai.actors
            .get_mut(prev)
            .unwrap()
            .set_next_in_clump(h.raw());
        let a = f.ai.actors.get_mut(h).unwrap();
        a.set_clump(c.raw());
        a.set_next_in_clump(NONE);
        a.set_stack_top(1);
        a.bytes[0xd0] = id;
        a.bytes[0xdc..0xde].copy_from_slice(&ticks.to_le_bytes());
        prev = h;
    }
}
