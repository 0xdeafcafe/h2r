//! `light.list`, `light.edit`, `light.place` (docs/apps/studio/lighting-editor.md)
//! and `lighting.at` (docs/apps/studio/level-lights.md): the Lighting tool as
//! socket calls, the same functions its rows call (`app::lighting`,
//! `app::light_probe`). A look edit is a tag edit, live in the paired game; a
//! placement's move, bake and own shape, and an add, duplicate or delete, are
//! edits of the open level, one undo step each. Solo and mute go to the game
//! at the next frames (`waiting` until the light's number is read).
use std::time::Instant;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::lighting::{self, Bake, Edit, LightKind, Switch};

const LIST: MethodDef = def(
    m::LIGHT_LIST,
    "Every light of the open level, as the Lighting tool lists it (docs/apps/studio/lighting-editor.md): `rows` in groups `placed` (the open level's light_fixtures), `tag` (the map's ligh tags), `emitter` (the paired game's structure and object glow lights, from sim.lights) and `sun` (each scenario sky's lights). Each row `{id, kind, name, source, tag, placement, colour, intensity, radius, falloff, cone, shape, gel, flicker, position, bake: baked|dynamic|both, live, in_view, bsp, placed, own_shape, read_only}`; `live` names the inspector's rows (light.inspect) of the game's lights of it. `kind` and `in_view` filter the answer, as the tool's chips do. `tool` is the tool's state: the selection, its filters, solo and mute",
    r#"{"kind?":"placed|tag|emitter|sun","in_view?":"boolean"}"#,
    r#"{"level":"string|null","paired":"boolean","rows":"[row]","groups":"[{kind,label,count}]","tool":"{selected,hidden,in_view,moving,solo,muted,waiting,said}"}"#,
    "{}",
);

const EDIT: MethodDef = def(
    m::LIGHT_EDIT,
    "Edit one light (`id` from light.list), as the Lighting tool's selected light does: `colour` [r,g,b] 0 to 1, `intensity`, `radius` (a sphere's, else a cone's reach), `falloff`, `cone` (degrees, a cone only), `gel` (a bitm tag, null to take it off), `flicker: false` (takes the brightness and colour animation off), `bake` (dynamic|both|baked) and `position` (a placement). A light tag's look is its tag's fields (live in the game); a placement's look is its tag's, shared by every placement of that tag (`placed`), and its move, bake and own shape (own_shape) are edits of the open level, one undo step a call; the sun takes colour and intensity on its sky tag. Also `select`, `frame` (the World's camera round to it), `switch` (`solo`: every other light of the game off; `mute`: this one off; `all_on`) and `rebake` (its BSP through the bake queue, a custom map only). REFUSED for an emitter's look, a light the level lacks, and what a kind does not take, each saying why; solo and mute need a paired game",
    r#"{"id":"string","colour?":"[r,g,b]","intensity?":"number","radius?":"number","falloff?":"number","cone?":"number","gel?":"string|null","flicker?":"false","bake?":"dynamic|both|baked","position?":"[x,y,z]","select?":"boolean","frame?":"boolean","switch?":"solo|mute|all_on","rebake?":"boolean"}"#,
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
        vec![LIST, EDIT, PLACE, AT]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::LIGHT_LIST => Some(list(app, &p)),
            m::LIGHT_EDIT => Some(edit(app, &p)),
            m::LIGHT_PLACE => Some(place(app, &p)),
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

/// The edit's fields from the params.
fn edit_of(p: &P) -> Result<Edit, agent_proto::RpcError> {
    let colour = p.opt_vec3("colour")?;
    if let Some(c) = colour
        && c.iter().any(|x| !(0.0..=1.0).contains(x))
    {
        return Err(err(code::INVALID_PARAMS, "colour is [r, g, b], each 0 to 1"));
    }
    let gel = match p.0.get("gel") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(s)) if s.is_empty() => Some(None),
        Some(Value::String(s)) => Some(Some(s.clone())),
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("gel is a bitm tag or null, not {v}"))),
    };
    let flicker = match p.0.get("flicker") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(v) => return Err(err(code::INVALID_PARAMS, format!("flicker is false (to take it off), not {v}"))),
    };
    let bake = match p.opt_str("bake")? {
        None => None,
        Some(b) => Some(Bake::parse(b).ok_or_else(|| err(code::INVALID_PARAMS, format!("bake is dynamic, both or baked, not {b:?}")))?),
    };
    Ok(Edit {
        colour,
        intensity: p.opt_f32("intensity")?,
        radius: p.opt_f32("radius")?,
        falloff: p.opt_f32("falloff")?,
        cone: p.opt_f32("cone")?,
        gel,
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
        app.lighting_tool.selected = Some(id.clone());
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
        app.lighting_tool.selected = Some(id.clone());
    }
    Ok(json!({
        "id": id,
        "rows": lighting::placed(app).len(),
        "tool": app.lighting_tool.json(),
    }))
}
