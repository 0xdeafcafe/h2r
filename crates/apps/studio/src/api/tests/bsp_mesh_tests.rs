//! `bsp.mesh.*` on the invented textured map with a level
//! (`fixture::fixture_with_textured_level`: cluster 0 is the 4 by 4 floor
//! at z = 0 in two triangles split along x + y = 4, a collision room over
//! it, one portal at x = 2): a click in the World opens the cluster and
//! picks its face, coplanar and box select, each op with the level
//! collision kept in step (a point under the moved floor is solid), undo
//! and redo, and a save into the edit target that rebuilds the edited map
//! from the disc map (docs/apps/studio/bsp-editing.md).

use std::io::Cursor;

use geometry_edit::collision_build::query;
use geometry_edit::level_rebuild;
use map::Map;

use super::*;
use crate::app::bsp_edit::{BspAction, geometry_map};
use crate::app::package_doc;

const FLOOR: &str = "cluster:e1000004:0";

/// The textured map with a level open, nothing in edit mode.
fn level(t: &Temp) -> (Api, App, std::path::PathBuf) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    (api, app, map)
}

/// What the example of each `bsp.mesh.*` method needs: the map open; for
/// all but the pick, the floor picked; for undo and save, the floor moved;
/// for save, unverified geometry writes allowed.
pub(super) fn setup(api: &mut Api, app: &mut App, t: &Temp, name: &str) {
    let map = t.path("textured.map");
    std::fs::write(&map, fixture::fixture_with_textured_level()).unwrap();
    call(api, app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    if name == m::BSP_MESH_PICK {
        return;
    }
    down(api, app, 1.0, 1.0, false);
    if name == m::BSP_MESH_REBUILD_COLLISION {
        app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
        lift(api, app, 0.25);
    }
    if matches!(name, m::BSP_MESH_UNDO | m::BSP_MESH_SAVE) {
        lift(api, app, 0.25);
    }
    if name == m::BSP_MESH_SAVE {
        app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    }
    if name == m::BSP_MESH_JOIN {
        facing_caps(api, app);
    }
    if name == m::BSP_MESH_SETTLE {
        tree(api, app);
        call(api, app, m::BSP_MESH_SNIP, json!({}));
    }
    if matches!(name, m::BSP_MESH_SNIP | m::BSP_MESH_TRANSFORM) {
        tree(api, app);
    }
}

// Stand the foot on edge so two copies can join by yaw alone.
fn facing_caps(api: &mut Api, app: &mut App) {
    tree(api, app);
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    let ops = json!([{"op":"transform","matrix":[[1,0,0,0],[0,0,-1,0],[0,1,0,0]]}]);
    call(api, app, m::BSP_MESH_OP, json!({"ops":ops}));
    for role in ["stairwell", "gallery"] {
        call(api, app, m::BSP_MESH_SNIP, json!({"copy":true, "role":role}));
    }
}

/// A tree grown on the floor with the collision left alone (an inset
/// square moved to x 0.5 to 1.5, y 1.5 to 2.5, raised 1), Keep collision
/// in step on again, and the tree selected: picked on its top and grown
/// by Select connected (docs/apps/studio/bsp-surgery.md).
fn tree(api: &mut Api, app: &mut App) -> Value {
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    call(api, app, m::BSP_MESH_SELECT, json!({"mode": "face", "all": true}));
    let grow = json!([
        {"op": "inset", "thickness": 1.5},
        {"op": "transform", "matrix": [[1, 0, 0, -1], [0, 1, 0, 0], [0, 0, 1, 0]]},
        {"op": "extrude_faces", "offset": [0, 0, 1]},
        {"op": "select_none"}
    ]);
    call(api, app, m::BSP_MESH_OP, json!({"ops": grow}));
    app.dispatch(Action::Bsp(BspAction::KeepCollision(true)));
    down(api, app, 1.0, 2.0, false);
    let s = call(api, app, m::BSP_MESH_SELECT_CONNECTED, json!({}));
    assert_eq!(s["selected"], 6, "the top's two triangles and four sides");
    s
}

/// A click straight down at `(x, y)` in face mode.
fn down(api: &mut Api, app: &mut App, x: f32, y: f32, extend: bool) -> Value {
    call(
        api,
        app,
        m::BSP_MESH_PICK,
        json!({"origin": [x, y, 5.0], "dir": [0, 0, -1], "mode": "face", "extend": extend}),
    )
}

/// Every face selected and moved up by `dz`.
fn lift(api: &mut Api, app: &mut App, dz: f32) -> Value {
    call(api, app, m::BSP_MESH_SELECT, json!({"mode": "face", "all": true}));
    call(api, app, m::BSP_MESH_OP, json!({"op": "move", "translate": [0.0, 0.0, dz]}))
}

fn floor() -> geometry_edit::Target {
    geometry_edit::Target::new(geometry_edit::TargetKind::Cluster, fixture::id(4), 0)
}

/// The level collision the edits rebuilt.
fn rebuilt(app: &App) -> ::tags::collision::Bsp {
    app.modeling.session.level_change(fixture::id(4)).expect("the edit rebuilt the level").rebuilt.level.bsp.clone()
}

/// Where a ray down from `(x, y, 2)` meets `bsp`.
fn floor_at(bsp: &::tags::collision::Bsp, x: f32, y: f32) -> Option<f32> {
    let (a, b) = ([x, y, 2.0], [x, y, -1.0]);
    query::vector(bsp, a, b).hit.map(|h| a[2] + h.t * (b[2] - a[2]))
}

/// The floor vertex at `p`.
fn vert(app: &App, p: [f32; 3]) -> u32 {
    let mesh = app.modeling.session.mesh(floor()).unwrap();
    mesh.vert_ids().find(|&v| mesh.position(v) == p).unwrap().0
}

#[test]
fn a_click_opens_the_cluster_and_picks_the_face_under_it() {
    let t = Temp::new("bsp-mesh-pick");
    let (mut api, mut app, _) = level(&t);
    let s = call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}));
    assert_eq!(s["target"], Value::Null);
    assert_eq!(s["keep_collision"], true);

    let s = down(&mut api, &mut app, 1.0, 1.0, false);
    assert_eq!(s["target"], FLOOR);
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("face"), json!(1)));
    assert_eq!((s["verts"].clone(), s["faces"].clone()), (json!(4), json!(2)));
    assert_eq!(s["collision"]["state"], "file");
    assert_eq!(s["needs_rebake"], false);
    let picked = app.modeling.session.mesh(floor()).unwrap().selection().faces().next().unwrap();

    // The other triangle, added; the same one again, toggled off.
    let s = down(&mut api, &mut app, 3.0, 3.0, true);
    assert_eq!(s["selected"], 2);
    let s = down(&mut api, &mut app, 3.0, 3.0, true);
    assert_eq!(s["selected"], 1);
    assert_eq!(app.modeling.session.mesh(floor()).unwrap().selection().faces().next(), Some(picked));

    // Off the level: the selection clears, the area stays open.
    let s = down(&mut api, &mut app, 10.0, 10.0, false);
    assert_eq!((s["target"].clone(), s["selected"].clone()), (json!(FLOOR), json!(0)));

    // Vertex mode picks the corner nearest the hit.
    let s = call(&mut api, &mut app, m::BSP_MESH_PICK, json!({"origin": [3.9, 3.9, 5], "dir": [0, 0, -1], "mode": "vert"}));
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("vert"), json!(1)));
    let mesh = app.modeling.session.mesh(floor()).unwrap();
    assert_eq!(mesh.selection().verts().next().map(|v| v.0), Some(vert(&app, [4.0, 4.0, 0.0])));

    let bad = api.call(&mut app, m::BSP_MESH_PICK, json!({"origin": [1, 1, 5], "dir": [0, 0, 0]}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}

#[test]
fn coplanar_grows_a_triangle_to_the_floor_and_a_box_picks_a_corner() {
    let t = Temp::new("bsp-mesh-select");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    let s = call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"coplanar": true}));
    assert_eq!(s["selected"], 2, "both floor triangles are in its plane");

    let s = call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"mode": "vert", "box": {"lo": [3, 3, -1], "hi": [5, 5, 1]}}));
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("vert"), json!(1)));
    let s = call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"invert": true}));
    assert_eq!(s["selected"], 3);
    let s = call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"none": true}));
    assert_eq!(s["selected"], 0);
    let id = vert(&app, [0.0, 0.0, 0.0]);
    let s = call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"ids": [id], "op": "add"}));
    assert_eq!(s["selected"], 1);

    // Coplanar needs a face to grow from.
    let none = api.call(&mut app, m::BSP_MESH_SELECT, json!({"mode": "face", "none": true}));
    assert!(none.is_ok());
    let r = api.call(&mut app, m::BSP_MESH_SELECT, json!({"coplanar": true}));
    assert_eq!(code_of(r), code::REFUSED);
}

