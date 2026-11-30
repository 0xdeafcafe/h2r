//! Picking a BSP area on the invented textured map (one cluster, the 4 by 4
//! floor at z = 0, two triangles): the picker's list, the hover under a
//! ray, select and frame, and the two click modes
//! (docs/tools/mesh-edit/modeling.md, "Picking an area").

use scenario_edit::geometry::Ray;

use super::*;
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::viewport::{GizmoSurface, Pointer, Press, ViewportView};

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
    assert!(actions.iter().all(|a| !matches!(a, Action::Area(_))), "{actions:?}");
    assert_eq!(app.areas.hover, None);

    // The geometry mode: moving over it hovers, a click selects it.
    app.dispatch(Action::Area(AreaAction::Mode(AreaMode::Geometry)));
    let mut actions = Vec::new();
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::default(), &linked, &mut actions);
    assert_eq!(app.areas.hover.map(|t| t.id()).as_deref(), Some(FLOOR));
    assert!(actions.is_empty(), "hovering selects nothing: {actions:?}");
    view.tool_input(&mut app, GizmoSurface::Viewport, &pointer, Press::click(false), &linked, &mut actions);
    assert_eq!(actions.len(), 1);
    let [Action::Area(AreaAction::Select(Some(t)))] = actions.as_slice() else {
        panic!("{actions:?}");
    };
    assert_eq!(t.id(), FLOOR);
    for a in actions {
        app.dispatch(a);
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
