//! The VR editor against the invented game: the Video settings read and set
//! as the game lists them, the stream's frames, the orbit, the weapon and
//! its grip, the key map (listen, bind, save) and the headset recording
//! (docs/apps/studio/vr-editor.md).
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::sim::SessionKind;
use agent_proto_vr::method;
use serde_json::{Value, json};
use studio_proto::method as m;

use super::testing::Temp;
use super::testing::fake::{Game, until};
use super::tests::paired_with;
use super::pair::Request;
use super::vr::VrOp;
use super::vr_bench::{Orbit, OrbitPatch, orbit_pose};
use super::vr_editor::{self, BINDINGS_SET};
use super::*;
use crate::api::Api;
use crate::app::App;

#[derive(Default)]
struct Fake {
    calls: Vec<(String, Value)>,
    /// What `vr.hands` answers, one entry a call, the last repeating.
    pads: Vec<Value>,
    fov: i64,
    on: bool,
}

type Shared = Arc<Mutex<Fake>>;

fn video_rows(fov: i64) -> Value {
    json!([
        {"key": "graphics.fov", "label": "Field of View", "help": "degrees", "apply": "live", "scope": "view",
         "kind": "int", "min": 60, "max": 110, "steps": [{"value": 70, "label": "70"}, {"value": 90, "label": "90"}, {"value": 110, "label": "110"}],
         "screen": "video", "order": 10, "value": fov, "running": fov, "pending": false},
        {"key": "graphics.lighting", "label": "Lighting", "help": "", "apply": "restart", "scope": "view",
         "kind": "choice", "choices": [{"value": 0, "name": "retail", "label": "Retail"}, {"value": 1, "name": "evolved", "label": "Evolved"}],
         "screen": "video", "order": 20, "value": 0, "running": 0, "pending": false},
    ])
}

fn write_png(path: &str) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), 2, 1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&[255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
}

fn install(game: &Game, fake: &Shared, with_bindings: bool) {
    let mut names = vec![
        "settings.list",
        "settings.set",
        "editor.pause_menu",
        "sim.give",
        method::VR_STREAM_START,
        method::VR_STREAM_STATUS,
        method::VR_CAPTURE,
        method::VR_HANDS,
        method::VR_RECORD_STATUS,
        method::VR_RECORD_SAVE,
        method::VR_RECORDINGS,
        method::VR_REPLAY,
        method::VR_REPLAY_STOP,
        agent_proto_render::method::RENDER_VIEW,
    ];
    if with_bindings {
        names.push(BINDINGS_SET);
    }
    for name in names {
        let fake = Arc::clone(fake);
        game.agent.add_method(name, Access::Act, move |params| {
            let mut f = fake.lock().unwrap();
            f.calls.push((name.to_owned(), params.clone()));
            Ok(match name {
                "settings.list" => json!({"settings": video_rows(f.fov)}),
                "settings.set" => {
                    let mut row = video_rows(f.fov)[0].clone();
                    if params["key"] == "graphics.fov" {
                        f.fov = params["value"].as_i64().unwrap();
                        row["value"] = json!(f.fov);
                    }
                    row["changed"] = json!(true);
                    row["said"] = json!("Field of View set");
                    row
                }
                method::VR_STREAM_START => {
                    f.on = true;
                    json!({"on": true, "port": 8771, "stereo": true, "lan": true, "pid": std::process::id(), "pose_held": false})
                }
                method::VR_STREAM_STATUS => json!({"on": f.on, "port": 8771, "stereo": true, "lan": true, "pid": std::process::id(), "pose_held": false}),
                method::VR_CAPTURE => {
                    let out = params["out"].as_str().unwrap().to_owned();
                    write_png(&out);
                    json!({"path": out, "size": [2, 1], "view": "eyes", "present": 1, "epoch": 1, "pose_id": 1})
                }
                method::VR_HANDS => {
                    let at = f.calls.iter().filter(|c| c.0 == method::VR_HANDS).count() - 1;
                    let pad = f.pads.get(at).or(f.pads.last()).cloned().unwrap_or(Value::Null);
                    json!({"live": true, "pad_live": !pad.is_null(), "pad": pad, "rumble": [0, 0]})
                }
                method::VR_RECORD_STATUS => json!({"recording": true, "samples": 600, "span_s": 30.0, "ring_s": 60.0, "tick": 9, "dir": "/c",
                    "replay": {"playing": false, "file": null, "posted": 0, "total": 0, "dropped": 0, "aim": {"n": 0, "mean_deg": 0.0, "max_deg": 0.0}, "samples": []}}),
                method::VR_RECORD_SAVE => json!({"name": params["name"], "path": "/c/walk.h2vr", "bytes": 9, "samples": 600, "span_s": 30.0}),
                method::VR_RECORDINGS => json!({"dir": "/c", "files": [{"name": "walk", "path": "/c/walk.h2vr", "bytes": 9, "samples": 600, "span_s": 30.0}]}),
                method::VR_REPLAY => json!({"file": params["file"], "samples": 600, "span_s": 30.0, "speed": params["speed"]}),
                method::VR_REPLAY_STOP => json!({"playing": false, "file": "walk", "posted": 600, "total": 600, "dropped": 0,
                    "aim": {"n": 2, "mean_deg": 0.5, "max_deg": 1.0}, "samples": []}),
                _ => json!({}),
            })
        });
    }
}