#[test]
fn a_moved_floor_collides_where_it_went_and_one_undo_takes_both_back() {
    let t = Temp::new("bsp-mesh-move");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    let s = lift(&mut api, &mut app, 0.25);
    assert_eq!(s["collision"]["state"], "in_step", "{s}");
    assert_eq!((s["lightmap_stale"].clone(), s["needs_rebake"].clone()), (json!(2), json!(true)));

    let bsp = rebuilt(&app);
    let z = floor_at(&bsp, 1.0, 1.0).expect("a ray down meets the moved floor");
    assert!((z - 0.25).abs() < 1e-3, "{z}");
    assert_eq!(query::locate(&bsp, [1.0, 1.0, 0.1]), None, "under the moved floor is solid");
    assert!(query::locate(&bsp, [1.0, 1.0, 0.5]).is_some(), "over it is open");

    // The move and its rebuild are one step.
    let s = call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(s["collision"]["state"], "file");
    assert!(app.modeling.session.level_change(fixture::id(4)).is_none());
    let mesh = app.modeling.session.mesh(floor()).unwrap();
    assert!(mesh.vert_ids().all(|v| mesh.position(v)[2] == 0.0));
    let s = call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({"redo": true}));
    assert_eq!(s["collision"]["state"], "in_step");
    assert!((floor_at(&rebuilt(&app), 1.0, 1.0).unwrap() - 0.25).abs() < 1e-3);
}

