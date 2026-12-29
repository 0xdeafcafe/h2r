//! `place.scatter` and `place.launcher` over the invented map with a level
//! of our own (it has no BSP): a flat floor, a wall, and the invented
//! scenery whose physics model pushes (`fixture::fixture_with_launcher`).

use scenario_edit::geometry::{self, Tri};

use super::*;
use crate::viewport::{Press, launch, place_tools};

fn flat(z: f32) -> Vec<Tri> {
    let c = |x: f32, y: f32| [x, y, z];
    let n = [0.0, 0.0, 1.0];
    vec![
        Tri { p: [c(-100.0, -100.0), c(100.0, -100.0), c(100.0, 100.0)], n },
        Tri { p: [c(-100.0, -100.0), c(100.0, 100.0), c(-100.0, 100.0)], n },
    ]
}

/// A wall across x = `x` from the floor to `height`.
fn wall(x: f32, height: f32) -> Vec<Tri> {
    let n = [-1.0, 0.0, 0.0];
    vec![
        Tri { p: [[x, -50.0, 0.0], [x, 50.0, 0.0], [x, 50.0, height]], n },
        Tri { p: [[x, -50.0, 0.0], [x, 50.0, height], [x, -50.0, height]], n },
    ]
}

/// The invented map over `world`, its blocks free to grow.
fn level(t: &Temp, world: Vec<Tri>) -> (Api, App) {
    let mut app = app(t);
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(world);
    (Api::new(), app)
}

/// The invented map whose scenery is a launcher, over `world`.
fn launcher_level(t: &Temp, world: Vec<Tri>) -> (Api, App) {
    let (mut api, mut app) = level(t, Vec::new());
    let map = t.path("launcher.map");
    std::fs::write(&map, fixture::fixture_with_launcher()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(world);
    (api, app)
}

fn vec3(v: &Value) -> [f32; 3] {
    let a = v.as_array().unwrap_or_else(|| panic!("{v}"));
    [0, 1, 2].map(|i| a[i].as_f64().unwrap() as f32)
}

fn weapons(app: &App) -> usize {
    app.session.scenario().unwrap().block(BlockKind::Weapons).len()
}

fn scatter(over: Value) -> Value {
    let mut p = json!({
        "item": {"block": "weapons", "palette": 0},
        "area": {"box": {"min": [0, 0, -1], "max": [20, 20, 5]}},
        "count": 12,
        "spacing": 2,
        "seed": 3,
    });
    for (k, v) in over.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

#[test]
fn scatter_previews_then_places_every_point_as_one_undo_step() {
    let t = Temp::new("place-scatter");
    let (mut api, mut app) = level(&t, flat(1.0));
    let before = weapons(&app);

    let preview = call(&mut api, &mut app, m::PLACE_SCATTER, scatter(json!({"preview": true})));
    assert_eq!(weapons(&app), before, "a preview changes nothing");
    assert_eq!(preview["placed"], Value::Null);
    let points = preview["points"].as_array().unwrap().clone();
    assert_eq!(points.len(), 12, "{preview}");
    // Ground snap: on the invented floor at z = 1.
    for p in &points {
        assert!((vec3(&p["position"])[2] - 1.0).abs() < 1e-4, "{p}");
    }
    // Poisson spacing across the floor.
    for (i, a) in points.iter().enumerate() {
        for b in &points[i + 1..] {
            let (a, b) = (vec3(&a["position"]), vec3(&b["position"]));
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) >= 2.0);
        }
    }

    let placed = call(&mut api, &mut app, m::PLACE_SCATTER, scatter(json!({})));
    assert_eq!(placed["points"], preview["points"], "the same seed places the previewed points");
    let indices: Vec<usize> = placed["placed"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect();
    assert_eq!(indices, (before..before + 12).collect::<Vec<_>>());
    assert_eq!(weapons(&app), before + 12);
    assert_eq!(app.session.selection().len(), 12, "the new entries are selected");
    let s = app.session.scenario().unwrap();
    for (k, &i) in indices.iter().enumerate() {
        let at = s.get(BlockKind::Weapons, i, "position").unwrap().as_vec3().unwrap();
        assert_eq!(at, vec3(&points[k]["position"]));
        assert_eq!(s.get(BlockKind::Weapons, i, "palette index").unwrap().as_int(), Some(0));
        assert_eq!(s.get(BlockKind::Weapons, i, "name index").unwrap().as_int(), Some(-1));
    }
    // One undo takes all of them back.
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app), before);
}

