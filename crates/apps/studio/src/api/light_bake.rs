//! `lighting.bake`, `.bake.result`, `.bake.cancel`, `.bake.reload`,
//! `lighting.recipe` and `.recipe.set` (docs/apps/studio/light-lens.md,
//! "Bake" and "Recipe"; docs/apps/studio/agent-api/agent-api-workspace.md):
//! the Environment tool's bake as a background job, its phases and outcome, the
//! paired game's `lighting.reload`, and the map's lightmap recipe. The
//! window's Bake row and recipe editor run the same `App` functions
//! (`app::light_bake`, `app::light_recipe`).
//!
//! Every bake, queue and recipe write is of a custom map only
//! (`app::light_bake::gate`): any other map is REFUSED with the reason.

use std::time::{Duration, Instant};

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::light_bake::{BakeAsk, Bsps, DEFAULT_TIER, MAX_WAIT_MS, Reload, TIERS};
use crate::app::light_queue::{self, DEFAULT_MEMORY, MEMORIES, Plan};

pub struct LightBakeApi;

const RESULT_SHAPE: &str = r#"{"id":"integer","map":"string","bsp":"integer|null","all":"boolean","tier":"string","state":"running|success|failed|stopped","done":"boolean","failed":"boolean","seconds":"number","progress":"string","percent":"integer (BSPs finished of those asked, when known)","bsps":"[{bsp,state:running|baked|kept|none|failed|stopped,tier,seconds,bytes,memory,phases:[{name,seconds}],phases_line,transport_phases,bundle,error}]","outputs":"[string] (.h2lm)","error":"string|null","log_path":"string","reload":"{state:idle|sending|done|refused, bsps?, why?}","applied":"boolean (the paired game took the bundle)","applied_at_ms":"integer|null (unix ms)","lifecycle":"{started_ms:integer|null, panic:{at_ms,text}|null (the first), cleanup:{at_ms,how:success|failed|stopped}|null, output:[string], reload:{state:waiting|applied|skipped|not_applied, at_ms?, why?}} (docs/apps/studio/light-bake-background.md)"}"#;

const QUEUE_SHAPE: &str = r#"{"state":"idle|running|done|cancelled","active":"boolean","tier":"string","memory":"string","skip_up_to_date":"boolean","percent":"integer 0-100","counts":"{queued,running,done,kept,failed,cancelled}","estimate_seconds":"number","summary":"string|null","items":"[{map,bsp:integer|null,all,state:queued|running|done|kept|failed|cancelled,percent,job:integer|null,bsps_done,bsps_kept,bsps_expected,seconds,error:string|null}]"}"#;

const RECIPE_SHAPE: &str = r#"{"map":"string","file":"string","package":"string","shared":"boolean","from":"[string]","values":"{sun_radius_deg,shade_density,sky_gain}","recipe":"object (every field resolved)","rebake_needed":"boolean","written?":"boolean"}"#;

