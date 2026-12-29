//! The cutscenes read over the scenario crate's invented map: an invented
//! script, invented camera points and an invented game, no game data.
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::{Arc, Mutex};

#[cfg(unix)]
use agent::Access;
#[cfg(unix)]
use agent_proto::sim::SessionKind;
use hs::cinematic::level::{self, CameraPoint, Flag, Title};
use hs::fixture::{Builtin, Exe, Tables};
use editor_core::Status;
use scenario_edit::{fixture, geometry};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::*;
use crate::api::Api;
use crate::app::map_cards_tests::Temp;
use crate::app::{Action, App};
// A Unix-socket game: the tests that pair with it are Unix only.
#[cfg(unix)]
use crate::play::testing::fake;

/// Where the invented blocks sit in the scenario payload.
const POINTS_AT: usize = 0xe00;
const FLAGS_AT: usize = 0xe80;
const TITLES_AT: usize = 0xec0;

const CAM_B: ([f32; 3], [f32; 3]) = ([10.0, 0.0, 4.0], [1.0, -0.5, 0.0]);

fn points() -> Vec<CameraPoint> {
    vec![
        CameraPoint {
            name: "cam_a".into(),
            position: [0.0; 3],
            orientation: [0.0; 3],
        },
        CameraPoint {
            name: "cam_b".into(),
            position: CAM_B.0,
            orientation: CAM_B.1,
        },
    ]
}

/// The invented executable: one builtin a name, 6 takes its own
/// arguments.
fn exe() -> Exe {
    let b = |returns, parameters: &[u16]| Builtin {
        returns,
        parameters: parameters.to_vec(),
        ..Builtin::default()
    };
    let mut types: Vec<String> = (0..62).map(|i| format!("invented_{i}")).collect();
    for (i, n) in [
        (4, "void"),
        (5, "boolean"),
        (7, "short"),
        (21, "cutscene_camera_point"),
        (22, "cutscene_flag"),
        (23, "cutscene_title"),
    ] {
        types[i] = n.to_owned();
    }
    Exe {
        types,
        builtins: vec![
            b(4, &[]),
            b(4, &[21, 7]),
            b(4, &[7]),
            b(4, &[]),
            b(4, &[22]),
            b(4, &[23]),
            Builtin {
                returns: 4,
                flags: 2,
                ..Builtin::default()
            },
        ],
        ..Exe::default()
    }
}

/// `helper` (static) places something at `flag_one` and is no cutscene.
/// `intro` (static) starts a cinematic, cuts to `cam_a`, half a second
/// on travels to `cam_b` over 60 ticks with `title_one` up, and stops
/// three seconds after that.
fn tables() -> Tables {
    let mut t = Tables::new();
    let flag = t.literal(22, "flag_one", 0);
    let root = t.call(4, "invented_place", 4, &[flag]);
    t.script("helper", 3, 4, root);
    let start = t.call(0, "cinematic_start", 4, &[]);
    let cam = t.literal(21, "cam_a", 0);
    let zero = t.value(7, 0);
    let cut = t.call(1, "camera_set", 4, &[cam, zero]);
    let thirty = t.value(7, 30);
    let first = t.call(2, "sleep", 4, &[thirty]);
    let cam = t.literal(21, "cam_b", 1);
    let sixty = t.value(7, 60);
    let travel = t.call(1, "camera_set", 4, &[cam, sixty]);
    let flag = t.literal(22, "flag_one", 0);
    let place = t.call(4, "invented_place", 4, &[flag]);
    let title = t.literal(23, "title_one", 0);
    let titled = t.call(5, "cinematic_set_title", 4, &[title]);
    let ninety = t.value(7, 90);
    let second = t.call(2, "sleep", 4, &[ninety]);
    let helper = t.script_call(0, "helper", 4, &[]);
    let stop = t.call(3, "cinematic_stop", 4, &[]);
    let root = t.call(
        6,
        "begin",
        4,
        &[
            start, cut, first, travel, place, titled, second, helper, stop,
        ],
    );
    t.script("intro", 3, 4, root);
    t
}

/// The invented map with the cutscene, two camera points, a flag and a
/// title, at `dir/example.map`, with the invented `default.xbe` beside it
/// when `executable`.
pub(crate) fn cutscene_source(dir: &Path, executable: bool) -> PathBuf {
    let mut b = fixture::fixture_at_end();
    let base = fixture::META + fixture::SCNR as u32;
    let payload = &mut b[fixture::sfile(0)..fixture::sfile(fixture::SCNR_SIZE)];
    tables().write(payload, base, 0xa00);
    let mut block = |field: (usize, usize), at: usize, elements: Vec<Vec<u8>>| {
        payload[field.0..field.0 + 4].copy_from_slice(&(elements.len() as u32).to_le_bytes());
        payload[field.0 + 4..field.0 + 8].copy_from_slice(&(base + at as u32).to_le_bytes());
        for (i, e) in elements.iter().enumerate() {
            assert_eq!(e.len(), field.1);
            payload[at + i * field.1..at + (i + 1) * field.1].copy_from_slice(e);
        }
    };
    block(
        level::CAMERA_POINTS,
        POINTS_AT,
        points().iter().map(level::camera_point_element).collect(),
    );
    let flag = Flag {
        name: "flag_one".into(),
        position: [7.0, 8.0, 9.0],
        facing: [1.0, 0.0],
    };
    block(level::FLAGS, FLAGS_AT, vec![level::flag_element(&flag)]);
    let title = Title {
        name_id: 5,
        seconds: [0.5, 2.0, 0.5],
    };
    block(level::TITLES, TITLES_AT, vec![level::title_element(&title)]);
    let map = dir.join("example.map");
    std::fs::write(&map, b).unwrap();
    if executable {
        std::fs::write(dir.join("default.xbe"), exe().xbe()).unwrap();
    }
    map
}

/// The same with its first camera point called `opens`, which no cutscene
/// goes to: it is the level's own.
pub(crate) fn own_camera_source(dir: &Path) -> PathBuf {
    let map = cutscene_source(dir, true);
    let mut b = std::fs::read(&map).unwrap();
    let name = fixture::sfile(POINTS_AT) + 4;
    assert_eq!(&b[name..name + 6], b"cam_a\0");
    b[name..name + 5].copy_from_slice(b"opens");
    std::fs::write(&map, b).unwrap();
    map
}

fn open(map: PathBuf, t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    assert!(app.session.is_open());
    app.sync_cinematics();
    app
}

#[test]
fn a_multiplayer_level_opens_on_its_first_camera_point() {
    let temp = Temp::new("opening-camera");
    let mut app = open(cutscene_source(&temp.0, false), &temp);
    // The pose comes with the level, before any frame or agent capture.
    assert!(app.frame.level_framed && app.frame.level_fit.is_none());
    let camera = *app.session.camera();
    let want = points().remove(0);
    let [forward, _, up] = geometry::rotation(want.orientation);
    assert_eq!(camera.eye(), want.position);
    assert_eq!(camera.forward(), forward);
    assert_eq!(camera.basis()[2], up);

    app.sync_bench();
    assert_eq!(*app.session.camera(), camera);
    app.frame.picture_aspect = Some(2.0);
    app.sync_bench();
    assert_eq!(*app.session.camera(), camera);

    let mut free = camera;
    crate::camera::Controller::new().update(
        &mut free,
        &crate::camera::Input { fly: true, ..Default::default() },
    );
    assert!(free.exact.is_none());
}

#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC)"]
fn disc_multiplayer_opening_camera_points() {
    let iso = std::env::var_os("H2_DISC")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    let maps = scenario_edit::MapSource::disc_maps(&iso).unwrap();
    for name in ["lockout", "ascension"] {
        let (_, source) = maps.iter().find(|(n, _)| n == name).unwrap();
        let mut map = source.open().unwrap();
        assert_eq!(map.header().cache_type, map::CacheType::Multiplayer);
        let level = read(&mut map).unwrap();
        eprintln!("{name}: {} authored camera points", level.points.len());
        if level.points.is_empty() {
            continue;
        }
        let mut raw = geometry::RawFiles::open(source).unwrap();
        let (world, _) = geometry::world_triangles(&mut map, &mut raw).unwrap();
        for (index, point) in level.points.iter().enumerate() {
            let forward = geometry::rotation(point.orientation)[0];
            let ray = geometry::Ray { origin: point.position, dir: forward };
            let hit = geometry::surface(&world, &ray);
            eprintln!(
                "  [{index}] {:?} eye={:?} yaw/pitch/roll={:?} forward={forward:?} first BSP hit={hit:?}",
                point.name, point.position, point.orientation,
            );
        }
    }
}