#[test]
fn scatter_repeats_by_seed_counts_by_density_and_jitters_scale() {
    let t = Temp::new("place-scatter-seed");
    let (mut api, mut app) = level(&t, flat(0.0));
    let a = call(&mut api, &mut app, m::PLACE_SCATTER, scatter(json!({"preview": true})));
    let b = call(&mut api, &mut app, m::PLACE_SCATTER, scatter(json!({"preview": true})));
    assert_eq!(a["points"], b["points"]);
    let reroll = a["reroll"].clone();
    let c = call(&mut api, &mut app, m::PLACE_SCATTER, scatter(json!({"preview": true, "seed": reroll})));
    assert_ne!(a["points"], c["points"]);

    // 400 square units at 3 per 100.
    let d = call(
        &mut api,
        &mut app,
        m::PLACE_SCATTER,
        json!({"item": {"block": "weapons"}, "area": {"box": {"min": [0, 0, -1], "max": [20, 20, 5]}},
               "density": 3, "spacing": 0.5, "scale_jitter": 0.25, "yaw": 90, "preview": true}),
    );
    assert_eq!(d["wanted"], 12);
    let points = d["points"].as_array().unwrap();
    assert_eq!(points.len(), 12);
    for p in points {
        let scale = p["scale"].as_f64().unwrap();
        assert!((0.75..=1.25).contains(&scale), "{p}");
        assert!((p["ypr"][0].as_f64().unwrap() - 90.0).abs() < 1e-3, "{p}");
    }
}

#[test]
fn scatter_takes_a_circle_and_a_trigger_volume_and_refuses_what_it_cannot_do() {
    let t = Temp::new("place-scatter-areas");
    let (mut api, mut app) = level(&t, flat(0.0));
    let circle = call(
        &mut api,
        &mut app,
        m::PLACE_SCATTER,
        scatter(json!({"area": {"circle": {"center": [5, 5, 0], "radius": 4}}, "spacing": 0.5, "preview": true})),
    );
    for p in circle["points"].as_array().unwrap() {
        let at = vec3(&p["position"]);
        assert!((at[0] - 5.0).hypot(at[1] - 5.0) <= 4.0 + 1e-3);
    }
    // The invented map has no trigger volume.
    let r = api.call(&mut app, m::PLACE_SCATTER, scatter(json!({"area": {"volume": 0}, "preview": true})));
    assert_eq!(code_of(r), code::INVALID_PARAMS);
    for bad in [
        json!({"area": {"box": {"min": [0, 0, 0], "max": [1, 1, 1]}, "circle": {"center": [0, 0, 0], "radius": 1}}}),
        json!({"count": 3, "density": 1}),
        json!({"count": 0}),
        json!({"spacing": -1}),
        json!({"align": "sideways"}),
        json!({"scale_jitter": 2}),
        json!({"item": {"block": "weapons", "palette": 9}}),
        // Spawn points have no palette: a copy of one is needed.
        json!({"item": {"block": "starting_locations"}}),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::PLACE_SCATTER, scatter(bad.clone()))), code::INVALID_PARAMS, "{bad}");
    }
    // A copy of a spawn point scatters.
    let spawns = call(
        &mut api,
        &mut app,
        m::PLACE_SCATTER,
        scatter(json!({"item": {"block": "starting_locations", "like": 0}, "count": 3})),
    );
    assert_eq!(spawns["placed"].as_array().unwrap().len(), 3);
    // No ground in the area: nothing to place.
    let r = api.call(&mut app, m::PLACE_SCATTER, scatter(json!({"area": {"box": {"min": [0, 0, 5], "max": [9, 9, 9]}}})));
    assert_eq!(code_of(r), code::REFUSED);
}

