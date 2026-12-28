//! `env.get` and `env.set` (docs/apps/studio/light-lens.md, "Time of day"):
//! the Sky tool's time of day as socket calls, the same functions
//! its rows call (`app::environment`). A change goes into Studio's own
//! renderer state at once (the Sun strip's `sun_live` calls, the `sun.time` and `sun.time.speed` params)
//! and `save` keeps it for the map through the section's one store. The
//! cloud cover and the world are the map's `clds` and `wrld` tags
//! (`app::clouds`, `app::world_tag`): a change is a tag edit, `save`
//! writes their sources too (docs/apps/studio/light-lens.md, "Clouds and
//! the world as tags").
mod clusters;

use timeline::host_clock::Instant;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::environment::{self as env, CycleKind};
use crate::app::{clouds, sky3d, world_tag};

const GET: MethodDef = def(
    m::ENV_GET,
    "The Sky tool's time of day (docs/apps/studio/light-lens.md, \"Time of day\") for the map (the open level's): `draft` (what the section shows and the game has: `cycle` static|cycle|scripted, `hour` (static; null: the sky's own sun), `period_minutes`, `start_hour`, `strength`), `saved` (null when nothing is saved) and `dirty`, `place` (where the store keeps it), the `hour` the sun stands at now with its `clock` and `sun` pose (`yaw`, `pitch` degrees, `light` 0 to 1), the map's `world` (planet|ring|fixed) and `day_sun` (where the sun stands on it: `yaw`, `pitch`, `on_path`, the `moon` when it casts, the viewport preview's `light` and `ambient` ratios; null with no sky sun), `custom_sun` (a sun dragged off the day's path), `playing`, `cloud_cover` (0 to 1 in the map's `clds` tag now; null: the map has no cloud layer), `clouds` (the cloud tag: `map`, `tag` in the open map, `source`, `shared_with`, the `layer` now, the fields `changed` since the source, `problem`, `can_add`), `world_tag` (the same for the `wrld` tag, its `world`), the `presets` and cycle `speeds` (Real time is the map's world's day), each sub-panel's dials by name (`panels`), the count of live `lights` and `clusters` (cluster light on the paired game, docs/apps/studio/cluster-light.md: `map`, `revision`, `count`, `target` camera|index, `chosen`, `clusters` at the target each with its `lights`, `spare`, `spare_why`, the game's `override`, ick's `pending` and the saved `source`, the game's `live` overrides, `pending`, `saved`, `saved_differs`, `busy`, `read_only`, `note`, `said`; asking reads the game once). `map` is null with no level open and no game paired",
    "{}",
    r#"{"map":"string|null","place":"string|null","night":"{set,dials}","exposure":"object","world":"string","day_sun":"{yaw,pitch,on_path,moon,light,ambient}|null","custom_sun":"{yaw,pitch}|null","playing":"boolean","cloud_cover":"number|null","clouds":"{map,tag,source,shared_with,layer,changed,problem,can_add}|null","world_tag":"{map,tag,source,shared_with,world,changed,problem,can_add}|null","speeds":"[{name,period_minutes}]","lighting":"string|null","selected_lighting":"string","shadows":"{coverage,pending,age_ms,note}","saved":"object|null","draft":"{cycle,hour,period_minutes,start_hour,strength}","dirty":"boolean","hour":"number","clock":"string","sun":"{yaw,pitch,light}","presets":"[{name,hour}]","panels":"[{panel,params}]","lights":"integer|null","clusters":"{map,revision,count,target,chosen,clusters,live,pending,saved,saved_differs,busy,read_only,note,said}","said":"string|null"}"#,
    "{}",
);

