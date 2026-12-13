//! `water.*` (docs/apps/studio/water.md): the Water tool of the World as
//! socket calls, the same functions the pointer calls (`app::water`): the
//! tool in hand and its look dialog, the placed surfaces, the level's own
//! waters, the picked water's style, and the looks the open level offers.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::water::{STYLES, placed_key};

const TOOL: MethodDef = def(
    m::WATER_TOOL,
    "Put the Water tool in hand or away, and pick its look or a surface. It also opens or closes the look dialog and picks the look new water takes (docs/apps/studio/water.md): what Content > Water, the tool's Done and the look picker do. `on` true follows the open level's water (the `water` item of the package edits go to) and asks the game which looks the level has; false puts the tool away and lets go of a gesture in hand. `picker` opens or closes the look dialog. `look` is the look new water takes, and the picked surface's too when one is picked (one undo step); `select` picks one water, a placed surface or one of the level's own (`built_in`) by id; \"\" picks none. `style` styles the picked water `original`, `halo1`, `halo2` or `halo3`, as one undo step that leaves its look alone. Answers the tool's state as water.list does. NO_DOCUMENT with no level open (`why` says so in the editor's words); INVALID_PARAMS for a look, a water or a style that is not there, or a style with nothing picked",
    r#"{"on?":"boolean","picker?":"boolean","look?":"string","select?":"string (a surface or built-in id; \"\" picks none)","style?":"original|halo1|halo2|halo3"}"#,
    r#"{"on":"boolean","picker":"boolean","selected":"string|null","builtin_selected":"string|null","source":"placed|built_in|null","style":"string|null","built_in":"[{id,look,centre,style}]","look":"string","looks":"[string]","map":"string|null","package":"string|null","file":"string|null","surfaces":"[{id,rect,height,look,style}]","reload":"idle|sending|done|refused","reload_why":"string|null","off":"string|null (why water cannot be placed now)","can_undo":"boolean","can_redo":"boolean"}"#,
    r#"{"on":true}"#,
);

const LIST: MethodDef = def(
    m::WATER_LIST,
    "List the water of the open level, placed and built in. Each surface (docs/apps/studio/water.md) with its id, rectangle (`rect` [x0, y0, x1, y1], world units), height (world units), look and style, the level's own waters (`built_in`, as the game listed them), the picked one and its source, the looks the level offers, the package and file the surfaces are written to and where the game stands on loading them (`reload`). Reads the open level's `water` item without putting the tool in hand. NO_DOCUMENT with no level open",
    r#"{}"#,
    r#"{"on":"boolean","picker":"boolean","selected":"string|null","builtin_selected":"string|null","source":"placed|built_in|null","style":"string|null","built_in":"[{id,look,centre,style}]","look":"string","looks":"[string]","map":"string","package":"string","file":"string","surfaces":"[{id,rect,height,look,style}]","reload":"idle|sending|done|refused","reload_why":"string|null","off":"string|null","can_undo":"boolean","can_redo":"boolean"}"#,
    r#"{}"#,
);

const ADD: MethodDef = def(
    m::WATER_ADD,
    "Place a water surface on the open level. A rectangle (docs/apps/studio/water.md) on the ground (`rect` [x0, y0, x1, y1], world units, any two opposite corners), its `height` (world units) and its `look` (one of water.looks; default the one new water takes). What the drag of the Water tool makes, as one undo step: the package's `water` item is written first, then the game is asked to load the level's world again, so the surface shows in the game's picture. `id` names it (default water-<n>). The new surface is picked. NO_DOCUMENT with no level open; INVALID_PARAMS for a rectangle under 0.05 world units a side, a number out of range, a repeated id or a look the level lacks; REFUSED when the package cannot be written",
    r#"{"rect":"[x0,y0,x1,y1]","height":"number","look?":"string","id?":"string"}"#,
    r#"{"id":"string","surface":"{id,rect,height,look,style}","surfaces":"integer"}"#,
    r#"{"rect":[0,0,8,6],"height":1.5,"look":"plain"}"#,
);

const SET: MethodDef = def(
    m::WATER_SET,
    "Change a placed surface. Its `rect` (docs/apps/studio/water.md), `height` or `look`, as one undo step; what moving, resizing, raising its handle and picking another look do. A field not given stays. INVALID_PARAMS for a surface or a look the level lacks, or a rectangle under 0.05 world units a side",
    r#"{"id":"string","rect?":"[x0,y0,x1,y1]","height?":"number","look?":"string"}"#,
    r#"{"surface":"{id,rect,height,look,style}"}"#,
    r#"{"id":"water-1","height":2.0}"#,
);

