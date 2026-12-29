//! `ai.*`: the shared AI layer over the agent API (`crate::ai`;
//! docs/apps/studio/agent-api/agent-api-media.md, "AI jobs"). The jobs live on the app
//! (`App::ai`), shared with the window. Failures carry the layer's error
//! name (`ai.disc_upload`, `ai.over_budget`, `ai.no_key`...) in the message
//! and in `data.error`.

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::ai::budget;
use crate::ai::provider::{Input, Kind, Media, Origin, Request};
use crate::ai::AiError;
use crate::asset_maker::references::{self, Send};

/// The `ai.*` provider.
pub struct AiApi;

const JOB_SHAPE: &str = r#"{"id":"integer","kind":"string","provider":"string","model":"string","prompt":"string","state":"queued|running|done|failed|cancelled","progress":"number","note":"string","cached":"boolean","estimate":"{usd,seconds}","cost_usd":"number","outputs":"[path]","provenance":"object|null","error":"{code,message}|null"}"#;

const METHODS: &[MethodDef] = &[
    def(
        "ai.providers",
        "Every generator: its kinds, whether it runs here or in the cloud, and whether its key is in the Keychain (a boolean, never the key). `codex` is always listed, with `state` (codex.status: installed, signed in, the account kind, the model, the fix when it cannot make a picture)",
        "{}",
        r#"{"providers":"[{id,kinds,privacy,key_service,key_present,model,state?}]"}"#,
        "null",
    ),
    def(
        "ai.generate",
        "Start a job on a provider and answer with its id at once. `inputs` are files with their origin (generated, user, disc) and media (pixels, audio, other); the API refuses protected files (ai.disc_upload). Press Make in Studio to send a selected protected picture. A cloned voice (voice_clone) stays local. A repeat of an earlier request is a cache hit that costs nothing. Over the provider's monthly cap it fails with ai.over_budget unless `confirm`. `brief` is the sha256 of a reference.brief: its text opens the prompt, the provenance records its digest and index revision, and any input of origin disc, or under <data>/reference, is refused with ai.disc_upload whatever the provider",
        r#"{"kind":"image|speech|sfx|model|upscale|remesh","provider":"string","prompt":"string","model?":"string","params?":"object","inputs?":"[{path,origin?,media?}]","seed?":"integer","parent?":"integer","voice_clone?":"boolean","brief?":"string (a reference.brief sha256)","confirm?":"boolean"}"#,
        r#"{"id":"integer","state":"string","cached":"boolean"}"#,
        r#"{"kind":"image","provider":"fake","prompt":"a round blue badge"}"#,
    ),
    def(
        "ai.estimate",
        "What a request would cost and take, and whether the cache already has it, without starting it. Runs the same policy and key checks as ai.generate",
        r#"{"kind":"image|speech|sfx|model|upscale|remesh","provider":"string","prompt":"string","model?":"string","params?":"object","inputs?":"[{path,origin?,media?}]","seed?":"integer","voice_clone?":"boolean","brief?":"string (a reference.brief sha256)"}"#,
        r#"{"usd":"number","seconds":"number","cached":"boolean"}"#,
        r#"{"kind":"image","provider":"fake","prompt":"a round blue badge"}"#,
    ),
    def(
        "ai.jobs",
        "Every job, oldest first: state, progress, cost and outputs",
        "{}",
        r#"{"jobs":"[job]"}"#,
        "null",
    ),
    def(
        "ai.job",
        "One job: state, progress, cost, output paths, provenance and the error of a failure",
        r#"{"id":"integer"}"#,
        JOB_SHAPE,
        r#"{"id":1}"#,
    ),
    def(
        "ai.cancel",
        "Stop a job. A queued job is cancelled at once, a running one when its provider next checks; its partial files are removed. `cancelling` is false for a job that had already finished",
        r#"{"id":"integer"}"#,
        r#"{"id":"integer","cancelling":"boolean","state":"string"}"#,
        r#"{"id":1}"#,
    ),
    def(
        "ai.accept",
        "Keep one output of a done job at `dest`, with its provenance beside it as <dest>.prov.json",
        r#"{"id":"integer","dest":"string","output?":"integer"}"#,
        r#"{"id":"integer","asset":"path","provenance":"path"}"#,
        r#"{"id":1,"dest":"$OUT/badge.png"}"#,
    ),
    def(
        "ai.budget",
        "Spent today and this month, and the monthly cap, per provider",
        "{}",
        r#"{"month":"string","today":"string","default_cap_usd":"number","providers":"[{id,spent_today_usd,spent_month_usd,cap_usd}]","total_month_usd":"number"}"#,
        "null",
    ),
    def(
        "ai.budget.set",
        "Set a provider's monthly cap in dollars",
        r#"{"provider":"string","cap_usd":"number"}"#,
        r#"{"provider":"string","cap_usd":"number"}"#,
        r#"{"provider":"fake","cap_usd":10}"#,
    ),
    def(
        "ai.provenance",
        "The record of how an output was made: of a job (`id`), or of an accepted asset (`asset`, read from <asset>.prov.json)",
        r#"{"id?":"integer","asset?":"string"}"#,
        r#"{"kind":"string","provider":"string","model":"string","version":"string","prompt":"string","revised_prompt":"string|null","params":"object","seed":"integer|null","inputs":"[{path,sha256,origin}]","outputs":"[string]","cost_usd":"number","seconds":"number","licence":"string|null","parent":"integer|null","created":"integer","cache_key":"string","accepted?":"object"}"#,
        r#"{"id":1}"#,
    ),
];

