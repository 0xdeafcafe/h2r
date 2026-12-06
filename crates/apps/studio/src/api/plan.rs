//! `plan.get`, `.set`, `.check`, `.generate`, `.result`, `.accept` and
//! `.discard` (docs/apps/studio/blockout.md, "Sketch to terrain" and
//! "Interfaces"): a block-out's plan, the proposals generated from it
//! (`plan_gen::generate`, pure and deterministic) and Accept, one undo step
//! of the block-out (`app::blockout_plan`). Nothing but the plan is written
//! before Accept; no method needs a game or a disc.

use agent_proto::RpcError;
use plan_gen::{Options, Plan, Status};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::blockout_plan::result_json;

/// The plan methods.
pub struct Plans;

impl Provider for Plans {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            def(
                m::PLAN_GET,
                "The package's plan, `sources/<map>/plan.yaml`: its frame (map, origin, size, symmetry), and its regions, paths and points, each with an id, a tip, its geometry in world units, a note and the brush it names. `plan` is null when the package has none yet. NO_DOCUMENT when the package has no block-out document; FAILED when the file does not read as a plan",
                r#"{"map?":"string (a package; default the open one)"}"#,
                r#"{"map":"string","path":"string","plan":"object|null"}"#,
                "{}",
            ),
            def(
                m::PLAN_SET,
                "Makes `plan` the package's plan and writes `sources/<map>/plan.yaml`; the block-out is not touched. Answers the plan's marks by what the generator does with them: `makes` (cover, high-ground, footpath), `unsupported` (a tip of the vocabulary not generated yet) and `unread` (a tip outside it), and its `references` block (the reference cards a brief gave it, docs/apps/studio/visual-bible.md) with `current`, whether its index revision is the checkout's cards' now. INVALID_PARAMS when `plan` is not a plan (an object, or its YAML text) or its references name a mark or card it does not have; NO_DOCUMENT when the package has no block-out document",
                r#"{"plan":"any (the plan: an object, or its YAML text)","map?":"string (a package; default the open one)"}"#,
                r#"{"map":"string","path":"string","marks":"integer","makes":"[string]","unsupported":"[string]","unread":"[string]","references":"{index, cards, by_mark, current}|null"}"#,
                r#"{"plan":{"map":"yard","size":[20,20],"regions":[{"id":"crate","tip":"cover","outline":[[1,1],[3,1],[3,2],[1,2]],"height":0.9}]}}"#,
            ),
            def(
                m::PLAN_CHECK,
                "Runs the generator over the block-out as it is and keeps nothing: `ok` false with `refused` (the mark and field, and why) when the plan would be refused, else the marks it would leave (`unsupported`, `unread`, `conflicts`: brushes edited by hand since the mark made them). `plan` checks a plan without setting it. NO_DOCUMENT when there is no block-out document or no plan",
                r#"{"plan?":"any (a plan to check instead of the package's)","map?":"string (a package; default the open one)"}"#,
                r#"{"ok":"boolean","refused?":"string","unsupported?":"[string]","unread?":"[string]","conflicts?":"[{mark,why}]","changed?":"[string]"}"#,
                "{}",
            ),
            def(
                m::PLAN_GENERATE,
                "Generates a proposal from the package's plan over its block-out document as it is now, and answers its `id` at once; `plan.result` reads it. The same plan over the same document gives the same proposal, byte for byte. `only` regenerates the marks named and keeps what the others made. A brush its mark made at the last Accept and a person has since changed or removed is left as it is (a conflict). Nothing is written. NO_DOCUMENT when there is no block-out document or no plan",
                r#"{"seed?":"integer","only?":"[string] (mark ids)","map?":"string (a package; default the open one)"}"#,
                r#"{"id":"integer","state":"ready|refused"}"#,
                "{}",
            ),
            def(
                m::PLAN_RESULT,
                "A proposal (default the latest): `state` (ready, refused, accepted, discarded); for a refused plan `refused`, the mark and field and why; else `counts` by mark status and of the brushes, `changed` (the brushes it adds or changes) and those `brushes`, `unsupported`, `unread`, `conflicts`, the `receipt` (each mark's status, its brushes as generated, why it makes nothing, its carried fields; the source revision), `check` (the candidate's build: faces, triangles, problems), `renders` and `will_write`. Nothing is written yet. NO_DOCUMENT when there is no proposal",
                r#"{"id?":"integer"}"#,
                r#"{"id":"integer","map":"string","state":"string","refused?":"string","counts?":"object","changed?":"[string]","brushes?":"[object]","unsupported?":"[string]","unread?":"[string]","conflicts?":"[{mark,why}]","receipt?":"object","check?":"object","renders?":"[string]","will_write?":"[string]"}"#,
                "{}",
            ),
            def(
                m::PLAN_ACCEPT,
                "Writes proposal `id`'s document to the package's blockout.yaml as one step of the block-out's undo, and rebuilds the Draft preview; the map is rebuilt by blockout.build (`waits`). REFUSED when the proposal was refused, accepted or discarded, or the block-out has changed since it was generated (generate again); INVALID_PARAMS for an unknown id",
                r#"{"id":"integer"}"#,
                r#"{"id":"integer","written":"[string]","changed":"[string]","preview":"object","waits":"[string]"}"#,
                r#"{"id":1}"#,
            ),
            def(
                m::PLAN_DISCARD,
                "Drops proposal `id`; nothing was written for it. REFUSED for an accepted proposal (Undo takes it back); INVALID_PARAMS for an unknown id",
                r#"{"id":"integer"}"#,
                r#"{"id":"integer","state":"string"}"#,
                r#"{"id":1}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::PLAN_GET => Some(get(app, &p)),
            m::PLAN_SET => Some(set(app, &p)),
            m::PLAN_CHECK => Some(check(app, &p)),
            m::PLAN_GENERATE => Some(generate(app, &p)),
            m::PLAN_RESULT => Some(result(app, &p)),
            m::PLAN_ACCEPT => Some(accept(app, &p)),
            m::PLAN_DISCARD => Some(discard(app, &p)),
            _ => None,
        }
    }
}

