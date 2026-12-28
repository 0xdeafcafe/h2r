//! `fog.*` (docs/apps/studio/design/fog.md, "Calls"): the air of the open
//! level and the mist over it, by the functions the Fog pane calls
//! (`app::level_fog`). Colours are as a screen shows them.

use agent_proto::RpcError;
use content::fog_doc::{LevelMist, Place, Shape, linear};
use key_curves::Keyed;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use sky_edit::{Ramp, Ramps, day, fogs};
use studio_proto::{code, method as m};

use super::level_sky::{level, refused, written};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::level_fog::{FogView, NOT_ON_THE_DISCS, shown};
use crate::app::mist_places::Way;

const STATE_RESULT: &str = r#"{"map":"string","air":"{whose:level|document|sky,near,beyond,sight:{far,hides}|null}","mist":"object|null","places":"[object]","picked":"string|null","way":"air|box|round|draw|hollow","kept_in":"string|null","like":"[string]","ground":"{low,high}","presets":"[string]","hour":"number","mist_hour":"number","mist_waits_for_build":"boolean","air_refused":"string|null","mist_refused":"string|null","volumes_refused":"string|null","view":"all|game|off","view_shown":"all|game|off","game_view_refused":"string|null","places_in_game":"string|null"}"#;

const STATE: MethodDef = def(
    m::FOG_STATE,
    "The fog in the open level's air and the mist over it. `air` has one or two fogs by distance, `near` and `beyond` it: none up to `starts`, and `thickest` (0 to 1) from `full` on, in world units. `whose` is level (as it came), document (the level's fog document has it) or sky (a map made here: it is part of level_sky.state's sky, and is given as it is at `hour`). `sight` is how far one sees: where 0.9 of a thing is hidden, or the most there is. `mist` lies over all the level up to `height`: `sight` is how far one sees in it, `amount` how much of it there is, `deep` how far under its height it is whole, `sheets` what drifts by in it; what changes over the day is {keys:[{at,value}]}. `mist_hour` is the hour the mist is shown at: the game's own fog holds one, and has it all day. `mist_waits_for_build` says that the built map of a map made here has another mist. `like` are the drifting fogs the level came with, which sheets look like. `ground` is how low and how high players start. `view` is how much of the fog fog.view has the picture show, and `view_shown` how much it shows now. The three refusals say why the air, the mist and mist's `body` cannot be changed. NO_DOCUMENT with no level open",
    r#"{}"#,
    STATE_RESULT,
    r#"{}"#,
);

const PRESET: MethodDef = def(
    m::FOG_PRESET,
    "Give the level a preset's air and mist, as one step of Undo (doc.undo). `name` is one fog.state lists. It takes the place of the air and the mist there is. INVALID_PARAMS for a name there is not, REFUSED where they cannot be kept: a map made here needs a sky first",
    r#"{"name":"string"}"#,
    STATE_RESULT,
    r#"{"name":"marsh"}"#,
);

const AIR: MethodDef = def(
    m::FOG_AIR,
    "Change the fog in the level's air, as one step of Undo. `near` and `beyond` are its two fogs: what is given of `colour` (0 to 1 as a screen shows it), `starts`, `full` and `thickest` is changed and the rest stays, and false takes one away. A fog there was not starts as thin haze. `sight` then moves all of it so that one sees that far. `as_it_came` gives the level its own air back. On a map made here a change is for the hour its sky stands at, where the number has keys. INVALID_PARAMS for a number that does not read, REFUSED where the air cannot be kept",
    r#"{"near?":"{colour?,starts?,full?,thickest?}|false","beyond?":"{colour?,starts?,full?,thickest?}|false","sight?":"number","as_it_came?":"boolean"}"#,
    STATE_RESULT,
    r#"{"near":{"colour":[0.35,0.24,0.22],"starts":12,"full":190,"thickest":0.82}}"#,
);

