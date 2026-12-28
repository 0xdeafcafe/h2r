//! `area.list`, `area.select`, `area.mode` and `area.hover`: picking a BSP
//! area (a structure BSP's cluster or instanced geometry definition) as the
//! viewport, the Outliner and the Inspector do (docs/tools/mesh-edit/modeling.md,
//! "Picking an area"). Select and mode go through `Action::Area`, so an
//! agent's pick is the window's.

use geometry_edit::Target;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::scenario::refused;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::app::Action;
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::bsp_edit::BspAction;
use crate::app::geometry_kind::CollisionView;

/// The area picker's provider.
#[derive(Default)]
pub struct Areas;

impl Provider for Areas {
    fn methods(&self) -> Vec<MethodDef> {
        let def = |name: &'static str,
                   summary: &'static str,
                   params: &'static str,
                   result: &'static str,
                   example: &'static str| MethodDef {
            name,
            summary,
            params,
            result,
            example,
            planned: None,
        };
        vec![
            def(
                m::AREA_LIST,
                "The open map's BSP areas as the Outliner's and the Inspector's picker lists them: each structure BSP (tag, name, `label` like `BSP foundation_a`, faces) with its clusters and instanced geometry (`target`, `name` like `Cluster 12`, `label` like `Cluster 12 · 340 faces`, faces, whether selected or hovered), the click mode, and the selected and hovered area with its one-line chip. `structure` is what the Level pane's Structure rows show of the structure in hand (the only one, or the one the camera is in): its rooms, how many openings join them and its materials",
                "{}",
                r#"{"mode":"objects|geometry","selected":"string|null","hover":"string|null","geometry":"render|collision|both|null (the selected area's kind)","hover_geometry":"render|collision|both|null","collision_view":"off|over|alone","chip":"string|null (the hovered area's, else the selected one's)","bsps":"[{tag,name,label,faces,clusters:[{target,name,label,faces,geometry,selected,hover}],instances:[same]}]","structure":"{tag,rooms:[{name,target,faces}],openings:number|null,materials:[{name,shader|null}]|null}|null (several parts and the camera is in none)"}"#,
                "{}",
            ),
            def(
                m::AREA_SELECT,
                "Select a BSP area (`target` like `cluster:e1000004:0`; none clears the selection) and frame the camera on it. In geometry mode the area also goes into edit mode (the one open before leaves it, its edits stay); with none, edit mode is left. REFUSED for a target that is not a cluster or instanced geometry of the open map",
                r#"{"target?":"string"}"#,
                r#"{"mode":"objects|geometry","selected":"string|null","hover":"string|null","geometry":"render|collision|both|null (the selected area's kind)","hover_geometry":"render|collision|both|null","collision_view":"off|over|alone","open":"string|null (the target in edit mode)","framed":"boolean (the camera went to the area's bounds)"}"#,
                r#"{"target":"cluster:e1000004:0"}"#,
            ),
            def(
                m::AREA_MODE,
                "What a viewport click does: `objects` picks and moves placements; `geometry` picks the BSP area under the cursor and opens it for editing. Setting `geometry` opens the selected area; setting `objects` leaves edit mode. `collision_view` draws the level's collision `over` the render mesh, `alone`, or not (`off`), by switching the Structure, Level collision and Instance collision layers. With neither, only reads",
                r#"{"mode?":"objects|geometry","collision_view?":"off|over|alone"}"#,
                r#"{"mode":"objects|geometry","label":"string (the toolbar button)","selected":"string|null","hover":"string|null","open":"string|null"}"#,
                r#"{"mode":"geometry"}"#,
            ),
            def(
                m::AREA_HOVER,
                "The area under a ray, as the viewport's hover picks it (the nearest cluster triangle either side): it becomes the hover the viewport outlines, with its chip. A ray that meets none clears the hover",
                r#"{"origin":"[x,y,z]","dir":"[x,y,z]"}"#,
                r#"{"target":"string|null","geometry":"render|collision|both|null","chip":"string|null (`Cluster 12 · BSP foundation_a`)","label":"string|null (the viewport's hover label, the kind first)","distance":"number|null"}"#,
                r#"{"origin":[2,1,5],"dir":[0,0,-1]}"#,
            ),
            def(
                m::AREA_MAP,
                "Write the structure picker's map with its camera marker, including any current preview.",
                r#"{"out":"PNG path outside Git"}"#,
                r#"{"out":"string","width":720,"height":720,"picture_error":"string|null"}"#,
                r#"{"out":"$OUT/bsp.png"}"#,
            ),
            def(
                m::AREA_RENDERED,
                "Read Studio's current structure, the game's separate read-back and optionally locate a point",
                r#"{"at?":{"point":"[x,y,z]"}}"#,
                r#"{"current":"integer|null","why":"game|cinematic|selected|camera|picked|null","follow":"boolean","only":"boolean","at":"integer|null","rendered":"integer|null","loading":"integer|null","picture_error":"string|null","bsps":"array including picture and map (plan|ready|failed) and picture_error"}"#,
                "{}",
            ),
            def(
                m::AREA_RENDER,
                "Pick and frame a structure by index or name, or resume following. Only a held game can switch.",
                r#"{"bsp?":"integer|string","follow?":"boolean","menu?":"boolean","only?":"boolean","at?":{"point":"[x,y,z]"}}"#,
                r#"{"current":"integer|null","why":"string|null","at":"integer|null","queued":"boolean","framed":"boolean","rendered":"integer|null","loading":"integer|null","follow":"boolean","only":"boolean"}"#,
                r#"{"bsp":0}"#,
            ),
        ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::AREA_LIST => Ok(list(app)),
            m::AREA_SELECT => select(app, &p),
            m::AREA_MODE => mode(app, &p),
            m::AREA_HOVER => hover(app, &p),
            m::AREA_MAP => plan(app, &p),
            m::AREA_RENDERED => point(&p).map(|at| rendered(app, at)),
            m::AREA_RENDER => render(app, &p),
            _ => return None,
        })
    }
}

