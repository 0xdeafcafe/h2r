//! `world.*` and `bench.engine` (docs/apps/studio/frame.md, "One World" and
//! "The game"): what the World draws and a gizmo move written as a
//! level-scoped patch, and the Engine bench's pass switches and timing rows
//! from the paired game.
//!
//! A move goes through `patches.add` (the edit strip's write), so the
//! World's gizmo, the strip and the API make the same patch. The Engine
//! rows are the game's own answers (`render.passes`, `profile.capture`),
//! read by `play::engine`, never measured here.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::nodes::index_of;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::graph::Address;
use crate::app::places;
use crate::app::world::{self, Source};
use crate::play::engine::{Ask, CLOUDS_PREFIX, Lighting, PROJECTIONS, projection_of};

const GET: MethodDef = def(
    m::WORLD_GET,
    "The World's source (docs/apps/studio/frame.md, \"One World\"): `asked` is what was chosen (`game` or `draft`), `source` what is drawn. The Game shows only while a game is on the level Here; with none, or on another level, the Draft shows and `why` says (`Game is on ascension`). `bring` is true when the game is Studio's own and on another level (Bring the game here)",
    "{}",
    r#"{"asked":"game|draft","source":"game|draft","why":"string|null","bring":"boolean","here":"string|null","game":"{map,on_here}|null"}"#,
    "null",
);

const SOURCE: MethodDef = def(
    m::WORLD_SOURCE,
    "Choose what the World draws: the `game`'s own frames, or Studio's `draft`. The choice is kept; `world.get` says what is drawn when the game is not on this level",
    r#"{"source":"game|draft"}"#,
    r#"{"asked":"game|draft","source":"game|draft","why":"string|null","bring":"boolean","here":"string|null","game":"{map,on_here}|null"}"#,
    r#"{"source":"draft"}"#,
);

const MOVE: MethodDef = def(
    m::WORLD_MOVE,
    "A gizmo move of a placement of the level Here: writes `<list>[<index>].position` of the level's scenario as a `set` patch over that level only, in the write target (else `scratch`), through the edit strip's `patches.add`. Moving the same placement again updates its patch. REFUSED for a placement of another level or one the level lacks. Needs the Index (NOT_YET while it builds)",
    r#"{"address":"string (a place: address)","to":"[x, y, z]","package?":"string"}"#,
    r#"{"address":"string","tag":"string","path":"string","scope":"{kind:level,map}","package":"string","patch":"{id,tag,op,maps,on,effect,resolution}|null","receipt":"{maps,applies,skips,off}"}"#,
    r#"{"address":"place:alpha/weapons/0","to":[12.4,-3.1,0.85]}"#,
);

const ENGINE: MethodDef = def(
    m::BENCH_ENGINE,
    "The Engine bench (docs/apps/studio/frame.md, \"The game\"): the paired game's render pass groups (`passes`: id, label, on, scheduled) with the overrides it holds, and its frame timing (`perf.rows`: frame, busy, then each phase, in ms as mean, p95 and max over `perf.frames`), the same numbers `h2 agent render.passes` and `h2 agent profile.capture '{\"ticks\":30}'` answer, read about every two seconds while the bench is read. `pass` sets one group or op to `off`, `solo` or `on` and `reset` releases every override (the game's private view overrides: no package, tag or sim state changes); the next read shows them. With no game paired the rows are empty and `paired` is false",
    r#"{"pass?":"{id:string, mode:off|solo|on}","reset?":"boolean"}"#,
    r#"{"paired":"boolean","offered":"boolean","passes":"[{id,label,on,scheduled}]","overrides":"[{id,mode}]","perf":"{frames,fps,rows:[{label,mean_ms,p95_ms,max_ms}]}|null","note":"string|null"}"#,
    "{}",
);

const LIGHTING: MethodDef = def(
    m::WORLD_LIGHTING,
    "The lighting of Studio's own game (docs/apps/studio/game-view.md, \"Lighting\"): `retail`, `vibey` or `dynamic`, the World's Lighting menu. With no `mode` it reads the session's choice. Each choice sends `settings.set graphics.lighting` to the paired game, live. The choice is kept for the session and applies to each game Studio starts; with no game it waits for the next start. No package, tag or sim state changes",
    r#"{"mode?":"retail|vibey|dynamic"}"#,
    r#"{"mode":"retail|vibey|dynamic|null","paired":"boolean","modes":"[{name,label,about}]"}"#,
    r#"{"mode":"vibey"}"#,
);

