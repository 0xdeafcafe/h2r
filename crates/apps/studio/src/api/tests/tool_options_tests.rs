//! `tool.*`: the viewport's tool options over the invented map with a
//! level of our own (it has no BSP): a flat floor at z = 0, or a ramp
//! rising 30 degrees along +x.

use scenario_edit::geometry::{self, Tri};

use super::*;

fn flat(z: f32) -> Vec<Tri> {
    let c = |x: f32, y: f32| [x, y, z];
    let n = [0.0, 0.0, 1.0];
    vec![
        Tri { p: [c(-100.0, -100.0), c(100.0, -100.0), c(100.0, 100.0)], n },
        Tri { p: [c(-100.0, -100.0), c(100.0, 100.0), c(-100.0, 100.0)], n },
    ]
}

fn ramp() -> Vec<Tri> {
    let (s, c) = 30.0_f32.to_radians().sin_cos();
    let (x, z) = (10.0 * c, 10.0 * s);
    let n = [-s, 0.0, c];
    vec![
        Tri { p: [[0.0, -5.0, 0.0], [x, -5.0, z], [x, 5.0, z]], n },
        Tri { p: [[0.0, -5.0, 0.0], [x, 5.0, z], [0.0, 5.0, 0.0]], n },
    ]
}

/// The invented map over `world` (its blocks may grow, for the entries a
/// test places), and the camera looking along +x.
fn level(t: &Temp, world: Vec<Tri>) -> (Api, App) {
    let mut app = app(t);
    let api = Api::new();
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(world);
    app.session.camera_mut().yaw = 0.0;
    (api, app)
}

/// The first spawn point, selected.
fn select_a_spawn(app: &mut App) -> geometry::Marker {
    let marker = *app
        .session
        .markers()
        .iter()
        .find(|m| m.block == BlockKind::StartingLocations)
        .expect("the invented map has spawn points");
    app.session.select(Some((marker.block, marker.index)));
    marker
}

fn vec3(v: &Value) -> [f32; 3] {
    let a = v.as_array().unwrap_or_else(|| panic!("{v}"));
    [0, 1, 2].map(|i| a[i].as_f64().unwrap() as f32)
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
}

#[test]
fn tool_options_read_set_and_refuse_a_bad_value_whole() {
    let t = Temp::new("tool-options");
    let (mut api, mut app) = level(&t, flat(0.0));
    let o = call(&mut api, &mut app, m::TOOL_OPTIONS, Value::Null);
    assert_eq!(o["gravity"], false);
    assert_eq!(o["random"], json!({"yaw": false, "pitch": false, "roll": false}));
    assert_eq!(o["readout"], true);

    let o = call(
        &mut api,
        &mut app,
        m::TOOL_OPTIONS,
        json!({"nudge": 0.5, "angle_nudge": 15, "max_slope": 30, "gravity": true,
               "snap_markers": true, "snap_normal": true, "random": {"roll": true}, "readout": false}),
    );
    assert_eq!((o["nudge"].as_f64(), o["angle_nudge"].as_f64(), o["max_slope"].as_f64()), (Some(0.5), Some(15.0), Some(30.0)));
    assert_eq!(o["random"], json!({"yaw": false, "pitch": false, "roll": true}));
    let o = call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"lean": 0.5, "sink": 0.25, "piece_size": [0.75, 1.25]}));
    assert_eq!(o["lean"], 0.5);
    assert_eq!(o["sink"], 0.25);
    assert_eq!(o["piece_size"], json!([0.75, 1.25]));
    let set = app.tool_options;
    assert!(set.gravity && set.snap_markers && set.snap_normal && !set.readout);

    // A bad param changes nothing, even beside good ones.
    for bad in [
        json!({"nudge": 0}),
        json!({"lean": 1.1}),
        json!({"lean": 0, "snap_normal": true}),
        json!({"sink": -0.5}),
        json!({"piece_size": [1.5, 0.5]}),
        json!({"piece_size": [1]}),
        json!({"max_slope": 91}),
        json!({"gravity": "yes"}),
        json!({"random": {"yaw": 1}}),
        json!({"random": true}),
        json!({"nudge": 2, "angle_nudge": -1}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::TOOL_OPTIONS, bad)), code::INVALID_PARAMS);
    }
    assert_eq!(app.tool_options, set);
}

