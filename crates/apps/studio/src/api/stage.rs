//! `stage.*` (docs/editor/content-stage.md, "The agent flow";
//! docs/editor/agent-api-workspace.md, "The content stage"): the content
//! stage on Studio's own game, registered in [`super::seams`].
//!
//! `stage.open` builds the stage project (`project.build`, kit `StageKit`),
//! starts the own game on it when there is none (a request the window or
//! `h2-editor --serve` takes once a frame, as `game.start` is), then loads
//! the map and waits for gameplay over the own game's socket
//! (`play::stage::open`). The game takes a while to boot, so a call that
//! had to start it answers `starting`: call again once `stage.status` says
//! the game is running. `stage.shoot` shoots a bay from each of the
//! layout's cameras in both lightings (`play::stage::shoot`).

use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use agent_proto::Endpoint;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::subject::STAGE_MAP;
use crate::play::pair::Request;
use crate::play::stage::{self, Plan, Preflight};

/// The content stage provider.
#[derive(Default)]
pub struct Stage;

const METHODS: [MethodDef; 3] = [
    def(
        m::STAGE_STATUS,
        "The content stage: whether its package is built (and its key), the own game (none, starting or running, its socket), whether the stage is the map the own game has loaded, and what refuses it on this machine (a data root in a Git checkout, no disc, no h2 image). Reads the game only when it is running",
        "{}",
        r#"{"built":"boolean","package":"{state:absent|ready,key,dir}","game":"{state:none|starting|running,socket}","loaded":"boolean|null","map":"string|null","refusal":"{name:git-data-root|no-disc|no-image,why}|null","disc":"path|null","image":"path|null"}"#,
        "null",
    ),
    def(
        m::STAGE_OPEN,
        "Build the stage project (kept when its key has not changed), start Studio's own game on it when there is none, load the map and wait for gameplay. With no game running it starts one and answers opened false, starting true: call again once stage.status says the game is running. REFUSED with the data root in a Git checkout, with no disc, and with no h2 image (named in stage.status's refusal)",
        r#"{"bay?":"string"}"#,
        r#"{"opened":"boolean","starting":"boolean","map_id":"string","unchanged":"boolean","map?":"string","activation?":"integer","bay?":"string","subject?":"{pad:[x,y,z],yaw}","took_ms":"integer","next?":"string"}"#,
        r#"{"bay":"flat"}"#,
    ),
    def(
        m::STAGE_SHOOT,
        "Run the own game to map tick 90, pause, and from each camera of the bay (every one, or the named shots) capture that tick in retail and in e3 lighting; PNGs are copied to out (default <cache>/studio/stage/runs/<run>/) as <bay>-<shot>-<lighting>.png, and the game is resumed. REFUSED when the own game is not running on the stage (stage.open), and when out is inside a Git checkout",
        r#"{"shots?":"[string]","bay?":"string","out?":"string"}"#,
        r#"{"bay":"string","tick":"integer","dir":"path","shots":"[{name,lighting,path,size,tick,camera:{eye,yaw,pitch,fov}}]"}"#,
        r#"{"shots":["ground"],"out":"$OUT/stage"}"#,
    ),
];

impl Provider for Stage {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::STAGE_STATUS => Ok(status(app)),
            m::STAGE_OPEN => open(app, &p),
            m::STAGE_SHOOT => shoot(app, &p),
            _ => return None,
        })
    }
}

/// The own game's state and socket, as `game.status` gives them.
fn own(app: &App) -> (&'static str, Option<String>) {
    match app.pairing.link.as_deref().and_then(|l| l.own.as_ref()) {
        None => ("none", None),
        Some(o) => (if o.running { "running" } else { "starting" }, Some(o.socket.clone())),
    }
}

/// The socket of the own game when it is running.
fn running(app: &App) -> Option<Endpoint> {
    match own(app) {
        ("running", Some(socket)) => Some(Endpoint::Unix(PathBuf::from(socket))),
        _ => None,
    }
}

/// The own game's socket when it is running. With none, leaves the window
/// a request to start one on the stage's package (once: a game that is
/// starting is waited for) and answers `None`.
pub(super) fn ensure_game(app: &mut App) -> Result<Option<Endpoint>, agent_proto::RpcError> {
    if let Some(endpoint) = running(app) {
        return Ok(Some(endpoint));
    }
    if own(app).0 == "none" {
        super::pair::enqueue(app, Request::StartStage)?;
    }
    Ok(None)
}

