//! `simulate`: trying the level or its rules without the owner. It names
//! the method that does each; what this build has no method for it says.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{P, err};
use super::{Answer, Desk, RpcError};

/// What can be tried: the method that starts it, and for one that runs on
/// after it answered, the methods that say how far it is and what came of
/// it.
struct Try {
    what: &'static str,
    starts: &'static str,
    follows: Option<(&'static str, &'static str)>,
    says: &'static str,
}

const TRIES: &[Try] = &[
    Try { what: "rules", starts: m::RULES_SCENARIOS_RUN, follows: None, says: "The script's scenarios ran on the fake game." },
    Try { what: "bots", starts: m::PLAYTEST_RUN, follows: Some((m::PLAYTEST_STATUS, m::PLAYTEST_RESULT)), says: "Bots play the saved level." },
    Try { what: "walk", starts: "simulate.walk", follows: None, says: "The route was walked." },
];

pub(super) fn call(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let what = p.str("what")?;
    let one = TRIES.iter().find(|t| t.what == what).ok_or_else(|| err(code::INVALID_PARAMS, format!("what {what:?}: rules, bots or walk")))?;
    let there = desk.api.methods().iter().any(|d| d.name == one.starts && d.planned.is_none());
    if !there {
        return Err(err(code::NOT_YET, format!("{what} cannot be simulated in this Studio yet")));
    }
    let run = p.opt_str("run")?;
    let mut options = p.get("options").cloned().unwrap_or_else(|| json!({}));
    let Some((status, result)) = one.follows else {
        if run.is_some() {
            return Err(err(code::INVALID_PARAMS, format!("run: {what} answers at once and has no run to ask about")));
        }
        let done = desk.act(one.starts, options)?;
        return Ok(Answer::new(one.says, json!({"what": what, "result": done})));
    };
    let Some(run) = run else {
        let started = desk.act(one.starts, options)?;
        let answer = Answer::new(one.says, json!({"what": what, "run": started["run"], "started": started}));
        return Ok(answer.next("It runs on by itself. Do something else, then simulate with this run says how far it is."));
    };
    let at = desk.ask(status, json!({"run": run}))?;
    if at["state"] == "running" {
        let answer = Answer::new("Still playing.", json!({"what": what, "run": run, "done": at["done"], "of": at["total"]}));
        return Ok(answer.next("Ask again in a while."));
    }
    options["run"] = json!(run);
    let came: Value = desk.ask(result, options)?;
    Ok(Answer::new("The run is over.", json!({"what": what, "run": run, "state": at["state"], "failed": at["failed"], "result": came})))
}