const STATUS_SHAPE: &str = r#"{"phase":"up_to_date|rest|settling|waiting_for_save|baking|failed|waiting_for_stop|asking|held|no_level|not_custom","refused":"string|null (why the open map is not baked: not a custom map)","playing":"boolean (ick's game is booting or playing)","ask":"boolean (the World's Lighting out of date chip is up)","words":"string|null (the Environment foot line)","mode":"background|on_save","enabled":"boolean","map":"string|null","areas_left":"integer","dirty":"{bsps:[integer], areas:[{bsp,areas:[integer]}], causes:[string]}","queue":"[{kind:bsp|pages, bsp, areas?, pages?}]","running":"{piece, percent, ms}|null","estimate_seconds":"number","baked_pieces":"integer","error":"string|null","scan_error":"string|null","page_seam":"boolean","page_seam_why":"string|null","rest":"[{bsp,pages:integer}]","debounce_ms":"integer","large_seconds":"number"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::LIGHTING_LIGHTMAPS,
        "Lightmaps at a glance (docs/apps/studio/light-lens.md, \"Lightmaps\"): only a custom map (made with File > New scenario) has bakes; any other map answers `custom` false, `refused` (why), no `bsps` and no `bake`, and the `view` alone. For a custom map: the map's `bsps`, each baked (its newest bundle `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` with `bytes`, `baked_ms` (when it was written, so a bake of an earlier session or of the CLI shows), `older_bundles` of other states) or not (`baked` false, with the last bake's `state` `none`, `failed` or `running` for it); `baked` BSPs, `last_baked_ms`, `rebake_needed` (a recipe save since the last bake), `stale` (the Bake section's out-of-date line: the recipe, or edits to the level's geometry or lights not baked yet; null when current), the background bake's `auto` phase (`up_to_date`, `settling`, `baking`, `failed`, `asking`, ...), the `bake` job (running with `percent` and `progress`, or the last one's outcome) and `queue_running`; and the World's `view`: the `shading` now and every `shadings` it offers (`game`, `flat`, `lightmap`, `lightmap_density` (texel density), `collision`; set one with view.lighting), the game's lighting and its view mode (inspect.mode). `map` defaults as lighting.bake's. Reads only: bake with lighting.bake",
        r#"{"map?":"string"}"#,
        r#"{"map":"string|null","custom":"boolean (ick bakes this map)","refused":"string|null (why not)","folder":"string","bsps":"[{bsp,baked,bundle?,state,bytes?,baked_ms?,older_bundles?,error?}]","baked":"integer","last_baked_ms":"integer|null","rebake_needed":"boolean","confirm":"string|null (the Bake confirm waiting, as it asks)","stale":"string|null (why the bakes are out of date: the recipe, or the level's geometry or lights)","auto":"{enabled,phase,words}|null","bake":"{job,map,tier,state,running,percent,progress,seconds,error,applied}|null","queue_running":"boolean","view":"{shading,shadings:[{id,label,debug}],lighting,game_mode}"}"#,
        "{}",
    ),
    def(
        m::LIGHTING_VIEW,
        "The lightmaps in the World (Level > Lightmaps; docs/apps/studio/light-lens.md, \"Lightmaps\"): `open: true` shows the Environment tool's Bake section (each BSP's lightmap, the shading views and Bake) with the side panel, REFUSED with no level open; `shading` sets how the World shades (an id of view.lighting). Bake with lighting.bake (its `ask` is the Bake confirm). Answers whether the Bake section shows (`open`) and what the paired game was told: `game.told` is the shading sent to it (render.mode) and `game.mode` the mode it draws, both null while no game takes one",
        r#"{"open?":"true","shading?":"game|flat|lightmap|lightmap_density|collision"}"#,
        r#"{"open":"boolean","shading":"string","shadings":"[string]","game":"{told:string|null,mode:string|null}"}"#,
        r#"{"open":true,"shading":"lightmap"}"#,
    ),
    def(
        m::LIGHTING_BAKE_STATUS,
        "The level's lighting bake kept current in the background (docs/apps/studio/light-bake-background.md): what edits left dirty (whole BSPs, areas, why), the queue of pieces to bake, the piece running with its percent, the mode (`background`: bakes as edits settle, niced, a low share of the GPU; `on_save`: a level whose whole bake is over `large_seconds` waits for a save) and `words`, the foot line. `rescan` reads the open map's bake inputs now instead of when the session, the packages or the recipe change. `page_seam` is whether the level's lightmap pages are read, so that an edited light bakes the pages it falls on (an area is a page): while false (`page_seam_why`) it bakes its BSPs, and an edit saved while they are being read is taken in once they are. `rest` lists the BSPs a bake of some pages left holding the light from before the edit on the others: `phase` `rest` while nothing else is out of date; `lighting.bake.auto {ask: \"bake\"}` or a whole bake mends them. Never starts a bake by itself unless the level has edits to bake. A map that is not custom (not made with File > New scenario) is never scanned or baked: `phase` `not_custom` with `refused`",
        r#"{"rescan?":"boolean"}"#,
        STATUS_SHAPE,
        r#"{"rescan":true}"#,
    ),
    def(
        m::LIGHTING_BAKE_AUTO,
        "Steer the background bake: `enabled` (default false) turns automatic baking on: off, dirty work only asks (the World's chip) and nothing starts until Bake, `mode` pins `background` or `on_save` (or `auto`, by the level's size), `save` tells a level that bakes on save that it was saved, `ask` answers the World's \"Lighting out of date\" chip (`bake` starts the waiting work, or with none the `rest`, `dismiss` closes it and bakes nothing). While ick's game is booting or playing nothing starts and a piece under way is stopped (`phase` `waiting_for_stop`); once edits settle, off, dirty work raises the chip (`asking`, `ask` true) and nothing bakes until `ask: bake`; `held` is a dismissed chip. Answers lighting.bake.status",
        r#"{"enabled?":"boolean","mode?":"background|on_save|auto","save?":"boolean","ask?":"bake|dismiss"}"#,
        STATUS_SHAPE,
        r#"{"mode":"on_save"}"#,
    ),
    def(
        m::LIGHTING_BAKE,
        "Bake a custom map's lightmaps beside ick (a map made with File > New scenario; Halo 1, 2 and 3 maps, and maps built from them, keep the lighting they shipped with and are REFUSED): `h2 lighting lightmaps <map> [--bsp N | --all] --tier T --data <data root>` as a background job (job.list has it as bake-lightmaps), answered at once with its id; lighting.bake.result has its phases. `map` defaults to the open level's, else the paired game's; `bsp` (default 0) or `all`; `tier` draft, standard (the default) or final. About 6 s a BSP at standard, about 30 s the first time after a trace change. When it succeeds ick asks the paired game, if one is paired, to reread its lightmaps (lighting.reload). REFUSED while another bake runs, with no map, for a map that is not custom, or when the h2 executable is not found. `maps` (a list, or `all`: every custom map under the data root) queues them (lighting.bake.queue); REFUSED whole when any is not custom. The Environment tool's Bake button asks first: `ask: true` does what the click does (the same map, bsp and tier params, nothing starts: `asked` true with the `question` the dialog shows), then `confirm: true` starts that bake (answering as above) and `confirm: false` drops it; REFUSED when none waits. Without `ask` or `confirm` a call bakes at once",
        r#"{"map?":"string","maps?":"[string] | all","bsp?":"integer","all?":"boolean","tier?":"draft|standard|final","quality?":"draft|standard|final (tier, by its other name)","memory?":"low|balanced|high","skip_up_to_date?":"boolean","ask?":"boolean (arm the Bake confirm, start nothing)","confirm?":"boolean (settle the waiting confirm: true starts it, false drops it)"}"#,
        r#"{"asked?":"boolean (with ask)","question?":"string (with ask)","dropped?":"boolean (confirm false)","id?":"integer (one map)","map?":"string (one map)","queued?":"integer (with maps)","maps?":"[string] (with maps)","queue?":"lighting.bake.queue (with maps)","bsp":"integer|null","all":"boolean","tier":"string"}"#,
        r#"{"bsp":0,"tier":"standard","ask":true}"#,
    ),
    def(
        m::LIGHTING_BAKE_QUEUE,
        "The \"Generate lightmaps\" queue (docs/apps/studio/light-lens.md, \"Generate lightmaps\"): the custom maps `lighting.bake {maps}` queued, each `queued`, `running` with its percent, `done`, `kept` (every BSP already up to date), `failed` with `error` or `cancelled`, the queue's overall `percent` and `estimate_seconds` (about 6 s a BSP). A failed map does not stop the rest. `wait_ms` (at most 60000) holds the call until the queue ends; the window does not draw meanwhile. Reads an empty `idle` queue before any was started",
        r#"{"wait_ms?":"integer"}"#,
        QUEUE_SHAPE,
        "{}",
    ),
    def(
        m::LIGHTING_BAKE_RESULT,
        "A bake's state read from its log: each BSP's outcome (`baked`, `kept`, `none`: no lightmap, `failed`, `running`), tier, seconds and bytes, its steps (`phases`, from the \"phases, memory\" line) and the transport's when it traced, the bundle (.h2lm) written, `done`, `failed` with `error`, the seconds so far, the paired game's `reload`, and `lifecycle`: the worker start, first panic, cleanup, output and reload kept apart (a reload only applies to its own map). `id` defaults to the last bake. `wait_ms` (at most 60000) holds the call until the bake ends or the time is up; the window does not draw while it waits",
        r#"{"id?":"integer","wait_ms?":"integer"}"#,
        RESULT_SHAPE,
        r#"{"id":1,"wait_ms":20000}"#,
    ),
    def(
        m::LIGHTING_STATUS,
        "Where the \"Bake lightmaps\" job stands: `progress` (the line the Environment tool shows), `percent`, `done`, `failed` with `error`, and the result when it ends: the BSPs' outcomes, `outputs` and the paired game's `reload`. The same answer as lighting.bake.result; `id` defaults to the last bake. `wait_ms` (at most 60000) holds the call until the bake ends",
        r#"{"id?":"integer","wait_ms?":"integer"}"#,
        RESULT_SHAPE,
        "{}",
    ),
    def(
        m::LIGHTING_BAKE_CANCEL,
        "Stop a running bake's process (job.stop); its state reads `stopped`. A BSP whose bundle was written stays written. `id` defaults to the last bake; with no `id` while a lighting.bake queue runs, it stops the queue: the running map's job and the maps waiting are dropped (`{queue: cancelled, dropped}`)",
        r#"{"id?":"integer"}"#,
        r#"{"id?":"integer (one job)","queue?":"cancelled (a queue)","dropped?":"integer (a queue)","state":"string"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::LIGHTING_BAKE_RELOAD,
        "The paired game rereads <data>/lightmaps (its lighting.reload: the active BSP's world reloads, the map stays) at the next frame. Answers the last reload's state; lighting.bake.result's `reload` follows it. REFUSED with no game paired",
        "{}",
        r#"{"reload":"{state:idle|sending|done|refused, bsps?, why?}"}"#,
        "{}",
    ),
    def(
        m::LIGHTING_RECIPE,
        "The map's lightmap recipe as the bake resolves it (content/lighting, then the packages under the data root), the editable fields (`values`: sun_radius_deg, shade_density, sky_gain), the file a save writes (the last lightmap item that takes the map; `shared` when its item takes other maps too) and whether a rebake is needed since the last save. `map` defaults as lighting.bake's",
        r#"{"map?":"string"}"#,
        RECIPE_SHAPE,
        r#"{"map":"ascension"}"#,
    ),
    def(
        m::LIGHTING_RECIPE_SET,
        "Write recipe fields into the file lighting.recipe names: only the changed fields' lines change, comments stay, a field the file lacks is added. The values are checked as the bake checks them (shade_density 1, 2, 4 or 8; sun_radius_deg above 0 and at most 10; sky_gain at least 0). A write marks the map's bundles stale: `rebake_needed` until a bake started after it succeeds. REFUSED for a map that is not custom (its recipe feeds no bake). INVALID_PARAMS for an unknown field; REFUSED for a value out of range",
        r#"{"map?":"string","values":"{sun_radius_deg?, shade_density?, sky_gain?}"}"#,
        RECIPE_SHAPE,
        r#"{"map":"ascension","values":{"sky_gain":1.2}}"#,
    ),
];

