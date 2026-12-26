//! `view.pick` (docs/apps/studio/light-lens.md, "Sky, clouds and sun in
//! the viewport") over the invented level of `bench_tests`: open sky is the
//! sky low down and the clouds high up while the map has a cloud layer;
//! the sun's handle stands where `app::sky_pick` projects it; a select
//! goes to the inspector's Sky panels and clears the placement selection,
//! and selecting a placement lets go of it.

use super::bench_tests::ready;
use super::*;
use crate::app::environment as env;
use crate::app::level_tab::LevelTab;
use crate::app::sky_pick;
use crate::viewport::StageAction;
use scenario_edit::geometry::Tri;

const SIZE: [f32; 2] = [960.0, 540.0];

/// A ground plane at z 0 and the camera high over it looking along
/// `forward`.
fn look(app: &mut App, forward: [f32; 3]) {
    let len = (forward[0] * forward[0] + forward[1] * forward[1] + forward[2] * forward[2]).sqrt();
    let f = forward.map(|c| c / len);
    let cam = app.session.camera_mut();
    cam.exact = None;
    cam.ortho = None;
    cam.target = [0.0, 0.0, 200.0];
    cam.distance = 5.0;
    cam.yaw = (-f[1]).atan2(-f[0]);
    cam.pitch = (-f[2]).asin();
}

fn ground(app: &mut App) {
    let at = |x: f32, y: f32| [x, y, 0.0];
    let n = [0.0, 0.0, 1.0];
    app.session.set_world_for_tests(vec![
        Tri { p: [at(-1e4, -1e4), at(1e4, -1e4), at(1e4, 1e4)], n },
        Tri { p: [at(-1e4, -1e4), at(1e4, 1e4), at(-1e4, 1e4)], n },
    ]);
}

/// The sky's sun as the tag document would give it, or none.
fn tag_sun(app: &mut App, sun: Option<[f32; 3]>) {
    // The tag document loads before the key is read, as a call would load it.
    app.sync_tags();
    app.pairing.environment.tag_sun = Some(((app.tags.rev(), app.session.world_rev()), sun.map(|d| (d, [1.0; 3]))));
}

fn up(deg: f32) -> [f32; 3] {
    let r = deg.to_radians();
    [r.cos(), 0.0, r.sin()]
}

fn pick(api: &mut Api, app: &mut App, uv: [f32; 2], select: bool) -> Value {
    call(api, app, m::VIEW_PICK, json!({"uv": uv, "size": [SIZE[0] as u32, SIZE[1] as u32], "select": select}))
}

