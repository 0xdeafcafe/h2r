//! `problems.list`: the Problems panel's list (`app::problems`), over
//! `check.run`'s checks, `ui.check`, `hud.check`, the packages' manifest
//! checks and the game's package load. docs/apps/studio/agent-api/agent-api.md.

use studio_proto::{code, method as m};
use serde_json::json;

use super::{Api, MethodDef, P, Reply, checks::CHECKS, def, err};
use crate::App;
use crate::app::problems::SOURCES;

pub(super) const TOUR_START: MethodDef = def(
    "tour.problem_start",
    "In --serve --isolated, move a real player start into the nearest wall the placement check can diagnose. Uses scenario.set and writes nothing to disk",
    r#"{"index":"integer"}"#,
    r#"{"value":"[number,number,number]"}"#,
    r#"{"index":13}"#,
);

pub(super) fn tour_start(api: &mut Api, app: &mut App, p: &P) -> Reply {
    let index = p.usize("index")?;
    let at = app.problem_start_position(index)
        .ok_or_else(|| err(code::REFUSED, "No such player start or no nearby wall to exercise the check"))?;
    api.call(app, m::SCENARIO_SET, json!({
        "block": "starting_locations", "index": index, "field": "position", "value": at
    }))
}

fn list(app: &mut App, p: &P) -> Reply {
    let source = p.opt_str("source")?;
    let select = p.opt_str("select")?;
    let asset = p.opt_str("asset")?;
    if select.is_some_and(str::is_empty) || (select.is_some() && asset.is_some()) {
        return Err(err(code::INVALID_PARAMS, "select needs a finding code and cannot be combined with asset"));
    }
    if let Some(s) = source
        && !SOURCES.contains(&s)
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("source: {} (not {s:?})", SOURCES.join(", ")),
        ));
    }
    // `asset` narrows to the rows about one asset: what the header's
    // **Check** counts.
    let Some(asset) = asset else {
        app.refresh_problems(source);
        let mut reply = app.problems.json(source);
        if let Some(prefix) = select {
            let row = app.problems.of(source).find(|row| row.code.starts_with(prefix))
                .cloned().ok_or_else(|| err(code::REFUSED, format!("No finding has a code beginning with {prefix:?}")))?;
            reply["selected"] = app.problems.row_json(&row);
            app.problems.pick_for_view = Some(row);
        }
        return Ok(reply);
    };
    let narrowed = app
        .refresh_asset_problems(asset, source, CHECKS)
        .map_err(|e| err(code::INVALID_PARAMS, e))?;
    Ok(narrowed.json(source))
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::PROBLEMS_LIST => list(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}
