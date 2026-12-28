//! Picking a BSP area on the invented textured map (one cluster, the 4 by 4
//! floor at z = 0, two triangles): the picker's list, the hover under a
//! ray, select and frame, and the two click modes
//! (docs/tools/mesh-edit/modeling.md, "Picking an area").

use scenario_edit::geometry::Ray;

use super::*;
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::viewport::{GizmoSurface, Pointer, Press, StageAction, ViewportView};

const FLOOR: &str = "cluster:e1000004:0";

/// The textured map open, no target in edit mode.
fn plain(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_bsp()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    (api, app)
}

/// A pointer straight down at the floor from 5 above `(2, 1)`, in the
/// middle of the picture.
fn over_floor(app: &App) -> Pointer {
    Pointer {
        camera: *app.session.camera(),
        ray: Ray { origin: [2.0, 1.0, 5.0], dir: [0.0, 0.0, -1.0] },
        uv: [0.5, 0.5],
        aspect: 1.0,
    }
}

#[test]
fn the_list_names_each_bsp_and_its_clusters_with_face_counts() {
    let t = Temp::new("area-list");
    let (mut api, mut app) = plain(&t);
    let list = call(&mut api, &mut app, m::AREA_LIST, json!({}));
    assert_eq!(list["mode"], "objects");
    assert_eq!(list["selected"], Value::Null);
    let bsps = list["bsps"].as_array().unwrap();
    assert_eq!(bsps.len(), 1);
    assert!(bsps[0]["label"].as_str().unwrap().starts_with("BSP "), "{}", bsps[0]["label"]);
    let cluster = &bsps[0]["clusters"][0];
    assert_eq!(cluster["target"], FLOOR);
    assert_eq!(cluster["name"], "Cluster 0");
    assert_eq!(cluster["label"], "Cluster 0 · 2 faces");
    assert_eq!(bsps[0]["faces"], 2);
}

#[test]
fn hover_picks_the_cluster_under_the_ray_and_clears_off_it() {
    let t = Temp::new("area-hover");
    let (mut api, mut app) = plain(&t);
    let over = call(&mut api, &mut app, m::AREA_HOVER, json!({"origin": [2, 1, 5], "dir": [0, 0, -1]}));
    assert_eq!(over["target"], FLOOR);
    assert!((over["distance"].as_f64().unwrap() - 5.0).abs() < 1e-3, "{over}");
    let chip = over["chip"].as_str().unwrap();
    assert!(chip.starts_with("Cluster 0 · BSP "), "{chip}");
    let list = call(&mut api, &mut app, m::AREA_LIST, json!({}));
    assert_eq!(list["hover"], FLOOR);
    assert_eq!(list["bsps"][0]["clusters"][0]["hover"], true);
    assert_eq!(list["chip"], chip);
    // Beside the floor, and pointing away from it: nothing, and the hover goes.
    for ray in [json!({"origin": [9, 9, 5], "dir": [0, 0, -1]}), json!({"origin": [2, 1, 5], "dir": [0, 0, 1]})] {
        let off = call(&mut api, &mut app, m::AREA_HOVER, ray);
        assert_eq!((off["target"].clone(), off["chip"].clone()), (Value::Null, Value::Null));
    }
    assert_eq!(app.areas.hover, None);
}

