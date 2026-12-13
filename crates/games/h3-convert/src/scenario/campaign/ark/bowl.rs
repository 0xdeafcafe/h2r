//! Lower the independent Bowl 1 dispatch, progress and checkpoint threads.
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
    let (wait, args) = n.typed_call(21, "sleep_until", 4);
    n.link(previous, wait);
    n.link(args, test);
    if let Some(ticks) = interval {
        let period = n.push(7, 7, 9, u32::MAX, ticks as u32);
        n.link(test, period);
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
    actors: Option<&super::super::squads::Bindings<'_>>,
) -> Result<()> {
    // Flight commands use fixed slots after the opening. Append only once
    // those optional scripts have been linked, on both installation paths.
    let script = (scripts.bytes.len() / 0x28) as u32;
    let slot = (globals.bytes.len() / 0x28) as u32;
    zero_shorts(n, globals, &[PROGRESS])?;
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
    unary(n, branch, 475, "player_disable_movement", 5, 0);

    let (bowl, head) = n.typed_call(0, "begin", 4);
    let run = fade::wake(n, head, player, script + 1);
    let ready = compare(n, 17, ">=", PROGRESS, slot, 7, 10);
    let wait = poll(n, run, ready, None);
    let past = compare(n, 17, ">=", GLOBALS[1], 2, 7, 30);
    let wait = poll(n, wait, past, Some(plan.save_period));
    let mut tail = save(n, wait);
    if let Some(rows) = actors {
        use super::super::squads;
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
    append_scripts(scripts, vec![(encounter, 1, bowl), (player, 1, route)])
}
