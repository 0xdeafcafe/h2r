//! Chief's Crater, Jungle Walk and Grunt Camp objective waits, assignments and saves.
//! These statements join each encounter's existing begin.
//! No new thread or explicit revert belongs to this part of the script.

use super::fade::Syntax;
use crate::campaign_scripts::{Lowered, Node, Op};
use crate::{Result, invalid};
use h3_map::campaign::scripts::{JungleObjective, Objective, Wait};

#[path = "campaign_grunt_camp.rs"]
pub(super) mod camp;

#[cfg(test)]
#[path = "campaign_checkpoint_tests.rs"]
mod tests;

// Destination globals, after g_player_start_pitch. The source bindings
// are checked separately before writing any nodes.
const DEBUG: u32 = 1;
const CONTROL: u32 = 2;

struct Gate<'a> {
    name: &'a str,
    volume: u16,
    period: i16,
}

struct Checkpoint<'a> {
    before: Gate<'a>,
    message: &'a str,
    control: i16,
    resume: Gate<'a>,
}

fn gate<'a>(node: &Node<'a>, expected: &Wait) -> Result<Gate<'a>> {
    let (Op::SleepUntil, [condition, period]) = (node.op, node.args.as_slice()) else {
        return Err(invalid("expected a crater checkpoint wait"));
    };
    let (Op::VolumeTestObjects, [volume], Op::Short(period)) =
        (condition.op, condition.args.as_slice(), period.op)
    else {
        return Err(invalid("invalid crater player test or polling period"));
    };
    let (Op::Volume(index), Some(name)) = (volume.op, volume.source.name.as_deref()) else {
        return Err(invalid("unbound crater checkpoint volume"));
    };
    if node.source.id != expected.expression || period != expected.interval || period <= 0 {
        return Err(invalid("crater checkpoint wait disagrees with the source"));
    }
    Ok(Gate {
        name,
        volume: index,
        period,
    })
}

fn read<'a>(lowered: &Lowered<'a>) -> Result<Checkpoint<'a>> {
    let opening = lowered.opening;
    let rows = &lowered
        .scripts
        .get(&opening.encounter)
        .ok_or_else(|| invalid("missing crater encounter"))?
        .args;
    let start = rows
        .iter()
        .position(|n| n.source.id == opening.before.expression)
        .ok_or_else(|| invalid("missing first crater checkpoint wait"))?;
    let Some([before, debug, set, save, resume]) = rows.get(start..start + 5) else {
        return Err(invalid("truncated crater checkpoint"));
    };
    if save.source.id != opening.save || save.op != Op::Save || !save.args.is_empty() {
        return Err(invalid("expected the encounter's regular game_save"));
    }
    let (Op::If, [flag, print]) = (debug.op, debug.args.as_slice()) else {
        return Err(invalid("missing crater debug branch"));
    };
    let (Op::Global(debug_index), Op::Print, [text]) = (flag.op, print.op, print.args.as_slice())
    else {
        return Err(invalid("invalid crater debug print"));
    };
    let Op::String(message) = text.op else {
        return Err(invalid("nonliteral crater debug message"));
    };
    let (Op::Set, [target, value]) = (set.op, set.args.as_slice()) else {
        return Err(invalid("missing crater objective assignment"));
    };
    let (Op::Global(control_index), Op::Short(control)) = (target.op, value.op) else {
        return Err(invalid("invalid crater objective assignment"));
    };
    if flag.source.name.as_deref() != Some("debug")
        || lowered.globals.get(&debug_index).map(|n| n.op) != Some(Op::Boolean(false))
        || target.source.name.as_deref() != Some("g_cc_obj_control")
        || control_index != opening.control_global
        || lowered.globals.get(&control_index).map(|n| n.op) != Some(Op::Short(0))
    {
        return Err(invalid(
            "crater checkpoint global binding or initializer mismatch",
        ));
    }
    Ok(Checkpoint {
        before: gate(before, &opening.before)?,
        message,
        control,
        resume: gate(resume, &opening.resume)?,
    })
}

// H2 Xbox descriptors. The wait reevaluates (players) on each poll.
// Trigger indices come from the destination block's unique names.
pub(super) fn volume_test(nodes: &mut Syntax, (name, index): (&str, u16)) -> usize {
    let (test, args) = nodes.typed_call(33, "volume_test_objects", 5);
    let name = nodes.token(name);
    let volume = nodes.push(13, 13, 9, name, u32::from(index));
    let (players, _) = nodes.typed_call(28, "players", 31);
    nodes.link(args, volume);
    nodes.link(volume, players);
    test
}