#[test]
fn scatter_adds_one_palette_entry_for_a_tag_no_palette_lists() {
    let t = Temp::new("place-scatter-new-tag");
    let (mut api, mut app) = level(&t, Vec::new());
    open_map(&mut api, &mut app, &t, "spare.map", fixture::fixture_with_spare_weapon());
    app.dispatch(Action::SetAllowGrowth(true));
    app.session.set_world_for_tests(flat(0.0));
    let palette = |app: &App| app.session.scenario().unwrap().block(BlockKind::Weapons).palette.len();
    let (before, listed) = (weapons(&app), palette(&app));
    let item = json!({"item": {"tag": "tag:weap:objects\\test\\kit"}, "count": 3});
    let mut preview = item.clone();
    preview["preview"] = json!(true);
    call(&mut api, &mut app, m::PLACE_SCATTER, scatter(preview));
    assert_eq!((weapons(&app), palette(&app)), (before, listed), "a preview adds no entry");

    // Twice: the second finds the entry the first added.
    for k in 1..=2 {
        call(&mut api, &mut app, m::PLACE_SCATTER, scatter(item.clone()));
        assert_eq!((weapons(&app), palette(&app)), (before + 3 * k, listed + 1));
    }
    let s = app.session.scenario().unwrap();
    for i in before..before + 6 {
        assert_eq!(s.get(BlockKind::Weapons, i, "palette index").unwrap().as_int(), Some(listed as i64));
    }
    app.dispatch(Action::Undo);
    app.dispatch(Action::Undo);
    assert_eq!((weapons(&app), palette(&app)), (before, listed));
    let refused = api.call(&mut app, m::PLACE_SCATTER, scatter(json!({"item": {"tag": "tag:scnr:levels\\test\\fixture"}})));
    assert_eq!(code_of(refused), code::REFUSED);
}

#[test]
fn scattered_scenery_rows_each_have_their_own_object_id() {
    let t = Temp::new("place-scatter-ids");
    let (mut api, mut app) = level(&t, flat(0.0));
    let ids = |app: &App| -> Vec<u32> {
        let s = app.session.scenario().unwrap();
        s.blocks
            .iter()
            .filter(|b| b.def.object_type.is_some())
            .flat_map(|b| (0..b.len()).map(|i| b.entry(i).unwrap()[0x28..0x2c].try_into().unwrap()))
            .map(u32::from_le_bytes)
            .collect()
    };
    let before = ids(&app);
    let scenery = app.session.scenario().unwrap().block(BlockKind::Scenery).len();
    // Neither within one scatter nor across two.
    for _ in 0..2 {
        let item = json!({"block": "scenery", "like": 0});
        call(&mut api, &mut app, m::PLACE_SCATTER, scatter(json!({"item": item, "count": 4})));
    }
    let s = app.session.scenario().unwrap();
    assert_eq!(s.block(BlockKind::Scenery).len(), scenery + 8);
    let mut added: Vec<u32> = (scenery..scenery + 8)
        .map(|i| u32::from_le_bytes(s.block(BlockKind::Scenery).entry(i).unwrap()[0x28..0x2c].try_into().unwrap()))
        .collect();
    assert!(added.iter().all(|id| !before.contains(id)), "{added:?}");
    added.sort_unstable();
    added.dedup();
    assert_eq!(added.len(), 8, "{added:?}");
}

#[test]
fn scatter_keeps_clear_of_other_placements() {
    let t = Temp::new("place-scatter-avoid");
    let (mut api, mut app) = level(&t, flat(0.0));
    let others: Vec<[f32; 3]> = app.session.markers().iter().map(|m| m.position).collect();
    let r = call(
        &mut api,
        &mut app,
        m::PLACE_SCATTER,
        scatter(json!({"area": {"box": {"min": [-10, -10, -5], "max": [15, 15, 9]}}, "avoid": 2, "count": 30, "spacing": 0.5, "ground": false, "preview": true})),
    );
    for p in r["points"].as_array().unwrap() {
        let at = vec3(&p["position"]);
        for o in &others {
            assert!((at[0] - o[0]).hypot(at[1] - o[1]) >= 2.0, "{at:?} near {o:?}");
        }
    }
}

