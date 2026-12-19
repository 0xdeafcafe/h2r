//! `director.*`: watch the paired Firefight game, then nudge it
//! (`crate::director`; docs/apps/studio/director.md).
//!
//! The run itself is `crate::director::run`; these methods only parse
//! params, lock its shared state and send it a command. `start`, `act` and
//! `rate` are the owner's (`scope::OWNER_ONLY`): the first spends the
//! owner's Rush account, the second changes the owner's game, the third is
//! the owner's verdict. `act` is open to the Director's own actor
//! (`scope::DIRECTOR_ADMITTED`), as is `obs`.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, Provider, Reply, def, err};
use crate::App;
use crate::app::chat_session::{Accounts, Harness};
use crate::app::rush_run::{
    Invocation, Probe, Runner, list_args, path_env, stop_args, system_runner,
};
use crate::director::actions::{Action, Reply as ModelReply, Source};
use crate::director::brain::rush::{RushBrain, StartSpec};
use crate::director::brain::{BrainError, BrainEvent, Scripted};
use crate::director::obs::{ClientLink, GameLink};
use crate::director::places;
use crate::director::plan::{self, Plan};
use crate::director::replay;
use crate::director::run::{BrainCtx, Made, Mode, Seat, StartOpts, State};
use crate::director::site;
use crate::director::templates;
use crate::director::terrain::{self, Fail, Spec};
use crate::director::trace;