fn id(t: Option<Target>) -> Value {
    t.map_or(Value::Null, |t| json!(t.id()))
}

/// A target's geometry kind as the API spells it (`render`, `collision`,
/// `both`); null with no target.
fn geometry(app: &App, t: Option<Target>) -> Value {
    t.map_or(Value::Null, |t| json!(app.desk().geometry_kind(t).name()))
}

fn state(app: &App) -> Value {
    json!({
        "mode": app.areas.mode.name(),
        "selected": id(app.areas.selected),
        "hover": id(app.areas.hover),
        "geometry": geometry(app, app.areas.selected),
        "hover_geometry": geometry(app, app.areas.hover),
        "collision_view": app.collision_view().name(),
    })
}

fn list(app: &mut App) -> Value {
    app.sync_modeling();
    let groups = app.bsp_groups();
    let (selected, hover) = (app.areas.selected, app.areas.hover);
    let kinds: Vec<(Target, &'static str)> = groups
        .iter()
        .flat_map(|g| g.clusters.iter().chain(&g.instances))
        .map(|r| (r.target, app.desk().geometry_kind(r.target).name()))
        .collect();
    let row = |r: &geometry_edit::areas::AreaRow| {
        json!({
            "target": r.target.id(),
            "geometry": kinds.iter().find(|(t, _)| *t == r.target).map(|(_, k)| *k),
            "name": r.name,
            "label": r.label,
            "faces": r.faces,
            "selected": selected == Some(r.target),
            "hover": hover == Some(r.target),
        })
    };
    let bsps: Vec<Value> = groups
        .iter()
        .map(|g| {
            json!({
                "tag": format!("{:#010x}", g.tag.0),
                "name": g.name,
                "label": g.label,
                "faces": g.faces(),
                "clusters": g.clusters.iter().map(row).collect::<Vec<_>>(),
                "instances": g.instances.iter().map(row).collect::<Vec<_>>(),
            })
        })
        .collect();
    let chip = hover.or(selected).map(|t| app.area_chip(t));
    let mut out = state(app);
    out["structure"] = app.structure_parts().map_or(Value::Null, |parts| {
        json!({
            "tag": parts.tag.map(|t| format!("{:#010x}", t.0)),
            "rooms": parts.rooms.iter().map(|r| json!({"name": r.name, "target": r.target.id(), "faces": r.faces})).collect::<Vec<_>>(),
            "openings": parts.openings,
            "materials": parts.materials.as_ref().map(|all| {
                all.iter().map(|m| json!({"name": m.name, "shader": m.shader.as_ref().map(|(_, path)| path)})).collect::<Vec<_>>()
            }),
        })
    });
    out["chip"] = json!(chip);
    out["bsps"] = json!(bsps);
    out
}

fn select(app: &mut App, p: &P) -> Reply {
    app.sync_modeling();
    let target = match p.opt_str("target")? {
        Some(s) => Some(Target::parse(s).ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                format!("target: {s:?} is not kind:tag:index (cluster:e1000004:0)"),
            )
        })?),
        None => None,
    };
    app.perform(Action::Area(AreaAction::Select(target)), false).map_err(refused)?;
    let framed = target.is_some_and(|t| app.frame_area(t));
    let mut out = state(app);
    out["open"] = id(app.modeling.session.active);
    out["framed"] = json!(framed);
    Ok(out)
}