#[test]
fn rebuilding_stale_cluster_collision_preserves_selection_and_the_keep_setting() {
    let t = Temp::new("bsp-mesh-rebuild");
    let (mut api, mut app, _) = level(&t);
    let retry = m::BSP_MESH_REBUILD_COLLISION;
    assert_eq!(code_of(api.call(&mut app, retry, json!({}))), code::NO_DOCUMENT);
    down(&mut api, &mut app, 1.0, 1.0, false);
    assert_eq!(code_of(api.call(&mut app, retry, json!({}))), code::REFUSED);
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    let before = lift(&mut api, &mut app, 0.25);
    assert_eq!(before["collision"]["state"], "stale");
    let r = call(&mut api, &mut app, retry, json!({}));
    assert_eq!(r["bsp"], "e1000004");
    assert_eq!(r["collision"]["state"], "in_step");
    assert!((floor_at(&rebuilt(&app), 1.0, 1.0).unwrap() - 0.25).abs() < 1e-3);
    let after = call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}));
    assert_eq!(r["collision"], after["collision"]);
    for field in ["ops", "selected", "keep_collision", "lightmap_stale"] {
        assert_eq!(after[field], before[field]);
    }
    assert_eq!(code_of(api.call(&mut app, retry, json!({}))), code::REFUSED);
    let undone = call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(undone["collision"]["state"], "stale");
    assert_eq!(undone["ops"], before["ops"]);
}

#[test]
fn extrude_delete_and_merge_keep_the_collision_or_say_why_not() {
    let t = Temp::new("bsp-mesh-ops");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"coplanar": true}));

    // Extrude: the floor rises on new sides and collides at its top.
    let s = call(&mut api, &mut app, m::BSP_MESH_OP, json!({"op": "extrude", "distance": 0.25}));
    assert!(s["faces"].as_u64().unwrap() > 2, "{s}");
    assert_eq!(s["collision"]["state"], "in_step");
    let z = floor_at(&rebuilt(&app), 1.0, 1.0).unwrap();
    assert!((z - 0.25).abs() < 1e-3, "{z}");
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));

    // Delete: the floor under the portal cannot go; nothing changes.
    call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"mode": "face", "all": true}));
    let r = api.call(&mut app, m::BSP_MESH_OP, json!({"op": "delete"}));
    assert_eq!(code_of(r), code::REFUSED);
    let s = call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}));
    assert_eq!((s["faces"].clone(), s["collision"]["state"].clone()), (json!(2), json!("file")));

    // Merge two corners: refused in step, done once collision is let go.
    let ids = [vert(&app, [4.0, 0.0, 0.0]), vert(&app, [4.0, 4.0, 0.0])];
    call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"mode": "vert", "ids": ids}));
    let r = api.call(&mut app, m::BSP_MESH_OP, json!({"op": "merge", "at": "center"}));
    assert_eq!(code_of(r), code::REFUSED);
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    let s = call(&mut api, &mut app, m::BSP_MESH_OP, json!({"op": "merge", "at": "center"}));
    assert_eq!((s["verts"].clone(), s["keep_collision"].clone()), (json!(3), json!(false)));
    assert_eq!(s["collision"]["state"], "stale");

    let rev = app.modeling.session.rev();
    let failure = api.call(&mut app, m::BSP_MESH_REBUILD_COLLISION, json!({})).unwrap_err();
    assert_eq!(failure.code, code::REFUSED);
    let reason = app.bsp_rebuild_error(floor().tag).expect("show the compiler refusal beside Retry");
    assert!(reason.contains("Collision unchanged") && failure.message.contains(reason));
    assert_eq!(app.modeling.session.rev(), rev);
    assert_eq!(s, call(&mut api, &mut app, m::BSP_MESH_STATE, json!({})));
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(app.modeling.session.mesh(floor()).unwrap().vert_count(), 4);
    assert!(app.bsp_rebuild_error(floor().tag).is_none());
    let bad = api.call(&mut app, m::BSP_MESH_OP, json!({"op": "bevel"}));
    assert_eq!(code_of(bad), code::INVALID_PARAMS);
}

