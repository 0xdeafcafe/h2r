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
use crate::app::bsp_edit::BspAction;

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
/// selected, as faces where the example works on faces.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    call(api, app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    if name == m::BSP_WHOLE_OPEN {
        return;
    }
    call(api, app, m::BSP_WHOLE_OPEN, json!({}));
    if matches!(name, m::BSP_WHOLE_BUILD | m::BSP_WHOLE_KEY) {
        call(api, app, m::BSP_WHOLE_KEY, json!({"key": "face"}));
    }
    if matches!(name, m::BSP_WHOLE_OP | m::BSP_WHOLE_SHAPE | m::BSP_WHOLE_DRAG | m::BSP_WHOLE_KEY | m::BSP_WHOLE_BUILD) {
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

/// Left open it would have nothing in it, say all is well with that, and
/// keep the next level from being opened by the tool.
#[test]
fn the_tool_closes_with_its_level() {
    let t = Temp::new("bsp-whole-level-closes");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    call(&mut api, &mut app, m::DOC_CLOSE, json!({"doc": "map", "discard": true}));
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}))["open"], false);
    assert_eq!(code_of(api.call(&mut app, m::BSP_WHOLE_CHECK, json!({}))), code::REFUSED);
    let r = api.call(&mut app, m::BSP_WHOLE_BUILD, json!({"op": "pull", "distance": 0.5}));
    assert!(r.unwrap_err().message.contains(crate::app::bsp_whole::NOT_OPEN));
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
    let raised = bsp.vertices.iter().any(|v| v.point.iter().zip([0.0, 0.0, 2.0]).all(|(a, b)| (a - b).abs() < 1e-4));
    assert!(raised, "the collision has the corner at z 2");
    assert!(query::locate(&bsp, [2.0, 2.0, 1.5]).is_some(), "the room's middle is still in a leaf");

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
    // Pulled toward the walls' corners, the floor opens a gap under the
    // portal: the level rebuild refuses it and the step is taken back.
    let smooth = json!({"kind": "smooth", "iterations": 1, "factor": 1.0});
    let r = api.call(&mut app, m::BSP_WHOLE_SHAPE, smooth.clone());
    assert_eq!(code_of(r), code::REFUSED);
    assert_eq!(z_of(&app, 0.0, 0.0), 2.0, "a refused step changes nothing");

    // A structure whose level an edit rebuilt follows every later edit, so
    // the raise is taken back; with the level collision kept as it is, the
    // raise and the same smooth are render edits.
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(z_of(&app, 0.0, 0.0), 0.0);
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    call(&mut api, &mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "raise", "distance": 2, "radius": 0}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SHAPE, smooth);
    assert_eq!(s["selected"], 1);
    // Smoothing moves the corner toward its neighbours' mean, across too.
    let mesh = app.modeling.session.mesh(floor()).unwrap();
    let corner = mesh.vert_ids().map(|v| mesh.position(v)).fold([f32::MAX; 3], |a, p| if p[0] + p[1] < a[0] + a[1] { p } else { a });
    assert!(corner[2] < 2.0, "pulled toward its neighbours: {corner:?}");

    // Pulled all the way it lies flat again, with nothing for Flatten to do.
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(z_of(&app, 0.0, 0.0), 2.0);
    // Flatten lays every corner of the floor on one plane, in one step.
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"normal": {"dir": [0, 0, 1], "angle": 60}}));
    let steps = app.modeling.session.steps(true).count();
    call(&mut api, &mut app, m::BSP_WHOLE_SHAPE, json!({"kind": "flatten", "radius": 0}));
    assert_eq!(app.modeling.session.steps(true).count(), steps + 1);
    let (normal, centre) = app.desk().whole_frame();
    let centre = centre.expect("the floor is selected");
    let mesh = app.modeling.session.mesh(floor()).unwrap();
    assert!(mesh.selection().verts().count() > 3, "the floor is selected");
    for v in mesh.selection().verts() {
        let p = mesh.position(v);
        let off: f32 = (0..3).map(|k| (p[k] - centre[k]) * normal[k]).sum();
        assert!(off.abs() < 1e-3, "{p:?} is {off} off the plane");
    }

    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    let zs = |app: &App| {
        let mesh = app.modeling.session.mesh(floor()).unwrap();
        mesh.vert_ids().map(|v| mesh.position(v)[2]).collect::<Vec<_>>()
    };
    let before = zs(&app);
    call(&mut api, &mut app, m::BSP_WHOLE_OP, json!({"op": "move", "translate": [0, 0, 1]}));
    let after = zs(&app);
    assert!(before.iter().zip(&after).all(|(a, b)| (b - a - 1.0).abs() < 1e-4), "{before:?} {after:?}");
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