impl Provider for LightBakeApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::LIGHTING_BAKE => bake(app, &p),
            m::LIGHTING_BAKE_RESULT | m::LIGHTING_STATUS => result(app, &p),
            m::LIGHTING_BAKE_CANCEL => cancel(app, &p),
            m::LIGHTING_BAKE_QUEUE => queue(app, &p),
            m::LIGHTING_BAKE_RELOAD => reload(app),
            m::LIGHTING_BAKE_STATUS => status(app, &p),
            m::LIGHTING_LIGHTMAPS => lightmaps(app, &p),
            m::LIGHTING_VIEW => view(app, &p),
            m::LIGHTING_BAKE_AUTO => auto(app, &p),
            m::LIGHTING_RECIPE => recipe(app, &p),
            m::LIGHTING_RECIPE_SET => recipe_set(app, &p),
            _ => return None,
        })
    }
}

fn lightmaps(app: &mut App, p: &P) -> Reply {
    Ok(app.lightmaps_json(p.opt_str("map")?))
}

fn view(app: &mut App, p: &P) -> Reply {
    use scenario_edit::native_view::Lighting;
    if p.has("confirm") {
        return Err(err(code::INVALID_PARAMS, "confirm: the Bake asks with lighting.bake {ask}; lighting.view shows the Bake section and sets the shading"));
    }
    let open = p.has("open").then(|| p.bool("open")).transpose()?;
    if open == Some(false) {
        return Err(err(code::INVALID_PARAMS, "open: true shows the Bake section; another World tool (layout.set {world_mode}) leaves it"));
    }
    let look = p
        .opt_str("shading")?
        .map(|id| {
            Lighting::from_id(id).ok_or_else(|| {
                let ids: Vec<_> = Lighting::ALL.iter().map(|l| l.id()).collect();
                err(code::INVALID_PARAMS, format!("shading: one of {}, not {id}", ids.join(", ")))
            })
        })
        .transpose()?;
    if open == Some(true) {
        app.show_lightmaps().map_err(refused)?;
    }
    if let Some(look) = look {
        app.perform(crate::app::Action::SetLighting(look), false).map_err(super::scenario::refused)?;
    }
    let mode = app.pairing.engine.mode.as_deref().unwrap_or("lit");
    let paired = app.pairing.shading.sent();
    Ok(json!({
        "open": app.lightmaps_shown(),
        "shading": app.lighting.id(),
        "shadings": Lighting::ALL.map(Lighting::id),
        "game": {
            "told": paired.map(Lighting::id),
            "mode": paired.map(|_| mode),
        },
    }))
}

