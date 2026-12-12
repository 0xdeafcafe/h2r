//! A recording's channels read, edited and written back over the
//! scenario crate's invented map (its `arrive` recording: five ticks, a
//! throttle of 0.5 at tick 4).
use hs::recording_curves::{Interp, Key};
use serde_json::json;
use studio_proto::{code, method as m};

use super::*;
use crate::api::Api;
use crate::app::cinematics::set_piece::read;
use crate::app::map_cards_tests::Temp;
use crate::app::scripts::tests as scripts;
use crate::app::{Action, App};

fn open(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(scripts::scripted_source(&t.0, true)));
    assert!(app.session.is_open());
    app.session.set_allow_growth(true);
    app.sync_scripts();
    app
}

fn key(tick: u32, value: f32, interp: Interp) -> Key {
    Key { tick, value, interp }
}

fn throttle_x(app: &App) -> Vec<Key> {
    app.cinematic_curves("arrive").unwrap().0.channel("throttle_x").unwrap().keys.clone()
}

#[test]
fn a_recordings_stream_reads_as_channels() {
    let t = Temp::new("curves-read");
    let app = open(&t);
    let (c, version) = app.cinematic_curves("ARRIVE").unwrap();
    assert!((1..=4).contains(&version));
    assert_eq!(c.ticks, 5);
    let x = c.channel("throttle_x").unwrap();
    assert_eq!(x.keys.first().map(|k| (k.tick, k.value)), Some((0, 0.0)));
    assert_eq!(x.keys.last().map(|k| (k.tick, k.value)), Some((4, 0.5)));
    assert!(c.channel("weapon").is_some());
    let v = curves_json("arrive", &c);
    assert_eq!(v["ticks"], 5);
    assert_eq!(v["channels"][0]["name"], "throttle_x");
    assert_eq!(v["channels"][0]["kind"], "curve");
    assert_eq!(v["channels"][0]["keys"][0]["interp"], "linear");
    // A stream that does not read is refused with its reason.
    let e = app.cinematic_curves("broken").unwrap_err();
    assert!(matches!(e, Refusal::Refused(_)), "{}", e.message());
    assert!(matches!(app.cinematic_curves("absent").unwrap_err(), Refusal::Params(_)));
}

#[test]
fn a_channel_edit_is_written_back_and_one_undo_step() {
    let t = Temp::new("curves-write");
    let mut app = open(&t);
    let before = throttle_x(&app);
    let slot = app
        .cinematic_recording_set(
            "arrive",
            "throttle_x",
            vec![key(0, 0.0, Interp::Linear), key(2, 1.0, Interp::Linear), key(4, 0.0, Interp::Linear)],
        )
        .unwrap();
    assert_eq!((slot.name.as_str(), slot.ticks), ("arrive", 5), "the length is the recording's own");
    assert!(app.session.is_dirty(), "a curve edit is an unsaved change");
    let keys = throttle_x(&app);
    assert_eq!(keys.iter().map(|k| (k.tick, k.value)).collect::<Vec<_>>(), [(0, 0.0), (2, 1.0), (4, 0.0)]);
    assert!(app.cinematic_curve_step(false).is_ok());
    assert_eq!(throttle_x(&app), before, "one undo step takes the whole edit back");
    assert!(app.cinematic_curve_step(true).is_ok());
    assert_eq!(throttle_x(&app), keys);
}

#[test]
fn a_drag_is_drafts_and_one_write() {
    let t = Temp::new("curves-drag");
    let mut app = open(&t);
    let before = throttle_x(&app);
    for tick in 1..4 {
        let keys = vec![key(0, 0.0, Interp::Linear), key(tick, 0.9, Interp::Smooth), key(4, 0.5, Interp::Linear)];
        app.cinematic_curve_draft("arrive", "throttle_x", keys).unwrap();
        assert_eq!(throttle_x(&app), before, "nothing is written while dragging");
    }
    assert!(app.cinematics.curves.draft.is_some());
    app.cinematic_curve_commit().unwrap();
    assert!(app.cinematics.curves.draft.is_none());
    let keys = throttle_x(&app);
    assert!((keys.iter().map(|k| k.value).fold(0.0, f32::max) - 0.9).abs() < 0.011);
    // The whole drag is one step.
    app.cinematic_curve_step(false).unwrap();
    assert_eq!(throttle_x(&app), before);
    // A commit with no drag writes nothing.
    app.cinematic_curve_commit().unwrap();
    assert_eq!(throttle_x(&app), before);
}

