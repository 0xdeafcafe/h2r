//! A take's name and samples over an invented cutscene, and possession
//! refused where there is nothing to drive.
use ::workspace::cinematic::timeline::Kind;
use serde_json::json;

use super::*;
use crate::app::cinematics::set_piece::read;
use crate::app::cinematics::tests::cutscene_source;
use crate::app::map_cards_tests::Temp;
use crate::app::{Action, App};

const SRC: &str = "(script static void intro\n  (begin\n    (camera_set cam_a 0)\n    \
    (recording_play chief chief_walk)\n    (sleep 60)\n    (object_create elite)\n    (sleep 60)))\n";

#[test]
fn a_take_retakes_the_recording_playing_there_else_takes_a_free_name() {
    let mut piece = read(SRC, "intro", &|_| false).unwrap();
    piece.time_recordings(&|n| (n == "chief_walk").then_some(45));
    let none = |_: &str| false;
    // Inside chief_walk's 45 ticks: a retake.
    assert_eq!(take_name(&piece, "CHIEF", 10, &none), "chief_walk");
    // After it: a new take.
    assert_eq!(take_name(&piece, "chief", 50, &none), "chief_take");
    let taken = |n: &str| n == "elite_take" || n == "elite_take_2";
    assert_eq!(take_name(&piece, "elite", 0, &taken), "elite_take_3");
    // Names fit the 32-byte field with room for a number.
    let long = "a_very_long_actor_name_for_a_take";
    assert!(take_name(&piece, long, 0, &none).len() <= 26);
}

#[test]
fn the_games_samples_become_the_encoders() {
    let capture = json!({
        "unit": "e1230004", "first_tick": 900,
        "samples": [{
            "throttle": [1.0, 0.0], "flags": 4,
            "facing": [1.0, 0.0, 0.0], "aiming": [1.0, 0.0, 0.0], "looking": [1.0, 0.0, 0.0],
            "weapon": 0, "second_weapon": -1,
        }],
    });
    let s = samples(&capture).unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].throttle, s[0].flags, s[0].second_weapon), ([1.0, 0.0], 4, -1));
    let (stream, ticks) = hs::recording_capture::encode(&s, 4).unwrap();
    assert_eq!(ticks, 1);
    assert!(!stream.is_empty());
    assert!(samples(&json!({"samples": "no"})).is_err());
}

#[test]
fn possession_needs_a_paired_game_and_a_named_unit() {
    let t = Temp::new("cine-possess");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(cutscene_source(&t.0, true)));
    app.sync_cinematics();
    let e = app.cinematic_possess("chief").unwrap_err();
    assert!(e.message().contains("pair"), "{}", e.message());
    let e = app.cinematic_record_start().unwrap_err();
    assert!(e.message().contains("pair"), "{}", e.message());
    let e = app.cinematic_record_stop().unwrap_err();
    assert!(matches!(e, Refusal::Params(_)));

    app.pairing.published = Some(json!({"state": "connected", "socket": "/nowhere"}));
    // The invented cutscene has no actors.
    let e = app.cinematic_possess("chief").unwrap_err();
    assert!(matches!(e, Refusal::Params(_)), "{}", e.message());
    let e = app.cinematic_record_start().unwrap_err();
    assert!(e.message().contains("possess"), "{}", e.message());
    let e = app.cinematic_release().unwrap_err();
    assert!(matches!(e, Refusal::Params(_)));
}

/// Somebody in a package cinematic: the take is a bar on their track, and
/// another of the same recording makes that bar as long as itself.
#[test]
fn a_take_of_one_of_the_cast_is_a_bar_on_their_track() {
    use crate::app::cinematics::{acts, authored::Template, line};
    let dir = Temp::new("cast-take");
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    app.dispatch(Action::OpenSource(cutscene_source(&dir.0, true)));
    app.cinematic_new("The lake", Template::Establishing, None).unwrap();
    let shown = |app: &App| app.cinematics.authored.docs[app.cinematics.shown_authored().unwrap()].to_timeline();
    let chief = acts::cast(&shown(&app), "chief", [0.0; 3], 0.0).unwrap();
    app.cinematic_line(None, &[chief]).unwrap();
    let name = shown(&app).cast[0].name.clone();
    let bars = |app: &App| -> Vec<(u32, u32)> {
        line::clips(&shown(app), Kind::Body).iter().map(|c| (c.at, c.len)).collect()
    };
    let landed = app.cinematic_cast_take(&name, "chief_take", 30, 45).unwrap();
    assert!(matches!(landed, Some(Landed::Document)));
    assert_eq!(bars(&app), [(30, 45)]);
    // Taken again, longer.
    assert!(app.cinematic_cast_take(&name, "chief_take", 30, 60).unwrap().is_none());
    assert_eq!(bars(&app), [(30, 60)]);
}
