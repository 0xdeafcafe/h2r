//! `stage.*` (docs/apps/studio/content-stage.md, "The agent flow";
//! docs/apps/studio/agent-api/agent-api-workspace.md, "The content stage"): the content
//! stage on Studio's own game, registered in [`super::seams`].
//!
//! `stage.open` builds the stage project (`project.build`, kit `StageKit`),
//! starts the own game on it when there is none (a request the window or
//! `h2studio --serve` takes once a frame, as `game.start` is), then loads
//! the map and waits for gameplay over the own game's socket
//! (`play::stage::open`). The game takes a while to boot, so a call that
//! had to start it answers `starting`: call again once `stage.status` says
//! the game is running. `stage.shoot` shoots a bay from each of the
//! layout's cameras in both lightings (`play::stage::shoot`).
//! `stage.listen` meters a host cue through the game's mixer.
//! `stage.run` opens the stage, shoots each bay, meters each cue the
//! content declares and runs the checks (`api/stage_checks.rs`), keeping
//! the report as the last run; `stage.golden` keeps or drops the last
//! run's shots as the content's references for that stage key and tier.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use agent_proto::Endpoint;
use content_kit::stage::fits::{self, Room};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::stage_checks::{self as checks, Empty, Level, Reference, RunPlan};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::subject::{STAGE_BAY, STAGE_MAP};
use crate::play::pair::Request;
use crate::play::stage::{self, FIRST_SHOT, Group, Item, PlaceError, Plan, Preflight};

/// The content stage provider.
#[derive(Default)]
pub struct Stage;

