//! `light.list`, `light.edit`, `light.place` (docs/apps/studio/lighting-editor.md)
//! and `light.new`, `light.presets` and `lighting.at`
//! (docs/apps/studio/level-lights.md): the Lighting tool as socket calls, the
//! same functions its rows call (`app::lighting`, `app::new_light`,
//! `app::light_probe`). A look edit is a tag edit, live in the paired game; a
//! placement's move, bake and own shape, and an add, duplicate or delete, are
//! edits of the open level, one undo step each. Solo and mute go to the game
//! at the next frames (`waiting` until the light's number is read).
use std::time::Instant;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::extract::WORLD_UNIT_M;
use crate::app::lighting::{self, Bake, Edit, LightKind, Switch};
use crate::app::new_light::{self, Beam, Flicker, New, SPHERE, Spec};

const LIST: MethodDef = def(
    m::LIGHT_LIST,
    "Every light of the open level, as the Lighting tool lists it (docs/apps/studio/lighting-editor.md): `rows` in groups `placed` (the open level's light_fixtures), `tag` (the map's ligh tags), `emitter` (the paired game's structure and object glow lights, from sim.lights) and `sun` (each scenario sky's lights). Each row `{id, kind, name, source, tag, placement, colour, intensity, radius, falloff, cone, shape, gel, flicker, position, bake: baked|dynamic|both, live, in_view, bsp, placed, own_shape, to_come, read_only}`; `to_come` is a light whose tag an enabled package adds and the open map does not hold; `live` names the inspector's rows (light.inspect) of the game's lights of it. `kind` and `in_view` filter the answer, as the tool's chips do. `tool` is the tool's state: the selection, its filters, solo and mute",
    r#"{"kind?":"placed|tag|emitter|sun","in_view?":"boolean"}"#,
    r#"{"level":"string|null","paired":"boolean","rows":"[row]","groups":"[{kind,label,count}]","tool":"{selected,hidden,in_view,moving,solo,muted,waiting,said}"}"#,
    "{}",
);

const EDIT: MethodDef = def(
    m::LIGHT_EDIT,
    "Edit one light (`id` from light.list), as the Lighting tool's selected light does: `colour` [r,g,b] 0 to 1, `intensity`, `radius` (a sphere's, else a cone's reach), `falloff`, `cone` (degrees, a cone only), `gel` (a bitm tag, null to take it off), `flare` (a lens tag, null for none), `flicker: false` (takes the brightness and colour animation off), `bake` (dynamic|both|baked) and `position` (a placement). A light tag's look is its tag's fields (live in the game); a placement's look is its tag's, shared by every placement of that tag (`placed`), and its move, bake and own shape (own_shape) are edits of the open level, one undo step a call; the sun takes colour and intensity on its sky tag. Also `select`, `frame` (the World's camera round to it), `switch` (`solo`: every other light of the game off; `mute`: this one off; `all_on`) and `rebake` (its BSP through the bake queue, a custom map only). REFUSED for an emitter's look, a light the level lacks, and what a kind does not take, each saying why; solo and mute need a paired game",
    r#"{"id":"string","colour?":"[r,g,b]","intensity?":"number","radius?":"number","falloff?":"number","cone?":"number","gel?":"string|null","flare?":"string|null","flicker?":"false","bake?":"dynamic|both|baked","position?":"[x,y,z]","select?":"boolean","frame?":"boolean","switch?":"solo|mute|all_on","rebake?":"boolean"}"#,
    r#"{"id":"string","wrote":"[{to:tag|level,path,value}]","light":"row|null","tool":"object","rebake?":"string"}"#,
    r#"{"id":"placed:0","intensity":2.5}"#,
);

