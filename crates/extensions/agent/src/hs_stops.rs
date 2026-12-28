//! `hs.stops` and `hs.step` (docs/extensions/agent/agent-api-input.md,
//! "`hs.stops` and `hs.step`"): script threads held before a call, and the
//! game held with them.
//!
//! The stops and holds are [`hs::vm::Debugger::live`]'s, which the running
//! game's script VM obeys, and the one a restore or `hs.swap` makes from
//! its saved bytes too.

use agent_proto::hs::{
    STEP, STOPS, StepHow, StepParams, StepResult, StopAt, StopRefused, StopSet, StopsParams, StopsResult,
};
use agent_proto::{RpcError, code};
use hs::Scenario;
use hs::vm::{Debugger, Step, Stop};
use serde_json::{Value, json};

use crate::{Access, Agent};

pub fn install(agent: &Agent) {
    agent.add_game_method(STOPS, Access::Act, |v, _| {
        let params: StopsParams = params(STOPS, v)?;
        let debugger = Debugger::live();
        let done = match engine::hs_runtime::inspect(|vm| resolve(vm.scenario(), &params.stops)) {
            Some((stops, done)) => {
                debugger.set_stops(stops);
                done
            }
            None if params.stops.is_empty() => {
                debugger.set_stops([]);
                StopsResult::default()
            }
            None => return Err(RpcError::new(code::UNAVAILABLE, "no map's scripts are loaded")),
        };
        Ok(serde_json::to_value(done).expect("hs.stops serialises"))
    });
    agent.add_game_method(STEP, Access::Act, |v, ctx| {
        let p: StepParams = params(STEP, v)?;
        let how = match p.how {
            StepHow::On => Step::On,
            StepHow::Over => Step::Over,
            StepHow::In => Step::In,
            StepHow::Out => Step::Out,
        };
        let let_go = Debugger::live().step(p.thread.map(|t| t as usize), how);
        if let (Some(thread), 0) = (p.thread, let_go) {
            return Err(RpcError::new(code::INVALID_PARAMS, format!("thread {thread} is not held")));
        }
        ctx.release_game();
        let mut held = ctx.with_guest(|m| crate::hs_state::rows(m))?;
        held.retain(|row| row.held);
        Ok(serde_json::to_value(StepResult { held }).expect("hs.step serialises"))
    });
    // A thread that has just become held holds the game at this boundary.
    let mut seen = 0;
    agent.add_ticker(STOPS, move |ctx| {
        let hits = Debugger::live().hits();
        if hits != seen {
            seen = hits;
            ctx.hold_game();
        }
    });
}

fn params<T: serde::de::DeserializeOwned>(method: &str, v: Value) -> Result<T, RpcError> {
    let v = if v.is_null() { json!({}) } else { v };
    serde_json::from_value(v).map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{method}: {e}")))
}

/// The stops `wanted` names in `scenario`, and what to answer.
fn resolve(scenario: &Scenario, wanted: &[StopAt]) -> (Vec<Stop>, StopsResult) {
    let (mut stops, mut done) = (Vec::new(), StopsResult::default());
    for want in wanted {
        let index = scenario
            .scripts()
            .iter()
            .position(|s| s.name().is_ok_and(|n| n.eq_ignore_ascii_case(&want.script)));
        let found = index
            .ok_or("the level has no script of this name")
            .and_then(|i| {
                let (datum, place) = scenario
                    .call_at(i, want.token as usize)
                    .ok_or("that atom is not a call's name in this script")?;
                Ok((Stop { script: i as u16, datum }, place))
            });
        match found {
            Ok((stop, place)) => {
                stops.push(stop);
                done.set.push(StopSet { script: want.script.clone(), token: want.token, line: place.line });
            }
            Err(why) => done.refused.push(StopRefused {
                script: want.script.clone(),
                token: want.token,
                why: why.to_owned(),
            }),
        }
    }
    (stops, done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs::fixture::Tables;

    #[test]
    fn stops_name_a_call_by_script_and_atom() {
        let mut tables = Tables::new();
        let one = tables.value(7, 1);
        let root = tables.call(1, "invented_print", 4, &[one]);
        tables.script("main", 0, 4, root);
        let scenario = tables.scenario();
        let at = |script: &str, token| StopAt { script: script.to_owned(), token };
        let (stops, done) = resolve(&scenario, &[at("MAIN", 0), at("main", 1), at("gone", 0)]);
        assert_eq!(stops, [Stop { script: 0, datum: root }]);
        assert_eq!(done.set, [StopSet { script: "MAIN".to_owned(), token: 0, line: 2 }]);
        assert_eq!(
            done.refused.iter().map(|r| (r.script.as_str(), r.token)).collect::<Vec<_>>(),
            [("main", 1), ("gone", 0)]
        );
        assert!(params::<StepParams>(STEP, json!({"how":"sideways"})).is_err());
        assert_eq!(params::<StepParams>(STEP, json!({"how":"in"})).unwrap().thread, None);
    }
}