#[test]
fn whole_bsp_retry_waits_for_drag_end_and_rebuilds_the_edited_floor() {
    let t = Temp::new("bsp-whole-rebuild");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    let drag = json!({"kind": "soft", "translate": [0, 0, 0.25], "radius": 0.0});
    call(&mut api, &mut app, m::BSP_WHOLE_DRAG, drag);
    let retry = m::BSP_MESH_REBUILD_COLLISION;
    let error = api.call(&mut app, retry, json!({})).unwrap_err();
    assert_eq!(error.code, code::REFUSED);
    assert!(error.message.contains("drag"));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_DRAG_END, json!({}));
    assert_eq!(s["collision"]["state"], "stale");
    call(&mut api, &mut app, retry, json!({}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}));
    assert_eq!(s["collision"]["state"], "in_step");
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(z_of(&app, 0.0, 0.0), 0.25);
    assert!(app.modeling.session.level_change(fixture::id(4)).is_none());
}

#[test]
fn a_live_drag_is_made_from_where_it_began_and_is_one_step() {
    let t = Temp::new("bsp-whole-drag");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"box": {"lo": [-0.1, -0.1, -1], "hi": [0.1, 0.1, 1], "mode": "vert"}}));
    // Three frames of one drag: each is the whole move since it began, so
    // the corner ends 0.75 up, not 0.25 + 0.5 + 0.75, and its neighbour
    // by the falloff of the last frame alone.
    for dz in [0.25, 0.5, 0.75] {
        let s = call(&mut api, &mut app, m::BSP_WHOLE_DRAG, json!({"kind": "soft", "translate": [0, 0, dz], "radius": 5, "falloff": "linear"}));
        assert_eq!(s["collision"]["state"], "pending", "the rebuild waits for the end: {s}");
    }
    assert!((z_of(&app, 0.0, 0.0) - 0.75).abs() < 1e-4, "{}", z_of(&app, 0.0, 0.0));
    let want = 0.75 * Falloff::Linear.weight(4.0 / 5.0);
    assert!((z_of(&app, 4.0, 0.0) - want).abs() < 1e-4);
    let s = call(&mut api, &mut app, m::BSP_WHOLE_DRAG_END, json!({}));
    assert_eq!(s["collision"]["state"], "in_step", "{s}");
    // One undo takes the whole drag back.
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(z_of(&app, 0.0, 0.0), 0.0);

    // A matrix drag, cancelled: nothing moved and nothing to redo.
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({"redo": true}));
    assert!((z_of(&app, 0.0, 0.0) - 0.75).abs() < 1e-4);
    let up = json!([[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, 2]]);
    call(&mut api, &mut app, m::BSP_WHOLE_DRAG, json!({"kind": "transform", "matrix": up, "radius": 0}));
    assert!((z_of(&app, 0.0, 0.0) - 2.75).abs() < 1e-4);
    call(&mut api, &mut app, m::BSP_WHOLE_DRAG_END, json!({"cancel": true}));
    assert!((z_of(&app, 0.0, 0.0) - 0.75).abs() < 1e-4);
    assert!(!app.modeling.session.can_redo(), "a cancelled drag leaves nothing to redo");
    let bad = api.call(&mut app, m::BSP_WHOLE_DRAG, json!({"kind": "transform", "matrix": [1, 2]}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}

#[test]
fn the_keymap_runs_on_the_whole_selection() {
    let t = Temp::new("bsp-whole-key");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_KEY, json!({"key": "face"}));
    assert_eq!(s["mode"], "face");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_KEY, json!({"key": "all"}));
    assert_eq!(s["selected"], 2);
    // Inset the two triangles as one region: a ring of new faces round
    // them, the floor still flat (so the level rebuild takes it).
    let s = call(&mut api, &mut app, m::BSP_WHOLE_KEY, json!({"key": "inset"}));
    assert!(s["faces"].as_u64().unwrap() > 2, "{s}");
    assert_eq!(s["collision"]["state"], "in_step");
    let g = api.call(&mut app, m::BSP_WHOLE_KEY, json!({"key": "grab"}));
    assert_eq!(code_of(g), code::INVALID_PARAMS);
    let half = api.call(&mut app, m::BSP_WHOLE_KEY, json!({"key": "loop_cut", "origin": [1, 1, 5]}));
    assert_eq!(code_of(half), code::INVALID_PARAMS, "origin without dir");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_KEY, json!({"key": "deselect"}));
    assert_eq!(s["selected"], 0);
}