fn status(app: &mut App, p: &P) -> Reply {
    let rescan = p.bool("rescan")?;
    Ok(app.light_bake_auto_json(rescan, crate::app::light_bake_auto::now_ms()))
}

fn auto(app: &mut App, p: &P) -> Reply {
    use level_light::bake_sched::Mode;
    if p.0.get("enabled").is_some() {
        app.light_bake.auto.enabled = p.bool("enabled")?;
        if app.light_bake.auto.enabled {
            if let Some(s) = app.light_bake.auto.scheduler_mut() {
                s.resume();
            }
        }
    }
    if let Some(mode) = p.opt_str("mode")? {
        let mode = match mode {
            "background" => Some(Mode::Background),
            "on_save" => Some(Mode::OnSave),
            "auto" => None,
            other => return Err(err(code::INVALID_PARAMS, format!("mode is background, on_save or auto, not {other:?}"))),
        };
        app.light_bake_pin_mode(mode);
    }
    match p.opt_str("ask")? {
        None => {}
        Some("bake") => app.light_bake_ask_accept(),
        Some("dismiss") => app.light_bake_ask_dismiss(),
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("ask is bake or dismiss, not {other:?}"))),
    }
    if p.bool("save")? {
        app.light_bake_saved();
    }
    Ok(app.light_bake_auto_json(false, crate::app::light_bake_auto::now_ms()))
}

