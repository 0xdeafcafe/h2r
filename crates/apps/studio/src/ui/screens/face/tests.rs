//! My face as a person works it, over the invented line of `sound.mouth`'s
//! own tests and a face made from numbers.

use super::*;
use crate::api::sound::tests::mouth_map;
use crate::app::faces::tests::act_out;
use crate::app::tag_tests;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button as Hand, Step as Do};
use crate::ui::kit::two_up::Stand;

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Do::Click(part.to_owned(), Hand::Left)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Do::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn until(h: &mut Headless, app: &mut App, what: &str, ready: impl Fn(&App) -> bool) {
    for _ in 0..1000 {
        if ready(app) {
            return frames(h, app, 3);
        }
        frames(h, app, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("{what} never came");
}

/// `test` on My face of the invented line.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, mouth_map(), tag_tests::registry());
    app.audition.headless = true;
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"snd!").expect("the invented sound").id;
    let mut actions = Vec::new();
    crate::ui::tags::go_to_tag(&app, tag, &mut actions);
    for action in actions {
        app.dispatch(action);
    }
    super::tag::show(&mut app, "face");
    until(&mut h, &mut app, "the sound", |app| app.lips_sound().is_some());
    assert!(app.faces_in_front());
    test(&mut h, &mut app);
}

/// The same with a take that is read, on Clean up.
fn cleans(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    page(name, |h, app| {
        act_out(app, 2.0);
        press(h, app, "Clean up###face-step-2");
        until(h, app, "the take", |app| app.faces.taken().is_some_and(|t| t.heard.is_some()));
        test(h, app);
    });
}

#[test]
fn the_camera_is_off_until_a_person_turns_it_on() {
    page("face-off", |h, app| {
        frames(h, app, 10);
        assert!(!app.faces.looking() && !app.faces.busy());
        for part in ["win:pane-face-camera", "win:pane-face-you", "pane-face-camera>##face-look", "tools-face>###lips-speaker"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
    });
}

#[test]
fn clean_up_has_its_takes_its_timeline_and_its_choices() {
    cleans("face-parts", |h, _app| {
        for part in [
            "win:pane-face-takes",
            "win:pane-face-timeline",
            "win:pane-face-properties",
            "tools-face>###face-next",
            "pane-face-takes>##face-best",
            "pane-face-timeline>##face-play",
            "pane-face-timeline>##face-slice",
            "pane-face-timeline>###face-words-for-all",
            "pane-face-properties>###face-from-words",
            "pane-face-properties>##face-smooth",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
    });
}

#[test]
fn the_keys_turn_the_views_and_go_from_guess_to_guess() {
    cleans("face-keys", |h, app| {
        key(h, app, Key::Key1);
        assert_eq!(app.faces.two.stand, Stand::Side);
        key(h, app, Key::Key4);
        assert_eq!(app.faces.two.stand, Stand::Second);
        let points = app.faces.points;
        key(h, app, Key::P);
        assert_ne!(app.faces.points, points);
        let guess = guesses(app)[0];
        key(h, app, Key::G);
        assert_eq!(guess_here(app), Some(guess));
        assert_eq!(chosen(app).map(|s| (s.from, s.to)), Some((guess.from, guess.to)));
        key(h, app, Key::Enter);
        assert!(!guesses(app).contains(&guess), "it looks right");
    });
}

#[test]
fn a_press_says_what_a_guess_comes_from_and_undo_takes_it_back() {
    cleans("face-from", |h, app| {
        key(h, app, Key::G);
        let (from, to) = chosen(app).map(|s| (s.from, s.to)).unwrap();
        press(h, app, "pane-face-properties>###face-from-sound");
        assert_eq!(app.faces.settings().unwrap().stretches, [Stretch { from, to, source: SourceTrack::Sound, weights: None }]);
        app.dispatch(crate::app::Action::Undo);
        frames(h, app, 2);
        assert!(app.faces.settings().unwrap().stretches.is_empty());
    });
}

#[test]
fn the_line_gets_the_take_by_two_presses() {
    cleans("face-put", |h, app| {
        press(h, app, "tools-face>###face-next");
        assert_eq!(app.faces.step, Step::PutIn);
        let off = app.faces_put_off();
        assert_eq!(off, None, "the button is on");
        h.into_sight(app, "pane-face-put", "pane-face-put>###face-put");
        press(h, app, "pane-face-put>###face-put");
        let put = app.faces.doc().is_some_and(|d| d.edits.now().is_put());
        let off = app.faces_put_off();
        assert!(put, "said {:?}, off {off:?}, on {:?}", app.faces.said, app.faces.step);
    });
}

#[test]
fn seconds_and_ticks_are_the_games() {
    for n in 0..200 {
        assert_eq!(tick(secs(n)), n);
    }
}