const SET: MethodDef = def(
    m::ENV_SET,
    "Changes the map's environment (docs/apps/studio/light-lens.md, \"Time of day\"): `time` (hours 0 to 24, a clock such as \"18:30\" or \"6pm\", or a word: dawn 6, sunrise 6.5, morning 9, noon 12, afternoon 15, sunset 17.5, evening 18.5, dusk 19.5, night 22, midnight 0; a static sun stands there, a cycle starts there), `cycle` (static|cycle|scripted), `period_minutes` (above 0, at most 1440), `start_hour`, `strength` (0 to 2), `cloud_cover` (0 clear to 1 overcast, written into the map's `clds` tag with the light its weather moves: a dimmer, greyer sun and a cooler sky light; null: back to its source's), `world` (the map's `wrld` tag: `kind` planet|ring|fixed, then `latitude`, `tilt`, `day`, `day_length_hours`, `axis`, `ring_width` in degrees, days and hours, each null to clear its `own_` bit, and `ring_shadow`), `world_tag` (`add`: the map gets its own `wrld` tag, `tags/<map>.wrld.yaml` and an item naming it alone, the one a remove left taken back as it is; `remove`: the item that gives it names the map no more, so from its next build the map is a planet whose noon sun is the sky's; `world_tag_said` says what was written; not with `world` in the same call), `own_sun` (true: a static map draws the sky's own sun; drops a custom sun), `revert` (the time of day back to what is saved, first) and `save` (last: the time of day through the store, the file naming the edit target as its `package` (`saved_package`; with none, Unsorted (`scratch`)), and the `clds` and `wrld` tags' changes into their `content/sky` sources). ick's viewport previews the change at once; the time goes into the renderer's state at once and `sent` says what: the `sun.time` and `sun.time.speed` params, the Sun strip's `render.sun` and Lighting Evolve when it was chosen; a tag change is a tag edit, in the open map's tag (live in the picture at its next frame) or, while the open map holds none, kept over the source (`tags`: `clouds` and `world`, each `tag` or `draft`). REFUSED with no level open, for `time` on a scripted map, and for `cloud_cover` or `world` on a map with no such tag (`clouds.save {add}` and the Sky tool's Add world make one); INVALID_PARAMS for a value out of range. `clusters` (on its own; docs/apps/studio/cluster-light.md) edits cluster light on the game ick started: `at` (\"camera\": the cluster the World camera stands in; or an index), `set` ({index, override: {hemi?: [[r,g,b],[r,g,b]], bounce?: 0 to 4, lights?: up to 4 light ids}}), `clear` (an index, or \"all\"), `load` (the map's saved file onto the game), `reapply` (the file read last), `save` (last: the game's overrides with the pending ones as `<data>/environment/<map>.clusters.json`); answers `{clusters, said, saved_to}`, the edits landing at the next frames (`pending`); REFUSED with no matched game or on a game ick did not start",
    r#"{"clusters?":"{at?,set?,clear?,load?,reapply?,save?} (alone)","night?":"{dial: number|null}|null","exposure?":"{target?,day_min?,day_max?,night_min?,night_max?,rate?}|null","compare?":"retail|dynamic (on its own, keeps the clock and draft)","time?":"hours (0 to 24), a clock (18:30, 6pm) or a word (dawn, noon, evening, night)","cycle?":"static|cycle|scripted","period_minutes?":"number","start_hour?":"number","strength?":"number","cloud_cover?":"number|null","world?":"{kind?,latitude?,tilt?,day?,day_length_hours?,axis?,ring_width?,ring_shadow?}","world_tag?":"add|remove","own_sun?":"boolean","revert?":"boolean","save?":"boolean"}"#,
    r#"{"...":"env.get's answer","sent":"{params:[{name,value}],sun,lighting}|null","tags":"{clouds:tag|draft|null,world:tag|draft|null}","saved_to":"string|null","saved_package":"string|null","tags_saved":"[string]"}"#,
    r#"{"time":17.5,"cycle":"static"}"#,
);