#[test]
fn save_puts_a_map_patch_in_the_edit_target_that_rebuilds_the_edited_map() {
    let t = Temp::new("bsp-mesh-save");
    let (mut api, mut app, map_path) = level(&t);
    let base = std::fs::read(&map_path).unwrap();

    // Nothing to save, then refused until unverified writes are allowed.
    down(&mut api, &mut app, 1.0, 1.0, false);
    let r = api.call(&mut app, m::BSP_MESH_SAVE, json!({}));
    assert_eq!(code_of(r), code::REFUSED);
    lift(&mut api, &mut app, 0.25);
    let s = call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}));
    assert_eq!(s["save_refusal"], crate::app::modeling::UNVERIFIED_REFUSAL);
    let r = api.call(&mut app, m::BSP_MESH_SAVE, json!({}));
    let Err(e) = r else { panic!("saved unverified geometry") };
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(e.message, crate::app::modeling::UNVERIFIED_REFUSAL);

    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    let saved = call(&mut api, &mut app, m::BSP_MESH_SAVE, json!({}));
    assert_eq!((saved["saved"].clone(), saved["to"].clone()), (json!(true), json!("mine")));
    let rel = saved["patch"].as_str().unwrap().to_owned();
    let dir = data.join("packages/mine");
    let patch = std::fs::read(dir.join(&rel)).unwrap();
    assert_eq!(saved["bytes"], patch.len());
    let map_name = app.session.map_name().unwrap().to_owned();
    let (_, base_file) = package_doc::mesh_patch_files(&map_name.to_ascii_lowercase());
    let toml = std::fs::read_to_string(dir.join(base_file)).unwrap();
    assert!(toml.contains(&content_hash::Sha256::of(&base).to_string()), "{toml}");
    let manifest = std::fs::read_to_string(dir.join("package.toml")).unwrap();
    assert_eq!(manifest.matches("map-patch").count(), 1, "{manifest}");

    // The patch over the disc map is the map with the edit.
    let edited = match ::content::patch::Patch::parse(&patch).unwrap() {
        ::content::patch::Patch::Ppf(ppf) => {
            let mut o = ::content::patch::Overlay::new(base.len() as u64);
            o.apply(&ppf.patch).unwrap();
            o.materialise(base.clone())
        }
        ::content::patch::Patch::Bps(b) => b.apply(&base).unwrap(),
        ::content::patch::Patch::Ips(_) => panic!("never written"),
    };
    let changes = app.geometry_changes();
    assert_eq!(edited, geometry_map(app.session.source().unwrap(), &changes).unwrap());
    let mut back = Map::from_reader(Cursor::new(edited.clone())).unwrap();
    let level = level_rebuild::read(&mut back, fixture::id(4)).unwrap();
    assert_eq!(query::locate(&level.level.level.bsp, [1.0, 1.0, 0.1]), None, "the saved level collides at the moved floor");

    // A second save replaces the item, not adds one.
    lift(&mut api, &mut app, 0.25);
    let again = call(&mut api, &mut app, m::BSP_MESH_SAVE, json!({}));
    assert!(dir.join(again["patch"].as_str().unwrap()).is_file());
    let manifest = std::fs::read_to_string(dir.join("package.toml")).unwrap();
    assert_eq!(manifest.matches("map-patch").count(), 1, "one item per map: {manifest}");
}

#[test]
fn the_state_says_whether_an_edit_touches_collision_too() {
    let t = Temp::new("bsp-mesh-geometry");
    let (mut api, mut app, _) = level(&t);
    // No area open: no kind.
    assert_eq!(call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}))["geometry"], Value::Null);
    // In step: the floor's edits rebuild the level collision.
    let s = down(&mut api, &mut app, 1.0, 1.0, false);
    assert_eq!((s["geometry"].clone(), s["keep_collision"].clone()), (json!("both"), json!(true)));
    assert_eq!(app.desk().geometry_kind(floor()).name(), "both");
    // The mesh methods on the same target agree.
    assert_eq!(call(&mut api, &mut app, m::MESH_STATS, Value::Null)["geometry"], "both");
    // Collision let go: visual geometry alone.
    app.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    let s = call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}));
    assert_eq!((s["geometry"].clone(), s["keep_collision"].clone()), (json!("render"), json!(false)));
    assert_eq!(call(&mut api, &mut app, m::MESH_STATS, Value::Null)["geometry"], "render");
    let listed = call(&mut api, &mut app, m::GEOMETRY_LIST, json!({}));
    let row = listed.as_array().unwrap().iter().find(|r| r["target"] == FLOOR).unwrap();
    assert_eq!((row["geometry"].clone(), row["kind"].clone()), (json!("render"), json!("cluster")));
}