pub(super) fn player_wait(
    nodes: &mut Syntax,
    first: (&str, u16),
    second: Option<(&str, u16)>,
    interval: Option<i16>,
) -> usize {
    let (sleep, head) = nodes.typed_call(21, "sleep_until", 4);
    let test = if let Some(second) = second {
        // A single wait with a short-circuit predicate. Sequential sleeps
        // would require both paths to be visited.
        let (either, args) = nodes.typed_call(6, "or", 5);
        let left = volume_test(nodes, first);
        let right = volume_test(nodes, second);
        nodes.link(args, left);
        nodes.link(left, right);
        either
    } else {
        volume_test(nodes, first)
    };
    nodes.link(head, test);
    // An omitted period is meaningful (Xbox sleep_until defaults to 30).
    if let Some(interval) = interval {
        let period = nodes.push(7, 7, 9, u32::MAX, interval as u32);
        nodes.link(test, period);
    }
    sleep
}

fn wait(nodes: &mut Syntax, gate: Gate<'_>) -> usize {
    player_wait(nodes, (gate.name, gate.volume), None, Some(gate.period))
}

fn emit(nodes: &mut Syntax, previous: usize, body: Checkpoint<'_>) -> usize {
    let before = wait(nodes, body.before);
    let (branch, condition) = nodes.typed_call(2, "if", 4);
    let name = nodes.token("debug");
    let debug = nodes.push(5, 5, 13, name, DEBUG);
    let (print, args) = nodes.typed_call(27, "print", 4);
    let token = nodes.token(body.message);
    let message = nodes.push(9, 9, 9, token, token);
    nodes.link(condition, debug);
    nodes.link(debug, print);
    nodes.link(args, message);

    let set = assignment(nodes, "g_cc_obj_control", CONTROL, body.control);
    let (save, _) = nodes.typed_call(588, "game_save", 4);
    let resume = wait(nodes, body.resume);
    nodes.link(previous, before);
    nodes.link(before, branch);
    nodes.link(branch, set);
    nodes.link(set, save);
    nodes.link(save, resume);
    resume
}

/// Validate every operand before touching the encounter's sibling chain.
/// Return the final wait so a later continuation can link to its next field.
pub(super) fn append(nodes: &mut Syntax, previous: usize, lowered: &Lowered<'_>) -> Result<usize> {
    let body = read(lowered)?;
    Ok(emit(nodes, previous, body))
}

fn assignment(nodes: &mut Syntax, global: &str, slot: u32, control: i16) -> usize {
    let (set, args) = nodes.typed_call(4, "set", 4);
    let name = nodes.token(global);
    // Xbox set uses the untyped opcode sentinel for its lvalue, unlike
    // a global read. Type 7 and the low word still identify the short.
    let target = nodes.push(u16::MAX, 7, 13, name, slot);
    let value = nodes.push(7, 7, 9, u32::MAX, u32::from(control as u16));
    nodes.link(args, target);
    nodes.link(target, value);

    set
}

// Resume the crater thread at its existing second wait. The Jungle Walk
// thread has no prior volume wait and must start at its own first gate.
pub(super) fn objectives(
    nodes: &mut Syntax,
    mut previous: usize,
    steps: &[Objective],
    global: &str,
    slot: u32,
    names: &[&str],
    resumed: Option<&Wait>,
) -> Result<usize> {
    for step in steps {
        if resumed.is_none_or(|w| w.expression != step.gate.expression) {
            let first = (step.name.as_str(), volume_index(names, &step.name)?);
            let second = match &step.alternative {
                Some((name, gate)) => {
                    if gate.expression != step.gate.expression
                        || gate.interval != step.gate.interval
                    {
                        return Err(invalid("inconsistent objective wait alternatives"));
                    }
                    Some((name.as_str(), volume_index(names, name)?))
                }
                None => None,
            };
            let wait = player_wait(nodes, first, second, Some(step.gate.interval));
            nodes.link(previous, wait);
            previous = wait;
        }
        previous = objective(nodes, previous, global, slot, step.value, step.save);
    }
    Ok(previous)
}