#[test]
fn a_box_on_the_picture_selects_what_the_camera_sees() {
    let t = Temp::new("bsp-whole-screen");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let camera = {
        let c = app.session.camera_mut();
        c.target = [2.0, 2.0, 0.0];
        c.distance = 12.0;
        // Above the floor, looking down at it.
        c.pitch = 1.2;
        c.exact = None;
        c.ortho = None;
        *c
    };
    // The floor's corners as the camera draws them, and a box round them.
    let corners: Vec<[f32; 2]> = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0], [4.0, 4.0, 0.0]]
        .iter()
        .map(|p| camera.project(*p, 1.0).expect("in view"))
        .collect();
    let lo = [corners.iter().map(|c| c[0]).fold(f32::MAX, f32::min) - 0.01, corners.iter().map(|c| c[1]).fold(f32::MAX, f32::min) - 0.01];
    let hi = [corners.iter().map(|c| c[0]).fold(f32::MIN, f32::max) + 0.01, corners.iter().map(|c| c[1]).fold(f32::MIN, f32::max) + 0.01];
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"screen": {"shape": [lo, hi], "aspect": 1.0, "mode": "face", "facing": false}}));
    assert_eq!(s["selected"], 2, "{s}");
    // A lasso round one corner only: no face has every corner inside.
    let c = corners[0];
    let lasso = json!([[c[0] - 0.02, c[1] - 0.02], [c[0] + 0.02, c[1] - 0.02], [c[0], c[1] + 0.02]]);
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"screen": {"shape": lasso, "aspect": 1.0, "mode": "vert", "facing": false}}));
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("vert"), json!(1)), "{s}");
    let bad = api.call(&mut app, m::BSP_WHOLE_SELECT, json!({"screen": {"shape": [[0, 0]]}}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}

#[test]
fn the_materials_list_the_shaders_and_retexture_by_name() {
    let t = Temp::new("bsp-whole-materials");
    let (mut api, mut app) = level(&t);
    let r = api.call(&mut app, m::BSP_WHOLE_MATERIALS, json!({}));
    assert_eq!(code_of(r), code::REFUSED, "no whole BSP open");
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let list = call(&mut api, &mut app, m::BSP_WHOLE_MATERIALS, json!({}));
    let first = &list["materials"][0];
    assert_eq!(first["name"], "levels\\test\\shaders\\floor", "{list}");
    assert_eq!(first["base_name"], "levels\\test\\bitmaps\\floor");
    assert_eq!(first["faces"], 2);
    assert_eq!(list["selected"], Value::Null);

    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_OP, json!({"op": "set_material", "shader": "levels\\test\\shaders\\floor"}));
    assert_eq!(s["selected"], s["verts"], "every vertex stays selected: {s}");
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_MATERIALS, json!({}))["selected"], 0);
    let r = api.call(&mut app, m::BSP_WHOLE_OP, json!({"op": "set_material", "shader": "levels\\test\\shaders\\lava"}));
    assert_eq!(code_of(r), code::REFUSED);
    let r = api.call(&mut app, m::BSP_WHOLE_OP, json!({"op": "set_material", "material": 9}));
    assert_eq!(code_of(r), code::REFUSED, "past the list");
}

