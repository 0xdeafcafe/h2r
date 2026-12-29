//! `concept.estimate`, `.generate`, `.result` and `.cancel`
//! (docs/apps/studio/concepts.md, "Flow 2", "The board" and "Proposed API
//! and review targets"; docs/apps/studio/agent-api/agent-api-media.md,
//! "Concepts"): the board's pinned views of the block-out (a top view and
//! eye views), their clay and ID passes, paintings of each clay, and their
//! state. The socket starts and reads; it never chooses or
//! accepts. Key, Pick, Keep and Accept are the owner's, in the window
//! (`app::concepts::ConceptAction`, History's board on a
//! `concept_set` item).

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::concepts::{Ask, Camera, ViewAsk};
use crate::concepts::passes::{self, Eye};
use crate::concepts::{self as c, Briefing, Steering};

/// The `concept.*` provider; the sets live on the app (`App::concepts`).
pub struct ConceptApi;

const RESULT_SHAPE: &str = r#"{"set":"string","map":"string","state":"running|ready|partial|failed|cancelled|accepted","from":"session|package","source":"codex|openai","generator":"string","accounting":"chatgpt_allowance|openai_api","brief":"{sha256,index_revision,cards}|null","unbriefed":"boolean","views":"[{name,camera,renderer,clay?,id?,legend?,passes?}]","candidates":"integer","key":"string|null (a cell, view/sample)","picks":"{view: cell}","chosen?":"boolean (package: chosen.yaml names this set)","cells":"[{view,sample,cell,state:queued|running|ready|failed|cancelled,reason?,error?,hit,sent,kept,key,pick,painting?,sha256?,size?,adherence?:{version,registered,why,score,source_matched,painting_matched}}]","receipt?":"object|null"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::CONCEPT_ESTIMATE,
        "Freeze a concept board over the package's block-out: for each view, draws the clay pass (the visible structure in neutral role greys, plain background) and the ID pass (each pixel's brush and role, with a legend), stages them in the cache, and answers the estimate's digest with each view's passes, prompt and cells, the images (views x candidates), cache hits and calls, and the accounting (codex, the default: the ChatGPT allowance, no USD). `views` names up to 6 views, each `{name, top: true}` (orthographic, straight down, fitted to the block-out's bounds), `{name, overview: true}` (a three-quarter eye view fitted to the bounds), `{name, world: true}` (the World's camera) or `{name, eye, look | forward, fov?}`, with `width?` and `height?`; `view` is one eye view named eye; with neither the board is top, overview and world. `candidates` is paintings per view (default 3). A view's clay pass is the only image its paintings are sent. `brief` (a reference.brief sha256) must hold approved cards only and be cut from the cards' index as it is now; without a brief the request is refused unless `unbriefed` is true. More than 9 images needs `confirm` (REFUSED with error concept.confirm); at most 24. `source` openai is the paid run, only when asked for by name (nothing falls back to it from codex): it needs `quality` (low, medium, high), is REFUSED with error concept.unpriced for a model or quality the price table lacks, and quotes `usd` (an estimate: per-image price plus the clay input, for each call not already cached) with a `price` block (the prices and their date). Nothing is sent and nothing is written to the package",
        r#"{"map?":"string (a package; default the open one)","views?":"[{name, top:true | overview:true | world:true | eye:[x,y,z], look:[x,y,z] | forward:[x,y,z], fov?, width?, height?}] (1 to 6; default top, overview, world)","view?":"{eye, look | forward, fov?, width?, height?} (one eye view named eye; not with views)","candidates?":"integer (paintings per view, default 3; views x candidates 1 to 24)","source?":"codex|openai","brief?":"string (a reference.brief sha256)","unbriefed?":"boolean","steering?":"{biome?, mood?, time?}","quality?":"low|medium|high (required for openai, refused for codex)","confirm?":"boolean"}"#,
        r#"{"estimate":"string","map":"string","revision":"string","views":"[{name,camera:{projection:perspective|ortho,...},renderer,passes:{clay,id,legend,mask: {path,sha256}},prompt,size:[w,h],cells:[view/sample]}]","source":"codex|openai","generator":"string","accounting":"chatgpt_allowance|openai_api","usd":"null (codex) | number (openai quote)","price?":"{estimate,model,quality,per_image_usd,input_usd_per_call,prices_dated,quote_usd} (openai)","images":"integer","candidates":"integer","hits":"integer","calls":"integer","brief":"object|null","unbriefed":"boolean","steering":"object","samples":"[string] (each view's)"}"#,
        r#"{"views":[{"name":"top","top":true},{"name":"front","eye":[0,-12,3],"look":[0,0,1]}],"unbriefed":true,"steering":{"mood":"overcast dusk"}}"#,
    ),
    def(
        m::CONCEPT_GENERATE,
        "Start the set an estimate froze, under the caller's `request_id` (1 to 40 of A-Z a-z 0-9 _ -): answers the set's id at once; concept.result has the cells. REFUSED when the block-out changed since the estimate or a staged pass is missing or changed (estimate again). For `openai`, a request ID one of whose calls went out before a restart and left no painting is REFUSED with error concept.sent_before: that call may have been paid for, so go on under a new request_id. Each cell has its own sample id; a sample painted before for the same source, prompt, inputs, size, brief and sample is reused without a call. A quota, sign-in or missing-generator answer stops the cells after it and keeps those done. The same request_id again answers the same set (`resumed`); with another estimate it is REFUSED",
        r#"{"estimate":"string","request_id":"string"}"#,
        r#"{"set":"string","state":"string","cells":"integer","resumed":"boolean"}"#,
        r#"{"estimate":"$ESTIMATE","request_id":"quarry-1"}"#,
    ),
    def(
        m::CONCEPT_RESULT,
        "A set: its state, and each cell's state with why it failed or was not sent, its painting in the cache, its digest and its adherence to the clay (registered or not, the matched contour fractions and their harmonic mean; a score is evidence, not a gate). The owner's picks (`kept`, `key`) and Accept's `receipt`. A set not of this session is read back from the package (`map`) when it was accepted there: `from` package, each file's digest `verified`",
        r#"{"set":"string","map?":"string (a package; for a set read back from it)"}"#,
        RESULT_SHAPE,
        r#"{"set":"$SET"}"#,
    ),
    def(
        m::CONCEPT_CANCEL,
        "Cancel a set's cells not yet sent. A cell already sent finishes and is kept: `sent` lists them (as view/sample)",
        r#"{"set":"string"}"#,
        r#"{"set":"string","cancelled":"[string]","sent":"[string]","state":"string"}"#,
        r#"{"set":"$SET"}"#,
    ),
];