const METHODS: [MethodDef; 8] = [
    def(
        m::STAGE_STATUS,
        "The content stage: whether its package is built (and its key), the own game (none, starting or running, its socket), whether the stage is the map the own game has loaded, and what refuses it on this machine (a data root in a Git checkout, no disc, no h2 image). Reads the game only when it is running",
        "{}",
        r#"{"built":"boolean","package":"{state:absent|ready,key,dir}","game":"{state:none|starting|running,socket}","loaded":"boolean|null","map":"string|null","refusal":"{name:git-data-root|no-disc|no-image,why}|null","disc":"path|null","image":"path|null"}"#,
        "null",
    ),
    def(
        m::STAGE_OPEN,
        "Build the stage project with the content's kits (kept when its key has not changed), start ick's own game on it when there is none, load the map, wait for gameplay and stand the content on the bay's subject pad (the editor's subject place; a weapon is also given to the player). Content is a kit name ({kit}; the pogo kit places its first look) or an object tag by path and group ({tag, group: weapon|vehicle|scenery|biped}). With no game running it starts one and answers opened false, starting true: call again once stage.status says the game is running. REFUSED with the data root in a Git checkout, with no disc, with no h2 image (named in stage.status's refusal), and with a content tag the stage's map does not hold (named)",
        r#"{"content?":"[{kit,source?}|{tag,group}]","bay?":"string"}"#,
        r#"{"opened":"boolean","starting":"boolean","map_id":"string","unchanged":"boolean","map?":"string","activation?":"integer","bay?":"string","subject?":"{pad:[x,y,z],yaw}","placed?":"[{item,group,tag,object,point,in_world,held}]","took_ms":"integer","next?":"string"}"#,
        r#"{"content":[{"kit":"pogo"}]}"#,
    ),
    def(
        m::STAGE_SHOOT,
        "Let the own game run to map tick 90, then in retail and again in dynamic lighting capture the frame it shows from each camera of the bay (every one and first, or the named shots); the game is not paused, and its own Lighting setting is put back after; first is the player's own view with the HUD (the camera released, camera null). With frames (the film of the standing object: see stage.act and docs/apps/studio/content-stage.md, Looking at one object), it instead puts camera (a preset of the bay or at/look/fov; default the front preset) and captures a frame every so many ticks of the running game in the light it shows, each frame with the object's state from world.object read just after it (object, default the subject's standing object; node picks one of its pose nodes), and writes a contact sheet of the frames; frames cannot be closer than a few ticks, and each says the tick it is of. PNGs are copied to out (default <cache>/studio/stage/runs/<run>/) as <bay>-<shot>-<lighting>.png. REFUSED when the own game is not running on the stage (stage.open), and when out is inside a Git checkout",
        r#"{"shots?":"[string]","bay?":"string","out?":"string","frames?":"integer 1-64","every?":"integer ticks 1-600 (default 10)","camera?":"{preset}|{at,look?,fov?}","object?":"string","node?":"integer"}"#,
        r#"{"bay":"string","tick?":"integer","dir":"path","shots?":"[{name,lighting,path,size,tick,camera:{eye,yaw,pitch,fov}|null}]","object?":"string (with frames)","camera?":"{preset}|{at,look,fov} (with frames)","every?":"integer (with frames)","sheet?":"path|null (with frames)","frames?":"[{frame,tick,path,state:{tick,pos,velocity,functions,animation,node,missing}}] (with frames)"}"#,
        r#"{"shots":["ground"],"out":"$OUT/stage"}"#,
    ),
    def(
        m::STAGE_LISTEN,
        "Play one of our host cues (pogo/spring, announcer/<medal>) on the own game and meter it through the mixer's output bus (audio.meter {play}), with the loud check against the loudness reference (<cache>/studio/stage/loudness.json, else a stand-in of -20 LUFS, 6 dB above and 18 below). Host cues play unplaced, so at is null. REFUSED for tag and at (the game has no method that plays a sound tag at a point) and with no own game",
        r#"{"cue?":"string","tag?":"string","at?":"[number]"}"#,
        r#"{"levels":"[{cue,at,peak_db,rms_db,lufs,clipped}]","reference":"{lufs,above,below,source}","loud":"{name,ok,value,bar,shot,over,failed}"}"#,
        r#"{"cue":"pogo/spring"}"#,
    ),
    def(
        m::STAGE_RUN,
        "One call for a content lane's last step: build and open the stage (stage.open), shoot each bay (the first also in first person), meter each host cue the content's kits declare, and run the checks: visible, lit, not-clipped, first-person, loud, fits (one row per multiplayer map on the disc) and golden (advisory unless golden is strict). ok is every check that ran passing; a check that cannot run is under skipped with why. A run with no content keeps its shots as the empty stage's (<cache>/studio/stage/empty/v<version>/<tier>/). The report is kept as the last run (<data>/stage/last-run.json), which check.run's stage source reads. With no game it starts one and answers starting true. REFUSED as stage.open is",
        r#"{"content?":"[{kit,source?}]","bays?":"[string]","golden?":"advisory|strict"}"#,
        r#"{"ok":"boolean","starting?":"boolean","content":"string","key":"string","tier":"fast|clang","map_id":"string","checks":"[{name,ok,value,bar,shot?,over,failed,advisory?}]","shots":"[{name,lighting,path,size,tick,camera}]","levels":"[{cue,at,peak_db,rms_db,lufs,clipped}]","reference":"{lufs,above,below,source}","fits":"[{map,need,free,left,ok}]|null","skipped":"[{check,why}]","dir":"path","took_ms":"integer"}"#,
        r#"{"content":[{"kit":"pogo"}]}"#,
    ),
    def(
        m::STAGE_GOLDEN,
        "Keep (accept) the last stage.run's shots of content as its references for that run's stage key and tier, under <data>/stage/goldens/<content>/<key>/<tier>/, or drop (clear) every reference of content. content is the run's content name (its kits joined by +, empty for none) or the same list stage.run takes. REFUSED with no last run, or one of other content",
        r#"{"accept?":"boolean","clear?":"boolean","content":"string|[{kit,source?}]"}"#,
        r#"{"accepted?":"integer","cleared?":"boolean","content":"string","key?":"string","tier?":"string","dir":"path"}"#,
        r#"{"accept":true,"content":"pogo"}"#,
    ),
    super::stage_act::ACT,
    super::stage_act::CAMERA,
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
            m::STAGE_LISTEN => listen(app, &p),
            m::STAGE_RUN => run(app, &p),
            m::STAGE_GOLDEN => golden(app, &p),
            m::STAGE_ACT => super::stage_act::act(app, &p),
            m::STAGE_CAMERA => super::stage_act::camera(app, &p),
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
        // A map switch is the launched game's authority: a game someone else
        // started keeps its map (docs/apps/studio/game-view.md, "The one session").
        app.pairing
            .resolver
            .may_replace_map()
            .map_err(|why| err(code::REFUSED, why))?;
        super::game_link::enqueue(app, Request::StartStage)?;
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
    let content = Content::parse(p.get("content"))?;
    let project = json!({ "project": STAGE_MAP });
    let built = super::projects::build_with(&app.project_roots(), &P(&project), &content.kits)?;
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
    let placed = stage::place(&mut game, &content.placements(), &bay).map_err(refused)?;
    Ok(json!({
        "opened": true,
        "starting": false,
        "map_id": map_id,
        "unchanged": built["unchanged"],
        "map": opened["map"],
        "activation": opened["activation"],
        "bay": opened["bay"],
        "subject": opened["subject"],
        "placed": placed.iter().map(stage::Placed::json).collect::<Vec<_>>(),
        "took_ms": started.elapsed().as_millis() as u64,
    }))
}