#[test]
fn paint_lands_on_the_base_map_under_the_ray_as_one_stroke() {
    let t = Temp::new("bsp-whole-paint");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let r = call(&mut api, &mut app, m::BSP_WHOLE_PAINT, json!({"origin": [1, 1, 5], "dir": [0, 0, -1], "size": 2, "color": [255, 0, 0], "opacity": 1, "hardness": 1}));
    assert_eq!(r["stroke"], true, "{r}");
    let painted = &r["painted"];
    let tag = map::TagId(u32::from_str_radix(painted["bitmap"].as_str().unwrap(), 16).unwrap());
    assert_eq!(painted["name"], "levels\\test\\bitmaps\\floor");
    let uv = [painted["uv"][0].as_f64().unwrap() as f32, painted["uv"][1].as_f64().unwrap() as f32];
    call(&mut api, &mut app, m::BSP_WHOLE_PAINT, json!({"origin": [1.2, 1, 5], "dir": [0, 0, -1]}));
    let r = call(&mut api, &mut app, m::BSP_WHOLE_PAINT, json!({"end": true}));
    assert_eq!(r["stroke"], false);
    let open = app.textures.open.get(&tag).expect("the base map is open");
    let (w, h) = (open.images[0].width as f32, open.images[0].height as f32);
    let at = [(uv[0].rem_euclid(1.0) * w) as u32, (uv[1].rem_euclid(1.0) * h) as u32];
    let layer = open.bitmap.layer(bitmap_edit::LayerId::new(0, 0, 0)).unwrap();
    let px = layer.canvas.pixel(at[0].min(w as u32 - 1), at[1].min(h as u32 - 1));
    // The canvas holds the base map's colours as stored, so the brush's red
    // lands close to, not exactly at, [255, 0, 0].
    assert!(px[0] > 200 && px[1] < 60 && px[2] < 60, "red under the ray at {at:?}: {px:?}");
    assert!(open.bitmap.can_undo(), "the stroke is one undo step of the bitmap");

    // A dab and its end in one call: it is painted, and the stroke is over.
    let r = call(&mut api, &mut app, m::BSP_WHOLE_PAINT, json!({"origin": [1, 1, 5], "dir": [0, 0, -1], "end": true}));
    assert_eq!((&r["painted"]["name"], &r["stroke"]), (&json!("levels\\test\\bitmaps\\floor"), &json!(false)), "{r}");

    // A ray that meets nothing paints nothing.
    let r = call(&mut api, &mut app, m::BSP_WHOLE_PAINT, json!({"origin": [50, 50, 5], "dir": [0, 0, -1]}));
    assert_eq!(r["painted"], Value::Null);
}

const FLOOR_SHADER: &str = "tag:shad:levels\\test\\shaders\\floor";

/// A shader dropped on the surface along a vertical ray over (x, y).
fn surface_drop(shader: &str, x: f32, y: f32, narrow: bool) -> Value {
    json!({"payload": {"tag": shader}, "target": {"surface": {"origin": [x, y, 5], "dir": [0, 0, -1], "narrow": narrow}}})
}

/// The BSP's list no longer names the floor's shader (as one whose list
/// lacks a shader), so a drop of it adds a slot.
fn forget_floor_shader(app: &mut App) {
    let m = &mut app.bsp.whole.as_mut().unwrap().materials[0];
    m.shader = None;
    m.name = "material 0".into();
}

fn floor_faces(app: &App) -> Vec<geometry_edit::mesh_edit::FaceId> {
    app.modeling.session.mesh(floor()).unwrap().selection().faces().collect()
}

