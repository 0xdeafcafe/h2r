//! The VR bench against the invented game: a weapon given, the mirror camera,
//! the replay, the hold sent as the whole tuning, A/B, the saved item and the
//! verdict lines (docs/apps/studio/game-view.md, "VR bench").
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent::Access;
use agent_proto::sim::SessionKind;
use agent_proto_vr::method;
use serde_json::{Value, json};
use studio_proto::method as m;

use super::testing::Temp;
use super::testing::fake::{Game, PLAYER_AT, until};
use super::tests::paired_with;
use super::vr_bench::{Class, mirror_pose, read_weapons};
use super::*;
use crate::api::Api;
use crate::app::App;

const TUNING: &str = include_str!("../../../../../content/vr/tuning.vr.yaml");

struct Fake {
    tuning: Value,
    calls: Vec<(String, Value)>,
}

type Shared = Arc<Mutex<Fake>>;

fn install(game: &Game, fake: &Shared) {
    for name in [
        "sim.give",
        method::VR_TUNING,
        method::VR_TUNING_SET,
        agent_proto_render::method::RENDER_VIEW,
        method::VR_RECORDINGS,
        method::VR_REPLAY,
        method::VR_REPLAY_STOP,
    ] {
        let fake = Arc::clone(fake);
        game.agent.add_method(name, Access::Act, move |params| {
            let mut f = fake.lock().unwrap();
            f.calls.push((name.to_owned(), params.clone()));
            Ok(match name {
                method::VR_TUNING => json!({"tuning": f.tuning, "defaults": true}),
                method::VR_TUNING_SET => {
                    f.tuning = params["tuning"].clone();
                    json!({"tuning": f.tuning, "defaults": false})
                }
                method::VR_RECORDINGS => json!({"dir": "/c", "files": [
                    {"name": "session-2", "path": "/c/session-2.h2vr", "bytes": 1, "samples": 3, "span_s": 1.5}]}),
                method::VR_REPLAY => json!({"file": params["file"], "samples": 3, "span_s": 1.5, "speed": params["speed"]}),
                method::VR_REPLAY_STOP => json!({"playing": false, "file": "session-2", "posted": 3, "total": 3,
                    "dropped": 0, "aim": {"n": 2, "mean_deg": 0.5, "max_deg": 1.0}, "samples": []}),
                _ => json!({}),
            })
        });
    }
}

fn hold_tuning() -> Value {
    json!({
        "format": 1,
        "hand_aim": {"fore_grip_in_m": 0.08, "fore_grip_out_m": 0.16, "min_cutoff": 2.0, "beta": 3.0},
        "arm_ik": {"shoulder_in_head": [-0.03, 0.065, -0.085]},
        "snap": {"cone_deg": 6.0},
    })
}

/// A game, an app and a bench whose files are under a scratch directory.
fn setup(tag: &str) -> (Temp, Game, App, Play, Shared, PathBuf) {
    let fake = Arc::new(Mutex::new(Fake { tuning: hold_tuning(), calls: Vec::new() }));
    let (t, game, app, mut play) = paired_with(tag, "example", SessionKind::Local, |g| install(g, &fake));
    let root = t.0.join("vr");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("tuning.vr.yaml"), TUNING).unwrap();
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
fn the_weapon_list_is_the_grips_of_content_vr_with_their_class() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr");
    let weapons = read_weapons(&root);
    let class = |n: &str| weapons.iter().find(|w| w.name == n).map(|w| w.class);
    assert_eq!(class("magnum"), Some(Class::OneHand));
    assert_eq!(class("shotgun"), Some(Class::TwoHand));
    assert_eq!(class("rocket_launcher"), Some(Class::Shoulder));
    assert!(weapons.iter().any(|w| w.name == "shotgun" && w.tag == "objects\\weapons\\rifle\\shotgun\\shotgun"));
}