#[test]
fn an_instance_copy_keeps_the_source_mesh_and_reports_local_bounds() {
    let t = Temp::new("bsp-mesh-copy");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    let before = tree(&mut api, &mut app);
    let invalid = json!({"copy":true, "landmark":true});
    assert_eq!(code_of(api.call(&mut app, m::BSP_MESH_SNIP, invalid)), code::INVALID_PARAMS);
    let params = json!({"to":"instance", "copy":true, "role":"canopy tree", "landmark":true});
    let s = call(&mut api, &mut app, m::BSP_MESH_SNIP, params);
    assert_eq!(s["instance"], json!({"definition": 0, "placement": 0}));
    for key in ["faces", "verts", "selected", "sealed", "collision", "ops"] {
        assert_eq!(s[key], before[key], "{key}");
    }
    let sealed = call(&mut api, &mut app, m::BSP_MESH_SEALED, json!({}));
    let def = &sealed["instances"][0];
    assert_eq!(def["sources"][0]["role"], "canopy tree");
    assert_eq!(def["sources"][0]["landmark"], true);
    assert_eq!(def["sources"][0]["from"], def["from"]);
    assert_eq!(def["sources"][0]["pivot"], json!([1.0, 2.0, 0.0]));
    assert_eq!(def["faces"], 7);
    assert!(!def["materials"].as_array().unwrap().is_empty());
    for (key, expected) in [("min", [-0.5, -0.5, 0.0]), ("max", [0.5, 0.5, 1.0])] {
        let actual: [f32; 3] = serde_json::from_value(def["bounds"][key].clone()).unwrap();
        assert!(actual.iter().zip(expected).all(|(&x, y)| (x - y).abs() < 1e-5), "{key} {actual:?}");
    }
    let undone = call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert!(undone["instance"].is_null());
    let sealed = call(&mut api, &mut app, m::BSP_MESH_SEALED, json!({}));
    assert_eq!(sealed["instances"], json!([]));
}

#[test]
fn joining_two_copies_removes_only_their_caps_and_undo_restores_both() {
    let t = Temp::new("bsp-mesh-join");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    facing_caps(&mut api, &mut app);
    let params = json!({"first":0, "first_cap":0, "second":1, "second_cap":0});
    let s = call(&mut api, &mut app, m::BSP_MESH_JOIN, params);
    assert_eq!(s["instance"], json!({"definition":2,"placement":0}));
    let sealed = call(&mut api, &mut app, m::BSP_MESH_SEALED, json!({}));
    let defs = &sealed["instances"];
    assert_eq!(defs[0]["placements"], json!([]));
    assert_eq!(defs[1]["placements"], json!([]));
    assert_eq!(defs[2]["sources"][0]["role"], "stairwell");
    assert_eq!(defs[2]["sources"][1]["role"], "gallery");
    assert_eq!(defs[2]["faces"], 12);
    assert_eq!(defs[2]["caps"], json!([]));
    assert_eq!(defs[2]["crossing"], false, "a solid prop is not a doorway");
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    let sealed = call(&mut api, &mut app, m::BSP_MESH_SEALED, json!({}));
    let defs = sealed["instances"].as_array().unwrap();
    assert_eq!(defs.len(), 2);
    assert!(defs.iter().all(|d| d["placements"].as_array().unwrap().len() == 1));
}

#[test]
fn a_tree_snipped_to_an_instance_leaves_the_structure_sealed_and_a_copy_is_a_placement() {
    let t = Temp::new("bsp-mesh-snip");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    let before = tree(&mut api, &mut app);
    // The floor's outer border is open, as the file has it; nothing else.
    assert_eq!(before["sealed"], json!({"sealed": false, "open": 4, "non_manifold": 0}));
    let faces = before["faces"].as_u64().unwrap();

    let s = call(&mut api, &mut app, m::BSP_MESH_SNIP, json!({"to": "instance"}));
    assert_eq!(s["instance"], json!({"definition": 0, "placement": 0}));
    assert_eq!(s["sealed"], before["sealed"], "the hole is capped");
    assert_eq!(s["faces"].as_u64().unwrap(), faces - 6 + 1);
    let cut = app.surgery.last(&app.modeling.session).expect("a retained outline");
    assert!(cut.opening && !cut.foot.is_empty());
    assert_eq!(cut.at, cut.origin);
    assert_eq!(cut.placed, Some((0, 0)));
    assert_eq!(s["collision"]["state"], "in_step");
    // It can be saved, but for the switch every geometry write waits on.
    assert_eq!(s["save_refusal"], crate::app::modeling::UNVERIFIED_REFUSAL);
    // Until it is, the World's own copy has it where it stands.
    let seen = app.geometry_seen();
    assert_eq!((seen.refusal, seen.raw_appends.is_empty()), (None, false));
    assert!(app.geometry_writes().refusal.is_some(), "no other copy has it");

    let s = call(
        &mut api,
        &mut app,
        m::BSP_MESH_TRANSFORM,
        json!({"instance": {"definition": 0, "placement": 0}, "copy": true, "translate": [0, 1, 0]}),
    );
    assert_eq!(s["instance"], json!({"definition": 0, "placement": 1}));
    let sealed = call(&mut api, &mut app, m::BSP_MESH_SEALED, json!({}));
    let placements = sealed["instances"][0]["placements"].as_array().unwrap().clone();
    assert_eq!(placements.len(), 2);
    let y = |p: &Value| p["position"][1].as_f64().unwrap();
    assert!((y(&placements[1]) - y(&placements[0]) - 1.0).abs() < 1e-4);
    assert_eq!(sealed["instances"][0]["faces"], 7, "the tree closed at its foot");
    assert_eq!(sealed["refused"], Value::Null);

    // Undo takes the copy back, then the snip.
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    let sealed = call(&mut api, &mut app, m::BSP_MESH_SEALED, json!({}));
    assert_eq!(sealed["instances"][0]["placements"].as_array().unwrap().len(), 1);
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    let s = call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}));
    assert_eq!(s["faces"].as_u64().unwrap(), faces);
}

