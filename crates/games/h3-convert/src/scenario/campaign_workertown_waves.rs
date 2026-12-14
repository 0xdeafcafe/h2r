//! Lower verified placement actions on their own dormant script. A pending
//! infection cue cannot block the objective or distance-scene threads.
use super::{Block, CONTROL, Result, fade, invalid, name32, squads};
use h3_map::campaign::squads::{Distance, Squad, Wave};

const CUE: &str = "b_wt_spawn_a";

pub(super) fn wait(nodes: &mut fade::Syntax, test: usize, period: i16, timeout: Option<i32>) -> usize {
    let (sleep, args) = nodes.typed_call(21, "sleep_until", 4);
    let period = nodes.push(7, 7, 9, u32::MAX, period as u32);
    nodes.link(args, test);
    nodes.link(test, period);
    if let Some(timeout) = timeout {
        let limit = nodes.push(8, 8, 9, u32::MAX, timeout as u32);
        nodes.link(period, limit);
    }
    sleep
}

pub(super) fn append(
    nodes: &mut fade::Syntax,
    globals: &mut Block,
    mut previous: usize,
    bindings: &squads::Bindings<'_>,
    waves: &[Wave],
) -> Result<usize> {
    for &wave in waves {
        let next = match wave {
            Wave::Control { value, period } => {
                let (test, args) = nodes.typed_call(17, ">=", 5);
                let name = nodes.token(CONTROL);
                let control = nodes.push(7, 7, 13, name, 1);
                let threshold = nodes.push(7, 7, 9, u32::MAX, value as u32);
                nodes.link(args, control);
                nodes.link(control, threshold);
                wait(nodes, test, period, None)
            }
            Wave::Spawn { period, timeout } => {
                // The original dialogue sets this global. With the dialogue
                // unlinked, the source's own timeout releases this wait.
                let initial = nodes.push(5, 5, 9, u32::MAX, 0);
                globals.bytes.resize(3 * 0x28, 0);
                name32(globals, 2 * 0x28, CUE)?;
                globals
                    .put_u16(2 * 0x28 + 0x20, 5)
                    .put_u32(2 * 0x28 + 0x24, fade::datum(initial));
                let name = nodes.token(CUE);
                let test = nodes.push(5, 5, 13, name, 2);
                wait(nodes, test, period, Some(timeout))
            }
            Wave::Sleep(ticks) => {
                let (sleep, args) = nodes.typed_call(19, "sleep", 4);
                let ticks = nodes.push(7, 7, 9, u32::MAX, ticks as u32);
                nodes.link(args, ticks);
                sleep
            }
            Wave::Place { slot, below_heroic } => {
                let &(target, squad) = bindings
                    .placements
                    .get(slot)
                    .ok_or_else(|| invalid(format!("unbound Workertown placement {slot}")))?;
                let full = squads::place_count(nodes, target, &squad.name, None);
                if let Some(count) = below_heroic {
                    let (branch, test) = squads::heroic(nodes);
                    let fewer = squads::place_count(nodes, target, &squad.name, Some(count));
                    nodes.link(test, full);
                    nodes.link(full, fewer);
                    branch
                } else {
                    full
                }
            }
        };
        nodes.link(previous, next);
        previous = next;
    }
    Ok(previous)
}

/// At most two Flood releases the wait. The Marine condition is then
/// sampled once, never used as a second wait. Reuse the original squad.
pub(super) fn reinforce(
    n: &mut fade::Syntax,
    previous: usize,
    marines: &(i16, &Squad),
    flood: &(i16, &Squad),
    plan: &Distance,
) {
    let living = |n: &mut fade::Syntax, &(slot, squad): &(i16, &Squad)| {
        let (call, head) = n.typed_call(326, "ai_living_count", 7);
        let token = n.token(&squad.name);
        let who = n.push(19, 19, 9, token, slot as u32);
        n.link(head, who);
        call
    };
    let (pause, arg) = n.typed_call(19, "sleep", 4);
    let delay = n.push(7, 7, 9, u32::MAX, plan.delay as u32);
    n.link(previous, pause);
    n.link(arg, delay);

    // The source flag here only enables the separate Marine exit command.
    let (test, arg) = n.typed_call(18, "<=", 5);
    let remaining = living(n, flood);
    let limit = n.push(7, 7, 9, u32::MAX, plan.limit as u32);
    n.link(arg, remaining);
    n.link(remaining, limit);
    let gate = wait(n, test, plan.period, None);
    n.link(pause, gate);

    let (branch, args) = n.typed_call(2, "if", 4);
    let (test, arg) = n.typed_call(15, ">", 5);
    let survivors = living(n, marines);
    let zero = n.push(7, 7, 9, u32::MAX, 0);
    let place = squads::place_count(n, flood.0, &flood.1.name, Some(plan.count));
    n.link(gate, branch);
    n.link(args, test);
    n.link(arg, survivors);
    n.link(survivors, zero);
    n.link(test, place);
}