const MIST: MethodDef = def(
    m::FOG_MIST,
    "Lay mist over the whole level, or change it, as one step of Undo. What is given is changed and the rest stays; with none yet the rest is thin mist over the lowest ground. `height` is how high it lies, `sight` how far one sees in it, `amount` how much of it there is (0 to 1), `deep` how far under its height it is whole (more is a softer top), `thickest` the most it hides, `colour` 0 to 1 as a screen shows it. Height, colour, sight and amount are one value for all day, or {keys:[{at,value}]} by the hour; with `at` (an hour) those given as one value are a key at that hour among the others. The game's own fog has them as they are at fog.state's `mist_hour`. `hidden` keeps the mist and shows none of it. `sheets` {like, amount, far, speed} drift by in it, false for none; `like` is one of fog.state's. `body` {glow, takes, towards, patches, drift} is what a fog volume draws. `off` takes the mist away. REFUSED on a map saved as a file of its own, for sheets on a level with no drifting fog, and for `body` under Retail's lighting, which draws no volumes",
    r#"{"height?":"number|{keys}","colour?":"[r,g,b]|{keys}","sight?":"number|{keys}","amount?":"number|{keys}","at?":"number","hidden?":"boolean","deep?":"number","thickest?":"number","sheets?":"{like?,amount?,far?,speed?}|false","body?":"object","off?":"boolean"}"#,
    STATE_RESULT,
    r#"{"height":1.5,"colour":[0.4,0.58,0.29],"sight":9,"deep":3}"#,
);

const PLACE: MethodDef = def(
    m::FOG_PLACE,
    "Put mist in one place, or change it, as one step of Undo. `name` is one of fog.state's `places`, or a new one, which takes a `shape`: {rectangle:{at,size,turn}}, {round:{at,size,turn}} or {outline:{points}}, seen from above in world units, a turn in degrees. What is given is changed and the rest stays. It lies from `floor` up to `ceiling`: a new one from the lowest ground in its shape, 1 unit high. `on_ground` makes it go up and down with the ground, and the two are then over it. `edge` is how far inside its sides it comes in, `soft` how far under its ceiling it thins out, `sight` how far one sees in it, `amount` how much of it there is (0 to 1), `colour` 0 to 1 as a screen shows it, `body` what a fog volume draws besides (fog.mist). Floor, ceiling, colour, sight and amount are one value for all day or {keys:[{at,value}]}; with `at` (an hour) those given as one value are a key at that hour. `keeps_out` keeps the other mist out of its shape. `hidden` keeps it and shows none of it. `near` is a height the ground is by, where there are several floors. `rename` gives it another name, and `off` takes it away; each goes with nothing else. INVALID_PARAMS for a number that does not read, REFUSED under Retail's lighting, which draws no volumes",
    r#"{"name":"string","shape?":"object","floor?":"number|{keys}","ceiling?":"number|{keys}","on_ground?":"boolean","edge?":"number","soft?":"number","colour?":"[r,g,b]|{keys}","sight?":"number|{keys}","amount?":"number|{keys}","at?":"number","body?":"object","keeps_out?":"boolean","hidden?":"boolean","near?":"number","rename?":"string","off?":"boolean"}"#,
    STATE_RESULT,
    r#"{"name":"Over the pit","shape":{"rectangle":{"at":[0,0],"size":[4.5,5]}},"sight":6}"#,
);

const FILL: MethodDef = def(
    m::FOG_FILL,
    "Fill a low place with mist up to where it would run over, as one step of Undo. `at` is [x, y] in it, and `near` a height its ground is by, where there are several floors. It is picked, and fog.place changes it. REFUSED where the ground has no higher ground all round it, and under Retail's lighting, which draws no volumes",
    r#"{"at":"[x,y]","near?":"number"}"#,
    STATE_RESULT,
    r#"{"at":[0,0]}"#,
);

const BRUSH: MethodDef = def(
    m::FOG_BRUSH,
    "Paint mist with a brush, as one step of Undo. `dabs` are places [x, y] the brush is put down at, each a fifth of the mist in its middle, and `size` its radius in world units. `name` is the mist it thickens, or with `thin` thins; with none it paints new mist on the ground, and with `thin` a place that keeps mist out. `near` is a height the ground is by. REFUSED under Retail's lighting, which draws no volumes",
    r#"{"dabs":"[[x,y]]","size?":"number","name?":"string","thin?":"boolean","near?":"number"}"#,
    STATE_RESULT,
    r#"{"dabs":[[0,0],[0.5,0]],"size":2}"#,
);

const ORDER: MethodDef = def(
    m::FOG_ORDER,
    "Put a mist at another place in the list, as one step of Undo. `name` is one of fog.state's `places`, and `row` the place it has afterwards, counted from 0 at the top. The order is the list's alone: mists that meet add up, whichever is higher. INVALID_PARAMS for a name there is not or a row past the last, REFUSED where the mist cannot be kept",
    r#"{"name":"string","row":"integer"}"#,
    STATE_RESULT,
    r#"{"name":"mist-1","row":0}"#,
);