const PLACE: MethodDef = def(
    m::LIGHT_PLACE,
    "Add, duplicate, delete or move a scenario light placement, as the Lighting tool's buttons and its World gizmo do: `action` `add {tag, at?}` (a light of ligh tag `tag` at `at`, default the camera's focus: a copy of one of its placements, else a new row with its palette entry), `duplicate {id}` (a copy half a unit beside it), `delete {id}` (the last row takes its place in the list) or `move {id, to}`. Each is an edit of the open level and one undo step, in light.list at once, saved with the level and in the game when the level loads again. REFUSED with no level open, for a placement the level lacks, a tag that is not a light tag of the map and a level with no room for another light",
    r#"{"action":"add|duplicate|delete|move","id?":"string (placed:<i>)","tag?":"string (ligh:<path>)","at?":"[x,y,z]","to?":"[x,y,z]"}"#,
    r#"{"id":"string|null (the placement now)","rows":"integer (placed lights now)","tool":"object"}"#,
    r#"{"action":"duplicate","id":"placed:0"}"#,
);

const NEW: MethodDef = def(
    m::LIGHT_NEW,
    "Make a light at `at` (docs/apps/studio/level-lights.md): one undo step of the open level, with a light tag of its own written to the level's package. Start from a `preset` (light.presets), or from a plain white light of `kind` (default `frustum` when `toward` is given, else `sphere`), and change any of: `colour` [r,g,b] 0 to 1, `brightness`, `reach` (metres: a sphere's radius, else how far it goes), `falloff` (metres to where a cone starts to fade), `cone` (full angle, degrees), `height` (a cone's height over its width), `near` (metres, a cone's width at the light), `gel` (a bitm tag, null for none), `bake` (default dynamic), `shadow`, `flicker` (a style's name, or `{style, hertz, low, high}`: `low` and `high` are parts of the brightness; null for none) and `beam` (the light seen in the air: `{length, start, end}` in metres, `strength`, `colour` (default the light's) and `like`, the MGS2 tag of the map it starts from; null for none). `toward` is the point a cone shines at. `at` and `toward` are the level's own units (`world_unit_m` of light.presets). With `tag` the light uses that light tag and only the row is new: shape and bake may differ from the tag's, and its look is the tag's. A new tag is in no map until its package builds: the row, Save and undo work, `lighting.at` counts it, a play copy has it built in and Export map is refused, naming it. Undo removes the row and leaves the tag in the package. REFUSED with no level open, a cone with no `toward`, a sphere with one, a level with no package or no room, a taken `name`, and a gel or `like` the map does not hold",
    r#"{"at":"[x,y,z]","toward?":"[x,y,z]","preset?":"string","kind?":"sphere|orthogonal|frustum|pyramid","tag?":"string (ligh:<path>)","name?":"string","colour?":"[r,g,b]","brightness?":"number","reach?":"number","falloff?":"number","cone?":"number","height?":"number","near?":"number","gel?":"string|null","bake?":"dynamic|both|baked","shadow?":"boolean","flicker?":"string|{style?,hertz?,low?,high?}|null","beam?":"{length?,start?,end?,strength?,colour?,like?}|null"}"#,
    r#"{"id":"placed:<i>","tag":"string","package":"string|null","files":"[string]","beam":"string|null","light":"row","notes":"[string]"}"#,
    r#"{"at":[0,0,3],"toward":[0,0,0],"preset":"street_lamp"}"#,
);

const PRESETS: MethodDef = def(
    m::LIGHT_PRESETS,
    "The settings `light.new` starts from, each measured from the game's own lights in that sort of place: `{name, label, place, kind, colour, brightness, reach, falloff, cone, height, near, bake, shadow, flicker, beam}`, lengths in metres, angles in degrees, flicker in hertz. `kinds` and `flickers` list the kinds of light and the styles of flicker",
    r#"{}"#,
    r#"{"presets":"[preset]","kinds":"[string]","flickers":"[{name,label}]","world_unit_m":"number"}"#,
    "{}",
);