#[test]
fn bad_edits_are_refused_and_change_nothing() {
    let t = Temp::new("curves-bad");
    let mut app = open(&t);
    let before = throttle_x(&app);
    let one = vec![key(0, 0.0, Interp::Linear)];
    for (rec, channel, keys) in [
        ("absent", "throttle_x", one.clone()),
        ("arrive", "nope", one.clone()),
        ("arrive", "throttle_x", vec![]),
        ("arrive", "throttle_x", vec![key(5, 0.0, Interp::Linear)]),
        ("arrive", "throttle_x", vec![key(0, f32::NAN, Interp::Linear)]),
    ] {
        let e = app.cinematic_recording_set(rec, channel, keys).unwrap_err();
        assert!(matches!(e, Refusal::Params(_)), "{rec} {channel}: {}", e.message());
    }
    let e = app.cinematic_recording_set("broken", "throttle_x", one).unwrap_err();
    assert!(matches!(e, Refusal::Refused(_)), "{}", e.message());
    assert_eq!(throttle_x(&app), before);
}

#[test]
fn the_actors_recording_is_the_last_one_it_plays_that_the_map_has() {
    let src = "(script static void intro\n  (begin\n    (recording_play chief chief_walk)\n    (sleep 60)\n    \
        (recording_play chief arrive)\n    (sleep 60)\n    (recording_play chief gone)))\n";
    let piece = read(src, "intro", &|_| false).unwrap();
    let chief = &piece.actors[0];
    assert_eq!(recording_of(chief, &|n| n == "arrive" || n == "chief_walk").as_deref(), Some("arrive"));
    assert_eq!(recording_of(chief, &|n| n == "chief_walk").as_deref(), Some("chief_walk"));
    assert_eq!(recording_of(chief, &|_| false), None);
}

#[test]
fn cine_set_replaces_a_channels_keys_over_the_api() {
    let t = Temp::new("curves-api");
    let mut app = open(&t);
    let mut api = Api::new();
    let v = api
        .call(
            &mut app,
            m::CINE_SET,
            json!({"recording": {"name": "Arrive", "channel": "flag_3", "keys": [
                {"tick": 1, "value": 1.0}, {"tick": 3, "value": 0.0}]}}),
        )
        .unwrap();
    assert_eq!(v["landed"], "recording");
    assert_eq!(v["recording"]["name"], "arrive");
    assert_eq!(v["recording"]["ticks"], 5);
    let flag = v["recording"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "flag_3")
        .unwrap();
    assert_eq!(flag["kind"], "flag");
    // Off from the start, on at 1, off at 3: a key at each change.
    assert_eq!(flag["keys"].as_array().unwrap().len(), 3);
    assert_eq!(flag["keys"][1], json!({"tick": 1, "value": 1.0, "interp": "step"}));
    // The stream has it: the flags word changes at tick 1 and back at 3.
    let r = api.call(&mut app, m::RECORDING_READ, json!({"name": "arrive"})).unwrap();
    let flags: Vec<_> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["name"] == "control_flags")
        .map(|e| (e["tick"].as_u64().unwrap(), e["fields"]["value"].as_u64().unwrap()))
        .collect();
    assert_eq!(flags, [(1, 8), (3, 0)]);

    for params in [
        json!({"recording": {"name": "arrive", "channel": "flag_3"}}),
        json!({"recording": {"name": "arrive", "channel": "flag_3", "keys": [{"tick": "x", "value": 1.0}]}}),
        json!({"recording": {"name": "arrive", "channel": "flag_3", "keys": [{"tick": 1, "value": 1.0, "interp": "wavy"}]}}),
        json!({"recording": {"name": "absent", "channel": "flag_3", "keys": []}}),
        json!({"recording": {"name": "arrive", "channel": "nope", "keys": []}}),
        json!({"recording": {"name": "arrive", "channel": "weapon", "keys": []}, "release": true}),
    ] {
        let e = api.call(&mut app, m::CINE_SET, params).unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS, "{}", e.message);
    }
    let e = api
        .call(&mut app, m::CINE_SET, json!({"recording": {"name": "broken", "channel": "weapon", "keys": [{"tick": 0, "value": 1}]}}))
        .unwrap_err();
    assert_eq!(e.code, code::REFUSED, "{}", e.message);
}