#[test]
fn the_mirror_stands_2_5_m_front_left_and_looks_at_the_player() {
    let at = [10.0, -4.0, 2.0];
    for yaw in [0.0_f32, 1.0, -2.5] {
        let pose = mirror_pose(at, yaw);
        let (dx, dy) = (pose.eye[0] - at[0], pose.eye[1] - at[1]);
        assert!((dx.hypot(dy) * 3.048 - 2.5).abs() < 1e-3, "2.5 m away");
        let off = (dy.atan2(dx) - yaw).to_degrees();
        assert!((off - 35.0).abs() < 1e-3, "front-left of the facing: {off}");
        let (fx, fy) = (pose.yaw.cos(), pose.yaw.sin());
        assert!(fx * -dx + fy * -dy > 0.0, "looks back at the player");
        assert!(pose.pitch < 0.0, "from above the chest");
    }
}

#[test]
fn the_mirror_follows_the_player_and_off_resets_the_view() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("bench-mirror");
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_BENCH_MIRROR, json!({"on": true}));
    until(&mut play, &mut app, "the mirror view sent", |_, _| !sent(&fake, agent_proto_render::method::RENDER_VIEW).is_empty());
    let view = sent(&fake, agent_proto_render::method::RENDER_VIEW)[0].clone();
    let (player, unit) = app.pairing.player().unwrap();
    let _ = player;
    assert_eq!(unit.position, PLAYER_AT);
    let eye: Vec<f64> = view["eye"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    assert!((eye[0] - f64::from(PLAYER_AT[0])).hypot(eye[1] - f64::from(PLAYER_AT[1])) * 3.048 - 2.5 < 1e-3);
    assert!(view["fov"].as_f64().is_some());
    play.publish(&mut app);
    assert_eq!(api.call(&mut app, m::VR_BENCH_STATUS, json!({})).unwrap()["mirror"], true);
    ask(&mut api, &mut app, m::VR_BENCH_MIRROR, json!({"on": false}));
    until(&mut play, &mut app, "the view reset", |_, _| sent(&fake, agent_proto_render::method::RENDER_VIEW).contains(&json!({"reset": true})));
    play.publish(&mut app);
    assert_eq!(api.call(&mut app, m::VR_BENCH_STATUS, json!({})).unwrap()["mirror"], false);
}

#[test]
fn a_given_weapon_sends_its_class_hold_as_the_whole_tuning() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("bench-give");
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_BENCH_GIVE, json!({"weapon": "shotgun"}));
    until(&mut play, &mut app, "the hold sent", |_, _| !sent(&fake, method::VR_TUNING_SET).is_empty());
    assert_eq!(
        sent(&fake, "sim.give"),
        [json!({"player": "player.0", "weapon": "objects\\weapons\\rifle\\shotgun\\shotgun"})]
    );
    let set = &sent(&fake, method::VR_TUNING_SET)[0]["tuning"];
    assert_eq!(set["snap"]["cone_deg"], 6.0, "what the bench does not own is the game's own");
    assert_eq!(set["hand_aim"]["fore_grip_in_m"].as_f64().map(|v| (v * 100.0).round()), Some(8.0));
    play.publish(&mut app);
    let status = api.call(&mut app, m::VR_BENCH_STATUS, json!({})).unwrap();
    assert_eq!((status["class"].as_str(), status["equipped"]["name"].as_str()), (Some("two_hand"), Some("shotgun")));
    assert_eq!(status["active"], "a");
}