impl Provider for AiApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !method.starts_with("ai.") {
            return None;
        }
        // The hub keeps its files under the data root unless it was given
        // another place.
        app.ai.default_root(app.data_root().join("ai"));
        let p = P(params);
        Some(match method {
            "ai.providers" => Ok(providers(app)),
            "ai.generate" => {
                register_codex(app, &p);
                generate(app, &p)
            }
            "ai.estimate" => {
                register_codex(app, &p);
                estimate(app, &p)
            }
            "ai.jobs" => Ok(json!({"jobs": app.ai.jobs().iter().map(|j| j.to_json()).collect::<Vec<_>>()})),
            "ai.job" => id(&p).and_then(|id| app.ai.job(id).map(|j| j.to_json()).map_err(fail)),
            "ai.cancel" => cancel(app, &p),
            "ai.accept" => accept(app, &p),
            "ai.budget" => Ok(budget_json(app)),
            "ai.budget.set" => budget_set(app, &p),
            "ai.provenance" => provenance(app, &p),
            _ => return None,
        })
    }
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

/// The layer's error as an RPC error: its name leads the message and is
/// in `data.error`.
pub(super) fn fail(e: AiError) -> RpcError {
    let c = match e {
        AiError::NoProvider(_)
        | AiError::Unsupported(_)
        | AiError::BadRequest(_)
        | AiError::NotFound(_) => code::INVALID_PARAMS,
        AiError::Failed(_) | AiError::Quota(_) => code::FAILED,
        AiError::DiscUpload(_)
        | AiError::OverBudget(_)
        | AiError::Unauthenticated(_)
        | AiError::Cancelled => code::REFUSED,
    };
    let mut r = err(c, e.to_string());
    r.data = Some(json!({"error": e.code()}));
    r
}

fn id(p: &P) -> Result<u64, RpcError> {
    p.opt_u64("id")?.ok_or_else(|| bad("id is required"))
}