const AT: MethodDef = def(
    m::LIGHTING_AT,
    "What lights one spot of the open level (docs/apps/studio/level-lights.md): the point `at` of a surface, or the surface under `uv` in the World's picture, facing its own way unless `normal` says. `lights`: each placed light of the BSP with its `state` (`lights`, `blocked` with `blocked_by {at, shader}` and `would_add`, `out_of_reach`, `outside_cone`, `facing_away`, `not_modelled`, `unread` with `why`), its `share` of its full strength and what it `adds`, the brightest first; `suns` the same for the skies' lights; `elsewhere` counts the lights of other BSPs. `adds` is linear light in lightmap units (a page's 255 is 1), as the light bake sums it; `direct` totals it for lights in the lightmaps (`baked`) and drawn live only. `page` is what the lightmaps hold there: `retail` its stored colour, `ours` our bake's light, with neither when the surface has no page (`why`). Rows and tags are as open, unsaved edits included; walls are the saved map's. Answers `state: reading` while the BSP is read: ask again, or `wait` for it and for the lightmaps. REFUSED with no level open, a point on no surface (without `normal`) and a point in no BSP",
    r#"{"at?":"[x,y,z]","uv?":"[u,v] (0 to 1 over the World's picture)","normal?":"[x,y,z]","bsp?":"integer","wait?":"boolean"}"#,
    r#"{"state":"ready|reading","bsp":"integer","point":"[x,y,z]","normal":"[x,y,z]","lights":"[{id,name,tag,state,share,adds,distance,metres,bake,intensity,brightness,blocked_by?,would_add?,why?,note?}]","suns":"[{id,name,tag,state,share,adds,direction,blocked_by?,would_add?}]","elsewhere":"integer","direct":"{baked,live_only}","page":"{page,palette,uv,retail,ours,bake,why?}","warnings":"[string]"}"#,
    r#"{"at":[0,0,0],"wait":true}"#,
);

pub struct LightingApi;

impl Provider for LightingApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![LIST, EDIT, PLACE, NEW, PRESETS, AT]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::LIGHT_LIST => Some(list(app, &p)),
            m::LIGHT_EDIT => Some(edit(app, &p)),
            m::LIGHT_PLACE => Some(place(app, &p)),
            m::LIGHT_NEW => Some(new(app, &p)),
            m::LIGHT_PRESETS => Some(Ok(new_light::presets_json())),
            m::LIGHTING_AT => Some(at(app, &p)),
            _ => None,
        }
    }
}

fn refused(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::REFUSED, why)
}

fn list(app: &mut App, p: &P) -> Reply {
    let kind = match p.opt_str("kind")? {
        None => None,
        Some(k) => Some(LightKind::parse(k).ok_or_else(|| err(code::INVALID_PARAMS, format!("kind is placed, tag, emitter or sun, not {k:?}")))?),
    };
    let in_view = p.bool("in_view")?;
    // The game's lights are read while the tool is looked at.
    app.pairing.light_tools.inspect.wanted = true;
    let rows = lighting::rows(app);
    let groups: Vec<Value> = LightKind::ALL
        .iter()
        .map(|k| json!({"kind": k.name(), "label": k.label(), "count": rows.iter().filter(|r| r.kind() == *k).count()}))
        .collect();
    let rows: Vec<Value> = rows
        .iter()
        .filter(|r| kind.is_none_or(|k| r.kind() == k) && (!in_view || r.in_view))
        .map(lighting::Row::json)
        .collect();
    Ok(json!({
        "level": crate::app::places::here_map(app),
        "paired": app.pairing.published.is_some(),
        "rows": rows,
        "groups": groups,
        "tool": app.lighting_tool.json(),
    }))
}

fn colour_of(p: &P) -> Result<Option<[f32; 3]>, agent_proto::RpcError> {
    let colour = p.opt_vec3("colour")?;
    if colour.is_some_and(|c| c.iter().any(|x| !(0.0..=1.0).contains(x))) {
        return Err(err(code::INVALID_PARAMS, "colour is [r, g, b], each 0 to 1"));
    }
    Ok(colour)
}

/// The gel given: `Some(None)` takes it off.
fn gel_of(p: &P) -> Result<Option<Option<String>>, agent_proto::RpcError> {
    tag_of(p, "gel", "bitm")
}

/// The tag param `name` gives, one of class `class`: `Some(None)` for none.
fn tag_of(p: &P, name: &str, class: &str) -> Result<Option<Option<String>>, agent_proto::RpcError> {
    Ok(match p.0.get(name) {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(s)) if s.is_empty() => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("{name} is a {class} tag or null, not {v}"))),
    })
}

fn bake_of(p: &P) -> Result<Option<Bake>, agent_proto::RpcError> {
    let Some(b) = p.opt_str("bake")? else { return Ok(None) };
    Bake::parse(b).map(Some).ok_or_else(|| err(code::INVALID_PARAMS, format!("bake is dynamic, both or baked, not {b:?}")))
}