fn invalid(msg: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, msg)
}

fn path_of(app: &App) -> String {
    app.plan_path().map(|p| p.display().to_string()).unwrap_or_default()
}

fn get(app: &mut App, p: &P) -> Reply {
    app.plan_follow(p.opt_str("map")?)?;
    Ok(json!({
        "map": app.blockout.map(),
        "path": path_of(app),
        "plan": app.plan.plan,
    }))
}

fn plan_param(p: &P, key: &str) -> Result<Option<Plan>, RpcError> {
    match p.get(key) {
        None => Ok(None),
        Some(v) => Plan::from_json(v).map(Some).map_err(|e| invalid(e.to_string())),
    }
}

fn set(app: &mut App, p: &P) -> Reply {
    let plan = plan_param(p, "plan")?.ok_or_else(|| invalid("plan: required"))?;
    plan.check_references().map_err(|e| invalid(e.to_string()))?;
    app.plan_follow(p.opt_str("map")?)?;
    let path = app.plan_set(plan.clone())?;
    let pick = |f: &dyn Fn(&str, &str) -> bool| {
        plan.marks()
            .filter(|(s, mk)| f(s.name(), &mk.tip))
            .map(|(_, mk)| mk.id.clone())
            .collect::<Vec<_>>()
    };
    let makes = |section: &str, tip: &str| {
        plan_gen::plan::SUPPORTED.contains(&tip)
            && plan_gen::Section::ALL.iter().any(|s| s.name() == section && s.vocabulary().contains(&tip))
    };
    Ok(json!({
        "map": app.blockout.map(),
        "path": path.display().to_string(),
        "marks": plan.marks().count(),
        "makes": pick(&makes),
        "unsupported": pick(&|s, t| plan_gen::plan::known(t) && !makes(s, t)),
        "unread": pick(&|_, t| !plan_gen::plan::known(t)),
        "references": plan.references.as_ref().map(|r| {
            let now = super::reference::index_revision();
            json!({
                "index": r.index,
                "cards": r.cards,
                "by_mark": r.by_mark,
                "current": now.as_deref() == Some(r.index.as_str()),
            })
        }),
    }))
}

fn check(app: &mut App, p: &P) -> Reply {
    let given = plan_param(p, "plan")?;
    app.plan_follow(p.opt_str("map")?)?;
    let plan = given
        .or_else(|| app.plan.plan.clone())
        .ok_or_else(|| err(code::NO_DOCUMENT, "no plan; plan.set gives one"))?;
    let doc = app.blockout.doc().ok_or_else(|| err(code::NO_DOCUMENT, "no block-out document is open"))?;
    let last = app.blockout.map().and_then(|m| app.plan.accepted(m));
    Ok(match plan_gen::generate(&plan, doc, Options { last, ..Options::default() }) {
        Err(e) => json!({ "ok": false, "refused": e.to_string() }),
        Ok(prop) => {
            let r = &prop.receipt;
            let ids = |s: Status| r.of(s).map(|m| m.id.clone()).collect::<Vec<_>>();
            json!({
                "ok": true,
                "unsupported": ids(Status::Unsupported),
                "unread": ids(Status::Unread),
                "conflicts": r.of(Status::Conflict).map(|m| json!({"mark": m.id, "why": m.why})).collect::<Vec<_>>(),
                "changed": r.changed,
            })
        }
    })
}

fn generate(app: &mut App, p: &P) -> Reply {
    let seed = p.opt_u64("seed")?.unwrap_or(0);
    let only = match p.get("only") {
        None => None,
        Some(Value::Array(a)) => Some(
            a.iter()
                .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| invalid(format!("only: mark ids, not {v}"))))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Some(v) => return Err(invalid(format!("only: a list of mark ids, not {v}"))),
    };
    app.plan_follow(p.opt_str("map")?)?;
    let id = app.plan_generate(seed, only)?;
    let state = app.plan.result(Some(id)).map(|g| g.state.name());
    Ok(json!({ "id": id, "state": state }))
}

fn result(app: &mut App, p: &P) -> Reply {
    let id = p.opt_u64("id")?;
    let g = app.plan.result(id).ok_or_else(|| match id {
        Some(id) => invalid(format!("no proposal {id}")),
        None => err(code::NO_DOCUMENT, "no proposal yet; plan.generate makes one"),
    })?;
    let path = app.blockout.path().filter(|_| app.blockout.map() == Some(g.map.as_str()));
    Ok(result_json(g, path))
}

fn accept(app: &mut App, p: &P) -> Reply {
    let id = p.u64("id")?;
    app.plan_accept(id)?;
    let changed = app
        .plan
        .result(Some(id))
        .and_then(|g| g.outcome.as_ref().ok())
        .map(|prop| prop.receipt.changed.clone())
        .unwrap_or_default();
    let written: Vec<String> = app.blockout.path().map(|p| p.display().to_string()).into_iter().collect();
    Ok(json!({
        "id": id,
        "written": written,
        "changed": changed,
        "preview": app.blockout.preview_json(),
        "waits": ["blockout.build"],
    }))
}

fn discard(app: &mut App, p: &P) -> Reply {
    let id = p.u64("id")?;
    app.plan_discard(id)?;
    Ok(json!({ "id": id, "state": "discarded" }))
}
