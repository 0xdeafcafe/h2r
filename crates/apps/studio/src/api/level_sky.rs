//! `level_sky.*` (docs/apps/studio/water-and-sky.md, "In the editor"): the sky
//! the open level has of its own, by the functions the World screen's Sky pane
//! calls (`app::environment::level_sky`). A change is a `sky_edit::Op`.

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sky_edit::looks::{self, LOOKS};
use sky_edit::{Op, presets};
use sky_weather::{Row, Weather};
use studio_proto::{code, method as m};
use timeline::host_clock::Instant;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::environment::level_docs;
use crate::app::environment::level_sky::Built;
use crate::app::weather::pick_of;

/// The most changes one call makes.
pub(super) const MOST_OPS: usize = 64;

const STATE_RESULT: &str = r#"{"map":"string","sky":"object|null","built":"never|given|yes|no|drawing","drawing":"boolean","light":"{hour,sun,moon,above,below,horizon}|null","dials?":"[{name,worth,keys}]","notes":"[string]","missing":"[string]","shows":"[{part,shows,how,needs}]","presets":"[string]","looks":"[{name,about,sky,clouds,mist}]","look":"string|null (the one the level has)","before":"string|null (the weather and hour before the last change: Rain, 18:50)","dry":"string|null (what stays dry under roofs when something falls: 14 places, or Counting)","problem":"string|null","can_undo":"boolean","can_redo":"boolean"}"#;

const STATE: MethodDef = def(
    m::LEVEL_SKY_STATE,
    "The sky the open level has of its own, the light it gives and what of it the map was built with. `sky` is the document (docs/apps/studio/water-and-sky.md, \"The sky\"), null on a level with none: its sky is then the level's own, and level_sky.start gives it one. `built` is given on a level of the disc (the package has the sky, and the game puts it in the next time it loads the level), never on one with no sky tag to change, yes when the open map wears this sky, no when a build would change it, drawing while that is worked out. `light` is what it gives at `hour` (the hour it stands at with none), in linear light. With `dials`, every number and colour by the name level_sky.do takes. `notes` says what a build could not do of it, `missing` which pictures it names are not in the package, `shows` how far the game draws each part. NO_DOCUMENT with no level open",
    r#"{"hour?":"number","dials?":"boolean"}"#,
    STATE_RESULT,
    r#"{"dials":true}"#,
);

const START: MethodDef = def(
    m::LEVEL_SKY_START,
    "Give the open level a sky of its own, from a preset or plain. It takes the place of the one it has, as one step of Undo. `preset` is one of the names level_sky.state lists. `look` is a ready-made look in its place, by its name there: its sky with its clouds, and its mist, all as one step of Undo. Mist that was placed stays. The sky is written to the level's package. INVALID_PARAMS for a preset or a look there is not, or for both; REFUSED for a look on a level whose fog has nowhere to be kept",
    r#"{"preset?":"string","look?":"string"}"#,
    STATE_RESULT,
    r#"{"preset":"golden evening"}"#,
);

const DO: MethodDef = def(
    m::LEVEL_SKY_DO,
    "Change the level's own sky: its clock, sun, layers, light, fog, weather and wind. Each of `ops` is a change (docs/apps/studio/water-and-sky.md, \"The sky\"): day, sun, backdrop, horizon, turn, light, weather, wind, put_layer, put_fog, remove, order, number, colour. All of them go in or none does, as one step of Undo. INVALID_PARAMS for a change that does not read or that a sky cannot take, REFUSED on a level with no sky of its own",
    r#"{"ops":"[{op,...}] (1 to 64)"}"#,
    STATE_RESULT,
    r#"{"ops":[{"op":"number","name":"sun.strength","value":3.2},{"op":"day","day":{"clock":{"still":{"hour":17}},"path":{"arc":{"noon":180,"high":58,"rise":6}}}}]}"#,
);

const WEATHER: MethodDef = def(
    m::LEVEL_SKY_WEATHER,
    "Give the open level a weather, all of it as one step of Undo. It sets the clouds, sun, sky light, fog, wind, rain, snow or ash, lightning and sound of the level's own sky together, and starts that sky on a level with none. `weather` is clear, fair, cloudy, overcast, rain, storm, snow or mist, `amount` how much of it, 0 to 1, and `hour` the hour. `words` say it in their place: \"raining at dusk\", \"light snow\", \"stop the rain\", \"noon\". `locked` names the rows this call and later ones leave alone, as the Weather tab's locks do, and [] lets them all go. `rows` in the answer is what changed, and `notes` what did not go and the words that mean nothing. INVALID_PARAMS for words with no meaning in them, a weather or a row there is not, REFUSED on a level whose fog has nowhere to be kept",
    r#"{"weather?":"string","amount?":"number","hour?":"number","words?":"string","locked?":"[hour|clouds|sun|light|fog|wind|falls|lightning|sound]"}"#,
    r#"{"is":"string (Rain, 18:50)","weather":"string|null","amount":"number|null","rows":"[string]","locked":"[string]","notes":"[string]"}"#,
    r#"{"words":"raining at dusk"}"#,
);