const SUN: MethodDef = def(
    m::ENV_SUN,
    "Moves the sun as dragging its handle in the viewport does (docs/apps/studio/light-lens.md, \"Time of day\"): `yaw` (degrees about z from +x) and `pitch` (-90 to 90). On the map's day path (within 3 degrees) the time bar takes the hour there (`path_hour`); off it the sun stands there as a custom sun, the cycle paused, until `env.set {own_sun: true}` or `{time}`. ick's viewport previews it; the renderer gets the `sun.time` or the Sun strip's yaw and pitch (`sent`). REFUSED with no level open and no game paired, and on a scripted map; INVALID_PARAMS without both angles",
    r#"{"yaw":"number","pitch":"number"}"#,
    r#"{"...":"env.get's answer","path_hour":"number|null (on the path)","sent":"{params,sun,lighting}|null"}"#,
    r#"{"yaw":200.0,"pitch":15.0}"#,
);

const SKY: MethodDef = def(
    m::ENV_SKY,
    "The map's ring, planet and moon, as the Sky tool has them (docs/apps/studio/light-lens.md, \"Original sky or 3D sky\"): `choice` original|3d (the 3D sky is the level's existing skybox rebuilt as 3D bodies: the sun sets behind them and they are lit by the live sun; the original sky is untouched and a map switches back at any time; the first 3D choice on a map reads the bodies from the level's sky model, its ring, one planet and one moon where it paints them), `body` (`{index, yaw?, pitch?, size?, radius_km?, distance_km?, tilt?, colour?}`: a sphere's centre yaw and pitch at the authored hour, angular radius `size`, true radius `radius_km`, distance in km (follows from the two; setting it alone sets `radius_km` at the same `size`) and band lean `tilt`; the ring's spin axis yaw and lean `tilt`, band width overhead `size` and radius `distance_km`; degrees), `preset` (a sky preset by name, from the content/sky package: the 3D sky with the preset's bodies resolved on this level, kept with the pick as the dials to tune and saved as `\"sky\": {\"preset\"}`; a preset that is not this level's own draws only the bodies whose art its sky holds), `seed` (`{name, label?, write?}`: the preset this level's sky reads as, answered as `seeded` yaml, `said` and the file written when `write` is true), `resurvey` (true: read the bodies from the level's sky again, over the edited ones) and `save` (last: the map's environment through the store, as env.set's `save`). No params reads it. ick's viewport draws the change at once; each change is one Cmd+Z step. Answers `sky` (`choice`, `bodies` each with its `index`, `kind` ring|planet|moon, fields, `source` (the sky model's shader it was read from) and `ranges`, `dirty`, `drawn`), `survey` (what the level's sky reads as now: `bodies`, `said`, or `error`), `said`, `saved_to` and `saved_package` (the package the save is for: the edit target, with none Unsorted (`scratch`)); REFUSED with no level open and for 3d on a level whose sky has no ring, planet or moon; INVALID_PARAMS for a field out of range or a body that is not there",
    r#"{"choice?":"original|3d","preset?":"string","seed?":"{name,label?,write?}","body?":"{index,yaw?,pitch?,size?,radius_km?,distance_km?,tilt?,colour?}","resurvey?":"boolean","save?":"boolean"}"#,
    r#"{"sky":"{choice,preset,presets:[{name,label,about,seed,family,own,bodies,layers,picked}],bodies:[{index,kind,yaw,pitch,size,radius_km,distance_km,tilt,colour,source,ranges}],dirty,drawn}","survey":"{bodies,said}|{error}","seeded":"{name,yaml,said,written}|null","said":"string|null","saved_to":"string|null","saved_package":"string|null"}"#,
    r#"{"choice":"3d","body":{"index":1,"pitch":4.0}}"#,
);

const TAB: MethodDef = def(
    m::ENV_TAB,
    "A section of the World's Sky tool or its Light tool (docs/apps/studio/light-lens.md, \"Sections\"): `tab` takes the tool that has it and opens it there: sun, sky, clouds, world, weather, fog and air are Sky's; bounce, bake (ick custom maps only) and more are Light's. Without it only reads. The tool draws it at its next frame. Answers the section asked for last and every id",
    r#"{"tab?":"sun|sky|clouds|fog|world|weather|air|bounce|bake|more"}"#,
    r#"{"tab":"string","tabs":"[string]"}"#,
    r#"{"tab":"sky"}"#,
);