/// The edit's fields from the params.
fn edit_of(p: &P) -> Result<Edit, agent_proto::RpcError> {
    let colour = colour_of(p)?;
    let gel = gel_of(p)?;
    let flicker = match p.0.get("flicker") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("flicker is false (to take it off), not {v}"))),
    };
    let bake = bake_of(p)?;
    Ok(Edit {
        colour,
        intensity: p.opt_f32("intensity")?,
        radius: p.opt_f32("radius")?,
        falloff: p.opt_f32("falloff")?,
        cone: p.opt_f32("cone")?,
        gel,
        flare: tag_of(p, "flare", "lens")?,
        flicker,
        bake,
        position: p.opt_vec3("position")?,
    })
}

fn edit(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?.to_owned();
    let e = edit_of(p)?;
    let switch = p.opt_str("switch")?;
    let (select, frame, rebake) = (p.bool("select")?, p.bool("frame")?, p.bool("rebake")?);
    if e.is_empty() && switch.is_none() && !select && !frame && !rebake {
        return Err(err(code::INVALID_PARAMS, "give a field to change, select, frame, switch or rebake"));
    }
    let row = lighting::find(app, &id).ok_or_else(|| refused(format!("the level has no light {id} (light.list lists them)")))?;
    let mut wrote = Vec::new();
    if !e.is_empty() {
        wrote = lighting::edit(app, &id, &e, false).map_err(refused)?;
    }
    if select {
        app.light_pick(Some(id.clone()));
    }
    if frame {
        lighting::frame(app, &row).map_err(refused)?;
    }
    match switch {
        None => {}
        Some("all_on") => app.lighting_tool.all_on(),
        Some(s @ ("solo" | "mute")) => {
            let ask = if s == "solo" { Switch::Solo } else { Switch::Mute };
            lighting::switch(app, &row, ask, Instant::now()).map_err(refused)?;
        }
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("switch is solo, mute or all_on, not {other:?}"))),
    }
    let mut v = json!({
        "id": id,
        "wrote": wrote,
        "light": lighting::find(app, &id).map(|r| r.json()),
        "tool": app.lighting_tool.json(),
    });
    if rebake {
        v["rebake"] = json!(lighting::rebake(app, &row).map_err(refused)?);
    }
    Ok(v)
}

/// A length of the call's, in world units.
fn length(p: &P, k: &str) -> Result<Option<f32>, agent_proto::RpcError> {
    Ok(p.opt_f32(k)?.map(|m| m / WORLD_UNIT_M))
}

/// The flicker given, over the one the light starts with.
fn flicker_of(p: &P, was: Option<Flicker>) -> Result<Option<Flicker>, agent_proto::RpcError> {
    let named = |name: &str| {
        new_light::style(name).ok_or_else(|| {
            let names: Vec<&str> = new_light::STYLES.iter().map(|s| s.name).collect();
            err(code::INVALID_PARAMS, format!("a flicker's style is {}, not {name:?}", names.join(", ")))
        })
    };
    let plain = Flicker { style: &new_light::STYLES[0], hertz: 1.0, low: 0.0, high: 1.0 };
    match p.0.get("flicker") {
        None => Ok(was),
        Some(Value::Null | Value::Bool(false)) => Ok(None),
        Some(Value::String(s)) => Ok(Some(Flicker { style: named(s)?, ..was.unwrap_or(plain) })),
        Some(v @ Value::Object(_)) => {
            let (f, was) = (P(v), was.unwrap_or(plain));
            Ok(Some(Flicker {
                style: f.opt_str("style")?.map_or(Ok(was.style), named)?,
                hertz: f.opt_f32("hertz")?.unwrap_or(was.hertz),
                low: f.opt_f32("low")?.unwrap_or(was.low),
                high: f.opt_f32("high")?.unwrap_or(was.high),
            }))
        }
        Some(v) => Err(err(code::INVALID_PARAMS, format!("flicker is a style's name, {{style, hertz, low, high}} or null, not {v}"))),
    }
}