#[test]
fn open_sky_is_the_sky_low_and_the_clouds_high_while_the_map_has_a_layer() {
    let t = Temp::new("view-pick-sky");
    let (mut app, mut api) = ready(&t);
    env::ensure(&mut app).unwrap();
    ground(&mut app);
    tag_sun(&mut app, None);

    look(&mut app, up(30.0));
    let v = pick(&mut api, &mut app, [0.5, 0.5], false);
    assert_eq!((v["kind"].clone(), v["has_clouds"].clone()), (json!("sky"), json!(false)), "no cloud layer: {v}");

    app.pairing.environment.draft.clouds.insert(crate::app::clouds::COVERAGE.to_owned(), 0.5);
    let v = pick(&mut api, &mut app, [0.5, 0.5], false);
    assert_eq!(v["kind"], "clouds", "30 degrees up: {v}");
    assert!((v["elevation"].as_f64().unwrap() - 30.0).abs() < 0.5, "{v}");
    assert_eq!(v["picked"], Value::Null, "a read picks nothing");

    look(&mut app, up(5.0));
    assert_eq!(pick(&mut api, &mut app, [0.5, 0.5], false)["kind"], "sky", "5 degrees up");

    look(&mut app, up(-30.0));
    let v = pick(&mut api, &mut app, [0.5, 0.5], false);
    assert!(!matches!(v["kind"].as_str(), Some("sky" | "clouds")), "the ground is not sky: {v}");

    for bad in [json!({"uv": [1.5, 0.5]}), json!({"uv": [0.5]}), json!({})] {
        assert_eq!(code_of(api.call(&mut app, m::VIEW_PICK, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

#[test]
fn a_select_on_the_sky_picks_it_and_clears_the_selection_and_a_placement_lets_go() {
    let t = Temp::new("view-pick-select");
    let (mut app, mut api) = ready(&t);
    env::ensure(&mut app).unwrap();
    ground(&mut app);
    tag_sun(&mut app, None);
    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    assert!(app.session.selected().is_some());

    look(&mut app, up(20.0));
    let v = pick(&mut api, &mut app, [0.5, 0.5], true);
    assert_eq!((v["kind"].clone(), v["picked"].clone()), (json!("sky"), json!("sky")), "{v}");
    assert_eq!(app.session.selected(), None, "the selection is cleared as by a click on empty space");

    app.dispatch(Action::Select(Some((BlockKind::Weapons, 0))));
    assert_eq!(app.pairing.environment.picked, None, "selecting a placement lets go of the sky");
}

#[test]
fn the_sun_handle_picks_the_sun_where_the_shared_projection_puts_it() {
    let t = Temp::new("view-pick-sun");
    let (mut app, mut api) = ready(&t);
    env::ensure(&mut app).unwrap();
    ground(&mut app);
    let sun = env::dir_of([40.0, 25.0]);
    tag_sun(&mut app, Some(sun));
    look(&mut app, sun);

    let lights = sky_pick::lights(&mut app, timeline::host_clock::Instant::now()).expect("a sky sun");
    let camera = *app.session.camera();
    let h = sky_pick::handles(&camera, SIZE[0] / SIZE[1], &lights, crate::viewport::daylight::foot(SIZE[1]));
    let at = h.sun.expect("the sun stands in the picture");
    assert!((at[0] - 0.5).abs() < 0.01 && (at[1] - 0.5).abs() < 0.01, "looking at it: {at:?}");

    // Outside the lighting tools neither the bar nor the handle is there.
    assert_eq!(app.level_tab(), Some(LevelTab::Outliner));
    assert_eq!(pick(&mut api, &mut app, at, false)["kind"], "sky", "no handle on the clean picture");
    assert_ne!(pick(&mut api, &mut app, [0.5, 0.99], false)["kind"], "bar", "and no bar");
    assert!(app.choose_level_tab(LevelTab::Lighting));

    let v = pick(&mut api, &mut app, at, false);
    assert_eq!(v["kind"], "sun", "{v}");
    let off = [at[0] + 40.0 / SIZE[0], at[1]];
    assert_ne!(pick(&mut api, &mut app, off, false)["kind"], "sun", "40 points off is past the reach");

    let v = pick(&mut api, &mut app, at, true);
    assert_eq!(v["picked"], "sun");
    assert_eq!(app.pairing.environment.picked, Some(env::SkyPick::Sun));

    // A scripted map's sun takes no click: the sky behind it does.
    app.pairing.environment.draft.kind = env::CycleKind::Scripted;
    assert_eq!(pick(&mut api, &mut app, at, false)["kind"], "sky");

    // The time bar along the foot takes a click there.
    assert_eq!(pick(&mut api, &mut app, [0.5, 0.99], false)["kind"], "bar");
}

/// A ray from `from` through the glyph of marker `m` (at its lift).
fn through(app: &App, m: usize, from: [f32; 3]) -> scenario_edit::geometry::Ray {
    let p = app.session.markers()[m].position;
    let to = [p[0], p[1], p[2] + 0.3];
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    scenario_edit::geometry::Ray { origin: from, dir: d.map(|c| c / l) }
}

/// A wall (two triangles) across the ray `ray` at `t` along it.
fn wall_at(app: &mut App, ray: &scenario_edit::geometry::Ray, t: f32) {
    let c = [0, 1, 2].map(|i| ray.origin[i] + ray.dir[i] * t);
    let n = ray.dir.map(|x| -x);
    let (u, v) = ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
    let at = |a: f32, b: f32| [0, 1, 2].map(|i| c[i] + u[i] * a * 200.0 + v[i] * b * 200.0);
    app.session.set_world_for_tests(vec![
        Tri { p: [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0)], n },
        Tri { p: [at(-1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)], n },
    ]);
}

#[test]
fn a_wall_in_front_of_a_placement_is_picked_not_the_placement_and_xray_and_cycling_pick_through() {
    let t = Temp::new("view-pick-occlusion");
    let (mut app, _api) = ready(&t);
    let m = 0;
    let want = StageAction::Select(Some((app.session.markers()[m].block, app.session.markers()[m].index)));
    let p = app.session.markers()[m].position;
    let ray = through(&app, m, [p[0], p[1], p[2] + 30.0]);
    let empty = std::collections::BTreeSet::new();
    let at = |app: &App, skip| crate::viewport::pick_action_at(&app.session, &ray, &app.layers, &empty, None, skip);

    app.session.set_world_for_tests(Vec::new());
    assert_eq!(at(&app, 0), want, "nothing in front: the placement");

    wall_at(&mut app, &ray, 10.0);
    assert_eq!(at(&app, 0), StageAction::Select(None), "a wall in front hides it: the click lands on the wall");
    assert!(app.session.surface_hit_visible(&ray, &app.layers).is_some());
    assert_eq!(crate::viewport::pick_action(&app.session, &ray, false, &app.layers, &empty, None), Some(StageAction::Select(None)));

    app.layers.xray = true;
    assert_eq!(at(&app, 0), want, "X-ray picks through");
    app.layers.xray = false;

    // A wall behind the placement does not hide it.
    wall_at(&mut app, &ray, 40.0);
    assert_eq!(at(&app, 0), want);
}

#[test]
fn alt_click_cycles_to_the_next_thing_behind_and_wraps() {
    let t = Temp::new("view-pick-cycle");
    let (mut app, _api) = ready(&t);
    app.session.set_world_for_tests(Vec::new());
    let ms = app.session.markers().to_vec();
    assert!(ms.len() >= 2, "the example level has placements");
    // Along the line through two placements: the nearer first, then the other.
    let (a, b) = (&ms[0], &ms[1]);
    let d = [a.position[0] - b.position[0], a.position[1] - b.position[1], a.position[2] - b.position[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let from = [0, 1, 2].map(|i| a.position[i] + d[i] / l * 20.0 + if i == 2 { 0.3 } else { 0.0 });
    let ray = scenario_edit::geometry::Ray { origin: from, dir: [0, 1, 2].map(|i| -d[i] / l) };
    let empty = std::collections::BTreeSet::new();
    let stack = crate::viewport::pick_stack(&app.session, &ray, &app.layers, &empty, None);
    assert!(stack.len() >= 2, "{stack:?}");
    let at = |skip| crate::viewport::pick_action_at(&app.session, &ray, &app.layers, &empty, None, skip);
    assert_eq!(at(0), stack[0]);
    assert_eq!(at(1), stack[1], "Alt-click: the next behind");
    assert_eq!(at(stack.len()), stack[0], "and round again");
}

#[test]
fn a_click_on_open_sky_leaves_the_clouds_editor_and_the_open_tool_alone() {
    let t = Temp::new("view-pick-sky-quiet");
    let (mut app, mut api) = ready(&t);
    env::ensure(&mut app).unwrap();
    ground(&mut app);
    tag_sun(&mut app, None);
    app.pairing.environment.draft.clouds.insert(crate::app::clouds::COVERAGE.to_owned(), 0.5);
    look(&mut app, up(40.0));
    assert!(!app.pairing.environment.clouds_editor);
    let v = pick(&mut api, &mut app, [0.5, 0.5], true);
    assert_eq!(v["kind"], "clouds");
    assert_eq!(app.pairing.environment.picked, Some(env::SkyPick::Clouds), "it picks the clouds quietly");
    assert!(!app.pairing.environment.clouds_editor, "but does not open their editor");
}