/// A brush of `items` drawn along the floor from (0, 0) to (30, 0).
fn stroke(over: Value) -> Value {
    let mut p = json!({
        "items": [{"block": "weapons", "palette": 0}],
        "area": {"stroke": {"points": [[0, 0, 0], [15, 0, 0], [30, 0, 0]], "radius": 4}},
        "count": 40,
        "spacing": 0.5,
        "keep_clear": 0,
        "seed": 5,
    });
    for (k, v) in over.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

fn at_of(r: &Value) -> Vec<[f32; 3]> {
    r["points"].as_array().unwrap().iter().map(|p| vec3(&p["position"])).collect()
}

#[test]
fn a_stroke_of_several_things_is_one_undo_step() {
    let t = Temp::new("place-brush-mixed");
    let (mut api, mut app) = level(&t, flat(0.0));
    let scenery = |app: &App| app.session.scenario().unwrap().block(BlockKind::Scenery).len();
    let before = (weapons(&app), scenery(&app));
    let items = json!([{"block": "weapons", "palette": 0, "weight": 3}, {"block": "scenery", "like": 0}]);
    let r = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"items": items})));
    assert_eq!(r["block"], Value::Null, "the items go in two blocks");
    let points = r["points"].as_array().unwrap();
    let placed = r["placed"].as_array().unwrap();
    assert_eq!((points.len(), placed.len()), (40, 40), "{}", r["short"]);
    let of = |i: u64| points.iter().filter(|p| p["item"] == i).count();
    assert!(of(0) > of(1) && of(1) > 0, "{} and {}", of(0), of(1));
    assert_eq!((weapons(&app), scenery(&app)), (before.0 + of(0), before.1 + of(1)));
    // Each point's entry stands where the point is.
    let s = app.session.scenario().unwrap();
    for (p, i) in points.iter().zip(placed) {
        let block = if p["block"] == "weapons" { BlockKind::Weapons } else { BlockKind::Scenery };
        let at = s.get(block, i.as_u64().unwrap() as usize, "position").unwrap().as_vec3().unwrap();
        assert_eq!(at, vec3(&p["position"]));
        assert!(at[1].abs() <= 4.0 + 1e-3 && (-4.001..=34.001).contains(&at[0]), "{at:?}");
    }
    assert_eq!(app.session.selection().len(), 40);
    app.dispatch(Action::Undo);
    assert_eq!((weapons(&app), scenery(&app)), before);
}

#[test]
fn a_brush_never_goes_through_a_wall_unless_told() {
    let t = Temp::new("place-brush-wall");
    let (mut api, mut app) = level(&t, [flat(0.0), wall(2.0, 3.0)].concat());
    let area = json!({"stroke": {"points": [[0, 0, 0]], "radius": 6}});
    let r = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"area": area, "count": 20, "preview": true})));
    assert!(!at_of(&r).is_empty() && at_of(&r).iter().all(|p| p[0] < 2.0), "{r}");
    assert!(r["walled"].as_u64().unwrap() > 0, "{r}");
    let r = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"area": area, "walls": false, "preview": true})));
    assert!(at_of(&r).iter().any(|p| p[0] > 2.0), "{r}");
}

#[test]
fn a_brush_keeps_off_spawns_and_paths() {
    let t = Temp::new("place-brush-keep");
    let (mut api, mut app) = level(&t, flat(0.0));
    app.dispatch(Action::MovePlacement {
        block: BlockKind::StartingLocations,
        index: 0,
        position: [5.0, 0.0, 0.0],
        ypr: None,
    });
    let path = json!({"through": [[20, -10, 0], [20, 10, 0]], "pieces": [{"block": "weapons", "palette": 0}]});
    call(&mut api, &mut app, m::PATH_ADD, path);
    let near = |r: &Value| at_of(r).iter().filter(|p| (p[0] - 5.0).hypot(p[1]) < 2.0 || (p[0] - 20.0).abs() < 1.9).count();
    let anywhere = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"preview": true})));
    assert!(near(&anywhere) > 0, "{anywhere}");
    let clear = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"keep_clear": 2, "preview": true})));
    assert_eq!(near(&clear), 0, "{clear}");
    assert!(!at_of(&clear).is_empty() && clear["kept"].as_u64().unwrap() > 0, "{clear}");
}

#[test]
fn a_brush_keeps_out_of_placed_water() {
    let t = Temp::new("place-brush-water");
    let (mut api, mut app) = level(&t, flat(0.0));
    call(&mut api, &mut app, m::WATER_ADD, json!({"rect": [0, -10, 15, 10], "height": 1.5}));
    let wet = |r: &Value| at_of(r).iter().filter(|p| (0.0..=15.0).contains(&p[0])).count();
    let dry = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"preview": true})));
    assert_eq!(wet(&dry), 0, "{dry}");
    assert!(!at_of(&dry).is_empty() && dry["wet"].as_u64().unwrap() > 0, "{dry}");
    let any = call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"water": false, "preview": true})));
    assert!(wet(&any) > 0, "{any}");
}

