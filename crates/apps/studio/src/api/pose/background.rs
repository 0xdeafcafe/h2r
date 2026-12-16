//! `pose.background` (docs/apps/studio/agent-api/agent-api-pose.md,
//! "Background"): what the stage's character stands against, as the Look
//! tab's Background card sets it (`app::pose_background`).

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::pose_background::{Background, CHIPS, Kind};

pub(super) const BACKGROUND: MethodDef = def(
    m::POSE_BACKGROUND,
    "Set what the stage's character stands against, as the Look tab's Background card does; with no params only the background answers. `kind` studio (a floor curving into a backdrop, no horizon, the character's contact shadow on the floor, cast away from the key light), colour (one colour), sky (the sky model of a map's scenario around the character, drawn by the game's sky stage) or transparent (a checker on the stage; pose.render writes alpha 0 there). `colour` the Colour kind's: [r,g,b] 0..1 (gamma) or a chip's name (stage, grey, white, green, blue); `floor` and `wall` the sweep's floor and backdrop colours [r,g,b]; `floor_shown` false leaves the backdrop's colour alone (no floor, no shadow); `shadow` the contact shadow's strength 0 to 1; `sky` the map whose sky the Sky kind draws (a map of the source, pose.skies; null: the character's own map); `turn` the sky's turn about up in degrees, -180 to 180, added to the camera's way for the sky's own level view (null: the way that sees most of the sky, pose.render's sky.turn_auto); `reset` the stage's own (studio, the character's sky). Each kind keeps its settings while another is shown. The reply's `sky` is the map the Sky kind draws (by file name), `sky_title` its title (pose.skies), `sky_picked` whether one was picked. Not on the undo stack",
    r#"{"kind?":"studio|colour|sky|transparent","colour?":"[r,g,b]|stage|grey|white|green|blue","floor?":"[r,g,b]","wall?":"[r,g,b]","floor_shown?":"boolean","shadow?":"number (0 to 1)","sky?":"string|null (a map)","turn?":"number|null (degrees)","reset?":"boolean"}"#,
    r#"{"kind":"studio|colour|sky|transparent","colour":"[r,g,b]","chip":"string|null (the Colour's chip, if it is one)","floor":"[r,g,b]","wall":"[r,g,b]","floor_shown":"boolean","shadow":"number","sky_turn":"number|null","sky":"string|null","sky_title":"string|null","sky_picked":"boolean"}"#,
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
    let mut b = if p.bool("reset")? { Background::default() } else { app.pose.background };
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
    }
    // A turn in degrees; null leaves it to the sky.
    match p.0.get("turn") {
        None => {}
        Some(Value::Null) => b.sky_turn = None,
        Some(Value::Number(n)) => b.sky_turn = n.as_f64().map(|t| t as f32),
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("turn: degrees or null, not {v}"))),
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
