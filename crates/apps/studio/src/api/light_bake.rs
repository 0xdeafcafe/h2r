//! `lighting.bake`, `.bake.result`, `.bake.cancel`, `.bake.reload`,
//! `lighting.recipe` and `.recipe.set` (docs/apps/studio/light-lens.md,
//! "Bake" and "Recipe"; docs/apps/studio/agent-api/agent-api-workspace.md):
//! the Environment tool's bake as a console job, its phases and outcome, the
//! paired game's `lighting.reload`, and the map's lightmap recipe. The
//! window's Bake row and recipe editor run the same `App` functions
//! (`app::light_bake`, `app::light_recipe`).

use std::time::{Duration, Instant};

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::light_bake::{BakeAsk, Bsps, DEFAULT_TIER, MAX_WAIT_MS, Reload};

pub struct LightBakeApi;

const RESULT_SHAPE: &str = r#"{"id":"integer","map":"string","bsp":"integer|null","all":"boolean","tier":"string","state":"running|success|failed|stopped","done":"boolean","failed":"boolean","seconds":"number","bsps":"[{bsp,state:running|baked|kept|none|failed|stopped,tier,seconds,bytes,memory,phases:[{name,seconds}],phases_line,transport_phases,bundle,live_bounce,error}]","outputs":"[string] (.h2lm)","error":"string|null","log_path":"string","reload":"{state:idle|sending|done|refused, bsps?, why?}"}"#;

const RECIPE_SHAPE: &str = r#"{"map":"string","file":"string","package":"string","shared":"boolean","from":"[string]","values":"{sun_radius_deg,shade_density,sky_gain,fill}","recipe":"object (every field resolved)","rebake_needed":"boolean","written?":"boolean"}"#;

