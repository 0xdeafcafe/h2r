//! `world.*` and `bench.engine` (docs/apps/studio/frame.md, "One World" and
//! "The game"): what the World draws, a placement moved, and the Engine
//! bench's pass switches and timing rows from the paired game.
//!
//! A move is an edit of the open level, as the World's gizmo makes. The
//! Engine rows are the game's own answers (`render.passes`, `profile.capture`),
//! read by `play::engine`, never measured here.
use scenario_edit::layout::{self, Role};
use scenario_edit::{Command, Value as Field};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::graph::Address;
use crate::app::places;
use crate::app::sky_list::{SkyAction, SkyTab};
use crate::app::{clouds, sky_tags};
use crate::app::world::Source;
use crate::app::world_tool::{self, PickFrom, WorldTool};
use crate::play::engine::{Ask, CLOUDS_PREFIX, Engine, Lighting, PROJECTIONS, projection_of};
use crate::play::look;
use agent_proto::RpcError;

const GET: MethodDef = def(
    m::WORLD_GET,
    "The World's source (docs/apps/studio/frame.md, \"One World\"): `asked` is what was chosen (`game` or `draft`), `source` what is drawn. The Game shows only while a game is on the level Here; with none, or on another level, the Draft shows and `why` says (`The live view is on ascension`). `bring` is true when the game is ick's own and on another level (Bring the game here). `halo1` is the open Halo 1 map read from its source and the way to its live view (docs/apps/studio/frame-world.md, \"A Halo 1 map read from its source\")",
    "{}",
    r#"{"asked":"game|draft","source":"game|draft","why":"string|null","bring":"boolean","here":"string|null","halo1":"{map,way:open|importing|import|no_source}|null","game":"{map,on_here}|null"}"#,
    "null",
);

const SOURCE: MethodDef = def(
    m::WORLD_SOURCE,
    "Choose what the World draws: the `game`'s own frames, or ick's `draft`. The choice is kept; `world.get` says what is drawn when the game is not on this level",
    r#"{"source":"game|draft"}"#,
    r#"{"asked":"game|draft","source":"game|draft","why":"string|null","bring":"boolean","here":"string|null","halo1":"{map,way:open|importing|import|no_source}|null","game":"{map,on_here}|null"}"#,
    r#"{"source":"draft"}"#,
);

const MOVE: MethodDef = def(
    m::WORLD_MOVE,
    "Move a placement of the level Here, as the World's gizmo does: its position in the open level, one undo step, saved with the level. It writes no patch. REFUSED for a placement of another level and one the level lacks",
    r#"{"address":"string (a place: address)","to":"[x, y, z]"}"#,
    r#"{"address":"string","list":"string","index":"integer","position":"[x, y, z]","scope":"{kind:level,map}"}"#,
    r#"{"address":"place:alpha/weapons/0","to":[12.4,-3.1,0.85]}"#,
);

const TOOL: MethodDef = def(
    m::WORLD_TOOL,
    "building_view sets outside, inside or cutaway for a building in hand, with optional zero-based floor. textures opens the level picture sheet with before, now or both. Taking Camera also lists the level cameras. camera picks a level camera index, through looks through it, frame_picture opens the level picture frame. With menu, open Perspective or Show on the next World bar. The World's tool in hand (docs/apps/studio/screens.md, \"The World's tools\"): with `tool` it is taken, as its button on the strip or its key does, with its options bar and its pane; the one in hand is put away first. `tool` is an id of the answer's `tools`; `turn`, `size`, `piece` and `spline` name rotate, scale, place and path. `piece` is what Place puts down at a press, `tag:<class>:<path>` as the Library names a tag, or `kind:<block>` for a new entry of a block; it takes Place when no `tool` is given. `structure` is what a press on the ground or a wall does: true picks that part of the structure, false (as a level opens) picks nothing. Without params it reads. A tool the picture draws is there from the next frame. REFUSED with the tool's own reason when it cannot be taken here (`tools` lists each with why it is `off`); INVALID_PARAMS for a tool there is none of",
    r#"{"tool?":"string","piece?":"string","structure?":"boolean","browse_structures?":"open the Structures shelf in Place","inspect?":"structure.pack key to inspect in Place without adding it","menu?":"perspective|show","camera?":"integer","through?":"boolean","frame_picture?":"boolean","textures?":"before|now|both","building_view?":"outside|inside|cutaway","floor?":"integer","pick_from?":"one|alike: what Place picks the next piece from, the piece itself or it and those like it","tab?":"mood|weather|clouds|sky|air: the tab of the Sky and weather pane to have in front"}"#,
    r#"{"tool":"string","piece":"string|null","pick_from?":"one|alike","pool?":"[string]: the pieces the next one can be","structure":"boolean","tools":"[{id,key,off:string|null}]","cameras?":"[{index,name,opens}]","camera?":"integer|null","through?":"boolean","warning?":"string|null","textures?":"before|now|both","building_view?":"outside|inside|cutaway","floor?":"integer","tab?":"string"}"#,
    r#"{"tool":"move"}"#,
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
    "The lighting of ick's own game (docs/apps/studio/game-view.md, \"Lighting\"): `retail` or `dynamic` (labelled Evolve), the World's Lighting menu. With no `mode` it reads the session's choice. Each choice sends `settings.set graphics.lighting` to the paired game, live. The choice is kept for the session and applies to each game ick starts; with no game it waits for the next start. No package, tag or sim state changes",
    r#"{"mode?":"retail|dynamic"}"#,
    r#"{"mode":"retail|dynamic|null","paired":"boolean","modes":"[{name,label,about}]"}"#,
    r#"{"mode":"dynamic"}"#,
);

