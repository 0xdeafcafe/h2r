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

/// Every major step is a round time, and the labels read as times: whole
/// seconds, tenths while the labels are a tenth or more apart, frames when
/// they are a frame apart; never seconds-plus-ticks.
#[test]
fn the_ruler_labels_adapt_to_the_zoom() {
    assert_eq!(ruler_step(40.0), (3, 1));
    assert_eq!(ruler_step(80.0), (1, 1));
    assert_eq!(ruler_step(0.01), (9000, 1800));
    // Every step is at least 70 points apart at its zoom, and the minor
    // step divides the major one.
    for zoom in [0.01_f32, 0.1, 0.5, 1.0, 2.0, 5.0, 12.0, 40.0] {
        let (major, minor) = ruler_step(zoom);
        assert!(major as f32 * zoom >= 70.0 || major == 9000, "{zoom}: {major}");
        assert_eq!(major % minor, 0, "{zoom}: {major}/{minor}");
    }
    // Seconds, then minutes.
    assert_eq!(ruler_label(90, 30), "3s");
    assert_eq!(ruler_label(0, 30), "0s");
    assert_eq!(ruler_label(1800, 300), "1:00");
    assert_eq!(ruler_label(1950, 150), "1:05");
    // Tenths of a second between whole ones.
    assert_eq!(ruler_label(45, 15), "1.5s");
    assert_eq!(ruler_label(3, 3), "0.1s");
    assert_eq!(ruler_label(36, 6), "1.2s");
    assert_eq!(ruler_label(1815, 15), "1:00.5");
    // Frames at the closest zoom.
    assert_eq!(ruler_label(35, 1), "5f");
    assert_eq!(ruler_label(60, 1), "2s");
    // Never the old seconds-plus-ticks.
    for t in 0..200 {
        for major in [1, 3, 6, 15, 30, 60] {
            assert!(!ruler_label(t, major).contains('+'), "{t} {major}");
        }
    }
}

#[test]
fn the_timecode_is_minutes_seconds_and_frames() {
    assert_eq!(timecode(0), "00:00.00");
    assert_eq!(timecode(49), "00:01.19");
    assert_eq!(timecode(75), "00:02.15");
    assert_eq!(timecode(30 * 60 + 29), "01:00.29");
    assert_eq!(timecode(30 * 61 * 60), "61:00.00");
    assert_eq!(seconds(75), "2.5s");
    assert_eq!(seconds(0), "0.0s");
}

/// The zoom slider runs from all the way out to all the way in on a log
/// scale, and its inverse lands back where it started.
#[test]
fn the_zoom_slider_maps_to_the_zoom_and_back() {
    let (ticks, width) = (300, 600.0);
    let lo = View::default().zoom_min(ticks, width);
    assert_eq!(zoom_share(lo, ticks, width), 0.0);
    assert_eq!(zoom_share(ZOOM_MAX, ticks, width), 1.0);
    assert_eq!(zoom_share(ZOOM_MAX * 4.0, ticks, width), 1.0);
    assert_eq!(zoom_share(0.0, ticks, width), 0.0);
    assert_eq!(zoom_share(f32::NAN, ticks, width), 0.0);
    assert!((zoom_of_share(0.0, ticks, width) - lo).abs() < 1e-4);
    assert!((zoom_of_share(1.0, ticks, width) - ZOOM_MAX).abs() < 1e-3);
    for z in [0.6_f32, 2.0, 7.5, 30.0] {
        let back = zoom_of_share(zoom_share(z, ticks, width), ticks, width);
        assert!((back - z).abs() / z < 1e-3, "{z} -> {back}");
    }
    // Halfway is the geometric middle: each part zooms by the same factor.
    let mid = zoom_of_share(0.5, ticks, width);
    assert!((mid - (lo * ZOOM_MAX).sqrt()).abs() < 1e-3, "{mid}");
    assert_eq!(zoom_of_share(f32::NAN, ticks, width), zoom_of_share(0.0, ticks, width));
    // Zooming to a value keeps the tick under the pointer.
    let mut v = View::default();
    v.fit(ticks, width);
    let under = v.tick(300.0);
    v.zoom_to(8.0, 300.0, ticks, width);
    assert_eq!(v.zoom, 8.0);
    assert!((v.tick(300.0) - under).abs() < 1e-3);
}