const SUN: MethodDef = def(
    m::WORLD_SUN,
    "The live sun of Studio's own game (docs/apps/studio/game-view.md, \"Sun\"), the Sun strip under the Lighting menu's Dynamic: `yaw` and `pitch` in degrees (pitch -10 to 90), `scale` (0 to 2), `sweep` (seconds one day takes, `true` for the chosen speed, `false` to stop; the time of day advances each frame) and `reset` (the tag's sun at scale 1, applied first). With no params it reads. The values go to the paired game as one `render.sun` a frame while the Lighting choice is Dynamic; they are kept for the session and sent again to each game Studio starts. A private render override: no package, tag or sim state changes. `tag` is the sky's own sun once the game has said it",
    r#"{"yaw?":"number","pitch?":"number","scale?":"number","sweep?":"number|boolean","reset?":"boolean"}"#,
    r#"{"shown":"boolean","paired":"boolean","tag":"{yaw,pitch}|null","time":"number","yaw":"number","pitch":"number","scale":"number","sweeping":"boolean","seconds":"number"}"#,
    r#"{"pitch":35,"scale":1.2}"#,
);

const INSPECT_MODE: MethodDef = def(
    m::INSPECT_MODE,
    "The World's projection of the game's picture (docs/apps/studio/inspect.md, \"Views\"): `Preview | Lighting & art | Full` and each one's fold of modes. With no `name` it reads; `name` sets the paired game's view mode through `render.mode` (`wireframe`, `normals`, `depth`, `overdraw`, `lightmap`, `lightmap_density`, `lightmap_seams`, `lights`; `lit` or null resets). A private view override of the game: no package, tag or sim state changes. REFUSED with no game paired; the game refuses a mode it cannot draw (`lights`) and says why in `bench.engine`'s `note`",
    r#"{"name?":"string|null"}"#,
    r#"{"paired":"boolean","mode":"string","projection":"preview|lighting_art|full","modes":"[{name,projection}]"}"#,
    r#"{"name":"wireframe"}"#,
);

const CLOUDS_PARAMS: MethodDef = def(
    m::CLOUDS_PARAMS,
    "The volumetric clouds panel (docs/apps/studio/benches.md, G5; docs/rewrites/native-render/post/clouds.md, \"Tuning live\"): the paired game's cloud parameters, the `clouds.*` its `render.param` lists and no others, each with its value in the layer in force (`set`: set this session, else the map's item's) and what it does; the map, the layer's source and the layer in force as an item's YAML (`render.clouds`), to paste into the package once tuned. Read about every two seconds while the panel is read; the first read after pairing is empty until the game answers. With no game paired the list is empty and `paired` is false",
    "{}",
    r#"{"paired":"boolean","offered":"boolean","params":"[{name,field,value,set,about}]","map":"string|null","source":"package|level|none|null","yaml":"string|null","note":"string|null"}"#,
    "{}",
);

const CLOUDS_SET: MethodDef = def(
    m::CLOUDS_SET,
    "Set one of the paired game's cloud parameters live (`render.param` on `clouds.<field>`): `name` is a field (`coverage`, `wind.x`, `sun_tint.r`) or its `clouds.` name, `value` a number, or null for the map's item's. The game puts it over the loaded layer at its next frame and keeps it across map loads until reset; a value the layer cannot run on is left out and the game's log says why. Answers at once; `clouds.params` reads the result. REFUSED with no game paired; INVALID_PARAMS for a name the game does not list. A private render override: no package, tag or sim state changes",
    r#"{"name":"string","value":"number|null"}"#,
    r#"{"requested":"boolean","name":"string","value":"number|null"}"#,
    r#"{"name":"coverage","value":0.7}"#,
);

pub struct WorldApi;

impl Provider for WorldApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![GET, SOURCE, MOVE, ENGINE, INSPECT_MODE, LIGHTING, SUN, CLOUDS_PARAMS, CLOUDS_SET]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::WORLD_GET => Some(Ok(app.world_json())),
            m::WORLD_SOURCE => Some(source(app, &p)),
            m::WORLD_MOVE => Some(place_move(app, &p)),
            m::BENCH_ENGINE => Some(engine(app, &p)),
            m::INSPECT_MODE => Some(inspect_mode(app, &p)),
            m::WORLD_LIGHTING => Some(lighting(app, &p)),
            m::WORLD_SUN => Some(sun(app, &p)),
            m::CLOUDS_PARAMS => Some(clouds_params(app)),
            m::CLOUDS_SET => Some(clouds_set(app, &p)),
            _ => None,
        }
    }
}

fn source(app: &mut App, p: &P) -> Reply {
    let text = p.str("source")?;
    let s = Source::parse(text)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("source is game or draft, not {text:?}")))?;
    app.frame.world.asked = s;
    Ok(app.world_json())
}

