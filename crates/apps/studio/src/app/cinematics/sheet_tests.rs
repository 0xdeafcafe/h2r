//! The page's rows, over invented cinematics.
use ::workspace::cinematic::timeline::{Actor, Body, Camera, Clip, Fade, Kind, Line as Says, Stand, Timeline, TitleCard, What};
use ::workspace::cinematic::{Change, Keyed, Ripple};
use hs::cinematic::level::Flag;

use super::*;
use crate::app::cinematics::set_piece::read;

fn add(line: &mut Timeline, actor: Option<&str>, name: &str, at: u32, len: u32, what: What) -> u64 {
    let change = Change::AddClip {
        track: None,
        actor: actor.map(str::to_owned),
        name: Some(name.into()),
        at,
        len,
        fade_in: Fade::default(),
        fade_out: Fade::default(),
        ripple: Ripple::Off,
        what,
    };
    *line.apply(&[change]).unwrap().last().unwrap()
}

fn shot(point: &str) -> What {
    What::Camera(Camera::new(Stand::Point { point: point.into() }))
}

/// Two shots, and Miranda who stands and says a line.
fn lake() -> Timeline {
    let mut line = Timeline::new();
    add(&mut line, None, "gate_wide", 0, 90, shot("a"));
    add(&mut line, None, "lake_low", 90, 60, shot("b"));
    let actor = Actor { name: "miranda".into(), object: "miranda".into(), tag: None, position: [0.0; 3], yaw: 0.0 };
    line.apply(&[Change::AddActor { actor }]).unwrap();
    let idle = What::Body(Body::Animation { graph: "g".into(), animation: "idle".into(), looped: true, anchor: None });
    add(&mut line, Some("miranda"), "idle", 0, 150, idle);
    let says = What::Dialogue(Says { sound: "sound\\x05_0110_mir".into(), speaker: Some("miranda".into()), subtitle: "Cortana?".into() });
    add(&mut line, Some("miranda"), "line", 90, 45, says);
    line
}

fn rows(sheet: &Sheet) -> Vec<(u8, &str, &str)> {
    sheet.lines.iter().map(|l| (l.depth, l.name.as_str(), l.note.as_str())).collect()
}

fn ask<'a>(open: &'a dyn Fn(u32, bool) -> bool, object: &'a dyn Fn(&str) -> bool) -> Ask<'a> {
    Ask { open, object, curves: false }
}

#[test]
fn the_rows_are_shots_people_and_empty_ones_to_drop_on() {
    let line = lake();
    let sheet = of_line(&line, &ask(&|_, usual| usual, &|_| true));
    assert_eq!(rows(&sheet), [(0, "Camera", "2 shots"), (1, "Lens", ""), (0, "miranda", ""), (0, "Sound", ""), (0, "Titles", "")]);
    assert_eq!(sheet.lines[2].folds, Some(false));
    assert_eq!(sheet.lines[2].bars[0].name, "idle");
    assert_eq!(sheet.cuts(), [0, 90]);
    let sheet = of_line(&line, &ask(&|_, _| true, &|_| true));
    assert_eq!(rows(&sheet)[3], (1, "x05_0110_mir", "1.5 s"));
    assert_eq!(sheet.lines[3].bars[0].name, "Cortana?");
    assert_eq!(rows(&Sheet::nothing()), [(0, "Camera", ""), (0, "Sound", ""), (0, "Titles", "")]);
}

#[test]
fn a_lens_shows_the_games_own_until_it_is_set() {
    let mut line = lake();
    let open: &dyn Fn(u32, bool) -> bool = &|_, usual| usual;
    let any: &dyn Fn(&str) -> bool = &|_| true;
    let sheet = of_line(&line, &ask(open, any));
    let lens = &sheet.lines[1];
    // 70 degrees, of 10 to 110.
    assert!(lens.curves[0].iter().all(|(_, high)| (high - 0.6).abs() < 1e-6), "{:?}", lens.curves);
    assert!(lens.dots.is_empty());
    let clip = line.main.tracks[0].clips[1].id;
    let What::Camera(mut camera) = shot("b") else { panic!("a shot") };
    camera.fov = Some(Keyed::Fixed(60.0));
    line.apply(&[
        Change::SetClip { clip, name: None, mute: None, fade_in: None, fade_out: None, what: Some(What::Camera(camera)) },
        Change::SetProp { clip, prop: "fov".into(), at: 100, value: vec![60.0], key: true, ease: None },
        Change::SetProp { clip, prop: "fov".into(), at: 140, value: vec![35.0], key: false, ease: None },
    ])
    .unwrap();
    let sheet = of_line(&line, &ask(open, any));
    let lens = &sheet.lines[1];
    let dots: Vec<(u32, Option<f32>)> = lens.dots.iter().map(|d| (d.at, d.high)).collect();
    assert_eq!(dots, [(100, Some(0.5)), (140, Some(0.25))]);
    assert_eq!(sheet.keys[&lens.dots[1].id], KeyOf { clip, prop: "fov", at: 140 });
    assert!(matches!(sheet.on[&lens.id], On::Prop { prop: "fov", ends: [10.0, 110.0], .. }));
}

