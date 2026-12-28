//! The Lips screen as a person works it, over the invented line of
//! `sound.mouth`'s own tests: what stands in it, and what a press and a key
//! do.

use super::*;
use crate::api::sound::tests::{line_map, mouth_map, spoken_map};
use crate::app::lips::{By, Front as Of};
use crate::app::tag_tests;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn lens(app: &App) -> &str {
    app.frame.chain.current().map_or("", |l| &l.lens)
}

fn shown(app: &mut App) -> Arc<Showing> {
    match app.lips_front() {
        Of::Here(s) => s,
        other => panic!("a line is shown: {other:?}"),
    }
}

/// `test` on the Lips page of the invented line.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    page_of(name, mouth_map(), test);
}

fn page_of(name: &str, map: Vec<u8>, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    // Wide enough for the whole bar beside the panes at the left.
    let mut h = Headless::new([1680.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, map, tag_tests::registry());
    app.audition.headless = true;
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"snd!").expect("the invented sound").id;
    lines::show(&mut app, tag);
    // A worker reads the sound.
    for _ in 0..200 {
        frames(&mut h, &mut app, 1);
        if app.lips_sound().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    frames(&mut h, &mut app, 4);
    assert!(app.lips_in_front() && app.lips_sound() == Some(tag), "the sound's mouth is in front");
    test(&mut h, &mut app);
}

#[test]
fn the_page_has_its_face_its_tracks_and_its_panes() {
    page("lips-parts", |h, _app| {
        for part in [
            "win:screen-lips",
            "win:pane-lips-lines",
            "win:pane-lips-timeline",
            "win:pane-lips-properties",
            "tools-lips>##lips-from-words",
            "tools-lips>##lips-from-sound",
            "tools-lips>###lips-speaker",
            "tools-lips>###lips-seen",
            "pane-lips-timeline>##lips-play",
            "pane-lips-timeline>##lips-key",
            "pane-lips-properties>##lips-text",
            "pane-lips-properties>###lips-between",
            "pane-lips-properties>###lips-looks-at",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
    });
}

#[test]
fn the_angle_is_changed_on_the_bar_without_changing_the_mouth() {
    page("lips-angle", |h, app| {
        let came = shown(app).curve.clone();
        press(h, app, "tools-lips>###lips-seen");
        press(h, app, "###menu-lips-seen-1");
        assert_eq!(app.lips.view.yaw, picture::SEEN[1].1);
        assert!(h.scene.find("Between###lips-seen").is_ok());
        assert_eq!(shown(app).curve, came);
        assert!(h.scene.find("tools-lips>##lips-settings").is_err());
    });
}

#[test]
fn the_wave_and_the_lips_are_a_key_apart() {
    page("lips-sides", |h, app| {
        key(h, app, Key::Key1);
        assert_eq!(lens(app), "primary");
        assert!(!app.lips_in_front());
        press(h, app, "Lips###sound-side-1");
        assert_eq!(lens(app), "mouth");
    });
}

#[test]
fn the_keys_go_over_the_line_and_key_it() {
    page("lips-keys", |h, app| {
        let s = shown(app);
        key(h, app, Key::End);
        assert_eq!(app.lips.head, s.length);
        key(h, app, Key::Home);
        assert_eq!(app.lips.head, 0.0);
        for _ in 0..3 {
            key(h, app, Key::Period);
        }
        assert_eq!(lips::tick_at(app.lips.head), 3);
        key(h, app, Key::K);
        let s = shown(app);
        assert!(s.keys.iter().any(|k| k.tick == 3), "{:?}", s.keys);
        assert_eq!(s.sheet.by, By::Hand);
        key(h, app, Key::Escape);
        assert!(app.lips.keys.is_empty());
        key(h, app, Key::J);
        assert_eq!(app.lips.head, 0.0, "the key before");
        key(h, app, Key::L);
        assert_eq!(lips::tick_at(app.lips.head), 3, "and the one after");
    });
}

#[test]
fn the_mouth_is_drawn_from_the_sound_and_put_back() {
    page("lips-draw", |h, app| {
        let came = shown(app).curve.clone();
        press(h, app, "tools-lips>##lips-from-sound");
        assert_eq!(shown(app).sheet.by, By::Loudness);
        press(h, app, "tools-lips>##lips-undo");
        assert_eq!(shown(app).curve, came);
    });
}

#[test]
fn the_mouth_is_matched_to_the_sound_by_a_press_and_put_back() {
    page_of("lips-match-press", spoken_map(), |h, app| {
        let s = shown(app);
        let came = s.curve.clone();
        let behind = app.lips_behind(&s);
        assert!(behind.as_ref().is_ok_and(|by| *by != 0), "the mouth is not with its sound yet: {behind:?}");
        h.into_sight(app, "pane-lips-properties", "pane-lips-properties>##lips-match");
        press(h, app, "pane-lips-properties>##lips-match");
        let now = shown(app);
        assert_ne!(now.curve, came);
        assert_eq!(app.lips_behind(&now), Ok(0));
        // Off now: they match.
        press(h, app, "pane-lips-properties>##lips-match");
        assert_eq!(shown(app).curve, now.curve);
        press(h, app, "tools-lips>##lips-undo");
        assert_eq!(shown(app).curve, came);
    });
}

#[test]
fn a_line_without_a_mouth_has_its_tools_and_the_first_gives_it_one() {
    page_of("lips-give", line_map(), |h, app| {
        assert_eq!(shown(app).sheet.by, By::Missing);
        press(h, app, "tools-lips>##lips-from-sound");
        let s = shown(app);
        assert_eq!((s.sheet.by, s.given), (By::Loudness, true));
        assert!(s.curve.iter().any(|&open| open > 0));
    });
}

#[test]
fn a_part_that_is_nothing_or_all_of_it_does_not_repeat() {
    assert_eq!(part([0.5, 1.0], 2.0), Some([0.5, 1.0]));
    assert_eq!(part([0.0, 2.0], 2.0), None);
    assert_eq!(part([1.0, 1.0], 2.0), None);
    assert_eq!(part([1.0, 0.5], 2.0), None, "it ends before it starts");
}