fn new(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let at = p.vec3("at")?;
    let toward = p.opt_vec3("toward")?;
    let tag = p.opt_str("tag")?.map(str::to_owned);
    let kind = match p.opt_str("kind")? {
        None => None,
        Some(k) => Some(lighting::SHAPES.iter().position(|s| *s == k).ok_or_else(|| err(code::INVALID_PARAMS, format!("kind is {}, not {k:?}", lighting::SHAPES.join(", "))))?),
    };
    let preset = match p.opt_str("preset")? {
        None => None,
        Some(n) => Some(new_light::preset(n).ok_or_else(|| err(code::INVALID_PARAMS, format!("no preset {n:?} (light.presets lists them)")))?),
    };
    if tag.is_some() {
        // The light tag has these, for every light that uses it.
        let look = ["preset", "colour", "brightness", "gel", "shadow", "flicker", "beam", "name"];
        if let Some(k) = look.into_iter().find(|k| p.has(k)) {
            return Err(err(code::INVALID_PARAMS, format!("{k} is the light tag's: leave out tag for a light of its own, or edit the tag (light.edit)")));
        }
    }
    let mut spec = match (&tag, preset) {
        (Some(tag), _) => new_light::spec_of(app, tag).map_err(refused)?,
        (None, Some(preset)) => preset.spec,
        (None, None) => Spec::plain(kind.unwrap_or(if toward.is_some() { new_light::FRUSTUM } else { SPHERE })),
    };
    if let Some(kind) = kind.filter(|k| *k != spec.shape) {
        // The numbers of a ball say nothing about a cone's, nor the reverse.
        if (kind == SPHERE) != (spec.shape == SPHERE) {
            let plain = Spec::plain(kind);
            spec = Spec { reach: spec.reach, falloff: plain.falloff.min(spec.reach), cone: plain.cone, height: plain.height, near: plain.near, ..spec };
        }
        spec.shape = kind;
    }
    if spec.shape == SPHERE
        && let Some(k) = ["falloff", "cone", "height", "near", "gel"].into_iter().find(|k| p.has(k))
    {
        return Err(err(code::INVALID_PARAMS, format!("a sphere light has no {k}: give kind frustum, orthogonal or pyramid")));
    }
    if let Some(c) = colour_of(p)? {
        spec.colour = c;
    }
    if let Some(reach) = length(p, "reach")? {
        // A shorter light fades from as far along as it did.
        if reach < spec.falloff && spec.reach > 0.0 {
            spec.falloff = (spec.falloff * reach / spec.reach).min(reach);
        }
        spec.reach = reach;
    }
    let falloff = length(p, "falloff")?;
    let near = length(p, "near")?;
    let bake = bake_of(p)?;
    let spec = Spec {
        brightness: p.opt_f32("brightness")?.unwrap_or(spec.brightness),
        falloff: falloff.unwrap_or(spec.falloff),
        cone: p.opt_f32("cone")?.unwrap_or(spec.cone),
        height: p.opt_f32("height")?.unwrap_or(spec.height),
        near: near.unwrap_or(spec.near),
        bake: bake.unwrap_or(spec.bake),
        shadow: if p.has("shadow") { p.bool("shadow")? } else { spec.shadow },
        flicker: flicker_of(p, spec.flicker)?,
        ..spec
    };
    let (mut beam, mut beam_colour, mut beam_like) = (spec.beam, None, None);
    match p.0.get("beam") {
        None => {}
        Some(Value::Null | Value::Bool(false)) => beam = None,
        Some(v @ Value::Object(_)) => {
            let b = P(v);
            // As wide at its end as the cone is there, and half as long.
            let length_was = spec.reach * 0.5;
            let plain = Beam {
                length: length_was,
                start: spec.near * 0.5,
                end: spec.near * 0.5 + length_was * (spec.cone * 0.5).to_radians().tan().max(0.05),
                strength: 0.06,
                seen: [40.0, 50.0],
            };
            let was = beam.unwrap_or(plain);
            beam = Some(Beam {
                length: length(&b, "length")?.unwrap_or(was.length),
                start: length(&b, "start")?.unwrap_or(was.start),
                end: length(&b, "end")?.unwrap_or(was.end),
                strength: b.opt_f32("strength")?.unwrap_or(was.strength),
                seen: was.seen,
            });
            beam_colour = colour_of(&b)?;
            beam_like = b.opt_str("like")?.map(str::to_owned);
        }
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("beam is {{length, start, end, strength, colour, like}} or null, not {v}"))),
    }
    let shaped = ["kind", "reach", "falloff", "cone", "height", "near"].into_iter().any(|k| p.has(k));
    let new = New {
        at,
        toward,
        spec: Spec { beam, ..spec },
        tag,
        own_shape: shaped,
        bake,
        name: p.opt_str("name")?.map(str::to_owned),
        gel: gel_of(p)?,
        beam_colour,
        beam_like,
    };
    let made = new_light::make(app, &new).map_err(refused)?;
    app.light_pick(made["id"].as_str().map(str::to_owned));
    Ok(made)
}