#[test]
fn a_hold_edit_goes_live_and_ab_swaps_the_two_sets() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("bench-ab");
    let mut api = Api::new();
    play.publish(&mut app);
    // B is a copy of A with the support hand's reach longer; A is in force.
    ask(&mut api, &mut app, m::VR_BENCH_HOLD, json!({"slot": "b", "support_in_m": 0.12, "damping_cutoff_hz": 1.5}));
    until(&mut play, &mut app, "B changed", |p, _| p.bench.current().is_some_and(|(_, pair)| pair.b.support_in_m == 0.12));
    assert!(sent(&fake, method::VR_TUNING_SET).is_empty(), "B is not in force: nothing sent");
    ask(&mut api, &mut app, m::VR_BENCH_AB, json!({"op": "toggle"}));
    until(&mut play, &mut app, "B sent", |_, _| !sent(&fake, method::VR_TUNING_SET).is_empty());
    let b = sent(&fake, method::VR_TUNING_SET)[0]["tuning"].clone();
    assert_eq!(b["hand_aim"]["min_cutoff"], 1.5);
    ask(&mut api, &mut app, m::VR_BENCH_AB, json!({"op": "show", "slot": "a"}));
    until(&mut play, &mut app, "A sent", |_, _| sent(&fake, method::VR_TUNING_SET).len() == 2);
    assert_eq!(fake.lock().unwrap().tuning["hand_aim"]["min_cutoff"], 2.0);
    // The slider path: a change to the set in force goes out at once.
    ask(&mut api, &mut app, m::VR_BENCH_HOLD, json!({"shoulder": [-0.04, 0.07, -0.09]}));
    until(&mut play, &mut app, "the shoulder sent", |_, _| sent(&fake, method::VR_TUNING_SET).len() == 3);
    assert_eq!(fake.lock().unwrap().tuning["arm_ik"]["shoulder_in_head"][1].as_f64().map(|v| (v * 100.0).round()), Some(7.0));
    // Copy A over B: nothing is sent, B is A.
    ask(&mut api, &mut app, m::VR_BENCH_AB, json!({"op": "copy", "from": "a", "to": "b"}));
    until(&mut play, &mut app, "B copied", |p, _| p.bench.current().is_some_and(|(_, pair)| pair.a == pair.b));
    assert_eq!(sent(&fake, method::VR_TUNING_SET).len(), 3);
}

#[test]
fn a_hold_the_game_cannot_run_on_is_refused_before_it_is_sent() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("bench-bad");
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_BENCH_HOLD, json!({"support_in_m": 0.5}));
    until(&mut play, &mut app, "the refusal", |p, _| p.bench.error);
    assert!(play.bench.line.contains("support_out_m"), "{}", play.bench.line);
    assert!(sent(&fake, method::VR_TUNING_SET).is_empty());
}

#[test]
fn the_replay_plays_at_a_speed_and_stops() {
    let (_t, _game, mut app, mut play, fake, _root) = setup("bench-replay");
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_BENCH_SOURCE, json!({"mode": "replay", "file": "session-2", "speed": 0.5}));
    ask(&mut api, &mut app, m::VR_BENCH_REPLAY, json!({"op": "play"}));
    until(&mut play, &mut app, "playing", |p, _| p.bench.playing);
    let params = sent(&fake, method::VR_REPLAY)[0].clone();
    assert_eq!((params["file"].as_str(), params["speed"].as_f64()), (Some("session-2"), Some(0.5)));
    ask(&mut api, &mut app, m::VR_BENCH_SOURCE, json!({"mode": "none"}));
    until(&mut play, &mut app, "stopped by leaving replay", |p, _| !p.bench.playing && !sent(&fake, method::VR_REPLAY_STOP).is_empty());
    play.publish(&mut app);
    let status = api.call(&mut app, m::VR_BENCH_STATUS, json!({})).unwrap();
    assert_eq!(status["source"]["mode"], "none");
}

#[test]
fn save_changes_five_values_of_the_item_and_keeps_its_comments() {
    let (_t, _game, mut app, mut play, _fake, root) = setup("bench-save");
    let mut api = Api::new();
    play.publish(&mut app);
    ask(&mut api, &mut app, m::VR_BENCH_HOLD, json!({"support_in_m": 0.1, "support_out_m": 0.2, "damping_beta": 2.5}));
    until(&mut play, &mut app, "the hold in force", |p, _| p.bench.current().is_some_and(|(_, pair)| pair.a.support_in_m == 0.1));
    ask(&mut api, &mut app, m::VR_BENCH_SAVE, json!({}));
    until(&mut play, &mut app, "saved", |p, _| p.bench.line.starts_with("Saved"));
    let text = std::fs::read_to_string(root.join("tuning.vr.yaml")).unwrap();
    assert!(text.contains("fore_grip_in_m: 0.1\n") && text.contains("fore_grip_out_m: 0.2\n") && text.contains("beta: 2.5\n"), "{text}");
    assert!(text.contains("# The soft snap toward a target."));
    assert_eq!(text.lines().count(), TUNING.lines().count());
}