fn call(api: &mut Api, app: &mut App, method: &str, params: Value) -> Value {
    api.call(app, method, params.clone())
        .unwrap_or_else(|e| panic!("{method} {params}: {e}"))
}

/// The invented game from `play::testing`, answering the game's
/// `cinematic.*` acts and keeping what it was asked.
#[cfg(unix)]
fn game(tag: &str, cinematics: bool) -> (fake::Game, Arc<Mutex<Vec<(String, Value)>>>) {
    let game = fake::Game::start(tag, "example", SessionKind::Local);
    let asked: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    if cinematics {
        for method in agent_proto::cinematic::ALL.iter().skip(1) {
            let seen = Arc::clone(&asked);
            game.agent.add_method(method, Access::Act, move |p| {
                seen.lock().unwrap().push(((*method).to_owned(), p.clone()));
                Ok(match *method {
                    agent_proto::cinematic::PLAY => {
                        json!({"name": p["name"], "script": 1, "kind": "static", "slot": 3, "tick": 100})
                    }
                    agent_proto::cinematic::STOP => json!({"stopped": ["intro"], "note": "left as set"}),
                    _ => json!({
                        "index": 1, "name": p["name"],
                        "position": p["position"], "orientation": p["orientation"],
                    }),
                })
            });
        }
    }
    (game, asked)
}

#[cfg(unix)]
fn pair(app: &mut App, game: &fake::Game, paused: bool) {
    app.pairing.published = Some(json!({
        "state": "connected", "socket": game.path.display().to_string(),
        "live_edits": false, "paused": paused, "edit_refusal": null,
    }));
}