#[test]
fn a_placed_piece_is_saved_as_part_of_its_room_and_stands_there_when_reopened() {
    let t = Temp::new("bsp-mesh-settle");
    let (mut api, mut app, _) = level(&t);
    // With the whole level open, as the Geometry tool has it.
    down(&mut api, &mut app, 1.0, 1.0, false);
    tree(&mut api, &mut app);
    call(&mut api, &mut app, m::BSP_WHOLE_OPEN, json!({}));
    let s = call(&mut api, &mut app, m::BSP_MESH_SNIP, json!({"to": "instance"}));
    assert_eq!(s["instance"], json!({"definition": 0, "placement": 0}), "{s}");
    let at = json!({"definition": 0, "placement": 0});
    call(&mut api, &mut app, m::BSP_MESH_TRANSFORM, json!({"instance": at, "translate": [2, 0, 0.5]}));

    // A save the switch refuses leaves the piece a placed one.
    assert_eq!(code_of(api.call(&mut app, m::BSP_MESH_SAVE, json!({}))), code::REFUSED);
    assert_eq!(app.modeling.session.placed_pieces(), 1);
    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let data = app.data_root();
    package_doc::new(&data, "mine", "Mine").unwrap();
    package_doc::edit_target(&data, Some("mine"), false).unwrap();
    assert_eq!(call(&mut api, &mut app, m::BSP_MESH_SAVE, json!({}))["saved"], true);
    assert_eq!(app.modeling.session.placed_pieces(), 0);
    let faces = app.modeling.session.mesh(floor()).unwrap().export().triangles.len();

    // The saved map, opened again.
    let edited = geometry_map(app.session.source().unwrap(), &app.geometry_changes()).unwrap();
    let path = t.path("again.map");
    std::fs::write(&path, &edited).unwrap();
    let mut again = App::new();
    again.set_data_root(t.path("again"));
    call(&mut api, &mut again, m::SOURCE_OPEN, json!({"path": path.display().to_string()}));
    let s = down(&mut api, &mut again, 3.0, 2.0, false);
    assert_eq!(s["faces"].as_u64(), Some(faces as u64), "{s}");
    let mesh = again.modeling.session.mesh(floor()).unwrap();
    let top = mesh.vert_ids().map(|v| mesh.position(v)[2]).fold(f32::MIN, f32::max);
    assert!((top - 1.5).abs() < 1e-3, "the tree stands where it was put: {top}");
    let mut back = Map::from_reader(Cursor::new(edited)).unwrap();
    let level = level_rebuild::read(&mut back, fixture::id(4)).unwrap();
    assert_eq!(query::locate(&level.level.level.bsp, [3.0, 2.0, 1.0]), None, "and players walk into it");

    // One undo gives the placed piece back.
    call(&mut api, &mut app, m::BSP_MESH_UNDO, json!({}));
    assert_eq!(app.modeling.session.placed_pieces(), 1);
    let r = call(&mut api, &mut app, m::BSP_MESH_SETTLE, json!({}));
    assert!(r["instance"].is_null(), "{r}");
    assert_eq!(code_of(api.call(&mut app, m::BSP_MESH_SETTLE, json!({}))), code::REFUSED, "none is left");
}

