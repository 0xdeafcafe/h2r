//! `review.*`: History's list over the agent API
//! ([`super::Provider`], registered in [`super::seams`];
//! docs/apps/studio/agent-api/agent-api.md, "Reviews").
//!
//! An agent leaves its work with `review.add` (or `image.generate`'s
//! `review`, `api/image_gen.rs`) and reads the owner's verdict with
//! `review.wait`. `review.resolve` gives a verdict as the panel's
//! buttons do: both run [`App::review_resolve`] (`app::review`).
//!
//! A `plan_read`, `concept_set`, `look_proposal`, `device_key` or
//! `change_set` item is the owner's alone: `review.resolve` refuses it,
//! and only the panel's buttons give its verdict (docs/apps/studio/concepts.md,
//! "Ownership and Accept").
//!
//! `review.wait` is the one call the socket does not answer in turn: an
//! unresolved wait is parked ([`Parked`]) and answered between frames,
//! when the verdict is given or its time is up ([`super::Api::pump`]), so
//! the window stays live for the owner to give it. [`super::Api::call`]
//! itself never waits: it answers what the list holds now.

use std::time::{Duration, Instant};

use agent_proto::{Response, RpcError};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::server::Incoming;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::review::{Kind, State, Target};

/// The `review.*` provider. The list lives on the app (`App::reviews`),
/// shared with the panel.
#[derive(Default)]
pub struct ReviewApi;

/// The longest `review.wait` parks for: a longer wait calls again.
pub const MAX_WAIT_MS: u64 = 600_000;

const ITEM_SHAPE: &str = r#"{"id":"integer","kind":"image|screen|tag|reference|plan_read|concept_set|look_proposal|device_key|change_set","title":"string","note":"string","target":"{bitmap,image} | {screen,state} | {retail,sample?} | {tag} | {card} | {map,draft,digest} | {concept_set} | {look_proposal} | {device_key,path,fingerprint} | {change_set} | null","state":"pending|accepted|changes_asked|discarded","comment":"string|null","image_job":"integer|null","candidate":"path|null","prompt":"string|null","created_unix":"integer","seq":"integer","map":"string|null","image_state?":"running|done|failed|kept|gone","image_why?":"string","opened?":"boolean"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::REVIEW_ADD,
        "Leave a piece of work for the owner's verdict in History: a picture for a bitmap slot (kind image), a screen (kind screen) or a tag (kind tag), a read of a sketch (kind plan_read), a reference card of the art bible that is `proposed` (kind reference, target {card}), a concept set (kind concept_set) or a look proposal (kind look_proposal, target {look_proposal}: look.generate's id), with a title and a note saying what was done and what to look at. `image_job` (an image.generate job) is the candidate the panel shows beside the slot's picture now; its slot is the target when `target` is null. The item is pending until review.resolve or the panel's buttons; the list saves with the project. A device_key item (an export or an import of the Android debug key) is not added here: device.signing checks the file and puts it up",
        r#"{"kind":"image|screen|tag|reference|plan_read|concept_set|look_proposal","title":"string","note":"string","target":"{bitmap,image?} | {screen,state?} | {retail,sample?} | {tag} | {card} | {draft,digest?} | {concept_set} | {look_proposal} | null","image_job?":"integer"}"#,
        r#"{"id":"integer","item":"review item (review.get)"}"#,
        r#"{"kind":"screen","title":"Lobby rows on the grid","note":"The rows sit on the 8 px grid now: check the spacing","target":{"screen":"$SCREEN"}}"#,
    ),
    def(
        m::REVIEW_LIST,
        "The review items, oldest first: every one, or those in `state`. `counts` is every state's; `seq` is how many verdicts have been given (review.wait's `after`); `file` is where the list saves (review.json in the edit target's package, else under <data>/workspace/)",
        r#"{"state?":"pending|accepted|changes_asked|discarded"}"#,
        r#"{"items":"[review item (review.get)]","counts":"{pending,accepted,changes_asked,discarded}","seq":"integer","file":"string"}"#,
        r#"{"state":"pending"}"#,
    ),
    def(
        m::REVIEW_GET,
        "One review item with its target, state and comment. For a picture this includes the candidate, job, fitted PNG and prompt. `open` opens the target and selects the item in History. When opening, set `details` to true for the full proposal or false for a comparison where available. Neither gives a verdict.",
        r#"{"id":"integer","open?":"boolean","details?":"boolean"}"#,
        ITEM_SHAPE,
        r#"{"id":1}"#,
    ),
    def(
        m::REVIEW_RESOLVE,
        "Give an item its verdict, as the panel's Accept, Comment and Discard do. REFUSED for a plan_read, concept_set, look_proposal, device_key or change_set item: its verdict is the owner's, in the window. accepted writes a picture's candidate into its slot and keeps it (image.accept: one Textures undo step, saved with the map); discarded drops the candidate (image.discard); changes_asked needs `comment` and leaves the item open for a new candidate. A screen's or a tag's verdict is the record the agent reads. A card's verdict moves its state in its file: accepted to approved (the owner's verdict only: an agent's call is REFUSED), changes_asked to measured, discarded to retired. An accepted or discarded item takes no other verdict",
        r#"{"id":"integer","verdict":"accepted|changes_asked|discarded","comment?":"string"}"#,
        r#"{"id":"integer","state":"string","seq":"integer","line":"string","item":"review item (review.get)"}"#,
        r#"{"id":1,"verdict":"changes_asked","comment":"Tighter spacing between the rows"}"#,
    ),
    def(
        m::REVIEW_WAIT,
        "Wait for the owner's verdict: item `id`'s, or with `any` the next one given after verdict number `after` (default: after this call). Answers when there is one or `timeout_ms` (at most 600000) has passed; `resolved` says which. The window stays live while it waits; the wait holds its connection, so other calls go on another",
        r#"{"id?":"integer","any?":"boolean","after?":"integer","timeout_ms":"integer"}"#,
        r#"{"resolved":"boolean","item":"review item (review.get) | null","seq":"integer","waited_ms":"integer"}"#,
        r#"{"id":1,"timeout_ms":0}"#,
    ),
];