#[test]
fn verdicts_are_appended_as_events_and_read_over_the_socket() {
    let (_t, _game, mut app, mut play, _fake, root) = setup("bench-verdict");
    play.bench.verdicts = Some(root.join("bench/verdicts.jsonl"));
    let mut api = Api::new();
    play.publish(&mut app);
    let none = api.call(&mut app, m::VR_BENCH_VERDICTS, json!({})).unwrap();
    assert_eq!(none["count"], 0);
    ask(&mut api, &mut app, m::VR_BENCH_GIVE, json!({"weapon": "magnum"}));
    until(&mut play, &mut app, "the magnum held", |p, _| p.bench.current().is_some_and(|(c, _)| c == Class::OneHand) && p.bench.equipped.is_some());
    ask(&mut api, &mut app, m::VR_BENCH_VERDICT, json!({"choice": "better", "note": "the wrist sits right"}));
    until(&mut play, &mut app, "the verdict", |p, _| p.bench.line.starts_with("Verdict"));
    ask(&mut api, &mut app, m::VR_BENCH_VERDICT, json!({"choice": "worse"}));
    until(&mut play, &mut app, "the second verdict", |p, _| p.bench.line.starts_with("Verdict worse"));
    play.publish(&mut app);
    let all = api.call(&mut app, m::VR_BENCH_VERDICTS, json!({})).unwrap();
    assert_eq!(all["count"], 2);
    let first = &all["verdicts"][0];
    assert_eq!((first["weapon"].as_str(), first["choice"].as_str(), first["note"].as_str()), (Some("magnum"), Some("better"), Some("the wrist sits right")));
    assert!(first["recording"].is_null() && first["t"].as_u64().unwrap() > 1_700_000_000_000);
    assert_eq!(first["a"], first["b"]);
    assert!(first["a"]["support_in_m"].is_number());
    let last = api.call(&mut app, m::VR_BENCH_VERDICTS, json!({"limit": 1, "weapon": "magnum"})).unwrap();
    assert_eq!((last["count"].clone(), last["verdicts"][0]["choice"].clone()), (json!(1), json!("worse")));
    let t = first["t"].as_u64().unwrap();
    assert!(api.call(&mut app, m::VR_BENCH_VERDICTS, json!({"since": t})).unwrap()["count"].as_u64().unwrap() <= 1);
}

#[test]
fn bad_params_and_no_game_are_refused_by_name() {
    let mut app = App::new();
    let mut play = Play::new();
    play.update(&mut app);
    let mut api = Api::new();
    for (method, params) in [
        (m::VR_BENCH_GIVE, json!({"weapon": "shotgun"})),
        (m::VR_BENCH_MIRROR, json!({"on": true})),
        (m::VR_BENCH_VERDICT, json!({"choice": "better"})),
    ] {
        let e = api.call(&mut app, method, params).unwrap_err();
        assert_eq!(e.code, studio_proto::code::REFUSED, "{method}: {e}");
    }
    for (method, params) in [
        (m::VR_BENCH_HOLD, json!({})),
        (m::VR_BENCH_HOLD, json!({"class": "pistol", "support_in_m": 0.1})),
        (m::VR_BENCH_AB, json!({"op": "copy", "from": "a", "to": "a"})),
        (m::VR_BENCH_AB, json!({"op": "show"})),
        (m::VR_BENCH_SOURCE, json!({"mode": "tape"})),
        (m::VR_BENCH_SOURCE, json!({"mode": "replay", "speed": -1})),
        (m::VR_BENCH_REPLAY, json!({"op": "rewind"})),
        (m::VR_BENCH_VERDICT, json!({"choice": "great"})),
    ] {
        let e = api.call(&mut app, method, params.clone()).unwrap_err();
        assert_eq!(e.code, studio_proto::code::INVALID_PARAMS, "{method} {params}: {e}");
    }
}