#[test]
fn the_cutscenes_list_with_the_points_flags_and_titles_they_name() {
    let t = Temp::new("cinematics-list");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let rows = app.cinematics.rows.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(rows.len(), 1, "helper takes no camera");
    let intro = &rows[0];
    assert_eq!(
        (intro.name.as_str(), intro.kind.as_str()),
        ("intro", "static")
    );
    assert_eq!((intro.timeline.ticks, intro.timeline.open), (120, 0));
    assert_eq!(intro.timeline.camera_points(), ["cam_a", "cam_b"]);
    assert_eq!(intro.timeline.titles(), ["title_one"]);
    assert_eq!(intro.flags, ["flag_one"]);
    assert!(app.cinematics.unread.is_empty());
    assert_eq!(app.cinematics.selected.as_deref(), Some("intro"));
    let l = app.cinematics.level().unwrap();
    assert_eq!(l.points, points());
    assert_eq!(
        l.points_at,
        fixture::META + (fixture::SCNR + POINTS_AT) as u32
    );
    assert_eq!((l.flags.len(), l.titles.len()), (1, 1));
    assert_eq!(l.titles[0].ticks(), 75);

    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CINEMATIC_LIST, json!({}));
    assert_eq!(v["cinematics"][0]["name"], "intro");
    assert_eq!(
        v["cinematics"][0]["camera_points"],
        json!(["cam_a", "cam_b"])
    );
    assert_eq!(v["camera_points"][1]["name"], "cam_b");
    assert_eq!(v["camera_points"][1]["edited"], false);
    assert_eq!(v["flags"][0]["position"], json!([7.0, 8.0, 9.0]));
    assert_eq!(v["titles"][0]["ticks"], 75);
    assert!(v.get("unavailable").is_none());

    let v = call(
        &mut api,
        &mut app,
        m::CINEMATIC_READ,
        json!({"name": "INTRO"}),
    );
    let calls: Vec<_> = v["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["tick"].as_u64().unwrap(),
                e["track"].as_str().unwrap(),
                e["call"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        calls,
        [
            (0, "control", "cinematic_start"),
            (0, "camera", "camera_set"),
            (30, "camera", "camera_set"),
            (30, "title", "cinematic_set_title"),
            (120, "script", "helper"),
            (120, "control", "cinematic_stop"),
        ]
    );
    assert_eq!(v["events"][2]["ticks"], 60);
    let e = api
        .call(&mut app, m::CINEMATIC_READ, json!({"name": "helper"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn without_the_executable_the_points_read_and_the_cutscenes_say_why_not() {
    let t = Temp::new("cinematics-no-exe");
    let mut app = open(cutscene_source(&t.0, false), &t);
    assert!(app.cinematics.rows.as_ref().unwrap().is_err());
    assert_eq!(app.cinematics.level().unwrap().points.len(), 2);
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CINEMATIC_LIST, json!({}));
    assert!(v["unavailable"].is_string());
    assert_eq!(v["camera_points"].as_array().unwrap().len(), 2);
    let e = api
        .call(&mut app, m::CINEMATIC_READ, json!({"name": "intro"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    // The points still edit.
    call(
        &mut api,
        &mut app,
        m::CINEMATIC_POINT_SET,
        json!({"index": 0, "position": [1.0, 1.0, 1.0]}),
    );
    assert!(app.session.is_dirty());
}

/// The scripts come off the disc after the page is up: a cinematic made
/// before they are in is still the one shown once they are.
#[test]
fn a_cinematic_picked_while_the_scripts_are_read_stays_shown() {
    let t = Temp::new("cinematics-reading");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let of_the_level = app.cinematics.selected.clone().unwrap();
    let read = app.scripts.state.replace(Err(crate::app::art_reads::READING.to_owned()));
    *app.cinematics = CinematicsTool::default();
    app.sync_cinematics();
    assert!(app.cinematics.reading);
    assert_eq!(app.cinematics.selected, None);
    let mine = app.cinematic_new("Mine", authored::Template::Empty, None).unwrap();
    app.sync_cinematics();
    assert_eq!(app.cinematics.selected.as_deref(), Some(mine.as_str()));

    app.scripts.state = read;
    app.sync_cinematics();
    assert!(!app.cinematics.reading);
    assert!(app.cinematic_has_row(&of_the_level) && app.cinematic_has_row(&mine));
    assert_eq!(app.cinematics.selected.as_deref(), Some(mine.as_str()));
    assert_eq!(app.cinematics.want, None);
}

/// A second angle beside a base stands in the hill, over the cellar of the
/// base: it comes up over the ground, and the first, in the open, stays.
#[test]
fn a_ready_shape_has_no_camera_in_the_hill_it_stands_beside() {
    use geometry::Tri;
    let t = Temp::new("cinematics-hill");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let eye = app.session.camera().eye();
    let flat = |z: f32, from: f32, to: f32| {
        let c = |x: f32, y: f32| [eye[0] + x, eye[1] + y, eye[2] + z];
        let n = [0.0, 0.0, 1.0];
        [Tri { p: [c(from, from), c(to, from), c(to, to)], n }, Tri { p: [c(from, from), c(to, to), c(from, to)], n }]
    };
    let cellar = flat(-9.0, -50.0, 50.0).to_vec();
    app.session.set_world_for_tests(cellar.clone());
    app.cinematic_new("Open", authored::Template::TwoShot, None).unwrap();
    let points = |app: &App| app.cinematics.authored.docs.last().unwrap().points.iter().map(|p| p.position).collect::<Vec<_>>();
    let [first, second] = points(&app)[..] else { panic!("two points") };
    assert_eq!(second[2], eye[2], "nothing over either");

    // The hill is over the second alone.
    let n = [0.0, 0.0, 1.0];
    let c = |x: f32, y: f32| [second[0] + x, second[1] + y, eye[2] + 2.0];
    let hill = Tri { p: [c(-2.0, -2.0), c(2.0, -2.0), c(0.0, 3.0)], n };
    app.session.set_world_for_tests([cellar, vec![hill]].concat());
    app.cinematic_new("Hill", authored::Template::TwoShot, None).unwrap();
    let now = points(&app);
    assert_eq!(now[0], first);
    assert!(now[1][2] > eye[2] + 2.0, "{now:?}");
    assert_eq!(now[1][..2], second[..2]);
}

#[test]
fn the_scrubbed_camera_cuts_then_travels_the_straight_line() {
    let source = "(script static void intro\n  (cinematic_start)\n  (camera_set cam_a 0)\n  (sleep 30)\n  \
                  (camera_set CAM_B 60)\n  (sleep 90)\n  (camera_set gone 0)\n  (sleep 10))";
    let timeline = hs::cinematic::timeline(source, "intro", &|_| false).unwrap();
    let points = points();
    let at = |tick| pose_at(&timeline, &points, tick);
    assert_eq!(at(0).unwrap().position, [0.0; 3]);
    assert_eq!(at(29).unwrap().position, [0.0; 3]);
    // The travel starts where the camera was and ends at the point.
    assert_eq!(at(30).unwrap().position, [0.0; 3]);
    let half = at(60).unwrap();
    assert_eq!(half.position, [5.0, 0.0, 2.0]);
    assert_eq!(half.orientation, [0.5, -0.25, 0.0]);
    assert_eq!(
        at(90).unwrap(),
        Placed {
            position: CAM_B.0,
            orientation: CAM_B.1
        }
    );
    assert_eq!(at(119).unwrap().position, CAM_B.0);
    // A point the map does not have gives no camera, not another's.
    assert_eq!(at(120), None);
    assert_eq!(path(&timeline, &points), [0, 1]);
    // The free view has no roll and stops short of straight down.
    let down = Placed {
        position: [1.0, 2.0, 3.0],
        orientation: [0.25, -3.0, 1.0],
    };
    let pose = down.pose();
    assert_eq!((pose.eye, pose.yaw), ([1.0, 2.0, 3.0], 0.25));
    assert_eq!(pose.pitch, -agent_proto_render::ViewParams::PITCH_LIMIT);
}

#[test]
fn a_turn_goes_the_short_way_round() {
    let pi = std::f32::consts::PI;
    assert!((turn(pi - 0.1, -pi + 0.1, 0.5) - pi).abs() < 1e-5);
    assert!((turn(0.0, 1.0, 0.25) - 0.25).abs() < 1e-6);
    assert!((turn(1.0, 0.0, 0.5) - 0.5).abs() < 1e-6);
}

#[test]
fn the_flags_a_source_names_are_found_once_each_without_case() {
    let flags = vec![
        Flag {
            name: "flag_one".into(),
            position: [0.0; 3],
            facing: [0.0; 2],
        },
        Flag {
            name: "flag_two".into(),
            position: [0.0; 3],
            facing: [0.0; 2],
        },
        Flag {
            name: String::new(),
            position: [0.0; 3],
            facing: [0.0; 2],
        },
    ];
    let source =
        "(script static void a (begin (place FLAG_TWO) (place flag_one) (place flag_two)))";
    assert_eq!(flags_named(source, &flags), ["flag_two", "flag_one"]);
    assert!(flags_named("(script static void a (place flag_three))", &flags).is_empty());
}

#[test]
fn a_point_edit_is_the_maps_unsaved_change_and_undoes() {
    let t = Temp::new("cinematics-edit");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    assert!(!app.session.is_dirty());
    let v = call(
        &mut api,
        &mut app,
        m::CINEMATIC_POINT_SET,
        json!({"name": "CAM_B", "position": [9.0, 9.5, 10.0]}),
    );
    assert_eq!(
        (v["index"].as_u64(), v["name"].as_str()),
        (Some(1), Some("cam_b"))
    );
    assert_eq!(v["edited"], true);
    // No game is paired: nothing was written live, and that is not an error.
    assert!(v["live"].is_null());
    assert!(app.session.is_dirty());
    let l = app.cinematics.level().unwrap();
    // The orientation is kept, and the write is the point's 24 bytes.
    assert_eq!(l.points[1].orientation, CAM_B.1);
    let patches = l.patches();
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].0, l.points_at + 0x40 + 0x28);
    assert_eq!(patches[0].1.len(), 24);
    assert_eq!(&patches[0].1[..4], &9.0f32.to_le_bytes()[..]);
    assert_eq!(&patches[0].1[12..16], &1.0f32.to_le_bytes()[..]);

    let v = call(&mut api, &mut app, m::CINEMATIC_UNDO, json!({}));
    assert_eq!(v["changed"], true);
    assert!(!app.session.is_dirty());
    assert!(app.cinematics.level().unwrap().patches().is_empty());
    assert_eq!(
        call(&mut api, &mut app, m::CINEMATIC_UNDO, json!({}))["changed"],
        false
    );
    assert_eq!(
        call(&mut api, &mut app, m::CINEMATIC_UNDO, json!({"redo": true}))["changed"],
        true
    );
    assert_eq!(
        app.cinematics.level().unwrap().points[1].position,
        [9.0, 9.5, 10.0]
    );
    assert!(app.session.is_dirty());

    for (params, why) in [
        (
            json!({"name": "cam_c", "position": [0.0, 0.0, 0.0]}),
            "an unknown point",
        ),
        (
            json!({"index": 2, "position": [0.0, 0.0, 0.0]}),
            "an index past the block",
        ),
        (json!({"index": 0}), "nothing to set"),
        (
            json!({"index": 0, "name": "cam_a", "position": [0.0, 0.0, 0.0]}),
            "both keys",
        ),
    ] {
        let e = api
            .call(&mut app, m::CINEMATIC_POINT_SET, params)
            .unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{why}");
    }
    assert_eq!(app.cinematics.level().unwrap().points[0], points()[0]);
}

#[test]
fn a_drag_is_one_undo_step() {
    let t = Temp::new("cinematics-drag");
    let mut app = open(cutscene_source(&t.0, true), &t);
    app.dispatch(Action::Cinematic(CinematicAction::SelectPoint(Some(0))));
    for x in [1.0, 2.0, 3.0] {
        app.dispatch(Action::Cinematic(CinematicAction::Gesture {
            index: 0,
            position: [x, 0.0, 0.0],
            orientation: [0.5, 0.0, 0.0],
        }));
        assert!(app.cinematics.in_gesture());
    }
    app.dispatch(Action::Cinematic(CinematicAction::EndGesture));
    assert!(!app.cinematics.in_gesture());
    let l = app.cinematics.level().unwrap();
    assert_eq!(
        (l.points[0].position, l.points[0].orientation),
        ([3.0, 0.0, 0.0], [0.5, 0.0, 0.0])
    );
    assert!(l.edited(0) && !l.edited(1));
    assert!(l.can_undo() && !l.can_redo());
    app.dispatch(Action::Cinematic(CinematicAction::Step { redo: false }));
    let l = app.cinematics.level().unwrap();
    assert_eq!(l.points, points(), "the whole drag came back in one step");
    assert!(!l.can_undo() && l.can_redo());
    assert!(!app.session.is_dirty());
}

#[test]
fn a_saved_map_reads_back_the_moved_point() {
    let t = Temp::new("cinematics-save");
    let mut app = open(cutscene_source(&t.0, true), &t);
    app.cinematic_point_set(1, Some([4.0, 5.0, 6.0]), Some([0.25, 0.5, 0.75]), false)
        .unwrap();
    let saved = t.0.join("saved.map");
    app.session.save_as(&saved).unwrap();
    let mut map = map::Map::open(&saved).unwrap();
    let l = read(&mut map).unwrap();
    assert_eq!(l.points[0], points()[0]);
    assert_eq!(l.points[1].name, "cam_b");
    assert_eq!(
        (l.points[1].position, l.points[1].orientation),
        ([4.0, 5.0, 6.0], [0.25, 0.5, 0.75])
    );
    assert_eq!((l.flags.len(), l.titles.len()), (1, 1));
}

#[test]
fn scrubbing_moves_the_playhead_and_reads_the_camera_there() {
    let t = Temp::new("cinematics-scrub");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let v = call(
        &mut api,
        &mut app,
        m::CINEMATIC_SCRUB,
        json!({"name": "intro", "tick": 60}),
    );
    assert_eq!(
        (v["tick"].as_u64(), v["ticks"].as_u64()),
        (Some(60), Some(120))
    );
    assert_eq!(v["camera"]["position"], json!([5.0, 0.0, 2.0]));
    assert_eq!(v["look_through"], false);
    // The picture has it as a document of its own, under the black bars
    // while the script has them up.
    let disc = app.cinematics.disc.disc().expect("the picture has the level's own");
    assert!(disc.bars(60) && !disc.bars(120));
    assert_eq!(disc.doc.points.len(), 2);
    let v = call(&mut api, &mut app, m::CINE_PEOPLE, json!({"tick": 60}));
    assert_eq!((v["people"].clone(), v["light"].clone()), (json!([]), Value::Null));
    // Past the end holds at the end.
    let v = call(
        &mut api,
        &mut app,
        m::CINEMATIC_SCRUB,
        json!({"tick": 5000}),
    );
    assert_eq!(v["tick"], 120);
    assert_eq!(app.cinematics.playhead, 120);
    // A moved point moves the scrubbed camera.
    call(
        &mut api,
        &mut app,
        m::CINEMATIC_POINT_SET,
        json!({"name": "cam_b", "position": [20.0, 0.0, 4.0]}),
    );
    let v = call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"tick": 60}));
    assert_eq!(v["camera"]["position"], json!([10.0, 0.0, 2.0]));
    // Looking through needs Studio's own game.
    let e = api
        .call(
            &mut app,
            m::CINEMATIC_SCRUB,
            json!({"tick": 0, "look_through": true}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(!app.cinematics.look_through);
    let e = api
        .call(
            &mut app,
            m::CINEMATIC_SCRUB,
            json!({"name": "helper", "tick": 0}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
#[cfg(unix)]
fn play_stop_and_a_moved_point_reach_the_paired_game() {
    let t = Temp::new("cinematics-play");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    // No game: refused, and nothing is marked as playing.
    let e = api
        .call(&mut app, m::CINEMATIC_PLAY, json!({"name": "intro"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(app.cinematics.playing, None);

    let (game, asked) = game("cine-play", true);
    pair(&mut app, &game, false);
    let v = call(
        &mut api,
        &mut app,
        m::CINEMATIC_PLAY,
        json!({"name": "INTRO"}),
    );
    assert_eq!(
        (v["slot"].as_u64(), v["tick"].as_u64()),
        (Some(3), Some(100))
    );
    assert_eq!(app.cinematics.playing.as_deref(), Some("intro"));
    // A script that is not one of this map's cutscenes is not sent.
    let e = api
        .call(&mut app, m::CINEMATIC_PLAY, json!({"name": "helper"}))
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    let v = call(
        &mut api,
        &mut app,
        m::CINEMATIC_POINT_SET,
        json!({"name": "cam_b", "orientation": [0.5, 0.0, 0.0]}),
    );
    assert_eq!(v["live"]["ok"], true);

    let v = call(&mut api, &mut app, m::CINEMATIC_STOP, json!({}));
    assert_eq!(v["stopped"], json!(["intro"]));
    assert_eq!(app.cinematics.playing, None);

    // The panel's buttons are the same calls.
    app.dispatch(Action::Cinematic(CinematicAction::Play("intro".into())));
    assert_eq!(app.cinematics.game, Some(Ok("intro: playing".into())));
    app.dispatch(Action::Cinematic(CinematicAction::Stop));
    assert_eq!(app.cinematics.game, Some(Ok("stopped 1".into())));

    let asked = asked.lock().unwrap().clone();
    let names: Vec<_> = asked.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "cinematic.play",
            "cinematic.point.set",
            "cinematic.stop",
            "cinematic.play",
            "cinematic.stop"
        ]
    );
    // The game is asked by the name as the map spells it, and given the
    // whole point as it is now.
    assert_eq!(asked[0].1, json!({"name": "intro"}));
    assert_eq!(
        asked[1].1,
        json!({"name": "cam_b", "position": CAM_B.0, "orientation": [0.5, 0.0, 0.0]})
    );
    assert_eq!(asked[2].1, json!({}));

    // A paused game answers no act.
    pair(&mut app, &game, true);
    let e = api
        .call(&mut app, m::CINEMATIC_PLAY, json!({"name": "intro"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("paused"), "{}", e.message);
}

/// `cinematic.scrub {in_game}`: one thing to do a call, and only in Studio's
/// own game, which this one is not.
#[test]
#[cfg(unix)]
fn scrubbing_in_the_game_takes_one_op_and_refuses_a_game_that_is_not_studios_own() {
    let t = Temp::new("cinematics-seek-refused");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let scrub = |api: &mut Api, app: &mut App, p: Value| api.call(app, m::CINEMATIC_SCRUB, p).unwrap_err();

    // The params are read before any game is asked.
    for p in [
        json!({"in_game": true}),
        json!({"in_game": true, "tick": 5, "restore": true}),
        json!({"in_game": true, "pause": true, "step": 2}),
        json!({"in_game": true, "pause": "yes"}),
    ] {
        let e = scrub(&mut api, &mut app, p.clone());
        assert_eq!(e.code, code::INVALID_PARAMS, "{p}: {e}");
    }
    // No game at all.
    let e = scrub(&mut api, &mut app, json!({"in_game": true, "tick": 30}));
    assert_eq!(e.code, code::REFUSED);
    assert_eq!(app.cinematics.playhead, 0, "a refused seek leaves the playhead");
    // A game paired with, not started by Studio.
    let (game, asked) = game("cine-seek-paired", true);
    pair(&mut app, &game, false);
    for p in [
        json!({"in_game": true, "tick": 30}),
        json!({"in_game": true, "pause": true}),
        json!({"in_game": true, "step": 3}),
        json!({"in_game": true, "restore": true}),
    ] {
        let e = scrub(&mut api, &mut app, p.clone());
        assert_eq!(e.code, code::REFUSED, "{p}: {e}");
        assert!(e.message.contains("own game"), "{}", e.message);
    }
    assert_eq!(app.cinematics.playhead, 0);
    assert!(!app.cinematics.scrubbing);
    assert!(asked.lock().unwrap().is_empty(), "no call reached the game");
    // Without in_game it is Studio's own scrub, as before.
    let v = call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"tick": 30}));
    assert_eq!(v["tick"], 30);
    assert!(v.get("game").is_none());
}

#[test]
#[cfg(unix)]
fn a_game_without_the_methods_is_refused_by_name() {
    let t = Temp::new("cinematics-old-game");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let (game, asked) = game("cine-old", false);
    pair(&mut app, &game, false);
    let e = api
        .call(&mut app, m::CINEMATIC_PLAY, json!({"name": "intro"}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(
        e.message.contains("does not list cinematic.play"),
        "{}",
        e.message
    );
    // The edit stands; only its live write is said to have failed.
    let v = call(
        &mut api,
        &mut app,
        m::CINEMATIC_POINT_SET,
        json!({"index": 0, "position": [1.0, 0.0, 0.0]}),
    );
    assert_eq!(v["live"]["ok"], false);
    assert_eq!(v["edited"], true);
    assert!(asked.lock().unwrap().is_empty());
}

/// `cine.read` over the invented cutscene: two shots, the title as a line
/// and the other calls with their ticks.
#[test]
fn the_set_piece_reads_shots_lines_and_calls() {
    let t = Temp::new("cine-read");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CINE_READ, json!({"name": "INTRO"}));
    assert_eq!((v["name"].as_str(), v["ticks"].as_u64()), (Some("intro"), Some(120)));
    let shots: Vec<_> = v["shots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["start"].as_u64().unwrap(), s["ticks"].as_u64().unwrap(), s["points"][0].as_str().unwrap()))
        .collect();
    assert_eq!(shots, [(0, 30, "cam_a"), (30, 90, "cam_b")]);
    assert_eq!(v["shots"][1]["travel"], 60);
    assert_eq!(v["shots"][0]["sleep"]["ticks"], 30);
    assert_eq!(v["lines"][0]["text"], "title_one");
    assert_eq!(v["lines"][0]["tick"], 30);
    let calls: Vec<_> = v["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["tick"].as_u64().unwrap(), c["track"].as_str().unwrap(), c["call"].as_str().unwrap()))
        .collect();
    assert!(calls.contains(&(30, "call", "invented_place")), "{calls:?}");
    assert!(calls.contains(&(120, "script", "helper")), "{calls:?}");
    assert!(v["actors"].as_array().unwrap().is_empty());
    assert!(v.get("pending").is_none());
    // The panel holds the shown cutscene's set piece.
    assert_eq!(app.cinematics.piece().map(|p| p.shots.len()), Some(2));

    let e = api.call(&mut app, m::CINE_READ, json!({"name": "nope"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

/// A retime and an added shot reach the timeline (compiled into the
/// map, or held pending where the invented scripts do not compile), and
/// each undoes as one step.
#[test]
fn a_shot_is_retimed_added_and_undone() {
    let t = Temp::new("cine-set");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"name": "intro", "shot": 0, "ticks": 45}));
    let landed = v["landed"].as_str().unwrap().to_owned();
    assert!(landed == "compiled" || landed == "pending", "{v}");
    assert_eq!(v["piece"]["shots"][0]["ticks"], 45);
    assert_eq!(v["piece"]["shots"][1]["start"], 45);
    if landed == "pending" {
        assert!(v["why"].is_string());
        assert!(v["piece"]["pending"]["source"].as_str().unwrap().contains("(sleep 45)"));
    }
    // The row's timeline (the playhead's, the camera's) follows.
    let row = app.cinematics.row().unwrap();
    assert_eq!(row.timeline.camera_at(45).unwrap().1.subject(), Some("cam_b"));

    let v = call(
        &mut api,
        &mut app,
        m::CINE_SET,
        json!({"add_shot": {"after": 0, "point": "CAM_B", "ticks": 20}}),
    );
    let shots: Vec<_> = v["piece"]["shots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["start"].as_u64().unwrap(), s["points"][0].as_str().unwrap()))
        .collect();
    assert_eq!(shots, [(0, "cam_a"), (45, "cam_b"), (65, "cam_b")]);

    let v = call(&mut api, &mut app, m::CINE_SET, json!({"undo": true}));
    assert_eq!(v["changed"], true);
    assert_eq!(v["piece"]["shots"].as_array().unwrap().len(), 2);
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"undo": true}));
    assert_eq!(v["piece"]["shots"][0]["ticks"], 30);
    assert!(v["piece"].get("pending").is_none());
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"undo": true}));
    assert_eq!(v["changed"], false);
}

#[test]
fn a_set_names_one_edit_a_point_the_map_has_and_a_shot_it_can_time() {
    let t = Temp::new("cine-set-refused");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    for params in [
        json!({"name": "intro"}),
        json!({"shot": 0, "ticks": 10, "undo": true}),
        json!({"shot": 9, "ticks": 10}),
        json!({"shot": 0}),
        json!({"add_shot": {"after": 0, "point": "cam_z", "ticks": 20}}),
        json!({"add_shot": {"after": 0, "point": "cam_a"}}),
        json!({"point": {"name": "cam_a"}}),
    ] {
        let e = api.call(&mut app, m::CINE_SET, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}: {e}");
    }
    assert!(app.cinematics.shot_undo.is_empty());
    // A camera key moves through the same edit as cinematic.point.set.
    let v = call(
        &mut api,
        &mut app,
        m::CINE_SET,
        json!({"point": {"name": "cam_a", "position": [1.0, 2.0, 3.0]}}),
    );
    assert_eq!(v["landed"], "point");
    let l = app.cinematics.level().unwrap();
    assert_eq!(l.points[0].position, [1.0, 2.0, 3.0]);
    assert!(l.edited(0));
}

/// Without the executable there is no source to read a set piece from.
#[test]
fn without_the_scripts_the_set_piece_says_why() {
    let t = Temp::new("cine-no-exe");
    let mut app = open(cutscene_source(&t.0, false), &t);
    let mut api = Api::new();
    let e = api.call(&mut app, m::CINE_READ, json!({})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
}

/// The timeline's tracks read, and its edits (a cut style, a travel, a
/// moved call) land as source edits the next read shows.
#[test]
fn the_timeline_reads_tracks_and_edits_styles_travel_and_calls() {
    let t = Temp::new("cine-timeline");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CINE_READ, json!({}));
    let kinds: Vec<_> = v["tracks"].as_array().unwrap().iter().map(|t| t["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["camera", "dialogue", "sound", "points", "calls"]);
    let styles: Vec<_> = v["shots"].as_array().unwrap().iter().map(|s| s["style"].as_str().unwrap()).collect();
    assert_eq!(styles, ["cut", "ease"]);
    assert_eq!(v["tracks"][0]["items"][1]["target"], json!({"shot": 1, "point": "cam_b"}));
    assert_eq!(v["studio"]["playing"], false);

    let v = call(&mut api, &mut app, m::CINE_SET, json!({"style": {"shot": 1, "style": "travel"}}));
    assert_eq!(v["piece"]["shots"][1]["style"], "travel", "{v}");
    assert_eq!(v["piece"]["shots"][1]["travel"], 90);
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"travel": {"shot": 0, "ticks": 10}}));
    assert_eq!(v["piece"]["shots"][0]["style"], "ease");

    let place = v["piece"]["calls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["call"] == "invented_place")
        .unwrap()
        .clone();
    assert_eq!(place["tick"], 30);
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"move": {"span": place["span"], "tick": 12}}));
    let moved = v["piece"]["calls"].as_array().unwrap().iter().find(|c| c["call"] == "invented_place").unwrap();
    assert_eq!(moved["tick"], 12);
    assert_eq!(v["piece"]["ticks"], 120, "every other tick stays");

    for params in [
        json!({"style": {"shot": 0, "style": "wipe"}}),
        json!({"move": {"span": [0, 1], "tick": 3}}),
        json!({"travel": {"shot": 0}}),
        json!({"record": "pause"}),
        json!({"preview": true, "follow": true}),
    ] {
        let e = api.call(&mut app, m::CINE_SET, params.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{params}: {e}");
    }
}

/// Studio's own play moves the playhead in real time; follow and pinned
/// props are the panel's state; possession needs a paired game and an
/// actor the cutscene names.
#[test]
fn preview_follow_props_and_possession_are_the_panels_state() {
    let t = Temp::new("cine-preview");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let v = call(&mut api, &mut app, m::CINE_SET, json!({"preview": true}));
    assert_eq!(v["piece"]["studio"]["playing"], true);
    let (started, from) = app.cinematics.preview.unwrap();
    assert_eq!(from, 0);
    app.cinematic_preview_tick(started + std::time::Duration::from_secs(1));
    assert_eq!(app.cinematics.playhead, 30);
    // A static cutscene stops at its end.
    app.cinematic_preview_tick(started + std::time::Duration::from_secs(60));
    assert_eq!(app.cinematics.playhead, 120);
    assert!(app.cinematics.preview.is_none());

    let v = call(&mut api, &mut app, m::CINE_SET, json!({"follow": true}));
    assert_eq!(v["piece"]["studio"]["follow"], true);
    // Following, the Scene viewport looks through the playhead's camera.
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"tick": 0}));
    assert_eq!(app.session.camera().eye(), points()[0].position);

    let e = api.call(&mut app, m::CINE_SET, json!({"possess": "chief"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    let e = api.call(&mut app, m::CINE_SET, json!({"release": true})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    let e = api.call(&mut app, m::CINE_SET, json!({"prop": {"block": "scenery", "index": 999}})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
    if let Some(mark) = app.session.markers().first().copied() {
        let at = json!({"prop": {"block": mark.block.name(), "index": mark.index}});
        let v = call(&mut api, &mut app, m::CINE_SET, at);
        assert_eq!(v["piece"]["studio"]["props"][0]["index"], mark.index);
    }
}

/// Without mainmenu.map in the map list the menu is refused with why.
#[test]
fn the_main_menu_needs_its_map() {
    let t = Temp::new("cine-menu");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let e = api.call(&mut app, m::CINE_SET, json!({"menu": true})).unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{e}");
    assert!(e.message.contains("mainmenu"), "{e}");
}

/// The disc's main menu: its flythrough on the timeline, a camera track
/// of travel shots through ui_path_01..12, and its scene's scenery.
#[test]
#[ignore = "needs disc/halo2.iso (or $H2_DISC) opened as the source"]
fn disc_main_menu_flythrough_on_the_timeline() {
    let iso = std::env::var_os("H2_DISC")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../disc/halo2.iso"));
    let t = Temp::new("cine-menu-disc");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(iso));
    app.cinematic_open_menu().unwrap();
    let piece = app.cinematics.piece().unwrap();
    assert_eq!(piece.name, MENU_SCRIPT);
    let styles: Vec<_> = piece.shots.iter().map(|s| set_piece::edit::CutStyle::of(s).name()).collect();
    eprintln!("menu shots: {styles:?}");
    assert_eq!(styles.first(), Some(&"cut"));
    assert!(styles.iter().filter(|s| **s == "travel").count() >= 10);
    for (block, index, name) in app.cinematic_menu_props() {
        eprintln!("menu prop {block:?} {index}: {name}");
    }
}

/// The Cinematics page in front, Cmd-Z (`Action::Undo`, the Edit menu's
/// Undo) is the cinematic's history: named after the shown cutscene, the
/// page's own Undo call, never the scenario session behind the page.
#[test]
fn cmd_z_on_the_cinematics_page_steps_the_cinematic() {
    use crate::app::edit_owner::EditOwner;
    use crate::app::shell::Page;
    let t = Temp::new("cine-cmd-z");
    let mut app = open(cutscene_source(&t.0, true), &t);
    app.open_page("cinematics").unwrap();
    assert_eq!(app.front_page(), Page::Cinematics);
    assert_eq!(app.edit_owner(true), None, "nothing edited yet");
    app.dispatch(Action::Cinematic(CinematicAction::PointSet {
        index: 1,
        position: Some([1.0, 2.0, 3.0]),
        orientation: None,
    }));
    assert!(app.session.is_dirty());
    assert_eq!(app.edit_owner(true), Some(EditOwner::Cinematic));
    assert_eq!(app.edit_menu_text(true), "Undo Move a camera point");
    app.dispatch(Action::Undo);
    assert_eq!(app.cinematics.level().unwrap().points, points());
    assert!(!app.session.is_dirty());
    assert_eq!(app.cinematic_can(), (false, true));
    assert_eq!(app.edit_owner(false), Some(EditOwner::Cinematic));
    app.dispatch(Action::Redo);
    assert_eq!(app.cinematics.level().unwrap().points[1].position, [1.0, 2.0, 3.0]);
    assert_eq!(app.front_page(), Page::Cinematics);
}

/// A shot edit's undo takes back its own compile. A compile made in the
/// Scripts tool after it stays: the shot's source is compiled back over
/// it, and only a compile still on top of the stack is popped.
#[test]
fn a_shot_undo_leaves_a_later_scripts_compile_alone() {
    let t = Temp::new("cine-own-compile");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let ticks = |app: &App| app.cinematic_piece("intro").unwrap().shots[0].ticks;
    let depth = |app: &App| app.scripts.edit.as_ref().unwrap().depth();
    assert_eq!(app.cinematic_retime("intro", 0, 45), Ok(Landed::Compiled));
    assert_eq!((ticks(&app), depth(&app)), (45, (1, 0)));
    // The Scripts tool compiles another script after it.
    let helper = app.cinematic_map_source("helper").unwrap();
    app.script_compile(&helper, Some("helper"), true).unwrap();
    let scripts_own = app.scripts.edit.as_ref().unwrap().top(false);
    assert_eq!(depth(&app), (2, 0));
    // The shot's undo compiles intro back; helper's compile is still there.
    assert_eq!(app.cinematic_shot_undo(), Ok(true));
    assert_eq!((ticks(&app), depth(&app)), (30, (3, 0)));
    assert_ne!(app.scripts.edit.as_ref().unwrap().top(false), scripts_own);
    // Redo compiles the edit again; an undo now finds its own compile on
    // top and pops it.
    assert_eq!(app.cinematic_history_step(true), Ok(true));
    assert_eq!((ticks(&app), depth(&app)), (45, (4, 0)));
    assert_eq!(app.cinematic_history_step(false), Ok(true));
    assert_eq!((ticks(&app), depth(&app)), (30, (3, 1)));
}

/// A shot edit whose recompile fails is kept as the cutscene's draft with
/// why, shown on the page and listed with the unsaved edits; Review opens
/// the page on it, and its undo drops it.
#[test]
fn a_failed_recompile_is_a_listed_draft() {
    use crate::app::pending_edits::{Draft, Item, PendingEdit, Scope};
    use crate::app::shell::Page;
    let t = Temp::new("cine-draft");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let landed = app
        .cinematic_source_edit("intro", "(script static void intro\n  (no_such_call))".into())
        .unwrap();
    let Landed::Pending(why) = landed.clone() else { panic!("the source compiled: {landed:?}") };
    assert_eq!(app.cinematics.pending_of("intro").map(|p| p.why.clone()), Some(why.clone()));
    let rows = app.pending_edits(Scope::Map);
    let row = rows
        .iter()
        .find(|r| matches!(r, PendingEdit::Draft(Draft { item: Item::Cinematic { name, .. }, .. }) if name == "intro"))
        .unwrap_or_else(|| panic!("no draft row in {rows:?}"))
        .clone();
    assert!(row.label(&app).contains(&why), "{}", row.label(&app));
    assert!(!row.saves_here() && row.saved_by().is_some());
    assert!(app.dirty_names().iter().any(|n| n.starts_with("Cinematic draft · intro")));
    app.review_pending(&row);
    assert_eq!(app.front_page(), Page::Cinematics);
    assert_eq!(app.cinematics.selected.as_deref(), Some("intro"));
    // Never silently lost: only its own undo (or the exit's answer) drops it.
    app.dispatch(Action::Undo);
    assert!(app.cinematics.pending_of("intro").is_none());
    assert!(app.cinematic_drafts().is_empty());
}

/// The World gizmo's drag of a camera point is the shared camera keys'
/// (`viewport::camera_keys`): one undo step of the cinematic's history.
#[test]
fn the_shared_camera_keys_drag_is_one_undo_step_of_the_cinematic() {
    use crate::app::camera_keys::CameraKeys;
    use crate::viewport::GizmoOp;
    use crate::viewport::cinematics::{PointKey, matrix};
    let t = Temp::new("cine-keys");
    let mut app = open(cutscene_source(&t.0, true), &t);
    app.dispatch(Action::Cinematic(CinematicAction::SelectPoint(Some(0))));
    let key = PointKey { index: 0, before: points()[0].clone(), op: GizmoOp::Translate };
    for x in [1.0, 2.0] {
        key.drag(&mut app, &matrix([x, 0.0, 0.0], [0.0; 3]));
        assert!(key.dragging(&app));
    }
    key.end(&mut app);
    assert!(!key.dragging(&app));
    let p = app.cinematics.level().unwrap().points[0].position;
    assert!((p[0] - 2.0).abs() < 1e-5 && p[1].abs() < 1e-5 && p[2].abs() < 1e-5, "{p:?}");
    assert_eq!(app.cinematic_can(), (true, false));
    app.dispatch(Action::Cinematic(CinematicAction::Undo { redo: false }));
    assert_eq!(app.cinematics.level().unwrap().points, points(), "the whole drag in one step");
    assert_eq!(app.cinematic_can(), (false, true));
}

#[test]
fn a_typed_cue_is_written_before_compile_and_kept_when_it_cannot_be() {
    let temp = Temp::new("draft-cue");
    let mut app = open(cutscene_source(&temp.0, true), &temp);
    assert!(app.new_cinematic_draft());
    let source = app.cinematic_drafts.active.as_ref().unwrap().source.clone();
    let at = |call: &str| {
        let s = source.find(call).unwrap();
        (s, s + call.len())
    };
    let (start, stop) = (at("(cinematic_start)"), at("(cinematic_stop)"));
    // Typed into the cue field, Update cue never pressed.
    app.cinematic_cue_pick(stop).unwrap();
    app.cinematic_drafts.cue.as_mut().unwrap().text = "(sleep 30) (cinematic_stop)".into();
    let done = app.cinematic_draft_compile();
    let written = app.cinematic_drafts.active.as_ref().unwrap().source.clone();
    assert!(written.contains("(sleep 30) (cinematic_stop)"), "{written}");
    assert!(app.cinematic_drafts.cue.is_none());
    let saved = crate::app::cinematic_drafts::saved(&app.data_root()).unwrap();
    assert_eq!(saved[0].source, written, "the draft's file holds the cue");
    // The compile ran the dry run on the written source first.
    let fit = app.cinematic_drafts.fit.clone().unwrap();
    assert_eq!(fit.source, written);
    match done {
        Ok(()) => assert!(fit.result.is_ok()),
        Err(why) => assert!(why.contains("cannot take this draft"), "{why}"),
    }

    // A cue whose place in the source moved is not written, and its text stays.
    app.cinematic_cue_pick(start).unwrap();
    app.cinematic_drafts.cue.as_mut().unwrap().text = "(cinematic_start) (sleep 5)".into();
    app.cinematic_drafts.active.as_mut().unwrap().source.insert_str(0, "; note\n");
    let why = app.cinematic_draft_compile().unwrap_err();
    assert!(why.contains("no longer at its place"), "{why}");
    assert_eq!(app.cinematic_drafts.cue.as_ref().unwrap().text, "(cinematic_start) (sleep 5)");
    assert!(app.cinematic_cue_pick(stop).is_err(), "another cue waits for this one");
    assert!(!app.new_cinematic_draft(), "so does a new draft");
    assert_eq!(app.cinematic_drafts.cue.as_ref().unwrap().text, "(cinematic_start) (sleep 5)");
}

#[test]
fn a_map_that_cannot_take_the_draft_says_so_before_compile() {
    let temp = Temp::new("draft-fit");
    let mut app = open(cutscene_source(&temp.0, false), &temp);
    assert!(app.new_cinematic_draft());
    let why = app.cinematic_draft_fit().unwrap_err();
    assert!(why.contains("cannot take this draft"), "{why}");
    // Nothing was compiled or written into the map.
    assert!(!app.tool_dirty(crate::app::ToolKind::Scenario));
    assert_eq!(app.cinematic_draft_compile().unwrap_err(), why);
}

#[test]
fn a_skim_shows_a_tick_and_leaves_the_playhead() {
    let t = Temp::new("cinematics-skim");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"name": "intro", "tick": 0}));
    let v = call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({"tick": 60}));
    assert_eq!((v["skim"].as_u64(), v["playhead"].as_u64()), (Some(60), Some(0)));
    assert_eq!(v["camera"]["position"], json!([5.0, 0.0, 2.0]));
    assert_eq!(app.cinematics.shown_tick(), 60);
    // Past the end holds at the end; no tick ends the skim.
    assert_eq!(call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({"tick": 9000}))["skim"], 120);
    let v = call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({}));
    assert!(v["skim"].is_null());
    assert_eq!(app.cinematics.shown_tick(), 0);
    // Another cutscene shown ends it too.
    call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({"tick": 30}));
    app.cinematics.selected = None;
    assert!(app.cinematic_select("intro").is_ok());
    assert_eq!(app.cinematics.skim, None);
}

