//! `fog.*` (docs/apps/studio/design/fog.md, "Calls"): the air of the open
//! level and the mist over it, by the functions the Fog pane calls
//! (`app::level_fog`). Colours are as a screen shows them.

use agent_proto::RpcError;
use content::fog_doc::{LevelMist, linear};
use key_curves::Keyed;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use sky_edit::{Ramp, Ramps, day, fogs};
use studio_proto::{code, method as m};

use super::level_sky::{level, refused, written};
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::level_fog::{no_volumes, shown};

const STATE_RESULT: &str = r#"{"map":"string","air":"{whose:level|document|sky,near,beyond,sight:{far,hides}|null}","mist":"object|null","kept_in":"string|null","like":"[string]","ground":"{low,high}","presets":"[string]","hour":"number","mist_hour":"number","mist_waits_for_build":"boolean","air_refused":"string|null","mist_refused":"string|null","volumes_refused":"string|null"}"#;

const STATE: MethodDef = def(
    m::FOG_STATE,
    "The fog in the open level's air and the mist over it. `air` has one or two fogs by distance, `near` and `beyond` it: none up to `starts`, and `thickest` (0 to 1) from `full` on, in world units. `whose` is level (as it came), document (the level's fog document has it) or sky (a map made here: it is part of level_sky.state's sky, and is given as it is at `hour`). `sight` is how far one sees: where 0.9 of a thing is hidden, or the most there is. `mist` lies over all the level up to `height`: `sight` is how far one sees in it, `amount` how much of it there is, `deep` how far under its height it is whole, `sheets` what drifts by in it; what changes over the day is {keys:[{at,value}]}. `mist_hour` is the hour the mist is shown at: the game's own fog holds one, and has it all day. `mist_waits_for_build` says that the built map of a map made here has another mist. `like` are the drifting fogs the level came with, which sheets look like. `ground` is how low and how high players start. The three refusals say why the air, the mist and mist's `body` cannot be changed. NO_DOCUMENT with no level open",
    r#"{}"#,
    STATE_RESULT,
    r#"{}"#,
);

const PRESET: MethodDef = def(
    m::FOG_PRESET,
    "Give the level a preset's air and mist, as one step of Undo (doc.undo). `name` is one fog.state lists. It takes the place of the air and the mist there is. INVALID_PARAMS for a name there is not, REFUSED where they cannot be kept: a map made here needs a sky first",
    r#"{"name":"string"}"#,
    STATE_RESULT,
    r#"{"name":"graveyard"}"#,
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
    "Lay mist over the whole level, or change it, as one step of Undo. What is given is changed and the rest stays; with none yet the rest is thin mist over the lowest ground. `height` is how high it lies, `sight` how far one sees in it, `amount` how much of it there is (0 to 1), `deep` how far under its height it is whole (more is a softer top), `thickest` the most it hides, `colour` 0 to 1 as a screen shows it. Height, colour, sight and amount are one value for all day, or {keys:[{at,value}]} by the hour; with `at` (an hour) those given as one value are a key at that hour among the others. The game's own fog has them as they are at fog.state's `mist_hour`. `hidden` keeps the mist and shows none of it. `sheets` {like, amount, far, speed} drift by in it, false for none; `like` is one of fog.state's. `body` {glow, takes, towards, patches, drift} is what a fog volume draws. `off` takes the mist away. REFUSED on a map saved as a file of its own, for sheets on a level with no drifting fog, and for `body` while the game draws no volumes",
    r#"{"height?":"number|{keys}","colour?":"[r,g,b]|{keys}","sight?":"number|{keys}","amount?":"number|{keys}","at?":"number","hidden?":"boolean","deep?":"number","thickest?":"number","sheets?":"{like?,amount?,far?,speed?}|false","body?":"object","off?":"boolean"}"#,
    STATE_RESULT,
    r#"{"height":1.5,"colour":[0.4,0.58,0.29],"sight":9,"deep":3}"#,
);

pub struct FogApi;

impl Provider for FogApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATE, PRESET, AIR, MIST]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        let run: fn(&mut App, &P) -> Result<(), RpcError> = match method {
            m::FOG_STATE => nothing,
            m::FOG_PRESET => preset,
            m::FOG_AIR => air,
            m::FOG_MIST => mist,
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
        "kept_in": app.level_file.fog.package,
        "like": app.drifting_fogs(),
        "ground": {"low": ground.low, "high": ground.high},
        "presets": fogs::NAMES,
        "hour": app.fog_hour(),
        "air_refused": app.air_refusal(),
        "mist_hour": app.mist_hour(),
        "mist_waits_for_build": app.mist_waits_for_build(),
        "mist_refused": app.fog_refusal(),
        "volumes_refused": no_volumes(app.pairing.engine.lighting_shown()),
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

/// Makes each of `changes` that is one value, and can have keys, a key at the
/// hour `at` of what `was` has.
fn keys_at(changes: &mut Map<String, Value>, was: &LevelMist, at: f32) -> Result<(), RpcError> {
    if !(0.0..=24.0).contains(&at) {
        return Err(invalid("at: an hour, 0 to 24"));
    }
    fn put<V>(changes: &mut Map<String, Value>, name: &str, was: &Keyed<V>, at: f32) -> Result<(), RpcError>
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
    put(changes, "height", &was.height, at)?;
    put(changes, "sight", &was.sight, at)?;
    put(changes, "amount", &was.amount, at)?;
    put(changes, "colour", &was.colour, at)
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
        && let Some(why) = no_volumes(app.pairing.engine.lighting_shown())
    {
        return Err(refused(format!("body: {why}")));
    }
    let was = app.level_mist().cloned().unwrap_or_else(|| app.usual_mist());
    let mut to = serde_json::to_value(&was).map_err(|e| refused(e.to_string()))?;
    let mut changes: Map<String, Value> =
        given.into_iter().filter(|(k, v)| !["off", "at"].contains(&k.as_str()) && !v.is_null()).collect();
    if let Some(at) = p.opt_f32("at")? {
        keys_at(&mut changes, &was, at)?;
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