#[test]
fn a_brush_with_a_wrong_part_names_it() {
    let t = Temp::new("place-brush-wrong");
    let (mut api, mut app) = level(&t, flat(0.0));
    let weapon = json!({"block": "weapons", "palette": 0});
    for (bad, says) in [
        (json!({"item": weapon}), "not both"),
        (json!({"items": []}), "items"),
        (json!({"items": [{"block": "weapons", "weight": 0}]}), "weight"),
        (json!({"items": [{"block": "weapons", "weight": -1}]}), "weight"),
        (json!({"items": [{"block": "weapons", "radius": -1}]}), "radius"),
        (json!({"items": [{"block": "weapons"}, {"block": "weapons", "palette": 9}]}), "palette"),
        (json!({"slope": [30, 10]}), "slope"),
        (json!({"height": 4}), "height"),
        (json!({"walls": "yes"}), "walls"),
        (json!({"keep_clear": -1}), "keep_clear"),
        (json!({"area": {"stroke": {"points": [], "radius": 2}}}), "stroke.points"),
        (json!({"area": {"stroke": {"points": [[0, 0, 0]]}}}), "stroke.radius"),
    ] {
        let e = api.call(&mut app, m::PLACE_SCATTER, stroke(bad.clone())).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {}", e.message);
        assert!(e.message.contains(says), "{bad}: {}", e.message);
    }
}

#[test]
fn a_brush_leaves_the_scatter_section_as_it_was() {
    let t = Temp::new("place-brush-section");
    let (mut api, mut app) = level(&t, flat(0.0));
    call(&mut api, &mut app, m::PLACE_SCATTER, scatter(json!({"preview": true})));
    let shown = app.place_tools.scatter.region.clone();
    assert!(shown.is_some());
    call(&mut api, &mut app, m::PLACE_SCATTER, stroke(json!({"preview": true})));
    assert_eq!(app.place_tools.scatter.region, shown, "the section has one thing and no limits: it cannot show a brush");
}

#[test]
fn a_launcher_preview_solves_the_arc_and_finds_a_wall() {
    let t = Temp::new("place-launcher-preview");
    let (mut api, mut app) = level(&t, flat(0.0));
    // Weapon 0 of the invented map, rested on the floor.
    app.dispatch(Action::MovePlacement { block: BlockKind::Weapons, index: 0, position: [0.0, 0.0, 0.0], ypr: None });
    let rotation = |app: &App| app.session.scenario().unwrap().get(BlockKind::Weapons, 0, "rotation").unwrap().as_vec3();
    let turned = rotation(&app);
    let p = json!({"block": "weapons", "index": 0, "target": [12, 0, 0], "apex": 1.5, "preview": true});
    let r = call(&mut api, &mut app, m::PLACE_LAUNCHER, p.clone());
    assert_eq!(r["clear"], true, "{r}");
    assert_eq!(r["written"], Value::Null);
    assert!((r["apex"].as_f64().unwrap() - 1.5).abs() < 1e-4);
    // The path's stepped arc comes down on the target.
    let path: Vec<[f32; 3]> = r["path"].as_array().unwrap().iter().map(vec3).collect();
    let seg = path.windows(2).find(|s| s[1][2] < s[0][2] && s[0][2] >= 0.0 && s[1][2] <= 0.0).expect("it comes down");
    let k = seg[0][2] / (seg[0][2] - seg[1][2]);
    let x = seg[0][0] + (seg[1][0] - seg[0][0]) * k;
    assert!((x - 12.0).abs() < 0.02, "landed at {x}");
    // Nothing was written.
    assert_eq!(rotation(&app), turned);

    app.session.set_world_for_tests([flat(0.0), wall(6.0, 3.0)].concat());
    let r = call(&mut api, &mut app, m::PLACE_LAUNCHER, p);
    assert_eq!(r["clear"], false);
    assert!((vec3(&r["blocked_at"])[0] - 6.0).abs() < 1e-3, "{r}");
    // A flight past ten seconds is refused.
    let far = json!({"block": "weapons", "index": 0, "target": [12, 0, 0], "apex": 400, "preview": true});
    assert_eq!(code_of(api.call(&mut app, m::PLACE_LAUNCHER, far)), code::REFUSED);
    let missing = json!({"block": "weapons", "index": 9, "target": [12, 0, 0]});
    assert_eq!(code_of(api.call(&mut app, m::PLACE_LAUNCHER, missing)), code::INVALID_PARAMS);
}

