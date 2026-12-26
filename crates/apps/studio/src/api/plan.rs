//! `plan.get`, `.set`, `.check`, `.generate`, `.result`, `.accept` and
//! `.discard` (docs/apps/studio/blockout.md, "Sketch to terrain" and
//! "Interfaces"): a block-out's plan, the proposals generated from it
//! (`plan_gen::generate`, pure and deterministic) and Accept, one undo step
//! of the block-out (`app::blockout_plan`). Nothing but `plan.set`'s plan is
//! written before Accept; no method needs a game or a disc.
//!
//! `plan.underlay`, `.sketch` and `.draft` (docs/apps/studio/concepts.md,
//! "Flow 1: sketch to block-out"): the Plan bench's draft, a calibrated
//! sketch and the marks staged over it (`app::plan_draft`). They write no
//! package file. A draft staged here is an agent's read: `plan.generate
//! {draft}` is refused until the owner approves it through a `plan_read`
//! review in the window.
//!
//! `plan.place` adds, moves, retips or removes one mark of the draft: the
//! operation (`app::plan_marks::Op`) a Plan tool gesture makes in the
//! window, staged the way `plan.draft` stages a plan.

use agent_proto::RpcError;
use plan_gen::sketch::{Calibration, Scale};
use plan_gen::{Options, Plan, Section, Status};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::blockout_plan::result_json;
use crate::app::plan_draft::Lineage;
use crate::app::plan_marks::{self, Op};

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
                "Generates a proposal from the package's plan, or with `draft` from that draft's staged marks, over its block-out document as it is now, and answers its `id` at once; `plan.result` reads it. The same plan over the same document gives the same proposal, byte for byte. `only` regenerates the marks named and keeps what the others made. A brush its mark made at the last Accept and a person has since changed or removed is left as it is (a conflict). Nothing is written. REFUSED for a draft staged over the socket whose read the owner has not approved as it is now (review.add kind plan_read; any edit takes the approval away); a draft drawn by hand needs none. NO_DOCUMENT when there is no block-out document or no plan",
                r#"{"seed?":"integer","only?":"[string] (mark ids)","draft?":"integer (plan.draft's)","map?":"string (a package; default the open one)"}"#,
                r#"{"id":"integer","state":"ready|refused"}"#,
                "{}",
            ),
            def(
                m::PLAN_RESULT,
                "A proposal (default the latest): `state` (ready, refused, accepted, discarded), the `draft` and `draft_digest` it was generated from (null for the package's plan); for a refused plan `refused`, the mark and field and why; else `counts` by mark status and of the brushes, `changed` (the brushes it adds or changes) and those `brushes`, `unsupported`, `unread`, `conflicts`, the `receipt` (each mark's status, its brushes as generated, why it makes nothing, its carried fields; the source revision), `check` (the candidate's build: faces, triangles, problems), `renders` and `will_write` (blockout.yaml and plan.receipt.json, and for a draft plan.yaml and, with a sketch, sketch.png and sketch.yaml). Nothing is written yet. NO_DOCUMENT when there is no proposal",
                r#"{"id?":"integer"}"#,
                r#"{"id":"integer","map":"string","state":"string","draft":"integer|null","draft_digest":"string|null","refused?":"string","counts?":"object","changed?":"[string]","brushes?":"[object]","unsupported?":"[string]","unread?":"[string]","conflicts?":"[{mark,why}]","receipt?":"object","check?":"object","renders?":"[string]","will_write?":"[string]"}"#,
                "{}",
            ),
            def(
                m::PLAN_ACCEPT,
                "Writes proposal `id`'s document to the package's blockout.yaml with its receipt (plan.receipt.json), and for a draft's proposal the draft's plan.yaml and, with a sketch, sketch.png and sketch.yaml, all as one step of the block-out's undo, and rebuilds the Draft preview; the map is rebuilt by blockout.build (`waits`). A write that fails puts every file back. REFUSED when the proposal was refused, accepted or discarded, the block-out has changed since it was generated (generate again), or its draft has changed or lost its approval; INVALID_PARAMS for an unknown id",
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
            def(
                m::PLAN_UNDERLAY,
                "Sets the package's draft's sketch (making the draft when it has none): the PNG or JPEG at `image`, at most 4096 pixels a side, decoded with its orientation applied and staged as a PNG under the workspace, and its calibration. `scale` is two distinct pixel centres inside the picture (`[column, row]`, row 0 at the top) and the world units between them; the lower-left pixel's centre sits on `origin`, image Y runs north, then the picture turns `turn` quarter turns anticlockwise about `origin`. Without `image` the draft's picture is calibrated again. Writes no package file, and takes away any approval of the draft's read. INVALID_PARAMS for a picture that does not decode or is too large, a pixel outside it, the same pixel twice, a length that is not positive, or a turn past 3; NO_DOCUMENT when the package has no block-out document",
                r#"{"image?":"string (a PNG or JPEG path)","scale":"{from:[column,row],to:[column,row],is:number}","origin?":"[x,y] (world units; default [0,0])","turn?":"integer 0-3","draft?":"integer","map?":"string (a package; default the open one)"}"#,
                DRAFT_SHAPE,
                r#"{"image":"sketch.png","scale":{"from":[0,0],"to":[1,0],"is":1}}"#,
            ),
            def(
                m::PLAN_SKETCH,
                "The draft's gridded sheet: its sketch with a line every `grid` world units (default 1), each labelled with its world coordinate, staged as a PNG under the workspace: the one picture an agent reads. Answers its path, the sketch's image digest and the pixel-to-world transform (`units_per_pixel`, `origin`, `turn`, `size`) and the sketch's world corners (top-left, top-right, bottom-right, bottom-left of the picture). Writes no package file. INVALID_PARAMS for a grid that is not positive or draws more than 400 lines; NO_DOCUMENT when the draft has no sketch",
                r#"{"draft":"integer","grid?":"number (world units; default 1)"}"#,
                r#"{"draft":"integer","sheet":"string","sheet_digest":"string","image_digest":"string","grid":"number","transform":"{size,units_per_pixel,origin,turn}","corners":"[[x,y]]"}"#,
                r#"{"draft":1}"#,
            ),
            def(
                m::PLAN_DRAFT,
                "The package's draft (making it when it has none), and with `plan` stages that plan as its marks: an object or its YAML text, the map's own. Answers the draft: its `digest` (sketch, calibration and marks together), `lineage` (agent once the socket has touched it), whether the read is `approved` as it is now and by which `review`, the sketch, the `plan`, and its marks by what the generator does with them (`makes`, `unsupported`, `unread`). The World's Plan layer draws the marks over the sketch. Staging writes no package file and takes away any approval: the owner approves the read as it is now through review.add kind plan_read, target {draft}. INVALID_PARAMS for a plan that does not read or is another map's; NO_DOCUMENT when the package has no block-out document",
                r#"{"draft?":"integer","plan?":"any (the plan: an object, or its YAML text)","map?":"string (a package; default the open one)"}"#,
                DRAFT_SHAPE,
                "{}",
            ),
            def(
                m::PLAN_PLACE,
                "One edit of the package's draft marks, the operation a Plan tool gesture in the window makes: `op` add (default) a `region` (`from` and `to`, the corners of a rectangle, or an `outline` of three or more points), a `path` (`points`, two or more) or a `point` (`at`) with `tip` and an optional `id` (default the tip and a number); move handle `handle` (a corner, a path's point, 0 for a point) of mark `id` `to` a place; set mark `id`'s `tip`; or remove mark `id`. A new cover, high-ground or footpath mark takes the sizes the generator needs and a drawing does not give (cover 0.9 high, high-ground 1.25, footpath 2 wide rising 1.25). Points land on hundredths of a world unit and the plan's frame grows to hold every mark; a draft with no marks yet starts a plan framed by its sketch. Answers the draft as plan.draft does, with `mark`, the mark edited. An edit over the socket makes the draft an agent's read and takes away any approval. INVALID_PARAMS for a missing or bad field, a mark that is not there, two points in one place or a region with no area; NO_DOCUMENT when the package has no block-out document",
                r#"{"op?":"add|move|tip|remove","kind?":"region|path|point (add)","tip?":"string (add, tip)","from?":"[x,y]","to?":"[x,y]","outline?":"[[x,y]]","points?":"[[x,y]]","at?":"[x,y]","id?":"string","handle?":"integer (move)","draft?":"integer","map?":"string (a package; default the open one)"}"#,
                PLACE_SHAPE,
                r#"{"kind":"region","tip":"cover","from":[1,1],"to":[3,2]}"#,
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
            m::PLAN_UNDERLAY => Some(underlay(app, &p)),
            m::PLAN_SKETCH => Some(sketch(app, &p)),
            m::PLAN_DRAFT => Some(draft(app, &p)),
            m::PLAN_PLACE => Some(place(app, &p)),
            _ => None,
        }
    }
}

