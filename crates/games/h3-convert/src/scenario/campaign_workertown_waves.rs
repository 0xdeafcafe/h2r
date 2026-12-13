//! Lower verified placement actions on their own dormant script. A pending
//! infection cue cannot block the objective or distance-scene threads.
use super::{Block, CONTROL, Result, fade, invalid, name32, squads};
use h3_map::campaign::squads::Wave;

const CUE: &str = "b_wt_spawn_a";

fn wait(nodes: &mut fade::Syntax, test: usize, period: i16, timeout: Option<i32>) -> usize {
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
) -> Result<()> {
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
    Ok(())
}