#[test]
fn a_translate_nudge_moves_the_selection_along_the_heading_in_one_undo_step() {
    let t = Temp::new("tool-nudge");
    let (mut api, mut app) = level(&t, flat(0.0));
    assert_eq!(code_of(api.call(&mut app, m::TOOL_NUDGE, json!({"key": "forward"}))), code::REFUSED);
    let marker = select_a_spawn(&mut app);
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"nudge": 0.5}));

    let r = call(&mut api, &mut app, m::TOOL_NUDGE, json!({"key": "forward"}));
    let want = [marker.position[0] + 0.5, marker.position[1], marker.position[2]];
    assert!(near(vec3(&r["position"]), want), "{r}");
    assert!(near(app.session.selected_transform().unwrap().position, want));
    let r = call(&mut api, &mut app, m::TOOL_NUDGE, json!({"key": "left"}));
    let want = [want[0], want[1] + 0.5, want[2]];
    assert!(near(vec3(&r["position"]), want), "{r}");
    let r = call(&mut api, &mut app, m::TOOL_NUDGE, json!({"key": "up"}));
    assert!((vec3(&r["position"])[2] - (marker.position[2] + 0.5)).abs() < 1e-3);

    // Each press is one undo step.
    app.dispatch(Action::Undo);
    assert!((app.session.selected_transform().unwrap().position[2] - marker.position[2]).abs() < 1e-3);
    assert_eq!(code_of(api.call(&mut app, m::TOOL_NUDGE, json!({"key": "sideways"}))), code::INVALID_PARAMS);
}

#[test]
fn local_axes_nudge_along_the_placements_own_heading() {
    let t = Temp::new("tool-nudge-local");
    let (mut api, mut app) = level(&t, flat(0.0));
    let marker = select_a_spawn(&mut app);
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"nudge": 1}));
    let yaw = app.session.selected_transform().unwrap().ypr()[0];
    let r = call(&mut api, &mut app, m::TOOL_NUDGE, json!({"key": "forward", "local": true}));
    let want = [
        marker.position[0] + yaw.cos(),
        marker.position[1] + yaw.sin(),
        marker.position[2],
    ];
    assert!(near(vec3(&r["position"]), want), "{r} want {want:?}");
}

#[test]
fn an_angular_nudge_turns_the_selection_a_step() {
    let t = Temp::new("tool-nudge-angle");
    let (mut api, mut app) = level(&t, flat(0.0));
    select_a_spawn(&mut app);
    let before = app.session.selected_transform().unwrap().ypr()[0].to_degrees();
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"angle_nudge": 10}));
    let r = call(&mut api, &mut app, m::TOOL_NUDGE, json!({"key": "yaw_left"}));
    let yaw = r["ypr"][0].as_f64().unwrap() as f32;
    assert!((yaw - (before + 10.0)).abs() < 1e-2, "{r}");
    let stored = app.session.selected_transform().unwrap().ypr()[0].to_degrees();
    assert!((stored - (before + 10.0)).abs() < 1e-2, "{stored}");
}