const VIEW: MethodDef = def(
    m::FOG_VIEW,
    "Set how much fog the picture has or the Fog toolbar action in hand, without changing the level. `view` is all, game (without what the game leaves out) or off (clear air and no mist); `way` is air, box, round, draw or hollow. The picture goes by the view while the Fog tool is in hand (world.tool {tool: fog}). REFUSED for game where the game shows all of it",
    r#"{"view?":"all|game|off","way?":"air|box|round|draw|hollow"}"#,
    STATE_RESULT,
    r#"{"view":"off"}"#,
);

/// The most dabs one call makes.
const MAX_DABS: usize = 2048;

pub struct FogApi;

impl Provider for FogApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATE, PRESET, AIR, MIST, PLACE, FILL, BRUSH, ORDER, VIEW]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Result<(), RpcError> = match method {
            m::FOG_STATE => nothing,
            m::FOG_PRESET => preset,
            m::FOG_AIR => air,
            m::FOG_MIST => mist,
            m::FOG_PLACE => place,
            m::FOG_FILL => fill,
            m::FOG_BRUSH => brush,
            m::FOG_ORDER => order,
            m::FOG_VIEW => view,
            _ => return None,
        };
        Some(level(app).and_then(|()| {
            let done = run(app, &p);
            // The next call is another step.
            app.fog_let_go();
            done?;
            written(app);
            Ok(state(app))
        }))
    }
}

fn nothing(_: &mut App, _: &P) -> Result<(), RpcError> {
    Ok(())
}

/// A mist that stands somewhere, without the cells of its paint and of the
/// ground under it.
fn placed(place: &Place) -> Value {
    let short = Place { brushed: None, ground: None, ..place.clone() };
    let mut out = serde_json::to_value(short).unwrap_or(Value::Null);
    out["name"] = json!(place.id);
    out["painted"] = json!(place.brushed.is_some());
    out["on_ground"] = json!(place.ground.is_some());
    out
}

fn state(app: &App) -> Value {
    let air = app.level_air();
    let one = |r: Option<Ramp>| {
        r.map(|r| json!({"colour": shown(r.colour), "starts": r.starts, "full": r.full, "thickest": r.thickest}))
    };
    let ground = app.fog_ground();
    json!({
        "map": crate::app::light_sets::map_of(app),
        "air": {
            "whose": air.whose.id(), "near": one(air.ramps.near), "beyond": one(air.ramps.beyond),
            "sight": app.level_sight(),
        },
        "mist": app.level_mist(),
        "places": app.placed_mists().iter().map(placed).collect::<Vec<_>>(),
        "picked": app.placed_mist().map(|p| &p.id),
        "way": way_id(app.fog.placing.way),
        "kept_in": app.level_file.fog.package,
        "like": app.drifting_fogs(),
        "ground": {"low": ground.low, "high": ground.high},
        "presets": fogs::NAMES,
        "hour": app.fog_hour(),
        "air_refused": app.air_refusal(),
        "mist_hour": app.mist_hour(),
        "mist_waits_for_build": app.mist_waits_for_build(),
        "mist_refused": app.fog_refusal(),
        "volumes_refused": app.volumes_off(),
        "view": app.fog.view.id(),
        "view_shown": app.fog_view().id(),
        "game_view_refused": app.as_in_game_off(),
        "places_in_game": if app.game_skips_volumes() { json!(NOT_ON_THE_DISCS) } else { Value::Null },
    })
}

fn invalid(why: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, why)
}

fn preset(app: &mut App, p: &P) -> Result<(), RpcError> {
    let name = p.str("name")?;
    if !fogs::NAMES.contains(&name) {
        return Err(invalid(format!("name: one of {}", fogs::NAMES.join(", "))));
    }
    app.fog_preset(name).map_err(refused)
}

/// What a call says of one of the air's fogs, over the one there is.
fn ramp(p: &P, key: &str, was: Option<Ramp>, usual: Ramp) -> Result<Option<Ramp>, RpcError> {
    let given = match p.get(key) {
        None => return Ok(was),
        Some(Value::Bool(false)) => return Ok(None),
        Some(given @ Value::Object(_)) => given,
        Some(other) => return Err(invalid(format!("{key}: a fog or false, not {other}"))),
    };
    if let Some(field) = given
        .as_object()
        .and_then(|o| o.keys().find(|k| !["colour", "starts", "full", "thickest"].contains(&k.as_str())))
    {
        return Err(invalid(format!("{key}: a fog has no {field:?}")));
    }
    let given = P(given);
    let mut out = was.unwrap_or(usual);
    if let Some(colour) = given.opt_vec3("colour")? {
        out.colour = linear(colour);
    }
    for (field, to) in [("starts", &mut out.starts), ("full", &mut out.full), ("thickest", &mut out.thickest)] {
        if let Some(v) = given.opt_f32(field)? {
            *to = v;
        }
    }
    if out.starts < 0.0 || out.full <= out.starts || !(0.0..=1.0).contains(&out.thickest) {
        return Err(invalid(format!("{key}: `full` lies past `starts`, which is 0 or more, and `thickest` is 0 to 1")));
    }
    Ok(Some(out))
}