pub struct EnvApi;

impl Provider for EnvApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![GET, SET, SUN, SKY, TAB]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::ENV_GET => Some(Ok(env::json(app, Instant::now()))),
            m::ENV_SET => Some(set(app, &P(params))),
            m::ENV_SUN => Some(sun(app, &P(params))),
            m::ENV_SKY => Some(sky(app, &P(params))),
            m::ENV_TAB => Some(tab(app, &P(params))),
            _ => None,
        }
    }
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

/// A save's package (`env::save_target`: the edit target, else Unsorted),
/// made before anything changes.
fn save_target(app: &App) -> Result<String, agent_proto::RpcError> {
    env::save_target(app).map_err(|why| err(code::FAILED, why))
}

/// A save: REFUSED with the store's reason.
fn save_now(app: &mut App) -> Result<env::Saved, agent_proto::RpcError> {
    save_target(app)?;
    env::save_for_target(app).map_err(refused)
}

/// `time`: hours, or a word or clock `env::hour_of` reads ("evening" is
/// 18.5, "6pm" 18).
fn time_of(p: &P) -> Result<Option<f32>, agent_proto::RpcError> {
    match p.get("time") {
        None => Ok(None),
        Some(Value::String(text)) => env::hour_of(text).map(Some).ok_or_else(|| {
            let words: Vec<&str> = env::TIME_WORDS.iter().map(|(w, _)| *w).collect();
            err(
                code::INVALID_PARAMS,
                format!("time: hours 0 to 24, a clock (18:30, 6pm) or one of {}, not {text:?}", words.join(", ")),
            )
        }),
        Some(_) => p.opt_f32("time"),
    }
}

fn exposure_patch(current: sky_light::exposure::ExposureDoc, edit: &Value) -> Result<sky_light::exposure::ExposureDoc, String> {
    if edit.is_null() {
        return Ok(Default::default());
    }
    let mut merged = current.json();
    for (key, value) in edit.as_object().ok_or("exposure must be an object or null")? {
        merged[key] = value.clone();
    }
    sky_light::exposure::ExposureDoc::from_json(&merged)
}

#[test]
fn exposure_partial_edits_hold_other_dials_and_check_the_whole_range() {
    let old = sky_light::exposure::ExposureDoc { target: -3.0, ..Default::default() };
    let changed = exposure_patch(old, &json!({"day_max": 0.6})).unwrap();
    assert_eq!(changed.target, -3.0);
    assert_eq!(changed.day_max, 0.6);
    assert_eq!(changed.night_max, old.night_max, "the night's max is held");
    // The whole range is checked: the night's band holds the day's, so a
    // day_max past the held night_max (0.75 by default) needs one with it.
    assert!(exposure_patch(old, &json!({"day_max": 1.5})).is_err());
    assert!(exposure_patch(old, &json!({"day_max": 1.5, "night_max": 1.5})).is_ok());
    assert!(exposure_patch(changed, &json!({"night_max": 0.5})).is_err());
    assert_eq!(exposure_patch(changed, &Value::Null).unwrap(), Default::default());
}