#[test]
fn gravity_rests_a_nudge_on_the_ramp_and_the_slope_limit_refuses_it() {
    let t = Temp::new("tool-nudge-gravity");
    let (mut api, mut app) = level(&t, ramp());
    select_a_spawn(&mut app);
    let tan = 30.0_f32.to_radians().tan();
    let on = [2.0, 0.0, 2.0 * tan];
    app.dispatch(Action::GestureSet { position: on, ypr: app.session.selected_transform().unwrap().ypr() });
    app.dispatch(Action::EndGesture);
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"nudge": 1, "gravity": true, "max_slope": 45}));
    let r = call(&mut api, &mut app, m::TOOL_NUDGE, json!({"key": "forward"}));
    assert!(near(vec3(&r["position"]), [3.0, 0.0, 3.0 * tan]), "{r}");

    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"max_slope": 20}));
    let before = app.session.selected_transform().unwrap().position;
    assert_eq!(code_of(api.call(&mut app, m::TOOL_NUDGE, json!({"key": "forward"}))), code::REFUSED);
    assert_eq!(app.session.selected_transform().unwrap().position, before);
    // Up is no slope: it moves, gravity or not.
    call(&mut api, &mut app, m::TOOL_NUDGE, json!({"key": "up"}));
}

#[test]
fn drop_rests_the_selection_on_the_surface_below_it() {
    let t = Temp::new("tool-drop");
    let (mut api, mut app) = level(&t, flat(1.0));
    select_a_spawn(&mut app);
    let ypr = app.session.selected_transform().unwrap().ypr();
    app.dispatch(Action::GestureSet { position: [3.0, 4.0, 9.0], ypr });
    app.dispatch(Action::EndGesture);
    let r = call(&mut api, &mut app, m::TOOL_DROP, Value::Null);
    assert!(near(vec3(&r["position"]), [3.0, 4.0, 1.0]), "{r}");
    assert!(r["slope"].as_f64().unwrap().abs() < 1e-3);
    // Nothing below: refused.
    app.session.set_world_for_tests(flat(20.0));
    assert_eq!(code_of(api.call(&mut app, m::TOOL_DROP, Value::Null)), code::REFUSED);
}

#[test]
fn library_piece_turn_and_height_are_part_of_the_add() {
    let t = Temp::new("tool-library");
    let (mut api, mut app) = level(&t, flat(0.0));
    let block = BlockKind::Weapons;
    let count = |app: &App| app.session.scenario().unwrap().block(block).len();
    let before = count(&app);
    let id = app.session.scenario().unwrap().block(block).palette[0].id;
    app.sync_tags();
    let tag = app.tags.tags().iter().find(|t| t.id == id).map(|t| format!("tag:weap:{}", t.name)).unwrap();
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"gravity": true, "sink": 0.25, "piece_size": [1.25, 1.25]}));
    let r = call(&mut api, &mut app, m::TOOL_PLACE, json!({"tag": tag, "at": [0,0,3], "turn": 45}));
    assert!(near(vec3(&r["position"]), [0.0, 0.0, -0.25]));
    assert_eq!(count(&app), before + 1);
    let check = |app: &App| {
        let marker = app.session.markers().iter().find(|m| m.block == block && m.index == before).unwrap();
        assert_eq!(marker.scale, 1.25);
        assert!(near(marker.position, [0.0, 0.0, -0.25]));
        assert!(near(marker.axes[0], [0.707107, 0.707107, 0.0]));
    };
    check(&app);
    app.dispatch(Action::Undo);
    assert_eq!(count(&app), before);
    app.dispatch(Action::Redo);
    check(&app);
    let r = call(&mut api, &mut app, m::TOOL_PLACE, json!({"tag": tag, "at": [1,2,3], "keep_height": true}));
    assert!(near(vec3(&r["position"]), [1.0, 2.0, 3.0]));
}