/// Studio's play keeps to the in and out range: it starts inside it,
/// stops at its out or goes round to its in.
#[test]
fn play_keeps_to_the_in_and_out_range() {
    assert_eq!(clamp_range((90, 30), 300), Some((30, 90)));
    assert_eq!(clamp_range((30, 900), 300), Some((30, 300)));
    assert_eq!(clamp_range((40, 40), 300), None);
    assert_eq!(clamp_range((400, 500), 300), None);
    let r = Some((30, 90));
    assert_eq!(play_from(50, r, 300), 50);
    assert_eq!(play_from(10, r, 300), 30);
    assert_eq!(play_from(90, r, 300), 30);
    assert_eq!(play_from(300, None, 300), 0);
    assert_eq!(play_from(120, None, 300), 120);
    // Inside the range it plays on; at its out it stops, or loops to its in.
    assert_eq!(play_at(30, 20.0, r, 300, false), (50, true));
    assert_eq!(play_at(30, 75.0, r, 300, false), (90, false));
    assert_eq!(play_at(30, 75.0, r, 300, true), (45, true));
    assert_eq!(play_at(30, 60.0, r, 300, true), (30, true));
    // No range: the whole cutscene, as before.
    assert_eq!(play_at(0, 310.0, None, 300, true), (10, true));
    assert_eq!(play_at(0, 310.0, None, 300, false), (300, false));
    assert_eq!(play_at(0, f64::NAN, None, 300, false), (0, true));
    // A range that does not fit the cutscene is no range.
    assert_eq!(play_at(0, 50.0, Some((400, 500)), 300, false), (50, true));
}

#[test]
fn the_transport_steps_to_the_next_and_previous_key() {
    let marks = [0, 30, 45, 135];
    assert_eq!(next_mark(&marks, 30), Some(45));
    assert_eq!(next_mark(&marks, 31), Some(45));
    assert_eq!(next_mark(&marks, 135), None);
    assert_eq!(prev_mark(&marks, 45), Some(30));
    assert_eq!(prev_mark(&marks, 0), None);
    assert_eq!(prev_mark(&[], 10), None);
}

#[test]
fn times_are_written_as_the_display_says() {
    assert_eq!(time_in(75, TimeDisplay::Timecode), "00:02.15");
    assert_eq!(time_in(75, TimeDisplay::Frames), "75f");
    assert_eq!(time_in(75, TimeDisplay::Seconds), "2.50s");
    assert_eq!(ruler_label_in(60, 30, TimeDisplay::Seconds), "2s");
    assert_eq!(ruler_label_in(45, 15, TimeDisplay::Seconds), "1.5s");
    assert_eq!(ruler_label_in(45, 15, TimeDisplay::Frames), "45");
    assert_eq!(ruler_label_in(45, 15, TimeDisplay::Timecode), ruler_label(45, 15));
    // The transport's toggle goes round the three.
    let d = TimeDisplay::default();
    assert_eq!((d, d.next(), d.next().next(), d.next().next().next()), (
        TimeDisplay::Timecode,
        TimeDisplay::Frames,
        TimeDisplay::Seconds,
        TimeDisplay::Timecode
    ));
    assert_eq!(TimeDisplay::parse("frames"), Some(TimeDisplay::Frames));
    assert_eq!(TimeDisplay::parse("beats"), None);
}