impl Provider for ConceptApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::CONCEPT_ESTIMATE => estimate(app, &p),
            m::CONCEPT_GENERATE => p
                .str("estimate")
                .and_then(|e| Ok((e.to_owned(), p.str("request_id")?.to_owned())))
                .and_then(|(e, r)| app.concept_generate(&e, &r)),
            m::CONCEPT_RESULT => p
                .str("set")
                .and_then(|s| Ok((s.to_owned(), p.opt_str("map")?.map(str::to_owned))))
                .and_then(|(s, map)| app.concept_result(&s, map.as_deref())),
            m::CONCEPT_CANCEL => p.str("set").map(str::to_owned).and_then(|s| app.concept_cancel(&s)),
            _ => return None,
        })
    }
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

/// The raster of a view, `width?` and `height?`.
fn raster(q: &P) -> Result<Option<(u32, u32)>, RpcError> {
    let w = q.opt_u64("width")?;
    let h = q.opt_u64("height")?;
    if w.is_none() && h.is_none() {
        return Ok(None);
    }
    let w = w.unwrap_or(u64::from(passes::WIDTH)).min(u64::from(u32::MAX)) as u32;
    let h = h.unwrap_or(u64::from(passes::HEIGHT)).min(u64::from(u32::MAX)) as u32;
    Ok(Some((w, h)))
}

