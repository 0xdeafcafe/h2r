//! `pose.background` (docs/apps/studio/agent-api/agent-api-pose.md,
//! "Background"): what the stage's character stands against, as the Look
//! tab's Background card sets it (`app::pose_background`).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::pose_background::{CHIPS, Kind};

pub(super) const BACKGROUND: MethodDef = def(
    m::POSE_BACKGROUND,
    "Set what the stage's character stands against, as the Light and background pane's Background card does; with no params only the background answers. `kind` grid (a world-unit grid and contact shadow), studio (a floor curving into a backdrop, no horizon, the character's contact shadow on the floor, cast away from the key light), colour (one colour), sky (the sky model of a map's scenario around the character, drawn by the game's sky stage), level (a map's level drawn by the game's renderer, the character standing at a spot of it, lit by the level's light under it; whichever of the two is nearer shows per pixel) or transparent (a checker on the stage; pose.render writes alpha 0 there). `colour` the Colour kind's: [r,g,b] 0..1 (gamma) or a chip's name (stage, grey, white, green, blue); `floor` and `wall` the sweep's floor and backdrop colours [r,g,b]; `floor_shown` false leaves the backdrop's colour alone (no floor, no shadow); `shadow` the contact shadow's strength 0 to 1; `sky` the map whose sky the Sky kind draws (a map of the source, pose.skies; null: the character's own map); `turn` the sky's turn about up in degrees, -180 to 180, added to the camera's way for the sky's own level view (null: the way that sees most of the sky, pose.render's sky.turn_auto); `level` the map whose level the Level kind draws (pose.skies lists the maps; null: the character's own); `spot` where it stands the character (a name pose.spots lists, `world` the World view's target; null: the level's first), which takes its own facing; `facing` degrees about up the character faces, -180 to 180 (null: the spot's); `level_light` false lights the character by the Lighting card's rig instead of the level; `reset` the shared preview backdrop and the character's sky, level and first spot. Each kind keeps its settings while another is shown. The reply's `sky` is the map the Sky kind draws (by file name), `sky_title` its title (pose.skies), `sky_picked` whether one was picked; `level`, `level_title` and `level_picked` the same of the Level kind's map, `spot` the spot asked for (null: the level's first). Not on the undo stack",
    r#"{"kind?":"grid|studio|colour|sky|level|transparent","colour?":"[r,g,b]|stage|grey|white|green|blue","floor?":"[r,g,b]","wall?":"[r,g,b]","floor_shown?":"boolean","shadow?":"number (0 to 1)","sky?":"string|null (a map)","turn?":"number|null (degrees)","level?":"string|null (a map)","spot?":"string|null (pose.spots, or world)","facing?":"number|null (degrees)","level_light?":"boolean","reset?":"boolean"}"#,
    r#"{"kind":"grid|studio|colour|sky|level|transparent","colour":"[r,g,b]","chip":"string|null (the Colour's chip, if it is one)","floor":"[r,g,b]","wall":"[r,g,b]","floor_shown":"boolean","shadow":"number","sky_turn":"number|null","sky":"string|null","sky_title":"string|null","sky_picked":"boolean","level_facing":"number|null","level_light":"boolean","level":"string|null","level_title":"string|null","level_picked":"boolean","spot":"{name,kind,position,facing}|null"}"#,
    r#"{"kind":"colour","colour":"green"}"#,
);

/// A kind by name, refused by the names there are.
pub(super) fn kind(name: &str) -> Result<Kind, agent_proto::RpcError> {
    Kind::parse(name).ok_or_else(|| {
        let names: Vec<&str> = Kind::ALL.iter().map(|k| k.name()).collect();
        err(code::INVALID_PARAMS, format!("background is {}, not {name:?}", names.join(", ")))
    })
}

fn colour(p: &P, key: &str) -> Result<Option<[f32; 3]>, agent_proto::RpcError> {
    match p.get(key) {
        Some(Value::String(name)) => CHIPS.iter().find(|c| c.0 == name.as_str()).map(|c| Some(c.2)).ok_or_else(|| {
            let names: Vec<&str> = CHIPS.iter().map(|c| c.0).collect();
            err(code::INVALID_PARAMS, format!("{key}: [r,g,b] or a chip ({}), not {name:?}", names.join(", ")))
        }),
        _ => p.opt_vec3(key),
    }
}