#[test]
fn place_follows_the_options_gravity_snap_to_markers_normal_and_random() {
    let t = Temp::new("tool-place");
    let (mut api, mut app) = level(&t, flat(0.0));
    let count = |app: &App| app.session.scenario().unwrap().block(BlockKind::StartingLocations).len();
    let n = count(&app);

    // Off: the point is where it goes, and nothing turns it.
    let r = call(&mut api, &mut app, m::TOOL_PLACE, json!({"block": "starting_locations", "at": [1, 2, 6]}));
    assert!(near(vec3(&r["position"]), [1.0, 2.0, 6.0]), "{r}");
    assert_eq!(r["turned"], false);
    assert_eq!(count(&app), n + 1);
    assert_eq!(app.session.selected(), Some((BlockKind::StartingLocations, n)));

    // Gravity: it comes down to the floor.
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"gravity": true}));
    let r = call(&mut api, &mut app, m::TOOL_PLACE, json!({"block": "starting_locations", "at": [1, 2, 6]}));
    assert!(near(vec3(&r["position"]), [1.0, 2.0, 0.0]), "{r}");

    // Snap to markers: a point near a marker goes onto it (over gravity).
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"snap_markers": true}));
    let first = app.session.markers()[0].position;
    let near_it = [first[0] + 0.3, first[1], first[2] + 0.2];
    let marker = crate::viewport::placing::nearest_marker(app.session.markers(), near_it)
        .expect("a marker is within the snap radius")
        .position;
    let r = call(&mut api, &mut app, m::TOOL_PLACE, json!({"block": "starting_locations", "at": near_it}));
    assert!(near(vec3(&r["position"]), marker), "{r}");
    // Too far: the point stays.
    let far = [first[0] + 5.0, first[1], first[2] + 0.2];
    let r = call(&mut api, &mut app, m::TOOL_PLACE, json!({"block": "starting_locations", "at": far}));
    assert!(near(vec3(&r["position"]), [far[0], far[1], 0.0]) || near(vec3(&r["position"]), far), "{r}");
}

#[test]
fn snap_to_normal_tilts_a_placement_onto_the_ramp() {
    let t = Temp::new("tool-place-normal");
    let (mut api, mut app) = level(&t, ramp());
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"snap_normal": true}));
    let r = call(
        &mut api,
        &mut app,
        m::TOOL_PLACE,
        json!({"block": "starting_locations", "ray": {"origin": [3, 0, 9], "dir": [0, 0, -1]}}),
    );
    assert_eq!(r["turned"], true);
    let ypr = vec3(&r["ypr"]).map(f32::to_radians);
    let up = geometry::rotation(ypr)[2];
    let (s, c) = 30.0_f32.to_radians().sin_cos();
    assert!(near(up, [-s, 0.0, c]), "up {up:?}");
    assert!((vec3(&r["position"])[2] - 3.0 * 30.0_f32.to_radians().tan()).abs() < 1e-3, "{r}");
    // The ray must meet the level.
    assert_eq!(
        code_of(api.call(&mut app, m::TOOL_PLACE, json!({"block": "starting_locations", "ray": {"origin": [3, 0, 9], "dir": [0, 0, 1]}}))),
        code::REFUSED
    );
    assert_eq!(code_of(api.call(&mut app, m::TOOL_PLACE, json!({"block": "starting_locations"}))), code::INVALID_PARAMS);
    // A weapon that comes back is of nothing until one is chosen.
    let items = |app: &App| app.session.scenario().unwrap().block(BlockKind::NetgameEquipment).len();
    let had = items(&app);
    let blank = json!({"block": "netgame_equipment", "at": [1, 0, 3]});
    assert_eq!(code_of(api.call(&mut app, m::TOOL_PLACE, blank)), code::REFUSED);
    assert_eq!(items(&app), had);
}