fn flag(p: &P, k: &str) -> bool {
    p.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// The Codex provider joins the hub the first time a request names it, so
/// a Studio that never uses Codex has no `codex` in its budget rows.
fn register_codex(app: &mut App, p: &P) {
    if p.opt_str("provider").ok().flatten() == Some("codex") && app.ai.provider("codex").is_err() {
        app.codex_settings();
        app.ai.add_provider(std::sync::Arc::new(crate::codex_link::CodexProvider {
            link: std::sync::Arc::clone(&app.codex),
        }));
    }
}

/// The `codex` row: Codex is listed whether or not it has been used, with
/// the link's state (never the credentials).
fn codex_row(app: &mut App) -> Value {
    app.codex_settings();
    let st = app.codex.status(Some(crate::codex_link::STALE));
    let state = app.codex_json(&st);
    let model = state["model"]["chosen"].as_str().unwrap_or("codex default").to_owned();
    json!({
        "id": "codex",
        "kinds": ["image"],
        "privacy": "cloud",
        "key_service": null,
        "key_present": false,
        "model": model,
        "state": state,
    })
}

fn providers(app: &mut App) -> Value {
    let keys = app.ai.keys();
    let mut gens: Vec<Value> = app
        .ai
        .providers()
        .iter()
        .map(|p| {
            json!({
                "id": p.id(),
                "kinds": p.kinds().iter().map(|k| k.name()).collect::<Vec<_>>(),
                "privacy": p.privacy().name(),
                "key_service": p.key_service(),
                "key_present": p.key_service().is_some_and(|s| keys.present(s)),
                "model": p.default_model(),
            })
        })
        .collect();
    // The hub holds Codex once it was asked for; its row is the link's
    // either way.
    let row = codex_row(app);
    match gens.iter_mut().find(|g| g["id"] == "codex") {
        Some(g) => *g = row,
        None => gens.push(row),
    }
    json!({"providers": gens})
}

fn inputs(p: &P) -> Result<Vec<Input>, RpcError> {
    let Some(v) = p.get("inputs") else {
        return Ok(Vec::new());
    };
    let list = v.as_array().ok_or_else(|| bad("inputs: expected an array"))?;
    list.iter()
        .map(|i| {
            let path = i["path"]
                .as_str()
                .ok_or_else(|| bad("inputs: each needs a path"))?;
            let origin = match i["origin"].as_str() {
                None => Origin::User,
                Some(s) => Origin::parse(s)
                    .ok_or_else(|| bad(format!("origin {s}: generated, user or disc")))?,
            };
            let media = match i["media"].as_str() {
                None => Media::Pixels,
                Some(s) => Media::parse(s)
                    .ok_or_else(|| bad(format!("media {s}: pixels, audio or other")))?,
            };
            Ok(Input {
                path: PathBuf::from(path),
                origin,
                media,
            })
        })
        .collect()
}

fn request(app: &App, p: &P) -> Result<Request, RpcError> {
    let kind = p.str("kind")?;
    let kind = Kind::parse(kind).ok_or_else(|| {
        bad(format!("kind {kind}: image, speech, sfx, model, upscale or remesh"))
    })?;
    // A brief opens the prompt (docs/apps/studio/visual-bible.md, "For AI
    // asset tools"): its text, then the request, and nothing else of a card.
    let brief = match p.opt_str("brief")? {
        None => None,
        Some(sha) => Some(super::reference::find_brief(app, sha)?),
    };
    let prompt = match &brief {
        Some(b) if !b.text.is_empty() => format!("{}

{}", b.text, p.str("prompt")?),
        _ => p.str("prompt")?.to_owned(),
    };
    let mut req = Request::new(kind, p.str("provider")?, &prompt);
    req.model = p.opt_str("model")?.map(str::to_owned);
    if let Some(params) = p.get("params") {
        if !params.is_object() {
            return Err(bad("params: expected an object"));
        }
        req.params = params.clone();
    }
    req.inputs = inputs(p)?;
    req.seed = p.opt_u64("seed")?;
    req.parent = p.opt_u64("parent")?;
    req.voice_clone = flag(p, "voice_clone");
    for input in &mut req.inputs {
        let path = input.path.canonicalize().unwrap_or_else(|_| input.path.clone());
        let media = if input.media == Media::Pixels { references::Media::Picture } else { references::Media::Other };
        let origin = if input.origin == Origin::Disc { references::Origin::Disc } else { app.picture_file_origin(&path) };
        references::access(origin, &[], media, Send::Api)
            .map_err(|why| fail(AiError::DiscUpload(format!("{}: {why}", path.display()))))?;
        input.path = path;
    }
    req.brief = brief.map(|b| b.stamp());
    Ok(req)
}

fn generate(app: &mut App, p: &P) -> Reply {
    let req = request(app, p)?;
    let id = app.ai.submit(req, flag(p, "confirm")).map_err(fail)?;
    let job = app.ai.job(id).map_err(fail)?;
    Ok(json!({"id": id, "state": job.state.name(), "cached": job.cached}))
}

fn estimate(app: &mut App, p: &P) -> Reply {
    let (cost, cached) = app.ai.estimate(&request(app, p)?).map_err(fail)?;
    Ok(json!({"usd": cost.usd, "seconds": cost.seconds, "cached": cached}))
}

fn cancel(app: &mut App, p: &P) -> Reply {
    let id = id(p)?;
    let cancelling = app.ai.cancel(id).map_err(fail)?;
    let state = app.ai.job(id).map_err(fail)?.state;
    Ok(json!({"id": id, "cancelling": cancelling, "state": state.name()}))
}

fn accept(app: &mut App, p: &P) -> Reply {
    let id = id(p)?;
    let dest = PathBuf::from(p.str("dest")?);
    let output = p.opt_usize("output")?.unwrap_or(0);
    let (asset, prov) = app.ai.accept(id, output, &dest).map_err(fail)?;
    Ok(json!({
        "id": id,
        "asset": asset.display().to_string(),
        "provenance": prov.display().to_string(),
    }))
}

fn budget_json(app: &App) -> Value {
    let root = app.ai.root();
    let today = budget::today();
    let month = &today[..7];
    let mut ids: Vec<String> = app.ai.providers().iter().map(|p| p.id().to_owned()).collect();
    for j in app.ai.jobs() {
        if !ids.contains(&j.provider) {
            ids.push(j.provider);
        }
    }
    for k in budget::caps(&root).into_keys() {
        if !ids.contains(&k) {
            ids.push(k);
        }
    }
    ids.sort();
    let rows: Vec<Value> = ids
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "spent_today_usd": budget::spent(&root, Some(id), &today),
                "spent_month_usd": budget::spent(&root, Some(id), month),
                "cap_usd": budget::cap(&root, id),
            })
        })
        .collect();
    json!({
        "month": month,
        "today": today,
        "default_cap_usd": budget::DEFAULT_CAP_USD,
        "providers": rows,
        "total_month_usd": budget::spent(&root, None, month),
    })
}

fn budget_set(app: &mut App, p: &P) -> Reply {
    let provider = p.str("provider")?;
    let cap = p
        .get("cap_usd")
        .and_then(Value::as_f64)
        .filter(|c| c.is_finite() && *c >= 0.0)
        .ok_or_else(|| bad("cap_usd: expected a number of dollars, 0 or more"))?;
    budget::set_cap(&app.ai.root(), provider, cap).map_err(fail)?;
    Ok(json!({"provider": provider, "cap_usd": cap}))
}

fn provenance(app: &App, p: &P) -> Reply {
    match (p.opt_u64("id")?, p.opt_str("asset")?) {
        (Some(id), None) => {
            let job = app.ai.job(id).map_err(fail)?;
            job.provenance
                .ok_or_else(|| fail(AiError::NotFound(format!("job {id} has no provenance (it is {})", job.state.name()))))
        }
        (None, Some(asset)) => crate::ai::provenance::read_beside(std::path::Path::new(asset)).map_err(fail),
        _ => Err(bad("give id or asset, not both or neither")),
    }
}