impl Provider for ReviewApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::REVIEW_ADD => add(app, &p),
            m::REVIEW_LIST => list(app, &p),
            m::REVIEW_GET => get(app, &p),
            m::REVIEW_RESOLVE => resolve(app, &p),
            m::REVIEW_WAIT => ask(app, &p).map(|ask| ask.answer(app, Duration::ZERO)),
            _ => return None,
        })
    }
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

/// An app-side refusal: a missing map or tag is NO_DOCUMENT, an unknown
/// item or job and a bad title or target INVALID_PARAMS, a file that does
/// not write FAILED, the rest REFUSED.
pub(super) fn refused(e: String) -> RpcError {
    if e.starts_with("no map") || e.starts_with("no scenario") || e.ends_with("in the open scenario") || e.contains("has no bitmaps") {
        err(code::NO_DOCUMENT, e)
    } else if e.starts_with("no review")
        || e.starts_with("no image")
        || e.starts_with("title")
        || e.starts_with("target")
        || e.starts_with("image_job")
        || e.starts_with("a verdict")
        || e.starts_with("changes_asked needs")
        || e.contains(" item's target is ")
        || e.contains("not a bitmap")
        || e.contains("no bitmap")
    {
        bad(e)
    } else if e.contains("os error") {
        err(code::FAILED, e)
    } else {
        err(code::REFUSED, e)
    }
}

fn state_param(p: &P, key: &str) -> Result<Option<State>, RpcError> {
    p.opt_str(key)?
        .map(|s| {
            State::parse(s).ok_or_else(|| {
                bad(format!(
                    "{key}: pending, accepted, changes_asked or discarded (not {s:?})"
                ))
            })
        })
        .transpose()
}

fn item(app: &App, id: u64) -> Reply {
    app.reviews
        .get(id)
        .map(|i| app.review_json(i))
        .ok_or_else(|| bad(format!("no review {id} (review.list has them)")))
}

fn add(app: &mut App, p: &P) -> Reply {
    let kind = p.str("kind")?;
    let kind = Kind::parse(kind)
        .ok_or_else(|| bad(format!("kind: image, screen, tag, reference, plan_read, concept_set or look_proposal (not {kind:?})")))?;
    let title = p.str("title")?;
    let note = p.str("note")?;
    let target = match kind {
        Kind::PlanRead => Some(app.plan_read_target(p.get("target")).map_err(bad)?),
        // device.signing checks the key's file and puts the item up itself.
        Kind::DeviceKey => {
            return Err(bad(
                "kind: a device_key item is put up by device.signing (op export or import)",
            ));
        }
        Kind::ChangeSet => {
            return Err(bad("kind: a change_set item is put up by the history tool (do offer), from a copy"));
        }
        Kind::Image | Kind::Screen | Kind::Tag | Kind::Reference | Kind::ConceptSet | Kind::LookProposal => p
            .get("target")
            .map(|t| Target::from_json(t, true))
            .transpose()
            .map_err(bad)?,
    };
    let id = app
        .review_add(kind, title, note, target, p.opt_u64("image_job")?)
        .map_err(refused)?;
    Ok(json!({"id": id, "item": item(app, id)?}))
}