const SUN: MethodDef = def(
    m::WORLD_SUN,
    "The live sun of ick's own game (docs/apps/studio/game-view.md, \"Sun\"), the Sun strip under the Lighting menu's Evolve: `time` (a fraction of the day, 0.5 noon, sent to the game as clock hours: the sun goes where the map's world has it, the moon at night), `yaw` and `pitch` in degrees (pitch -90 to 90; either stops the time), `scale` (0 to 2), `sweep` (seconds one day takes, `true` for the chosen speed, `false` to stop; the time of day advances each frame) and `reset` (the tag's sun at scale 1, applied first). With no params it reads. The values go to the paired game as one `render.sun` a frame while the Lighting choice is Evolve; they are kept for the session and sent again to each game ick starts. A private render override: no package, tag or sim state changes. `tag` is the sky's own sun once the game has said it",
    r#"{"time?":"number (0 to 1, 0.5 noon)","yaw?":"number","pitch?":"number","scale?":"number","sweep?":"number|boolean","reset?":"boolean"}"#,
    r#"{"shown":"boolean","paired":"boolean","tag":"{yaw,pitch}|null","time":"number","hours":"number","by_time":"boolean","yaw":"number","pitch":"number","scale":"number","sweeping":"boolean","seconds":"number"}"#,
    r#"{"pitch":35,"scale":1.2}"#,
);

const INSPECT_MODE: MethodDef = def(
    m::INSPECT_MODE,
    "The World's projection of the game's picture (docs/apps/studio/inspect.md, \"Views\"): `Preview | Lighting & art | Full` and each one's fold of modes. With no `name` it reads; `name` sets the paired game's view mode through `render.mode` (`wireframe`, `normals`, `depth`, `overdraw`, `lightmap`, `lightmap_density`, `lightmap_seams`, `lights`; `lit` or null resets). A private view override of the game: no package, tag or sim state changes. REFUSED with no game paired; a mode the game cannot draw (`lights`) gives way to the one before once it answers, and `bench.engine`'s `note` says why",
    r#"{"name?":"string|null"}"#,
    r#"{"paired":"boolean","mode":"string","projection":"preview|lighting_art|full","modes":"[{name,projection}]"}"#,
    r#"{"name":"wireframe"}"#,
);

const CLOUDS_PARAMS: MethodDef = def(
    m::CLOUDS_PARAMS,
    "The volumetric clouds panel (docs/apps/studio/benches.md, G5; docs/engine/native-render/post/clouds.md, \"Tuning live\"): the paired game's cloud parameters, the `clouds.*` its `render.param` lists and no others, each with its value in the layer in force (`set`: an override set this session, else the map's `clds` tag's) and what it does; the map, the layer's source and the layer in force as YAML (`render.clouds`). The layer itself is the map's `clds` tag, edited and saved through `env.set`, `edit.set` and `clouds.save`. Read about every two seconds while the panel is read; the first read after pairing is empty until the game answers. With no game paired the list is empty and `paired` is false",
    "{}",
    r#"{"paired":"boolean","offered":"boolean","params":"[{name,field,value,set,about}]","map":"string|null","source":"package|level|none|null","yaml":"string|null","note":"string|null"}"#,
    "{}",
);

const CLOUDS_SET: MethodDef = def(
    m::CLOUDS_SET,
    "Set one of the paired game's cloud parameters live (`render.param` on `clouds.<field>`): `name` is a field (`coverage`, `wind.x`, `sun_tint.r`) or its `clouds.` name, `value` a number, or null for the map's `clds` tag's. The game puts it over the tag's layer at its next frame and keeps it across map loads until reset; a value the layer cannot run on is left out and the game's log says why. Answers at once; `clouds.params` reads the result. REFUSED with no game paired; INVALID_PARAMS for a name the game does not list. A private render override: no package, tag or sim state changes (the tag is edited with `env.set {cloud_cover}`, `edit.set` or the Clouds panel)",
    r#"{"name":"string","value":"number|null"}"#,
    r#"{"requested":"boolean","name":"string","value":"number|null"}"#,
    r#"{"name":"coverage","value":0.7}"#,
);