/// One of `views`: a name and where its camera comes from.
fn view_ask(v: &Value) -> Result<ViewAsk, RpcError> {
    if !v.is_object() {
        return Err(bad("views: each is an object with a name"));
    }
    let q = P(v);
    let name = q.str("name")?.to_owned();
    let kinds = [q.bool("top")?, q.bool("overview")?, q.bool("world")?, q.has("eye")];
    if kinds.iter().filter(|k| **k).count() != 1 {
        return Err(bad(format!("view {name}: give one of top: true, overview: true, world: true or eye")));
    }
    let size = raster(&q)?;
    let camera = if kinds[0] {
        Camera::Top
    } else if kinds[1] {
        Camera::Overview
    } else if kinds[2] {
        Camera::World
    } else {
        Camera::Pinned(view(v).map_err(|e| bad(format!("view {name}: {}", e.message)))?)
    };
    Ok(ViewAsk { name, camera, size })
}

/// `view`: an eye and where it looks (a point, or a direction).
fn view(v: &Value) -> Result<Eye, RpcError> {
    let q = P(v);
    let eye = q.vec3("eye")?;
    let forward = match (q.opt_vec3("look")?, q.opt_vec3("forward")?) {
        (Some(at), None) => [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]],
        (None, Some(f)) => f,
        _ => return Err(bad("view: give look (a point) or forward (a direction), one of them")),
    };
    let fov = q.opt_f32("fov")?.unwrap_or(60.0);
    let width = q.opt_u64("width")?.unwrap_or(u64::from(passes::WIDTH)) as u32;
    let height = q.opt_u64("height")?.unwrap_or(u64::from(passes::HEIGHT)) as u32;
    Eye::new(eye, forward, fov, width, height).map_err(bad)
}

fn steering(v: Option<&Value>) -> Result<Steering, RpcError> {
    let Some(v) = v else { return Ok(Steering::default()) };
    let obj = v.as_object().ok_or_else(|| bad("steering is {biome?, mood?, time?}"))?;
    if let Some(k) = obj.keys().find(|k| !["biome", "mood", "time"].contains(&k.as_str())) {
        return Err(bad(format!("steering: unknown field {k} (it takes biome, mood, time)")));
    }
    let q = P(v);
    let text = |k: &str| q.opt_str(k).map(|s| s.unwrap_or_default().to_owned());
    Ok(Steering { biome: text("biome")?, mood: text("mood")?, time: text("time")? })
}

fn estimate(app: &mut App, p: &P) -> Reply {
    let unbriefed = p.bool("unbriefed")?;
    let briefing = match p.opt_str("brief")? {
        Some(_) if unbriefed => return Err(bad("give brief or unbriefed true, not both")),
        Some(sha) => {
            let brief = super::reference::find_brief(app, sha)?;
            let current = super::reference::index_revision();
            c::check_brief(&brief, current.as_deref()).map_err(|e| err(code::REFUSED, e))?;
            Briefing::of(&brief)
        }
        None if unbriefed => Briefing::Unbriefed,
        None => {
            let mut e = err(
                code::REFUSED,
                "a concept set needs an approved brief (reference.brief) or the owner's unbriefed: true",
            );
            e.data = Some(json!({"error": "concept.unbriefed"}));
            return Err(e);
        }
    };
    let views = match (p.get("views"), p.get("view")) {
        (Some(_), Some(_)) => return Err(bad("give views or view, not both")),
        (Some(vs), None) => {
            let vs = vs.as_array().ok_or_else(|| bad("views is a list of views"))?;
            if vs.is_empty() {
                return Err(bad("views: name at least one, or leave it out for the default board"));
            }
            vs.iter().map(view_ask).collect::<Result<Vec<_>, _>>()?
        }
        (None, Some(v)) => vec![ViewAsk { name: c::VIEW.to_owned(), camera: Camera::Pinned(view(v)?), size: None }],
        (None, None) => Vec::new(),
    };
    let ask = Ask {
        map: p.opt_str("map")?.map(str::to_owned),
        views,
        candidates: p.opt_usize("candidates")?.unwrap_or(c::CANDIDATES),
        source: p.opt_str("source")?.unwrap_or("codex").to_owned(),
        briefing,
        steering: steering(p.get("steering"))?,
        confirm: p.bool("confirm")?,
        quality: p.opt_str("quality")?.map(str::to_owned),
    };
    app.concept_estimate(ask)
}