const REMOVE: MethodDef = def(
    m::WATER_REMOVE,
    "Delete a placed surface, as one undo step (docs/apps/studio/water.md). INVALID_PARAMS for a surface the level lacks",
    r#"{"id":"string"}"#,
    r#"{"removed":"string","surfaces":"integer"}"#,
    r#"{"id":"water-1"}"#,
);

const LOOKS: MethodDef = def(
    m::WATER_LOOKS,
    "List the looks water can take on the open level. The level's own water shaders first (a Halo 3 level's, once the game has said them), then `plain`, which every level offers. `current` is the look new water takes. NO_DOCUMENT with no level open",
    r#"{}"#,
    r#"{"looks":"[string]","current":"string","plain":"string"}"#,
    r#"{}"#,
);

const APPLY: MethodDef = def(
    m::WATER_APPLY,
    "Ask the game to load the open level's world again now. It takes the package's water as it is on disk (what each edit already does): the tool's `reload` says how it went (idle with no game to tell, sending, done, or refused with why). Answers the tool's state as water.list does. NO_DOCUMENT with no level open",
    r#"{}"#,
    r#"{"reload":"idle|sending|done|refused","reload_why":"string|null"}"#,
    r#"{}"#,
);

pub struct WaterApi;

impl Provider for WaterApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![TOOL, LIST, ADD, SET, REMOVE, LOOKS, APPLY]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::WATER_TOOL => Some(tool(app, &p)),
            m::WATER_LIST => Some(list(app)),
            m::WATER_ADD => Some(add(app, &p)),
            m::WATER_SET => Some(set(app, &p)),
            m::WATER_REMOVE => Some(remove(app, &p)),
            m::WATER_LOOKS => Some(looks(app)),
            m::WATER_APPLY => Some(apply(app)),
            _ => None,
        }
    }
}

fn invalid(why: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, why)
}

/// A call that needs a level: its refusal is the Water row's reason.
fn level(app: &App) -> Result<(), agent_proto::RpcError> {
    match app.water_off() {
        Some(why) => Err(err(code::NO_DOCUMENT, why)),
        None => Ok(()),
    }
}

/// An edit's failure: the package it could not write is REFUSED; a bad
/// value is INVALID_PARAMS.
fn failed(why: String) -> agent_proto::RpcError {
    if why.contains("changed on disk") || why.contains("cannot be written") || why.contains("package") || why.contains("No such file") {
        err(code::REFUSED, why)
    } else {
        invalid(why)
    }
}

fn rect_of(k: &str, v: &Value) -> Result<[f32; 4], agent_proto::RpcError> {
    let n: Option<Vec<f32>> = v
        .as_array()
        .filter(|a| a.len() == 4)
        .map(|a| a.iter().filter_map(|x| x.as_f64().filter(|f| f.is_finite()).map(|f| f as f32)).collect());
    match n {
        Some(n) if n.len() == 4 => Ok([n[0], n[1], n[2], n[3]]),
        _ => Err(invalid(format!("{k}: expected [x0, y0, x1, y1] of finite numbers, not {v}"))),
    }
}

fn surface_json(app: &App, s: &level_packs::water_authored::Placed) -> Value {
    json!({"id": s.id, "rect": s.rect, "height": s.height, "look": s.look, "style": app.water_style_of(&placed_key(&s.id))})
}

/// The tool's state: what `water.tool` and `water.list` answer.
fn state(app: &App) -> Value {
    let w = &app.water;
    let (map, package) = match app.water_target() {
        Ok((package, map)) => (Some(map), Some(package)),
        Err(_) => (None, None),
    };
    let file = map.as_deref().map(level_packs::water_authored::file_for);
    let (reload, why) = match &w.reload {
        crate::app::water::Reload::Idle => ("idle", None),
        crate::app::water::Reload::Sending => ("sending", None),
        crate::app::water::Reload::Done => ("done", None),
        crate::app::water::Reload::Refused(why) => ("refused", Some(why.clone())),
    };
    json!({
        "on": w.on,
        "picker": w.picker,
        "selected": w.selected,
        "builtin_selected": w.builtin_selected,
        "source": w.selected.as_ref().map(|_| "placed").or(w.builtin_selected.as_ref().map(|_| "built_in")),
        "style": app.water_selected_key().map(|k| app.water_style_of(&k).to_owned()),
        "built_in": w.built_in.iter().map(|b| json!({"id": b.id, "look": b.look, "centre": b.centre, "style": app.water_style_of(&b.id)})).collect::<Vec<_>>(),
        "look": app.water_look(),
        "looks": app.water_looks(),
        "map": map,
        "package": package,
        "file": file,
        "surfaces": w.doc().surfaces.iter().map(|s| surface_json(app, s)).collect::<Vec<_>>(),
        "reload": reload,
        "reload_why": why,
        "off": app.water_off(),
        "can_undo": w.can_undo(),
        "can_redo": w.can_redo(),
    })
}