/// `cinematic.view` sets what the timeline has in sight, its range, its snap
/// and Studio's speed, each by itself.
#[test]
fn the_timeline_shows_a_part_or_all_of_it_for_an_agent() {
    let t = Temp::new("cinematics-view");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"name": "intro", "tick": 0}));
    let v = call(&mut api, &mut app, m::CINEMATIC_VIEW, json!({}));
    assert_eq!((v["from"].as_f64(), v["to"].as_f64(), v["all"].as_bool()), (Some(0.0), Some(120.0), Some(true)));
    let v = call(&mut api, &mut app, m::CINEMATIC_VIEW, json!({"from": 30, "to": 60, "range": [90, 30], "snap": false, "speed": 0.5, "guides": true}));
    assert_eq!(app.cinematics.view.sight, Some([30.0, 60.0]));
    assert_eq!((v["range"].clone(), v["snap"].as_bool(), v["speed"].as_f64()), (json!([30, 90]), Some(false), Some(0.5)));
    assert_eq!((v["guides"].as_bool(), v["curves"].as_bool()), (Some(true), Some(false)));
    for bad in [json!({"from": 60, "to": 60}), json!({"speed": 0}), json!({"range": [400, 500]}), json!({"to": -1})] {
        let e = api.call(&mut app, m::CINEMATIC_VIEW, bad.clone()).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{bad}: {}", e.message);
    }
    assert_eq!(app.cinematics.view.sight, Some([30.0, 60.0]), "a refused call changes nothing");
    let v = call(&mut api, &mut app, m::CINEMATIC_VIEW, json!({"all": true, "range": null}));
    assert_eq!((v["all"].as_bool(), v["range"].is_null()), (Some(true), true));
}