/// A placement's failure: a tag the map lacks is `REFUSED` by name.
fn refused(e: PlaceError) -> agent_proto::RpcError {
    match e {
        PlaceError::Missing(why) => err(code::REFUSED, why),
        PlaceError::Failed(why) => err(code::FAILED, why),
    }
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

/// Where a shot's PNGs go: `out`, else a new run under the cache's
/// `studio/stage/runs/`.
pub(super) fn out_dir(p: &P) -> Result<PathBuf, agent_proto::RpcError> {
    Ok(match p.opt_str("out")? {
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
    })
}

/// The own game, connected, with the stage the map it has loaded.
pub(super) fn stage_game(app: &App) -> Result<agent_proto::Client, agent_proto::RpcError> {
    let mut game = game_on(app)?;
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
    Ok(game)
}

fn shoot(app: &mut App, p: &P) -> Reply {
    if p.has("frames") {
        return super::stage_act::film(app, p);
    }
    let bay = stage::bay_or_default(p.opt_str("bay")?).to_owned();
    let mut shots = names(p)?;
    // `first` is the player's view, not a camera of the layout: taken when
    // named, and when no shot is.
    let named = !shots.is_empty();
    let first = !named || shots.iter().any(|s| s == FIRST_SHOT);
    shots.retain(|s| s != FIRST_SHOT);
    let layout = stage::layout().map_err(|e| err(code::FAILED, e))?;
    let cameras = if named && shots.is_empty() {
        Vec::new()
    } else {
        stage::cameras(&layout, &bay, &shots).map_err(|e| err(code::INVALID_PARAMS, e))?
    };
    let out = out_dir(p)?;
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
    stage::shoot(&mut game, &Plan { bay, cameras, out, first }).map_err(|e| err(code::FAILED, e))
}

/// The stage's game connected, or `REFUSED` naming `stage.open`.
pub(super) fn game_on(app: &App) -> Result<agent_proto::Client, agent_proto::RpcError> {
    let endpoint = running(app).ok_or_else(|| {
        err(
            code::REFUSED,
            "the own game is not running: stage.open starts it and loads the stage",
        )
    })?;
    stage::connect(&endpoint).map_err(|e| err(code::FAILED, e))
}

/// The loudness reference: kept under `<cache>/studio/stage/`, else the
/// stand-in.
fn reference() -> Reference {
    Reference::read(&studio_proto::output_dir().join("stage").join("loudness.json"))
        .unwrap_or_else(Reference::stand_in)
}

/// Our host cue ids (`pogo/spring`).
fn cue_ids() -> Vec<String> {
    super::sound_measure::our_clips()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

fn listen(app: &mut App, p: &P) -> Reply {
    if p.has("tag") || p.has("at") {
        return Err(err(
            code::REFUSED,
            "the game plays our host cues only, unplaced through its mixer: a sound tag, and a distance from the listener, need a game method that plays a sound tag at a point (not built yet); name a cue",
        ));
    }
    let cue = p.str("cue")?;
    let known = cue_ids();
    if !known.iter().any(|c| c == cue) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("cue: one of {} (not {cue:?})", known.join(", ")),
        ));
    }
    let mut game = game_on(app)?;
    let metered = stage::listen(&mut game, cue).map_err(|e| err(code::FAILED, e))?;
    let level = Level::from_meter(cue, None, &metered).map_err(|e| err(code::FAILED, e))?;
    let reference = reference();
    Ok(json!({
        "levels": [level.json()],
        "reference": reference.json(),
        "loud": checks::loud(&level, &reference).json(),
    }))
}

