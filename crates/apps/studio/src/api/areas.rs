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
                "The open map's BSP areas as the Outliner's and the Inspector's picker lists them: each structure BSP (tag, name, `label` like `BSP foundation_a`, faces) with its clusters and instanced geometry (`target`, `name` like `Cluster 12`, `label` like `Cluster 12 · 340 faces`, faces, whether selected or hovered), the click mode, and the selected and hovered area with its one-line chip",
                "{}",
                r#"{"mode":"objects|geometry","selected":"string|null","hover":"string|null","geometry":"render|collision|both|null (the selected area's kind)","hover_geometry":"render|collision|both|null","collision_view":"off|over|alone","chip":"string|null (the hovered area's, else the selected one's)","bsps":"[{tag,name,label,faces,clusters:[{target,name,label,faces,geometry,selected,hover}],instances:[same]}]"}"#,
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
                m::AREA_RENDERED,
                "Which structure BSP the paired game renders, read back from the game's own status (`at.bsp`, its active BSP), not ick's guess: the scenario's BSPs in the game's order, the switch under way, the World toolbar's label (`Rendered BSP: bsp_02`, `Loading bsp_03…`), whether a held game follows the editor camera into another BSP, and the BSP the World offers to render while the game plays",
                "{}",
                r#"{"label":"string (the World toolbar's)","status":"string (the menu's line)","rendered":"integer|null (the game's active BSP, read back; null with no game on the level)","loading":"integer|null (the BSP a switch waits for)","on_level":"boolean (a game runs the open level)","refusal":"string|null (why a switch can't be sent now)","held":"boolean","follow":"boolean","offer":"integer|null","bsps":"[{index,tag,name,rendered,loading,bounds:{min,max}|null}]"}"#,
                "{}",
            ),
            def(
                m::AREA_RENDER,
                "Switch the BSP the paired game renders, as the World toolbar's Rendered BSP menu does: `bsp` is an index of the scenario's structure BSP block or a BSP's name (`bsp_03`). The game's own `switch_bsp` path stores the request (`sim.bsp.switch {bsp, queue: true}`), so its simulation, lighting and objects follow; once its status reads the BSP the camera frames it. Answered at once with `queued` (watch `area.rendered`'s `loading` and `rendered`). With no game on the level the camera frames the BSP and `refusal` says why nothing switched. `follow` sets whether a held game follows the editor camera. REFUSED for a BSP the level does not have",
                r#"{"bsp?":"integer|string","follow?":"boolean"}"#,
                r#"{"queued":"boolean (a switch went to the game)","framed":"boolean (the camera went to the BSP's bounds now)","label":"string","rendered":"integer|null","loading":"integer|null","refusal":"string|null","follow":"boolean"}"#,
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
            m::AREA_RENDERED => Ok(rendered(app)),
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

fn rendered(app: &mut App) -> Value {
    let list = app.scenario_bsps();
    let r = &app.areas.rendered;
    let (shown, loading) = (r.shown(), r.switch.map(|s| s.to()));
    let bsps: Vec<Value> = list
        .iter()
        .map(|b| {
            json!({
                "index": b.index,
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
        "status": r.status_line(),
        "rendered": shown,
        "loading": loading,
        "on_level": r.live.on_level,
        "refusal": r.refusal(),
        "held": r.live.held,
        "follow": r.follow,
        "offer": r.offer,
        "bsps": bsps,
    })
}

fn render(app: &mut App, p: &P) -> Reply {
    if !app.session.is_open() {
        return Err(err(code::NO_DOCUMENT, "no map is open"));
    }
    if let Some(on) = p.get("follow") {
        let on = on.as_bool().ok_or_else(|| err(code::INVALID_PARAMS, "follow: a boolean"))?;
        app.perform(Action::Area(AreaAction::Follow(on)), false).map_err(refused)?;
    }
    let mut queued = false;
    let mut framed = false;
    if let Some(want) = p.get("bsp") {
        let list = app.scenario_bsps();
        let found = match want {
            Value::Number(n) => n.as_u64().and_then(|i| list.iter().find(|b| u64::from(b.index) == i)),
            Value::String(s) => list.iter().find(|b| b.name.eq_ignore_ascii_case(s)),
            _ => return Err(err(code::INVALID_PARAMS, "bsp: an index or a BSP's name")),
        };
        let Some(index) = found.map(|b| b.index) else {
            let names: Vec<&str> = list.iter().map(|b| b.name.as_str()).collect();
            return Err(err(code::REFUSED, format!("bsp: {want} is not one of the level's structure BSPs ({})", names.join(", "))));
        };
        let before = app.session.camera().target;
        app.perform(Action::Area(AreaAction::Render(index)), false).map_err(refused)?;
        queued = app.areas.rendered.switch.is_some_and(|s| s.to() == index);
        framed = !queued && app.session.camera().target != before;
    }
    let mut out = rendered(app);
    out["queued"] = json!(queued);
    out["framed"] = json!(framed);
    Ok(out)
}