fn set(app: &mut App, p: &P) -> Reply {
    env::ensure(app).map_err(refused)?;
    if let Some(c) = p.get("clusters") {
        if p.0.as_object().is_none_or(|o| o.len() != 1) {
            return Err(err(code::INVALID_PARAMS, "clusters takes no other edits"));
        }
        return clusters::set(app, c);
    }
    if let Some(choice) = p.opt_str("compare")? {
        if p.0.as_object().is_none_or(|o| o.len() != 1) {
            return Err(err(code::INVALID_PARAMS, "compare takes no other edits"));
        }
        let retail = match choice {
            "retail" => true, "dynamic" => false,
            _ => return Err(err(code::INVALID_PARAMS, "compare takes retail or dynamic")),
        };
        env::compare(app, retail);
        let mut result = env::json(app, Instant::now());
        result["sent"] = json!({"lighting": choice});
        return Ok(result);
    }
    let save = p.bool("save")?;

    // The new draft, checked whole before anything changes.
    let state = &app.pairing.environment;
    let mut doc = if p.bool("revert")? {
        env::EnvDoc { clouds: state.draft.clouds.clone(), ..state.saved.clone().unwrap_or_default() }
    } else {
        state.draft.clone()
    };
    // A level with a sky of its own keeps the clock there, not in the draft.
    let own_sky = env::own_sky(app);
    let kind = match p.opt_str("cycle")? {
        None => None,
        Some(text) => Some(
            CycleKind::parse(text)
                .ok_or_else(|| err(code::INVALID_PARAMS, format!("cycle is static, cycle or scripted, not {text:?}")))?,
        ),
    };
    let was = doc.kind;
    doc.kind = kind.unwrap_or(was);
    let period = p.opt_f32("period_minutes")?;
    if let Some(v) = period {
        doc.period_minutes = v;
    }
    let start = p.opt_f32("start_hour")?;
    if let Some(v) = start {
        doc.start_hour = v;
    }
    if let Some(v) = p.opt_f32("strength")? {
        if own_sky {
            return Err(refused(env::STRENGTH_IS_THE_SKYS));
        }
        doc.strength = v;
    }
    if p.bool("own_sun")? {
        doc.hour = None;
        doc.sun = None;
    }
    // `cloud_cover: null` gives the source's back.
    let cover = match p.0.get("cloud_cover") {
        None => None,
        Some(_) => {
            let c = p.opt_f32("cloud_cover")?;
            if c.is_some_and(|c| !(0.0..=1.0).contains(&c)) {
                return Err(err(code::INVALID_PARAMS, "cloud_cover is 0 (clear) to 1 (overcast)"));
            }
            if clouds::in_its_sky(app) {
                return Err(refused(clouds::IN_ITS_SKY));
            }
            if !clouds::has_layer(app) {
                return Err(refused(clouds::find(app).map_or_else(|w| w, |t| format!("{} has no clds tag: clouds.save {{add: true}} makes one", t.map))));
            }
            Some(c)
        }
    };
    // `world_tag`: give the map its own `wrld` tag, or take it away.
    let world_tag_op = match p.opt_str("world_tag")? {
        None => None,
        Some(op @ ("add" | "remove")) => {
            if p.get("world").is_some() {
                return Err(err(code::INVALID_PARAMS, "world_tag and world are separate calls: add or remove the tag, then edit it"));
            }
            Some(op.to_owned())
        }
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("world_tag is add or remove, not {other:?}"))),
    };
    let world = match p.get("world") {
        None => None,
        Some(w) => {
            let base = world_tag::world_now(app).ok_or_else(|| {
                refused(world_tag::find(app).map_or_else(|w| w, |t| format!("{} has no wrld tag: the Sky tool's Add world makes one", t.map)))
            })?;
            Some(world_tag::apply_json(&base, w).map_err(|why| err(code::INVALID_PARAMS, why))?)
        }
    };
    if let Some(edit) = p.0.get("night") {
        env::night::parse(edit).map_err(|why| err(code::INVALID_PARAMS, why))?.apply_to(&mut doc.night);
    }
    if let Some(edit) = p.0.get("exposure") {
        doc.exposure = exposure_patch(doc.exposure, edit).map_err(|why| err(code::INVALID_PARAMS, why))?;
    }
    let time = time_of(p)?;
    if let Some(t) = time {
        match doc.kind {
            CycleKind::Scripted => return Err(refused("this map's sun is its script's (cycle scripted): no time to set")),
            CycleKind::Cycle => doc.start_hour = t,
            CycleKind::Static => doc.hour = Some(t),
        }
        doc.sun = None;
    }
    doc.check().map_err(|why| err(code::INVALID_PARAMS, why))?;
    if save {
        save_target(app)?;
    }

    let world_tag_said = match world_tag_op.as_deref() {
        Some("add") => Some(world_tag::add(app).map_err(refused)?),
        Some(_) => Some(world_tag::remove(app).map_err(refused)?),
        None => None,
    };
    let mut sent = None;
    if own_sky {
        let clock = kind.is_some() || period.is_some() || start.is_some() || time.is_some();
        if clock {
            sent = env::set_clock(app, kind, time.or(start.filter(|_| doc.kind == CycleKind::Cycle)), period).map_err(refused)?;
        }
        if p.bool("own_sun")? {
            sent = env::reset_sun(app).map_err(refused)?.or(sent);
        }
        // The rest of the call is the draft's. All the sky decides is in it
        // as the sky has it by now: the clock that was set moved the light.
        let now = &app.pairing.environment.draft;
        if p.0.get("night").is_none() {
            doc.night = now.night.clone();
        }
        doc = env::EnvDoc {
            kind: now.kind,
            hour: now.hour,
            start_hour: now.start_hour,
            period_minutes: now.period_minutes,
            sun: now.sun,
            strength: now.strength,
            own_light: now.own_light,
            ..doc
        };
    }
    if !own_sky || doc != app.pairing.environment.draft {
        crate::app::environment_undo::note_draft(app);
        let state = &mut app.pairing.environment;
        if !own_sky {
            state.hour = match doc.kind {
                CycleKind::Cycle => doc.start_hour,
                _ => doc.hour.unwrap_or(state.hour),
            };
            state.cycle_from = (doc.kind == CycleKind::Cycle).then(|| (Instant::now(), state.hour));
        }
        state.draft = doc;
        sent = Some(env::apply(app).map_err(refused)?);
    }
    let wrote = |w: clouds::Wrote| if w == clouds::Wrote::Tag { "tag" } else { "draft" };
    let cloud_wrote = match cover {
        Some(c) => Some(wrote(clouds::set_cover(app, c, true).map_err(refused)?)),
        None => None,
    };
    let world_wrote = match world {
        Some(w) => {
            world_tag::set(app, w, true).map_err(refused)?;
            Some(if world_tag::find(app).is_ok_and(|t| t.doc.is_some()) { "tag" } else { "draft" })
        }
        None => None,
    };
    let mut tags_saved = Vec::new();
    let saved = if save {
        let to = save_now(app)?;
        if clouds::pending(app).is_ok() {
            tags_saved.push(clouds::save(app).map_err(refused)?);
        }
        if world_tag::pending(app).is_ok() {
            tags_saved.push(world_tag::save(app).map_err(refused)?);
        }
        Some(to)
    } else {
        None
    };
    let mut v = env::json(app, Instant::now());
    v["sent"] = sent.map_or(Value::Null, |s| s.json());
    v["tags"] = json!({"clouds": cloud_wrote, "world": world_wrote});
    v["saved_to"] = json!(saved.as_ref().map(|s| &s.place));
    v["saved_package"] = json!(saved.as_ref().map(|s| &s.package));
    v["tags_saved"] = json!(tags_saved);
    v["world_tag_said"] = json!(world_tag_said);
    Ok(v)
}


