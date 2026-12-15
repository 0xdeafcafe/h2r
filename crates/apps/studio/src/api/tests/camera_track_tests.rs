//! `camera_track.*` over an invented package track and an invented JMA
//! (docs/apps/studio/camera-tracks.md). No game data: the default unit
//! track's evidence is `jma`'s tests.

use super::*;
use crate::app::assets::camera_track::{self as track, Track};
use jma::camera_track::{Point, pitch_orientation};

const ITEM: &str = "item:track-test:0";

/// Nine points from straight down (above) to straight up (below), three
/// back from a marker one up, as a retail track runs; `falls` stores them
/// the way Halo 1 does (each orientation conjugated).
pub(super) fn invented(falls: bool) -> Track {
    let points = (0..9)
        .map(|i| {
            let r = (-90.0 + 22.5 * i as f32).to_radians();
            let mut p = Point::at_pitch([-3.0 * r.cos(), 0.0, 1.0 - 3.0 * r.sin()], r);
            if falls {
                p.orientation = jma::conj(p.orientation);
            }
            p
        })
        .collect();
    Track { flags: 0, points }
}

/// The local package `track-test`: item 0 the invented track
/// `camera\test`, item 1 the same stored as Halo 1 does, `camera\fallen`.
pub(super) fn package(dir: &Path) {
    std::fs::create_dir_all(dir.join("tags/camera")).unwrap();
    std::fs::write(
        dir.join("package.toml"),
        r#"[package]
format = 1
id = "track-test"
name = "Track test"

[[item]]
kind = "tag"
source = "tags/camera/test.trak.yaml"
tag = "camera\\test"

[[item]]
kind = "tag"
source = "tags/camera/fallen.trak.yaml"
tag = "camera\\fallen"
"#,
    )
    .unwrap();
    std::fs::write(dir.join("tags/camera/test.trak.yaml"), track::source_text(&invented(false))).unwrap();
    std::fs::write(dir.join("tags/camera/fallen.trak.yaml"), track::source_text(&invented(true))).unwrap();
}

/// An invented 16392 JMA at `path`: a root and its child `camera`,
/// `frames` frames from straight down to straight up, three world units
/// out, the rotations stored conjugated as before 16394.
pub(super) fn jma_file(path: &Path, frames: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut s = format!("16392\n{frames}\n30\n1\nunnamedActor\n2\n0\nroot\n1\n-1\ncamera\n-1\n-1\n");
    for f in 0..frames {
        let r = (-90.0 + 180.0 * f as f32 / (frames - 1) as f32).to_radians();
        let q = jma::conj(pitch_orientation(r));
        s.push_str("0 0 0\n0 0 0 1\n1\n");
        s.push_str(&format!("{} 0 {}\n{} {} {} {}\n1\n", -300.0 * r.cos(), 100.0 - 300.0 * r.sin(), q[0], q[1], q[2], q[3]));
    }
    std::fs::write(path, s).unwrap();
}

fn setup(name: &str) -> (Temp, App, Api) {
    let t = Temp::new(name);
    let app = app(&t);
    package(&t.path("data/packages/track-test"));
    (t, app, Api::new())
}

fn source(t: &Temp, file: &str) -> String {
    std::fs::read_to_string(t.path(&format!("data/packages/track-test/{file}"))).unwrap()
}

#[test]
fn read_gives_each_points_offset_and_pitch_with_the_check() {
    let (_t, mut app, mut api) = setup("ct-read");
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({"track": ITEM}));
    assert_eq!(v["track"], "trak:camera\\test");
    assert_eq!(v["editable"], true);
    assert_eq!(v["origin"]["kind"], "package");
    let points = v["points"].as_array().unwrap();
    assert_eq!(points.len(), 9);
    assert!((points[0]["pitch"].as_f64().unwrap() + 90.0).abs() < 1e-3);
    assert!((points[0]["position"][2].as_f64().unwrap() - 4.0).abs() < 1e-4);
    assert_eq!(v["check"]["ok"], true, "{}", v["check"]);
    // By its tag path too, through the package that adds it.
    let e = api.call(&mut app, m::CAMERA_TRACK_READ, json!({"track": "trak:camera\\absent"})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS, "{e}");
}