fn refused(e: impl Into<String>) -> RpcError {
    err(code::REFUSED, e)
}

fn map_of(app: &App, p: &P) -> Result<String, RpcError> {
    let asked = p.opt_str("map")?;
    app.light_bake_map(asked).ok_or_else(|| refused("no map: open a level, pair a game or name one"))
}

fn bake(app: &mut App, p: &P) -> Reply {
    if p.has("confirm") {
        let go = p.bool("confirm")?;
        let ask = app.light_bake.confirm.clone();
        return match app.light_bake_confirm(go).map_err(refused)? {
            Some(id) => Ok(ask.map_or(Value::Null, |a| bake_answer(id, &a))),
            None => Ok(json!({"dropped": true})),
        };
    }
    if let Some(maps) = p.get("maps") {
        return bake_maps(app, p, maps);
    }
    if app.light_bake.queue.active() {
        return Err(refused("a bake queue is running: lighting.bake.cancel it or wait for it"));
    }
    let map = map_of(app, p)?;
    let bsp = p.opt_u64("bsp")?;
    let all = p.bool("all")?;
    let bsps = match (bsp, all) {
        (Some(_), true) => return Err(err(code::INVALID_PARAMS, "give bsp or all, not both")),
        (_, true) => Bsps::All,
        (Some(n), false) => {
            Bsps::One(u16::try_from(n).map_err(|_| err(code::INVALID_PARAMS, "bsp is a BSP index"))?)
        }
        (None, false) => Bsps::One(0),
    };
    if p.has("tier") && p.has("quality") {
        return Err(err(code::INVALID_PARAMS, "give tier or quality, not both"));
    }
    let tier = p.opt_str("quality")?.or(p.opt_str("tier")?).unwrap_or(DEFAULT_TIER).to_owned();
    let ask = BakeAsk { map: map.clone(), bsps, tier: tier.clone(), pages: Vec::new(), background: false, memory: None, resume: false };
    // Not even the confirm is armed for a map that is not custom.
    app.light_bake_verdict(&map).map_err(refused)?;
    if p.bool("ask")? {
        let question = ask.question();
        app.light_bake.confirm = Some(ask);
        return Ok(json!({"asked": true, "question": question, "map": map, "all": bsps == Bsps::All, "tier": tier}));
    }
    let id = app.light_bake_start(ask.clone()).map_err(refused)?;
    Ok(bake_answer(id, &ask))
}