fn place_move(app: &mut App, p: &P) -> Reply {
    let text = p.str("address")?;
    let a = Address::parse(text).map_err(|e| err(code::INVALID_PARAMS, e))?;
    let rest = match &a {
        Address::Other { kind, rest } if kind == "place" => rest.clone(),
        _ => return Err(err(code::INVALID_PARAMS, "address is a place: address")),
    };
    let to = p.vec3("to")?;
    let place = places::find(app, &rest)
        .map_err(|e| err(code::INVALID_PARAMS, e))?
        .ok_or_else(|| err(code::REFUSED, format!("the level has no placement {text}")))?;
    if places::here_map(app).as_deref() != Some(place.map.as_str()) {
        return Err(err(
            code::REFUSED,
            format!("{text} is not on the level Here: a gizmo moves a placement of the level shown"),
        ));
    }
    let ix = index_of(app)?;
    let scenario = ix
        .maps
        .get(&place.map)
        .and_then(|m| m.scenario.as_ref())
        .ok_or_else(|| err(code::REFUSED, format!("the Index has no scenario for {}", place.map)))?;
    let tag = ::workspace::edits::key_text(scenario);
    let path = world::position_path(&place)
        .ok_or_else(|| err(code::REFUSED, format!("{text} has no position to move")))?;
    let mut write = json!({
        "tag": tag,
        "path": path,
        "value": to,
        "maps": [place.map],
        "label": format!("Move {} #{}", place.list, place.index),
    });
    if let Some(package) = p.opt_str("package")? {
        write["package"] = json!(package);
    }
    let mut answer = super::patches::call(app, m::PATCHES_ADD, &P(&write))?;
    let o = answer
        .as_object_mut()
        .ok_or_else(|| err(code::FAILED, "patches.add answered no object"))?;
    o.insert("address".into(), json!(a.to_string()));
    o.insert("tag".into(), json!(tag));
    o.insert("path".into(), json!(path));
    o.insert("scope".into(), json!({"kind": "level", "map": place.map}));
    Ok(answer)
}

/// A gizmo move of the placement at `address` to `to`, as `world.move`
/// writes it: the World's drag ends here (`App::world_drag_ended`).
pub(crate) fn move_place(app: &mut App, address: &str, to: [f32; 3]) -> Reply {
    place_move(app, &P(&json!({"address": address, "to": to})))
}

/// `inspect.mode`: the World's view mode (`render.mode` on the paired game,
/// asked once a frame by `Play::engine_pump`).
fn inspect_mode(app: &mut App, p: &P) -> Reply {
    let paired = app.pairing.published.is_some();
    // A null name is the reset, which `P::get` would read as absent.
    if let Some(name) = p.0.get("name") {
        let name = match name {
            Value::Null => "lit",
            Value::String(s) => s.as_str(),
            _ => return Err(err(code::INVALID_PARAMS, "name is a mode name or null")),
        };
        if !PROJECTIONS.iter().any(|(_, modes)| modes.contains(&name)) {
            return Err(err(code::INVALID_PARAMS, format!("no mode {name:?}")));
        }
        if !paired {
            return Err(err(code::REFUSED, "no game is paired (game.status says why)"));
        }
        app.pairing.engine.asks.push(Ask::Mode(name.to_owned()));
        app.pairing.engine.mode = (name != "lit").then(|| name.to_owned());
    }
    let mode = app.pairing.engine.mode.as_deref().unwrap_or("lit");
    let slug = |i: usize| ["preview", "lighting_art", "full"][i];
    let modes: Vec<Value> = PROJECTIONS
        .iter()
        .enumerate()
        .flat_map(|(i, (_, modes))| modes.iter().map(move |n| json!({"name": n, "projection": slug(i)})))
        .collect();
    Ok(json!({"paired": paired, "mode": mode, "projection": slug(projection_of(mode)), "modes": modes}))
}

/// `clouds.params`: the game's cloud parameters as `Play::engine_pump`
/// last read them; a read asks for them again.
fn clouds_params(app: &mut App) -> Reply {
    let paired = app.pairing.published.is_some();
    let offered = app.pairing.engine.clouds.is_some();
    app.pairing.engine.clouds_wanted = true;
    Ok(app.pairing.engine.clouds_json(paired, offered))
}