fn mode(app: &mut App, p: &P) -> Reply {
    app.sync_modeling();
    if let Some(name) = p.opt_str("mode")? {
        let mode = AreaMode::from_name(name).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("mode: {name:?} is not objects or geometry"))
        })?;
        app.perform(Action::Area(AreaAction::Mode(mode)), false).map_err(refused)?;
    }
    if let Some(name) = p.opt_str("collision_view")? {
        let view = CollisionView::from_name(name).ok_or_else(|| {
            err(code::INVALID_PARAMS, format!("collision_view: {name:?} is not off, over or alone"))
        })?;
        app.perform(Action::Bsp(BspAction::CollisionView(view)), false).map_err(refused)?;
    }
    let mut out = state(app);
    out["label"] = json!(app.areas.mode.label());
    out["open"] = id(app.modeling.session.active);
    Ok(out)
}

fn hover(app: &mut App, p: &P) -> Reply {
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "no map is open"));
    }
    let (origin, dir) = (p.vec3("origin")?, p.vec3("dir")?);
    let hit = app.areas.hover_at(&app.session, origin, dir);
    let chip = hit.map(|(t, _)| app.area_chip(t));
    let kind = hit.map(|(t, _)| app.desk().geometry_kind(t));
    let label = kind.zip(chip.as_deref()).map(|(k, c)| k.hover_label(c));
    Ok(json!({
        "target": id(hit.map(|h| h.0)),
        "geometry": kind.map(|k| k.name()),
        "chip": chip,
        "label": label,
        "distance": hit.map(|h| h.1),
    }))
}

fn point(p: &P) -> Result<Option<[f32; 3]>, agent_proto::RpcError> {
    match p.get("at") {
        Some(at) if at.is_object() => P(at).vec3("point").map(Some),
        Some(_) => p.opt_vec3("at"),
        None => p.opt_vec3("point"),
    }
}

fn plan(app: &mut App, p: &P) -> Reply {
    let path = std::path::Path::new(p.str("out")?);
    super::docs::outside_git(path)?;
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "no map is open"));
    }
    app.update_bsp();
    app.refresh_bsp_pictures();
    let pic = app.bsp_map_picture().ok_or_else(|| err(code::REFUSED, "no structures to draw"))?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, e.to_string()))?;
    }
    crate::headless::write_png(path, &pic.rgba, pic.width, pic.height)
        .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
    Ok(json!({
        "out": path, "width": pic.width, "height": pic.height,
        "picture_error": app.areas.rendered.pictures.error(),
    }))
}