/// A game, an app, and a bench whose `content/vr` is a copy under a scratch directory.
fn setup(tag: &str, with_bindings: bool) -> (Temp, Game, App, Play, Shared, PathBuf) {
    let fake = Arc::new(Mutex::new(Fake { fov: 70, ..Default::default() }));
    let (t, game, app, mut play) = paired_with(tag, "example", SessionKind::Local, |g| install(g, &fake, with_bindings));
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr");
    let root = t.0.join("vr");
    std::fs::create_dir_all(root.join("grips")).unwrap();
    std::fs::copy(src.join("tuning.vr.yaml"), root.join("tuning.vr.yaml")).unwrap();
    std::fs::copy(src.join("grips/shotgun.grip.yaml"), root.join("grips/shotgun.grip.yaml")).unwrap();
    play.bench.root = Some(root.clone());
    (t, game, app, play, fake, root)
}

fn sent(fake: &Shared, name: &str) -> Vec<Value> {
    fake.lock().unwrap().calls.iter().filter(|c| c.0 == name).map(|c| c.1.clone()).collect()
}

fn ask(api: &mut Api, app: &mut App, method: &str, params: Value) {
    let reply = api.call(app, method, params).unwrap();
    assert_eq!(reply["requested"], true, "{method}");
}

#[test]
fn the_video_settings_are_read_on_pairing_and_a_set_comes_back_as_the_game_holds_it() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("vre-graphics", false);
    let mut api = Api::new();
    until(&mut play, &mut app, "the Video rows", |p, _| p.editor.graphics.rows.len() == 2);
    assert_eq!(sent(&fake, "settings.list"), [json!({"screen": "video"})], "the Video screen's rows, not every setting");
    ask(&mut api, &mut app, m::VR_EDITOR_GRAPHICS, json!({"key": "graphics.fov", "value": 90}));
    until(&mut play, &mut app, "the new value", |p, _| p.editor.graphics.rows[0].value == json!(90));
    assert_eq!(sent(&fake, "settings.set"), [json!({"key": "graphics.fov", "value": 90})]);
    assert_eq!(play.editor.line, "Field of View set");
    play.publish(&mut app);
    let status = api.call(&mut app, m::VR_EDITOR_STATUS, json!({})).unwrap();
    assert_eq!(status["graphics"]["rows"][0]["shown"], "90");
    assert_eq!(status["graphics"]["rows"][1]["kind"], "choice");
}