#[test]
fn random_yaw_turns_a_new_entry_and_repeats_from_a_seed() {
    let t = Temp::new("tool-place-random");
    let (mut api, mut app) = level(&t, flat(0.0));
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"random": {"yaw": true}, "seed": 11}));
    let place = |api: &mut Api, app: &mut App| {
        call(api, app, m::TOOL_PLACE, json!({"block": "starting_locations", "at": [1, 1, 0]}))
    };
    let a = place(&mut api, &mut app);
    assert_eq!(a["turned"], true);
    let yaw = a["ypr"][0].as_f64().unwrap() as f32;
    assert!((0.0..360.0).contains(&yaw) && yaw != 0.0, "{a}");
    // Pitch and roll are off.
    assert_eq!((a["ypr"][1].as_f64(), a["ypr"][2].as_f64()), (Some(0.0), Some(0.0)));
    // The document holds the turn.
    let stored = app.session.selected_transform().unwrap().ypr()[0].to_degrees();
    assert!((stored - yaw).abs() < 1e-2, "{stored} {yaw}");
    // The next draws another; the same seed draws the same.
    let b = place(&mut api, &mut app);
    assert_ne!(a["ypr"], b["ypr"]);
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"seed": 11}));
    let c = place(&mut api, &mut app);
    assert_eq!(a["ypr"], c["ypr"]);
}

#[test]
fn the_readout_follows_the_visible_picture_and_selection() {
    let t = Temp::new("tool-readout");
    let (mut api, mut app) = level(&t, flat(0.0));
    let r = call(&mut api, &mut app, m::TOOL_READOUT, Value::Null);
    assert_eq!(r["pointer"], Value::Null);
    assert!(near(vec3(&r["camera"]), app.session.camera().eye()));
    assert_eq!(r["speed"].as_f64().unwrap() as f32, app.fly_speed());
    assert_eq!(r["viewport"], Value::Null);
    assert_eq!(r["selected"], 0);
    select_a_spawn(&mut app);
    app.tool_options.shown = Some(crate::viewport::placing::ViewportSample {
        pixels: [1280, 720],
        eye: Some([10.0, 0.0, 4.0]),
        hit: Some([1.0, 2.0, 3.0]),
    });
    let r = call(&mut api, &mut app, m::TOOL_READOUT, Value::Null);
    assert_eq!(r["pointer"], json!([1.0, 2.0, 3.0]));
    assert_eq!(r["camera"], json!([10.0, 0.0, 4.0]));
    assert_eq!(r["viewport"], json!([1280, 720]));
    assert_eq!(r["selected"], 1);
    let text = r["text"].as_str().unwrap();
    for field in ["Pointer 1.0, 2.0, 3.0", "Camera 10.0, 0.0, 4.0", "Speed", "1 selected", "1280×720 px"] {
        assert!(text.contains(field), "{text}");
    }
    call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"readout": false}));
    let r = call(&mut api, &mut app, m::TOOL_READOUT, Value::Null);
    assert_eq!(r["pointer"], Value::Null);
}

#[test]
fn drop_rests_every_selected_placement_on_its_own_ground_in_one_step() {
    let t = Temp::new("tool-drop-many");
    let (mut api, mut app) = level(&t, flat(0.0));
    let (w0, w1) = ((BlockKind::Weapons, 0), (BlockKind::Weapons, 1));
    let at = |app: &App, (kind, index): (BlockKind, usize)| {
        app.session.scenario().unwrap().get(kind, index, "position").unwrap().as_vec3().unwrap()
    };
    let before = [at(&app, w0), at(&app, w1)];
    app.dispatch(Action::SelectMany(vec![w0, w1]));
    let r = call(&mut api, &mut app, m::TOOL_DROP, Value::Null);
    assert_eq!(r["moved"], 2, "{r}");
    for (entry, was) in [w0, w1].into_iter().zip(before) {
        assert!(near(at(&app, entry), [was[0], was[1], 0.0]), "{entry:?}: {:?}", at(&app, entry));
    }
    assert!(app.session.undo());
    assert_eq!([at(&app, w0), at(&app, w1)], before, "one undo step puts both back");
}