const DRAFT_SHAPE: &str = r#"{"draft":"integer","map":"string","digest":"string","lineage":"hand|agent","needs_approval":"boolean","approved":"boolean","review":"integer|null","underlay":"{staged,digest,size,units_per_pixel,origin,turn,corners}|null","sheet":"string|null","plan":"object|null","marks":"integer","makes":"[string]","unsupported":"[string]","unread":"[string]","undo":"integer","redo":"integer"}"#;
const PLACE_SHAPE: &str = r#"{"mark":"string","draft":"integer","map":"string","digest":"string","lineage":"hand|agent","approved":"boolean","plan":"object","marks":"integer","makes":"[string]","unsupported":"[string]","unread":"[string]","undo":"integer","redo":"integer"}"#;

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
    let draft = p.opt_u64("draft")?;
    app.plan_follow(draft_map(app, p, draft)?.as_deref())?;
    let id = app.plan_generate(seed, only, draft)?;
    let state = app.plan.result(Some(id)).map(|g| g.state.name());
    Ok(json!({ "id": id, "state": state }))
}

fn result(app: &mut App, p: &P) -> Reply {
    let id = p.opt_u64("id")?;
    let g = app.plan.result(id).ok_or_else(|| match id {
        Some(id) => invalid(format!("no proposal {id}")),
        None => err(code::NO_DOCUMENT, "no proposal yet; plan.generate makes one"),
    })?;
    Ok(result_json(g, &app.plan_will_write(g)))
}