/// What a run is of: its kits, and the name its references and last run
/// are kept under (the kits sorted and joined by `+`, `empty` for none).
struct Content {
    kits: Vec<String>,
    /// Object tags named by path and group, besides what the kits place.
    items: Vec<Item>,
    name: String,
}

impl Content {
    fn of(kits: Vec<String>, items: Vec<Item>) -> Result<Self, agent_proto::RpcError> {
        for k in &kits {
            let fine = !k.is_empty()
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !fine {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("content: a kit is named by letters, digits, - and _ (not {k:?})"),
                ));
            }
        }
        let mut sorted = kits.clone();
        sorted.sort();
        sorted.dedup();
        let mut names = sorted.clone();
        names.extend(items.iter().map(Item::name));
        names.sort();
        names.dedup();
        let name = if names.is_empty() { "empty".to_owned() } else { names.join("+") };
        Ok(Self { kits: sorted, items, name })
    }

    /// `content`: absent, a list of `{kit, source?}` and `{tag, group}`,
    /// or (for `stage.golden`) the name.
    fn parse(v: Option<&Value>) -> Result<Self, agent_proto::RpcError> {
        let bad = || {
            err(
                code::INVALID_PARAMS,
                "content: a list of {kit, source?} or {tag, group: weapon|vehicle|scenery|biped}",
            )
        };
        match v {
            None | Some(Value::Null) => Self::of(Vec::new(), Vec::new()),
            Some(Value::String(name)) if name == "empty" => Self::of(Vec::new(), Vec::new()),
            Some(Value::String(name)) => {
                Self::of(name.split('+').map(str::to_owned).collect(), Vec::new())
            }
            Some(Value::Array(list)) => {
                let (mut kits, mut items) = (Vec::new(), Vec::new());
                for i in list {
                    if let Some(kit) = i["kit"].as_str() {
                        kits.push(kit.to_owned());
                    } else if let Some(tag) = i["tag"].as_str().filter(|t| !t.is_empty()) {
                        let group = i["group"].as_str().ok_or_else(bad)?;
                        let group =
                            Group::parse(group).map_err(|e| err(code::INVALID_PARAMS, e))?;
                        items.push(Item { group, tag: tag.to_owned() });
                    } else {
                        return Err(bad());
                    }
                }
                Self::of(kits, items)
            }
            Some(_) => Err(bad()),
        }
    }

    /// What `stage.open` stands on the pad: what each kit places, then the
    /// tags named.
    fn placements(&self) -> Vec<Item> {
        let mut all: Vec<Item> = self.kits.iter().flat_map(|k| stage::kit_items(k)).collect();
        all.extend(self.items.iter().cloned());
        all
    }

    /// The host cues the kits declare: ours under `<kit>/`.
    fn cues(&self) -> Vec<String> {
        let ids = cue_ids();
        self.kits
            .iter()
            .flat_map(|k| {
                let prefix = format!("{k}/");
                ids.iter().filter(move |id| id.starts_with(&prefix)).cloned()
            })
            .collect()
    }
}