#[test]
fn a_shader_on_the_surface_says_what_it_would_do_and_changes_nothing() {
    let t = Temp::new("bsp-whole-drop-check");
    let (mut api, mut app) = level(&t);
    // No level is open at all.
    let mut bare = App::new();
    let none = call(&mut api, &mut bare, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 1.0, 1.0, false));
    assert_eq!((none["ok"].clone(), none["why"].clone()), (json!(false), json!("no level is open")), "{none}");

    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    // The floor already uses its own shader.
    let same = call(&mut api, &mut app, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 0.5, 1.5, false));
    assert_eq!(same["ok"], false, "{same}");
    assert!(same["why"].as_str().unwrap().contains("already uses"), "{same}");

    let miss = call(&mut api, &mut app, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 50.0, 50.0, false));
    assert!(miss["why"].as_str().unwrap().contains("no surface"), "{miss}");
    let bitmap = call(&mut api, &mut app, m::DROP_CHECK, surface_drop("tag:bitm:levels\\test\\bitmaps\\floor", 0.5, 1.5, false));
    assert!(bitmap["why"].as_str().unwrap().contains("not a shader"), "{bitmap}");

    forget_floor_shader(&mut app);
    let faces_before = app.whole_material_faces();
    // The missing shader is added as a slot, a full block grown: Edit >
    // Allow growing full blocks (off in the tests' `app`; the refusal
    // with it off is the apply test's).
    app.dispatch(Action::SetAllowGrowth(true));
    let wide = call(&mut api, &mut app, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 0.5, 1.5, false));
    assert_eq!(wide["ok"], true, "{wide}");
    let does = wide["does"].as_str().unwrap();
    assert!(does.contains("→") && does.contains("2 faces") && !does.contains("flat area"), "{does}");
    assert!(does.contains("added to the BSP's materials"), "a missing shader is added: {does}");
    let narrow = call(&mut api, &mut app, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 0.5, 1.5, true));
    assert!(narrow["does"].as_str().unwrap().contains("2 faces of this flat area"), "{narrow}");

    // The hit face selected: the selection is what changes.
    call(&mut api, &mut app, m::BSP_WHOLE_PICK, json!({"origin": [0.5, 1.5, 5], "dir": [0, 0, -1], "mode": "face"}));
    let chosen = call(&mut api, &mut app, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 0.5, 1.5, true));
    assert!(chosen["does"].as_str().unwrap().contains("the 1 selected face"), "{chosen}");
    // The other face is not in the selection: the whole material.
    let other = call(&mut api, &mut app, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 3.5, 2.5, false));
    assert!(other["does"].as_str().unwrap().contains("2 faces"), "{other}");
    assert_eq!(app.whole_material_faces(), faces_before, "a check edits nothing");
}

#[test]
fn a_shader_drop_is_one_undo_step_keeps_the_selection_and_adds_a_missing_slot() {
    let t = Temp::new("bsp-whole-drop-apply");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let floor_shader = app.bsp.whole.as_ref().unwrap().materials[0].shader.unwrap();
    forget_floor_shader(&mut app);
    call(&mut api, &mut app, m::BSP_WHOLE_PICK, json!({"origin": [0.5, 1.5, 5], "dir": [0, 0, -1], "mode": "face"}));
    let selected = floor_faces(&app);
    assert_eq!(selected.len(), 1);

    // The BSP lacks the shader and its materials block is full: with
    // growing off (the tests' `app`) the check says the apply's refusal,
    // and the apply changes nothing.
    let drop = surface_drop(FLOOR_SHADER, 3.5, 2.5, true);
    let check = call(&mut api, &mut app, m::DROP_CHECK, drop.clone());
    assert_eq!(check["ok"], false, "{check}");
    assert!(check["why"].as_str().is_some_and(|w| w.contains(crate::app::tag_doc::GROWTH_REFUSAL)), "{check}");
    let refused = api.call(&mut app, m::DROP_APPLY, drop).unwrap_err();
    assert!(refused.message.contains(crate::app::tag_doc::GROWTH_REFUSAL), "{}", refused.message);
    assert_eq!(app.bsp.whole.as_ref().unwrap().materials.len(), 1, "nothing added");
    assert_eq!(app.whole_material_faces().into_iter().collect::<Vec<_>>(), [(0, 2)]);
    // Adding the slot grows the block: Edit > Allow growing full blocks.
    app.dispatch(Action::SetAllowGrowth(true));

    // The other face, narrow: the flat area, both triangles.
    let done = call(&mut api, &mut app, m::DROP_APPLY, surface_drop(FLOOR_SHADER, 3.5, 2.5, true));
    // `did` is the status lines the drop wrote.
    let did = done["did"].as_array().unwrap();
    assert!(did.iter().any(|l| l.as_str().is_some_and(|l| l.contains("2 faces of this flat area"))), "{done}");
    let w = app.bsp.whole.as_ref().unwrap();
    assert_eq!(w.materials.len(), 2, "the shader gained a slot");
    assert_eq!(w.materials[1].shader, Some(floor_shader));
    // The save makes the level's list longer with it.
    app.modeling.allow_unverified = true;
    let changes = app.geometry_changes();
    assert_eq!(changes.refusal, None);
    assert!(changes.grown.iter().any(|g| g.count == 2 && g.bytes.len() == 0x40), "{:?}", changes.grown.len());
    assert_eq!(app.whole_material_faces().into_iter().collect::<Vec<_>>(), [(1, 2)]);
    assert_eq!(floor_faces(&app), selected, "the selection is as it was");

    // One undo takes the retexture back.
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(app.whole_material_faces().into_iter().collect::<Vec<_>>(), [(0, 2)]);
    assert_eq!(floor_faces(&app), selected);
}