#[test]
fn a_cancelled_drag_is_not_written_by_the_next_action() {
    use crate::app::cinematics::CinematicAction;
    let t = Temp::new("curves-cancel");
    let mut app = open(&t);
    let before = throttle_x(&app);
    let drag = |peak: f32| vec![key(0, 0.0, Interp::Linear), key(2, peak, Interp::Linear), key(4, 0.5, Interp::Linear)];
    // A drag that ends back at the press drops its draft; a commit after it
    // has nothing to write.
    app.cinematic_curve_draft("arrive", "throttle_x", drag(0.9)).unwrap();
    app.run_cinematic(CinematicAction::CurveCancel);
    assert!(app.cinematics.curves.draft.is_none());
    app.cinematic_curve_commit().unwrap();
    assert_eq!(throttle_x(&app), before);
    // A stale draft is dropped by another edit, not written under it.
    app.cinematic_curve_draft("arrive", "throttle_x", drag(0.9)).unwrap();
    let edit = vec![key(0, 0.0, Interp::Linear), key(4, 0.25, Interp::Linear)];
    app.run_cinematic(CinematicAction::CurveSet { recording: "arrive".into(), channel: "throttle_x".into(), keys: edit });
    assert!(app.cinematics.curves.draft.is_none());
    assert!(throttle_x(&app).iter().all(|k| k.value <= 0.26), "the draft's 0.9 was not written");
    app.cinematic_curve_step(false).unwrap();
    assert_eq!(throttle_x(&app), before, "the edit is one undo step, with no draft step under it");
}

#[test]
fn a_move_leaves_its_keys_selected_and_undo_and_redo_bring_the_selection_back() {
    let t = Temp::new("curves-select");
    let mut app = open(&t);
    app.cinematic_curve_select(Some(("arrive".into(), "throttle_x".into())));
    let last = throttle_x(&app).last().unwrap().tick;
    assert_eq!(last, 4);
    app.cinematics.curves.selected = BTreeSet::from([last]);
    let keys = vec![key(0, 0.0, Interp::Linear), key(3, 0.5, Interp::Linear)];
    app.cinematic_curve_drag("arrive", "throttle_x", keys, Some(BTreeSet::from([3]))).unwrap();
    app.cinematic_curve_commit().unwrap();
    assert_eq!(app.cinematics.curves.selected, BTreeSet::from([3]), "the moved key, not the old tick");
    app.cinematic_curve_step(false).unwrap();
    assert_eq!(app.cinematics.curves.selected, BTreeSet::from([4]));
    app.cinematic_curve_step(true).unwrap();
    assert_eq!(app.cinematics.curves.selected, BTreeSet::from([3]));
}