#[test]
fn the_pause_menu_is_asked_of_the_game_and_refused_with_no_game() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("vre-pause-menu", false);
    let mut api = Api::new();
    until(&mut play, &mut app, "the Video rows", |p, _| p.editor.graphics.rows.len() == 2);
    ask(&mut api, &mut app, m::VR_EDITOR_PAUSE_MENU, json!({}));
    until(&mut play, &mut app, "the game's answer", |p, _| p.editor.line.contains("pause menu"));
    assert_eq!(sent(&fake, "editor.pause_menu").len(), 1);
    assert!(!play.editor.error);
}

#[test]
fn a_setting_the_video_screen_does_not_hold_is_not_set_from_here() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("vre-gfx-refuse", false);
    until(&mut play, &mut app, "the Video rows", |p, _| p.editor.graphics.rows.len() == 2);
    play.request(Request::VrEditor(vr_editor::EditorOp::Graphics(Some(("game.sandbox".into(), json!("halo1"))))));
    until(&mut play, &mut app, "the refusal", |p, _| p.editor.line.contains("not a Video setting"));
    assert!(sent(&fake, "settings.set").is_empty());
    assert!(play.editor.error);
}

#[test]
fn the_stream_asks_for_a_frame_only_while_it_is_on_and_the_headset_service_is() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("vre-stream", false);
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_EDITOR_STREAM, json!({"on": true, "fps": 10}));
    for _ in 0..5 {
        play.update(&mut app);
    }
    assert!(sent(&fake, method::VR_CAPTURE).is_empty(), "the headset service is off");
    play.request(Request::Vr(VrOp::Enable { lan: true }));
    until(&mut play, &mut app, "the service on", |p, _| p.vr.on());
    ask(&mut api, &mut app, m::VR_EDITOR_STREAM, json!({"on": true, "fps": 10}));
    until(&mut play, &mut app, "three frames", |p, _| p.editor.stream.frames >= 3);
    let outs: Vec<_> = sent(&fake, method::VR_CAPTURE).iter().map(|c| c["out"].clone()).collect();
    assert!(outs.windows(2).all(|w| w[0] == w[1]), "one file, overwritten each frame: {outs:?}");
    assert_eq!(sent(&fake, method::VR_CAPTURE)[0]["view"], "eyes");
    assert_eq!(play.vr.shot.as_ref().map(|s| s.size), Some([2, 1]));
    ask(&mut api, &mut app, m::VR_EDITOR_STREAM, json!({"on": false}));
    play.update(&mut app);
    let n = sent(&fake, method::VR_CAPTURE).len();
    for _ in 0..5 {
        play.update(&mut app);
    }
    assert_eq!(sent(&fake, method::VR_CAPTURE).len(), n, "off asks for nothing");
    assert!(api.call(&mut app, m::VR_EDITOR_STREAM, json!({})).is_err());
}

#[test]
fn the_orbit_stands_the_camera_where_it_was_asked() {
    let at = [10.0, -4.0, 2.0];
    let o = Orbit::default().patched(&OrbitPatch { azimuth_deg: Some(90.0), distance_m: Some(4.0), height_m: Some(2.0) });
    let pose = orbit_pose(at, 0.0, &o);
    let (dx, dy) = (pose.eye[0] - at[0], pose.eye[1] - at[1]);
    assert!((dx.hypot(dy) * 3.048 - 4.0).abs() < 1e-3, "4 m away");
    assert!((dy.atan2(dx).to_degrees() - 90.0).abs() < 1e-3, "left of the facing");
    assert!((pose.eye[2] - at[2]) * 3.048 - 2.0 < 1e-3);
    let held = Orbit::default().patched(&OrbitPatch { azimuth_deg: Some(270.0), distance_m: Some(99.0), height_m: Some(-1.0) });
    assert_eq!((held.azimuth_deg, held.distance_m, held.height_m), (-90.0, 8.0, 0.2));
    assert_eq!(Orbit::default().patched(&OrbitPatch { azimuth_deg: Some(f32::NAN), ..Default::default() }), Orbit::default());
}