/// At half speed play covers half the ticks, and a change of speed goes on
/// from where play is.
#[test]
fn play_runs_at_the_speed_it_is_given() {
    let t = Temp::new("cinematics-speed");
    let mut app = open(cutscene_source(&t.0, true), &t);
    assert!(app.cinematic_scrub(0).is_ok());
    app.cinematic_speed(0.5);
    assert!(app.cinematic_preview(true).is_ok());
    let (started, _) = app.cinematics.preview.unwrap();
    app.cinematic_preview_tick(started + std::time::Duration::from_secs(1));
    assert_eq!(app.cinematics.playhead, 15);
    app.cinematic_speed(2.0);
    let (started, from) = app.cinematics.preview.unwrap();
    assert_eq!(from, 15);
    app.cinematic_preview_tick(started + std::time::Duration::from_secs(1));
    assert_eq!(app.cinematics.playhead, 75);
}

/// A skim is Studio's alone until **Skim the game** is on: off (the
/// default), Studio's own running game is never asked; on, the skim seeks
/// it at the live rate. `game` alone sets the switch and leaves the skim.
#[test]
#[cfg(unix)]
fn a_skim_seeks_the_game_only_with_skim_the_game_on() {
    let t = Temp::new("cinematics-skim-game");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"name": "intro", "tick": 0}));
    let (game, asked) = game("cine-skim-game", true);
    pair(&mut app, &game, false);
    if let Some(p) = app.pairing.published.as_mut() {
        p["stance"] = json!("edit");
    }
    let mut view = crate::play::Play::new().link_view(&app);
    view.own = Some(crate::play::OwnGame {
        level: "example".into(),
        socket: game.path.display().to_string(),
        editor: true,
        forge: false,
        running: true,
    });
    app.pairing.link = Some(Arc::new(view));
    assert!(app.cinematic_seek_gate().is_ok(), "the gate is open: only the switch holds the skim back");

    // Off by default: the World and the stage move, the game does not.
    assert!(!app.cinematics.skim_game);
    let v = call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({"tick": 60}));
    assert_eq!((v["skim"].as_u64(), v["game"].as_bool()), (Some(60), Some(false)));
    assert_eq!(app.cinematics.shown_tick(), 60);
    assert!(!app.cinematics.scrubbing, "no seek was queued");
    call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({}));
    assert!(!app.cinematics.scrubbing);
    assert!(asked.lock().unwrap().is_empty(), "no call reached the game");

    // `game` alone turns it on and leaves the skim where it was.
    let v = call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({"game": true}));
    assert_eq!((v["skim"].is_null(), v["game"].as_bool()), (true, Some(true)));
    assert!(!app.cinematics.scrubbing);
    let e = api.call(&mut app, m::CINEMATIC_SKIM, json!({"game": "yes"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);

    // On: the skim seeks the game, the playhead stays.
    let v = call(&mut api, &mut app, m::CINEMATIC_SKIM, json!({"tick": 90}));
    assert_eq!((v["skim"].as_u64(), v["playhead"].as_u64()), (Some(90), Some(0)));
    assert!(app.cinematics.scrubbing, "the skim queued a seek");
    // The View menu's item turns it back off.
    app.dispatch(Action::Cinematic(CinematicAction::SkimGame(false)));
    assert!(!app.cinematics.skim_game);
}

#[test]
fn markers_are_added_moved_renamed_and_removed() {
    let t = Temp::new("cinematics-markers");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"name": "intro", "tick": 0}));
    let v = call(&mut api, &mut app, m::CINEMATIC_MARKER_ADD, json!({"tick": 30}));
    assert_eq!((v["index"].as_u64(), v["marker"]["name"].as_str()), (Some(0), Some("Marker 1")));
    call(&mut api, &mut app, m::CINEMATIC_MARKER_ADD, json!({"tick": 90, "name": "door opens"}));
    // At the playhead by default.
    let v = call(&mut api, &mut app, m::CINEMATIC_MARKER_ADD, json!({}));
    assert_eq!(v["marker"], json!({"tick": 0, "name": "Marker 2"}));
    let v = call(&mut api, &mut app, m::CINEMATIC_MARKER_SET, json!({"index": 0, "tick": 100}));
    assert_eq!(v["index"], 2);
    let v = call(&mut api, &mut app, m::CINEMATIC_MARKER_SET, json!({"index": 1, "name": "beat"}));
    assert_eq!(v["markers"][1], json!({"index": 1, "tick": 90, "name": "beat"}));
    let e = api.call(&mut app, m::CINEMATIC_MARKER_SET, json!({"index": 1})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let v = call(&mut api, &mut app, m::CINEMATIC_MARKER_REMOVE, json!({"index": 0}));
    assert_eq!(v["removed"]["name"], "Marker 1");
    let v = call(&mut api, &mut app, m::CINEMATIC_MARKERS, json!({}));
    assert_eq!(v["markers"], json!([{"index": 0, "tick": 90, "name": "beat"}, {"index": 1, "tick": 100, "name": "Marker 2"}]));
    let e = api.call(&mut app, m::CINEMATIC_MARKER_REMOVE, json!({"index": 7})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    // The panel's M and the transport's step keys use them.
    app.dispatch(Action::Cinematic(CinematicAction::MarkerAdd { tick: 15, name: None }));
    assert!(app.cinematics.markers_shown().iter().any(|m| m.tick == 15));
}

#[test]
fn the_stage_shows_the_shot_or_the_level_and_lists_the_cameras() {
    let t = Temp::new("cinematics-stage");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"name": "intro", "tick": 0}));
    let v = call(&mut api, &mut app, m::CINEMATIC_STAGE, json!({}));
    assert_eq!((v["see"].as_str(), v["steer"].as_bool(), v["time"].as_str()), (Some("shot"), Some(true), Some("seconds")));
    assert_eq!(v["setups"][0]["point"], "cam_a");
    assert_eq!(v["active"], 0);
    let v = call(&mut api, &mut app, m::CINEMATIC_STAGE, json!({"see": "level", "steer": false, "time": "frames"}));
    assert_eq!((v["see"].as_str(), v["steer"].as_bool(), v["time"].as_str()), (Some("level"), Some(false), Some("frames")));
    assert_eq!(app.cinematics.see, See::Level);
    let e = api.call(&mut app, m::CINEMATIC_STAGE, json!({"see": "nothing"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    assert_eq!(app.cinematics.view.time, timeline::TimeDisplay::Frames);
    let e = api.call(&mut app, m::CINEMATIC_STAGE, json!({"time": "beats"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

/// Studio's own held editor game, as `h2studio` starts one: paired, in the
/// edit stance, the playhead allowed to drive it.
#[cfg(unix)]
fn own(app: &mut App, game: &fake::Game) {
    pair(app, game, false);
    if let Some(p) = app.pairing.published.as_mut() {
        p["stance"] = json!("edit");
    }
    let mut view = crate::play::Play::new().link_view(app);
    view.own = Some(crate::play::OwnGame {
        level: "example".into(),
        socket: game.path.display().to_string(),
        editor: true,
        forge: false,
        running: true,
    });
    app.pairing.link = Some(Arc::new(view));
}

/// The game's sim gate answering `mounted`, or failing its read.
#[cfg(unix)]
fn mount_reads(game: &fake::Game, mounted: Option<bool>) {
    game.agent.add_method(crate::play::SIM_MOUNT, Access::Act, move |_| match mounted {
        Some(on) => Ok(json!({"mounted": on})),
        None => Err(agent_proto::RpcError::new(agent_proto::code::UNAVAILABLE, "the read did not answer")),
    });
}

#[cfg(unix)]
fn pauses(asked: &Arc<Mutex<Vec<(String, Value)>>>) -> Vec<Value> {
    let mut asked = asked.lock().unwrap();
    let out = asked.iter().filter(|(n, _)| n == agent_proto::cinematic::PAUSE).map(|(_, p)| p.clone()).collect();
    asked.clear();
    out
}

/// Play in game on a held game lets its simulation run, so the cutscene
/// plays: when the gate reads unmounted, and when that read fails and the
/// pairing says the game is in the edit stance. A game that runs is left
/// alone.
#[test]
#[cfg(unix)]
fn play_in_game_releases_a_held_game_even_when_its_mount_read_fails() {
    let t = Temp::new("cinematics-held-play");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let (game, asked) = game("cine-held-play", true);
    pair(&mut app, &game, false);

    mount_reads(&game, Some(false));
    call(&mut api, &mut app, m::CINEMATIC_PLAY, json!({"name": "intro"}));
    assert_eq!(pauses(&asked), [json!({"on": false})], "the held game was released");
    assert!(app.cinematics.play_released);

    mount_reads(&game, None);
    if let Some(p) = app.pairing.published.as_mut() {
        p["stance"] = json!("edit");
    }
    call(&mut api, &mut app, m::CINEMATIC_PLAY, json!({"name": "intro"}));
    assert_eq!(pauses(&asked), [json!({"on": false})], "a failed read does not leave it held");

    if let Some(p) = app.pairing.published.as_mut() {
        p["stance"] = json!("play");
    }
    call(&mut api, &mut app, m::CINEMATIC_PLAY, json!({"name": "intro"}));
    assert!(pauses(&asked).is_empty(), "a running game is not asked to run");
    mount_reads(&game, Some(true));
    call(&mut api, &mut app, m::CINEMATIC_PLAY, json!({"name": "intro"}));
    assert!(pauses(&asked).is_empty());
}

/// A held game that will not run says so: the call is refused with what to
/// do, and the page and the status bar say it, once while it stays the same.
#[test]
#[cfg(unix)]
fn a_game_that_stays_held_says_so_on_the_page_and_the_status_bar_once() {
    let t = Temp::new("cinematics-stays-held");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    let (game, _asked) = game("cine-stays-held", true);
    pair(&mut app, &game, false);
    mount_reads(&game, Some(false));
    game.agent.add_method(agent_proto::cinematic::PAUSE, Access::Act, |_| {
        Err(agent_proto::RpcError::new(agent_proto::code::UNAVAILABLE, "no gate to release"))
    });
    let e = api.call(&mut app, m::CINEMATIC_PLAY, json!({"name": "intro"})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("stayed held") && e.message.contains("Play in game again"), "{}", e.message);

    let said = |app: &App| {
        app.log()
            .iter()
            .filter(|l| matches!(&l.status, Status::Error(m) if m.starts_with("Cinematics:") && m.contains("stayed held")))
            .count()
    };
    app.dispatch(Action::Cinematic(CinematicAction::Play("intro".into())));
    assert!(
        matches!(&app.cinematics.game, Some(Err(m)) if m.contains("stayed held")),
        "{:?}",
        app.cinematics.game
    );
    assert!(matches!(app.status(), Some(Status::Error(m)) if m.contains("stayed held")), "{:?}", app.status());
    app.dispatch(Action::Cinematic(CinematicAction::Play("intro".into())));
    assert_eq!(said(&app), 1, "the same cause is said once");
}

/// The transport's Play runs Studio's own game with the playhead: a play
/// from the playhead, one job on the seek thread.
#[test]
#[cfg(unix)]
fn transport_play_runs_the_own_game_from_the_playhead() {
    let t = Temp::new("cinematics-transport-play");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"name": "intro", "tick": 0}));
    let (game, _asked) = game("cine-transport-play", true);
    own(&mut app, &game);
    assert!(app.cinematic_seek_gate().is_ok());

    app.dispatch(Action::Cinematic(CinematicAction::Preview(true)));
    assert!(app.cinematics.preview.is_some());
    assert!(app.cinematics.scrubbing, "the play went to the game");
    assert_eq!(
        app.cinematics.seek.sent(),
        Some(&(seek::Op::Run { name: "intro".into(), tick: 0 }, None)),
    );
    app.dispatch(Action::Cinematic(CinematicAction::Preview(false)));
    assert!(app.cinematics.preview.is_none());
}

/// A playhead the game cannot follow says why, on the page and in the
/// status bar, once a cause; with no game at all it says once that it moves
/// ick's view only.
#[test]
#[cfg(unix)]
fn a_playhead_the_game_cannot_follow_says_why_once() {
    let t = Temp::new("cinematics-follow-refused");
    let mut app = open(cutscene_source(&t.0, true), &t);
    let mut api = Api::new();
    call(&mut api, &mut app, m::CINEMATIC_SCRUB, json!({"name": "intro", "tick": 0}));
    let lines = |app: &App, what: &str| app.log().iter().filter(|l| format!("{:?}", l.status).contains(what)).count();

    // No game: Studio's own view, said once.
    app.cinematic_seek_to(30, false);
    app.cinematic_seek_to(40, false);
    assert_eq!(lines(&app, "moves ick's view only"), 1);
    assert!(matches!(app.status(), Some(Status::Info(_))), "{:?}", app.status());
    assert!(!app.cinematics.scrubbing);

    // A paired game that is not Studio's own: refused, said once.
    let (game, asked) = game("cine-follow-refused", true);
    pair(&mut app, &game, false);
    app.cinematic_seek_to(30, false);
    app.cinematic_seek_to(50, false);
    assert!(
        matches!(&app.cinematics.game, Some(Err(m)) if m.contains("did not follow the playhead")),
        "{:?}",
        app.cinematics.game
    );
    assert!(matches!(app.status(), Some(Status::Error(m)) if m.contains("did not follow")), "{:?}", app.status());
    assert_eq!(lines(&app, "did not follow the playhead"), 1);
    assert!(asked.lock().unwrap().is_empty());
}