const STATUS_SHAPE: &str = r#"{"phase":"up_to_date|settling|waiting_for_save|baking|failed|no_level","words":"string|null (the Environment foot line)","mode":"background|on_save","enabled":"boolean","map":"string|null","areas_left":"integer","dirty":"{bsps:[integer], areas:[{bsp,areas:[integer]}], causes:[string]}","queue":"[{kind:bsp|pages, bsp, areas?, pages?}]","running":"{piece, percent, ms}|null","estimate_seconds":"number","baked_pieces":"integer","error":"string|null","scan_error":"string|null","page_seam":"boolean","debounce_ms":"integer","large_seconds":"number"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::LIGHTING_BAKE_STATUS,
        "The level's lighting bake kept current in the background (docs/apps/studio/light-lens.md, \"Bake in the background\"): what edits left dirty (whole BSPs, areas, why), the queue of pieces to bake, the piece running with its percent, the mode (`background`: bakes as edits settle, niced, a low share of the GPU; `on_save`: a level whose whole bake is over `large_seconds` waits for a save) and `words`, the foot line. `rescan` reads the open map's bake inputs now instead of when the session, the packages or the recipe change. `page_seam` is whether the area to lightmap page table is read: while false a local edit bakes its BSP. Never starts a bake by itself unless the level has edits to bake",
        r#"{"rescan?":"boolean"}"#,
        STATUS_SHAPE,
        r#"{"rescan":true}"#,
    ),
    def(
        m::LIGHTING_BAKE_AUTO,
        "Steer the background bake: `enabled` turns it off or on, `mode` pins `background` or `on_save` (or `auto`, by the level's size), `save` tells a level that bakes on save that it was saved. Answers lighting.bake.status",
        r#"{"enabled?":"boolean","mode?":"background|on_save|auto","save?":"boolean"}"#,
        STATUS_SHAPE,
        r#"{"mode":"on_save"}"#,
    ),
    def(
        m::LIGHTING_BAKE,
        "Bake the map's lightmaps beside Studio: `h2 lighting lightmaps <map> [--bsp N | --all] --tier T --data <data root>` as a console job (job.list has it as bake-lightmaps), answered at once with its id; lighting.bake.result has its phases. `map` defaults to the open level's, else the paired game's; `bsp` (default 0) or `all`; `tier` draft, standard (the default) or final. About 6 s a BSP at standard, about 30 s the first time after a trace change. When it succeeds Studio asks the paired game, if one is paired, to reread its lightmaps (lighting.reload). REFUSED while another bake runs, with no map, or when the h2 executable is not found",
        r#"{"map?":"string","bsp?":"integer","all?":"boolean","tier?":"draft|standard|final"}"#,
        r#"{"id":"integer","map":"string","bsp":"integer|null","all":"boolean","tier":"string"}"#,
        r#"{"bsp":0,"tier":"standard"}"#,
    ),
    def(
        m::LIGHTING_BAKE_RESULT,
        "A bake's state read from its log: each BSP's outcome (`baked`, `kept`, `none`: no lightmap, `failed`, `running`), tier, seconds and bytes, its steps (`phases`, from the \"phases, memory\" line) and the transport's when it traced, the bundle (.h2lm) and live bounce (.h2lb) written, `done`, `failed` with `error`, the seconds so far, and the paired game's `reload`. `id` defaults to the last bake. `wait_ms` (at most 60000) holds the call until the bake ends or the time is up; the window does not draw while it waits",
        r#"{"id?":"integer","wait_ms?":"integer"}"#,
        RESULT_SHAPE,
        r#"{"id":1,"wait_ms":20000}"#,
    ),
    def(
        m::LIGHTING_BAKE_CANCEL,
        "Stop a running bake's process (job.stop); its state reads `stopped`. A BSP whose bundle was written stays written. `id` defaults to the last bake",
        r#"{"id?":"integer"}"#,
        r#"{"id":"integer","state":"string"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::LIGHTING_BAKE_RELOAD,
        "The lens's Reload game: the paired game rereads <data>/lightmaps (its lighting.reload: the active BSP's world reloads, the map stays) at the next frame. Answers the last reload's state; lighting.bake.result's `reload` follows it. REFUSED with no game paired",
        "{}",
        r#"{"reload":"{state:idle|sending|done|refused, bsps?, why?}"}"#,
        "{}",
    ),
    def(
        m::LIGHTING_RECIPE,
        "The map's lightmap recipe as the bake resolves it (content/lighting, then the packages under the data root), the editable fields (`values`: sun_radius_deg, shade_density, sky_gain, fill), the file a save writes (the last lightmap item that takes the map; `shared` when its item takes other maps too) and whether a rebake is needed since the last save. `map` defaults as lighting.bake's",
        r#"{"map?":"string"}"#,
        RECIPE_SHAPE,
        r#"{"map":"ascension"}"#,
    ),
    def(
        m::LIGHTING_RECIPE_SET,
        "Write recipe fields into the file lighting.recipe names: only the changed fields' lines change, comments stay, a field the file lacks is added. The values are checked as the bake checks them (shade_density 1, 2, 4 or 8; sun_radius_deg above 0 and at most 10; sky_gain and fill not below 0). A write marks the map's bundles stale: `rebake_needed` until a bake started after it succeeds. INVALID_PARAMS for an unknown field; REFUSED for a value out of range",
        r#"{"map?":"string","values":"{sun_radius_deg?, shade_density?, sky_gain?, fill?}"}"#,
        RECIPE_SHAPE,
        r#"{"map":"ascension","values":{"sky_gain":1.2,"fill":0.9}}"#,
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
            m::LIGHTING_BAKE_RESULT => result(app, &p),
            m::LIGHTING_BAKE_CANCEL => cancel(app, &p),
            m::LIGHTING_BAKE_RELOAD => reload(app),
            m::LIGHTING_BAKE_STATUS => status(app, &p),
            m::LIGHTING_BAKE_AUTO => auto(app, &p),
            m::LIGHTING_RECIPE => recipe(app, &p),
            m::LIGHTING_RECIPE_SET => recipe_set(app, &p),
            _ => return None,
        })
    }
}

fn status(app: &mut App, p: &P) -> Reply {
    let rescan = p.bool("rescan")?;
    Ok(app.light_bake_auto_json(rescan, crate::app::light_bake_auto::now_ms()))
}

fn auto(app: &mut App, p: &P) -> Reply {
    use level_light::bake_sched::Mode;
    if p.0.get("enabled").is_some() {
        app.light_bake.auto.enabled = p.bool("enabled")?;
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
    let tier = p.opt_str("tier")?.unwrap_or(DEFAULT_TIER).to_owned();
    let ask = BakeAsk { map: map.clone(), bsps, tier: tier.clone(), pages: Vec::new(), background: false };
    let id = app.light_bake_start(ask).map_err(refused)?;
    let bsp = match bsps {
        Bsps::One(n) => json!(n),
        Bsps::All => Value::Null,
    };
    Ok(json!({
        "id": id,
        "map": map,
        "bsp": bsp,
        "all": bsps == Bsps::All,
        "tier": tier,
    }))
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