#[test]
fn set_writes_the_package_source_and_undo_takes_it_back() {
    let (t, mut app, mut api) = setup("ct-set");
    call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({"track": ITEM}));
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"point": {"index": 1, "position": [-0.6, 0.0, 2.1]}}));
    assert_eq!(v["points"][1]["position"], json!([-0.6f32, 0.0, 2.1f32]));
    assert!(source(&t, "tags/camera/test.trak.yaml").contains("\"control_points[1].position\": [-0.6, 0.0, 2.1]"));
    assert_eq!(v["editor"]["undo"], 1);
    // The count and the order the check enforces.
    let e = api.call(&mut app, m::CAMERA_TRACK_SET, json!({"remove": 0})).unwrap_err();
    assert!(e.message.contains("9 or more"), "{e}");
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"insert": {"after": 4}}));
    assert_eq!(v["points"].as_array().unwrap().len(), 10);
    assert_eq!(v["check"]["ok"], true, "{}", v["check"]);
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"undo": true}));
    assert_eq!(v["points"].as_array().unwrap().len(), 9);
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"undo": true}));
    assert_ne!(v["points"][1]["position"], json!([-0.6f32, 0.0, 2.1f32]));
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"redo": true}));
    assert_eq!(v["points"][1]["position"], json!([-0.6f32, 0.0, 2.1f32]));
    // One edit a call.
    let e = api.call(&mut app, m::CAMERA_TRACK_SET, json!({"remove": 1, "flip": true})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn a_new_track_from_a_falling_one_is_flipped_so_its_pitch_rises() {
    let (t, mut app, mut api) = setup("ct-new");
    let fallen = call(&mut api, &mut app, m::CAMERA_TRACK_CHECK, json!({"track": "item:track-test:1"}));
    assert_eq!(fallen["ok"], false);
    assert!(fallen["findings"].as_array().unwrap().iter().any(|f| f["code"] == "order"));
    let v = call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_NEW,
        json!({"path": "camera\\mine", "package": "track-test", "from": "item:track-test:1"}),
    );
    assert_eq!(v["seed"]["flipped"], true);
    assert_eq!(v["track"], "trak:camera\\mine");
    let asset = v["asset"].as_str().unwrap().to_owned();
    let read = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({"track": asset}));
    assert_eq!(read["check"]["ok"], true, "{}", read["check"]);
    assert!((read["points"][0]["pitch"].as_f64().unwrap() + 90.0).abs() < 1e-3);
    // Positions kept, point for point.
    let stored = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({"track": "item:track-test:1"}));
    assert_eq!(read["points"][0]["position"], stored["points"][0]["position"]);
    assert!(source(&t, "tags/camera/mine.trak.yaml").contains("op: add"));
    // Without `from` it starts from the default unit track, which this
    // data root does not have: refused, nothing written.
    let e = api.call(&mut app, m::CAMERA_TRACK_NEW, json!({"path": "camera\\other", "package": "track-test"})).unwrap_err();
    assert!(e.message.contains("default_unit_camera_track"), "{e}");
}