pub(super) fn objective(
    nodes: &mut Syntax,
    previous: usize,
    global: &str,
    slot: u32,
    value: i16,
    save: bool,
) -> usize {
    let set = assignment(nodes, global, slot, value);
    nodes.link(previous, set);
    if save {
        let (save, _) = nodes.typed_call(588, "game_save", 4);
        nodes.link(set, save);
        save
    } else {
        set
    }
}

pub(super) fn volume_index(names: &[&str], name: &str) -> Result<u16> {
    let mut hits = names.iter().enumerate().filter(|(_, n)| **n == name);
    let (Some((index, _)), None) = (hits.next(), hits.next()) else {
        return Err(invalid(format!(
            "missing or duplicate scenario volume {name}"
        )));
    };
    Ok(i16::try_from(index).map_err(|_| invalid("trigger index overflow"))? as u16)
}

/// The placement run ends at the authored one-tick sleep. Resolve the
/// entire continuation before attaching it to the Jungle Walk thread.
pub(super) fn after_placements(
    nodes: &mut Syntax,
    previous: usize,
    names: &[&str],
    steps: &[JungleObjective],
) -> Result<usize> {
    let expected = [
        ("tv_jw_04", None, Some(1), true),
        ("tv_jw_05", None, None, false),
        ("tv_jw_06a", Some("tv_jw_06b"), Some(1), true),
        ("tv_jw_07", None, Some(1), true),
        ("tv_jw_08", None, Some(1), false),
    ];
    if steps.len() != expected.len() {
        return Err(invalid("incomplete Jungle Walk continuation"));
    }
    let mut gates = Vec::with_capacity(steps.len());
    for (i, (step, (first, second, interval, save))) in steps.iter().zip(expected).enumerate() {
        let volumes = step.volumes.iter().map(|(name, _)| name.as_str());
        if step.value != 4 + i as i16
            || step.interval != interval
            || step.save != save
            || !volumes.eq(std::iter::once(first).chain(second))
        {
            return Err(invalid(format!("invalid Jungle Walk objective at {first}")));
        }
        let first = (first, volume_index(names, first)?);
        let second = second
            .map(|name| volume_index(names, name).map(|i| (name, i)))
            .transpose()?;
        gates.push((step, first, second));
    }

    let (sleep, args) = nodes.typed_call(19, "sleep", 4);
    let one = nodes.push(7, 7, 9, u32::MAX, 1);
    nodes.link(args, one);
    nodes.link(previous, sleep);
    let mut last = sleep;
    for (step, first, second) in gates {
        let wait = player_wait(nodes, first, second, step.interval);
        nodes.link(last, wait);
        last = objective(nodes, wait, "g_jw_obj_control", 3, step.value, step.save);
    }
    Ok(last)
}

pub(super) fn volume_wait(
    nodes: &mut Syntax,
    previous: usize,
    names: &[&str],
    name: &str,
    source: &Wait,
) -> Result<usize> {
    let volume = volume_index(names, name)?;
    let sleep = wait(
        nodes,
        Gate {
            name,
            volume,
            period: source.interval,
        },
    );
    nodes.link(previous, sleep);
    Ok(sleep)
}

/// Path A sets its control before saving. The script inserts the upper
/// squads between the third checkpoint and the next volume wait.
pub(super) fn path_a(
    n: &mut Syntax, tail: usize, names: &[&str], steps: &[JungleObjective], slot: u32,
    bindings: &super::squads::Bindings<'_>,
) -> Result<()> {
    direct_steps(n, tail, names, steps, "g_pa_obj_control", slot, |n, last, value| {
        if value == 3 {
            super::squads::append_path_a_upper(n, last, bindings)
        } else {
            Ok(last)
        }
    })
}

/// Path A and Substation both save after assigning the encounter control.
/// Extra placements at a checkpoint belong to its continuation.
pub(super) fn direct_steps(
    n: &mut Syntax, mut tail: usize, names: &[&str], steps: &[JungleObjective], global: &str,
    slot: u32, mut after: impl FnMut(&mut Syntax, usize, i16) -> Result<usize>,
) -> Result<()> {
    for step in steps {
        let [(name, _)] = step.volumes.as_slice() else {
            return Err(invalid("expected one Sierra trigger"));
        };
        let index = volume_index(names, name)?;
        let wait = player_wait(n, (name, index), None, step.interval);
        n.link(tail, wait);
        let saved = objective(n, wait, global, slot, step.value, step.save);
        tail = after(n, saved, step.value)?;
    }
    Ok(())
}