fn status(app: &mut App) -> Value {
    let pre = Preflight::here(app, "");
    let refusal = pre.check().err();
    let dir = app.data_root().join("maps").join(STAGE_MAP);
    let key = std::fs::read_to_string(dir.join("receipt.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|receipt| receipt["key"].clone());
    let (state, socket) = own(app);
    let map = running(app)
        .and_then(|endpoint| stage::connect(&endpoint).ok())
        .and_then(|mut game| stage::loaded(&mut game).ok().flatten());
    json!({
        "built": key.is_some(),
        "package": {
            "state": if key.is_some() { "ready" } else { "absent" },
            "key": key,
            "dir": dir,
        },
        "game": {"state": state, "socket": socket},
        "loaded": map.as_deref().map(stage::is_stage),
        "map": map,
        "refusal": refusal.map(|r| json!({"name": r.name(), "why": r.why()})),
        "disc": pre.disc,
        "image": pre.image,
    })
}

fn open(app: &mut App, p: &P) -> Reply {
    let started = Instant::now();
    let bay = stage::bay_or_default(p.opt_str("bay")?).to_owned();
    content_kit::stage::subject_place(&bay)
        .map_err(|e| err(code::INVALID_PARAMS, e.to_string()))?;
    Preflight::here(app, "")
        .check()
        .map_err(|r| err(code::REFUSED, r.why()))?;
    let project = json!({ "project": STAGE_MAP });
    let built = super::projects::build(&app.project_roots(), &P(&project))?;
    let map_id = built["map_id"]
        .as_str()
        .ok_or_else(|| err(code::FAILED, "project.build answered no map_id"))?
        .to_owned();
    let Some(endpoint) = ensure_game(app)? else {
        return Ok(json!({
            "opened": false,
            "starting": true,
            "map_id": map_id,
            "unchanged": built["unchanged"],
            "took_ms": started.elapsed().as_millis() as u64,
            "next": "the own game is starting: call stage.open again once stage.status says game.state is running",
        }));
    };
    let mut game = stage::connect(&endpoint).map_err(|e| err(code::FAILED, e))?;
    let opened = stage::open(&mut game, &map_id, &bay).map_err(|e| err(code::FAILED, e))?;
    Ok(json!({
        "opened": true,
        "starting": false,
        "map_id": map_id,
        "unchanged": built["unchanged"],
        "map": opened["map"],
        "activation": opened["activation"],
        "bay": opened["bay"],
        "subject": opened["subject"],
        "took_ms": started.elapsed().as_millis() as u64,
    }))
}

fn names(p: &P) -> Result<Vec<String>, agent_proto::RpcError> {
    let Some(list) = p.get("shots") else {
        return Ok(Vec::new());
    };
    list.as_array()
        .ok_or_else(|| err(code::INVALID_PARAMS, "shots: expected a list of shot names"))?
        .iter()
        .map(|n| {
            n.as_str()
                .map(str::to_owned)
                .ok_or_else(|| err(code::INVALID_PARAMS, "shots: each name is a string"))
        })
        .collect()
}

fn shoot(app: &mut App, p: &P) -> Reply {
    let bay = stage::bay_or_default(p.opt_str("bay")?).to_owned();
    let shots = names(p)?;
    let layout = stage::layout().map_err(|e| err(code::FAILED, e))?;
    let cameras =
        stage::cameras(&layout, &bay, &shots).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let out = match p.opt_str("out")? {
        Some(out) => PathBuf::from(out),
        None => {
            let run = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            studio_proto::output_dir()
                .join("stage")
                .join("runs")
                .join(run.to_string())
        }
    };
    super::docs::outside_git(&out.join("shot.png"))?;
    let endpoint = running(app).ok_or_else(|| {
        err(
            code::REFUSED,
            "the own game is not running: stage.open starts it and loads the stage",
        )
    })?;
    let mut game = stage::connect(&endpoint).map_err(|e| err(code::FAILED, e))?;
    let map = stage::loaded(&mut game).map_err(|e| err(code::FAILED, e))?;
    if !map.as_deref().is_some_and(stage::is_stage) {
        return Err(err(
            code::REFUSED,
            format!(
                "the stage is not the loaded map ({}): stage.open loads it",
                map.as_deref().unwrap_or("none")
            ),
        ));
    }
    stage::shoot(&mut game, &Plan { bay, cameras, out }).map_err(|e| err(code::FAILED, e))
}