#[test]
fn a_shader_drop_opens_the_whole_bsp_and_set_material_adds_a_slot() {
    let t = Temp::new("bsp-whole-drop-open");
    let (mut api, mut app) = level(&t);
    // Nothing is open: the drop opens the whole BSP first.
    let r = call(&mut api, &mut app, m::DROP_CHECK, surface_drop(FLOOR_SHADER, 0.5, 1.5, false));
    assert!(r["does"].as_str().unwrap_or("").contains("open the whole BSP"), "{r}");

    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    forget_floor_shader(&mut app);
    // A new slot grows the full materials block.
    app.dispatch(Action::SetAllowGrowth(true));
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_OP, json!({"op": "set_material", "shader": "levels\\test\\shaders\\floor"}));
    assert_eq!(s["selected"], s["verts"], "{s}");
    let list = call(&mut api, &mut app, m::BSP_WHOLE_MATERIALS, json!({}));
    assert_eq!(list["materials"].as_array().unwrap().len(), 2, "{list}");
    assert_eq!(list["materials"][1]["faces"], 2, "{list}");
    assert_eq!(list["materials"][1]["name"], "levels\\test\\shaders\\floor");
    assert_eq!(list["materials"][1]["base_name"], "levels\\test\\bitmaps\\floor");
}

#[test]
fn a_click_takes_the_whole_piece_and_a_second_one_with_extend_lets_it_go() {
    let t = Temp::new("bsp-whole-piece");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let click = |extend: bool| json!({"origin": [1, 1, 5], "dir": [0, 0, -1], "mode": "piece", "extend": extend});
    let s = call(&mut api, &mut app, m::BSP_WHOLE_PICK, click(false));
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("face"), json!(2)), "{s}");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_PICK, click(true));
    assert_eq!(s["selected"], 0, "{s}");
}

#[test]
fn a_room_is_selected_by_its_number() {
    let t = Temp::new("bsp-whole-room");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"room": 0}));
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("face"), json!(2)), "{s}");
    let r = api.call(&mut app, m::BSP_WHOLE_SELECT, json!({"room": 7}));
    assert_eq!(code_of(r), code::REFUSED);
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}))["selected"], 2, "and the selection stays");
}

/// Every face, picked as faces: a level opens with its points picked from.
fn all_faces(api: &mut Api, app: &mut App) {
    call(api, app, m::BSP_WHOLE_KEY, json!({"key": "face"}));
    let s = call(api, app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("face"), json!(2)), "{s}");
}