fn list(app: &mut App, p: &P) -> Reply {
    let state = state_param(p, "state")?;
    app.sync_reviews();
    let items: Vec<Value> = app
        .reviews
        .items()
        .iter()
        .filter(|i| state.is_none_or(|s| i.state == s))
        .map(|i| app.review_json(i))
        .collect();
    Ok(json!({
        "items": items,
        "counts": app.reviews.counts(),
        "seq": app.reviews.seq(),
        "file": app.reviews.file().map(|f| f.display().to_string()),
    }))
}

fn get(app: &mut App, p: &P) -> Reply {
    let id = p.u64("id")?;
    let open = p.bool("open")?;
    let details = p.has("details").then(|| p.bool("details")).transpose()?;
    if details.is_some() && !open {
        return Err(bad("Use details with open set to true"));
    }
    app.sync_reviews();
    let mut v = item(app, id)?;
    if open {
        app.review_open(id).map_err(refused)?;
        if details.is_some() {
            app.past.page.review_details = details;
        }
        v["opened"] = json!(true);
    }
    Ok(v)
}

fn resolve(app: &mut App, p: &P) -> Reply {
    let id = p.u64("id")?;
    let verdict = state_param(p, "verdict")?.ok_or_else(|| bad("verdict is required"))?;
    app.sync_reviews();
    if let Some(i) = app.reviews.get(id)
        && i.kind.owner_only()
    {
        return Err(err(
            code::REFUSED,
            format!(
                "review {id} is a {}: only the owner gives its verdict, in History; review.wait reads it",
                i.kind.name()
            ),
        ));
    }
    let line = app
        .review_resolve_by(id, verdict, p.opt_str("comment")?, false)
        .map_err(refused)?;
    Ok(json!({
        "id": id,
        "state": verdict.name(),
        "seq": app.reviews.seq(),
        "line": line,
        "item": item(app, id)?,
    }))
}

/// What a `review.wait` waits for.
pub(super) struct Ask {
    /// The item, or none for any.
    id: Option<u64>,
    /// With any: the verdict number the one waited for comes after.
    after: u64,
    timeout: Duration,
}

/// A `review.wait`'s params, checked against the list.
pub(super) fn ask(app: &mut App, p: &P) -> Result<Ask, RpcError> {
    let id = p.opt_u64("id")?;
    let any = p.bool("any")?;
    let after = p.opt_u64("after")?;
    let timeout = Duration::from_millis(p.u64("timeout_ms")?.min(MAX_WAIT_MS));
    if id.is_some() == any {
        return Err(bad("give id, or any: true"));
    }
    if id.is_some() && after.is_some() {
        return Err(bad("after goes with any: an item's verdict is its state"));
    }
    app.sync_reviews();
    if let Some(id) = id {
        item(app, id)?;
    }
    Ok(Ask {
        id,
        after: after.unwrap_or(app.reviews.seq()),
        timeout,
    })
}

impl Ask {
    /// The call's answer now, `waited` in.
    fn answer(&self, app: &App, waited: Duration) -> Value {
        let item = app.reviews.verdict(self.id, self.after);
        json!({
            "resolved": item.is_some(),
            "item": item.map(|i| app.review_json(i)),
            "seq": app.reviews.seq(),
            "waited_ms": waited.as_millis() as u64,
        })
    }
}

/// A `review.wait` from the socket that had no verdict when it came: kept
/// until one is given or its time is up.
pub(super) struct Parked {
    incoming: Incoming,
    ask: Ask,
    since: Instant,
}

impl Parked {
    /// Parks `incoming` (a `review.wait` request with an id) when it has
    /// to wait; else gives it back with its answer: a verdict already
    /// given, a `timeout_ms` of 0, or params that do not check.
    // The Err hands back the whole request with its reply; boxing it would only add a hop on a cold path.
    #[allow(clippy::result_large_err)]
    pub(super) fn take(app: &mut App, incoming: Incoming) -> Result<Parked, (Incoming, Reply)> {
        let params = match &incoming.request.params {
            Value::Null => json!({}),
            other => other.clone(),
        };
        let ask = match ask(app, &P(&params)) {
            Ok(ask) => ask,
            Err(e) => return Err((incoming, Err(e))),
        };
        let now = ask.answer(app, Duration::ZERO);
        if now["resolved"] == true || ask.timeout.is_zero() {
            return Err((incoming, Ok(now)));
        }
        Ok(Parked {
            incoming,
            ask,
            since: Instant::now(),
        })
    }

    /// Answers the request when its verdict is in or its time is up.
    /// False while it still waits.
    pub(super) fn settle(&self, app: &App) -> bool {
        let waited = self.since.elapsed();
        let answer = self.ask.answer(app, waited);
        if answer["resolved"] != true && waited < self.ask.timeout {
            return false;
        }
        if let Some(id) = self.incoming.request.id.clone() {
            self.incoming.answer(Some(Response::ok(id, answer)));
        }
        true
    }
}