const CLOUDS_SAVE: MethodDef = def(
    m::CLOUDS_SAVE,
    "Save the map's cloud layer, its `clds` tag (docs/apps/studio/light-lens.md, \"Clouds and the world as tags\"; docs/engine/native-render/post/clouds.md, \"The cloud tag\"): the layer now (the open map's tag as edited, or the fields kept over the source while the open map holds none) into the source of the `content/sky` item that gives the map its tag (`tags/<name>.clds.yaml`, the package the game read, else the checkout's). Only the fields that differ from the source change, each `fields` line in place, comments kept; `shared_with` names the other maps the item takes, which change too. `add: true` on a map no item takes plans its own: `tags/<map>.clds.yaml` from the open map's layer (else the defaults) and an item naming the map alone added last to `package.toml`; the map draws it from its next build (a source a `remove` left, `tags/<map>.clds.yaml` with no item, is taken back as it is). `remove: true` plans the opposite: the item that gives the map its tag names it no more (an item of the map alone goes from `package.toml`; its source stays), so the map keeps the clouds its sky paints from its next build; written, the viewport shows those at once: the renderer's layer, every `clouds.*` override over it and the open map's tag until its next build are all out of the picture (taken back by `add`). Without `write` it answers the plan (`map`, `file`, `new_item`, `changes`, `files` with `before` and `after`); `write: true` writes it, refused when a file changed since. No game needed. REFUSED with no level open and no game paired, with no item for the map (without `add`, or with `remove`), with an item already (with `add`), with an item whose `maps` is a scope (with `remove`), with both `add` and `remove`, with nothing changed, or when the source would not read back as the layer",
    r#"{"write?":"boolean","add?":"boolean","remove?":"boolean"}"#,
    r#"{"written":"boolean","map":"string","file":"string","new_item":"boolean","changes":"[string]","files":"[{path,new,before,after}]","shared_with":"string|null"}"#,
    r#"{"write":true}"#,
);

const CLOUDS_STYLE: MethodDef = def(
    m::CLOUDS_STYLE,
    "Put a cloud style on the map's `clds` tag, as a card of the Clouds pane does (docs/apps/studio/clouds-editor.md, \"Ready-made\"): `name` one of cumulus, cumulonimbus (the card Nimbus), torn, stratocumulus, altocumulus, cirrus, stratus, overcast, clear. A style sets the layer's shape (cover, base, depth, density, cloud type, billows or wisps, towers or decks, stretch, curl, detail, softness, edges, its noise tiles and the cirrus) and places the clouds itself, so the painted sky no longer does (`own_place`); it keeps the light, the wind, the offset and the reach. One undo step; a tag edit (live on a paired game through edit.batch) while the open map holds the tag, else kept over the source; `clouds.save` writes it. Without `name`, the styles. REFUSED with no level open and no game paired, or on a map with no `clds` tag; INVALID_PARAMS for another name",
    r#"{"name?":"string"}"#,
    r#"{"style":"string|null","wrote":"tag|draft|null","layer":"{field:number}|null","styles":"[{name,label,about}]"}"#,
    r#"{"name":"cumulus"}"#,
);

const CLOUDS_RENDER: MethodDef = def(
    m::CLOUDS_RENDER,
    "Write a 3D picture of the map's cloud layer as a PNG (docs/apps/studio/clouds-editor.md, \"The pictures\"): the game's own cloud march over a plain sky, lit by the map's sun at the hour (else the layer's own), from a camera that goes round the slab's middle above the origin (`yaw` and `pitch` in degrees, `zoom` a share of the framing), still after its settling frames. `style` draws a style over the layer without putting it on the tag. `path` the PNG (never into a Git checkout); `size` [w,h] (default [960,540]). `cloud_share` is the share of pixels the clouds changed from the plain sky. NO_GPU with no renderer: nothing else stands in. REFUSED with no level open and no game paired, or on a map with no `clds` tag",
    r#"{"path":"string","size?":"[w,h]","yaw?":"number","pitch?":"number","zoom?":"number","style?":"string"}"#,
    r#"{"path":"string","width":"integer","height":"integer","sun":"[x,y,z]","camera":"{position,forward,fov_deg}","style":"string|null","cloud_share":"number"}"#,
    r#"{"path":"$OUT/clouds.png","size":[96,54]}"#,
);

const LIGHT_PARAMS: MethodDef = def(
    m::LIGHT_PARAMS,
    "The Sky and the Light tool's dials (docs/apps/studio/light-lens.md): every parameter the paired game's `render.param` lists and no others, in groups `sun` (drawn as the Sun strip, `world.sun`), `lightmaps`, `bounce`, `clouds` and `other`, each `{name, label, value, set, about, control}`: `value` the set one, else the game's (a cloud field's from the layer in force), `control` `{kind: slider, min, max}` (widened to take the value), `switch` or `choice` with its `choices`. Also the Sun strip (`sun`), the lighting choice, and the cloud layer's `map`, `source`, `path` and why Save to map cannot run (`save`, null when it can). Read about every two seconds while it is read; empty with no game (`paired` false)",
    "{}",
    r#"{"paired":"boolean","offered":"boolean","groups":"[{id,label,params:[{name,label,value,set,about,control}]}]","sun":"object","lighting":"string|null","clouds":"{map,source,path,save:string|null}","note":"string|null"}"#,
    "{}",
);