pub(super) fn background(app: &mut App, p: &P) -> Reply {
    let mut b = if p.bool("reset")? { app.model_view.backdrop.background() } else { app.pose.background };
    if let Some(k) = p.opt_str("kind")? {
        b.kind = kind(k)?;
    }
    if let Some(c) = colour(p, "colour")? {
        b.colour = c;
    }
    if let Some(c) = p.opt_vec3("floor")? {
        b.sweep.floor = c;
    }
    if let Some(c) = p.opt_vec3("wall")? {
        b.sweep.wall = c;
    }
    if let Some(v) = p.get("floor_shown") {
        b.sweep.floor_shown = v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, format!("floor_shown: true or false, not {v}")))?;
    }
    if let Some(s) = p.opt_f32("shadow")? {
        b.sweep.shadow = s;
    }
    if p.bool("reset")? {
        app.pose.sky = None;
        app.pose.level = None;
        app.pose.spot = None;
    }
    // A turn in degrees; null leaves it to the sky.
    match p.0.get("turn") {
        None => {}
        Some(Value::Null) => b.sky_turn = None,
        Some(Value::Number(n)) => b.sky_turn = n.as_f64().map(|t| t as f32),
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("turn: degrees or null, not {v}"))),
    }
    match p.0.get("facing") {
        None => {}
        Some(Value::Null) => b.level_facing = None,
        Some(Value::Number(n)) => b.level_facing = n.as_f64().map(|t| t as f32),
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("facing: degrees or null, not {v}"))),
    }
    if let Some(v) = p.get("level_light") {
        b.level_light = v.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, format!("level_light: true or false, not {v}")))?;
    }
    match p.0.get("level") {
        None => {}
        Some(Value::Null) => app.pose_level_pick(None).map_err(|e| err(code::INVALID_PARAMS, e))?,
        Some(Value::String(map)) => app.pose_level_pick(Some(map)).map_err(|e| err(code::INVALID_PARAMS, e))?,
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("level: a map's name or null, not {v}"))),
    }
    // A spot by name (pose.spots), `world` the World view's target; null
    // the level's first. A new spot takes its own facing.
    match p.0.get("spot") {
        None => {}
        Some(Value::Null) => app.pose.spot = None,
        Some(Value::String(name)) => {
            app.pose.spot = Some(spot_named(app, name)?);
            if p.0.get("facing").is_none() {
                b.level_facing = None;
            }
        }
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("spot: a spot's name or null, not {v}"))),
    }
    // `P::get` passes over a null; here null is the character's own map.
    match p.0.get("sky") {
        None => {}
        Some(Value::Null) => app.pose.sky = None,
        Some(Value::String(map)) => app.pose_sky_pick(Some(map)).map_err(|e| err(code::INVALID_PARAMS, e))?,
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("sky: a map's name or null, not {v}"))),
    }
    app.pose.background = b.clamped();
    Ok(answer(app))
}

/// The stage's background as `pose.background` and `pose.get` answer it.
pub(super) fn answer(app: &App) -> Value {
    let mut v = app.pose.background.json();
    v["sky"] = json!(app.pose_sky_map());
    v["sky_title"] = json!(app.pose_sky_map().map(|m| app.pose_sky_title(&m)));
    v["sky_picked"] = json!(app.pose.sky.is_some());
    v["level"] = json!(app.pose_level_map());
    v["level_title"] = json!(app.pose_level_map().map(|m| app.pose_sky_title(&m)));
    v["level_picked"] = json!(app.pose.level.is_some());
    v["spot"] = json!(app.pose.spot.as_ref().map(crate::app::pose_spots::Spot::json));
    v
}

pub(super) const SKIES: MethodDef = def(
    m::POSE_SKIES,
    "The maps whose skies the Sky background offers, as its map picker lists them: a group per kind of map (Campaign, Multiplayer, Other), each map in the source's order by its file name (`map`, what pose.background's `sky` takes) and its title (the name the level lists give it, as the Open level picker shows it), the shared resource maps left out; `query` keeps the maps whose title or file name holds all its words. `current` is the map the Sky kind draws (pose.background's `sky`)",
    r#"{"query?":"string"}"#,
    r#"{"groups":"[{group,maps:[{map,title}]}]","current":"string|null"}"#,
    "{}",
);

pub(super) fn skies(app: &mut App, p: &P) -> Reply {
    let query = p.opt_str("query")?.unwrap_or("");
    let maps = app.pose_sky_maps();
    let groups: Vec<Value> = crate::app::pose_background::sky_groups(&maps, query)
        .into_iter()
        .map(|(group, maps)| json!({"group": group, "maps": maps.iter().map(|(map, title)| json!({"map": map, "title": title})).collect::<Vec<_>>()}))
        .collect();
    Ok(json!({"groups": groups, "current": app.pose_sky_map()}))
}