const DROP: MethodDef = def(
    m::LEVEL_SKY_DROP,
    "Take the level's own sky away: it has the light it was built with again. Its pictures stay in the package. One step of Undo",
    r#"{}"#,
    STATE_RESULT,
    r#"{}"#,
);

const PICTURE: MethodDef = def(
    m::LEVEL_SKY_PICTURE,
    "Put a PNG or JPEG in the level's package for its sky to name. `name` in the answer is what a backdrop's `picture`, or the `art` of a moon, a planet or a ring, takes. A backdrop is twice as wide as high: north in its middle, straight up at its top. REFUSED for a file that is no picture, or has a side over 8192",
    r#"{"file":"path"}"#,
    r#"{"name":"string"}"#,
    r#"{"file":"$OUT/sky.png"}"#,
);

const UNDO: MethodDef = def(
    m::LEVEL_SKY_UNDO,
    "Undo the last change of the level's sky, water or light, or with `redo` do it again. They are one list of steps, the Sky tool's. REFUSED with nothing to undo",
    r#"{"redo?":"boolean"}"#,
    STATE_RESULT,
    r#"{}"#,
);

pub struct LevelSkyApi;

impl Provider for LevelSkyApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATE, START, DO, WEATHER, DROP, PICTURE, UNDO]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Reply = match method {
            m::LEVEL_SKY_STATE => state,
            m::LEVEL_SKY_START => start,
            m::LEVEL_SKY_DO => change,
            m::LEVEL_SKY_WEATHER => weather,
            m::LEVEL_SKY_DROP => drop_it,
            m::LEVEL_SKY_PICTURE => picture,
            m::LEVEL_SKY_UNDO => undo,
            _ => return None,
        };
        Some(level(app).and_then(|()| run(app, &p)))
    }
}

/// A level is open, and its documents are read.
pub(super) fn level(app: &mut App) -> Result<(), agent_proto::RpcError> {
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "Open a level first"));
    }
    // Water lies on the ground, which is read when the level opens.
    app.desk_mut().terrain_tick();
    level_docs::tick(app, Instant::now());
    Ok(())
}

/// `ops`, each read as a change of its document.
pub(super) fn ops<T: DeserializeOwned>(p: &P) -> Result<Vec<T>, agent_proto::RpcError> {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let list = p.get("ops").and_then(Value::as_array).ok_or_else(|| invalid("ops: a list of changes".into()))?;
    if !(1..=MOST_OPS).contains(&list.len()) {
        return Err(invalid(format!("ops: 1 to {MOST_OPS} changes, not {}", list.len())));
    }
    let read =
        |(i, op): (usize, &Value)| serde_json::from_value(op.clone()).map_err(|e| invalid(format!("ops[{i}]: {e}")));
    list.iter().enumerate().map(read).collect()
}

/// What a call changed is in the package when it answers.
pub(super) fn written(app: &mut App) {
    level_docs::flush(app);
    level_docs::tick(app, Instant::now());
}

fn state(app: &mut App, p: &P) -> Reply {
    let hour = p.opt_f32("hour")?;
    if hour.is_some_and(|h| !(0.0..=24.0).contains(&h)) {
        return Err(err(code::INVALID_PARAMS, "hour: 0 to 24"));
    }
    let dials = p.get("dials").and_then(Value::as_bool).unwrap_or(false);
    let light = app.level_sky_now(hour).map(|now| {
        let l = now.light();
        json!({"hour": now.hour, "sun": l.sun, "moon": l.moon, "above": l.above, "below": l.below, "horizon": l.horizon})
    });
    let built = match app.level_sky_built() {
        Built::Never => "never",
        Built::Given => "given",
        Built::Yes => "yes",
        Built::No => "no",
        Built::Drawing => "drawing",
    };
    let dry = app.sky_dry().map(|dry| dry.said());
    let sky = app.level_sky();
    let mut out = json!({
        "map": crate::app::light_sets::map_of(app),
        "sky": sky,
        "built": built,
        "drawing": app.pairing.environment.own.drawing(),
        "light": light,
        "notes": app.level_sky_notes(),
        "missing": app.level_sky_missing(),
        "shows": sky.map(|s| s.shows()).unwrap_or_default(),
        "presets": presets::all().into_iter().map(|(name, _)| name).collect::<Vec<_>>(),
        "looks": LOOKS.iter().map(|look| json!({"name": look.name, "about": look.about, "sky": look.sky, "mist": look.mist})).collect::<Vec<_>>(),
        "look": app.look_now().map(|look| look.name),
        "before": app.sky_before().ok(),
        "dry": dry,
        "problem": app.level_sky_problem(),
        "can_undo": app.environment_can_undo(true),
        "can_redo": app.environment_can_undo(false),
    });
    if dials {
        out["dials"] = json!(sky.map(|s| s.dials(hour.unwrap_or_else(|| s.day.hour(0.0)))).unwrap_or_default());
    }
    Ok(out)
}