const LIGHT_SET: MethodDef = def(
    m::LIGHT_SET,
    "Set one of the paired game's parameters live, as a Sky tool dial does: `render.param {name, value}` at the next frame, `value` a number or null (its default; a `clouds.*` one's is the map's `clds` tag's). A second set before the frame replaces the first, so a dial dragged is one set a frame. The game keeps it across map loads until reset. REFUSED with no game paired; INVALID_PARAMS for a name the game does not list (`light.params` lists them). A private render override: no package, tag or sim state changes (`sky_light.save` saves the atmosphere dials)",
    r#"{"name":"string","value":"number|null"}"#,
    r#"{"requested":"boolean","name":"string","value":"number|null"}"#,
    r#"{"name":"lightmap.scale","value":1.4}"#,
);

pub struct WorldApi;

impl Provider for WorldApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![
            GET,
            SOURCE,
            MOVE,
            TOOL,
            ENGINE,
            INSPECT_MODE,
            LIGHTING,
            SUN,
            CLOUDS_PARAMS,
            CLOUDS_SET,
            CLOUDS_SAVE,
            CLOUDS_STYLE,
            CLOUDS_RENDER,
            SKY_LIGHT_SAVE,
            LIGHT_PARAMS,
            LIGHT_SET,
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::WORLD_GET => Some(Ok(app.world_json())),
            m::WORLD_SOURCE => Some(source(app, &p)),
            m::WORLD_MOVE => Some(place_move(app, &p)),
            m::WORLD_TOOL => Some(tool(app, &p)),
            m::BENCH_ENGINE => Some(engine(app, &p)),
            m::INSPECT_MODE => Some(inspect_mode(app, &p)),
            m::WORLD_LIGHTING => Some(lighting(app, &p)),
            m::WORLD_SUN => Some(sun(app, &p)),
            m::CLOUDS_PARAMS => Some(clouds_params(app)),
            m::CLOUDS_SET => Some(clouds_set(app, &p)),
            m::CLOUDS_SAVE => Some(clouds_save(app, &p)),
            m::CLOUDS_STYLE => Some(clouds_style(app, &p)),
            // `clouds.render` needs the API's GPU: `Api::clouds_render`.
            m::SKY_LIGHT_SAVE => Some(sky_light_save(app, &p)),
            m::LIGHT_PARAMS => Some(light_params(app)),
            m::LIGHT_SET => Some(light_set(app, &p)),
            _ => None,
        }
    }
}

/// `world.source`: for tests. The World's source follows Play (the game)
/// and Stop (the Draft); this sets it underneath them.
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
        .ok_or_else(|| err(code::REFUSED, format!("the level Here has no placement {text}")))?;
    let field = layout::block(place.kind)
        .role(Role::Position)
        .ok_or_else(|| err(code::REFUSED, format!("{text} has no position to move")))?;
    let mut command = Command::set(place.kind, place.index, field.name, Field::Vec3(to));
    command.label = format!("Move {} #{}", place.list, place.index);
    app.session
        .apply(command)
        .map_err(|e| err(code::REFUSED, format!("{text}: {e}")))?;
    Ok(json!({
        "address": a.to_string(),
        "list": place.list,
        "index": place.index,
        "position": to,
        "scope": {"kind": "level", "map": place.map},
    }))
}