#[test]
fn selecting_an_area_frames_the_camera_on_it_without_editing_in_the_objects_mode() {
    let t = Temp::new("area-select");
    let (mut api, mut app) = plain(&t);
    let r = call(&mut api, &mut app, m::AREA_SELECT, json!({"target": FLOOR}));
    assert_eq!((r["selected"].clone(), r["open"].clone(), r["framed"].clone()), (json!(FLOOR), Value::Null, json!(true)));
    assert_eq!(r["mode"], "objects");
    let camera = app.session.camera();
    assert_eq!(camera.target, [2.0, 2.0, 0.0], "the centre of the 4 by 4 floor");
    assert!(camera.distance > 5.0 && camera.distance < 10.0, "{}", camera.distance);
    assert_eq!(app.modeling.session.active, None);
    let list = call(&mut api, &mut app, m::AREA_LIST, json!({}));
    assert_eq!(list["bsps"][0]["clusters"][0]["selected"], true);

    // A target that is not an area of the map is refused and changes nothing.
    let why = api
        .call(&mut app, m::AREA_SELECT, json!({"target": "cluster:e1000004:9"}))
        .unwrap_err();
    assert!(why.message.contains("not a cluster"), "{}", why.message);
    assert_eq!(app.areas.selected.map(|t| t.id()).as_deref(), Some(FLOOR));
    assert_eq!(code_of(api.call(&mut app, m::AREA_SELECT, json!({"target": "nonsense"}))), code::INVALID_PARAMS);

    // None clears it.
    let cleared = call(&mut api, &mut app, m::AREA_SELECT, json!({}));
    assert_eq!(cleared["selected"], Value::Null);
}

#[test]
fn the_geometry_mode_opens_what_is_selected_and_the_objects_mode_leaves_it() {
    let t = Temp::new("area-mode");
    let (mut api, mut app) = plain(&t);
    // Selected in the objects mode, then the mode opens it.
    call(&mut api, &mut app, m::AREA_SELECT, json!({"target": FLOOR}));
    let r = call(&mut api, &mut app, m::AREA_MODE, json!({"mode": "geometry"}));
    assert_eq!((r["mode"].clone(), r["open"].clone()), (json!("geometry"), json!(FLOOR)));
    assert_eq!(r["label"], "Edit geometry");
    assert_eq!(app.modeling.session.active.map(|t| t.id()).as_deref(), Some(FLOOR));
    // Back: edit mode is left, the pick stays.
    let r = call(&mut api, &mut app, m::AREA_MODE, json!({"mode": "objects"}));
    assert_eq!((r["open"].clone(), r["selected"].clone()), (Value::Null, json!(FLOOR)));
    // In the geometry mode a select opens at once.
    call(&mut api, &mut app, m::AREA_MODE, json!({"mode": "geometry"}));
    call(&mut api, &mut app, m::AREA_MODE, json!({"mode": "objects"}));
    call(&mut api, &mut app, m::AREA_MODE, json!({"mode": "geometry"}));
    let r = call(&mut api, &mut app, m::AREA_SELECT, json!({"target": FLOOR}));
    assert_eq!(r["open"], FLOOR);
    // A read changes nothing; a bad mode is refused.
    assert_eq!(call(&mut api, &mut app, m::AREA_MODE, json!({}))["mode"], "geometry");
    assert_eq!(code_of(api.call(&mut app, m::AREA_MODE, json!({"mode": "sculpt"}))), code::INVALID_PARAMS);
}

#[test]
fn opening_a_target_for_editing_is_the_geometry_mode_on_it() {
    let t = Temp::new("area-open");
    let (mut api, mut app) = plain(&t);
    call(&mut api, &mut app, m::GEOMETRY_OPEN, json!({"target": FLOOR}));
    let list = call(&mut api, &mut app, m::AREA_LIST, json!({}));
    assert_eq!((list["mode"].clone(), list["selected"].clone()), (json!("geometry"), json!(FLOOR)));
    assert!(list["chip"].as_str().unwrap().starts_with("Cluster 0 · BSP "));
}