#[test]
fn a_launcher_is_turned_along_the_launch_and_its_phantom_takes_the_speed() {
    let t = Temp::new("place-launcher-write");
    let (mut api, mut app) = launcher_level(&t, flat(5.0));
    let target = [15.0, 9.0, 5.0];
    let r = call(&mut api, &mut app, m::PLACE_LAUNCHER, json!({"index": 0, "target": target, "apex": 2}));
    assert_eq!(r["phantom_type"], 0, "{r}");
    assert_eq!(r["phmo"], "phmo:objects\\test\\crate_phmo");
    assert!((r["phantom"]["direction_max_velocity"].as_f64().unwrap() - f64::from(fixture::LAUNCHER_SPEED)).abs() < 1e-6);
    assert_eq!(r["written"], json!({"rotation": true, "speed": true}), "{r}");
    assert_eq!(r["shared"], 0);

    // The launcher's up points along the launch.
    let ypr = app.session.scenario().unwrap().get(BlockKind::Scenery, 0, "rotation").unwrap().as_vec3().unwrap();
    let up = geometry::rotation(ypr)[2];
    let dir = vec3(&r["direction"]);
    assert!((0..3).all(|k| (up[k] - dir[k]).abs() < 1e-4), "{up:?} {dir:?}");
    // The phantom's speed is the launch's.
    let speed = r["speed"].as_f64().unwrap() as f32;
    let info = app.launcher_info(BlockKind::Scenery, 0).unwrap();
    let written = info.phantom().unwrap().direction_max_velocity.unwrap();
    assert!((written - speed).abs() < 1e-5, "{written} {speed}");
    // The solve under the game's gravity lands on the target.
    let l = launch::solve(vec3(&r["from"]), target, Some(2.0), launch::GRAVITY).unwrap();
    assert!((l.speed - speed).abs() < 1e-5);

    // A launcher that cannot push: the weapon turns, and says why the speed was not written.
    let r = call(&mut api, &mut app, m::PLACE_LAUNCHER, json!({"block": "weapons", "index": 0, "target": target}));
    assert_eq!(r["written"], json!({"rotation": true, "speed": false}));
    assert!(r["why"].as_str().unwrap().contains("physics model"), "{r}");
}

/// The pointer at `at` on the level with the button as `press` says.
fn point(app: &mut App, at: Option<[f32; 3]>, press: Press, down: bool) -> bool {
    let took = place_tools::brush_input(&mut app.desk_mut(), at, press, true, down);
    app.brush_laid();
    took
}

const PRESSED: Press = Press { pressed: true, released: false, extend: false, cancel: false, double: false };
const HELD: Press = Press { pressed: false, ..PRESSED };
const LET_GO: Press = Press { released: true, ..HELD };
const LINE: [[f32; 3]; 5] = [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [6.0, 1.0, 0.0], [9.0, 0.0, 0.0], [12.0, 0.0, 0.0]];

#[test]
fn a_drag_paints_a_stroke_as_one_undo_step() {
    let t = Temp::new("place-brush-drag");
    let (mut api, mut app) = level(&t, flat(0.0));
    let before = weapons(&app);
    let items = json!([{"block": "weapons", "palette": 0, "radius": 0.2}]);
    let r = call(&mut api, &mut app, m::PLACE_BRUSH, json!({"items": items, "radius": 3, "density": 40}));
    assert_eq!((&r["on"], &r["problem"], &r["lays"][0]["block"]), (&json!(true), &Value::Null, &json!("weapons")));
    let seed = app.place_tools.scatter.spec.seed;

    // Resting, it shows what the first touch lays and takes no click.
    assert!(!point(&mut app, Some(LINE[0]), HELD, false));
    app.desk_mut().brush_rest();
    let rest = app.place_tools.scatter.brush.shown().expect("a preview").laid().points.clone();
    assert!(!rest.is_empty());
    assert_eq!(weapons(&app), before);

    assert!(point(&mut app, Some(LINE[0]), PRESSED, true));
    assert_eq!(app.place_tools.scatter.brush.shown().expect("a stroke").laid().points, rest);
    for at in &LINE[1..] {
        assert!(point(&mut app, Some(*at), HELD, true));
    }
    let shown = app.place_tools.scatter.brush.shown().expect("a stroke").laid().points.clone();
    assert!(shown.starts_with(&rest) && shown.len() > rest.len());
    assert_eq!(weapons(&app), before, "nothing is placed until the button is up");
    assert!(point(&mut app, LINE.last().copied(), LET_GO, false));

    // What was shown is what is placed.
    assert_eq!(weapons(&app), before + shown.len());
    let s = app.session.scenario().unwrap();
    for (i, p) in shown.iter().enumerate() {
        assert_eq!(s.get(BlockKind::Weapons, before + i, "position").unwrap().as_vec3(), Some(p.at));
    }
    assert!(app.session.selection().is_empty(), "no gizmo in the next stroke's way");
    assert_ne!(app.place_tools.scatter.spec.seed, seed);
    app.dispatch(Action::Undo);
    assert_eq!(weapons(&app), before);
}