#[test]
fn an_orbit_change_sends_a_new_view_and_status_reads_it() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("vre-orbit", false);
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_EDITOR_ORBIT, json!({"on": true}));
    until(&mut play, &mut app, "the first view", |_, _| !sent(&fake, agent_proto_render::method::RENDER_VIEW).is_empty());
    ask(&mut api, &mut app, m::VR_EDITOR_ORBIT, json!({"azimuth_deg": -90, "distance_m": 3}));
    until(&mut play, &mut app, "a second view", |_, _| sent(&fake, agent_proto_render::method::RENDER_VIEW).len() >= 2);
    let views = sent(&fake, agent_proto_render::method::RENDER_VIEW);
    assert_ne!(views[0]["eye"], views[1]["eye"]);
    play.publish(&mut app);
    let s = api.call(&mut app, m::VR_EDITOR_STATUS, json!({})).unwrap();
    assert_eq!(s["orbit"], json!({"azimuth_deg": -90.0, "distance_m": 3.0, "height_m": 1.5}));
    assert_eq!(s["mirror"], true);
}

#[test]
fn a_weapon_is_given_and_its_grip_opens_for_the_hold_edit() {
    let (_t, _game, mut app, mut play, fake, root) = setup("vre-weapon", false);
    let mut api = Api::new();
    play.publish(&mut app);
    play.update(&mut app);
    ask(&mut api, &mut app, m::VR_EDITOR_WEAPON, json!({"weapon": "shotgun"}));
    until(&mut play, &mut app, "the grip open", |p, _| p.grip.is_open());
    assert_eq!(play.grip.path().map(PathBuf::from), Some(root.join("grips/shotgun.grip.yaml")));
    until(&mut play, &mut app, "the weapon given", |_, _| !sent(&fake, "sim.give").is_empty());
    // The grip tag's own edit path: a drag moves the contact, a save writes the same file.
    let at = play.grip.contact();
    play.grip_drag(&mut app, [at[0] + 0.001, at[1], at[2]]);
    play.grip_end_drag(&mut app);
    play.grip_save().unwrap();
    let text = std::fs::read_to_string(root.join("grips/shotgun.grip.yaml")).unwrap();
    assert!(workspace::vr_grip::parse(&text).is_ok());
    assert!(api.call(&mut app, m::VR_EDITOR_WEAPON, json!({})).is_err(), "a weapon is required");
    play.request(Request::VrEditor(vr_editor::EditorOp::Weapon("nope".into())));
    until(&mut play, &mut app, "the refusal", |p, _| p.editor.line.contains("no weapon"));
}

#[test]
fn a_slot_listens_for_the_next_press_and_takes_that_input() {
    let (_t, _game, mut app, mut play, fake, root) = setup("vre-keys", true);
    let mut api = Api::new();
    play.publish(&mut app);
    play.update(&mut app);
    // A is already down when listening begins: it counts after a release.
    fake.lock().unwrap().pads = vec![json!({"b": 1}), json!({"b": 1}), json!({"b": 0}), json!({"b": 4})];
    ask(&mut api, &mut app, m::VR_EDITOR_KEYS, json!({"op": "listen", "slot": "jump"}));
    until(&mut play, &mut app, "jump on X", |p, _| p.editor.keys.map.get("jump") == Some("x"));
    assert_eq!(play.editor.keys.map.get("flashlight"), Some("a"), "the slot that held X took A");
    assert!(play.editor.keys.listening.is_none());
    assert!(play.editor.keys.dirty());
    until(&mut play, &mut app, "the game was told", |_, _| !sent(&fake, BINDINGS_SET).is_empty());
    assert_eq!(sent(&fake, BINDINGS_SET)[0]["bindings"]["jump"], "x");
    ask(&mut api, &mut app, m::VR_EDITOR_KEYS, json!({"op": "save"}));
    until(&mut play, &mut app, "saved", |p, _| !p.editor.keys.dirty());
    let file = std::fs::read_to_string(root.join("bindings.yaml")).unwrap();
    assert!(file.contains("  jump: x") && file.contains("  flashlight: a"), "{file}");
    ask(&mut api, &mut app, m::VR_EDITOR_KEYS, json!({"op": "reset"}));
    until(&mut play, &mut app, "every key back", |p, _| p.editor.keys.map.is_factory());
    play.publish(&mut app);
    let s = api.call(&mut app, m::VR_EDITOR_STATUS, json!({})).unwrap();
    assert_eq!(s["keys"]["rows"][0]["slot"], "jump");
    assert_eq!(s["keys"]["rows"][0]["input"], "a");
}