#[test]
fn face_turns_the_selection_towards_a_point() {
    let t = Temp::new("tool-face");
    let (mut api, mut app) = level(&t, flat(0.0));
    let spawn = select_a_spawn(&mut app);
    let p = spawn.position;
    // A point straight along +y from the spawn: a quarter turn.
    let r = call(&mut api, &mut app, m::TOOL_FACE, json!({"at": [p[0], p[1] + 5.0, p[2]]}));
    assert_eq!(r["turned"], 1, "{r}");
    assert!((r["yaw"].as_f64().unwrap() - 90.0).abs() < 1e-3, "{r}");
    // Straight above it: nothing to face.
    assert_eq!(code_of(api.call(&mut app, m::TOOL_FACE, json!({"at": [p[0], p[1], p[2] + 5.0]}))), code::REFUSED);
    // Nothing selected: refused.
    app.session.select(None);
    assert_eq!(code_of(api.call(&mut app, m::TOOL_FACE, json!({"at": [0, 0, 0]}))), code::REFUSED);
}

#[test]
fn a_flags_group_lists_its_members_and_selects_them() {
    let t = Temp::new("scenario-group");
    let (mut api, mut app) = level(&t, flat(0.0));
    let r = call(&mut api, &mut app, m::SCENARIO_GROUP, json!({"block": "netgame_flags", "index": 0}));
    assert_eq!(r["members"], json!([0]), "{r}");
    assert_eq!(r["position"], 0);
    // The invented bomb spawn holds identifier 0, so 1 is free.
    assert_eq!((r["identifier"].as_i64(), r["next_free"].as_i64()), (Some(0), Some(1)), "{r}");
    let r = call(&mut api, &mut app, m::SCENARIO_GROUP, json!({"block": "netgame_flags", "index": 0, "select": true}));
    assert_eq!(r["selected"], 1);
    assert_eq!(app.session.selection(), vec![(BlockKind::NetgameFlags, 0)]);
    // Only flags have groups.
    let e = api.call(&mut app, m::SCENARIO_GROUP, json!({"block": "weapons", "index": 0}));
    assert_eq!(code_of(e), code::INVALID_PARAMS);
}

/// The first placement that turns on all three axes (a spawn point has only
/// a facing, which cannot tilt), selected, at `at` facing +x (yaw 0, so a
/// slope's tilt reads whole in pitch).
fn spawn_at(app: &mut App, at: [f32; 3]) {
    let marker = *app
        .session
        .markers()
        .iter()
        .find(|m| scenario_edit::layout::block(m.block).role(scenario_edit::Role::Rotation).is_some())
        .expect("the invented map has a placement with a full rotation");
    app.session.select(Some((marker.block, marker.index)));
    app.dispatch(Action::GestureSet { position: at, ypr: [0.0; 3] });
    app.dispatch(Action::EndGesture);
}

#[test]
fn drop_can_tilt_the_placement_to_the_surface_it_lands_on() {
    let t = Temp::new("tool-drop-align");
    let (mut api, mut app) = level(&t, ramp());
    spawn_at(&mut app, [2.0, 0.0, 5.0]);
    let r = call(&mut api, &mut app, m::TOOL_DROP, json!({}));
    let upright = vec3(&r["position"]);
    assert!((upright[2] - 2.0 * 30.0_f32.to_radians().tan()).abs() < 1e-3, "{r}");
    let tilt = |app: &App| {
        let y = app.session.selected_transform().unwrap().ypr();
        y[1].abs().max(y[2].abs()).to_degrees()
    };
    assert!(tilt(&app) < 1e-3, "off by default: it keeps its turn");
    // Asked for in the call, then as the option's default.
    spawn_at(&mut app, [2.0, 0.0, 5.0]);
    call(&mut api, &mut app, m::TOOL_DROP, json!({"align": true}));
    assert!((tilt(&app) - 30.0).abs() < 0.1, "{}", tilt(&app));
    spawn_at(&mut app, [2.0, 0.0, 5.0]);
    let o = call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"ground_align": true}));
    assert_eq!(o["ground_align"], true);
    call(&mut api, &mut app, m::TOOL_DROP, json!({}));
    assert!((tilt(&app) - 30.0).abs() < 0.1);
    call(&mut api, &mut app, m::TOOL_DROP, json!({"align": false}));
    assert!(tilt(&app) > 29.0, "an upright drop leaves the tilt it has");
}