fn start(app: &mut App, p: &P) -> Reply {
    let preset = p.opt_str("preset")?;
    if let Some(name) = preset
        && presets::named(name).is_none()
    {
        let names: Vec<&str> = presets::all().into_iter().map(|(name, _)| name).collect();
        return Err(err(code::INVALID_PARAMS, format!("preset {name:?}: one of {}", names.join(", "))));
    }
    if let Some(name) = p.opt_str("look")? {
        if preset.is_some() {
            return Err(err(code::INVALID_PARAMS, "preset or look, not both"));
        }
        if looks::named(name).is_none() {
            let names: Vec<&str> = LOOKS.iter().map(|look| look.name).collect();
            return Err(err(code::INVALID_PARAMS, format!("look {name:?}: one of {}", names.join(", "))));
        }
        app.look_give(name).map_err(refused)?;
        written(app);
        return state(app, &P(&Value::Null));
    }
    app.level_sky_start(preset).map_err(refused)?;
    written(app);
    state(app, &P(&Value::Null))
}

fn change(app: &mut App, p: &P) -> Reply {
    let ops: Vec<Op> = ops(p)?;
    // Whether the sky takes them is the caller's to mend; that there is none,
    // or that its file does not read, is not.
    if let Some(sky) = app.level_sky() {
        let mut tried = sky.clone();
        for (i, op) in ops.iter().enumerate() {
            tried.apply(op).map_err(|e| err(code::INVALID_PARAMS, format!("ops[{i}]: {e}")))?;
        }
    }
    app.level_sky_edit_all(&ops).map_err(refused)?;
    written(app);
    state(app, &P(&Value::Null))
}

fn weather(app: &mut App, p: &P) -> Reply {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let names = |all: Vec<&str>| all.join(", ").to_lowercase();
    let locked = match p.get("locked") {
        None | Some(Value::Null) => None,
        Some(list) => {
            let list = list.as_array().ok_or_else(|| invalid("locked: a list of rows".into()))?;
            let read = |row: &Value| {
                let known = row.as_str().and_then(Row::named);
                known.ok_or_else(|| invalid(format!("locked {row}: one of {}", names(Row::ALL.map(Row::key).to_vec()))))
            };
            Some(list.iter().map(read).collect::<Result<Vec<Row>, _>>()?)
        }
    };
    let words = p.opt_str("words")?;
    let (amount, hour) = (p.opt_f32("amount")?, p.opt_f32("hour")?);
    let weather = match p.opt_str("weather")? {
        None => None,
        Some(name) => Some(Weather::named(name).ok_or_else(|| {
            invalid(format!("weather {name:?}: one of {}", names(Weather::ALL.map(Weather::name).to_vec())))
        })?),
    };
    if amount.is_some_and(|a| !(0.0..=1.0).contains(&a)) {
        return Err(invalid("amount: 0 to 1".into()));
    }
    if hour.is_some_and(|h| !(0.0..=24.0).contains(&h)) {
        return Err(invalid("hour: 0 to 24".into()));
    }
    let pick = pick_of(weather, amount, hour);
    if words.is_some() && !pick.is_empty() {
        return Err(invalid("words, or weather, amount and hour: not both".into()));
    }
    if words.is_none() && pick.is_empty() && locked.is_none() {
        return Err(invalid("a weather, an hour, or words".into()));
    }
    if let Some(words) = words {
        let said = sky_weather::read(words);
        if said.pick.is_empty() {
            return Err(invalid(said.problem().unwrap_or_else(|| "words: say a weather, a time, or both".into())));
        }
    }
    if let Some(locked) = locked {
        for row in Row::ALL {
            app.weather_lock(row, locked.contains(&row));
        }
    }
    let done = match words {
        Some(words) => Some(app.weather_words(words).map_err(refused)?),
        None if pick.is_empty() => None,
        None => Some(app.weather_set(&pick).map_err(refused)?),
    };
    written(app);
    let now = app.weather_now();
    let keys = |rows: &[Row]| rows.iter().map(|row| row.key()).collect::<Vec<_>>();
    Ok(json!({
        "is": app.weather_said(),
        "weather": now.map(|n| n.weather.name().to_lowercase()),
        "amount": now.map(|n| n.amount),
        "rows": done.as_ref().map_or_else(Vec::new, |done| keys(&done.rows)),
        "locked": keys(app.weather_locked()),
        "notes": done.map(|done| done.notes).unwrap_or_default(),
    }))
}

fn drop_it(app: &mut App, _: &P) -> Reply {
    app.level_sky_drop().map_err(refused)?;
    written(app);
    state(app, &P(&Value::Null))
}

fn picture(app: &mut App, p: &P) -> Reply {
    let file = std::path::PathBuf::from(p.str("file")?);
    let name = app.level_sky_add_picture(&file).map_err(refused)?;
    Ok(json!({"name": name}))
}

fn undo(app: &mut App, p: &P) -> Reply {
    let undo = !p.get("redo").and_then(Value::as_bool).unwrap_or(false);
    if !app.environment_step(undo) {
        return Err(refused(if undo { "Nothing to undo" } else { "Nothing to do again" }));
    }
    written(app);
    state(app, &P(&Value::Null))
}

pub(super) fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}