/// Two recordings on one actor, and one recording on two placements: each
/// cue is its own, with its own start; the lanes follow the one chosen,
/// else the last the map holds.
#[test]
fn each_recording_cue_is_its_own_with_its_own_start() {
    let src = "(script static void intro\n  (begin\n    (recording_play chief chief_walk)\n    (sleep 300)\n    \
        (recording_play chief arrive)\n    (sleep 60)\n    (recording_play chief arrive)))\n";
    let piece = read(src, "intro", &|_| false).unwrap();
    let chief = &piece.actors[0];
    let has = |n: &str| n == "arrive" || n == "chief_walk";
    let all = recording_cues(chief, &has);
    assert_eq!(
        all.iter().map(|c| (c.recording.as_str(), c.start)).collect::<Vec<_>>(),
        [("chief_walk", 0), ("arrive", 300), ("arrive", 360)],
        "two recordings, and one of them placed twice"
    );
    assert_eq!(all.iter().map(|c| c.cue).collect::<std::collections::BTreeSet<_>>().len(), 3, "three identities");
    // The default is the last; a choice the map holds wins; one it does not falls back.
    assert_eq!(recording_cue(chief, None, &has).map(|c| c.cue), Some(all[2].cue));
    assert_eq!(recording_cue(chief, Some(all[0].cue), &has).map(|c| c.recording), Some("chief_walk".into()));
    assert_eq!(recording_cue(chief, Some(999), &has).map(|c| c.cue), Some(all[2].cue));
    assert_eq!(recording_cue(chief, Some(all[0].cue), &|n| n == "arrive").map(|c| c.cue), Some(all[2].cue));
}

/// Scene and clip ticks map both ways: a flag added at scene 310 of a
/// 60-tick take cued at 300 is at clip tick 10, not 59.
#[test]
fn scene_and_clip_ticks_map_per_cue() {
    let cue = CueRef { recording: "arrive".into(), cue: 1, start: 300 };
    assert_eq!(cue.local(310, 60), 10);
    assert_eq!(cue.scene(10), 310);
    assert_eq!(cue.local(100, 60), 0, "before the cue: its first tick");
    assert_eq!(cue.local(5000, 60), 59, "after it: its last");
    assert_eq!(cue.local(cue.scene(42), 60), 42);
}

/// Lanes, a channel and its picked keys are a scene's and a cue's: a scene
/// or map change drops them, a cue change drops the channel and keys.
#[test]
fn the_curve_state_belongs_to_its_scene_and_cue() {
    let t = Temp::new("curves-state");
    let mut app = open(&t);
    let c = &mut app.cinematics.curves;
    c.open.insert("chief".into());
    c.channel = Some(("arrive".into(), "throttle_x".into()));
    c.selected.insert(4);
    app.cinematic_curve_cue("Chief", 2);
    let c = &app.cinematics.curves;
    assert!(c.channel.is_none() && c.selected.is_empty(), "another cue's keys are not these");
    assert!(c.open.contains("chief"), "the lanes stay open");
    assert_eq!(c.cue.get("chief"), Some(&2));
    // The same cue again changes nothing.
    let c = &mut app.cinematics.curves;
    c.channel = Some(("arrive".into(), "throttle_x".into()));
    c.selected.insert(4);
    app.cinematic_curve_cue("chief", 2);
    assert_eq!(app.cinematics.curves.selected.len(), 1);
    // A new scene (or map) starts empty.
    app.cinematic_curves_reset();
    let c = &app.cinematics.curves;
    assert!(c.open.is_empty() && c.channel.is_none() && c.selected.is_empty() && c.cue.is_empty() && c.draft.is_none());
}

/// A pick names only keys the channel still has.
#[test]
fn a_pick_is_pruned_to_the_keys_that_exist() {
    let t = Temp::new("curves-prune");
    let mut app = open(&t);
    app.cinematics.curves.channel = Some(("arrive".into(), "throttle_x".into()));
    app.cinematics.curves.selected.extend([0, 4, 77]);
    app.cinematic_curves_prune();
    assert_eq!(app.cinematics.curves.selected.iter().copied().collect::<Vec<_>>(), [0, 4]);
    // A channel that is gone takes the pick with it.
    app.cinematics.curves.channel = Some(("absent".into(), "throttle_x".into()));
    app.cinematic_curves_prune();
    assert!(app.cinematics.curves.channel.is_none() && app.cinematics.curves.selected.is_empty());
}