#[test]
fn a_stroke_of_decals_goes_up_a_wall_and_faces_into_it() {
    let t = Temp::new("place-brush-decals");
    let (mut api, mut app) = level(&t, [flat(0.0), wall(5.0, 30.0)].concat());
    app.session.add_entry(BlockKind::Decals, None).unwrap();
    let decals = |app: &App| app.session.scenario().unwrap().block(BlockKind::Decals).len();
    let item = json!({"block": "decals", "like": decals(&app) - 1});
    let r = call(&mut api, &mut app, m::PLACE_BRUSH, json!({"item": item, "radius": 2, "density": 60}));
    assert_eq!(r["problem"], Value::Null, "{r}");
    let before = decals(&app);
    app.place_tools.scatter.brush.eye = Some([0.0, 0.0, 6.0]);
    assert!(point(&mut app, Some([5.0, 0.0, 4.0]), PRESSED, true));
    assert!(point(&mut app, Some([5.0, 0.0, 9.0]), HELD, true));
    assert!(point(&mut app, Some([5.0, 0.0, 9.0]), LET_GO, false));
    assert!(decals(&app) > before + 4, "{}", decals(&app));
    let s = app.session.scenario().unwrap();
    let mut highest = 0.0f32;
    for i in before..decals(&app) {
        let get = |field| s.get(BlockKind::Decals, i, field).unwrap();
        let at = get("position").as_vec3().unwrap();
        assert!((at[0] - 5.0).abs() < 1e-3, "{at:?}");
        assert_eq!((get("yaw").as_int(), get("pitch").as_int()), (Some(0), Some(0)), "along +x, into the wall");
        highest = highest.max(at[2]);
    }
    assert!(highest > 6.0, "{highest}");
}

#[test]
fn escape_drops_a_stroke_and_a_wall_stops_one() {
    let t = Temp::new("place-brush-escape");
    let (mut api, mut app) = level(&t, [flat(0.0), wall(5.0, 3.0)].concat());
    let before = weapons(&app);
    call(&mut api, &mut app, m::PLACE_BRUSH, json!({"item": {"block": "weapons"}, "radius": 4, "density": 40}));
    assert!(point(&mut app, Some(LINE[0]), PRESSED, true));
    assert!(point(&mut app, Some(LINE[1]), HELD, true));
    assert!(point(&mut app, Some(LINE[1]), Press { cancel: true, ..HELD }, true));
    assert!(!app.place_tools.scatter.brush.painting());
    assert_eq!(weapons(&app), before);

    assert!(point(&mut app, Some(LINE[0]), PRESSED, true));
    assert!(point(&mut app, Some(LINE[1]), LET_GO, false));
    let s = app.session.scenario().unwrap();
    let xs: Vec<f32> = (before..weapons(&app))
        .map(|i| s.get(BlockKind::Weapons, i, "position").unwrap().as_vec3().unwrap()[0])
        .collect();
    assert!(!xs.is_empty() && xs.iter().all(|x| *x < 5.0), "{xs:?}");
}

#[test]
fn a_brush_put_away_leaves_the_pointer_alone() {
    let t = Temp::new("place-brush-away");
    let (mut api, mut app) = level(&t, flat(0.0));
    call(&mut api, &mut app, m::PLACE_BRUSH, json!({"slope": [0, 30], "height": [-1, 4]}));
    let r = call(&mut api, &mut app, m::PLACE_BRUSH, json!({"slope": null, "on": false}));
    assert_eq!((&r["on"], &r["slope"], &r["height"]), (&json!(false), &Value::Null, &json!([-1.0, 4.0])));
    assert!(!app.place_tools.scatter.brushing());
    for bad in [json!({"radius": 0}), json!({"density": -1}), json!({"height": [4, 1]}), json!({"items": []})] {
        assert_eq!(code_of(api.call(&mut app, m::PLACE_BRUSH, bad)), code::INVALID_PARAMS);
    }
}

/// The invented map with a decorator set, its edits kept in a package.
fn meadow(t: &Temp) -> (Api, App) {
    let (mut api, mut app) = level(t, Vec::new());
    app.edits_to_target();
    let map = t.path("meadow.map");
    std::fs::write(&map, fixture::fixture_with_spare(*b"DECR")).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    app.session.set_world_for_tests(flat(0.0));
    (api, app)
}

const REEDS: &str = "tag:DECR:objects\\test\\kit";