fn tool(app: &mut App, p: &P) -> Reply {
    let on = match p.get("on") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| invalid(format!("on: expected true or false, not {v}")))?),
    };
    let picker = match p.get("picker") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or_else(|| invalid(format!("picker: expected true or false, not {v}")))?),
    };
    let look = p.opt_str("look")?;
    let select = p.opt_str("select")?;
    let style = p.opt_str("style")?;
    if let Some(s) = style
        && !STYLES.iter().any(|(k, _)| *k == s)
    {
        return Err(invalid(format!("style: expected original, halo1, halo2 or halo3, not {s:?}")));
    }
    if on == Some(false) {
        app.water_set_tool(false).map_err(failed)?;
        return Ok(state(app));
    }
    if on == Some(true) || look.is_some() || select.is_some() || style.is_some() || picker == Some(true) {
        level(app)?;
        if !app.water.on {
            app.water_set_tool(true).map_err(|why| err(code::NO_DOCUMENT, why))?;
        }
    }
    if let Some(id) = select {
        if id.is_empty() {
            app.water_deselect();
        } else if app.water.doc().get(id).is_some() {
            app.water_select_placed(Some(id.to_owned()));
        } else if app.water.built_in.iter().any(|b| b.id == id) {
            app.water_select_builtin(id).map_err(failed)?;
        } else {
            return Err(invalid(format!(
                "select: no water {id:?}; the level has {} placed and {} built in",
                app.water.doc().surfaces.len(),
                app.water.built_in.len()
            )));
        }
    }
    if let Some(l) = look {
        app.water_pick_look(l).map_err(failed)?;
    }
    if let Some(s) = style {
        app.water_set_style(s).map_err(failed)?;
    }
    if let Some(open) = picker {
        app.water.picker = open;
    }
    Ok(state(app))
}

fn list(app: &mut App) -> Reply {
    level(app)?;
    app.water_follow().map_err(failed)?;
    Ok(state(app))
}

fn add(app: &mut App, p: &P) -> Reply {
    level(app)?;
    let rect = rect_of("rect", p.get("rect").ok_or_else(|| invalid("rect is required: [x0, y0, x1, y1]"))?)?;
    let height = p.opt_f32("height")?.ok_or_else(|| invalid("height is required: the surface's height in world units"))?;
    let id = app.water_add(p.opt_str("id")?, rect, height, p.opt_str("look")?).map_err(failed)?;
    let surface = app.water.doc().get(&id).map(|s| surface_json(app, s));
    Ok(json!({"id": id, "surface": surface, "surfaces": app.water.doc().surfaces.len()}))
}

fn set(app: &mut App, p: &P) -> Reply {
    level(app)?;
    let id = p.str("id")?;
    let rect = p.get("rect").map(|v| rect_of("rect", v)).transpose()?;
    app.water_set(id, rect, p.opt_f32("height")?, p.opt_str("look")?).map_err(failed)?;
    Ok(json!({"surface": app.water.doc().get(id).map(|s| surface_json(app, s))}))
}

fn remove(app: &mut App, p: &P) -> Reply {
    level(app)?;
    let id = p.str("id")?;
    app.water_remove(id).map_err(failed)?;
    Ok(json!({"removed": id, "surfaces": app.water.doc().surfaces.len()}))
}

fn looks(app: &App) -> Reply {
    level(app)?;
    Ok(json!({"looks": app.water_looks(), "current": app.water_look(), "plain": level_packs::water_authored::PLAIN}))
}

fn apply(app: &mut App) -> Reply {
    level(app)?;
    app.water.reload_outbox = true;
    Ok(state(app))
}