#[test]
fn import_writes_a_jmas_camera_frames_as_points() {
    let (t, mut app, mut api) = setup("ct-import");
    let file = t.path("cam.jma");
    jma_file(&file, 13);
    let v = call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_IMPORT,
        json!({"file": file.display().to_string(), "path": "camera\\imported", "package": "track-test"}),
    );
    assert_eq!(v["import"]["node"], "camera");
    assert_eq!(v["import"]["conjugated"], true);
    assert_eq!(v["import"]["reversed"], false);
    let read = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({"track": v["asset"]}));
    let points = read["points"].as_array().unwrap();
    assert_eq!(points.len(), 13);
    // 300 JMA units are three world units: straight down from 4 up.
    assert!((points[0]["position"][2].as_f64().unwrap() - 4.0).abs() < 1e-3, "{}", points[0]);
    assert_eq!(read["check"]["ok"], true, "{}", read["check"]);
    // Over an existing track, picking frames.
    let v = call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_IMPORT,
        json!({"file": file.display().to_string(), "track": ITEM, "frames": [0, 2, 4, 6, 8, 10, 12, 11, 9]}),
    );
    assert_eq!(v["import"]["frames"].as_array().unwrap().len(), 9);
    let check = call(&mut api, &mut app, m::CAMERA_TRACK_CHECK, json!({"track": ITEM}));
    assert_eq!(check["ok"], false, "the frames picked out of order fall at the end");
}