#[test]
fn a_click_picks_the_area_under_it_in_the_geometry_mode_and_a_placement_in_the_objects_mode() {
    let t = Temp::new("area-click");
    let (_api, mut app) = plain(&t);
    let mut view = ViewportView::new();
    let pointer = over_floor(&app);
    let linked = Default::default();

    // The objects mode: no area is hovered or picked.
    let mut actions = Vec::new();
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::click(false), &linked, &mut actions);
    assert!(actions.iter().all(|a| !matches!(a, StageAction::Area(_))), "{actions:?}");
    assert_eq!(app.areas.hover, None);

    // The geometry mode: moving over it hovers, a click selects it.
    app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Geometry)));
    let mut actions = Vec::new();
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::default(), &linked, &mut actions);
    assert_eq!(app.areas.hover.map(|t| t.id()).as_deref(), Some(FLOOR));
    assert!(actions.is_empty(), "hovering selects nothing: {actions:?}");
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::click(false), &linked, &mut actions);
    assert_eq!(actions.len(), 1);
    let [StageAction::Area(AreaAction::Select(Some(t)))] = actions.as_slice() else {
        panic!("{actions:?}");
    };
    assert_eq!(t.id(), FLOOR);
    for a in actions {
        app.stage_dispatch(a);
    }
    assert_eq!(app.areas.selected.map(|t| t.id()).as_deref(), Some(FLOOR));
    assert_eq!(app.modeling.session.active.map(|t| t.id()).as_deref(), Some(FLOOR), "a pick opens it");

    // Off the picture the hover goes.
    app.dispatch(Action::Area(AreaAction::Select(None)));
    assert_eq!(app.modeling.session.active, None);
    let mut actions = Vec::new();
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::default(), &linked, &mut actions);
    assert!(app.areas.hover.is_some());
    let outside = Pointer { uv: [1.5, 0.5], ..pointer };
    view.tool_input(&mut app, GizmoSurface::Viewport, &outside, Press::default(), &linked, &mut actions);
    assert_eq!(app.areas.hover, None);
}

#[test]
fn every_area_answer_says_which_geometry_it_is() {
    use crate::app::bsp_edit::BspAction;
    let t = Temp::new("area-geometry");
    let (mut api, mut app) = plain(&t);
    // Nothing picked: no kind.
    let list = call(&mut api, &mut app, m::AREA_LIST, json!({}));
    assert_eq!((list["geometry"].clone(), list["hover_geometry"].clone()), (Value::Null, Value::Null));
    // Keep collision in step is on: a cluster's edits rebuild collision too.
    assert_eq!(list["bsps"][0]["clusters"][0]["geometry"], "both");
    let over = call(&mut api, &mut app, m::AREA_HOVER, json!({"origin": [2, 1, 5], "dir": [0, 0, -1]}));
    assert_eq!(over["geometry"], "both");
    let label = over["label"].as_str().unwrap();
    assert!(label.starts_with("Visual + collision \u{b7} Cluster 0"), "{label}");
    let r = call(&mut api, &mut app, m::AREA_SELECT, json!({"target": FLOOR}));
    assert_eq!((r["geometry"].clone(), r["hover_geometry"].clone()), (json!("both"), Value::Null));

    // With collision left alone the same cluster is visual geometry only.
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    let list = call(&mut api, &mut app, m::AREA_LIST, json!({}));
    assert_eq!(list["geometry"], "render");
    assert_eq!(list["bsps"][0]["clusters"][0]["geometry"], "render");

    // A ray that meets nothing names no kind.
    let off = call(&mut api, &mut app, m::AREA_HOVER, json!({"origin": [9, 9, 5], "dir": [0, 0, -1]}));
    assert_eq!((off["geometry"].clone(), off["label"].clone()), (Value::Null, Value::Null));
}