#[test]
fn plants_are_scattered_counted_and_taken_off_an_area() {
    let t = Temp::new("place-plants");
    let (mut api, mut app) = meadow(&t);
    let area = json!({"circle": {"center": [0, 0, 0], "radius": 20}});
    let ask = json!({"items": [{"tag": REEDS, "size": [0.5, 1.5]}], "area": area, "count": 900, "spacing": 0.3, "keep_clear": 0});
    let mut dry = ask.clone();
    dry["preview"] = json!(true);
    let v = call(&mut api, &mut app, m::PLACE_SCATTER, dry);
    assert_eq!((&v["block"], &v["plants"], &v["wanted"]), (&json!("plants"), &json!(900), &json!(900)), "{}", v["short"]);
    assert_eq!(call(&mut api, &mut app, m::PLACE_PLANTS, json!({}))["count"], 0);
    let v = call(&mut api, &mut app, m::PLACE_SCATTER, ask);
    assert_eq!(v["placed"], json!([]), "they are entries of no block");

    let v = call(&mut api, &mut app, m::PLACE_PLANTS, json!({}));
    assert_eq!(v["sets"], json!([{"tag": &REEDS[4..], "count": 900, "drawn": false}]));
    app.place_tools.plants_drawn.insert(REEDS[4..].to_owned());
    assert_eq!(call(&mut api, &mut app, m::PLACE_PLANTS, json!({}))["sets"][0]["drawn"], true);
    assert_eq!((&v["package"], &v["refusal"]), (&Value::Null, &Value::Null), "nothing is saved yet");
    let v = call(&mut api, &mut app, m::PLACE_UNPLANT, json!({"area": {"box": {"min": [0, -30, -1], "max": [30, 30, 1]}}, "tag": REEDS}));
    let (taken, left) = (v["taken"].as_u64().unwrap(), v["left"].as_u64().unwrap());
    assert!(taken > 0 && left > 0 && taken + left == 900, "{v}");

    for bad in [json!({"tag": REEDS, "block": "scenery"}), json!({"tag": "tag:DECR:no\\such"})] {
        let e = api.call(&mut app, m::PLACE_SCATTER, scatter(json!({"item": bad}))).unwrap_err();
        assert_eq!(e.code, code::REFUSED, "{e}");
    }
    assert_eq!(code_of(api.call(&mut app, m::PLACE_UNPLANT, json!({}))), code::INVALID_PARAMS);
}

#[test]
fn a_drag_paints_plants_and_the_eraser_takes_them_off() {
    let t = Temp::new("place-plants-drag");
    let (mut api, mut app) = meadow(&t);
    let count = |app: &App| app.session.plants().unwrap().count();
    let r = call(&mut api, &mut app, m::PLACE_BRUSH, json!({"items": [{"tag": REEDS}], "radius": 3, "density": 100}));
    assert_eq!((&r["problem"], &r["lays"][0]["block"]), (&Value::Null, &json!("plants")));
    assert!(point(&mut app, Some(LINE[0]), PRESSED, true));
    for at in &LINE[1..] {
        point(&mut app, Some(*at), HELD, true);
    }
    let shown = app.place_tools.scatter.brush.shown().unwrap().laid().points.len();
    let hand = app.desk().plants_in_hand();
    let (set, rows) = hand.first_key_value().unwrap();
    assert_eq!((hand.len(), rows.len(), app.desk().points_marked().len()), (1, shown, shown));
    app.place_tools.plants_drawn.insert(set.clone());
    assert!(app.desk().points_marked().is_empty(), "the picture draws them");
    assert_eq!(count(&app), 0);
    point(&mut app, LINE.last().copied(), LET_GO, false);
    assert!(app.desk().plants_in_hand().is_empty());
    assert_eq!(count(&app), shown);

    let rub = |app: &mut App, at, press, down| place_tools::rub_input(&mut app.desk_mut(), at, press, true, down);
    app.place_tools.scatter.brush.erase = true;
    app.place_tools.scatter.brush.radius = 5.0;
    // Escape leaves them.
    assert!(rub(&mut app, Some(LINE[0]), PRESSED, true));
    assert!(rub(&mut app, Some(LINE[0]), Press { cancel: true, ..HELD }, true));
    assert_eq!(count(&app), shown);
    assert!(rub(&mut app, Some(LINE[0]), PRESSED, true));
    let marked = app.desk().plants_marked();
    assert!(!marked.is_empty() && marked.iter().all(|(_, goes)| *goes), "of what is drawn, only what goes");
    assert_eq!(count(&app), shown, "nothing goes until the button is up");
    assert!(rub(&mut app, Some(LINE[4]), LET_GO, false));
    assert_eq!(count(&app), 0);
    app.dispatch(Action::Undo);
    assert_eq!(count(&app), shown);
}