#[test]
fn a_game_without_the_binding_method_is_named_and_the_map_still_saves() {
    let (_t, _game, mut app, mut play, _fake, root) = setup("vre-keys-seam", false);
    let mut api = Api::new();
    play.publish(&mut app);
    play.update(&mut app);
    ask(&mut api, &mut app, m::VR_EDITOR_KEYS, json!({"op": "bind", "slot": "fire", "input": "left_grip"}));
    until(&mut play, &mut app, "the slot moved", |p, _| p.editor.keys.applied.is_some());
    assert_eq!(play.editor.keys.applied, Some(false));
    assert!(play.editor.line.contains("does not take a key map live"), "{}", play.editor.line);
    ask(&mut api, &mut app, m::VR_EDITOR_KEYS, json!({"op": "save"}));
    until(&mut play, &mut app, "the file written", |_, _| root.join("bindings.yaml").is_file());
    assert!(api.call(&mut app, m::VR_EDITOR_KEYS, json!({"op": "bind", "slot": "fire"})).is_err());
    assert!(api.call(&mut app, m::VR_EDITOR_KEYS, json!({"op": "jump"})).is_err());
}

#[test]
fn the_ring_is_saved_listed_and_replayed() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("vre-record", false);
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_EDITOR_RECORD, json!({"op": "status"}));
    until(&mut play, &mut app, "the ring read", |p, _| p.editor.record.status.is_some());
    ask(&mut api, &mut app, m::VR_EDITOR_RECORD, json!({"op": "save", "name": "walk"}));
    until(&mut play, &mut app, "saved and listed", |p, _| p.editor.record.last.is_some() && !p.vr.recordings.is_empty());
    assert_eq!(sent(&fake, method::VR_RECORD_SAVE), [json!({"name": "walk"})]);
    assert_eq!(play.vr.picked.as_deref(), Some("walk"));
    ask(&mut api, &mut app, m::VR_EDITOR_RECORD, json!({"op": "replay", "speed": 2}));
    until(&mut play, &mut app, "replaying", |p, _| p.bench.playing);
    assert_eq!(sent(&fake, method::VR_REPLAY)[0]["file"], "walk");
    ask(&mut api, &mut app, m::VR_EDITOR_RECORD, json!({"op": "stop"}));
    until(&mut play, &mut app, "stopped", |p, _| !p.bench.playing);
    assert!(api.call(&mut app, m::VR_EDITOR_RECORD, json!({"op": "wind"})).is_err());
}

#[test]
fn the_controls_that_need_a_game_are_refused_with_none() {
    let mut app = App::new();
    let mut play = Play::new();
    play.update(&mut app);
    let mut api = Api::new();
    for (method, params) in [
        (m::VR_EDITOR_GRAPHICS, json!({})),
        (m::VR_EDITOR_PAUSE_MENU, json!({})),
        (m::VR_EDITOR_STREAM, json!({"on": true})),
        (m::VR_EDITOR_ORBIT, json!({"on": true})),
        (m::VR_EDITOR_WEAPON, json!({"weapon": "shotgun"})),
        (m::VR_EDITOR_RECORD, json!({"op": "save"})),
        (m::VR_EDITOR_KEYS, json!({"op": "listen", "slot": "jump"})),
    ] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert!(e.message.contains("no game") || e.message.contains("pairing runs"), "{method}: {}", e.message);
    }
}