#[test]
fn an_operation_is_one_step_and_its_numbers_become_the_tools() {
    let t = Temp::new("bsp-whole-build");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let r = api.call(&mut app, m::BSP_WHOLE_BUILD, json!({"op": "inset"}));
    assert_eq!(code_of(r), code::REFUSED, "nothing selected");
    // It works on what is picked: points, however many, are no faces.
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    let e = api.call(&mut app, m::BSP_WHOLE_BUILD, json!({"op": "inset"})).unwrap_err();
    assert!(e.code == code::REFUSED && e.message.contains("pick faces"), "{}", e.message);
    all_faces(&mut api, &mut app);
    let read = app.structure_faces();
    let s = call(&mut api, &mut app, m::BSP_WHOLE_BUILD, json!({"op": "inset", "thickness": 0.5}));
    assert!(s["faces"].as_u64().unwrap() > 2, "{s}");
    let more = s["faces"].as_u64().unwrap() as usize - 2;
    assert_eq!(app.structure_faces(), read + more, "the Level pane counts them as they are now");
    assert_eq!((s["collision"]["state"].clone(), s["trying"].clone()), (json!("in_step"), Value::Null));
    assert_eq!(app.bsp.build.inset, 0.5);
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}))["faces"], 2);
    assert_eq!(app.structure_faces(), read);

    let r = api.call(&mut app, m::BSP_WHOLE_BUILD, json!({"op": "pull", "distance": 0}));
    assert_eq!(code_of(r), code::REFUSED, "a pull of nothing");
    for bad in [json!({"op": "melt"}), json!({"op": "pull", "way": "down"}), json!({"op": "cut", "origin": [0, 0, 1]})] {
        assert_eq!(code_of(api.call(&mut app, m::BSP_WHOLE_BUILD, bad)), code::INVALID_PARAMS);
    }
}

#[test]
fn a_try_is_made_from_the_level_as_it_was_until_it_is_kept_or_put_back() {
    let t = Temp::new("bsp-whole-try");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    all_faces(&mut api, &mut app);
    let inset = |d: f32| json!({"op": "inset", "thickness": d, "try": true});
    let has = |app: &App, x: f32| {
        let mesh = app.modeling.session.mesh(floor()).unwrap();
        mesh.vert_ids().any(|v| (mesh.position(v)[0] - x).abs() < 1e-4 && (mesh.position(v)[1] - x).abs() < 1e-4)
    };
    call(&mut api, &mut app, m::BSP_WHOLE_BUILD, inset(0.5));
    let first = call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}));
    assert_eq!(first["trying"], json!({"op": "inset", "error": null}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_BUILD, inset(1.0));
    assert_eq!(s["faces"], first["faces"], "one inset, not one in another: {s}");
    assert!(has(&app, 1.0) && !has(&app, 0.5));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_DRAG_END, json!({}));
    assert_eq!((s["collision"]["state"].clone(), s["trying"].clone()), (json!("in_step"), Value::Null), "{s}");
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}));
    assert_eq!((s["faces"].clone(), s["selected"].clone()), (json!(2), json!(2)), "one undo, and the selection stays: {s}");

    call(&mut api, &mut app, m::BSP_WHOLE_BUILD, inset(1.0));
    let s = call(&mut api, &mut app, m::BSP_WHOLE_DRAG_END, json!({"cancel": true}));
    assert_eq!(s["faces"], 2);
    assert!(!app.modeling.session.can_redo(), "put back leaves nothing to redo");
}

#[test]
fn numbers_that_cannot_be_done_say_why_and_the_next_ones_go_on() {
    let t = Temp::new("bsp-whole-try-refused");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    let slice = |at: f32| json!({"op": "slice", "axis": "x", "offset": at, "keep": "both", "try": true});
    call(&mut api, &mut app, m::BSP_WHOLE_BUILD, slice(0.0));
    let r = api.call(&mut app, m::BSP_WHOLE_BUILD, slice(50.0));
    assert_eq!(code_of(r), code::REFUSED);
    let s = call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}));
    assert_eq!((s["faces"].clone(), s["trying"]["op"].clone()), (json!(2), json!("slice")), "{s}");
    assert!(s["trying"]["error"].as_str().unwrap().contains("does not cross"), "{s}");
    let s = call(&mut api, &mut app, m::BSP_WHOLE_BUILD, slice(1.0));
    assert!(s["faces"].as_u64().unwrap() > 2, "{s}");
    assert_eq!(s["trying"]["error"], Value::Null);
    // Another edit keeps it as it is.
    let s = call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"none": true}));
    assert!(s["faces"].as_u64().unwrap() > 2 && s["trying"].is_null(), "{s}");
}