/// `inspect.mode`: the World's view mode (`render.mode` on the paired game,
/// asked once a frame by `Play::engine_pump`).
fn inspect_mode(app: &mut App, p: &P) -> Reply {
    let paired = app.pairing.has_game();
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

/// `clouds.params`: the cloud parameters Studio holds, read now.
fn clouds_params(app: &mut App) -> Reply {
    app.pairing.engine.refresh_now();
    let paired = app.pairing.has_game();
    Ok(app.pairing.engine.clouds_json(paired, true))
}

/// A set's `value`: a finite number, or null for the default.
fn set_value(p: &P) -> Result<Option<f64>, RpcError> {
    match p.0.get("value") {
        Some(Value::Null) => Ok(None),
        Some(v) => match v.as_f64() {
            Some(n) if n.is_finite() => Ok(Some(n)),
            _ => Err(err(code::INVALID_PARAMS, format!("value is a number or null, not {v}"))),
        },
        None => Err(err(code::INVALID_PARAMS, "value: a number, or null for the default")),
    }
}

/// One parameter Studio holds, set through [`Engine::set_param`] in the
/// renderer's state; `which` names the list a refusal points at.
///
/// [`Engine::set_param`]: crate::play::engine::Engine::set_param
fn set_listed(app: &mut App, name: &str, value: Option<f64>, which: &str) -> Reply {
    app.pairing.engine.refresh_now();
    if app.pairing.engine.param(name).is_none() {
        return Err(err(code::INVALID_PARAMS, format!("no parameter {name:?} ({which} lists them)")));
    }
    crate::app::environment_undo::set_dial(app, name, value);
    Ok(json!({"requested": true, "name": name, "value": value}))
}

/// `clouds.set`: one cloud parameter for the game.
fn clouds_set(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?;
    let value = set_value(p)?;
    let full = if name.starts_with(CLOUDS_PREFIX) { name.to_owned() } else { format!("{CLOUDS_PREFIX}{name}") };
    set_listed(app, &full, value, "clouds.params")
}

const SKY_LIGHT_SAVE: MethodDef = def(
    m::SKY_LIGHT_SAVE,
    "Save to map for the sky light (docs/apps/studio/light-lens.md): the atmosphere dials set this session (`sky.authored`, `sky.cloud`, `sky.repaint`, `atmo.rayleigh`, `atmo.mie`, `atmo.albedo`, `atmo.scale`, `fog.aerial`), at their values in force on the paired game (`render.clouds`' `sky_light`), written into the map's `sky-light` item of `content/sky` (the package the game read, else the checkout's). An item naming this map alone has its file edited in place, only the set fields' lines changing; a map sharing an item, or with none, gets a file `<map>.light.yaml` of its own (from the one in force, else the defaults) and an item naming it alone added last to `package.toml`. Without `write` it answers the plan; with `write: true` it writes it, refused when a file changed since. REFUSED with no game paired, before the game's item has every set in it, with no dial set, or with no package",
    r#"{"write?":"boolean"}"#,
    r#"{"written":"boolean","map":"string","file":"string","new_item":"boolean","changes":"[string]","files":"[{path,new,before,after}]"}"#,
    r#"{"write":true}"#,
);

/// `light.params`: the Sky tool's dials, read now.
fn light_params(app: &mut App) -> Reply {
    app.pairing.engine.refresh_now();
    let paired = app.pairing.has_game();
    Ok(look::json(&app.pairing.engine, paired, true))
}

/// `light.set`: any parameter Studio holds, as a dial sets it.
fn light_set(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?.to_owned();
    let value = set_value(p)?;
    set_listed(app, &name, value, "light.params")
}

/// `clouds.save`: the plan of the `clds` tag's save into its source (or,
/// with `add`, of a source and item of the map's own), written with
/// `write`.
fn clouds_save(app: &mut App, p: &P) -> Reply {
    let add = p.bool("add")?;
    let remove = p.bool("remove")?;
    if add && remove {
        return Err(err(code::REFUSED, "add and remove are each other's opposite: pass one"));
    }
    let write = p.bool("write")?;
    let shared = clouds::find(app).ok().and_then(|t| t.item.and_then(|i| i.shared(&t.map)));
    if remove {
        let plan = clouds::plan_remove(app).map_err(|why| err(code::REFUSED, why))?;
        if write {
            clouds::remove(app).map_err(|why| err(code::REFUSED, why))?;
        }
        let mut v = plan.json();
        v["written"] = json!(write);
        v["shared_with"] = json!(shared);
        return Ok(v);
    }
    if add && write {
        let plan = clouds::plan_add(app).map_err(|why| err(code::REFUSED, why))?;
        clouds::add(app).map_err(|why| err(code::REFUSED, why))?;
        let mut v = plan.json();
        v["written"] = json!(true);
        v["shared_with"] = json!(null);
        return Ok(v);
    }
    let plan = if add { clouds::plan_add(app) } else { clouds::plan_save(app) }.map_err(|why| err(code::REFUSED, why))?;
    if write {
        sky_tags::write(&plan).map_err(|why| err(code::REFUSED, why))?;
    }
    let shared = if add { None } else { shared };
    if write {
        clouds::wrote(app);
    }
    let mut v = plan.json();
    v["written"] = json!(write);
    v["shared_with"] = json!(shared);
    Ok(v)
}

/// The styles, for `clouds.style`'s answer.
fn styles_json() -> Value {
    Value::Array(
        crate::app::clouds_style::STYLES
            .iter()
            .map(|s| json!({"name": s.name, "label": s.label, "about": s.about}))
            .collect(),
    )
}

/// The shape fields of `layer`, by name.
fn shape_json(layer: &sky_clouds::SkyClouds) -> Value {
    let mut out = serde_json::Map::new();
    for f in crate::app::clouds_style::SHAPE {
        out.insert(f.to_owned(), json!(layer.field(f)));
    }
    Value::Object(out)
}

/// `clouds.style`: a style put on the map's layer.
fn clouds_style(app: &mut App, p: &P) -> Reply {
    use crate::app::clouds_style;
    let Some(name) = p.opt_str("name")? else {
        return Ok(json!({"style": null, "wrote": null, "layer": null, "styles": styles_json()}));
    };
    if clouds_style::style(name).is_none() {
        return Err(err(code::INVALID_PARAMS, format!("no cloud style {name:?}: one of {}", clouds_style::names().join(", "))));
    }
    let wrote = clouds_style::apply(app, name).map_err(|why| err(code::REFUSED, why))?;
    let layer = clouds::find(app).ok().and_then(|t| clouds::now(app, &t));
    Ok(json!({
        "style": name,
        "wrote": if wrote == clouds::Wrote::Tag { "tag" } else { "draft" },
        "layer": layer.as_ref().map(shape_json),
        "styles": styles_json(),
    }))
}

/// `clouds.render`: a picture of the clouds as a PNG.
pub(super) fn clouds_render(gpu: &super::view::Gpu, app: &mut App, p: &P) -> Reply {
    use crate::app::{clouds_render, clouds_style, clouds_view};
    let out = std::path::PathBuf::from(p.str("path")?);
    super::docs::outside_git(&out)?;
    let size = super::view::size_param(p, [960, 540])?;
    let style = p.opt_str("style")?;
    let styled = match style {
        Some(name) => Some(clouds_style::style(name).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("no cloud style {name:?}: one of {}", clouds_style::names().join(", ")))
        })?),
        None => None,
    };
    let t = clouds::find(app).map_err(|why| err(code::REFUSED, why))?;
    let base = clouds::now(app, &t)
        .filter(|_| t.found())
        .ok_or_else(|| err(code::REFUSED, format!("{} has no clds tag: clouds.save {{add: true}} makes one", t.map)))?;
    // Without a style, the layer the renderer has in force (the tag's, put
    // there first), as the level's picture draws it.
    clouds::sync(app);
    let layer = styled.map_or_else(|| sky_clouds::get().unwrap_or(base), |s| clouds_style::styled(&base, s));
    let mut orbit = clouds_view::Orbit::default();
    if let Some(y) = p.opt_f32("yaw")? {
        orbit.yaw = y.to_radians();
    }
    if let Some(pt) = p.opt_f32("pitch")? {
        orbit.pitch = pt.to_radians().clamp(-1.45, 1.45);
    }
    if let Some(z) = p.opt_f32("zoom")? {
        orbit.zoom = z.clamp(0.15, 4.0);
    }
    let sun = clouds_render::sun_for(crate::app::sky_pick::lights(app, timeline::host_clock::Instant::now()).map(|l| l.sun), &layer);
    let camera = clouds_view::camera(&layer, &orbit, size);
    let rgba = clouds_render::render_png(&gpu.device, &gpu.queue, &layer, sun, &camera, size, &out).map_err(|why| err(code::FAILED, why))?;
    let sky = clouds_render::sky_colour(clouds_render::dir_of(sun)[2]).map(|c| (c * 255.0).round());
    let changed = rgba
        .chunks(4)
        .filter(|px| (0..3).any(|i| (f64::from(px[i]) - sky[i]).abs() > 6.0))
        .count();
    let share = changed as f64 / (rgba.len() / 4).max(1) as f64;
    Ok(json!({
        "path": out,
        "width": size[0],
        "height": size[1],
        "sun": clouds_render::dir_of(sun),
        "camera": {"position": camera.position, "forward": camera.forward, "fov_deg": clouds_view::FOV_DEG},
        "style": style,
        "cloud_share": share,
    }))
}