#[test]
fn the_overview_window_is_the_visible_ticks_and_back() {
    // 300 ticks over a 600-point bar; the canvas is 600 points at 4 a
    // tick, from tick 30: ticks 30 to 180 show.
    let view = View { zoom: 4.0, pan: 30.0, ..View::default() };
    assert_eq!(overview_window(&view, 300, 600.0, 600.0), [60.0, 360.0]);
    // Dragged on by 100 points: the same zoom, 50 ticks on.
    let moved = view_of_window(&view, [160.0, 460.0], 300, 600.0, 600.0);
    assert!((moved.zoom - 4.0).abs() < 1e-4 && (moved.pan - 80.0).abs() < 1e-3, "{moved:?}");
    // Its end drawn out to the bar's: the view zooms out to show more.
    let wider = view_of_window(&view, [60.0, 600.0], 300, 600.0, 600.0);
    assert!(wider.zoom < view.zoom && (wider.pan - 30.0).abs() < 1e-3, "{wider:?}");
    // The rest of the view stays.
    assert_eq!((moved.snap, moved.range, moved.time), (view.snap, view.range, view.time));
    // An unfitted view's window is the whole bar.
    assert_eq!(overview_window(&View::default(), 300, 600.0, 600.0), [0.0, 600.0]);
}

#[test]
fn a_pinch_zooms_by_its_magnification() {
    assert_eq!(pinch_factor(0.0), 1.0);
    assert!((pinch_factor(0.1) - 1.1).abs() < 1e-6);
    assert!((pinch_factor(-0.2) - 0.8).abs() < 1e-6);
    assert_eq!(pinch_factor(5.0), 2.0);
    assert_eq!(pinch_factor(-5.0), 0.5);
    assert_eq!(pinch_factor(f32::NAN), 1.0);
}

/// The view never shows before 0 s or past the end: a pan either way stops
/// at the edge, a cutscene shorter than the canvas sits at the left, and a
/// view kept from a longer cutscene comes back inside this one.
#[test]
fn the_view_never_scrolls_before_the_start_or_past_the_end() {
    let mut v = View::default();
    v.fit(300, 600.0);
    v.zoom_at(4.0, 0.0, 300, 600.0);
    let shown = 600.0 / v.zoom;
    v.pan_by(10_000.0, 300, 600.0);
    assert_eq!(v.pan, 0.0, "not before the first tick");
    v.pan_by(-100_000.0, 300, 600.0);
    assert!((v.pan - (300.0 - shown)).abs() < 1e-3, "the end at the right edge: {}", v.pan);
    // Zoomed out past the cutscene's length: the left edge.
    v.zoom_at(0.0001, 300.0, 300, 600.0);
    assert_eq!(v.pan, 0.0);

    let mut v = View::default();
    v.fit(3000, 600.0);
    v.zoom_at(8.0, 0.0, 3000, 600.0);
    v.pan_by(-1e9, 3000, 600.0);
    assert!(v.pan > 300.0);
    let v = v.clamped(300, 600.0);
    let shown = 600.0 / v.zoom;
    assert!((v.pan - (300.0 - shown).max(0.0)).abs() < 1e-3, "{}", v.pan);
    let mut nan = v;
    nan.pan = f32::NAN;
    assert_eq!(nan.clamped(300, 600.0).pan, 0.0);
    // A view not fitted yet is left to its fit.
    assert_eq!(View::default().clamped(300, 600.0).pan, 0.0);
}

/// A pick brings its span into view: a view already showing it stays, one
/// panned past it comes back with a little room before it, one before it
/// moves on until its end shows, and a span wider than the view shows its
/// start.
#[test]
fn a_picked_span_comes_into_view() {
    let mut v = View { zoom: 2.0, pan: 0.0, ..View::default() };
    // 600 points at 2 a tick: 300 ticks shown, room 15.
    v.reveal(50, 100, 3000, 600.0);
    assert_eq!(v.pan, 0.0, "already shown");
    v.pan = 1000.0;
    v.reveal(50, 100, 3000, 600.0);
    assert_eq!(v.pan, 35.0);
    v.pan = 0.0;
    v.reveal(500, 600, 3000, 600.0);
    assert_eq!(v.pan, 315.0, "its end at the right, with room");
    v.reveal(1000, 2000, 3000, 600.0);
    assert_eq!(v.pan, 985.0, "too wide: its start");
    // Held to the cutscene.
    v.reveal(2990, 3000, 3000, 600.0);
    assert_eq!(v.pan, 2700.0);
}
