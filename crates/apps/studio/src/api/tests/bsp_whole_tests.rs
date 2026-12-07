//! `bsp.whole.*` on the invented textured map with a level (one cluster,
//! the 4 by 4 floor at z = 0 in two triangles): the whole BSP opens, a
//! click and the selections by normal reach it, a soft raise moves the
//! neighbours by the falloff curve, and the level collision is rebuilt in
//! one step that one undo takes back. The seam-crossing maths on two
//! clusters is `geometry_edit::whole`'s own tests; the one-undo-step
//! rebuild across several clusters is `GeometrySession::apply_many`'s
//! (docs/apps/studio/bsp-editing.md, "The whole BSP").

use geometry_edit::collision_build::query;
use geometry_edit::mesh_edit::Falloff;

use super::*;

/// The map with a level open.
fn level(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    (api, app)
}

/// What the example of each `bsp.whole.*` method needs: the map open;
/// for all but the open, the whole BSP open; for the edits, everything
/// selected.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    call(api, app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    if name == m::BSP_WHOLE_OPEN {
        return;
    }
    call(api, app, m::BSP_WHOLE_OPEN, json!({}));
    if matches!(name, m::BSP_WHOLE_OP | m::BSP_WHOLE_SHAPE) {
        call(api, app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    }
}

fn floor() -> geometry_edit::Target {
    geometry_edit::Target::new(geometry_edit::TargetKind::Cluster, fixture::id(4), 0)
}

fn z_of(app: &App, x: f32, y: f32) -> f32 {
    let mesh = app.modeling.session.mesh(floor()).unwrap();
    let v = mesh.vert_ids().find(|&v| (mesh.position(v)[0] - x).abs() < 1e-4 && (mesh.position(v)[1] - y).abs() < 1e-4).unwrap();
    mesh.position(v)[2]
}

#[test]
fn the_whole_bsp_opens_as_every_cluster_and_closes() {
    let t = Temp::new("bsp-whole-open");
    let (mut api, mut app) = level(&t);
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}))["open"], false);
    let r = api.call(&mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    assert_eq!(code_of(r), code::REFUSED, "no whole BSP open yet");

    let s = call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    assert_eq!((s["open"].clone(), s["clusters"].clone(), s["faces"].clone()), (json!(true), json!(1), json!(2)), "{s}");
    assert_eq!(s["bsp"], "e1000004");
    assert_eq!((s["selected"].clone(), s["keep_collision"].clone()), (json!(0), json!(true)));

    let bad = api.call(&mut app, m::BSP_WHOLE_OPEN, json!({"bsp": "zz"}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
    let s = call(&mut api, &mut app, m::BSP_WHOLE_CLOSE, json!({}));
    assert_eq!(s["open"], false);
}

#[test]
fn a_click_and_the_top_by_normal_select_across_the_clusters() {
    let t = Temp::new("bsp-whole-select");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_PICK, json!({"origin": [1, 1, 5], "dir": [0, 0, -1], "mode": "face"}));
    assert_eq!((s["mode"].clone(), s["selected"].clone(), s["selected_clusters"].clone()), (json!("face"), json!(1), json!(1)), "{s}");

    // Everything linked to it that faces up within 10 degrees: both halves.
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"normal": {"angle": 10, "linked": true}}));
    assert_eq!(s["selected"], 2);
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"normal": {"dir": [1, 0, 0], "angle": 10}}));
    assert_eq!(s["selected"], 0, "no face faces +x");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"sphere": {"centre": [1, 1, 0], "radius": 1.0}}));
    assert_eq!(s["selected"], 1, "the triangle whose centre is near");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"grow": true}));
    assert_eq!(s["selected"], 2, "one ring over the shared corners");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"shrink": true}));
    assert_eq!(s["selected"], 2, "no unselected face is left to shrink from");
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"sphere": {"centre": [1, 1, 0], "radius": 1.0}}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"shrink": true}));
    assert_eq!(s["selected"], 0, "a face that touches an unselected one is let go: {s}");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    assert_eq!(s["selected"], 2);
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"none": true}));
    assert_eq!(s["selected"], 0);
    let none = api.call(&mut app, m::BSP_WHOLE_SELECT, json!({}));
    assert_eq!(code_of(none), code::INVALID_PARAMS);
}