/// `sky_light.save`: the same for the sky light's item.
fn sky_light_save(app: &mut App, p: &P) -> Reply {
    save(app, p, look::light_off, look::plan_save_light)
}

/// A Save to map: refused with `off`'s reason, else the plan `plan` makes of
/// the game's `render.clouds` answer, written with `write`.
fn save(
    app: &mut App,
    p: &P,
    off: fn(&Engine) -> Option<String>,
    plan: fn(&Value, Option<&std::path::Path>) -> Result<look::SavePlan, String>,
) -> Reply {
    if !app.pairing.has_game() {
        return Err(err(code::REFUSED, "no game is paired (game.status says why)"));
    }
    let e = &app.pairing.engine;
    if let Some(why) = off(e) {
        return Err(err(code::REFUSED, why));
    }
    let layer = e.cloud_layer.as_ref().expect("off: a layer is held");
    let plan = plan(layer, e.sky_dir().as_deref()).map_err(|why| err(code::REFUSED, why))?;
    let write = p.bool("write")?;
    if write {
        look::write(&plan).map_err(|why| err(code::REFUSED, why))?;
    }
    let mut v = plan.json();
    v["written"] = json!(write);
    Ok(v)
}

/// `world.tool`: the tool in hand, taken as the strip takes it.
fn tool(app: &mut App, p: &P) -> Reply {
    let menu = match p.opt_str("menu")? {
        Some("perspective") => Some(world_tool::WorldViewMenu::Perspective),
        Some("show") => Some(world_tool::WorldViewMenu::Show),
        None => None,
        Some(_) => return Err(err(code::INVALID_PARAMS, "Choose perspective or show")),
    };
    let tools = crate::ui::world_tools();
    let refused = |why: String| err(code::REFUSED, why);
    let asked = p
        .opt_str("tool")?
        .map(|id| {
            let named = match id {
                "turn" => WorldTool::Rotate,
                "size" => WorldTool::Scale,
                "piece" => WorldTool::Place,
                "spline" => WorldTool::Path,
                _ => WorldTool::from_id(id).unwrap_or_default(),
            };
            let known = tools.contains(&named) && (named != WorldTool::Select || id == "select");
            let ids = || tools.iter().map(|t| t.id()).collect::<Vec<_>>().join(", ");
            known.then_some(named).ok_or_else(|| err(code::INVALID_PARAMS, format!("There is no tool {id:?}: tool is one of {}", ids())))
        })
        .transpose()?;
    let piece = p.opt_str("piece")?.map(str::to_owned);
    if let Some(piece) = &piece {
        let known = world_tool::piece_block(piece).is_some() || piece.strip_prefix("tag:").is_some_and(|t| t.split_once(':').is_some_and(|(class, path)| !class.is_empty() && !path.is_empty()));
        if !known {
            return Err(err(code::INVALID_PARAMS, format!("piece is tag:<class>:<path> or kind:<block>, not {piece:?}")));
        }
    }
    let from = match p.opt_str("pick_from")? {
        None => None,
        Some(id) => {
            let known = PickFrom::ALL.into_iter().find(|f| f.id() == id);
            Some(known.ok_or_else(|| err(code::INVALID_PARAMS, format!("pick_from is one or alike, not {id:?}")))?)
        }
    };
    let browse = p.bool("browse_structures")?;
    if browse && (asked != Some(WorldTool::Place) || piece.is_some()) {
        return Err(err(code::INVALID_PARAMS, "Browse structures with Place and no other piece"));
    }
    let inspect = p.opt_str("inspect")?;
    if let Some(key) = inspect {
        if asked.is_some_and(|tool| tool != WorldTool::Place) || piece.is_some() {
            return Err(err(code::INVALID_PARAMS, "Inspect a structure with Place and no other piece"));
        }
        let pack = app.structure_shelf().map_err(refused)?.ok_or_else(|| err(code::NO_DOCUMENT, "Build the structure pack from your disc first"))?;
        if pack.index.get(key).is_none() {
            return Err(err(code::INVALID_PARAMS, "Choose a key from structure.pack"));
        }
    }
    let structure = p.has("structure").then(|| p.bool("structure")).transpose()?;
    let camera = p.opt_usize("camera")?;
    let through = p.has("through").then(|| p.bool("through")).transpose()?;
    let frame = p.has("frame_picture") && p.bool("frame_picture")?;
    let tab = p
        .opt_str("tab")?
        .map(|id| {
            let known = SkyTab::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(id));
            known.ok_or_else(|| err(code::INVALID_PARAMS, "Choose mood, weather, clouds, sky or air"))
        })
        .transpose()?;
    if tab.is_some() && asked.is_some_and(|t| t != WorldTool::Sky) {
        return Err(err(code::INVALID_PARAMS, "tab is a tab of the Sky tool: take that one with it"));
    }
    let asked = asked.or(tab.map(|_| WorldTool::Sky));
    use crate::ui::kit::colour::many::{self, Shows};
    if p.has("building_view") || p.has("floor") {
        use world_tool::BuildingView;
        if asked.is_some_and(|t| t != WorldTool::Building) || piece.is_some() || inspect.is_some() || structure.is_some()
            || camera.is_some() || through.is_some() || frame || menu.is_some() || p.has("textures")
        {
            return Err(err(code::INVALID_PARAMS, "Choose the building preview on its own"));
        }
        let name = p.str("building_view")?;
        let view = BuildingView::ALL.into_iter().find(|v| v.label().eq_ignore_ascii_case(name))
            .ok_or_else(|| err(code::INVALID_PARAMS, "Choose outside, inside or cutaway"))?;
        let floor = p.opt_usize("floor")?;
        if view == BuildingView::Outside && floor.is_some() {
            return Err(err(code::INVALID_PARAMS, "A floor needs Inside or Cutaway"));
        }
        let floors = match (app.building.rooms(), app.building.hand()) {
            (Some(hand), _) => hand.building.floors.len(),
            (None, Some(hand)) => hand.parts.iter().filter(|p| p.kind == building_chunks::Kind::Storey).count(),
            (None, None) => return Err(err(code::REFUSED, "Take a building in hand first")),
        };
        if view != BuildingView::Outside && floor.unwrap_or(0) >= floors {
            return Err(err(code::REFUSED, "This building has no such storey"));
        }
        app.take_world_tool(WorldTool::Building).map_err(refused)?;
        app.world.building_view = view;
        app.world.building_floor = floor.unwrap_or(0);
    } else if let Some(view) = p.opt_str("textures")? {
        if asked.is_some() || piece.is_some() || inspect.is_some() || structure.is_some()
            || camera.is_some() || through.is_some() || frame || menu.is_some()
        {
            return Err(err(code::INVALID_PARAMS, "Open Textures on its own"));
        }
        let shown = match view {
            "before" => Shows::Before, "now" => Shows::Now, "both" => Shows::Both,
            _ => return Err(err(code::INVALID_PARAMS, "Choose before, now or both")),
        };
        if !app.level_colours_open() || !many::textures_open() {
            app.level_textures().map_err(refused)?;
        }
        many::show(shown);
    } else if camera.is_some() || through.is_some() || frame {
        if asked.is_some_and(|t| t != WorldTool::Camera) || piece.is_some() || inspect.is_some() || frame && through == Some(false) {
            return Err(err(code::INVALID_PARAMS, "Choose Camera alone. Framing looks through the selected camera."));
        }
        let pick = camera.or_else(|| app.level_camera().map(|(i, _)| i))
            .ok_or_else(|| err(code::REFUSED, "Pick a level camera first"))?;
        if frame && let Some(why) = app.picture_off() {
            return Err(err(code::REFUSED, why));
        }
        app.pick_level_camera(pick, frame || through.unwrap_or(false)).map_err(refused)?;
        if frame {
            app.frame_picture(true).map_err(refused)?;
        }
    } else if let Some(tool) = asked.or((piece.is_some() || inspect.is_some()).then_some(WorldTool::Place)) {
        app.take_world_tool(tool).map_err(refused)?;
    }
    if let Some(tab) = tab {
        app.sky_act(&SkyAction::Show(tab)).map_err(refused)?;
    }
    if piece.is_some() {
        app.world.browse_structures = false;
        app.structure_shelf.picked = None;
        app.world.piece = piece;
    }
    if let Some(from) = from {
        if from == PickFrom::Alike
            && let Some(why) = app.pick_alike_off()
        {
            return Err(err(code::REFUSED, why));
        }
        app.pick_from(from);
    }
    if browse || inspect.is_some() {
        app.world.browse_structures = browse;
        app.world.piece = None;
        app.world.pieces_asked = true;
        app.frame.library.focus = false;
    }
    if let Some(key) = inspect {
        app.structure_shelf.picked = Some(key.to_owned());
    }
    if let Some(on) = structure {
        app.work_on_structure(on).map_err(refused)?;
    }
    if menu.is_some() {
        app.world.view_menu = menu;
    }
    let tools: Vec<Value> = tools.into_iter().map(|t| json!({"id": t.id(), "key": t.key(), "off": app.world_tool_off(t)})).collect();
    let mut result = json!({"tool": app.world_tool().id(), "piece": app.world.piece, "structure": app.world.structure, "tools": tools});
    if app.world_tool() == WorldTool::Place && app.world.piece.is_some() {
        result["pick_from"] = json!(app.world.pick_from.id());
        result["pool"] = json!(app.pick_pool(app.world.pick_from));
    }
    if app.world_tool() == WorldTool::Sky {
        result["tab"] = json!(app.sky_list.tab.name().to_ascii_lowercase());
    }
    if app.world_tool() == WorldTool::Building && app.building.held().is_some() {
        result["building_view"] = json!(app.world.building_view.label().to_ascii_lowercase());
        if app.world.building_view != world_tool::BuildingView::Outside {
            result["floor"] = json!(app.world.building_floor);
        }
    }
    if app.level_colours_open() && many::textures_open() {
        result["textures"] = json!(match many::shows() { Shows::Before => "before", Shows::Now => "now", Shows::Both => "both" });
    }
    if app.world_tool() == WorldTool::Camera {
        let known = app.follow_level_cameras();
        result["cameras"] = Value::Array(known.own.iter().map(|c| json!({"index": c.index, "name": c.name, "opens": c.opens})).collect());
        result["camera"] = json!(app.cinematics.point);
        result["through"] = json!(app.world.through);
        result["warning"] = json!(known.unsure.or(known.unread.as_deref()));
    }
    Ok(result)
}