/// The level map's spot called `name` (any case; `world` the World view's
/// target), refused by the names there are.
fn spot_named(app: &App, name: &str) -> Result<crate::app::pose_spots::Spot, agent_proto::RpcError> {
    let map = app.pose_level_map().ok_or_else(|| err(code::INVALID_PARAMS, "spot: no map to stand in: pick a level first"))?;
    if name.eq_ignore_ascii_case("world") || name.eq_ignore_ascii_case("from the world view") {
        return app.pose_world_spot(&map).map_err(|e| err(code::INVALID_PARAMS, format!("spot: {e}")));
    }
    let spots = app.pose_level_spots(&map).map_err(|e| err(code::FAILED, e))?;
    spots.iter().find(|s| s.name.eq_ignore_ascii_case(name)).cloned().ok_or_else(|| {
        let names: Vec<&str> = spots.iter().map(|s| s.name.as_str()).collect();
        err(code::INVALID_PARAMS, format!("spot: {map} has no spot {name:?} (world, or one of {})", names.join(", ")))
    })
}

pub(super) const SPOTS: MethodDef = def(
    m::POSE_SPOTS,
    "The spots the Level background can stand the character on, of `map` (else the level pose.background draws): the scenario's player starting locations (`Start 1`, ...) and cutscene camera points by name, then the spots saved for that map (pose.spot.save, `<data root>/studio/pose-spots.json`), each with its kind (start, camera, saved), position (where the scenario puts it; the stage stands the character on the floor under it) and facing (degrees about up, 0 along +x). `world` (pose.background's spot `world`) is the World view's target, offered when the World view shows that map. `current` is the spot asked for (null: the level's first)",
    r#"{"map?":"string"}"#,
    r#"{"map":"string","title":"string","spots":"[{name,kind,position,facing}]","world":"boolean","current":"{name,kind,position,facing}|null"}"#,
    r#"{"map":"example"}"#,
);

pub(super) fn spots(app: &mut App, p: &P) -> Reply {
    let map = match p.opt_str("map")? {
        Some(m) => m.to_owned(),
        None => app.pose_level_map().ok_or_else(|| err(code::INVALID_PARAMS, "no map to list: give `map` or open a character"))?,
    };
    let spots = app.pose_level_spots(&map).map_err(|e| err(code::INVALID_PARAMS, e))?;
    Ok(json!({
        "map": map,
        "title": app.pose_sky_title(&map),
        "spots": spots.iter().map(crate::app::pose_spots::Spot::json).collect::<Vec<_>>(),
        "world": app.pose_world_spot(&map).is_ok(),
        "current": app.pose.spot.as_ref().map(crate::app::pose_spots::Spot::json),
    }))
}

pub(super) const SPOT_SAVE: MethodDef = def(
    m::POSE_SPOT_SAVE,
    "Keep the spot the Level background stands the character on (pose.background's spot, else the level's first) as `name` for the level's map, its facing the one drawn (pose.background's facing, else the spot's own), in `<data root>/studio/pose-spots.json`; one of that name on that map (any case) is replaced. The background then stands on the saved spot, its own facing. Refused with no name, no level, or a level with no spot",
    r#"{"name":"string"}"#,
    r#"{"saved":"string (the file)","spot":"{name,kind,position,facing}","map":"string"}"#,
    r#"{"name":"By the tower"}"#,
);

pub(super) fn spot_save(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?.to_owned();
    if name.trim().is_empty() {
        return Err(err(code::INVALID_PARAMS, "a spot needs a name"));
    }
    let map = app.pose_level_map().ok_or_else(|| err(code::INVALID_PARAMS, "no level to save a spot of: pick one first"))?;
    let spot = match app.pose.spot.clone() {
        Some(s) => s,
        None => app.pose_level_spots(&map).map_err(|e| err(code::FAILED, e))?.into_iter().next().ok_or_else(|| err(code::INVALID_PARAMS, format!("{map} has no spot to save")))?,
    };
    let spot = crate::app::pose_spots::Spot { facing: app.pose.background.level_facing.unwrap_or(spot.facing), ..spot };
    let saved = app.pose_spot_save(&map, &spot, &name).map_err(|e| err(code::INVALID_PARAMS, e))?;
    app.pose.background.level_facing = None;
    Ok(json!({"saved": saved.display().to_string(), "spot": app.pose.spot.as_ref().map(crate::app::pose_spots::Spot::json), "map": map}))
}