fn sun(app: &mut App, p: &P) -> Reply {
    env::ensure(app).map_err(refused)?;
    let (Some(yaw), Some(pitch)) = (p.opt_f32("yaw")?, p.opt_f32("pitch")?) else {
        return Err(err(code::INVALID_PARAMS, "yaw and pitch are degrees"));
    };
    if !(-90.0..=90.0).contains(&pitch) {
        return Err(err(code::INVALID_PARAMS, "pitch is -90 to 90 degrees"));
    }
    let dragged = env::set_sun(app, yaw, pitch).map_err(refused)?;
    let mut v = env::json(app, Instant::now());
    v["path_hour"] = json!(dragged.hour);
    v["sent"] = dragged.sent.map_or(Value::Null, |s| s.json());
    Ok(v)
}

fn tab(app: &mut App, p: &P) -> Reply {
    let custom = app.light_bake_custom_map().is_some();
    if let Some(t) = p.opt_str("tab")? {
        if !custom && crate::app::env_tab::parse(t) == Some("bake") {
            return Err(err(code::REFUSED, "Bake is available only on custom maps made in ick"));
        }
        app.env_tab_show(t).map_err(|why| err(code::INVALID_PARAMS, why))?;
    }
    if !custom && app.env_tab.now == "bake" {
        app.env_tab.now = "sun";
    }
    let tabs: Vec<_> = crate::app::env_tab::IDS.into_iter().filter(|&id| id != "bake" || custom).collect();
    Ok(json!({"tab": app.env_tab.now, "tabs": tabs}))
}