fn air(app: &mut App, p: &P) -> Result<(), RpcError> {
    let changes = p.has("near") || p.has("beyond");
    if p.bool("as_it_came")? {
        if changes || p.has("sight") {
            return Err(invalid("as_it_came: goes with nothing else"));
        }
        return app.drop_level_air().map_err(refused);
    }
    if !changes && !p.has("sight") {
        return Err(invalid("one of near, beyond, sight and as_it_came"));
    }
    if let Some(why) = app.air_refusal() {
        return Err(refused(why));
    }
    let was = app.level_air().ramps;
    let usual = app.usual_air().near.ok_or_else(|| refused("there is no air to start from"))?;
    let mut to = Ramps { near: ramp(p, "near", was.near, usual)?, beyond: ramp(p, "beyond", was.beyond, usual)? };
    if let Some(far) = p.opt_f32("sight")? {
        if far <= 0.0 {
            return Err(invalid("sight: a distance over 0"));
        }
        let now = to.sight().ok_or_else(|| refused("The air is clear: give it a fog first"))?;
        to = to.stretched(far / now.far);
    }
    app.set_level_air(to).map_err(refused)
}

/// The hour keys are to go in at.
fn hour(p: &P) -> Result<Option<f32>, RpcError> {
    match p.opt_f32("at")? {
        Some(at) if !(0.0..=24.0).contains(&at) => Err(invalid("at: an hour, 0 to 24")),
        at => Ok(at),
    }
}

/// Makes what `changes` has under `name`, when that is one value, a key at the
/// hour `at` of what `was` has.
fn key_at<V>(changes: &mut Map<String, Value>, name: &str, was: &Keyed<V>, at: f32) -> Result<(), RpcError>
where
    V: key_curves::Value + Serialize + DeserializeOwned,
    Keyed<V>: Serialize,
{
    let Some(given) = changes.get(name).filter(|v| !v.is_object()) else { return Ok(()) };
    let to: V = serde_json::from_value(given.clone()).map_err(|e| invalid(format!("{name}: {e}")))?;
    let keyed = if was.is_keyed() { Some(was.clone()) } else { day::flipped(was, at) };
    let next = keyed.and_then(|k| day::turned(&k, at, to)).ok_or_else(|| invalid(format!("{name}: not a number")))?;
    changes.insert(name.to_owned(), serde_json::to_value(next).map_err(|e| refused(e.to_string()))?);
    Ok(())
}

