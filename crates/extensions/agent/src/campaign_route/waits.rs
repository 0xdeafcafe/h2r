//! `campaign.waits`: what each live script thread waits on now
//! (docs/extensions/agent/agent-api-sim.md, "`campaign.waits`"). The
//! condition is the expression of the innermost `sleep_until`, `sleep` or
//! `sleep_forever` frame on the thread's stack, printed as source, with
//! the trigger volumes it tests against the player.

use agent_proto::campaign::{WAITS, WaitsParams, WaitsReply};
pub use agent_proto::campaign::Wait as Rest;
use agent_proto::{RpcError, code};
use hs::vm::{ThreadState, Vm};
use hs::{Datum, Expression, Literal, Scenario};

use super::{MAX_DEPTH, Walk, Why, unavailable};
use crate::{Access, Agent};

/// The builtins a thread rests in.
const RESTS: [&str; 3] = ["sleep_until", "sleep", "sleep_forever"];
/// A longer condition is cut here, with an ellipsis.
const MAX_TEXT: usize = 480;

pub(super) fn install(agent: &Agent) {
    agent.add_game_method(WAITS, Access::Read, |params, _ctx| {
        if !params.is_null() {
            serde_json::from_value::<WaitsParams>(params)
                .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{WAITS}: {e}")))?;
        }
        let waits = now()
            .ok_or_else(|| unavailable("no map's scripts are loaded"))?;
        Ok(serde_json::to_value(WaitsReply { waits }).expect("campaign.waits serialises"))
    });
}

/// What each live thread waits on now (`None` with no map's scripts loaded).
pub fn now() -> Option<Vec<Rest>> {
    engine::hs_runtime::inspect(waits)
}

fn waits(vm: &Vm<'_>) -> Vec<Rest> {
    let s = vm.scenario();
    vm.threads()
        .filter_map(|(slot, t)| {
            let ThreadState::Waiting(wake) = t.state() else {
                return None;
            };
            let script = s.scripts().get(usize::from(t.script()?))?;
            let frames: Vec<Datum> = t.frame_layout().map(|(d, _)| d).collect();
            wait(s, script.name().ok()?, slot as u32, wake, &frames)
        })
        .collect()
}

/// The wait of a thread whose frames, root first, evaluate `frames`.
fn wait(s: &Scenario, script: &str, thread: u32, wake: i32, frames: &[Datum]) -> Option<Rest> {
    let (rest, call) = frames.iter().rev().find_map(|&d| match s.expression(d) {
        Ok(Expression::Call { name, .. }) if RESTS.contains(&name) => Some((name, d)),
        _ => None,
    })?;
    let mut triggers = Vec::new();
    if rest == "sleep_until" {
        let n = s.scripts().len();
        let mut walk = Walk {
            s,
            saves: false,
            visited: vec![false; n],
            names_player: vec![None; n],
            seen: Default::default(),
            out: Vec::new(),
        };
        walk.walk(call, script, false, 0);
        triggers = walk
            .out
            .into_iter()
            .filter(|f| f.why == Why::Player)
            .map(|f| f.volume)
            .collect();
    }
    let mut text = String::new();
    print(s, call, 0, &mut text);
    if text.chars().count() > MAX_TEXT {
        text = text.chars().take(MAX_TEXT).collect::<String>() + "...";
    }
    Some(Rest {
        script: script.to_owned(),
        thread,
        wake,
        rest: rest.to_owned(),
        expression: text,
        triggers,
    })
}

/// Prints the expression at `d` as HaloScript source.
fn print(s: &Scenario, d: Datum, depth: usize, out: &mut String) {
    let Ok(e) = s.expression(d) else {
        out.push('?');
        return;
    };
    if depth > MAX_DEPTH || out.len() > 4 * MAX_TEXT {
        out.push_str("...");
        return;
    }
    match e {
        Expression::Call { name, children, .. } => {
            call(s, name, children.filter_map(Result::ok).collect(), depth, out);
        }
        Expression::ScriptCall { script, children, .. } => {
            let name = script.name().unwrap_or("?");
            call(s, name, children.filter_map(Result::ok).collect(), depth, out);
        }
        Expression::Global { name, .. } => out.push_str(name),
        Expression::Atom { literal, .. } => out.push_str(&match literal {
            Literal::Void => "void".to_owned(),
            Literal::Boolean(b) => b.to_string(),
            Literal::RealBits(b) => f32::from_bits(b).to_string(),
            Literal::Short(n) => n.to_string(),
            Literal::Long(n) => n.to_string(),
            Literal::String(t) => format!("{:?}", String::from_utf8_lossy(t)),
            Literal::FunctionName(n) => n.to_owned(),
            Literal::Symbol { spelling, .. } => spelling.to_owned(),
        }),
    }
}

/// Prints a call of `name` with the arguments `kids`.
fn call(s: &Scenario, name: &str, kids: Vec<Datum>, depth: usize, out: &mut String) {
    out.push('(');
    out.push_str(name);
    for k in kids {
        out.push(' ');
        print(s, k, depth + 1, out);
    }
    out.push(')');
}

#[cfg(test)]
mod tests {
    use hs::fixture::Tables;

    use super::*;

    #[test]
    fn a_wait_prints_its_condition_and_names_the_players_triggers() {
        let mut t = Tables::new();
        let volume = t.literal(20, "tv_bridge", 7);
        let who = t.call(5, "players", 21, &[]);
        let test = t.call(4, "volume_test_objects", 5, &[volume, who]);
        let root = t.call(3, "sleep_until", 4, &[test]);
        t.script("mission", 0, 4, root);
        let s = t.scenario();
        let root = s.scripts()[0].root();
        let w = wait(&s, "mission", 2, 90, &[Datum::NULL, root]).unwrap();
        assert_eq!(w.expression, "(sleep_until (volume_test_objects tv_bridge (players)))");
        assert_eq!(w.triggers, [7]);
        assert_eq!((w.rest.as_str(), w.wake, w.thread), ("sleep_until", 90, 2));
        assert!(wait(&s, "mission", 2, 90, &[Datum::NULL]).is_none());
    }
}