/// `placed:<i>` as the placement it names.
fn placement(app: &mut App, p: &P) -> Result<usize, agent_proto::RpcError> {
    let id = p.str("id")?;
    let i = id
        .strip_prefix("placed:")
        .and_then(|i| i.parse::<usize>().ok())
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("id is a placed light, placed:<i>, not {id:?}")))?;
    let n = lighting::placed(app).len();
    if i >= n {
        return Err(refused(format!("the level has {n} placed lights: no placed:{i}")));
    }
    Ok(i)
}

fn at(app: &mut App, p: &P) -> Reply {
    super::scenario::open(app)?;
    let normal = match p.opt_vec3("normal")? {
        None => None,
        Some(n) => {
            let n = scenario_edit::geometry::normalize(n);
            if n == [0.0; 3] {
                return Err(err(code::INVALID_PARAMS, "normal has no direction"));
            }
            Some(n)
        }
    };
    let bsp = p.opt_usize("bsp")?;
    let (point, toward) = match (p.opt_vec3("at")?, p.get("uv")) {
        (Some(at), None) => (at, None),
        (None, Some(uv)) => {
            let uv: Vec<f32> = uv.as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|x| x as f32)).collect()).unwrap_or_default();
            let [u, v] = uv[..] else {
                return Err(err(code::INVALID_PARAMS, "uv is [u, v], each 0 to 1 over the World's picture"));
            };
            if !((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)) {
                return Err(err(code::INVALID_PARAMS, "uv is [u, v], each 0 to 1 over the World's picture"));
            }
            let ray = app.session.camera().ray(u, v, app.frame.picture_aspect.unwrap_or(16.0 / 9.0));
            let hit = app.session.surface_hit(&ray).ok_or_else(|| refused("nothing of the level is under that place in the picture"))?;
            (hit, Some(ray.dir.map(|d| -d)))
        }
        _ => return Err(err(code::INVALID_PARAMS, "give the spot as at or as uv")),
    };
    let ask = crate::app::light_probe::Ask { point, normal, toward, bsp };
    crate::app::light_probe::at(app, &ask, p.bool("wait")?).map_err(refused)
}

fn place(app: &mut App, p: &P) -> Reply {
    let action = p.str("action")?;
    let id = match action {
        "add" => {
            let tag = p.str("tag")?.to_owned();
            let at = match p.opt_vec3("at")? {
                Some(at) => at,
                None => app.session.camera().target,
            };
            Some(lighting::add(app, &tag, at).map_err(refused)?)
        }
        "duplicate" => {
            let i = placement(app, p)?;
            Some(lighting::duplicate(app, i).map_err(refused)?)
        }
        "delete" => {
            let i = placement(app, p)?;
            lighting::delete(app, i).map_err(refused)?;
            None
        }
        "move" => {
            let i = placement(app, p)?;
            let to = p.vec3("to")?;
            let id = format!("placed:{i}");
            lighting::edit(app, &id, &Edit { position: Some(to), ..Edit::default() }, false).map_err(refused)?;
            Some(id)
        }
        other => return Err(err(code::INVALID_PARAMS, format!("action is add, duplicate, delete or move, not {other:?}"))),
    };
    if let Some(id) = &id {
        app.light_pick(Some(id.clone()));
    }
    Ok(json!({
        "id": id,
        "rows": lighting::placed(app).len(),
        "tool": app.lighting_tool.json(),
    }))
}