/// The rooms of the multiplayer maps on the disc: an extracted disc's
/// `maps/` (or a folder of maps), or a disc image's `/maps/`.
fn rooms(disc: &Path) -> Result<Vec<Room>, String> {
    if disc.is_dir() {
        let maps = disc.join("maps");
        return fits::rooms_in(if maps.is_dir() { maps.as_path() } else { disc });
    }
    let image = editor_core::source::Disc::open(disc).map_err(|e| format!("{e:#}"))?;
    let mut out = Vec::new();
    for name in image.map_names() {
        let (base, length) = image.region(&name).map_err(|e| format!("{e:#}"))?;
        let file = std::fs::File::open(disc).map_err(|e| format!("{}: {e}", disc.display()))?;
        if let Some(room) = fits::read_room(&mut std::io::BufReader::new(file), base, length, &name)? {
            out.push(room);
        }
    }
    out.sort_by(|a, b| a.map.cmp(&b.map));
    Ok(out)
}

/// The bays a run shoots: `bays`, or the flat one. Each is checked
/// against the layout.
fn bays(p: &P) -> Result<Vec<String>, agent_proto::RpcError> {
    let list: Vec<String> = match p.get("bays") {
        None | Some(Value::Null) => vec![STAGE_BAY.to_owned()],
        Some(Value::Array(a)) if !a.is_empty() => a
            .iter()
            .map(|b| {
                b.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| err(code::INVALID_PARAMS, "bays: each is a bay's name"))
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(err(code::INVALID_PARAMS, "bays: a list of bay names")),
    };
    let layout = stage::layout().map_err(|e| err(code::FAILED, e))?;
    for b in &list {
        stage::cameras(&layout, b, &[]).map_err(|e| err(code::INVALID_PARAMS, e))?;
    }
    Ok(list)
}

/// The tag memory of the empty stage's build, kept with its shots.
fn empty_memory(dir: &Path) -> Option<u64> {
    let text = std::fs::read_to_string(dir.join("empty.json")).ok()?;
    serde_json::from_str::<Value>(&text).ok()?["memory_size"].as_u64()
}

fn run(app: &mut App, p: &P) -> Reply {
    let started = Instant::now();
    let content = Content::parse(p.get("content"))?;
    let bays = bays(p)?;
    let strict = match p.opt_str("golden")? {
        None | Some("advisory") => false,
        Some("strict") => true,
        Some(other) => {
            return Err(err(
                code::INVALID_PARAMS,
                format!("golden: advisory or strict (not {other:?})"),
            ));
        }
    };
    let pre = Preflight::here(app, "");
    pre.check().map_err(|r| err(code::REFUSED, r.why()))?;
    let project = json!({ "project": STAGE_MAP });
    let built = super::projects::build_with(&app.project_roots(), &P(&project), &content.kits)?;
    let map_id = built["map_id"]
        .as_str()
        .ok_or_else(|| err(code::FAILED, "project.build answered no map_id"))?
        .to_owned();
    let key = built["receipt"]["key"].as_str().unwrap_or("unkeyed").to_owned();
    let memory = built["receipt"]["memory_size"].as_u64();
    let tier = checks::tier();
    let Some(endpoint) = ensure_game(app)? else {
        return Ok(json!({
            "ok": false,
            "starting": true,
            "content": content.name,
            "key": key,
            "tier": tier,
            "map_id": map_id,
            "took_ms": started.elapsed().as_millis() as u64,
            "next": "the own game is starting: call stage.run again once stage.status says game.state is running",
        }));
    };
    let mut game = stage::connect(&endpoint).map_err(|e| err(code::FAILED, e))?;
    stage::open(&mut game, &map_id, &bays[0]).map_err(|e| err(code::FAILED, e))?;
    let placed = stage::place(&mut game, &content.placements(), &bays[0]).map_err(refused)?;

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let cache = studio_proto::output_dir();
    let out = cache.join("stage").join("runs").join(secs.to_string());
    super::docs::outside_git(&out.join("shot.png"))?;
    let empty_dir = checks::empty_dir(&cache, content_kit::stage::version(), tier);
    let no_content = content.kits.is_empty() && content.items.is_empty();
    let empty = if no_content {
        Empty::Missing("this run has no content: its shots are kept as the empty stage's".into())
    } else if empty_memory(&empty_dir).is_some() {
        Empty::Here(empty_dir.clone())
    } else {
        Empty::Missing(format!(
            "no empty-stage shots for stage version {} and tier {tier}: run stage.run with no content once",
            content_kit::stage::version()
        ))
    };
    let fit_rows = if no_content {
        Err("this run has no content to fit".to_owned())
    } else {
        match (memory, empty_memory(&empty_dir), pre.disc.as_deref()) {
            (Some(with), Some(without), Some(disc)) => {
                let need = fits::need_of(
                    u32::try_from(with).unwrap_or(u32::MAX),
                    u32::try_from(without).unwrap_or(u32::MAX),
                );
                rooms(disc).map(|r| fits::fits(need, &r))
            }
            (None, _, _) => Err("project.build's receipt has no memory_size".to_owned()),
            (_, None, _) => Err(
                "no empty-stage build to take the content's tag memory from: run stage.run with no content once"
                    .to_owned(),
            ),
            (_, _, None) => Err("no disc to read the multiplayer maps' room from".to_owned()),
        }
    };
    let data = app.data_root();
    let plan = RunPlan {
        bays,
        out: out.clone(),
        cues: content.cues(),
        empty,
        goldens: checks::goldens(&data, &content.name, &key, tier),
        strict,
        reference: reference(),
        fits: fit_rows,
        placed,
        skip: vec![
            ("scale", scale_skip(no_content)),
            ("agrees", agrees_skip(no_content)),
        ],
    };
    let mut report = checks::run(&mut game, &plan).map_err(|e| err(code::FAILED, e))?;
    if no_content {
        keep_empty(&report, &empty_dir, &key, memory).map_err(|e| err(code::FAILED, e))?;
    }
    let last = json!({
        "content": content.name, "key": key, "tier": tier, "dir": out, "report": report,
    });
    let path = checks::last_run_path(&data);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    std::fs::write(&path, last.to_string())
        .map_err(|e| err(code::FAILED, format!("{}: {e}", path.display())))?;
    report["content"] = json!(content.name);
    report["key"] = json!(key);
    report["tier"] = json!(tier);
    report["map_id"] = json!(map_id);
    report["took_ms"] = json!(started.elapsed().as_millis() as u64);
    Ok(report)
}

/// Why `scale` did not run.
fn scale_skip(no_content: bool) -> String {
    if no_content {
        "no content given".into()
    } else {
        "the game's world has no bounds field to read the object's size from, and no kit declares a size yet".into()
    }
}

/// Why `agrees` did not run.
fn agrees_skip(no_content: bool) -> String {
    if no_content {
        "no content given".into()
    } else {
        "needs model.render from the layout's cameras to set beside the game's shots (not wired into stage.run yet)".into()
    }
}

/// Keep a run with no content as the empty stage's shots, with the key
/// and the tag memory of its build.
fn keep_empty(report: &Value, dir: &Path, key: &str, memory: Option<u64>) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for shot in report["shots"].as_array().into_iter().flatten() {
        let Some(from) = shot["path"].as_str().map(Path::new) else {
            continue;
        };
        let Some(name) = from.file_name() else {
            continue;
        };
        std::fs::copy(from, dir.join(name)).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    let kept = json!({ "key": key, "memory_size": memory });
    std::fs::write(dir.join("empty.json"), kept.to_string())
        .map_err(|e| format!("{}: {e}", dir.display()))
}

fn golden(app: &mut App, p: &P) -> Reply {
    let flag = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
    let (accept, clear) = (flag("accept"), flag("clear"));
    if accept == clear {
        return Err(err(code::INVALID_PARAMS, "one of accept or clear"));
    }
    let content = Content::parse(Some(
        p.get("content")
            .ok_or_else(|| err(code::INVALID_PARAMS, "content: the run's content"))?,
    ))?;
    let data = app.data_root();
    if clear {
        let root = data.join("stage").join("goldens").join(&content.name);
        let had = root.is_dir();
        if had {
            std::fs::remove_dir_all(&root)
                .map_err(|e| err(code::FAILED, format!("{}: {e}", root.display())))?;
        }
        return Ok(json!({ "cleared": had, "content": content.name, "dir": root }));
    }
    let path = checks::last_run_path(&data);
    let last: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| err(code::REFUSED, "no stage.run to accept: run stage.run first"))?;
    let of = last["content"].as_str().unwrap_or("empty");
    if of != content.name {
        return Err(err(
            code::REFUSED,
            format!("the last stage.run was of {of}, not {}: run stage.run on it first", content.name),
        ));
    }
    let key = last["key"].as_str().unwrap_or("unkeyed");
    let tier = last["tier"].as_str().unwrap_or("clang");
    let dir = checks::golden_dir(&data, &content.name, key, tier);
    super::docs::outside_git(&dir.join("shot.png"))?;
    std::fs::create_dir_all(&dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    let mut accepted = 0;
    for shot in last["report"]["shots"].as_array().into_iter().flatten() {
        let Some(from) = shot["path"].as_str().map(Path::new) else {
            continue;
        };
        let Some(name) = from.file_name() else {
            continue;
        };
        std::fs::copy(from, dir.join(name))
            .map_err(|e| err(code::FAILED, format!("{}: {e}", from.display())))?;
        accepted += 1;
    }
    Ok(json!({
        "accepted": accepted, "content": content.name, "key": key, "tier": tier, "dir": dir,
    }))
}

#[cfg(test)]
pub(super) mod content_tests {
    use super::Content;
    use serde_json::json;

    #[test]
    fn content_is_named_by_its_kits_sorted() {
        let c = Content::parse(Some(&json!([{"kit": "pogo"}, {"kit": "hud", "source": "/x"}]))).unwrap();
        assert_eq!(c.name, "hud+pogo");
        assert_eq!(Content::parse(Some(&json!("hud+pogo"))).unwrap().name, "hud+pogo");
        assert_eq!(Content::parse(None).unwrap().name, "empty");
        assert!(Content::parse(None).unwrap().kits.is_empty());
        assert!(Content::parse(Some(&json!("../up"))).is_err());
        assert!(Content::parse(Some(&json!([{"source": "/x"}]))).is_err());
    }

    #[test]
    fn a_tag_by_path_and_group_is_content_and_names_the_run() {
        let c = Content::parse(Some(&json!([{"tag": "objects\\weapons\\x\\x", "group": "weapon"}]))).unwrap();
        assert!(c.kits.is_empty());
        assert_eq!(c.items.len(), 1);
        assert_eq!(c.name, "weapon-x");
        assert_eq!(c.placements().len(), 1);
        assert!(Content::parse(Some(&json!([{"tag": "a"}]))).is_err(), "a group is needed");
        assert!(Content::parse(Some(&json!([{"tag": "a", "group": "crate"}]))).is_err());
        let pogo = Content::parse(Some(&json!([{"kit": "pogo"}]))).unwrap();
        assert_eq!(pogo.placements().len(), 1, "the pogo kit places its first look");
    }

    #[test]
    fn a_kits_cues_are_our_clips_under_its_name() {
        let cues = Content::parse(Some(&json!([{"kit": "pogo"}]))).unwrap().cues();
        assert!(cues.iter().any(|c| c == "pogo/spring"), "{cues:?}");
        assert!(cues.iter().all(|c| c.starts_with("pogo/")), "{cues:?}");
        assert!(Content::parse(None).unwrap().cues().is_empty());
    }
}
