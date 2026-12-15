//! A position group lifts all three machines. The authored damage test is
//! on the replacement crates, after their difficulty-specific creation.
use super::*;
use crate::scenario::{CRATE_PLACEMENT, UNIQUE_ID_HIGH, campaign::squads};
use h1_store::{Refs, key::Game};
use h3_map::campaign::scripts::cortana::rescue::reactor::*;
use map::{FourCC, build::FixupKind};
use std::collections::BTreeMap;

const NAME: usize = OBJECT_NAME_STRIDE as usize;

fn variant(src: &Reactor, difficulty: usize, i: usize) -> (String, usize) {
    let (name, index) = TARGETS[i];
    if difficulty == 0 {
        return (name.to_owned(), index);
    }
    (
        format!("{name}_{}", HIGHER[difficulty - 1].0),
        src.names + (difficulty - 1) * 3 + i,
    )
}

/// Keep the retail placements and add two sets of dormant copies. Their
/// names and palette rows are local to this rebuilt scenario.
pub(super) fn bind(root: &mut Block, refs: &mut Refs, src: &Reactor) -> Result<()> {
    let bad = || invalid("invalid Cortana target placement");
    let layout = block(BlockKind::Crates);
    let palette = layout.palette.as_ref().ok_or_else(bad)?.offset;
    let names = table(root, OBJECT_NAMES, NAME)?;
    if names.len() != src.names * NAME {
        return Err(bad());
    }
    for (name, index) in MACHINES.into_iter().chain([DOOR]) {
        require_object(root, index, name, object_type::MACHINE)?;
    }
    // The flood blockage has physics: the conversion writes it as a crate.
    for (name, index) in BLOCKAGES {
        require_scenery_or_crate(root, index, name)?;
    }
    let bodies = table(root, layout.offset, CRATE_PLACEMENT)?;
    let count = bodies.len() / CRATE_PLACEMENT;
    if layout.max_count.is_some_and(|max| count + 6 > max) {
        return Err(bad());
    }
    let mut rows = Vec::new();
    for (name, index) in TARGETS {
        require_object(root, index, name, object_type::CRATE)?;
        let i = word(names, index * NAME + 0x22) as usize;
        let row = bodies
            .chunks_exact(CRATE_PLACEMENT)
            .nth(i)
            .ok_or_else(bad)?;
        if word(row, placement::NAME) as usize != index || word(row, placement::FLAGS) & 0x41 != 1 {
            return Err(bad());
        }
        rows.push(row.to_vec());
    }
    let group = FourCC(*b"bloc");
    let source = crate::structure::key(Game::Halo3.prefix(), group, CRATE_PATH);
    let keys = HIGHER
        .iter()
        .enumerate()
        .map(|(i, (tier, _))| ((group, i), crate::objects::pylons::variant(&source, tier)))
        .collect::<BTreeMap<_, _>>();
    let mut slots = BTreeMap::new();
    squads::extend(root, refs, palette, 0x28, group, &keys, &mut slots)?;
    let take = |root: &mut Block, at: u32| -> Result<Block> {
        let i = root
            .fixups
            .iter()
            .position(|f| f.offset == at)
            .ok_or_else(bad)?;
        let FixupKind::Block { child, .. } = root.fixups.remove(i).kind else {
            return Err(bad());
        };
        Ok(child)
    };
    let mut names = take(root, OBJECT_NAMES)?;
    let mut crates = take(root, layout.offset)?;
    for tier in 0..2 {
        for (i, row) in rows.iter().enumerate() {
            let (name, index) = variant(src, tier + 1, i);
            let offset = index * NAME;
            let placement = count + 3 * tier + i;
            names.bytes.resize(offset + NAME, 0);
            name32(&mut names, offset, &name)?;
            names
                .put_u16(offset + 0x20, object_type::CRATE.into())
                .put_u16(offset + 0x22, placement as u16);
            let at = crates.bytes.len();
            crates.bytes.extend(row);
            let unique = UNIQUE_ID_HIGH << 16 | (u16::MAX as u32 - (3 * tier + i) as u32);
            crates
                .put_u16(at + placement::PALETTE, slots[&(group, tier)] as u16)
                .put_u16(at + placement::NAME, index as u16)
                .put_u32(at + placement::UNIQUE_ID, unique);
        }
    }
    root.block(OBJECT_NAMES, (src.names + 6) as u32, names)
        .block(layout.offset, (count + 6) as u32, crates);
    Ok(())
}

pub(super) fn object(
    n: &mut Syntax,
    prev: usize,
    (name, i): (&str, usize),
    op: u16,
    ty: u16,
) -> usize {
    let token = n.token(name);
    let arg = n.push(op, ty, 9, token, i as u32);
    n.link(prev, arg);
    arg
}
pub(super) fn device(
    n: &mut Syntax,
    tail: usize,
    who: (&str, usize),
    op: u16,
    value: f32,
) -> usize {
    let (cmd, head) = call(
        n,
        tail,
        op,
        if op == 254 {
            "device_set_power"
        } else {
            "device_set_position"
        },
    );
    let target = object(n, head, who, 60, 54);
    literal(n, target, 6, value.to_bits());
    cmd
}
pub(super) fn position(n: &mut Syntax, head: usize, who: (&str, usize)) -> usize {
    let (test, args) = n.typed_call(13, "=", 5);
    let (read, target) = n.typed_call(257, "device_get_position", 6);
    n.link(head, test);
    n.link(args, read);
    object(n, target, who, 60, 54);
    literal(n, read, 6, 1f32.to_bits());
    test
}