#[test]
fn a_copy_that_cannot_seal_is_refused_with_its_edges_and_changes_nothing() {
    let t = Temp::new("bsp-mesh-refuse");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    let before = tree(&mut api, &mut app);
    // A copy left where the tree stands would share every edge with it.
    let bad = api.call(&mut app, m::BSP_MESH_TRANSFORM, json!({"copy": true}));
    assert_eq!(code_of(bad), code::REFUSED);
    let sealed = call(&mut api, &mut app, m::BSP_MESH_SEALED, json!({}));
    assert!(!sealed["refused"]["non_manifold_edges"].as_array().unwrap().is_empty(), "the edges drawn in red");
    let s = call(&mut api, &mut app, m::BSP_MESH_STATE, json!({}));
    assert_eq!((s["faces"].clone(), s["ops"].clone()), (before["faces"].clone(), before["ops"].clone()));

    // Moved up within the structure it seals: its foot is capped.
    let s = call(&mut api, &mut app, m::BSP_MESH_TRANSFORM, json!({"translate": [0, 0, 0.5]}));
    assert_eq!(s["sealed"], before["sealed"]);
    assert_eq!(s["faces"].as_u64().unwrap(), before["faces"].as_u64().unwrap() + 2);
    let z = floor_at(&rebuilt(&app), 1.0, 2.0).expect("the moved top");
    assert!((z - 1.5).abs() < 1e-3, "{z}");
}

#[test]
fn a_lasso_takes_the_faces_seen_inside_it() {
    let t = Temp::new("bsp-mesh-lasso");
    let (mut api, mut app, _) = level(&t);
    down(&mut api, &mut app, 1.0, 1.0, false);
    let lasso = json!({"eye": [2, 2, 10], "points": [[-1, -1, 5], [5, -1, 5], [5, 5, 5], [-1, 5, 5]]});
    let s = call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"lasso": lasso}));
    assert_eq!((s["mode"].clone(), s["selected"].clone()), (json!("face"), json!(2)));
    // A lasso round one corner of the floor holds no whole face.
    let corner = json!({"eye": [2, 2, 10], "points": [[3, 3, 5], [5, 3, 5], [5, 5, 5], [3, 5, 5]]});
    let s = call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"lasso": corner}));
    assert_eq!(s["selected"], 0);
}

/// What the browser does with Save the geometry and the next opening
/// (docs/apps/studio-web/web-editor.md, "Saving"): the worker makes the
/// patch from the disc's map, the package keeps it, and the worker lays it
/// over the disc's map before anything reads the level.
#[test]
fn a_face_pulled_out_is_there_when_the_level_opens_with_its_saved_geometry() {
    let t = Temp::new("bsp-mesh-laid");
    let (mut api, mut app, disc) = level(&t);
    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let disc = std::fs::read(disc).unwrap();
    let data = t.path("kept");
    package_doc::ensure_unsorted(&data).unwrap();
    let scratch = crate::app::patch_store::SCRATCH;
    assert!(package_doc::kept_map_patch(&data, scratch, "textured").unwrap().is_none());

    // Save, from the map that is open: the disc's, or that with a patch.
    let save = |app: &App, over: &[u8]| {
        let changes = app.session.carry_geometry(app.geometry_changes()).unwrap();
        let edited = h2_web::scenario::edited(over, &changes).unwrap();
        let (made, patch) = h2_web::scenario::patch(&disc, &edited, "textured level geometry");
        package_doc::put_map_patch(&data, scratch, "Textured", made.sha256.parse().unwrap(), &patch).unwrap();
        edited
    };
    // The next visit: the map the worker makes, opened from the start.
    let reopen = |api: &mut Api, name: &str| {
        let (sum, patch) = package_doc::kept_map_patch(&data, scratch, "textured").unwrap().expect("it is kept");
        let laid = h2_web::scenario::lay(disc.clone(), &sum.to_string(), &patch).unwrap();
        let path = t.path(name);
        std::fs::write(&path, &laid).unwrap();
        let mut again = App::new();
        again.set_data_root(t.path("again"));
        again.dispatch(Action::SetAllowUnverifiedGeometry(true));
        call(api, &mut again, m::SOURCE_OPEN, json!({"path": path.display().to_string()}));
        (again, laid)
    };
    let faces = |app: &App| app.modeling.session.mesh(floor()).unwrap().export().triangles.len();
    let top = |app: &App| {
        let mesh = app.modeling.session.mesh(floor()).unwrap();
        mesh.vert_ids().map(|v| mesh.position(v)[2]).fold(f32::MIN, f32::max)
    };

    down(&mut api, &mut app, 1.0, 1.0, false);
    let flat = faces(&app);
    call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"coplanar": true}));
    call(&mut api, &mut app, m::BSP_MESH_OP, json!({"op": "extrude", "distance": 0.25}));
    let pulled = faces(&app);
    assert!(pulled > flat);
    let edited = save(&app, &disc);

    let (mut again, laid) = reopen(&mut api, "again.map");
    assert!(laid == edited, "the laid map is the edited one");
    down(&mut api, &mut again, 1.0, 1.0, false);
    assert_eq!(faces(&again), pulled);
    assert!((top(&again) - 0.25).abs() < 1e-3, "the face stands where it was pulled to: {}", top(&again));

    // An edit of the laid level is saved with the one before it.
    again.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    lift(&mut api, &mut again, 0.25);
    save(&again, &laid);
    let (mut third, _) = reopen(&mut api, "third.map");
    down(&mut api, &mut third, 1.0, 1.0, false);
    assert_eq!(faces(&third), pulled);
    assert!((top(&third) - 0.5).abs() < 1e-3, "both edits: {}", top(&third));

    // Another copy of the map refuses it.
    let mut other = disc.clone();
    other.push(0);
    let (sum, patch) = package_doc::kept_map_patch(&data, scratch, "textured").unwrap().unwrap();
    let why = h2_web::scenario::lay(other, &sum.to_string(), &patch).unwrap_err();
    assert!(why.contains("another copy of the map"), "{why}");
}