fn rendered(app: &mut App, point: Option<[f32; 3]>) -> Value {
    app.update_bsp();
    app.refresh_bsp_pictures();
    let list = app.scenario_bsps();
    let r = &app.areas.rendered;
    let (shown, loading) = (r.shown(), r.switch.map(|s| s.to()));
    let bsps: Vec<Value> = list
        .iter()
        .map(|b| {
            let picture = r.picture_state(b.index);
            json!({
                "index": b.index,
                "picture": picture,
                "map": picture,
                "picture_error": r.pictures.error_for(b.index),
                "label": b.plain(),
                "tag": format!("{:#010x}", b.tag.0),
                "name": b.name,
                "rendered": shown == Some(b.index),
                "loading": loading == Some(b.index),
                "bounds": b.bounds.map(|(min, max)| json!({"min": min, "max": max})),
            })
        })
        .collect();
    json!({
        "label": r.label(),
        "picture_error": r.pictures.error(),
        "status": r.status_line(),
        "rendered": shown,
        "loading": loading,
        "on_level": r.live.on_level,
        "refusal": r.refusal(),
        "held": r.live.held,
        "follow": r.follow,
        "only": r.only,
        "failure": r.failed.as_ref().map(|(_, reason)| reason),
        "current": r.current,
        "why": r.why.map(|why| why.name()),
        "at": point.and_then(|p| app.bsp_at(p)),
        "bsps": bsps,
    })
}

fn render(app: &mut App, p: &P) -> Reply {
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "no map is open"));
    }
    let at = point(p)?;
    app.update_bsp();
    if p.get("bsp").is_some() && app.areas.rendered.live.on_level && !app.areas.rendered.live.held {
        return Err(err(code::REFUSED, "Stop playing before choosing a structure"));
    }
    let flag = |name: &str| p.get(name).map(|v| v.as_bool()
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("{name}: a boolean")))).transpose();
    let (follow, menu, only) = (flag("follow")?, flag("menu")?, flag("only")?);
    if (menu == Some(true) || only == Some(true)) && app.scenario_bsps().len() < 2 {
        return Err(err(code::REFUSED, "This level has no other part to choose"));
    }
    let mut queued = false;
    let mut framed = false;
    if let Some(want) = p.get("bsp") {
        let list = app.scenario_bsps();
        let found = match want {
            Value::Number(n) => n.as_u64().and_then(|i| list.iter().find(|b| u64::from(b.index) == i)),
            Value::String(s) => list.iter().find(|b| b.name.eq_ignore_ascii_case(s)).or_else(|| {
                let mut matches = list.iter().filter(|b| b.plain().eq_ignore_ascii_case(s));
                let first = matches.next()?;
                matches.next().is_none().then_some(first)
            }),
            _ => return Err(err(code::INVALID_PARAMS, "bsp: an index or a BSP's name")),
        };
        let Some(index) = found.map(|b| b.index) else {
            let names: Vec<&str> = list.iter().map(|b| b.name.as_str()).collect();
            return Err(err(code::REFUSED, format!("bsp: {want} is not one of the level's structure BSPs ({})", names.join(", "))));
        };
        if menu == Some(true) { app.refresh_bsp_pictures(); }
        let before = app.session.camera().target;
        app.perform(Action::Area(AreaAction::Render(index)), false).map_err(refused)?;
        queued = app.areas.rendered.switch.is_some_and(|s| s.to() == index);
        framed = app.session.camera().target != before;
    } else if let Some(on) = follow {
        app.perform(Action::Area(AreaAction::Follow(on)), false).map_err(refused)?;
    }
    if menu.is_some() {
        app.areas.rendered.open_menu = menu;
    }
    if let Some(only) = only {
        app.areas.rendered.only = only;
    }
    let mut out = rendered(app, at);
    out["queued"] = json!(queued);
    out["framed"] = json!(framed);
    Ok(out)
}