fn sky(app: &mut App, p: &P) -> Reply {
    use sky_light::environment::SkyChoice;
    env::ensure(app).map_err(refused)?;
    let choice = match p.opt_str("choice")? {
        None => None,
        Some(t) => Some(SkyChoice::parse(t).ok_or_else(|| err(code::INVALID_PARAMS, format!("choice is original or 3d, not {t:?}")))?),
    };
    let resurvey = p.bool("resurvey")?;
    let preset = p.opt_str("preset")?;
    let body = p.get("body");
    let save = p.bool("save")?;
    let seed = match p.get("seed") {
        None => None,
        Some(s) => {
            let name = s.get("name").and_then(Value::as_str).ok_or_else(|| err(code::INVALID_PARAMS, "seed.name is the preset's file name (lower case letters, digits and _)"))?;
            let label = s.get("label").and_then(Value::as_str).unwrap_or(name);
            let write = s.get("write").and_then(Value::as_bool).unwrap_or(false);
            let replace = s.get("replace").and_then(Value::as_bool).unwrap_or(false);
            Some((name, label, write, replace))
        }
    };
    // The whole request is checked before any of it is done: the draft it
    // would leave (every pick resolved, every body index and value checked,
    // the save validated). The seed is the first thing written and checks
    // itself whole before it writes. A refusal
    // leaves the draft, the renderer and the files as they were.
    let req = sky3d::Request { choice, resurvey, preset, body: None, save: false };
    sky3d::predict(app, &req).map_err(refused)?;
    if body.is_some() {
        sky3d::predict(app, &sky3d::Request { body, ..req.clone() }).map_err(|why| err(code::INVALID_PARAMS, why))?;
    }
    if save {
        sky3d::predict(app, &sky3d::Request { body, save, ..req }).map_err(refused)?;
        save_target(app)?;
    }
    let mut seeded = Value::Null;
    if let Some((name, label, write, replace)) = seed {
        let s = sky3d::seed_preset(app, name, label, write, replace).map_err(refused)?;
        seeded = json!({"name": name, "yaml": s.yaml, "said": s.said, "written": s.written, "replaced": s.replaced});
    }
    let mut said = None;
    if resurvey {
        said = Some(sky3d::resurvey(app).map_err(refused)?);
    }
    if let Some(name) = preset {
        said = Some(sky3d::choose_preset(app, name).map_err(refused)?);
    } else if let Some(c) = choice {
        said = Some(sky3d::choose(app, c).map_err(refused)?);
    }
    if let Some(b) = body {
        let index = b.get("index").and_then(Value::as_u64).unwrap_or(0);
        sky3d::set_body(app, index as usize, b).map_err(|why| err(code::INVALID_PARAMS, why))?;
    }
    let saved = if save { Some(save_now(app)?) } else { None };
    let survey = match sky3d::survey(app) {
        Ok((bodies, notes)) => json!({"bodies": sky_light::sky3d::json(&bodies), "said": notes}),
        Err(why) => json!({"error": why}),
    };
    Ok(json!({"sky": sky3d::json(app), "survey": survey, "seeded": seeded, "said": said, "saved_to": saved.as_ref().map(|s| &s.place), "saved_package": saved.as_ref().map(|s| &s.package)}))
}
