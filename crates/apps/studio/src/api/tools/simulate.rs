//! `simulate`: trying the level or its rules without the owner. It names
//! the method that does each; what this build has no method for it says.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{P, err};
use super::{Answer, Desk, RpcError};

// Methods a Studio may be without: they are looked up before they are
// called, so they are names here and not `m::` constants.
const LEVEL: &str = "playtest.level";
const MATCHES: &str = "playtest.matches";
const KINDS: &str = "playtest.kinds";

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let what = p.str("what")?;
    let run = p.opt_str("run")?;
    let options = p.get("options").cloned().unwrap_or_else(|| json!({}));
    if run.is_some() && what != "bots" {
        return Err(err(code::INVALID_PARAMS, format!("run: only bots have runs to ask about, not {what}")));
    }
    match (what, run) {
        ("rules", _) => {
            let done = desk.act(m::RULES_SCENARIOS_RUN, options)?;
            Ok(Answer::new("The script's scenarios ran on the fake game.", json!({"what": what, "result": done})))
        }
        ("bots", None) => {
            let started = desk.act(m::PLAYTEST_RUN, options)?;
            let answer = Answer::new("Bots play the saved level, with no picture.", json!({"what": what, "run": started["run"], "started": started}));
            Ok(answer.next("It runs on by itself. Do something else, then simulate with this run says how far it is. call playtest.cancel stops it."))
        }
        ("bots", Some(run)) => played(desk, run, &options),
        ("level", _) => {
            if !has(desk, LEVEL) {
                return Err(not_here(what));
            }
            let now = desk.act(LEVEL, options)?;
            let answer = Answer::new("A campaign level with no picture.", json!({"what": what, "result": now}));
            Ok(answer.next("options {\"action\":\"start\"} runs the saved level, {\"action\":\"status\"} says how it is and why something was not done, {\"action\":\"stop\"} ends it."))
        }
        ("kinds", _) => {
            if !has(desk, KINDS) {
                return Err(not_here(what));
            }
            let kinds = desk.ask(KINDS, json!({}))?;
            Ok(Answer::new("What can be simulated with no picture, and what this Studio lacks for the rest.", json!({"what": what, "result": kinds})))
        }
        _ => Err(err(code::INVALID_PARAMS, format!("what {what:?}: rules, bots, level or kinds"))),
    }
}

fn has(desk: &Desk, method: &str) -> bool {
    desk.api.methods().iter().any(|d| d.name == method && d.planned.is_none())
}

fn not_here(what: &str) -> RpcError {
    err(code::NOT_YET, format!("{what} is not in this Studio yet"))
}

/// How far a run is, or what came of it.
fn played(desk: &mut Desk, run: &str, options: &Value) -> Result<Answer, RpcError> {
    let at = desk.ask(m::PLAYTEST_STATUS, json!({"run": run}))?;
    if at["state"] == "running" {
        if let Some(step) = at["preparing"].as_str() {
            let answer = Answer::new("The matches have not begun yet.", json!({"what": "bots", "run": run, "preparing": step}));
            return Ok(answer.next("Ask again in a while."));
        }
        let answer = Answer::new("Still playing.", json!({"what": "bots", "run": run, "done": at["done"], "of": at["total"]}));
        return Ok(answer.next("Ask again in a while."));
    }
    let mut data = json!({"what": "bots", "run": run, "state": at["state"], "why": at["why"], "failed": at["failed"]});
    let matches = has(desk, MATCHES);
    if let Some(one) = options.get("match") {
        if !matches {
            return Err(not_here("one match by itself"));
        }
        data["match"] = desk.ask(MATCHES, json!({"run": run, "match": one}))?;
        return Ok(Answer::new("One match of the run, with its players and each death.", data));
    }
    let mut asked = json!({"run": run});
    for key in ["game_type", "measure"] {
        if let Some(given) = options.get(key) {
            asked[key] = given.clone();
        }
    }
    data["result"] = desk.ask(m::PLAYTEST_RESULT, asked)?;
    let answer = if matches {
        data["matches"] = desk.ask(MATCHES, json!({"run": run}))?;
        Answer::new("The run is over.", data).next("options {\"match\": one of them} answers its players and each death. Walked 0 is a match where nobody could move.")
    } else {
        Answer::new("The run is over.", data)
    };
    Ok(answer)
}