fn conditional(n: &mut Syntax, tail: usize, tier: usize) -> (usize, usize) {
    let (branch, head) = call(n, tail, 2, "if");
    let (test, args) = n.typed_call(13, "=", 5);
    let (read, _) = n.typed_call(468, "game_difficulty_get", 44);
    n.link(head, test);
    n.link(args, read);
    let token = n.token(HIGHER[tier - 1].0);
    let level = n.push(44, 44, 9, token, (tier + 1) as u32);
    n.link(read, level);
    (branch, test)
}

fn replace(n: &mut Syntax, tail: usize, src: &Reactor, tier: usize) -> usize {
    let (body, mut previous) = call(n, tail, 0, "begin");
    for (i, machine) in MACHINES.into_iter().enumerate() {
        let (remove, head) = call(n, previous, 52, "object_destroy");
        object(n, head, machine, 56, 50);
        let (spawn, head) = call(n, remove, 46, "object_create");
        let (name, id) = variant(src, tier, i);
        object(n, head, (&name, id), 56, 56);
        previous = spawn;
    }
    // A missing object reports -1. Observe all three live targets before
    // accepting depletion or subsequent removal of their debris.
    for live in [true, false] {
        let (wait, head) = call(n, previous, 21, "sleep_until");
        let (all, mut args) = n.typed_call(5, "and", 5);
        n.link(head, all);
        for i in 0..3 {
            let (test, cmp) = if live {
                n.typed_call(15, ">", 5)
            } else {
                n.typed_call(18, "<=", 5)
            };
            let (health, head) = n.typed_call(69, "object_get_health", 6);
            let (name, id) = variant(src, tier, i);
            object(n, head, (&name, id), 56, 50);
            n.link(args, test);
            n.link(cmp, health);
            literal(n, health, 6, 0);
            args = test;
        }
        if live {
            literal(n, all, 7, 1);
        }
        previous = wait;
    }
    body
}

pub(super) fn emit(
    n: &mut Syntax,
    globals: &mut Block,
    tail: usize,
    plan: &Rescue,
    objective: u32,
) -> Result<usize> {
    let src = &plan.reactor;
    let (wait, head) = call(n, tail, 21, "sleep_until");
    let (test, args) = n.typed_call(13, "=", 5);
    let (read, arg) = n.typed_call(259, "device_group_get", 6);
    let token = n.token(GROUP);
    let group = n.push(18, 18, 9, token, src.group);
    n.link(head, test);
    n.link(args, read);
    n.link(arg, group);
    literal(n, read, 6, 1f32.to_bits());
    let off = device(n, wait, (PYLON, plan.pylon), 254, 0.);
    let (raised, head) = call(n, off, 21, "sleep_until");
    let (all, mut arg) = n.typed_call(5, "and", 5);
    n.link(head, all);
    for motor in MACHINES {
        arg = position(n, arg, motor);
    }
    let (branch, heroic) = conditional(n, raised, 1);
    let heroic = replace(n, heroic, src, 1);
    let (_, legendary) = conditional(n, heroic, 2);
    let legendary = replace(n, legendary, src, 2);
    replace(n, legendary, src, 0);
    let at = globals.bytes.len();
    globals.bytes.resize(at + 0x28, 0);
    name32(globals, at, BLOWN)?;
    let init = n.push(5, 5, 9, u32::MAX, 0);
    globals
        .put_u16(at + 0x20, 5)
        .put_u32(at + 0x24, fade::datum(init));
    let (set, head) = call(n, branch, 4, "set");
    let name = n.token(BLOWN);
    let flag = n.push(u16::MAX, 5, 13, name, (at / 0x28) as u32);
    n.link(head, flag);
    literal(n, flag, 5, 1);
    let finish = delay(n, set, src.delay);
    let (clear, head) = call(n, finish, 752, "objectives_finish_up_to");
    literal(n, head, 8, 1);
    let announce = fade::wake(n, clear, "objective_3_set", objective);
    let checkpoint = save(n, announce);
    let ready = delay(n, checkpoint, 1);
    let power = device(n, ready, DOOR, 254, 1.);
    let open = device(n, power, DOOR, 256, 1.);
    let (wait, head) = call(n, open, 21, "sleep_until");
    let reached = position(n, head, DOOR);
    literal(n, reached, 7, 1);
    device(n, wait, DOOR, 254, 0.);
    let (show, head) = n.typed_call(0, "begin", 4);
    let due = delay(n, head, 30);
    let (_, head) = call(n, due, 751, "objectives_show_up_to");
    literal(n, head, 8, 2);
    Ok(show)
}

pub(super) fn barriers(n: &mut Syntax, mut tail: usize) -> usize {
    for wall in BLOCKAGES {
        let (create, head) = call(n, tail, 48, "object_create_anew");
        object(n, head, wall, 56, 56);
        tail = create;
    }
    tail
}