/// The answer of a bake that started.
fn bake_answer(id: u64, ask: &BakeAsk) -> Value {
    let bsp = match ask.bsps {
        Bsps::One(n) => json!(n),
        Bsps::All => Value::Null,
    };
    json!({
        "id": id,
        "map": ask.map,
        "bsp": bsp,
        "all": ask.bsps == Bsps::All,
        "tier": ask.tier,
    })
}

/// `lighting.bake {maps}`: the maps as a queue, one bake after another.
fn bake_maps(app: &mut App, p: &P, maps: &Value) -> Reply {
    let bad = |why: &str| err(code::INVALID_PARAMS, why);
    if p.has("map") {
        return Err(bad("give map or maps, not both"));
    }
    let all_maps = maps.as_str() == Some("all");
    let maps: Vec<String> = match maps {
        Value::String(s) if s.as_str() == "all" => app.light_queue_all_maps(),
        Value::Array(list) => list
            .iter()
            .map(|m| m.as_str().map(str::to_owned).ok_or_else(|| bad("maps is a list of map names")))
            .collect::<Result<_, _>>()?,
        _ => return Err(bad("maps is a list of map names, or \"all\"")),
    };
    if maps.is_empty() {
        return Err(if all_maps {
            refused("no custom maps: make one with File > New scenario")
        } else {
            bad("maps lists no map")
        });
    }
    let bsps = match (p.opt_u64("bsp")?, p.bool("all")?) {
        (Some(_), true) => return Err(bad("give bsp or all, not both")),
        (Some(_), false) if maps.len() != 1 => return Err(bad("bsp is of one map")),
        (Some(n), false) => Bsps::One(u16::try_from(n).map_err(|_| bad("bsp is a BSP index"))?),
        (None, _) => Bsps::All,
    };
    let tier = p.opt_str("tier")?.unwrap_or(DEFAULT_TIER).to_owned();
    if !TIERS.contains(&tier.as_str()) {
        return Err(bad("tier is draft, standard or final"));
    }
    let memory = p.opt_str("memory")?.unwrap_or(DEFAULT_MEMORY).to_owned();
    if !MEMORIES.contains(&memory.as_str()) {
        return Err(bad("memory is low, balanced or high"));
    }
    let skip_up_to_date = match p.get("skip_up_to_date") {
        None => true,
        Some(v) => v.as_bool().ok_or_else(|| bad("skip_up_to_date is true or false"))?,
    };
    let plan = Plan { maps, bsps, tier: tier.clone(), memory, skip_up_to_date };
    let queued = app.light_queue_start(plan).map_err(refused)?;
    Ok(json!({
        "queued": queued,
        "maps": app.light_bake.queue.items.iter().map(|i| i.map.clone()).collect::<Vec<_>>(),
        "bsp": match bsps { Bsps::One(n) => json!(n), Bsps::All => Value::Null },
        "all": bsps == Bsps::All,
        "tier": tier,
        "queue": app.light_bake.queue.json(),
    }))
}