#[test]
fn what_is_wrong_is_said_on_its_row() {
    let mut line = lake();
    let title = What::Title(TitleCard { title: "the_lake".into(), text: "The lake".into() });
    add(&mut line, None, "the_lake", 140, 40, title);
    line.apply(&[Change::Length { ticks: Some(150) }]).unwrap();
    let sheet = of_line(&line, &ask(&|_, usual| usual, &|_| false));
    let wrong = |name: &str| sheet.lines.iter().find(|l| l.name == name).and_then(|l| l.wrong.clone()).unwrap_or_default();
    assert!(wrong("Titles").contains("1.0 s past the end"), "{}", wrong("Titles"));
    assert!(wrong("miranda").contains("no object"), "{}", wrong("miranda"));
    assert_eq!(wrong("Camera"), "");
}

#[test]
fn a_locked_track_has_bars_that_stay() {
    let mut line = lake();
    let track = line.main.tracks[0].id;
    line.apply(&[Change::SetTrack { track, name: None, mute: Some(true), solo: None, lock: Some(true) }]).unwrap();
    let sheet = of_line(&line, &ask(&|_, usual| usual, &|_| true));
    let bar = &sheet.lines[0].bars[0];
    assert_eq!((bar.moves, bar.trims, sheet.lines[0].muted), (false, [false; 2], Some(true)));
    let c: &Clip = &line.main.tracks[0].clips[0];
    assert_eq!(line.main.track_of(c.id).map(|t| t.kind), Ok(Kind::Camera));
}

#[test]
fn a_levels_own_says_about_where_play_decides() {
    let src = "(script static void intro\n  (begin (cinematic_start)\n  (camera_set cam_c 0) (sleep 30)\n  (camera_set cam_a 0) (sleep 30)\n  \
        (sleep_until (some_test)) (camera_set cam_b 0) (object_teleport chief flag_one) (sleep 60) (cinematic_stop)))\n";
    let piece = read(src, "intro", &|_| false).unwrap();
    let flags = [Flag { name: "flag_one".into(), position: [0.0; 3], facing: [0.0; 2] }];
    let tracks = script::tracks(&piece, &flags, Some(src));
    let sheet = of_script(&piece, &tracks, piece.ticks);
    let camera = &sheet.lines[0];
    assert_eq!((camera.name.as_str(), camera.note.as_str()), ("Camera", "3 shots"));
    let about: Vec<bool> = camera.bars.iter().map(|b| b.about).collect();
    // Nobody knows how long the wait in the second is, so where that shot
    // ends is as open as where the third starts.
    assert_eq!(about, [false, true, true]);
    assert!(camera.bars[2].name.starts_with("about: "), "{}", camera.bars[2].name);
    // Each bar is a number of its own, and stands for what it shows.
    let all: Vec<u32> = sheet.lines.iter().flat_map(|l| &l.bars).map(|b| b.id).collect();
    assert_eq!(all.len(), sheet.targets.len());
    let Some(Target::Shot(2, _)) = sheet.targets.get(&camera.bars[2].id) else {
        panic!("{:?}", sheet.targets.get(&camera.bars[2].id))
    };
}

fn scene(name: &str, kind: &str, src: &str) -> Row {
    let timeline = if src.is_empty() { hs::cinematic::Timeline::default() } else { hs::cinematic::timeline(src, "intro", &|_| false).unwrap() };
    Row { name: name.into(), kind: kind.into(), timeline, flags: Vec::new() }
}

#[test]
fn helpers_are_listed_apart_from_scenes() {
    let src = "(script static void intro (begin (cinematic_start) (camera_set cam_a 0) (sleep 30) (cinematic_stop)))";
    assert!(!is_helper(&scene("intro", "static", src)));
    // No camera call: a helper.
    assert!(is_helper(&scene("c10_cleanup", "static", "")));
    // A segment's end is a helper even when it takes the camera.
    assert!(is_helper(&scene("c10_end_segment", "static", src)));
    assert!(is_helper(&scene("c10_stub", "stub", src)));
}

fn item(what: &'static str, label: &str, at: u32) -> script::Item {
    let target = Target::Call((at as usize, at as usize + 1));
    script::Item { start: at, end: at, label: label.into(), detail: format!("({label})"), what, open: false, span: Some((0, 1)), movable: true, target }
}

#[test]
fn lighting_calls_and_helper_calls_get_tracks_of_their_own() {
    assert!(lighting_call("cinematic_lighting_set_primary_light"));
    assert!(lighting_call("sun_set_azimuth"));
    assert!(!lighting_call("camera_set"));
    assert!(!lighting_call("sunset_cleanup"), "words, not substrings");
    let track = |kind, name: &str, items| script::Track { kind, name: name.into(), actor: None, items };
    let out = sorted(vec![
        track(script::Kind::Camera, "Camera", vec![]),
        track(script::Kind::Sound, "Sound", vec![]),
        track(script::Kind::Points, "Points", vec![]),
        track(
            script::Kind::Calls,
            "Calls",
            vec![item("call", "sun_set_azimuth", 10), item("script", "sunset_cleanup", 90), item("call", "object_create", 20)],
        ),
    ]);
    let said: Vec<(&str, Vec<&str>)> = out.iter().map(|t| (t.name.as_str(), t.items.iter().map(|i| i.label.as_str()).collect())).collect();
    assert_eq!(
        said,
        [
            ("Camera", vec![]),
            ("Sound", vec![]),
            ("Lighting", vec!["sun_set_azimuth"]),
            ("Points", vec![]),
            ("Calls", vec!["object_create"]),
            ("Helpers", vec!["sunset_cleanup"]),
        ]
    );
}
