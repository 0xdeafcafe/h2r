//! Lower each Bowl's independent dispatch, progress and checkpoint threads.
use super::super::squads;
use super::super::{invalid, opening_threads::zero_shorts};
use super::*;

fn compare(
    n: &mut Syntax,
    op: u16,
    name: &str,
    global: &str,
    slot: u32,
    ty: u16,
    value: u32,
) -> usize {
    let (test, left) = n.typed_call(op, name, 5);
    let token = n.token(global);
    let read = n.push(ty, ty, 13, token, slot);
    let rhs = n.push(ty, ty, 9, u32::MAX, value);
    n.link(left, read);
    n.link(read, rhs);
    test
}

fn poll(n: &mut Syntax, previous: usize, test: usize, interval: Option<i16>) -> usize {
    bounded(n, previous, test, interval, None)
}

fn bounded(
    n: &mut Syntax,
    previous: usize,
    test: usize,
    interval: Option<i16>,
    timeout: Option<u32>,
) -> usize {
    let (wait, args) = n.typed_call(21, "sleep_until", 4);
    n.link(previous, wait);
    n.link(args, test);
    if let Some(ticks) = interval {
        let period = n.push(7, 7, 9, u32::MAX, ticks as u32);
        n.link(test, period);
        if let Some(limit) = timeout {
            let ticks = n.push(8, 8, 9, u32::MAX, limit);
            n.link(period, ticks);
        }
    }
    wait
}

pub(super) fn append(
    n: &mut Syntax,
    scripts: &mut Block,
    globals: &mut Block,
    names: &[&str],
    lz_wake: usize,
    plan: &Bowl,
    actors: Option<&squads::Bindings<'_>>,
) -> Result<()> {
    // Flight commands use fixed slots after the opening. Append only once
    // those optional scripts have been linked, on both installation paths.
    let script = (scripts.bytes.len() / 0x28) as u32;
    let slot = (globals.bytes.len() / 0x28) as u32;
    zero_shorts(n, globals, &[PROGRESS, SECOND_PROGRESS])?;
    let [encounter, player] = BOWL_THREADS;
    let [first, rest @ ..] = plan.steps.as_slice() else {
        return Err(invalid("empty Bowl 1 route"));
    };
    let index = plan.dispatch.volume;
    let name = first.name.as_str();
    if first.gate.volume != index
        || names.get(index).copied() != Some(name)
        || names.iter().filter(|&&v| v == name).count() != 1
    {
        return Err(invalid("unbound Ark Bowl 1 cave"));
    }
    let cave = (
        name,
        u16::try_from(index).map_err(|_| invalid("Bowl 1 volume overflow"))?,
    );

    // Unlike the LZ thread, the mission never substitutes a timeout for
    // either aircraft flag. A later insertion takes its own source arm.
    let (either, args) = n.typed_call(6, "or", 5);
    let (physical, head) = n.typed_call(5, "and", 5);
    let here = checkpoint::volume_test(n, cave);
    let landed = arrived(n, true);
    let inserted = compare(n, 17, ">=", GLOBALS[0], 1, 8, 2);
    n.link(args, physical);
    n.link(head, here);
    n.link(here, landed);
    n.link(physical, inserted);
    let gate = poll(n, lz_wake, either, Some(plan.dispatch.interval));
    let (branch, cond) = n.typed_call(2, "if", 4);
    let allowed = compare(n, 18, "<=", GLOBALS[0], 1, 8, 2);
    n.link(gate, branch);
    n.link(cond, allowed);
    fade::wake(n, allowed, encounter, script);
    let release = unary(n, branch, 475, "player_disable_movement", 5, 0);

    // mission_waste has no dependency on b_b1_finished here. A player
    // crossing the cave can start the next encounter during combat.
    let [second, second_player] = SECOND_THREADS;
    let entrance = plan
        .second_steps
        .first()
        .ok_or_else(|| invalid("empty Bowl 2 route"))?;
    let index = plan.second_dispatch.volume;
    if entrance.gate.volume != index || names.get(index).copied() != Some(entrance.name.as_str()) {
        return Err(invalid("unbound Ark Bowl 2 cave"));
    }
    let (either, args) = n.typed_call(6, "or", 5);
    let here = checkpoint::volume_test(
        n,
        (
            &entrance.name,
            u16::try_from(index).map_err(|_| invalid("Bowl 2 volume overflow"))?,
        ),
    );
    let inserted = compare(n, 17, ">=", GLOBALS[0], 1, 8, 3);
    n.link(args, here);
    n.link(here, inserted);
    let wait = poll(n, release, either, Some(plan.second_dispatch.interval));
    let (branch, cond) = n.typed_call(2, "if", 4);
    let allowed = compare(n, 18, "<=", GLOBALS[0], 1, 8, 3);
    n.link(wait, branch);
    n.link(cond, allowed);
    fade::wake(n, allowed, second, script + 2);

    let (bowl, head) = n.typed_call(0, "begin", 4);
    let run = fade::wake(n, head, player, script + 1);
    let ready = compare(n, 17, ">=", PROGRESS, slot, 7, 10);
    let wait = poll(n, run, ready, None);
    let past = compare(n, 17, ">=", GLOBALS[1], 2, 7, 30);
    let wait = poll(n, wait, past, Some(plan.save_period));
    let mut tail = save(n, wait);
    if let Some(rows) = actors {
        for (i, &(target, squad)) in rows.placements.iter().enumerate() {
            if i != 0 {
                tail = delay(n, tail, 1);
            }
            tail = squads::append_selected(n, tail, &[(target, squad)])?;
            if squad.name == h3_map::campaign::squads::BOWL_SNIPERS {
                // Both snipers belong to the same source call, with no
                // intervening sleep. Only team 1 carries mask 0b1100.
                let (branch, test) = squads::heroic(n);
                let name = squads::floodgate_name(squad, 1);
                let extra = squads::place_count(n, target + 1, &name, None);
                n.link(tail, branch);
                n.link(test, extra);
                tail = branch;
            }
        }
        combat(n, globals, tail, rows, slot)?;
    }

    let (route, head) = n.typed_call(0, "begin", 4);
    let (either, args) = n.typed_call(6, "or", 5);
    let here = checkpoint::volume_test(n, cave);
    let restored = compare(n, 17, ">=", PROGRESS, slot, 7, 10);
    n.link(args, here);
    n.link(here, restored);
    let enter = poll(n, head, either, Some(first.gate.interval));
    let assigned = checkpoint::objective(n, enter, PROGRESS, slot, first.value, false);
    checkpoint::objectives(n, assigned, rest, PROGRESS, slot, names, None)?;
    let (start2, head) = n.typed_call(0, "begin", 4);
    let saved = save(n, head);
    fade::wake(n, saved, second_player, script + 3);
    let (route2, head) = n.typed_call(0, "begin", 4);
    checkpoint::objectives(
        n,
        head,
        &plan.second_steps,
        SECOND_PROGRESS,
        slot + 1,
        names,
        None,
    )?;
    append_scripts(
        scripts,
        vec![
            (encounter, 1, bowl),
            (player, 1, route),
            (second, 1, start2),
            (second_player, 1, route2),
        ],
    )
}