/// `lighting.bake.queue`: the queue as it stands, after the job lines read now.
fn queue(app: &mut App, p: &P) -> Reply {
    let wait = Duration::from_millis(p.opt_u64("wait_ms")?.unwrap_or(0).min(light_queue::MAX_WAIT_MS));
    let until = Instant::now() + wait;
    loop {
        app.poll_jobs();
        app.light_queue_tick();
        if !app.light_bake.queue.active() || Instant::now() >= until {
            return Ok(app.light_bake.queue.json());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `id`, else the last bake's.
fn bake_id(app: &App, p: &P) -> Result<u64, RpcError> {
    match p.opt_u64("id")? {
        Some(id) => Ok(id),
        None => app.light_bake.last().map(|r| r.job).ok_or_else(|| refused("no bake this session")),
    }
}

fn result(app: &mut App, p: &P) -> Reply {
    let id = bake_id(app, p)?;
    let run = app.light_bake.run(id).cloned().ok_or_else(|| refused(format!("{id} is no bake of this session")))?;
    let wait = Duration::from_millis(p.opt_u64("wait_ms")?.unwrap_or(0).min(MAX_WAIT_MS));
    let until = Instant::now() + wait;
    loop {
        app.poll_jobs();
        app.light_bake_settle();
        let status = app.light_bake_status(id).map_err(refused)?;
        if status.done || Instant::now() >= until {
            return Ok(status.json(&run, &app.light_bake.reload));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn cancel(app: &mut App, p: &P) -> Reply {
    // No id while a queue runs: Cancel of the queue.
    if !p.has("id") && app.light_bake.queue.active() {
        let dropped = app.light_queue_cancel().map_err(refused)?;
        return Ok(json!({"queue": "cancelled", "dropped": dropped, "state": app.light_bake.queue.state_name()}));
    }
    let id = bake_id(app, p)?;
    app.light_bake_cancel(id).map_err(refused)?;
    app.poll_jobs();
    let state = app.light_bake_status(id).map(|s| s.state).unwrap_or_else(|_| "stopped".into());
    Ok(json!({"id": id, "state": state}))
}

fn reload(app: &mut App) -> Reply {
    if app.pairing.published.is_none() {
        return Err(refused("no game paired"));
    }
    app.light_bake.reload_outbox = true;
    app.light_bake.reload = Reload::Sending;
    Ok(json!({"reload": app.light_bake.reload.json()}))
}

fn recipe(app: &mut App, p: &P) -> Reply {
    let map = map_of(app, p)?;
    let edit = app.light_recipe_read(&map).map_err(refused)?;
    Ok(edit.json(app.light_bake.rebake_needed))
}

fn recipe_set(app: &mut App, p: &P) -> Reply {
    let map = map_of(app, p)?;
    let values = p.get("values").ok_or_else(|| err(code::INVALID_PARAMS, "values is required"))?;
    let mut edit = app.light_recipe_read(&map).map_err(refused)?;
    edit.values = edit.values.with_json(values).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let wrote = edit.dirty();
    let back = app.light_recipe_write(&edit).map_err(refused)?;
    // The lens's editor reads the file again.
    app.light_bake.recipe = None;
    let mut v = back.json(app.light_bake.rebake_needed);
    v["written"] = json!(wrote);
    Ok(v)
}