#[test]
fn slide_follows_a_slope_keeping_its_height_in_one_undo_step() {
    let t = Temp::new("place-slide");
    let (mut api, mut app) = level(&t, ramp());
    spawn_at(&mut app, [1.0, 0.0, 1.5]);
    let start = app.session.selected_transform().unwrap().position;
    let rise = |x: f32| x * 30.0_f32.to_radians().tan();
    let up = start[2] - rise(1.0);
    let r = call(&mut api, &mut app, m::PLACE_SLIDE, json!({"path": [[2, 0, 5], [4, 0, 5], [6, 0, 5]]}));
    assert_eq!(r["steps"], 3, "{r}");
    let end = vec3(&r["position"]);
    assert!(near(end, [6.0, 0.0, rise(6.0) + up]), "{r}");
    assert!(near(vec3(&r["ground"]), [6.0, 0.0, rise(6.0)]), "{r}");
    // Down the slope again, one call: it follows and never sinks.
    let r = call(&mut api, &mut app, m::PLACE_SLIDE, json!({"to": [3, 0, 5]}));
    assert!(near(vec3(&r["position"]), [3.0, 0.0, rise(3.0) + up]), "{r}");
    // One undo step is the last call; one more is the first.
    assert!(app.session.undo());
    assert!(near(app.session.selected_transform().unwrap().position, end));
    assert!(app.session.undo());
    assert!(near(app.session.selected_transform().unwrap().position, start), "the path was one step");
}

#[test]
fn slide_tilts_only_when_asked_rounds_to_a_grid_and_refuses_off_the_level() {
    let t = Temp::new("place-slide-align");
    let (mut api, mut app) = level(&t, ramp());
    spawn_at(&mut app, [1.0, 0.0, 1.5]);
    let r = call(&mut api, &mut app, m::PLACE_SLIDE, json!({"to": [4.1, 0.3, 5], "grid": 0.5}));
    let p = vec3(&r["position"]);
    assert!((p[0] - 4.0).abs() < 1e-4 && (p[1] - 0.5).abs() < 1e-4, "{r}");
    let y = vec3(&r["ypr"]);
    assert!(y[1].abs() < 1e-3 && y[2].abs() < 1e-3, "{r}");
    let r = call(&mut api, &mut app, m::PLACE_SLIDE, json!({"to": [4, 0, 5], "align": true}));
    let y = vec3(&r["ypr"]);
    assert!((y[1].abs().max(y[2].abs()) - 30.0).abs() < 0.1, "{r}");
    // Off the ramp: refused, and nothing moved.
    let before = app.session.selected_transform().unwrap().position;
    assert_eq!(code_of(api.call(&mut app, m::PLACE_SLIDE, json!({"to": [50, 0, 5]}))), code::REFUSED);
    assert_eq!(code_of(api.call(&mut app, m::PLACE_SLIDE, json!({"path": [[4, 0, 5], [50, 0, 5]]}))), code::REFUSED);
    assert_eq!(app.session.selected_transform().unwrap().position, before);
    assert_eq!(code_of(api.call(&mut app, m::PLACE_SLIDE, json!({}))), code::INVALID_PARAMS);
    app.session.select(None);
    assert_eq!(code_of(api.call(&mut app, m::PLACE_SLIDE, json!({"to": [1, 0, 5]}))), code::REFUSED);
}

#[test]
fn the_options_hold_the_ground_switches() {
    let t = Temp::new("tool-ground-options");
    let (mut api, mut app) = level(&t, flat(0.0));
    let r = call(&mut api, &mut app, m::TOOL_OPTIONS, Value::Null);
    assert_eq!((r["ground_align"].as_bool(), r["slide"].as_bool()), (Some(false), Some(false)), "off by default");
    let r = call(&mut api, &mut app, m::TOOL_OPTIONS, json!({"slide": true}));
    assert_eq!(r["slide"], true);
}