#[test]
fn the_collision_view_is_set_and_read_through_area_mode() {
    use scenario_edit::layers::LayerId;
    let t = Temp::new("area-collision-view");
    let (mut api, mut app) = plain(&t);
    for (view, structure, collision) in [("over", true, true), ("alone", false, true), ("off", true, false)] {
        let r = call(&mut api, &mut app, m::AREA_MODE, json!({"collision_view": view}));
        assert_eq!(r["collision_view"], view);
        assert_eq!(app.layers.visible(LayerId::Structure), structure, "{view}");
        assert_eq!(app.layers.visible(LayerId::LevelCollision), collision, "{view}");
        assert_eq!(app.layers.visible(LayerId::InstanceCollision), collision, "{view}");
        // A read alone changes nothing.
        assert_eq!(call(&mut api, &mut app, m::AREA_MODE, json!({}))["collision_view"], view);
        assert_eq!(call(&mut api, &mut app, m::AREA_LIST, json!({}))["collision_view"], view);
    }
    assert_eq!(r_mode(&mut api, &mut app), "objects", "the click mode is not touched");
    let bad = api.call(&mut app, m::AREA_MODE, json!({"collision_view": "under"}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}

fn r_mode(api: &mut Api, app: &mut App) -> String {
    call(api, app, m::AREA_MODE, json!({}))["mode"].as_str().unwrap().to_owned()
}

/// The rendered BSP with no game paired: the list is the scenario's BSP
/// block in the game's order, nothing is rendered or loading, and a pick
/// frames the camera and says why nothing switched; a BSP the level does
/// not have is refused (docs/apps/studio/bsp-editing.md, "The rendered BSP").
#[test]
fn the_rendered_bsp_reads_no_game_and_a_pick_frames_without_switching() {
    let t = Temp::new("area-rendered");
    let (mut api, mut app) = plain(&t);
    let r = call(&mut api, &mut app, m::AREA_RENDERED, json!({}));
    let bsps = r["bsps"].as_array().unwrap();
    assert_eq!(bsps.len(), 1, "{r}");
    assert_eq!(bsps[0]["index"], 0);
    assert_eq!(bsps[0]["name"], "floor");
    assert!(bsps[0]["bounds"].is_null(), "one BSP reads no bounds: {r}");
    assert_eq!((r["rendered"].clone(), r["loading"].clone(), r["on_level"].clone()), (Value::Null, Value::Null, json!(false)));
    assert_eq!(r["label"], "Floor");
    assert_eq!(r["only"], false);
    assert_eq!(api.call(&mut app, m::AREA_RENDER, json!({"menu":true})).unwrap_err().code, code::REFUSED);
    assert_eq!(r["refusal"], "no game runs this level");
    assert_eq!(r["follow"], true);
    assert_eq!(r["current"], 0);
    assert_eq!(r["why"], "camera");
    let at = call(&mut api, &mut app, m::AREA_RENDERED, json!({"at":{"point":[1,2,3]}}));
    assert_eq!(at["at"], 0);

    let picked = call(&mut api, &mut app, m::AREA_RENDER, json!({"bsp": "floor", "follow": false}));
    assert_eq!((picked["queued"].clone(), picked["follow"].clone()), (json!(false), json!(false)), "{picked}");
    assert_eq!(picked["why"], "picked");
    let resumed = call(&mut api, &mut app, m::AREA_RENDER, json!({"follow":true}));
    assert_eq!(resumed["why"], "camera");
    assert!(app.areas.rendered.switch.is_none(), "no game: nothing waits to be sent");
    let e = api.call(&mut app, m::AREA_RENDER, json!({"bsp": 3})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert!(e.message.contains("floor"), "the refusal names the level's BSPs: {e}");
}

#[test]
fn area_map_writes_the_picker_picture_for_a_single_structure() {
    let t = Temp::new("area-map");
    let (mut api, mut app) = plain(&t);
    let status = call(&mut api, &mut app, m::AREA_RENDERED, json!({}));
    assert_eq!(status["bsps"][0]["picture"], "plan");
    let out = t.path("plan.png");
    let reply = call(&mut api, &mut app, m::AREA_MAP, json!({"out":out}));
    assert_eq!((reply["width"].as_u64(), reply["height"].as_u64()), (Some(360), Some(360)));
    assert!(std::fs::read(out).unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn area_rendered_names_the_failure_while_the_plan_stays_available() {
    let t = Temp::new("area-picture-error");
    let (mut api, mut app) = plain(&t);
    app.update_bsp();
    app.prepare_bsp_map();
    app.areas.rendered.pictures.fail(Some(0), "Could not read the structure mesh".into());
    let state = call(&mut api, &mut app, m::AREA_RENDERED, json!({}));
    assert_eq!(state["bsps"][0]["picture"], "failed");
    assert_eq!(state["bsps"][0]["map"], "failed");
    assert_eq!(state["bsps"][0]["picture_error"], "Could not read the structure mesh");
    assert_eq!(state["picture_error"], state["bsps"][0]["picture_error"]);
    let saved = call(&mut api, &mut app, m::AREA_MAP, json!({"out": t.path("wall-plan.png")}));
    assert_eq!(saved["picture_error"], state["picture_error"]);
}