#[test]
fn assign_writes_an_edit_line_for_the_seat_and_refuses_a_failing_track() {
    let (t, mut app, mut api) = setup("ct-assign");
    let v = call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_ASSIGN,
        json!({"track": ITEM, "unit": "vehi:objects\\vehicles\\test\\test", "seat": 0, "map": "example", "package": "track-test"}),
    );
    assert_eq!(v["path"], "seats[0].camera_tracks[0].track");
    assert_eq!(v["value"], "trak:camera\\test");
    assert_eq!(v["slots_checked"], false);
    let edits = source(&t, "edits/example.yaml");
    assert!(edits.contains("seats[0].camera_tracks[0].track") && edits.contains("trak:camera"), "{edits}");
    let v = call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_ASSIGN,
        json!({"track": ITEM, "unit": "bipd:objects\\characters\\test", "map": "example", "package": "track-test"}),
    );
    assert_eq!(v["path"], "unit.camera_tracks[0].track");
    let e = api
        .call(
            &mut app,
            m::CAMERA_TRACK_ASSIGN,
            json!({"track": "item:track-test:1", "unit": "bipd:objects\\characters\\test", "map": "example", "package": "track-test"}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    assert!(e.message.contains("check"), "{e}");
    let e = api
        .call(
            &mut app,
            m::CAMERA_TRACK_ASSIGN,
            json!({"track": ITEM, "unit": "bipd:objects\\characters\\test", "seat": 0, "map": "example", "package": "track-test"}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
}

#[test]
fn select_and_scrub_share_the_editors_state() {
    let (_t, mut app, mut api) = setup("ct-select");
    let e = api.call(&mut app, m::CAMERA_TRACK_SCRUB, json!({"pitch": 0.0})).unwrap_err();
    assert_eq!(e.code, code::REFUSED);
    let v = call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_SELECT,
        json!({"track": ITEM, "point": 2, "anchor": {"position": [10.0, 0.0, 0.0], "yaw": 0.0}}),
    );
    assert_eq!(v["open"], ITEM);
    assert_eq!(v["selected"], 2);
    let s = call(&mut api, &mut app, m::CAMERA_TRACK_SCRUB, json!({"pitch": 0.0}));
    // Level: three back from the marker, one up.
    let at = s["world"]["position"].as_array().unwrap();
    assert!((at[0].as_f64().unwrap() - 7.0).abs() < 1e-3 && (at[2].as_f64().unwrap() - 1.0).abs() < 1e-3, "{s}");
    let s = call(&mut api, &mut app, m::CAMERA_TRACK_SCRUB, json!({"pitch": 200.0}));
    assert_eq!(s["pitch"], 90.0);
    let e = api.call(&mut app, m::CAMERA_TRACK_SELECT, json!({"point": 40})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    // The window's drag goes through the same state: one undo step.
    app.camera_track_gesture(3, [-2.0, 0.0, 2.0]);
    app.camera_track_gesture(3, [-2.5, 0.0, 2.5]);
    assert!(app.camera_track_in_gesture());
    app.camera_track_end_gesture();
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    assert_eq!(v["points"][3]["position"], json!([-2.5f32, 0.0, 2.5f32]));
    assert_eq!(v["editor"]["undo"], 1);
    assert_eq!(v["editor"]["selected"], 3);
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({"close": true}));
    assert_eq!(v["open"], Value::Null);
}

/// The World gizmo's drag is the shared camera keys' (`viewport::camera_keys`):
/// however many frames it moves, one undo step, written when it ends.
#[test]
fn the_shared_camera_keys_drag_is_one_undo_step_of_the_track() {
    use crate::app::camera_keys::CameraKeys;
    use crate::viewport::camera_track::TrackKey;
    use crate::viewport::cinematics::matrix;
    let (_t, mut app, mut api) = setup("ct-keys");
    call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_SELECT,
        json!({"track": ITEM, "point": 3, "anchor": {"position": [10.0, 0.0, 0.0], "yaw": 0.0}}),
    );
    let anchor = track::Anchor { position: [10.0, 0.0, 0.0], yaw: 0.0 };
    let point = track::with(|e| e.track.points[3].clone());
    let key = TrackKey { anchor, point, index: 3 };
    for to in [[8.0, 0.0, 2.0], [7.5, 0.0, 2.5]] {
        key.drag(&mut app, &matrix(to, [0.0; 3]));
        assert!(key.dragging(&app));
    }
    key.end(&mut app);
    assert!(!key.dragging(&app) && !app.camera_track_in_gesture());
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    assert_eq!(v["points"][3]["position"], json!([-2.5f32, 0.0, 2.5f32]));
    assert_eq!((v["editor"]["undo"].clone(), v["editor"]["redo"].clone()), (json!(1), json!(0)));
    // The one step takes the whole drag back.
    app.camera_track_step(true);
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    assert_eq!(v["points"][3]["position"], json!(key.point.position));
    assert_eq!((v["editor"]["undo"].clone(), v["editor"]["redo"].clone()), (json!(0), json!(1)));
}

#[test]
fn a_map_or_repository_track_is_read_only_here() {
    let (_t, mut app, mut api) = setup("ct-readonly");
    // No such track anywhere: named as a path.
    let e = api.call(&mut app, m::CAMERA_TRACK_SET, json!({"track": "camera\\nowhere", "flip": true})).unwrap_err();
    assert_eq!(e.code, code::INVALID_PARAMS);
    let e = api.call(&mut app, m::CAMERA_TRACK_READ, json!({"track": "weap:objects\\x"})).unwrap_err();
    assert!(e.message.contains("not a camera track"), "{e}");
}

#[test]
fn a_click_on_another_side_view_handle_selects_it_and_writes_nothing() {
    use crate::ui::camera_track::{SideView, side_hold, side_press, side_release};
    let (t, mut app, mut api) = setup("ct-side-click");
    call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({"track": ITEM, "point": 2}));
    let written = source(&t, "tags/camera/test.trak.yaml");
    let points = track::with(|e| e.track.points.clone());
    let view = SideView::fit(&points, [0.0, 0.0], 400.0);
    let b = view.to(points[5].position[0], points[5].position[2]);
    // Point 2 selected, a press on point 5 and a tremble short of a drag.
    let mut held = side_press(view, &points, [b[0] + 2.0, b[1]]).expect("point 5's handle");
    side_hold(&mut app, &mut held, [b[0] + 4.5, b[1] + 1.0]);
    side_release(&mut app, &held);
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    assert_eq!(v["editor"]["selected"], 5);
    assert_eq!(v["editor"]["undo"], 0, "a click is no edit");
    assert_eq!(v["points"][2]["position"], json!(points[2].position));
    assert_eq!(v["points"][5]["position"], json!(points[5].position));
    assert_eq!(source(&t, "tags/camera/test.trak.yaml"), written, "a click writes nothing");
    // A drag moves the point pressed, from where the pointer took it, and
    // nothing else: one undo step.
    let mut held = side_press(view, &points, [b[0] + 2.0, b[1]]).expect("point 5's handle");
    side_hold(&mut app, &mut held, [b[0] + 32.0, b[1]]);
    side_hold(&mut app, &mut held, [b[0] + 32.0, b[1] - 10.0]);
    side_release(&mut app, &held);
    let [f, u] = view.offset([b[0] + 30.0, b[1] - 10.0]);
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    let at = &v["points"][5]["position"];
    assert!((at[0].as_f64().unwrap() - f64::from(f)).abs() < 1e-4, "{at}");
    assert_eq!(at[1].as_f64().unwrap(), f64::from(points[5].position[1]));
    assert!((at[2].as_f64().unwrap() - f64::from(u)).abs() < 1e-4, "{at}");
    for i in (0..9).filter(|&i| i != 5) {
        assert_eq!(v["points"][i]["position"], json!(points[i].position), "point {i}");
    }
    assert_eq!(v["editor"]["undo"], 1);
    assert_ne!(source(&t, "tags/camera/test.trak.yaml"), written);
}