#[test]
fn a_raise_moves_the_selection_and_the_neighbours_by_the_falloff_and_one_undo_takes_it_back() {
    let t = Temp::new("bsp-whole-raise");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let r = api.call(&mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "raise", "distance": 1}));
    assert_eq!(code_of(r), code::REFUSED, "nothing selected");

    // The corner (0, 0) alone, raised 2 with a radius of 5: the corner at
    // distance 4 follows by the smooth falloff, the one at 5.66 stays.
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"box": {"lo": [-0.1, -0.1, -1], "hi": [0.1, 0.1, 1], "mode": "vert"}}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "raise", "distance": 2, "axis": [0, 0, 1], "radius": 5, "falloff": "smooth"}));
    assert_eq!(s["collision"]["state"], "in_step", "{s}");
    assert_eq!((s["lightmap_stale"].clone(), s["needs_rebake"].clone()), (json!(2), json!(true)));
    assert!((z_of(&app, 0.0, 0.0) - 2.0).abs() < 1e-4);
    let want = 2.0 * Falloff::Smooth.weight(4.0 / 5.0);
    assert!((z_of(&app, 4.0, 0.0) - want).abs() < 1e-4, "{} vs {want}", z_of(&app, 4.0, 0.0));
    assert!((z_of(&app, 0.0, 4.0) - want).abs() < 1e-4);
    assert_eq!(z_of(&app, 4.0, 4.0), 0.0, "past the radius");

    // The rebuilt level has the raised corner.
    let bsp = app.modeling.session.level_change(fixture::id(4)).expect("rebuilt").rebuilt.level.bsp.clone();
    assert!(query::locate(&bsp, [0.1, 0.1, 5.0]).is_some());

    let s = call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(s["target"], Value::Null, "bsp.mesh.state is for one area; the map's undo is shared");
    assert_eq!(z_of(&app, 0.0, 0.0), 0.0);
    assert!(app.modeling.session.level_change(fixture::id(4)).is_none());
    let w = call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}));
    assert_eq!(w["collision"]["state"], "file");
}

#[test]
fn smoothing_a_raised_corner_pulls_it_down_and_ops_fan_out_with_one_pivot() {
    let t = Temp::new("bsp-whole-smooth");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"box": {"lo": [-0.1, -0.1, -1], "hi": [0.1, 0.1, 1], "mode": "vert"}}));
    call(&mut api, &mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "raise", "distance": 2, "radius": 0}));
    assert_eq!(z_of(&app, 0.0, 0.0), 2.0);
    assert_eq!(z_of(&app, 4.0, 0.0), 0.0, "a radius of 0 moves the selection alone");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "smooth", "iterations": 1, "factor": 1.0}));
    assert_eq!(s["selected"], 1);
    assert!(z_of(&app, 0.0, 0.0) < 2.0, "pulled toward its neighbours");

    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_OP, json!({"op": "move", "translate": [0, 0, 1]}));
    assert_eq!(s["collision"]["state"], "in_step");
    let r = api.call(&mut app, m::BSP_WHOLE_OP, json!({"op": "spin"}));
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    let bad = api.call(&mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "melt"}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}

#[test]
fn a_brush_dab_needs_no_selection() {
    let t = Temp::new("bsp-whole-dab");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    call(&mut api, &mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "dab", "brush": "raise", "centre": [0, 0, 0], "radius": 1, "strength": 0.5, "falloff": "linear"}));
    assert!((z_of(&app, 0.0, 0.0) - 0.5).abs() < 1e-4);
    assert_eq!(z_of(&app, 4.0, 4.0), 0.0);
}