/// `world.lighting`: the session's lighting choice, applied by
/// `Play::engine_pump` (a `settings.set graphics.lighting`).
fn lighting(app: &mut App, p: &P) -> Reply {
    if let Some(text) = p.opt_str("mode")? {
        let mode = Lighting::parse(text)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("mode is retail or dynamic (Evolve), not {text:?}")))?;
        app.pairing.engine.choose_lighting(mode);
    }
    let modes: Vec<Value> = Lighting::ALL
        .iter()
        .map(|l| json!({"name": l.name(), "label": l.label(), "about": l.blurb()}))
        .collect();
    let mode = app.pairing.engine.lighting.map(Lighting::name);
    let default = Lighting::game_default().name();
    Ok(json!({"mode": mode, "default": default, "paired": app.pairing.has_game(), "modes": modes}))
}

/// `world.sun`: the Sun strip's values; `Play::engine_pump` sends them as
/// one `render.sun` a frame while the lighting is Dynamic.
fn sun(app: &mut App, p: &P) -> Reply {
    let time = p.opt_f32("time")?;
    if time.is_some_and(|t| !(0.0..=1.0).contains(&t)) {
        return Err(err(code::INVALID_PARAMS, "time is a fraction of the day, 0 to 1 (0.5 noon)"));
    }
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
    if let Some(time) = time {
        sun.set_time(time);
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
    let shown = app.pairing.engine.lighting_shown() == Lighting::Dynamic;
    let mut v = app.pairing.engine.sun.json();
    v["shown"] = json!(shown);
    v["paired"] = json!(app.pairing.has_game());
    Ok(v)
}

fn engine(app: &mut App, p: &P) -> Reply {
    let paired = app.pairing.has_game();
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