#[test]
fn a_hole_is_said_by_the_check_and_the_undo_closes_it() {
    let t = Temp::new("bsp-whole-check");
    let (mut api, mut app) = level(&t);
    let r = api.call(&mut app, m::BSP_WHOLE_CHECK, json!({}));
    assert_eq!(code_of(r), code::REFUSED, "no whole BSP open");
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let h = call(&mut api, &mut app, m::BSP_WHOLE_CHECK, json!({}));
    assert_eq!((h["well"].clone(), h["rooms"].clone()), (json!(true), json!({"used": 1, "most": 512})), "{h}");
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    all_faces(&mut api, &mut app);
    call(&mut api, &mut app, m::BSP_WHOLE_BUILD, json!({"op": "inset", "thickness": 1}));
    call(&mut api, &mut app, m::BSP_WHOLE_BUILD, json!({"op": "delete"}));
    let h = call(&mut api, &mut app, m::BSP_WHOLE_CHECK, json!({}));
    assert_eq!((h["sealed"].clone(), h["open"].clone()), (json!(false), json!(4)), "{h}");
    assert_eq!(h["open_edges"].as_array().unwrap().len(), 4);
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_CHECK, json!({}))["sealed"], true);
}

#[test]
fn a_try_that_opens_the_level_says_so_before_it_is_kept() {
    let t = Temp::new("bsp-whole-check-try");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    call(&mut api, &mut app, m::BSP_WHOLE_SELECT, json!({"all": true}));
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_CHECK, json!({}))["sealed"], true);
    // Half the floor goes, and the cut is left open.
    let half = json!({"op": "slice", "axis": "x", "keep": "front", "fill": false, "try": true});
    call(&mut api, &mut app, m::BSP_WHOLE_BUILD, half);
    let h = call(&mut api, &mut app, m::BSP_WHOLE_CHECK, json!({}));
    assert_eq!(h["sealed"], false, "{h}");
    app.dispatch(Action::StepOut);
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_CHECK, json!({}))["sealed"], true, "put back, it is whole again");
}

#[test]
fn escape_puts_a_try_back_then_lets_the_selection_go_then_the_tool() {
    use crate::app::world_tool::WorldTool;
    let t = Temp::new("bsp-whole-escape");
    let (mut api, mut app) = level(&t);
    app.take_world_tool(WorldTool::Geometry).unwrap();
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    all_faces(&mut api, &mut app);
    call(&mut api, &mut app, m::BSP_WHOLE_BUILD, json!({"op": "inset", "thickness": 1, "try": true}));
    app.dispatch(Action::StepOut);
    let s = call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}));
    assert_eq!((s["trying"].clone(), s["faces"].clone(), s["selected"].clone()), (Value::Null, json!(2), json!(2)), "{s}");
    app.dispatch(Action::StepOut);
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}))["selected"], 0);
    assert_eq!(app.world_tool(), WorldTool::Geometry);
    app.dispatch(Action::StepOut);
    assert_eq!(app.world_tool(), WorldTool::Select);
    assert_eq!(call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}))["open"], false, "the level closes with its tool");
}

#[test]
fn a_try_with_nothing_to_work_on_is_refused_and_none_is_left_running() {
    let t = Temp::new("bsp-whole-try-nothing");
    let (mut api, mut app) = level(&t);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let r = api.call(&mut app, m::BSP_WHOLE_BUILD, json!({"op": "pull", "try": true}));
    assert_eq!(code_of(r), code::REFUSED);
    assert!(call(&mut api, &mut app, m::BSP_WHOLE_STATE, json!({}))["trying"].is_null());
}
