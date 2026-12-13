//! The VR section against the invented game: enable and disable keep the
//! process and the map, a synthetic pose is one `vr.pose.set`, a held pose
//! that goes away is named released
//! (docs/apps/studio/game-view.md, "Enable VR").
#![cfg(unix)]

use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::sim::SessionKind;
use agent_proto_vr::{VrStreamStatus, method};
use serde_json::{Value, json};

use super::pair::Request;
use super::testing::Temp;
use super::testing::fake::{Game, until};
use super::tests::paired_with;
use super::vr::{Pose, VrOp, head_quat, pose_params};
use super::*;
use crate::app::App;

#[derive(Default)]
struct Fake {
    status: VrStreamStatus,
    calls: Vec<(String, Value)>,
}

type Shared = Arc<Mutex<Fake>>;

fn install(game: &Game, fake: &Shared) {
    for name in [
        method::VR_STREAM_START,
        method::VR_STREAM_STATUS,
        method::VR_STREAM_STOP,
        method::VR_POSE_SET,
        method::VR_RECORDINGS,
        method::VR_REPLAY,
        method::VR_REPLAY_STOP,
        method::VR_CAPTURE,
    ] {
        let fake = Arc::clone(fake);
        game.agent.add_method(name, Access::Act, move |params| {
            let mut f = fake.lock().unwrap();
            f.calls.push((name.to_owned(), params.clone()));
            f.status.pid = std::process::id();
            match name {
                method::VR_STREAM_START => {
                    f.status.on = true;
                    f.status.port = Some(8771);
                    f.status.stereo = true;
                    f.status.lan = params["lan"] == true;
                }
                method::VR_STREAM_STOP => {
                    f.status = VrStreamStatus {
                        pid: f.status.pid,
                        ..Default::default()
                    }
                }
                method::VR_POSE_SET => {
                    f.status.pose_held = true;
                    return Ok(json!({"took": true, "epoch": 1, "id": 1}));
                }
                method::VR_RECORDINGS => {
                    return Ok(json!({"dir": "/cache/vr-recordings", "files": [
                        {"name": "session-2", "path": "/cache/vr-recordings/session-2.h2vr", "bytes": 10, "samples": 3, "span_s": 1.5},
                        {"name": "session-1", "path": "/cache/vr-recordings/session-1.h2vr", "bytes": 10, "samples": 2, "span_s": 0.5},
                    ]}));
                }
                method::VR_REPLAY => {
                    return Ok(json!({"file": params["file"], "samples": 3, "span_s": 1.5, "speed": 1.0}));
                }
                method::VR_CAPTURE => {
                    // A two pixel picture where the capture was asked to put it.
                    let out = params["out"].as_str().unwrap_or_default().to_owned();
                    let mut png = Vec::new();
                    {
                        let mut enc = png::Encoder::new(&mut png, 2, 1);
                        enc.set_color(png::ColorType::Rgba);
                        enc.set_depth(png::BitDepth::Eight);
                        let mut w = enc.write_header().unwrap();
                        w.write_image_data(&[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
                    }
                    std::fs::write(&out, png).unwrap();
                    return Ok(json!({"path": out, "size": [2, 1], "view": params["view"], "present": 1,
                        "epoch": 1, "pose_id": 5, "fov_deg": params["fov_deg"], "projection": params["projection"]}));
                }
                method::VR_REPLAY_STOP => {
                    return Ok(json!({"playing": false, "file": "session-2", "posted": 3, "total": 3,
                        "dropped": 0, "aim": {"n": 2, "mean_deg": 0.5, "max_deg": 1.0}, "samples": []}));
                }
                _ => {}
            }
            Ok(serde_json::to_value(&f.status).unwrap())
        });
    }
}

fn setup(tag: &str) -> (Temp, Game, App, Play, Shared) {
    let fake = Shared::default();
    let (t, game, app, play) =
        paired_with(tag, "example", SessionKind::Local, |g| install(g, &fake));
    (t, game, app, play, fake)
}

fn names(fake: &Shared) -> Vec<String> {
    fake.lock()
        .unwrap()
        .calls
        .iter()
        .map(|c| c.0.clone())
        .collect()
}

#[test]
fn game_vr_enable_uses_the_connected_game_while_its_tag_index_is_pending() {
    let (_t, _game, mut app, mut play, fake) = setup("vr-edit-index");
    play.edit_map(&mut app, Ok(json!({"epoch":1, "checksum":0})));
    play.publish(&mut app);
    let mut api = crate::api::Api::new();
    let status = api.call(&mut app, studio_proto::method::GAME_STATUS, json!({})).unwrap();
    assert_eq!(status["state"], "connected");
    assert_eq!(status["matches"], "same");
    assert_eq!(status["link"]["state"], "blocked");
    assert_eq!(status["link"]["why"], "waiting for the game's editable tag index");
    let reply = api.call(&mut app, studio_proto::method::GAME_VR,
        json!({"op":"enable", "lan":true})).unwrap();
    assert_eq!(reply["requested"], true);
    until(&mut play, &mut app, "the connected game's VR service", |p, _| p.vr.on());
    assert!(names(&fake).contains(&method::VR_STREAM_START.to_owned()));
}

#[test]
fn enable_and_disable_keep_the_process_and_the_map() {
    let (_t, _game, mut app, mut play, fake) = setup("vr-enable");
    let map = play.map().map(str::to_owned);
    let pid = play.paired_pid;
    for round in 0..2 {
        play.request(Request::Vr(VrOp::Enable { lan: true }));
        until(&mut play, &mut app, "the service on", |p, _| p.vr.on());
        let s = play.vr.status.clone().unwrap();
        assert_eq!(
            (s.port, s.stereo, s.pid),
            (Some(8771), true, std::process::id()),
            "round {round}"
        );
        assert!(play.vr.line.contains("no restart"), "{}", play.vr.line);
        assert_eq!(play.vr.usb, "LAN route: no USB mapping made");
        play.request(Request::Vr(VrOp::Disable));
        until(&mut play, &mut app, "the service off", |p, _| {
            p.vr.status.as_ref().is_some_and(|s| !s.on)
        });
        assert!(play.vr.line.contains("released"), "{}", play.vr.line);
        assert!(play.is_paired(), "still paired to the same game");
        assert_eq!(
            (play.map().map(str::to_owned), play.paired_pid),
            (map.clone(), pid)
        );
    }
    let n = names(&fake);
    assert_eq!(
        n.iter().filter(|m| *m == method::VR_STREAM_START).count(),
        2
    );
    assert_eq!(n.iter().filter(|m| *m == method::VR_STREAM_STOP).count(), 2);
}

#[test]
fn a_synthetic_pose_is_one_pose_set_with_the_head_and_both_hands() {
    let (_t, _game, mut app, mut play, fake) = setup("vr-pose");
    play.request(Request::Vr(VrOp::Enable { lan: true }));
    until(&mut play, &mut app, "the service on", |p, _| p.vr.on());
    play.request(Request::Vr(VrOp::Pose {
        yaw_deg: 90.0,
        pitch_deg: 0.0,
        head: [0.0, 1.7, 0.0],
        hands: true,
    }));
    until(&mut play, &mut app, "the pose sent", |p, _| {
        p.vr.line.starts_with("Pose sent")
    });
    let sent = fake
        .lock()
        .unwrap()
        .calls
        .iter()
        .find(|c| c.0 == method::VR_POSE_SET)
        .cloned()
        .unwrap();
    let want = serde_json::to_value(pose_params(Pose {
        yaw_deg: 90.0,
        pitch_deg: 0.0,
        head: [0.0, 1.7, 0.0],
        hands: true,
    }))
    .unwrap();
    assert_eq!(sent.1, want);
    assert!((sent.1["head"]["p"][1].as_f64().unwrap() - 1.7).abs() < 1e-5);
    assert_eq!(sent.1["hands"].as_array().map(Vec::len), Some(2));
    // A quarter turn left about up: y = w = sin 45 degrees.
    let q = head_quat(90.0, 0.0);
    assert!(
        (q[1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5 && (q[3] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5,
        "{q:?}"
    );
}

#[test]
fn a_wide_shot_is_one_wide_capture_and_the_panel_names_its_lens() {
    let (_t, _game, mut app, mut play, fake) = setup("vr-wide");
    let mut api = crate::api::Api::new();
    let gv = studio_proto::method::GAME_VR;
    // The API's own defaults: a 150 degree fisheye, level, no HUD.
    api.call(&mut app, gv, json!({"op": "capture", "view": "wide"})).unwrap();
    until(&mut play, &mut app, "the wide shot shown", |p, _| p.vr.shot.is_some());
    let sent = fake.lock().unwrap().calls.iter().find(|c| c.0 == method::VR_CAPTURE).cloned().unwrap().1;
    assert_eq!((sent["view"].as_str(), sent["projection"].as_str(), sent["size"].clone()), (Some("wide"), Some("fisheye"), json!([2560, 1440])));
    assert_eq!((sent["fov_deg"].as_f64(), sent["level"].as_bool(), sent["hud"].as_bool()), (Some(150.0), Some(true), Some(false)));
    assert!(sent["out"].as_str().unwrap().contains("studio-vr-wide"), "{sent}");
    assert!(sent.get("max_px").is_none_or(Value::is_null), "{sent}");
    let shot = play.vr.shot.as_ref().unwrap();
    assert_eq!((shot.size, shot.view.as_str()), ([2, 1], "wide (fisheye 150 deg)"));
    // Named settings go through; one the game would refuse is refused here.
    api.call(&mut app, gv, json!({"op": "capture", "view": "wide", "projection": "panini", "fov_deg": 120, "size": [1920, 1080], "level": false, "hud": true})).unwrap();
    until(&mut play, &mut app, "the second shot shown", |p, _| p.vr.shot.as_ref().is_some_and(|s| s.rev == 2));
    let calls = fake.lock().unwrap().calls.clone();
    let second = &calls.iter().filter(|c| c.0 == method::VR_CAPTURE).nth(1).unwrap().1;
    assert_eq!((second["projection"].as_str(), second["fov_deg"].as_f64(), second["level"].as_bool(), second["hud"].as_bool()), (Some("panini"), Some(120.0), Some(false), Some(true)));
    let err = api.call(&mut app, gv, json!({"op": "capture", "view": "wide", "projection": "panini", "fov_deg": 180})).unwrap_err();
    assert!(err.message.contains("panini"), "{}", err.message);
    // An eye view carries none of it.
    api.call(&mut app, gv, json!({"op": "capture", "view": "left"})).unwrap();
    until(&mut play, &mut app, "the eye shot shown", |p, _| p.vr.shot.as_ref().is_some_and(|s| s.rev == 3));
    let calls = fake.lock().unwrap().calls.clone();
    let eye = &calls.iter().filter(|c| c.0 == method::VR_CAPTURE).nth(2).unwrap().1;
    assert!(eye["fov_deg"].is_null() && eye["size"].is_null(), "{eye}");
}

#[test]
fn replay_forwards_the_recordings_the_pick_and_the_stop_to_the_game() {
    let (_t, _game, mut app, mut play, fake) = setup("vr-replay");
    let mut api = crate::api::Api::new();
    let gv = studio_proto::method::GAME_VR;
    api.call(&mut app, gv, json!({"op": "recordings"})).unwrap();
    until(&mut play, &mut app, "the recordings listed", |p, _| p.vr.recordings.len() == 2);
    assert_eq!(play.vr.picked.as_deref(), Some("session-2"), "the newest is picked");
    api.call(&mut app, gv, json!({"op": "replay", "file": "session-1"})).unwrap();
    until(&mut play, &mut app, "the replay started", |p, _| p.vr.line.starts_with("Replaying session-1"));
    api.call(&mut app, gv, json!({"op": "replay_stop"})).unwrap();
    until(&mut play, &mut app, "the replay stopped", |p, _| p.vr.replay.is_some());
    assert_eq!(play.vr.replay.as_ref().map(|r| (r.posted, r.aim.n)), Some((3, 2)));
    let calls = fake.lock().unwrap().calls.clone();
    let replay = calls.iter().find(|c| c.0 == method::VR_REPLAY).unwrap();
    assert_eq!(replay.1["file"], "session-1");
    let sent: Vec<_> = names(&fake)
        .into_iter()
        .filter(|n| [method::VR_RECORDINGS, method::VR_REPLAY, method::VR_REPLAY_STOP].contains(&n.as_str()))
        .collect();
    assert_eq!(sent, [method::VR_RECORDINGS, method::VR_REPLAY, method::VR_REPLAY_STOP]);
}

#[test]
fn a_headset_pose_that_goes_away_is_named_released() {
    let (_t, _game, mut app, mut play, fake) = setup("vr-cable");
    play.request(Request::Vr(VrOp::Enable { lan: true }));
    until(&mut play, &mut app, "the service on", |p, _| p.vr.on());
    fake.lock().unwrap().status.pose_held = true;
    until(&mut play, &mut app, "the headset's pose seen", |p, _| {
        p.vr.status.as_ref().is_some_and(|s| s.pose_held)
    });
    // The cable goes: the game side releases the pose, the section says so.
    fake.lock().unwrap().status.pose_held = false;
    until(&mut play, &mut app, "the release named", |p, _| {
        p.vr.line.contains("released")
    });
    assert!(play.vr.error);
    assert!(
        play.vr.on(),
        "the service stays open for the headset to return"
    );
}

#[test]
fn the_performance_window_fills_only_while_watched_and_game_vr_perf_reads_it() {
    let (_t, _game, mut app, mut play, fake) = setup("vr-perf");
    play.request(Request::Vr(VrOp::Enable { lan: true }));
    until(&mut play, &mut app, "the service on", |p, _| p.vr.on());
    {
        let mut f = fake.lock().unwrap();
        f.status.perf.frames.stream_fps = Some(71.5);
        f.status.timing.encode.p50 = Some(9.0);
    }
    // Closed: polls come, nothing is kept.
    until(&mut play, &mut app, "a poll with the figure", |p, _| {
        p.vr.status.as_ref().is_some_and(|s| s.perf.frames.stream_fps == Some(71.5))
    });
    assert!(play.vr.perf.is_empty());
    // An agent's read arms it.
    play.publish(&mut app);
    let mut api = crate::api::Api::new();
    let first = api.call(&mut app, studio_proto::method::GAME_VR, json!({"op": "perf"})).unwrap();
    assert_eq!(first["samples"], 0);
    until(&mut play, &mut app, "samples kept", |p, _| p.vr.perf.len() >= 2);
    play.publish(&mut app);
    let view = api.call(&mut app, studio_proto::method::GAME_VR, json!({"op": "perf"})).unwrap();
    assert_eq!(view["series"]["stream_fps"][0], 71.5);
    assert_eq!(view["bottleneck"]["stage"], "encode");
    assert_eq!(view["window_s"], 60);
}

#[test]
fn losing_the_session_forgets_the_service_and_says_why() {
    let (_t, _game, mut app, mut play, _fake) = setup("vr-lost");
    play.request(Request::Vr(VrOp::Enable { lan: true }));
    until(&mut play, &mut app, "the service on", |p, _| p.vr.on());
    play.disconnect(&mut app);
    play.update(&mut app);
    assert!(play.vr.status.is_none());
    assert!(play.vr.line.contains("session ended"), "{}", play.vr.line);
}

#[test]
fn lab_viewers_get_an_immediate_refusal_for_writes_and_can_still_capture() {
    let (_t, _game, mut app, _play, _fake) = setup("vr-lab-read");
    Arc::make_mut(app.pairing.link.as_mut().unwrap()).lab_read_only = true;
    let mut api = crate::api::Api::new();
    let gv = studio_proto::method::GAME_VR;
    let before = app.pairing.requests.len();
    for op in ["enable", "disable", "pose", "replay", "replay_stop"] {
        let err = api.call(&mut app, gv, json!({"op":op, "file":"sample.h2vr"})).unwrap_err();
        assert_eq!(err.code, studio_proto::code::REFUSED);
        assert!(err.message.contains("Allow player controls"));
    }
    assert_eq!(app.pairing.requests.len(), before);
    for op in ["capture", "recordings", "perf", "status"] {
        api.call(&mut app, gv, json!({"op":op})).unwrap();
    }
}

#[test]
fn without_a_game_a_request_is_refused_by_name() {
    let mut app = App::new();
    let mut play = Play::new();
    play.vr_request(&mut app, VrOp::Enable { lan: false });
    assert_eq!(play.vr.line, "VR: not paired");
    assert!(play.vr.error);
}

#[test]
fn adb_missing_is_a_named_refusal() {
    // A PATH with no adb in it.
    let dir = Temp::new("vr-no-adb");
    let was = std::env::var_os("PATH");
    // SAFETY: tests of this module do not run adb concurrently with this one's PATH.
    unsafe { std::env::set_var("PATH", &dir.0) };
    let why = super::vr::find_adb();
    if let Some(p) = was {
        unsafe { std::env::set_var("PATH", p) };
    }
    assert!(why.unwrap_err().contains("adb is not on the PATH"));
}

#[test]
fn quest_apps_can_be_checked_without_a_game_but_never_through_lab() {
    let mut app = App::new();
    let play = Play::new();
    play.publish(&mut app);
    let mut api = crate::api::Api::new();
    let method = studio_proto::method::GAME_VR;
    let status = api.call(&mut app, method, json!({"op": "status"})).unwrap();
    assert_eq!(status["quest"]["state"], "idle");
    let editor = api.call(&mut app, studio_proto::method::VR_EDITOR_STATUS, json!({})).unwrap();
    assert_eq!(editor["vr"]["quest"], status["quest"]);
    assert!(app.pairing.requests.is_empty());
    let check = json!({"op": "check_quest"});
    let reply = api.call(&mut app, method, check.clone()).unwrap();
    assert_eq!(reply["requested"], true);
    // Read the queued request without ever touching a real USB device.
    assert_eq!(app.pairing.requests.pop(), Some(Request::Vr(VrOp::CheckQuest)));
    Arc::make_mut(app.pairing.link.as_mut().unwrap()).over_lab = true;
    let error = api.call(&mut app, method, check).unwrap_err();
    assert_eq!(error.code, studio_proto::code::REFUSED);
    assert!(error.message.contains("local USB"));
    assert!(app.pairing.requests.is_empty());
}
