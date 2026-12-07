//! The timeline's tracks and view over an invented cutscene.
use hs::cinematic::level::Flag;

use super::*;
use crate::app::cinematics::set_piece::read;

const SRC: &str = "(script static void intro\n  (begin\n    (cinematic_start)\n    \
    (camera_set cam_a 0)\n    (object_create chief)\n    (object_teleport chief flag_one)\n    \
    (recording_play chief chief_walk)\n    (sound_impulse_start sound\\dialog\\intro\\line_one chief 1)\n    \
    (sleep 30)\n    (camera_set cam_b 60)\n    (cinematic_set_title title_one)\n    \
    (ai_play_line elite_squad intro_line)\n    (sleep 90)\n    (fade_out 1 1 1 15)\n    (cinematic_stop)))\n";

fn flags() -> Vec<Flag> {
    vec![Flag { name: "flag_one".into(), position: [7.0, 8.0, 9.0], facing: [0.0, 0.0] }]
}

#[test]
fn the_tracks_are_camera_actors_dialogue_sound_points_and_calls() {
    let mut piece = read(SRC, "intro", &|_| false).unwrap();
    piece.time_recordings(&|n| (n == "chief_walk").then_some(45));
    let t = tracks(&piece, &flags(), Some(SRC));
    let kinds: Vec<_> = t.iter().map(|t| (t.kind, t.name.as_str())).collect();
    assert_eq!(
        kinds,
        [
            (Kind::Camera, "Camera"),
            (Kind::Actor, "chief"),
            (Kind::Dialogue, "Dialogue"),
            (Kind::Sound, "Sound"),
            (Kind::Points, "Points"),
            (Kind::Calls, "Calls"),
        ]
    );
    let shots: Vec<_> = t[0].items.iter().map(|i| (i.start, i.end, i.label.as_str())).collect();
    // The fade runs to 135: the last shot lasts to the cutscene's end.
    assert_eq!(shots, [(0, 30, "cam_a · cut"), (30, 135, "cam_b · ease 60")]);
    assert_eq!(t[0].items[1].target, Target::Shot(1, Some("cam_b".into())));

    let chief = &t[1];
    assert_eq!(chief.actor, Some(("recording", true)));
    let cues: Vec<_> = chief.items.iter().map(|i| (i.what, i.start, i.end, i.label.as_str())).collect();
    assert_eq!(
        cues,
        [
            ("object", 0, 0, "create"),
            ("object", 0, 0, "teleport flag_one"),
            ("recording", 0, 45, "chief_walk"),
        ]
    );
    assert!(chief.items.iter().all(|i| i.movable && i.span.is_some()));
    assert_eq!(chief.items[2].detail, "(recording_play chief chief_walk)");

    let words: Vec<_> = t[2].items.iter().map(|i| (i.what, i.label.as_str())).collect();
    assert_eq!(words, [("title", "title_one"), ("line", "intro_line")]);
    assert_eq!(t[3].items[0].label, "line_one");
    let points: Vec<_> = t[4].items.iter().map(|i| (i.start, i.what, i.label.as_str())).collect();
    assert_eq!(points, [(0, "point", "cam_a"), (0, "flag", "flag_one"), (30, "point", "cam_b")]);
    let calls: Vec<_> = t[5].items.iter().map(|i| (i.start, i.end, i.label.as_str())).collect();
    assert!(calls.contains(&(0, 0, "cinematic_start")));
    assert!(calls.contains(&(120, 135, "fade_out")), "{calls:?}");
    assert!(marks(&t).contains(&45));
}

#[test]
fn the_view_zooms_about_the_cursor_and_snaps_to_marks() {
    let mut v = View::default();
    assert!(!v.ready());
    v.fit(300, 600.0);
    assert_eq!((v.zoom, v.pan), (2.0, 0.0));
    assert_eq!(v.tick(100.0), 50.0);
    v.zoom_at(2.0, 100.0, 300, 600.0);
    assert_eq!(v.zoom, 4.0);
    assert!((v.tick(100.0) - 50.0).abs() < 1e-4, "the tick under the cursor stays");
    v.pan_by(40.0, 300, 600.0);
    assert!((v.tick(140.0) - 50.0).abs() < 1e-4);
    // Out no further than a quarter of the width.
    v.zoom_at(0.0001, 0.0, 300, 600.0);
    assert_eq!(v.zoom, 0.5);

    let mut v = View::default();
    v.fit(300, 600.0);
    // 2 points a tick: the mark at 31 is 2 points from x 60 (tick 30).
    assert_eq!(v.snapped(60.0, &[31]), 31);
    // Nothing near: the ruler's minor step (at 2 points a tick, 5 ticks).
    assert_eq!(ruler_step(2.0), (60, 15));
    assert_eq!(v.snapped(140.0, &[]), 75);
    v.snap = false;
    assert_eq!(v.snapped(141.0, &[]), 71);
    assert_eq!(v.snapped(-50.0, &[]), 0);
}

#[test]
fn the_ruler_labels_seconds_and_ticks() {
    assert_eq!(ruler_step(40.0), (5, 1));
    assert_eq!(ruler_step(0.01), (3600, 900));
    assert_eq!(ruler_label(90), "3s");
    assert_eq!(ruler_label(95), "3s+5");
}