/// `clouds.set`: one cloud parameter for the game, sent by
/// `Play::engine_pump` as a `render.param`.
fn clouds_set(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?;
    let value = match p.0.get("value") {
        Some(Value::Null) => Value::Null,
        Some(v) => match v.as_f64() {
            Some(n) if n.is_finite() => json!(n),
            _ => return Err(err(code::INVALID_PARAMS, format!("value is a number or null, not {v}"))),
        },
        None => return Err(err(code::INVALID_PARAMS, "value: a number, or null for the map's item's")),
    };
    if app.pairing.published.is_none() {
        return Err(err(code::REFUSED, "no game is paired (game.status says why)"));
    }
    let full = if name.starts_with(CLOUDS_PREFIX) { name.to_owned() } else { format!("{CLOUDS_PREFIX}{name}") };
    let listed = app.pairing.engine.clouds.iter().flatten().any(|q| q["name"].as_str() == Some(full.as_str()));
    if !listed {
        return Err(err(
            code::INVALID_PARAMS,
            format!("the game lists no cloud parameter {full:?} (clouds.params lists them)"),
        ));
    }
    app.pairing.engine.asks.push(Ask::Clouds { name: full.clone(), value: value.clone() });
    app.pairing.engine.clouds_wanted = true;
    Ok(json!({"requested": true, "name": full, "value": value}))
}

/// `world.lighting`: the session's lighting choice, applied by
/// `Play::engine_pump` (a `settings.set graphics.lighting`).
fn lighting(app: &mut App, p: &P) -> Reply {
    if let Some(text) = p.opt_str("mode")? {
        let mode = Lighting::parse(text)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("mode is retail, vibey or dynamic, not {text:?}")))?;
        app.pairing.engine.choose_lighting(mode);
    }
    let modes: Vec<Value> = Lighting::ALL
        .iter()
        .map(|l| json!({"name": l.name(), "label": l.label(), "about": l.blurb()}))
        .collect();
    let mode = app.pairing.engine.lighting.map(Lighting::name);
    Ok(json!({"mode": mode, "paired": app.pairing.published.is_some(), "modes": modes}))
}

/// `world.sun`: the Sun strip's values; `Play::engine_pump` sends them as
/// one `render.sun` a frame while the lighting is Dynamic.
fn sun(app: &mut App, p: &P) -> Reply {
    let yaw = p.opt_f32("yaw")?;
    let pitch = p.opt_f32("pitch")?;
    let scale = p.opt_f32("scale")?;
    if scale.is_some_and(|s| s < 0.0) {
        return Err(err(code::INVALID_PARAMS, "scale is at least 0"));
    }
    // None: untouched; Some(None): stop; Some(Some(s)): run, s > 0 a new day length.
    let sweep = match p.get("sweep") {
        None => None,
        Some(Value::Bool(on)) => Some(on.then_some(0.0)),
        Some(v) => match v.as_f64() {
            Some(s) if s.is_finite() && s > 0.0 => Some(Some(s as f32)),
            _ => return Err(err(code::INVALID_PARAMS, format!("sweep is seconds above 0, true or false, not {v}"))),
        },
    };
    let reset = p.bool("reset")?;
    let sun = &mut app.pairing.engine.sun;
    if reset {
        sun.reset();
    }
    if let Some(yaw) = yaw {
        sun.set_yaw(yaw);
    }
    if let Some(pitch) = pitch {
        sun.set_pitch(pitch);
    }
    if let Some(scale) = scale {
        sun.set_scale(scale);
    }
    match sweep {
        Some(Some(s)) => {
            if s > 0.0 {
                sun.day_override(s);
            }
            sun.set_sweeping(true);
        }
        Some(None) => sun.set_sweeping(false),
        None => {}
    }
    let shown = app.pairing.engine.lighting == Some(Lighting::Dynamic);
    let mut v = app.pairing.engine.sun.json();
    v["shown"] = json!(shown);
    v["paired"] = json!(app.pairing.published.is_some());
    Ok(v)
}

fn engine(app: &mut App, p: &P) -> Reply {
    let paired = app.pairing.published.is_some();
    let pass = p.get("pass");
    let reset = p.bool("reset")?;
    if (pass.is_some() || reset) && !paired {
        return Err(err(code::REFUSED, "no game is paired (game.status says why)"));
    }
    if let Some(pass) = pass {
        let pass = P(pass);
        let id = pass.str("id")?.to_owned();
        let mode = pass.str("mode")?;
        if !matches!(mode, "off" | "solo" | "on") {
            return Err(err(code::INVALID_PARAMS, format!("mode is off, solo or on, not {mode:?}")));
        }
        app.pairing.engine.asks.push(Ask::Set { id, mode: mode.to_owned() });
    }
    if reset {
        app.pairing.engine.asks.push(Ask::Reset);
    }
    app.pairing.engine.wanted = true;
    let offered = app.pairing.engine.passes.is_some();
    Ok(app.pairing.engine.json(paired, offered))
}