// Each flag belongs to a single thread and starts false. Keep its value in
// the scenario globals so a checkpoint restores both flags and wait frames.
fn mark(n: &mut Syntax, globals: &mut Block, previous: usize, name: &str) -> Result<usize> {
    let at = globals.bytes.len();
    globals.bytes.resize(at + 0x28, 0);
    name32(globals, at, name)?;
    let zero = n.push(5, 5, 9, u32::MAX, 0);
    globals
        .put_u16(at + 0x20, 5)
        .put_u32(at + 0x24, fade::datum(zero));
    let (set, head) = n.typed_call(4, "set", 4);
    let token = n.token(name);
    let flag = n.push(u16::MAX, 5, 13, token, (at / 0x28) as u32);
    let yes = n.push(5, 5, 9, u32::MAX, 1);
    n.link(previous, set);
    n.link(head, flag);
    n.link(flag, yes);
    Ok(set)
}

// H2 ai_combat_status_active is short 3. The source asks for the maximum
// across each squad, so a split fireteam contributes its own disjunct.
fn query(n: &mut Syntax, id: u32, name: &str, living_limit: Option<u32>) -> usize {
    let (comparison, head, limit, op, builtin) = match living_limit {
        Some(limit) => (18, "<=", limit, 326, "ai_living_count"),
        None => (17, ">=", 3, 352, "ai_combat_status"),
    };
    let (test, left) = n.typed_call(comparison, head, 5);
    let (value, args) = n.typed_call(op, builtin, 7);
    let token = n.token(name);
    let operand = n.push(19, 19, 9, token, id);
    let rhs = n.push(7, 7, 9, u32::MAX, limit);
    n.link(left, value);
    n.link(args, operand);
    n.link(value, rhs);
    test
}

fn combat(
    n: &mut Syntax,
    globals: &mut Block,
    tail: usize,
    rows: &squads::Bindings<'_>,
    slot: u32,
) -> Result<()> {
    let group = *rows
        .groups
        .get(&12)
        .ok_or_else(|| invalid("missing gr_cov_b1"))?;
    let group = 0x4000_0000 | group as u32;
    let pause = delay(n, tail, 30);
    let (either, mut link) = n.typed_call(6, "or", 5);
    for i in [0, 3, 4, 5, 2, 1, 6] {
        let &(target, squad) = rows
            .placements
            .get(i)
            .ok_or_else(|| invalid("missing Ark combat squad"))?;
        let split = squad.name == h3_map::campaign::squads::BOWL_SNIPERS;
        for team in 0..=usize::from(split) {
            let name = squads::floodgate_name(squad, team);
            let active = query(n, target as u32 + team as u32, &name, None);
            n.link(link, active);
            link = active;
        }
    }
    let (target, initial) = rows.placements[0];
    let empty = query(n, target as u32, &initial.name, Some(0));
    let past = compare(n, 15, ">", PROGRESS, slot, 7, 30);
    n.link(link, empty);
    n.link(empty, past);
    let wait = bounded(n, pause, either, Some(15), Some(3600));
    let started = mark(n, globals, wait, "b_b1_combat_started")?;

    // The other disjunct needs dynamic obj_b1_cov/front membership and
    // the pre-rear reinforcement. Never substitute a group count for it.
    // At rear control the source explicitly suppresses that placement.
    let rear = compare(n, 17, ">=", PROGRESS, slot, 7, 40);
    let rear = poll(n, started, rear, Some(10));
    let one = query(n, group, "gr_cov_b1", Some(1));
    let last = poll(n, rear, one, None);
    let none = query(n, group, "gr_cov_b1", Some(0));
    let done = bounded(n, last, none, Some(30), Some(1800));
    mark(n, globals, done, "b_b1_finished")?;
    Ok(())
}