#[test]
fn another_track_opens_with_its_own_live_preview_and_anchor() {
    let (_t, mut app, mut api) = setup("ct-live");
    call(
        &mut api,
        &mut app,
        m::CAMERA_TRACK_SELECT,
        json!({"track": ITEM, "live": "camera\\test", "anchor": {"position": [1.0, 2.0, 3.0], "yaw": 0.5}}),
    );
    track::with(|e| e.said = Some("previewed on camera\\test: 0 rows refused".into()));
    // An edit of a track that is not open previews nothing onto the open one's.
    call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"track": "item:track-test:1", "flip": true}));
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({}));
    assert_eq!(v["said"], "previewed on camera\\test: 0 rows refused");
    // Opening the other: no live preview, no anchor, nothing said.
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({"track": "item:track-test:1"}));
    assert_eq!(v["open"], "item:track-test:1");
    assert_eq!(v["live"], Value::Null);
    assert_eq!(v["anchor"], Value::Null);
    assert_eq!(v["said"], Value::Null);
    call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"flip": true}));
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({}));
    assert_eq!(v["said"], Value::Null, "no preview without its own live choice");
    // Back to the first: its choices come back with it.
    let v = call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({"track": ITEM}));
    assert_eq!(v["live"], "camera\\test");
    assert_eq!(v["anchor"]["position"], json!([1.0, 2.0, 3.0]));
    assert_eq!(v["said"], Value::Null);
}

#[test]
fn undo_in_the_edit_menu_takes_the_camera_editors_step_while_its_tab_is_in_front() {
    let (_t, mut app, mut api) = setup("ct-undo");
    assert!(app.open_source_asset(ITEM, true));
    call(&mut api, &mut app, m::CAMERA_TRACK_SELECT, json!({"track": ITEM}));
    let before = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}))["points"][1]["position"].clone();
    call(&mut api, &mut app, m::CAMERA_TRACK_SET, json!({"point": {"index": 1, "position": [-0.6, 0.0, 2.1]}}));
    assert_eq!(app.edit_menu_text(true), "Undo in camera\\test");
    let v = call(&mut api, &mut app, m::DOC_UNDO, json!({}));
    assert_eq!(v["done"], true, "{v}");
    let read = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    assert_eq!(read["points"][1]["position"], before);
    assert_eq!((read["editor"]["undo"].clone(), read["editor"]["redo"].clone()), (json!(0), json!(1)));
    assert_eq!(app.edit_menu_text(false), "Redo in camera\\test");
    call(&mut api, &mut app, m::DOC_REDO, json!({}));
    let read = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    assert_eq!(read["points"][1]["position"], json!([-0.6f32, 0.0, 2.1f32]));
    // The editor's own button takes the same step.
    app.camera_track_step(true);
    let read = call(&mut api, &mut app, m::CAMERA_TRACK_READ, json!({}));
    assert_eq!(read["points"][1]["position"], before);
}