fn accept(app: &mut App, p: &P) -> Reply {
    let id = p.u64("id")?;
    let will = app.plan.result(Some(id)).map(|g| app.plan_will_write(g)).unwrap_or_default();
    app.plan_accept(id)?;
    let changed = app
        .plan
        .result(Some(id))
        .and_then(|g| g.outcome.as_ref().ok())
        .map(|prop| prop.receipt.changed.clone())
        .unwrap_or_default();
    let written: Vec<String> = will.iter().map(|p| p.display().to_string()).collect();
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

/// A pixel `[column, row]` in `key`.
fn pixel(v: &Value, key: &str) -> Result<[u32; 2], RpcError> {
    serde_json::from_value::<[u32; 2]>(v.clone()).map_err(|_| invalid(format!("{key}: a pixel [column, row], not {v}")))
}

/// A point `[x, y]` in world units in `key`.
fn point(v: &Value, key: &str) -> Result<[f64; 2], RpcError> {
    serde_json::from_value::<[f64; 2]>(v.clone()).map_err(|_| invalid(format!("{key}: a point [x, y] in world units, not {v}")))
}

fn underlay(app: &mut App, p: &P) -> Reply {
    let scale = p.get("scale").ok_or_else(|| invalid("scale is required: {from:[column,row],to:[column,row],is}"))?;
    let at = |k: &str| scale.get(k).ok_or_else(|| invalid(format!("scale.{k} is required")));
    let scale = Scale {
        from: pixel(at("from")?, "scale.from")?,
        to: pixel(at("to")?, "scale.to")?,
        is: at("is")?.as_f64().ok_or_else(|| invalid("scale.is: a length in world units"))?,
    };
    let origin = match p.get("origin") {
        None => [0.0, 0.0],
        Some(v) => point(v, "origin")?,
    };
    let turn = match p.opt_u64("turn")? {
        None => 0,
        Some(t) if t <= 3 => t as u8,
        Some(t) => return Err(invalid(format!("turn: {t}: quarter turns, 0 to 3"))),
    };
    let image = p.opt_str("image")?.map(std::path::PathBuf::from);
    let draft = p.opt_u64("draft")?;
    app.plan_follow(draft_map(app, p, draft)?.as_deref())?;
    let i = app.plan_draft_index(draft)?;
    app.plan_underlay(i, image.as_deref(), Calibration { scale, origin, turn }, Lineage::Agent)?;
    Ok(app.plan.drafts[i].json())
}

fn sketch(app: &mut App, p: &P) -> Reply {
    let id = p.u64("draft")?;
    let grid = match p.get("grid") {
        None => 1.0,
        Some(v) => v.as_f64().ok_or_else(|| invalid(format!("grid: a length in world units, not {v}")))?,
    };
    let map = app
        .plan
        .draft(id)
        .map(|d| d.map.clone())
        .ok_or_else(|| invalid(format!("no draft {id} (plan.draft makes one)")))?;
    app.plan_follow(Some(&map))?;
    let i = app.plan_draft_index(Some(id))?;
    app.plan_sheet(i, grid)
}

fn draft(app: &mut App, p: &P) -> Reply {
    let plan = plan_param(p, "plan")?;
    let draft = p.opt_u64("draft")?;
    app.plan_follow(draft_map(app, p, draft)?.as_deref())?;
    let i = app.plan_draft_index(draft)?;
    if let Some(plan) = plan {
        app.plan.draft_set(i, plan, Lineage::Agent)?;
    }
    Ok(app.plan.drafts[i].json())
}

/// The package a draft call follows: `map`, else the draft's own, else the
/// open one (none).
fn draft_map(app: &App, p: &P, draft: Option<u64>) -> Result<Option<String>, RpcError> {
    Ok(match (p.opt_str("map")?, draft.and_then(|id| app.plan.draft(id))) {
        (Some(m), _) => Some(m.to_owned()),
        (None, Some(d)) => Some(d.map.clone()),
        (None, None) => None,
    })
}

/// `plan.place`'s params as the mark operation they ask for.
fn place_op(p: &P) -> Result<Op, RpcError> {
    let need = |k: &str| p.get(k).ok_or_else(|| invalid(format!("{k} is required")));
    let points = |k: &str| -> Result<Vec<[f64; 2]>, RpcError> {
        let v = need(k)?;
        v.as_array()
            .ok_or_else(|| invalid(format!("{k}: a list of points [x, y] in world units, not {v}")))?
            .iter()
            .map(|q| point(q, k))
            .collect()
    };
    let tip = || p.str("tip").map(str::to_owned);
    Ok(match p.opt_str("op")?.unwrap_or("add") {
        "add" => {
            let kind = p.str("kind")?;
            let section =
                plan_marks::kind_of(kind).ok_or_else(|| invalid(format!("kind: region, path or point, not {kind:?}")))?;
            let tip = tip()?;
            let mut op = match section {
                Section::Regions if p.get("outline").is_some() => Op::Add { section, tip, points: points("outline")?, id: None },
                Section::Regions => Op::rect(&tip, point(need("from")?, "from")?, point(need("to")?, "to")?),
                Section::Paths => Op::path(&tip, &points("points")?),
                Section::Points => Op::point(&tip, point(need("at")?, "at")?),
            };
            if let Op::Add { id, .. } = &mut op {
                *id = p.opt_str("id")?.map(str::to_owned);
            }
            op
        }
        "move" => Op::Move {
            id: p.str("id")?.to_owned(),
            handle: usize::try_from(p.u64("handle")?).map_err(|_| invalid("handle: too large"))?,
            to: point(need("to")?, "to")?,
        },
        "tip" => Op::Tip { id: p.str("id")?.to_owned(), tip: tip()? },
        "remove" => Op::Remove { id: p.str("id")?.to_owned() },
        other => return Err(invalid(format!("op: add, move, tip or remove, not {other:?}"))),
    })
}

fn place(app: &mut App, p: &P) -> Reply {
    let op = place_op(p)?;
    let draft = p.opt_u64("draft")?;
    app.plan_follow(draft_map(app, p, draft)?.as_deref())?;
    let i = app.plan_draft_index(draft)?;
    let mark = app.plan.mark(i, &op, Lineage::Agent)?;
    let mut out = app.plan.drafts[i].json();
    out["mark"] = json!(mark);
    Ok(out)
}