/// h2studio does the same with the level it opens: the next start shows the
/// saved shape, once, and the disc's own when it is asked for.
#[test]
fn a_level_opens_with_the_geometry_a_package_keeps_of_it() {
    let t = Temp::new("bsp-mesh-again");
    let (mut api, mut app, path) = level(&t);
    let disc = std::fs::read(&path).unwrap();
    let data = app.data_root();
    // Studio started again over the same data folder.
    let start = |api: &mut Api| {
        let mut app = App::new();
        app.set_data_root(data.clone());
        app.dispatch(Action::SetAllowUnverifiedGeometry(true));
        call(api, &mut app, m::SOURCE_OPEN, json!({"path": path.display().to_string()}));
        app
    };
    let shape = |api: &mut Api, app: &mut App| {
        down(api, app, 1.0, 1.0, false);
        let mesh = app.modeling.session.mesh(floor()).unwrap();
        let top = mesh.vert_ids().map(|v| mesh.position(v)[2]).fold(f32::MIN, f32::max);
        (mesh.export().triangles.len(), (top * 100.0).round() as i32)
    };
    let said = |app: &App, what: &str| app.log().iter().any(|l| l.status.text().contains(what));

    app.dispatch(Action::SetAllowUnverifiedGeometry(true));
    let (flat, _) = shape(&mut api, &mut app);
    assert_eq!(app.laid_geometry(), None);
    call(&mut api, &mut app, m::BSP_MESH_SELECT, json!({"coplanar": true}));
    call(&mut api, &mut app, m::BSP_MESH_OP, json!({"op": "extrude", "distance": 0.25}));
    let (pulled, top) = shape(&mut api, &mut app);
    assert!(pulled > flat && top == 25);
    let saved = call(&mut api, &mut app, m::BSP_MESH_SAVE, json!({}));
    assert_eq!(saved["to"], crate::app::patch_store::SCRATCH);
    drop(app);

    let mut again = start(&mut api);
    assert_eq!(again.laid_geometry(), Some(crate::app::patch_store::SCRATCH));
    assert!(said(&again, "shown with the geometry saved in Unsorted"));
    assert!(!again.is_dirty(), "what is laid is no edit");
    assert_eq!(shape(&mut api, &mut again), (pulled, 25));

    // An edit of it is saved with the one before, from the disc's map.
    again.dispatch(Action::Bsp(BspAction::KeepCollision(false)));
    lift(&mut api, &mut again, 0.25);
    call(&mut api, &mut again, m::BSP_MESH_SAVE, json!({}));
    let mut third = start(&mut api);
    assert_eq!(shape(&mut api, &mut third), (pulled, 50));

    // The disc's own shape, and the saved one still kept.
    third.dispatch(Action::OpenOwnShape);
    assert_eq!(third.laid_geometry(), None);
    assert_eq!(shape(&mut api, &mut third), (flat, 0));

    // A map that has it in it already does not get it twice, and one it was
    // not made for stays as it is.
    let (sum, patch) = package_doc::kept_map_patch(&data, crate::app::patch_store::SCRATCH, "textured").unwrap().unwrap();
    let has = scenario_edit::save::carry::lay_patch(disc.clone(), sum, &patch).unwrap();
    std::fs::write(&path, &has).unwrap();
    let mut built = start(&mut api);
    assert_eq!(built.laid_geometry(), None);
    assert!(said(&built, "has it already"));
    assert_eq!(shape(&mut api, &mut built), (pulled, 50));
    std::fs::write(&path, [&disc[..], &[0; 512]].concat()).unwrap();
    let mut other = start(&mut api);
    assert!(said(&other, "made for another copy of the map"));
    assert_eq!(shape(&mut api, &mut other), (flat, 0));
}