/// Puts what `given` has over `on`, part by part.
fn over(on: &mut Value, given: &Value) {
    match (on, given) {
        (Value::Object(on), Value::Object(given)) => {
            for (key, value) in given {
                over(on.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (on, given) => *on = given.clone(),
    }
}

fn mist(app: &mut App, p: &P) -> Result<(), RpcError> {
    let given = p.0.as_object().cloned().unwrap_or_default();
    if let Some(why) = app.fog_refusal() {
        return Err(refused(why));
    }
    if p.bool("off")? {
        if given.len() > 1 {
            return Err(invalid("off: goes with nothing else"));
        }
        return app.set_level_mist(None).map_err(refused);
    }
    if p.has("body")
        && let Some(why) = app.volumes_off()
    {
        return Err(refused(format!("body: {why}")));
    }
    let was = app.level_mist().cloned().unwrap_or_else(|| app.usual_mist());
    let mut to = serde_json::to_value(&was).map_err(|e| refused(e.to_string()))?;
    let mut changes: Map<String, Value> =
        given.into_iter().filter(|(k, v)| !["off", "at"].contains(&k.as_str()) && !v.is_null()).collect();
    if let Some(at) = hour(p)? {
        for (name, number) in [("height", &was.height), ("sight", &was.sight), ("amount", &was.amount)] {
            key_at(&mut changes, name, number, at)?;
        }
        key_at(&mut changes, "colour", &was.colour, at)?;
    }
    match changes.get("sheets") {
        Some(Value::Bool(false)) => {
            changes.remove("sheets");
            if let Some(mist) = to.as_object_mut() {
                mist.remove("sheets");
            }
        }
        Some(_) if was.sheets.is_none() => {
            let like = app.drifting_fogs().into_iter().next();
            let like =
                like.ok_or_else(|| refused("sheets: this level came with no drifting fog for them to look like"))?;
            to["sheets"] = json!({"like": like, "amount": 0.4, "far": 16.0, "speed": 0.4});
        }
        _ => {}
    }
    over(&mut to, &Value::Object(changes));
    let to: LevelMist = serde_json::from_value(to).map_err(|e| invalid(e.to_string()))?;
    if let Some(sheets) = to.sheets.as_ref().filter(|s| !app.drifting_fogs().contains(&s.like)) {
        return Err(refused(format!(
            "sheets: this level has no {:?}, only {}",
            sheets.like,
            app.drifting_fogs().join(", ")
        )));
    }
    app.set_level_mist(Some(to)).map_err(refused)
}

/// The height the ground is by, or as low as players start.
fn near(app: &App, p: &P) -> Result<f32, RpcError> {
    Ok(p.opt_f32("near")?.unwrap_or_else(|| app.fog_ground().low))
}

fn drawn(app: &App) -> Result<(), RpcError> {
    app.mist_off().map_or(Ok(()), |why| Err(refused(why)))
}

fn place(app: &mut App, p: &P) -> Result<(), RpcError> {
    let name = p.str("name")?.to_owned();
    let mut changes: Map<String, Value> = p.0.as_object().cloned().unwrap_or_default();
    changes.retain(|k, v| k != "name" && !v.is_null());
    let was = app.placed_mists().iter().find(|m| m.id == name).cloned();
    if !p.bool("off")? {
        changes.remove("off");
    }
    for alone in ["off", "rename"] {
        if changes.contains_key(alone) && changes.len() > 1 {
            return Err(invalid(format!("{alone}: goes with nothing else")));
        }
    }
    let there = |was: Option<Place>| was.ok_or_else(|| invalid(format!("name: there is no mist called {name:?}")));
    if p.bool("off")? {
        there(was)?;
        return app.mist_take_out(&name).map_err(refused);
    }
    if let Some(to) = p.opt_str("rename")? {
        there(was)?;
        app.fog.placing.pick(Some(name.clone()));
        return app.mist_rename(to).map_err(refused);
    }
    drawn(app)?;
    let shape = match changes.remove("shape") {
        None => None,
        Some(given) => {
            let shape: Shape = serde_json::from_value(given).map_err(|e| invalid(format!("shape: {e}")))?;
            if matches!(shape, Shape::Painted { .. }) {
                return Err(invalid("shape: fog.brush paints one"));
            }
            Some(shape)
        }
    };
    let near = near(app, p)?;
    let was = match (was, shape) {
        (Some(was), Some(shape)) => was.reshaped(shape),
        (Some(was), None) => was,
        (None, Some(shape)) => app.mist_made(name.clone(), shape, near),
        (None, None) => return Err(invalid(format!("shape: there is no mist called {name:?} yet, and a new one takes a shape"))),
    };
    let was = match p.get("on_ground") {
        None => was,
        Some(_) => app.mist_grounded(was, p.bool("on_ground")?).map_err(refused)?,
    };
    if let Some(at) = hour(p)? {
        for (name, number) in [("floor", &was.floor), ("ceiling", &was.ceiling), ("sight", &was.sight), ("amount", &was.amount)] {
            key_at(&mut changes, name, number, at)?;
        }
        key_at(&mut changes, "colour", &was.colour, at)?;
    }
    changes.retain(|k, _| !["at", "near", "on_ground"].contains(&k.as_str()));
    if let Some(other) = changes.keys().find(|k| ["id", "brushed", "ground"].contains(&k.as_str())) {
        return Err(invalid(format!("{other}: no part of this call")));
    }
    // The cells of its paint and of its ground stay where they are.
    let (brushed, ground) = (was.brushed.clone(), was.ground.clone());
    let mut to = serde_json::to_value(Place { brushed: None, ground: None, ..was }).map_err(|e| refused(e.to_string()))?;
    over(&mut to, &Value::Object(changes));
    let to: Place = serde_json::from_value(to).map_err(|e| invalid(e.to_string()))?;
    app.mist_put(Place { brushed, ground, ..to }).map_err(refused)?;
    app.fog.placing.pick(Some(name));
    Ok(())
}

/// A place seen from above.
fn spot(v: &Value) -> Option<[f32; 2]> {
    serde_json::from_value(v.clone()).ok().filter(|at: &[f32; 2]| at.iter().all(|v| v.is_finite()))
}

fn fill(app: &mut App, p: &P) -> Result<(), RpcError> {
    let [x, y] = p.get("at").and_then(spot).ok_or_else(|| invalid("at: [x, y]"))?;
    drawn(app)?;
    let near = near(app, p)?;
    app.mist_fill([x, y, near]).map(drop).map_err(refused)
}

fn brush(app: &mut App, p: &P) -> Result<(), RpcError> {
    let dabs = p.get("dabs").and_then(Value::as_array).filter(|d| (1..=MAX_DABS).contains(&d.len()));
    let dabs: Option<Vec<[f32; 2]>> = dabs.and_then(|d| d.iter().map(spot).collect());
    let dabs = dabs.ok_or_else(|| invalid(format!("dabs: 1 to {MAX_DABS} of [x, y]")))?;
    let name = p.opt_str("name")?.map(str::to_owned);
    if let Some(name) = name.as_ref().filter(|name| !app.placed_mists().iter().any(|m| m.id == **name)) {
        return Err(invalid(format!("name: there is no mist called {name:?}")));
    }
    drawn(app)?;
    let size = p.opt_f32("size")?.unwrap_or(app.fog.placing.size);
    let near = near(app, p)?;
    app.fog.placing.pick(name);
    app.mist_dab(&dabs, size, near, p.bool("thin")?).map_err(refused)
}

fn order(app: &mut App, p: &P) -> Result<(), RpcError> {
    let (name, row) = (p.str("name")?, p.usize("row")?);
    let all = app.placed_mists();
    let from = all.iter().position(|m| m.id == name);
    let from = from.ok_or_else(|| invalid(format!("name: there is no mist called {name:?}")))?;
    if row >= all.len() {
        return Err(invalid(format!("row: 0 to {}", all.len() - 1)));
    }
    // It goes before the one that is there now, or past it on the way down.
    app.mist_to(name, row + usize::from(row > from)).map_err(refused)
}

fn way_id(way: Way) -> &'static str {
    match way {
        Way::Air => "air",
        Way::Box => "box",
        Way::Round => "round",
        Way::Draw => "draw",
        Way::Hollow => "hollow",
    }
}

fn view(app: &mut App, p: &P) -> Result<(), RpcError> {
    let view = p.opt_str("view")?.map(|id| {
        FogView::ALL.into_iter().find(|v| v.id() == id)
            .ok_or_else(|| invalid(format!("view: all, game or off, not {id:?}")))
    }).transpose()?;
    let way = p.opt_str("way")?.map(|id| {
        Way::ALL.into_iter().find(|&way| way_id(way) == id)
            .ok_or_else(|| invalid(format!("way: air, box, round, draw or hollow, not {id:?}")))
    }).transpose()?;
    if view.is_none() && way.is_none() {
        return Err(invalid("Give view or way"));
    }
    if let Some(view) = view {
        app.fog_look(view).map_err(refused)?;
    }
    if let Some(way) = way {
        app.fog.placing.take(way);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_given_goes_over_what_there_is() {
        let mut on = json!({"height": 1.0, "body": {"glow": 0.0, "drift": {"speed": 1.0}}});
        over(&mut on, &json!({"body": {"drift": {"speed": 2.0}}, "sight": 3.0}));
        assert_eq!(on, json!({"height": 1.0, "sight": 3.0, "body": {"glow": 0.0, "drift": {"speed": 2.0}}}));
    }

    #[test]
    fn a_fog_is_named_by_its_parts_or_taken_away() {
        let was = Ramp { colour: [0.2; 3], starts: 5.0, full: 50.0, thickest: 0.5 };
        let read = |near: Value| {
            let params = json!({"near": near});
            ramp(&P(&params), "near", Some(was), was)
        };
        assert_eq!(read(json!({"full": 90})).unwrap(), Some(Ramp { full: 90.0, ..was }));
        assert_eq!(read(json!(false)).unwrap(), None);
        for bad in [json!({"full": 2}), json!({"far": 2}), json!(true), json!({"thickest": 3})] {
            assert_eq!(read(bad.clone()).unwrap_err().code, code::INVALID_PARAMS, "{bad}");
        }
    }
}