thread_local! {
    /// The call being answered came in on the Director's socket.
    static FROM_DIRECTOR: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` as the answer to a call from the Director's session: inside it,
/// `director.act` is judged as source `rush` and needs the run's id. The
/// server wraps the Director's connection's calls in this
/// (`Api::take`); no call can claim it by its params.
pub(crate) fn as_director<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            FROM_DIRECTOR.with(|c| c.set(self.0));
        }
    }
    let _restore = Restore(FROM_DIRECTOR.with(|c| c.replace(true)));
    f()
}

fn from_director() -> bool {
    FROM_DIRECTOR.with(Cell::get)
}

/// Codex's default model and effort for a run, and Claude's.
const CODEX_DEFAULT: (&str, &str) = ("gpt-6-luna", "low");
const CLAUDE_DEFAULT: (&str, &str) = ("haiku", "low");

/// The `director.*` provider.
pub struct DirectorApi;

const METHODS: &[MethodDef] = &[
    def(
        m::DIRECTOR_INCURSION,
        "Adaptive Incursion. Status is the default. Check builds offline. Survey projects web valley sites and routes onto a checked north gorge without publishing. Optional walk_cells generate a separate local floor connectivity report. With all=true, rank the fixed designs in each slot using optional preferences and return neural.model and metrics. Compose offline with a seed and 1–4 signal rows (high-road share by travel along either fork road, moving vehicle share, foot exploration, yard interest, lookout or deck interest, revisits). Replay each layout with geometry using index and plan.design. The counts field gives cumulative patches and instances for compose and the latest host receipt during play. Live journey_counts includes the canyon and all gates. Geometry returns wire arrays for the canyon (0) or destinations (1–4, optional design and scorer model). Optional section sets shoulder projection, skylight position and aperture width for shaped nonterminal tunnels. Owner start requires a paired game. Source neural requires a seed. It defaults to traversal. Set population to native and omit traversal to request local native crews on a prepared host. Neither neural mode runs a Rush session. Rush (Codex) and scripted (fixture) default to the opposing bot pilot and also accept traversal or observe_only. Only the owner may stop.",
        r#"{"action?":"status|check|compose|geometry|survey|start|stop","survey?":"{format:incursion.valley/1,seed:u32,places:[{id,at};7],routes:[{to,points};6],walk_cells?:[[x,z,h00,h10,h11,h01]]}","all?":"boolean","preferences?":"[{id,feature,target,weight}]","model?":"neural.model","index?":"integer","design?":"{kind?,side?,approach?,scale?,exit?,environment?:gorge|island|seafront|ridge,shape?:[u8;8],section?:[u8;3]}","source?":"rush|scripted|neural","seed?":"u32","signals?":"1–4 rows of 6 numbers in [0,1]","population?":"native","observe_only?":"boolean","traversal?":"boolean"}"#,
        r#"{"state?":"idle|starting|observing|playing|stopping|stopped|failed|completed","run?":"string","trace?":"path","source?":"rush|scripted|neural","seed?":"u32","scope?":"offline","index?":"integer","walk_mesh?":"{status,cells,quads,sectors?,links?,components?,supported_sites?,sites?,error?}","summary?":"{supported_sites,connected_sites,walkable_routes}","projection?":"object","sites?":"array","routes?":"array","base?":"object","limits?":"string","status?":"samples_match|conflicts","journey?":"[{index,signals,plan,report,policy,attempt,rejections,seam_checked}]","counts?":"{patches,instances} offline or host receipt live","journey_counts?":"{patches,instances}","mode?":"observe_only|traversal|native|opposing_bot_pilot","native?":"boolean","traversal?":"boolean","session?":"string","error?":"string","brain_error?":"string","canyon?":"report","fallback?":"report","plan?":"proposal","max_destinations?":"integer","sweep?":"report","neural?":"object","report?":"object","patches?":"array","instances?":"array","encounter?":"object|null"}"#,
        r#"{"action":"status"}"#,
    ),
    def(
        m::INCURSION_OBS,
        "Read the latest Incursion observation for this run. REFUSED without a matching active run.",
        r#"{"run":"string"}"#,
        r#"{"run":"string","epoch":"integer","observation":"integer","revision":"integer","tick":"integer","index":"integer","mode":"observe_only|traversal|native|opposing_bot_pilot","traversal":"boolean","observe_only":"boolean","signals?":"[number;6]","history?":"[design]","place":"place","anchors":"object|null","route":"array","player":"object","events":"array","visit":"{id,zone,dwell_ticks,revisits,response}|null","encounter":"{phase,objective,sequence,secured,pending_target,target,objective_complete,...}|null","current":"proposal|null","pending":"proposal|null","gate":"object","recent":"array","can_plan":"boolean","can_redirect":"boolean"}"#,
        r#"{"run":"example"}"#,
    ),
    def(
        m::INCURSION_ACT,
        "Queue one decision from the owner or match Director with a short reason. Plan takes design, squad_size (1 to 4), patrol target and initial or preferred objective. Sequence defaults to single. Relay needs both zones in order, either accepts one. Redirect takes only the visited zone as target when can_redirect is true. The host warns before moving. Wait leaves play alone. The worker rechecks freshness.",
        r#"{"run":"string","epoch":"integer","observation":"integer","revision":"integer","action":"plan|redirect|wait","reason":"string","design?":"{kind,side,approach,scale,exit,environment?:gorge|island|seafront|ridge,shape?:[u8;8],section?:[u8;3]}","squad_size?":"integer","target?":"yard|deck","objective?":"yard|deck","sequence?":"single|relay|either"}"#,
        r#"{"queued":"boolean","decision":"integer","observation":"integer","revision":"integer"}"#,
        r#"{"run":"example","epoch":1,"observation":1,"revision":0,"action":"wait","reason":"Leave the current choice open."}"#,
    ),
    def(
        m::DIRECTOR_EXPEDITION,
        "Falls Road on Incursion. Omit action for status. Check builds the route offline. Start uses the paired game and stop ends the run. Only the owner may start or stop. Read status for the current order, retries and build errors.",
        r#"{"action?":"status|check|start|stop"}"#,
        r#"{"state?":"idle|building|driving|stopped|failed|extracted","journey?":"{place,order,phase,target,retries,outcomes,...}","error?":"string","patches":"integer","instances":"integer","places?":"[{id,patches,instances,order,encounters,exit}]","seams?":"integer","waypoints?":"[[x,y]]"}"#,
        r#"{"action":"status"}"#,
    ),
    def(
        m::DIRECTOR_STATUS,
        "The Director's state: idle, watching, running or stopping, the run and its source, the paired game (paired, firefight), the account the model is reached through (never a key: ick holds none) and, in a run, the latest observation, the pace, the last decisions, the meter and the trace",
        "{}",
        r#"{"state":"idle|watching|running|stopping","source?":"off|policy|rush|scripted","run?":"string","t?":"integer","plan?":"string","game":"{paired,firefight,role?,refused?}","account":"{state:checking|ready|no_rush|old_rush|signed_out,rush?,version?,why?,claude,codex,agent?,model?,session?,socket}","obs?":"obs/1","pace":"[[t,now,target]]","decisions":"[..8]","meter":"{pushes,mid_turn,skipped,turns,acts,ok,clipped,refused,stale,waits,interrupts,fallbacks,act_ms_p50,act_ms_p95,turn_ms_p50,turn_ms_p95,cadence_s,slow,turns_left}","trace?":"string"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_PLANS,
        "The room plans a run may name: id, mood note, pace target a wave, threat points, the verbs the model may use, the skulls and the local rules",
        "{}",
        r#"{"plans":"[{id,note,pace_target,threat_points,verbs,skulls,rules}]"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_PLACES,
        "The places `open_place` may open on a map, by id: {map?} (default the paired game's map in a run; the name is matched without case). Each is `{id, note, cells, open}`; the spec is never listed. Open to the Director's session. INVALID_PARAMS with no map named and no run on",
        r#"{"map?":"string"}"#,
        r#"{"map":"string","places":"[{id,note,cells,open}]"}"#,
        r#"{"map":"Coagulation"}"#,
    ),
    def(
        m::DIRECTOR_TEMPLATES,
        "The bank of place templates (`content/incursion/templates`), whole places in local coordinates for the Director to take ideas from: {id?, check?, template?}. With no params a list of `{id, name, theme, kind, faction, cells, pitch, order}` (`order` is the order's text); with `id` the whole template (footprint, sketch, terrain spec, sites, joins, lines, order, encounters, knobs, checks), its materials still roles; with `check` the builders' verdict on one id or all: `{checks: [{id, ok, errors, terrain, sites}], ok, failed}`; with `template`, a draft template given whole, the same verdict on that draft alone. It changes nothing and asks no game. Open to the Director's session. INVALID_PARAMS for an id that is not in the bank",
        r#"{"id?":"string","check?":"boolean","template?":"object"}"#,
        r#"{"templates?":"[{id,name,theme,kind,faction,cells,pitch,order}] (no params)","theme?":"string (with id)","template?":"object (with id: the whole template)","checks?":"[{id,ok,errors,terrain,sites}] (with check or template)","ok?":"integer (with check)","failed?":"integer (with check)"}"#,
        r#"{"id":"link-blind-cut","check":true}"#,
    ),
    def(
        m::DIRECTOR_TEMPLATE,
        "Owner only. Stamp a place template on the map: {id, cell: [i, j], z?, prefix?, apply?}. The template's local origin goes to the south-west corner of lattice cell `cell` (32 wu a cell) and every absolute height moves up by `z` (default 0); its roles become the paired game's map materials (the default table with no game). Without apply it only builds both builders: `{terrain, sites: [{id, report, instances}]}`, `terrain` what `director.terrain` answers dry. With apply the terrain is sent under the prefix (default the template id) and each site under `<prefix>.<site id>`; everything is built first, so a spec that cannot be built sends nothing. INVALID_PARAMS for an unknown id or a spec that cannot be built; REFUSED for apply when not paired or the game refuses",
        r#"{"id":"string","cell":"[integer, integer]","z?":"number","prefix?":"string","apply?":"boolean"}"#,
        r#"{"terrain":"director.terrain's answer","sites":"[{id,report,instances,applied?,removed?,ground?,game?}]"}"#,
        r#"{"id":"link-blind-cut","cell":[4,-6],"z":2}"#,
    ),
    def(
        m::DIRECTOR_START,
        "Owner only. Start a run on the paired Firefight host: {source: off|policy|rush|scripted, agent? (claude|codex), model?, effort?, plan?, max_turns? (1..400, default 150), cadence_s? (5..60, default 15), dry_run?, replies?}. off only watches; policy acts from the plan's rules; rush talks to a model through the owner's Rush session; scripted plays `replies` (a list of replies) and needs no account. A rush run takes `agent` when named, else Codex when it is signed in to Rush, else Claude; the model and effort default to gpt-6-luna and low for Codex, haiku and low for Claude. REFUSED when not paired, the game lists no firefight.state, Firefight is not running, the game is not the host, or a run is on; for rush also when there is no rush, a Rush older than the Director's minimum, no account signed in, the named agent is not signed in, no director socket (ick started with --no-listen or --serve), or the account check has not answered yet (it runs on a thread: call again)",
        r#"{"source":"off|policy|rush|scripted","agent?":"claude|codex","model?":"string","effort?":"string","plan?":"string","max_turns?":"integer","cadence_s?":"integer","dry_run?":"boolean","replies?":"[Reply]"}"#,
        r#"{"run":"string","trace":"path","source":"off|policy|rush|scripted","plan":"string","agent?":"string","model?":"string","effort?":"string","catalogue":"{zones,classes}"}"#,
        r#"{"source":"policy","plan":"open-field-1","dry_run":true}"#,
    ),
    def(
        m::DIRECTOR_STOP,
        "Stop the run and join its threads: {run, seconds, decisions, applied, turns, score}. REFUSED when none is on",
        "{}",
        r#"{"run":"string","seconds":"integer","decisions":"integer","applied":"integer","turns":"integer","score":"object"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_OBS,
        "The latest observation (obs/1). REFUSED when idle",
        "{}",
        r#"{"v":"integer (1)","t":"integer","tick":"integer","phase":"string","set":"integer","round":"integer","wave":"integer","plan":"string","team":"object","players":"[object]","zones":"[object]","threat":"object","pace":"object","budget":"object","last":"[object]","events":"[string]","gaps":"[string]"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_DECISIONS,
        "The run's decisions with their gate rows, applies and outcomes: {since? (a decision id), limit? (1..100, default 20)}",
        r#"{"since?":"integer","limit?":"integer"}"#,
        r#"{"rows":"[{decision,gate,applies,outcomes,dry}]","next":"integer"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_ACT,
        "Owner and the Director's session. Send actions through the same gate as a decision: source manual from the owner, rush from the Director's socket, where `run` is required. A run id that is not the run on, or no run on, is REFUSED: {run?, actions, why?}",
        r#"{"run?":"string","actions":"[Action]","why?":"string"}"#,
        r#"{"decision":"integer","verdicts":"[Verdict]","now":"{tick,phase,wave,pace,actors_free,threat_left,actions_left_10s}"}"#,
        r#"{"actions":[{"verb":"set_skull","id":"low_gravity","on":true}],"why":"demo"}"#,
    ),
    def(
        m::DIRECTOR_RATE,
        "Owner only. The owner's verdict on a run (default: the last one): {run?, good, feel? (easy|right|hard), note?}",
        r#"{"run?":"string","good":"boolean","feel?":"easy|right|hard","note?":"string"}"#,
        r#"{"run":"string","score":"object"}"#,
        r#"{"good":true,"feel":"right"}"#,
    ),
    def(
        m::DIRECTOR_RUNS,
        "The runs on disk, newest first: {limit?}",
        r#"{"limit?":"integer"}"#,
        r#"{"runs":"[{run,started,seconds,source,agent?,turns,total,rating?}]"}"#,
        "null",
    ),
    def(
        m::DIRECTOR_REPLAY,
        "Write the replay page for a run's trace: one self-contained HTML file, the video (or a scrubber) beside the model's words, the decisions, the gate's verdicts and the pace over the run. `trace` is a director-trace/1 file (director/runs/<run>.jsonl), `out` the page. `video` is referenced by a path relative to `out`; `frames` (a JSONL of {frame, tick}) or `video_start_tick` and `video_fps` (default 30) map video frames to game ticks, and all three need `video`. Reads `trace`, `frames` and writes only `out`. INVALID_PARAMS for a missing file or a bad row, with its line",
        r#"{"trace":"string (a path)","out":"string (a path)","video?":"string (a path)","frames?":"string (a path)","video_start_tick?":"integer","video_fps?":"number"}"#,
        r#"{"out":"string","cards":"integer","decisions":"integer","bytes":"integer"}"#,
        r#"{"trace":"$OUT/trace.jsonl","out":"$OUT/replay.html"}"#,
    ),
    def(
        m::DIRECTOR_TERRAIN,
        "Owner and the Director's session. Build live terrain patches from a small spec: {spec, prefix? (default terrain), apply?}. The spec is {seed?, cells: [[i, j]] (1 to 64 lattice cells of 32 wu), base?, relief?: {amplitude, scale, octaves, ridged?, warp?}, features?: [hill {at, radius, height} | pad {at, radius, z} | ramp {from: [x, y, z], to: [x, y, z], width} | hole {at, radius} | road {points: [[x, y]] (2 to 16), width (3 to 16), shoulder?, grade_deg?, z?: [first, last]} | ridge {from, to, width, height} | basin {at, radius, depth, floor} | terrace {at, radius, z, steps, rise}] applied in order, blend? (wu, default 6), materials?: {flat, steep, steep_deg, road?, peak?, peak_z?}}; one noise and the features give every sample, so patches that meet agree. Without apply it only builds and answers; with it the paired game gets the patches (`world.patch.set`, in chunks of 16) after `edit.map` gives the epoch and, when the game lists `world.ground`, the level's ground is read so the outer band of `blend` wu meets it. INVALID_PARAMS for a spec that cannot be built; REFUSED for apply when not paired or the game refuses. With apply from the Director's session a run must be on, and the call is refused as an `open_place` is: while a live player is within 12 wu of the cells, or over 64 cells open (a `place` row in the trace says which)",
        r#"{"spec":"Spec","prefix?":"string","apply?":"boolean"}"#,
        r#"{"report":"{min,max,steepest_deg,steep_cells,cells,seams_ok}","patches":"[{id,at,z0,min,max}]","applied?":"integer","ground?":"boolean","game?":"[world.patch.set replies]"}"#,
        r#"{"spec":{"seed":7,"cells":[[0,0],[1,0]],"base":2,"features":[{"kind":"hill","at":[32,16],"radius":10,"height":4}]},"prefix":"den"}"#,
    ),
    def(
        m::DIRECTOR_SITE,
        "Owner and the Director's session. Build live structures (rooms, cover, walls, ramps, towers, rocks) from a small spec: {spec, prefix? (default site), apply?}. The spec is {seed?, at? [x, y], yaw_deg?, parts: [wall {from, to, height, thick?} | cover {at, yaw_deg?, length, height, thick?} | slab {at, size, z, thick?} | room {at, yaw_deg?, size, height, wall?, doors?: [{side n|e|s|w, offset?, width, height?}], roof?, floor?} | ramp {from: [x, y, z], to: [x, y, z], width} | tower {at, size, height, legs?} | rocks {at, radius, count, size: [min, max]}] (1 to 32; part positions are local to the site, x right, y forward), materials?: {wall, floor, trim, rock}, sink? (wu, default 0.3)}. Each part becomes convex hulls. Without apply it only builds and answers; with it the paired game gets the instances (`world.instance.set`, ids <prefix>:<part>, 16 a call) after `edit.map` gives the epoch, the instances it holds under <prefix>: are removed and, when the game lists `world.ground`, the live ground is read so each part sits `sink` wu under the lowest ground of its footprint. INVALID_PARAMS for a spec that cannot be built; REFUSED for apply when not paired or the game refuses",
        r#"{"spec":"Spec","prefix?":"string","apply?":"boolean"}"#,
        r#"{"report":"{parts,instances,hulls,faces,bounds}","instances":"[{id,hulls,faces}]","applied?":"integer","removed?":"integer","ground?":"boolean","game?":"[world.instance.set replies]"}"#,
        r#"{"spec":{"seed":3,"parts":[{"kind":"room","at":[0,0],"size":[12,8],"height":3.2,"doors":[{"side":"s","width":2.4}]},{"kind":"cover","at":[8,-6],"length":3,"height":1.1}]},"prefix":"outpost"}"#,
    ),
];

impl Provider for DirectorApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !method.starts_with("director.") {
            return None;
        }
        Some(match method {
            m::DIRECTOR_INCURSION => incursion(app, params),
            m::INCURSION_OBS => {
                let obs = app.incursion.observe(from_director());
                if !app.incursion.running() || obs.is_null() || params["run"] != obs["run"] {
                    Err(err(code::REFUSED, "no observation for this Incursion run"))
                } else {
                    Ok(obs)
                }
            }
            m::INCURSION_ACT => {
                let receipt = if from_director() {
                    app.incursion.act_session(params.clone())
                } else {
                    app.incursion.act(params.clone())
                };
                receipt.map_err(|e| err(code::REFUSED, e))
            }
            m::DIRECTOR_EXPEDITION => expedition(app, params),
            m::DIRECTOR_STATUS => Ok(status(app)),
            m::DIRECTOR_PLANS => Ok(json!({
                "plans": plan::load().iter().map(Plan::to_json).collect::<Vec<_>>(),
            })),
            m::DIRECTOR_PLACES => place_list(app, params),
            m::DIRECTOR_START => start(app, params),
            m::DIRECTOR_STOP => app.director.stop().map_err(|e| err(code::REFUSED, e)),
            m::DIRECTOR_OBS => app
                .director
                .obs()
                .and_then(|o| serde_json::to_value(o).ok())
                .ok_or_else(|| err(code::REFUSED, "no run is on")),
            m::DIRECTOR_DECISIONS => decisions(app, params),
            m::DIRECTOR_ACT => act(app, params),
            m::DIRECTOR_RATE => rate(app, params),
            m::DIRECTOR_RUNS => {
                trace::runs(&runs_dir(app), params).map_err(|e| err(code::INVALID_PARAMS, e))
            }
            m::DIRECTOR_REPLAY => replay(params),
            m::DIRECTOR_TERRAIN => build_terrain(app, params),
            m::DIRECTOR_SITE => build_site(app, params),
            m::DIRECTOR_TEMPLATES => template_bank(params),
            m::DIRECTOR_TEMPLATE => stamp_template(app, params),
            _ => return None,
        })
    }
}

fn incursion(app: &mut App, p: &Value) -> Reply {
    use crate::director::live;
    let fields: &[&str] = match p["action"].as_str() {
        Some("survey") => &["index", "survey"],
        Some("geometry") => &["index", "design", "model"],
        Some("check") => &["all", "preferences"],
        Some("compose") => &["seed", "signals"],
        Some("start") => &["source", "seed", "observe_only", "traversal", "population"],
        _ => &[],
    };
    if let Some(key) = p.as_object().and_then(|obj| {
        obj.keys()
            .find(|key| *key != "action" && !fields.contains(&key.as_str()))
    }) {
        return Err(invalid(format!("unexpected Incursion parameter {key}")));
    }
    match p.get("action") {
        None => return Ok(app.incursion.status()),
        Some(a) if a == "status" => return Ok(app.incursion.status()),
        Some(a) if a == "stop" => return Ok(app.incursion.stop()),
        Some(a) if a == "compose" => return live::compose(p).map_err(invalid),
        Some(a) if a == "survey" => return live::survey(p).map_err(invalid),
        Some(a) if a == "check" => {
            let training = if opt_flag(p, "all")? {
                Some(live::Preferences::parse(p.get("preferences")).map_err(invalid)?)
            } else if p.get("preferences").is_some() {
                return Err(invalid("preferences require all=true"));
            } else {
                None
            };
            return live::check(training).map_err(|e| err(code::FAILED, e));
        }
        Some(a) if a == "geometry" => {
            let index = p["index"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| invalid("geometry needs an integer index from 0 through 4"))?;
            return live::geometry(index, p.get("design"), p.get("model")).map_err(invalid);
        }
        Some(a) if a == "start" => {}
        _ => {
            return Err(invalid(
                "action must be status, check, compose, geometry, survey, start or stop",
            ));
        }
    }
    let mut config = incursion_options(p)?;
    if matches!(
        app.expedition.status()["state"].as_str(),
        Some("building" | "driving")
    ) {
        return Err(err(
            code::REFUSED,
            "Stop Falls Road before starting Incursion",
        ));
    }
    let (endpoint, paused) = super::preview::paired(app)?;
    if paused {
        return Err(err(
            code::REFUSED,
            "Resume the paired game before starting Incursion",
        ));
    }
    config.run_id = crate::app::chat_session::new_session_id();
    config.dir = app
        .data_root()
        .join("director")
        .join("incursion")
        .join(&config.run_id);
    if p["source"] == "rush" {
        let door = app
            .incursion_door
            .clone()
            .ok_or_else(|| err(code::REFUSED, "No ick listener"))?;
        let socket = door
            .path(&config.run_id)
            .map_err(|e| err(code::REFUSED, e))?;
        app.director.check_account(system_runner());
        let probe = app.director.account().ok_or_else(|| {
            err(
                code::REFUSED,
                "Checking Rush accounts. Retry start when ready.",
            )
        })?;
        pick_agent(&probe, Some("codex")).map_err(|e| err(code::REFUSED, e))?;
        let rush = probe.rush.clone().map_err(|e| err(code::REFUSED, e))?;
        config.brain = Some(crate::director::live::BrainSource::new(
            crate::director::live::RushBrains { socket, rush, door },
        ));
    }
    app.incursion
        .start(endpoint, config)
        .map_err(|e| err(code::REFUSED, e))
}

fn incursion_options(p: &Value) -> Result<crate::director::live::Config, RpcError> {
    let (scripted, neural_seed) = match p["source"].as_str() {
        Some("neural") => {
            let seed = p["seed"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| invalid("neural needs an integer seed from 0 through 4294967295"))?;
            (false, Some(seed))
        }
        Some("rush" | "scripted") if p.get("seed").is_some() => {
            return Err(invalid("only source neural accepts a seed"));
        }
        Some("rush") => (false, None),
        Some("scripted") => (true, None),
        _ => return Err(invalid("start needs source neural, rush or scripted")),
    };
    let observe_only = match p.get("observe_only") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid("observe_only must be a boolean")),
    };
    let native = match p.get("population") {
        None => false,
        Some(pop)
            if pop == "native"
                && neural_seed.is_some()
                && p.get("traversal").is_none()
                && !observe_only =>
        {
            true
        }
        Some(_) => {
            return Err(invalid(
                "population must be native with source neural and no traversal or observation override",
            ));
        }
    };
    let traversal = match p.get("traversal") {
        None => neural_seed.is_some(),
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid("traversal must be a boolean")),
    };
    if neural_seed.is_some() && !traversal {
        return Err(invalid("neural requires traversal"));
    }
    if traversal && observe_only {
        return Err(invalid("traversal needs live play, omit observe_only"));
    }
    Ok(crate::director::live::Config {
        native,
        observe_only,
        traversal,
        scripted,
        neural_seed,
        ..Default::default()
    })
}

fn expedition(app: &mut App, p: &Value) -> Reply {
    let action = match p.get("action") {
        None => "status",
        Some(Value::String(action)) => action.as_str(),
        _ => return Err(invalid("action must be status, check, start or stop")),
    };
    match action {
        "status" => Ok(app.expedition.status()),
        "check" => crate::director::expedition::check().map_err(|e| err(code::FAILED, e)),
        "start" => {
            if app.incursion.running() {
                return Err(err(code::REFUSED, "Stop Incursion before starting Falls Road"));
            }
            let (endpoint, _) = super::preview::paired(app)?;
            app.expedition.start(endpoint).map_err(|e| err(code::REFUSED, e))
        }
        "stop" => Ok(app.expedition.stop()),
        _ => Err(invalid("action must be status, check, start or stop")),
    }
}

fn runs_dir(app: &App) -> PathBuf {
    app.data_root().join("director").join("runs")
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

/// `director.replay`: reads the trace (and the frames file), writes the
/// page to `out`; nothing else on disk changes.
fn replay(p: &Value) -> Reply {
    let path = |k: &str| -> Result<Option<PathBuf>, RpcError> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if !s.is_empty() => Ok(Some(PathBuf::from(s))),
            Some(_) => Err(invalid(format!("{k}: a path"))),
        }
    };
    let trace = path("trace")?.ok_or_else(|| invalid("trace: a director-trace/1 file"))?;
    let out = path("out")?.ok_or_else(|| invalid("out: the page to write"))?;
    let video = path("video")?;
    let frames = path("frames")?;
    let start_tick = match p.get("video_start_tick") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| invalid("video_start_tick: a whole number of ticks"))?,
        ),
    };
    let fps = match p.get("video_fps") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|f| f.is_finite() && *f > 0.0)
                .ok_or_else(|| invalid("video_fps: a number above 0"))? as f32,
        ),
    };
    if video.is_none() && (frames.is_some() || start_tick.is_some() || fps.is_some()) {
        return Err(invalid("frames, video_start_tick and video_fps need video"));
    }
    let text = std::fs::read_to_string(&trace)
        .map_err(|e| invalid(format!("trace: {}: {e}", trace.display())))?;
    let frames = match frames {
        None => None,
        Some(f) => {
            let text = std::fs::read_to_string(&f)
                .map_err(|e| invalid(format!("frames: {}: {e}", f.display())))?;
            Some(read_frames(&text).map_err(|e| invalid(format!("{}: {e}", f.display())))?)
        }
    };
    let video = video.map(|v| replay::Video {
        href: relative(&out, &v),
        frames,
        start_tick,
        fps,
    });
    let made = replay::render(&text, video.as_ref())
        .map_err(|e| invalid(format!("{}: {e}", trace.display())))?;
    std::fs::write(&out, &made.html)
        .map_err(|e| err(code::FAILED, format!("write {}: {e}", out.display())))?;
    Ok(json!({
        "out": out.display().to_string(),
        "cards": made.cards,
        "decisions": made.decisions,
        "bytes": made.html.len(),
    }))
}

/// `director.places`: the bank of a map, with which of its places are open.
fn place_list(app: &App, p: &Value) -> Reply {
    let run = app.director.places_open();
    let named = match p.get("map") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err(invalid("map: a map name")),
    };
    let map = named
        .clone()
        .or_else(|| run.as_ref().and_then(|(m, _)| m.clone()))
        .ok_or_else(|| invalid("map: name a map (no run is on, or its game gave no map name)"))?;
    let open: Vec<String> = match &run {
        Some((Some(m), open)) if m.eq_ignore_ascii_case(&map) => open.clone(),
        _ => Vec::new(),
    };
    let list: Vec<Value> = places::for_map(&map)
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "note": p.note,
                "cells": p.cells(),
                "open": open.contains(&p.id),
            })
        })
        .collect();
    Ok(json!({ "map": map, "places": list }))
}

/// `director.terrain`: builds the spec; with `apply` it asks the paired
/// game for its epoch and ground and sends the patches
/// (`director/terrain.rs`).
fn build_terrain(app: &App, p: &Value) -> Reply {
    let spec: Spec = serde_json::from_value(
        p.get("spec")
            .cloned()
            .ok_or_else(|| invalid("spec: the terrain to build"))?,
    )
    .map_err(|e| invalid(format!("spec: {e}")))?;
    let prefix = match p.get("prefix") {
        None | Some(Value::Null) => "terrain".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(_) => return Err(invalid("prefix: a string")),
    };
    let apply = match p.get("apply") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or_else(|| invalid("apply: true or false"))?,
    };
    let fail = |f: Fail| match f {
        Fail::Invalid(e) => invalid(e),
        Fail::Game(e) => err(code::REFUSED, e),
    };
    if !apply {
        return terrain::run(None, &spec, &prefix).map_err(fail);
    }
    // A spec that cannot be built is refused before any game is asked.
    terrain::validate(&spec, &prefix).map_err(invalid)?;
    // The Director's session meets the gate's clear and cell checks, on the
    // run's own link (`director/run.rs`, `Core::terrain`).
    if from_director() {
        return app.director.terrain(spec, prefix).map_err(fail);
    }
    let (endpoint, _paused) = super::preview::paired(app)?;
    let mut link = ClientLink::connect(&endpoint).map_err(|e| err(code::REFUSED, e))?;
    terrain::run(Some(&mut link), &spec, &prefix).map_err(fail)
}

/// `director.site`: builds the spec; with `apply` it asks the paired game
/// for its epoch and ground and sends the instances (`director/site.rs`).
fn build_site(app: &App, p: &Value) -> Reply {
    let spec: site::Spec = serde_json::from_value(
        p.get("spec")
            .cloned()
            .ok_or_else(|| invalid("spec: the site to build"))?,
    )
    .map_err(|e| invalid(format!("spec: {e}")))?;
    let prefix = match p.get("prefix") {
        None | Some(Value::Null) => "site".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(_) => return Err(invalid("prefix: a string")),
    };
    let apply = match p.get("apply") {
        None | Some(Value::Null) => false,
        Some(v) => v.as_bool().ok_or_else(|| invalid("apply: true or false"))?,
    };
    let fail = |f: Fail| match f {
        Fail::Invalid(e) => invalid(e),
        Fail::Game(e) => err(code::REFUSED, e),
    };
    if !apply {
        return site::run(None, &spec, &prefix).map_err(fail);
    }
    // A spec that cannot be built is refused before any game is asked.
    site::validate(&spec, &prefix).map_err(invalid)?;
    let (endpoint, _paused) = super::preview::paired(app)?;
    let mut link = ClientLink::connect(&endpoint).map_err(|e| err(code::REFUSED, e))?;
    site::run(Some(&mut link), &spec, &prefix).map_err(fail)
}

/// An optional string param.
fn opt_text(p: &Value, k: &str) -> Result<Option<String>, RpcError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid(format!("{k}: a string"))),
    }
}

/// An optional boolean param, false when absent.
fn opt_flag(p: &Value, k: &str) -> Result<bool, RpcError> {
    match p.get(k) {
        None | Some(Value::Null) => Ok(false),
        Some(v) => v.as_bool().ok_or_else(|| invalid(format!("{k}: true or false"))),
    }
}

/// `director.templates`: lists the bank, gives one template whole, or
/// checks one or all (`director/templates.rs`). It reads the bank only.
fn template_bank(p: &Value) -> Reply {
    let id = opt_text(p, "id")?;
    let check = opt_flag(p, "check")?;
    // A draft: a template given whole is checked as written, bank or no bank.
    if let Some(draft) = p.get("template").filter(|v| !v.is_null()) {
        let draft: templates::Template = serde_json::from_value(draft.clone())
            .map_err(|e| invalid(format!("template: {e}")))?;
        let row = templates::check(&draft, &templates::roles_for(""));
        let ok = usize::from(row.ok());
        return Ok(json!({ "checks": [row.to_json()], "ok": ok, "failed": 1 - ok }));
    }
    let bank = templates::load();
    let named = match &id {
        Some(id) => Some(
            bank.iter()
                .find(|(_, t)| &t.id == id)
                .ok_or_else(|| invalid(format!("id: no template named {id} (director.templates lists them)")))?,
        ),
        None => None,
    };
    if check {
        let roles = templates::roles_for("");
        let rows: Vec<templates::Check> = match named {
            Some((_, t)) => vec![templates::check(t, &roles)],
            None => bank.iter().map(|(_, t)| templates::check(t, &roles)).collect(),
        };
        let ok = rows.iter().filter(|c| c.ok()).count();
        return Ok(json!({
            "checks": rows.iter().map(templates::Check::to_json).collect::<Vec<_>>(),
            "ok": ok,
            "failed": rows.len() - ok,
        }));
    }
    if let Some((theme, t)) = named {
        let template = serde_json::to_value(t).map_err(|e| err(code::FAILED, e.to_string()))?;
        return Ok(json!({ "theme": theme, "template": template }));
    }
    let list: Vec<Value> = bank
        .iter()
        .map(|(theme, t)| {
            json!({
                "id": t.id,
                "name": t.name,
                "theme": theme,
                "kind": t.kind.name(),
                "faction": t.faction,
                "cells": t.footprint.cells,
                "pitch": t.pitch,
                "order": t.order_text(),
            })
        })
        .collect();
    Ok(json!({ "templates": list }))
}

/// `director.template`: instantiates a template with the paired game's map
/// roles and builds it; with `apply` sends the terrain, then each site
/// (`director/templates.rs`).
fn stamp_template(app: &App, p: &Value) -> Reply {
    let id = opt_text(p, "id")?.ok_or_else(|| invalid("id: the template to stamp"))?;
    let cell: [i32; 2] = serde_json::from_value(
        p.get("cell").cloned().ok_or_else(|| invalid("cell: [i, j], the lattice cell for the south-west corner"))?,
    )
    .map_err(|e| invalid(format!("cell: [i, j] whole numbers ({e})")))?;
    let z = match p.get("z") {
        None | Some(Value::Null) => 0.0,
        Some(v) => v
            .as_f64()
            .filter(|z| z.is_finite())
            .ok_or_else(|| invalid("z: a number"))? as f32,
    };
    let prefix = opt_text(p, "prefix")?.unwrap_or_else(|| id.clone());
    let apply = opt_flag(p, "apply")?;
    let (_, template) = templates::find(&id)
        .ok_or_else(|| invalid(format!("id: no template named {id} (director.templates lists them)")))?;
    let fail = |f: Fail| match f {
        Fail::Invalid(e) => invalid(e),
        Fail::Game(e) => err(code::REFUSED, e),
    };

    // The paired game gives the map's roles; with none the default roles.
    let mut link = match super::preview::paired(app) {
        Ok((endpoint, _paused)) => match ClientLink::connect(&endpoint) {
            Ok(l) => Some(l),
            Err(e) if apply => return Err(err(code::REFUSED, e)),
            Err(_) => None,
        },
        Err(e) if apply => return Err(e),
        Err(_) => None,
    };
    let map = link
        .as_mut()
        .filter(|l| l.has("edit.map"))
        .and_then(|l| l.call("edit.map", json!({})).ok())
        .and_then(|v| v["name"].as_str().map(str::to_owned));
    let roles = templates::roles_for(map.as_deref().unwrap_or(""));
    let stamp = templates::instantiate(&template, cell, z, &roles).map_err(invalid)?;

    // Everything is built before anything is sent.
    let site_prefix = |site: &str| format!("{prefix}.{site}");
    terrain::validate(&stamp.terrain, &prefix).map_err(invalid)?;
    for (site_id, spec) in &stamp.sites {
        site::validate(spec, &site_prefix(site_id)).map_err(|e| invalid(format!("sites.{site_id}: {e}")))?;
    }
    let mut ground = terrain::run(None, &stamp.terrain, &prefix).map_err(fail)?;
    let mut sites = Vec::with_capacity(stamp.sites.len());
    for (site_id, spec) in &stamp.sites {
        let mut v = site::run(None, spec, &site_prefix(site_id)).map_err(fail)?;
        v["id"] = json!(site_id);
        sites.push(v);
    }
    if apply {
        let link = link.as_mut().ok_or_else(|| err(code::REFUSED, "the paired game could not be reached"))?;
        ground = terrain::run(Some(&mut *link), &stamp.terrain, &prefix).map_err(fail)?;
        for (v, (site_id, spec)) in sites.iter_mut().zip(&stamp.sites) {
            *v = site::run(Some(&mut *link), spec, &site_prefix(site_id)).map_err(|f| {
                let mut e = fail(f);
                e.message = format!("sites.{site_id}: {} (the terrain and the sites before it were applied)", e.message);
                e
            })?;
            v["id"] = json!(site_id);
        }
    }
    Ok(json!({ "terrain": ground, "sites": sites }))
}

/// A frames file: one `{frame, tick}` line a video frame, sorted.
fn read_frames(text: &str) -> Result<Vec<(u32, u32)>, String> {
    let mut frames = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: Value =
            serde_json::from_str(line).map_err(|e| format!("line {}: not JSON: {e}", i + 1))?;
        let n = |k: &str| {
            row.get(k)
                .and_then(Value::as_f64)
                .filter(|x| *x >= 0.0 && *x <= f64::from(u32::MAX))
                .map(|x| x as u32)
                .ok_or_else(|| format!("line {}: `{k}` is not a whole number", i + 1))
        };
        frames.push((n("frame")?, n("tick")?));
    }
    frames.sort_unstable();
    Ok(frames)
}

/// `to` as a path from the directory of `from`, with `/` separators, both
/// made absolute and tidied of `.` and `..` first (as Python's `relpath`).
fn relative(from: &Path, to: &Path) -> String {
    fn parts(p: &Path) -> Vec<std::ffi::OsString> {
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        let mut out: Vec<std::ffi::OsString> = Vec::new();
        for c in abs.components() {
            match c {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir | std::path::Component::RootDir => {}
                other => out.push(other.as_os_str().to_owned()),
            }
        }
        out
    }
    let mut dir = parts(from);
    dir.pop();
    let to = parts(to);
    let same = dir.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = vec!["..".to_owned(); dir.len() - same];
    out.extend(to[same..].iter().map(|c| c.to_string_lossy().into_owned()));
    out.join("/")
}

fn start(app: &mut App, p: &Value) -> Reply {
    let source = p
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("source: off, policy, rush or scripted"))?;
    let mode =
        Mode::parse(source).ok_or_else(|| invalid("source: off, policy, rush or scripted"))?;
    let number = |k: &str, lo: f64, hi: f64, default: f64| -> Result<f64, RpcError> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => v
                .as_f64()
                .filter(|n| (lo..=hi).contains(n))
                .ok_or_else(|| invalid(format!("{k}: a number from {lo} to {hi}"))),
        }
    };
    let text = |k: &str, what: &str| -> Result<Option<String>, RpcError> {
        match p.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_str()
                .map(|s| Some(s.to_owned()))
                .ok_or_else(|| invalid(format!("{k}: {what}"))),
        }
    };
    let max_turns = number("max_turns", 1.0, 400.0, 150.0)?.round() as u16;
    let cadence_s = number("cadence_s", 5.0, 60.0, 15.0)?.round() as u16;
    let mut agent = text("agent", "claude or codex")?;
    if agent
        .as_deref()
        .is_some_and(|a| !matches!(a, "claude" | "codex"))
    {
        return Err(invalid("agent: claude or codex"));
    }
    let mut model = text("model", "a model name")?;
    let mut effort = text("effort", "an effort")?;
    let dry_run = match p.get("dry_run") {
        None | Some(Value::Null) => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| invalid("dry_run: true or false"))?,
    };
    let plan = text("plan", "a plan id")?;
    let replies: Vec<ModelReply> = match p.get("replies") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) if mode == Mode::Scripted => serde_json::from_value(v.clone())
            .map_err(|e| invalid(format!("replies: a list of replies: {e}")))?,
        Some(_) => return Err(invalid("replies: only a scripted run takes them")),
    };
    let (endpoint, _paused) = super::preview::paired(app)?;
    let seat = match mode {
        Mode::Rush => {
            let socket = app
                .director_socket()
                .map(Path::to_path_buf)
                .ok_or_else(|| {
                    err(
                        code::REFUSED,
                        "no director socket: ick was started with --no-listen",
                    )
                })?;
            app.director.check_account(system_runner());
            let probe = app.director.account().ok_or_else(|| {
                err(
                    code::REFUSED,
                    "the Rush account check is under way: call director.start again in a moment",
                )
            })?;
            let (harness, default) =
                pick_agent(&probe, agent.as_deref()).map_err(|e| err(code::REFUSED, e))?;
            agent = Some(harness.id().to_owned());
            model.get_or_insert_with(|| default.0.to_owned());
            effort.get_or_insert_with(|| default.1.to_owned());
            let rush = probe.rush.clone().map_err(|e| err(code::REFUSED, e))?;
            Some(Seat::Make(rush_maker(
                rush,
                harness,
                model.clone().unwrap_or_default(),
                effort.clone().unwrap_or_default(),
                socket,
                app.data_root().join("director"),
            )))
        }
        Mode::Scripted => Some(Seat::Make(scripted_maker(replies))),
        _ => None,
    };
    let opts = StartOpts {
        mode,
        plan,
        max_turns,
        cadence_s,
        dry_run,
        agent,
        model,
        effort,
        ..StartOpts::default()
    };
    let dir = runs_dir(app);
    app.director
        .start_seat(&endpoint, opts, seat, dir)
        .map_err(|e| err(code::REFUSED, e))
}

/// What the account check allows for a start: the agent to use and its
/// default model and effort, or the refusal. A named agent must be signed
/// in; with none named, Codex when it is signed in, else Claude.
fn pick_agent(
    probe: &Probe,
    named: Option<&str>,
) -> Result<(Harness, (&'static str, &'static str)), String> {
    probe.rush.as_ref().map_err(Clone::clone)?;
    if !probe.current {
        let found = probe
            .version
            .as_ref()
            .map_or_else(|| "its version is not readable".to_owned(), |v| v.show());
        return Err(format!(
            "this Rush is too old for the Director ({found}): update it to {} or newer",
            crate::app::rush_bin::Version::min_director().show()
        ));
    }
    let Accounts { claude, codex } = probe.accounts;
    let harness = match named {
        Some("codex") if codex => Harness::Codex,
        Some("claude") if claude => Harness::Claude,
        Some(other) => {
            return Err(format!(
                "{other} is not signed in to Rush (rush spawn {other} ...)"
            ));
        }
        None if codex => Harness::Codex,
        None if claude => Harness::Claude,
        None => {
            return Err("no account is signed in to Rush: sign in to Codex or Claude".to_owned());
        }
    };
    let default = match harness {
        Harness::Codex => CODEX_DEFAULT,
        Harness::Claude => CLAUDE_DEFAULT,
    };
    Ok((harness, default))
}

/// Builds the Rush session on the brain's thread: stops what an earlier
/// Studio left running, then starts this run's session.
fn rush_maker(
    rush: PathBuf,
    agent: Harness,
    model: String,
    effort: String,
    socket: PathBuf,
    dir: PathBuf,
) -> crate::director::run::MakeBrain {
    Box::new(move |ctx: &BrainCtx| {
        let run = system_runner();
        let env = path_env(&rush);
        stop_leftovers(&run, &rush, &env);
        let editor = std::env::current_exe().map_err(|e| BrainError::Send(e.to_string()))?;
        let spec = StartSpec {
            run_id: ctx.run_id.clone(),
            agent,
            model,
            effort,
            socket,
            editor,
            dir,
            catalogue: ctx.catalogue.clone(),
            plan: ctx.plan.clone(),
            places: ctx.places.clone(),
        };
        let brain = RushBrain::start(rush, run, spec)?;
        let session = brain.session();
        Ok(Made {
            brain: Box::new(brain),
            session: Some(session),
        })
    })
}

/// Stops every session an earlier Studio left running with the Director's
/// mark (`rush session list --meta studio=director`). A session that is
/// already stopped is left alone.
fn stop_leftovers(run: &Runner, rush: &Path, env: &[(String, String)]) {
    let Ok((true, out)) = run(&Invocation::new(rush, list_args("studio=director"), env)) else {
        return;
    };
    let Ok(list) = serde_json::from_str::<Value>(&out) else {
        return;
    };
    let rows = list
        .as_array()
        .or_else(|| list["sessions"].as_array())
        .cloned()
        .unwrap_or_default();
    for row in rows {
        let Some(id) = row["id"].as_str().or_else(|| row["sessionId"].as_str()) else {
            continue;
        };
        if matches!(row["state"].as_str(), Some("stopped")) {
            continue;
        }
        let _ = run(&Invocation::new(rush, stop_args(id), env));
    }
}

/// A brain that plays `replies`, one for each push, as the Director's
/// socket would: each one is a `director.act` call of the run, then the turn
/// ends. A push with no reply left is an empty turn.
fn scripted_maker(replies: Vec<ModelReply>) -> crate::director::run::MakeBrain {
    Box::new(move |ctx: &BrainCtx| {
        let (run, port) = (ctx.run_id.clone(), ctx.acts.clone());
        let mut replies = replies.into_iter();
        Ok(Made {
            brain: Box::new(Scripted::new(move |_| {
                let Some(r) = replies.next() else {
                    return vec![BrainEvent::TurnEnded {
                        reply: String::new(),
                    }];
                };
                if let Some(port) = &port {
                    let _ = port.act(&run, r.actions, Some(r.why.clone()));
                }
                vec![BrainEvent::TurnEnded { reply: r.why }]
            })),
            session: None,
        })
    })
}

fn decisions(app: &App, p: &Value) -> Reply {
    let since = match p.get("since") {
        None | Some(Value::Null) => 0,
        Some(v) => v.as_u64().ok_or_else(|| invalid("since: a decision id"))?,
    };
    let limit = match p.get("limit") {
        None | Some(Value::Null) => 20,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=100).contains(n))
            .ok_or_else(|| invalid("limit: 1 to 100"))?,
    };
    Ok(app
        .director
        .decisions(u32::try_from(since).unwrap_or(u32::MAX), limit as usize))
}

fn act(app: &App, p: &Value) -> Reply {
    let on = app.director.snapshot().run;
    let asked = p.get("run").and_then(Value::as_str);
    let director = from_director();
    match (asked, on) {
        (_, None) => return Err(err(code::REFUSED, "no run is on")),
        (Some(asked), Some(on)) if asked != on => {
            return Err(err(
                code::REFUSED,
                format!("run {asked} is not the run on ({on})"),
            ));
        }
        (None, Some(on)) if director => {
            return Err(err(
                code::REFUSED,
                format!("run is required from the Director's session: this run is {on}"),
            ));
        }
        _ => {}
    }
    let actions: Vec<Action> =
        serde_json::from_value(p.get("actions").cloned().unwrap_or_default())
            .map_err(|e| invalid(format!("actions: a list of actions: {e}")))?;
    let why = p.get("why").and_then(Value::as_str).map(str::to_owned);
    let source = if director {
        Source::Rush
    } else {
        Source::Manual
    };
    app.director
        .act(asked.map(str::to_owned), actions, why, source)
        .map_err(|e| err(code::REFUSED, e))
}

fn rate(app: &App, p: &Value) -> Reply {
    let mut params = p.clone();
    if params.get("run").is_none_or(Value::is_null) {
        let run = app
            .director
            .last_run()
            .ok_or_else(|| err(code::REFUSED, "no run to rate (run: a run id)"))?;
        params["run"] = json!(run);
    }
    trace::rate(&runs_dir(app), &params).map_err(invalid)
}

fn status(app: &App) -> Value {
    let paired = app
        .pairing
        .published
        .as_ref()
        .is_some_and(|v| v["state"] == "connected");
    let mut v = app.director.status();
    if v["state"].is_null() {
        v["state"] = json!(State::Idle);
    }
    let on = v["state"] != "idle";
    // The run's own reads say what the game is; with none on, the game is
    // not asked (the API thread never waits on it).
    v["game"] = if on {
        json!({ "paired": paired, "firefight": true, "role": "host" })
    } else {
        json!({ "paired": paired, "firefight": false })
    };
    v["account"] = account(app);
    v
}

/// `director.status`'s `account`: what the Rush account check found, the
/// agent, model and session of the run on, and the director socket. Starts
/// the check on a thread when it is stale (Studio is listening) and never
/// waits for it: until the first answer the state is `checking`.
fn account(app: &App) -> Value {
    let socket = app.director_socket().map(|p| p.display().to_string());
    if socket.is_some() || app.incursion_door.is_some() {
        app.director.check_account(system_runner());
    }
    let mut v = account_of(app.director.account().as_ref());
    v["socket"] = json!(socket);
    let (agent, model, session) = app.director.brain_info();
    for (k, x) in [("agent", agent), ("model", model), ("session", session)] {
        if let Some(x) = x {
            v[k] = json!(x);
        }
    }
    v
}

/// The account's state and fields from a check's answer.
fn account_of(probe: Option<&Probe>) -> Value {
    let Some(probe) = probe else {
        return json!({ "state": "checking", "claude": false, "codex": false });
    };
    let state = match (&probe.rush, probe.current, probe.accounts.any()) {
        (Err(_), _, _) => "no_rush",
        (Ok(_), false, _) => "old_rush",
        (Ok(_), true, true) => "ready",
        (Ok(_), true, false) => "signed_out",
    };
    let mut v = json!({
        "state": state,
        "claude": probe.accounts.claude,
        "codex": probe.accounts.codex,
    });
    match &probe.rush {
        Ok(path) => v["rush"] = json!(path.display().to_string()),
        Err(why) => v["why"] = json!(why),
    }
    if let Some(version) = &probe.version {
        v["version"] = json!(version.show());
    }
    v
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::app::rush_bin::Version;

    #[test]
    fn incursion_geometry_is_offline_and_strict() {
        let mut app = App::new();
        for p in [
            json!({"action":"geometry"}),
            json!({"action":"geometry","index":-1}),
            json!({"action":"geometry","index":1.5}),
            json!({"action":"geometry","index":5}),
            json!({"action":"geometry","index":0,"design":{}}),
            json!({"action":"geometry","index":1,"design":null}),
            json!({"action":"geometry","index":1,"design":[]}),
            json!({"action":"geometry","index":1,"design":{"kind":"unknown"}}),
            json!({"action":"geometry","index":1,"design":{"at":[1,2,3]}}),
            json!({"action":"geometry","index":1,"design":{"shape":[0,1,2,3,4,5,6]}}),
            json!({"action":"geometry","index":1,"design":{"shape":[0,1,2,3,4,5,6,256]}}),
            json!({"action":"geometry","index":1,"design":{"shape":[0,1,2,3,4,5,6,7],"section":[0,1]}}),
            json!({"action":"geometry","index":1,"design":{"section":[0,1,2]}}),
            json!({"action":"geometry","index":1,"out":"map.json"}),
            json!({"action":"geometry","index":0,"model":{}}),
            json!({"action":"geometry","index":1,"model":null}),
            json!({"action":"check","preferences":[]}),
            json!({"action":"check","all":true,"preferences":[]}),
            json!({"action":"check","all":true,"model":{}}),
            json!({"action":"status","model":{}}),
            json!({"action":"start","source":"scripted","preferences":[]}),
            json!({"action":"start","source":"scripted","native":true}),
            json!({"action":"start","source":"scripted","traversal":1}),
            json!({"action":"start","source":"scripted","traversal":true,"observe_only":true}),
            json!({"action":"status","traversal":true}),
        ] {
            assert_eq!(incursion(&mut app, &p).unwrap_err().code, code::INVALID_PARAMS, "{p}");
        }
        let canyon = incursion(&mut app, &json!({"action":"geometry","index":0})).unwrap();
        assert_eq!(canyon["report"]["index"], 0);
        assert_eq!(canyon["patches"].as_array().unwrap().len() as u64, canyon["report"]["patches"]);
        assert!(canyon["patches"][0]["heights"].is_string());
        assert!(canyon["instances"][0]["hulls"][0]["faces"][0]["ring"].is_array());
        assert_eq!(app.incursion.status()["state"], "idle");
    }

    #[test]
    fn incursion_neural_requires_seeded_live_traversal() {
        let mut app = App::new();
        for p in [
            json!({"action":"start","source":"neural"}),
            json!({"action":"start","source":"neural","seed":-1}),
            json!({"action":"start","source":"neural","seed":1.5}),
            json!({"action":"start","source":"neural","seed":4294967296u64}),
            json!({"action":"start","source":"neural","seed":42,"traversal":null}),
            json!({"action":"start","source":"neural","seed":42,"traversal":false}),
            json!({"action":"start","source":"neural","seed":42,"observe_only":true}),
            json!({"action":"start","source":"neural","seed":42,"signals":[]}),
            json!({"action":"start","source":"neural","seed":42,"native":true}),
            json!({"action":"start","source":"rush","seed":42}),
            json!({"action":"start","source":"scripted","seed":42}),
        ] {
            assert_eq!(
                incursion(&mut app, &p).unwrap_err().code,
                code::INVALID_PARAMS,
                "{p}"
            );
        }
        let mut native =
            json!({"action":"start","source":"neural","seed":42,"population":"native"});
        let cfg = incursion_options(&native).unwrap();
        assert!(cfg.native && cfg.traversal && !cfg.scripted && !cfg.observe_only);
        assert_eq!(
            incursion(&mut app, &native).unwrap_err().code,
            code::REFUSED
        );
        for value in [json!(false), json!(true)] {
            native["traversal"] = value;
            assert!(incursion_options(&native).is_err());
        }
        assert!(incursion_options(&json!({"source":"scripted","population":"native"})).is_err());
        assert!(
            incursion_options(&json!({"source":"neural","seed":42,"population":"bots"})).is_err()
        );
        for seed in [0, u32::MAX] {
            let mut start = json!({"action":"start","source":"neural","seed":seed});
            if seed != 0 {
                start["traversal"] = json!(true);
            }
            let config = incursion_options(&start).unwrap();
            assert_eq!(config.neural_seed, Some(seed));
            assert!(config.traversal && !config.observe_only && !config.scripted);
            assert_eq!(incursion(&mut app, &start).unwrap_err().code, code::REFUSED);
        }
        for source in ["rush", "scripted"] {
            let config = incursion_options(&json!({"source":source})).unwrap();
            assert_eq!(config.scripted, source == "scripted");
            assert!(!config.traversal && !config.observe_only && config.neural_seed.is_none());
        }
        assert!(app.director.account().is_none());
        assert!(!app.incursion.running());
    }

    fn valley_request() -> Value {
        json!({"action":"survey","survey":{
            "format":"incursion.valley/1","seed":42,
            "places":[
                {"id":"intake", "at":[-20,7,0]},
                {"id":"relay", "at":[20,7,0]},
                {"id":"gauge", "at":[0,5,120]},
                {"id":"reserve", "at":[-20,7,3.048]},
                {"id":"uplink", "at":[60,10,90]},
                {"id":"vault", "at":[60,9,30]},
                {"id":"ruin", "at":[-60,7,90]}
            ],
            "routes":[
                {"to":"gauge", "points":[[0,7,0],[-20,7,0],[-20,7,90],[0,5,120]]},
                {"to":"gauge", "points":[[0,7,0],[20,7,30],[20,7,90],[0,5,120]]},
                {"to":"reserve", "points":[[-20,7,0],[-20,7,3.048]]},
                {"to":"uplink", "points":[[20,7,90],[60,10,90]]},
                {"to":"vault", "points":[[20,7,30],[60,9,30]]},
                {"to":"ruin", "points":[[-20,7,90],[-60,7,90]]}
            ],
            "walk_cells":[[-20,0,7,7,7,7]]
        }})
    }

    #[test]
    fn incursion_survey_measures_reference_and_local_floors_offline() {
        let mut app = App::new();
        let reply = incursion(&mut app, &valley_request()).unwrap();
        assert_eq!(reply["scope"], "offline");
        assert_eq!(reply["index"], 1);
        assert_eq!(reply["status"], "conflicts");
        assert_eq!(reply["sites"][0]["world"], reply["base"]["native_corridor"]["start"]);
        assert!(reply["sites"][0]["walk_blocker"].is_null());
        assert!(reply["sites"][0]["native_blocker"].is_null());
        assert!(reply["sites"][1]["native_blocker"].is_string());
        assert_eq!(reply["sites"][3]["world"], json!([320.,48.,-4.]));
        assert!(reply["routes"][2]["walk_blocker"].is_null());
        assert_eq!(reply["routes"][2]["max_walk_grade_deg"], 0.);
        assert_eq!(reply["counts"]["patches"], 96);
        assert_eq!(reply["walk_mesh"]["status"], "missing_sites");
        assert_eq!(reply["walk_mesh"]["supported_sites"], 1);
        assert_eq!(app.incursion.status()["state"], "idle");
    }

    #[test]
    fn incursion_survey_rejects_malformed_input_before_solving() {
        let mut app = App::new();
        for (path, value) in [
            ("/survey/format", json!("incursion.valley/2")),
            ("/survey/seed", json!(-1)),
            ("/survey/places/0/id", json!("relay")),
            ("/survey/places/1/at/0", json!(-20)),
            ("/survey/routes/1/to", json!("alien")),
            ("/survey/routes/2/points/0/0", json!(10)),
            ("/survey/routes/3/points/1/1", json!(251)),
            ("/survey/routes/3/points", json!(vec![[1,2,3];257])),
            ("/survey/walk_cells", json!([])),
            ("/survey/walk_cells/0", json!([0,1,2])),
        ] {
            let mut p = valley_request();
            *p.pointer_mut(path).unwrap() = value;
            assert_eq!(incursion(&mut app, &p).unwrap_err().code, code::INVALID_PARAMS, "{path}");
        }
        for (field, value) in [("index", json!(0)), ("design", json!({}))] {
            let mut p = valley_request();
            p[field] = value;
            assert_eq!(incursion(&mut app, &p).unwrap_err().code, code::INVALID_PARAMS);
        }
    }

    #[test]
    fn incursion_compose_rejects_bad_evidence_before_pairing() {
        let mut app = App::new();
        let row = json!([0.5, 0.5, 0, 0, 0, 0]);
        for p in [
            json!({"action":"compose","signals":[row]}),
            json!({"action":"compose","seed":4294967296u64,"signals":[row]}),
            json!({"action":"compose","seed":42}),
            json!({"action":"compose","seed":42,"signals":[]}),
            json!({"action":"compose","seed":42,"signals":[row,row,row,row,row]}),
            json!({"action":"compose","seed":42,"signals":[[0,0,0,0,0]]}),
            json!({"action":"compose","seed":42,"signals":[[0,0,0,0,0,1.1]]}),
            json!({"action":"compose","seed":42,"signals":[[0,0,0,0,-0.1,0]]}),
            json!({"action":"compose","seed":42,"signals":[[0,0,null,0,0,0]]}),
            json!({"action":"compose","seed":42,"signals":[row],"source":"rush"}),
        ] {
            assert_eq!(
                incursion(&mut app, &p).unwrap_err().code,
                code::INVALID_PARAMS,
                "{p}"
            );
        }
    }

    #[test]
    fn incursion_compose_replays_checked_geometry_offline() {
        let mut app = App::new();
        let p = json!({
            "action":"compose","seed":42,
            "signals":[[1,1,0,0,0,0],[0,0,1,0,1,1]]
        });
        let reply = incursion(&mut app, &p).unwrap();
        assert_eq!(reply["source"], "neural");
        assert_eq!(reply["seed"], 42);
        assert_eq!(reply["traversal"], true);
        let journey = reply["journey"].as_array().unwrap();
        assert_eq!(journey.len(), 2);
        for (i, row) in journey.iter().enumerate() {
            assert_eq!(row["index"], i + 1);
            assert_eq!(row["seam_checked"], true);
            let design = &row["plan"]["design"];
            assert_eq!(design["shape"].as_array().unwrap().len(), 8);
            let replay = incursion(
                &mut app,
                &json!({"action":"geometry","index":row["index"],"design":design}),
            )
            .unwrap();
            assert_eq!(&replay["report"]["design"], design);
            assert_eq!(replay["report"], row["report"]);
        }
        assert!(app.director.account().is_none());
        assert_eq!(app.incursion.status()["state"], "idle");
    }

    #[test]
    #[ignore = "full offline sweep of all 192 solved destinations"]
    fn incursion_sweep_exports_a_replayable_environment_model() {
        let mut app = App::new();
        let response = incursion(&mut app, &json!({"action":"check","all":true})).unwrap();
        let neural = &response["neural"];
        assert_eq!(response["sweep"]["checked"], 192);
        assert_eq!(neural["metrics"]["train_candidates"], 128);
        assert_eq!(neural["metrics"]["held_out_candidates"], 64);
        assert!(neural["metrics"]["cross"]["pairs"].as_u64().unwrap() > 0);
        assert_eq!(neural["metrics"]["slots"].as_array().unwrap().len(), 4);
        let terminal = &neural["metrics"]["slots"][3];
        assert!(terminal["train_unique"].as_u64().unwrap() <= 16);
        assert!(terminal["held_out_unique"].as_u64().unwrap() <= 8);
        let ranking = neural["ranking"].as_array().unwrap();
        assert_eq!(ranking.len(), 192);
        for (i, slot) in ranking.chunks_exact(48).enumerate() {
            assert!(slot.iter().all(|row| row["index"] == i + 1));
            assert!(slot.windows(2).all(|pair| {
                pair[0]["score"].as_f64().unwrap() >= pair[1]["score"].as_f64().unwrap()
            }));
            let best = slot.iter().map(|row| row["teacher"].as_f64().unwrap()).fold(0., f64::max);
            let regret = best - slot[0]["teacher"].as_f64().unwrap();
            assert_eq!(neural["metrics"]["slots"][i]["winner_regret"], regret);
        }
        let top = &ranking[0];
        let geometry = incursion(
            &mut app,
            &json!({
                "action":"geometry", "index":top["index"], "design":top["design"],
                "model":neural["model"]
            }),
        )
        .unwrap();
        assert_eq!(geometry["neural"]["features"], top["features"]);
        assert_eq!(geometry["neural"]["score"], top["score"]);
        assert_eq!(app.incursion.status()["state"], "idle");
    }

    fn probe(current: bool, claude: bool, codex: bool) -> Probe {
        Probe {
            rush: Ok(PathBuf::from("/x/rush")),
            version: Version::parse("rush 0.1.0-beta.48 (abc)"),
            current,
            accounts: Accounts { claude, codex },
        }
    }

    #[test]
    fn a_draft_template_is_checked_as_written() {
        let draft = |road: Value| {
            json!({"template": {
                "id": "draft", "name": "Draft", "kind": "region",
                "footprint": {"cells": [1, 1], "relief_wu": 4},
                "terrain": {
                    "seed": 1, "base": 2,
                    "features": [{"kind": "road", "points": road, "width": 8}],
                    "materials": {"flat": "role:ground.grass", "steep": "role:cliff.rock"}
                }
            }})
        };
        let got = template_bank(&draft(json!([[4, 16], [28, 16]]))).unwrap();
        assert_eq!((got["ok"].as_u64(), got["failed"].as_u64()), (Some(1), Some(0)), "{got}");
        assert_eq!(got["checks"][0]["id"], "draft");
        // A bend tighter than the road is wide is the builder's error, in the row.
        let got = template_bank(&draft(json!([[4, 16], [8, 16], [8, 20]]))).unwrap();
        assert_eq!((got["ok"].as_u64(), got["failed"].as_u64()), (Some(0), Some(1)), "{got}");
        // A draft that is not a template is refused naming the field.
        let e = template_bank(&json!({"template": {"id": "x"}})).unwrap_err();
        assert!(e.message.starts_with("template: "), "{}", e.message);
    }

    #[test]
    fn the_first_agent_is_codex_then_claude_and_a_named_one_must_be_signed_in() {
        let both = probe(true, true, true);
        assert_eq!(pick_agent(&both, None).unwrap().0, Harness::Codex);
        assert_eq!(
            pick_agent(&both, Some("claude")).unwrap().0,
            Harness::Claude
        );
        let only_claude = probe(true, true, false);
        assert_eq!(pick_agent(&only_claude, None).unwrap().0, Harness::Claude);
        let e = pick_agent(&only_claude, Some("codex")).unwrap_err();
        assert!(e.contains("codex is not signed in"), "{e}");
        let e = pick_agent(&probe(true, false, false), None).unwrap_err();
        assert!(e.contains("no account is signed in"), "{e}");
    }

    #[test]
    fn each_agent_has_its_default_model_and_effort() {
        let both = probe(true, true, true);
        assert_eq!(pick_agent(&both, None).unwrap().1, ("gpt-6-luna", "low"));
        assert_eq!(
            pick_agent(&both, Some("claude")).unwrap().1,
            ("haiku", "low")
        );
    }

    #[test]
    fn a_missing_or_old_rush_is_refused_with_its_reason() {
        let mut none = probe(true, true, true);
        none.rush = Err("no rush in /opt/homebrew/bin".to_owned());
        assert!(pick_agent(&none, None).unwrap_err().contains("no rush"));
        let old = probe(false, true, true);
        let e = pick_agent(&old, None).unwrap_err();
        assert!(e.contains("too old") && e.contains("0.1.0-beta.48"), "{e}");
    }

    #[test]
    fn the_account_states_are_the_checks_answers() {
        assert_eq!(account_of(None)["state"], "checking");
        let mut none = probe(true, true, true);
        none.rush = Err("no rush".to_owned());
        none.version = None;
        let v = account_of(Some(&none));
        assert_eq!(
            (v["state"].as_str(), v["why"].as_str()),
            (Some("no_rush"), Some("no rush"))
        );
        assert_eq!(
            account_of(Some(&probe(false, true, true)))["state"],
            "old_rush"
        );
        assert_eq!(
            account_of(Some(&probe(true, false, false)))["state"],
            "signed_out"
        );
        let ready = account_of(Some(&probe(true, false, true)));
        assert_eq!(ready["state"], "ready");
        assert_eq!(
            (ready["claude"] == true, ready["codex"] == true),
            (false, true)
        );
        assert_eq!(ready["version"], "0.1.0-beta.48");
        assert_eq!(ready["rush"], "/x/rush");
    }

    #[test]
    fn leftover_sessions_that_are_not_stopped_are_stopped() {
        let log: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let seen = log.clone();
        let run: Runner = Arc::new(move |inv: &Invocation| {
            seen.lock().unwrap().push(inv.args.clone());
            Ok(if inv.args[1] == "list" {
                (
                    true,
                    r#"[{"id":"aaaaaaaa","state":"idle"},{"id":"bbbbbbbb","state":"stopped"},
                       {"id":"cccccccc","state":"working"}]"#
                        .to_owned(),
                )
            } else {
                (true, "stopped".to_owned())
            })
        });
        stop_leftovers(&run, Path::new("/x/rush"), &[]);
        let calls = log.lock().unwrap().clone();
        assert_eq!(calls[0], list_args("studio=director"));
        assert_eq!(calls[1], stop_args("aaaaaaaa"));
        assert_eq!(calls[2], stop_args("cccccccc"));
        assert_eq!(calls.len(), 3);
    }

    #[test]
    fn a_list_that_fails_stops_nothing() {
        let log: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let seen = log.clone();
        let run: Runner = Arc::new(move |inv: &Invocation| {
            seen.lock().unwrap().push(inv.args.clone());
            Ok((false, "boom".to_owned()))
        });
        stop_leftovers(&run, Path::new("/x/rush"), &[]);
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn only_the_servers_wrapper_makes_a_call_the_directors() {
        assert!(!from_director());
        as_director(|| {
            assert!(from_director());
            as_director(|| assert!(from_director()));
            assert!(from_director());
        });
        assert!(!from_director());
    }

    #[test]
    fn the_directors_terrain_with_apply_needs_a_run() {
        let app = App::new();
        let p = json!({"spec": {"cells": [[0, 0]]}, "apply": true});
        let e = as_director(|| build_terrain(&app, &p)).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(e.message.contains("no run"), "{}", e.message);
        // The owner's call is unchanged: unpaired, it is refused for that.
        let e = build_terrain(&app, &p).unwrap_err();
        assert_eq!(e.code, code::REFUSED);
        assert!(!e.message.contains("no run"), "{}", e.message);
    }

    #[test]
    fn a_rush_start_asks_the_pairing_first() {
        let mut app = App::new();
        let p = json!({"source": "rush"});
        // Not paired first: the pairing refusal comes before the account's.
        assert!(start(&mut app, &p).is_err());
        assert!(app.director.account().is_none(), "no check ran");
    }
}
