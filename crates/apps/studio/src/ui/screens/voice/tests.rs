//! The Voice screen as a person works it: what stands in it, and what a
//! press and a key do. The maps and the voice are invented; nothing is
//! asked of a network or a model.

use std::time::Duration;

use super::*;
use crate::api::test_voices;
use crate::app::voice_lines::Pick;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button as Mouse, Step};

const FIRST: &str = r"sound\dialog\levels\test_level\mission\l01_0010_cor";

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Mouse::Left)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

/// `test` on Cortana's page. With `read`, her lines were read before.
fn page(name: &str, read: bool, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    test_voices(&mut app, true, read);
    app.open_voice("cortana");
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

/// The same with a line that has three takes, the first in front.
fn said(name: &str, test: impl FnOnce(&mut Headless, &mut App, u64)) {
    page(name, true, |h, app| {
        let id = app.new_line_start(None, Some("cortana"), "", "Hold on, Chief.").unwrap();
        app.new_line_generate(id, None, Some(3)).unwrap();
        app.new_line_run(Duration::from_secs(10));
        frames(h, app, 3);
        test(h, app, id);
    });
}

fn has(h: &Headless, part: &str) -> bool {
    h.scene.find(part).is_ok()
}

#[test]
fn the_page_has_its_voices_its_line_its_list_and_its_pane() {
    page("voice-parts", true, |h, app| {
        assert!(has_keys(app));
        for part in [
            "win:screen-voice",
            "win:pane-voice-voices",
            "win:pane-voice-properties",
            "tools-voice>###voice-new",
            "tools-voice>###voice-say-all",
            "tools-voice>##voice-play",
            "tools-voice>##voice-find",
            "##voice-words",
            "##voice-scene",
            "###voice-say",
            "###voice-line-0",
            "###voices-cortana",
            "###voices-johnson",
        ] {
            assert!(has(h, part), "{part}");
        }
        assert!(!has(h, "###voice-to-setup"), "she can speak");
    });
}

#[test]
fn a_line_is_typed_said_and_kept() {
    page("voice-say", true, |h, app| {
        press(h, app, "##voice-words");
        h.step(app, &Step::Type("Hold on.".into())).unwrap();
        frames(h, app, 3);
        let id = app.voices.new_lines.open.expect("typing starts the line");
        let lines = &app.voices.new_lines;
        let d = lines.draft(id).unwrap();
        let typed = (lines.drafts.len(), d.text.as_str(), d.context.as_str());
        assert_eq!(typed, (1, "Hold on.", ""), "one line, typed in its words and nowhere else: {:?}", d.becomes);
        press(h, app, "###voice-say");
        app.new_line_run(Duration::from_secs(10));
        frames(h, app, 3);
        for part in ["###voice-take-1", "###voice-take-2", "###voice-take-3", "###voice-take-1-keep"] {
            assert!(has(h, part), "{part}");
        }
        press(h, app, "###voice-take-2-keep");
        let kept = &app.voices.new_lines.draft(id).unwrap().kept;
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].take, 2);
        assert!(has(h, "###voice-kept-0"), "it says where the take went");
    });
}

#[test]
fn the_arrows_go_along_the_takes_and_return_keeps_the_one_in_front() {
    said("voice-takes", |h, app, id| {
        let front = |app: &App| app.voices.new_lines.draft(id).unwrap().front().unwrap().n;
        assert_eq!(front(app), 1);
        key(h, app, Key::LeftArrow);
        assert_eq!(front(app), 1, "there is none before the first");
        key(h, app, Key::RightArrow);
        assert_eq!(front(app), 2);
        key(h, app, Key::Space);
        assert!(app.sound_state().playing);
        key(h, app, Key::Escape);
        assert!(!app.sound_state().playing);
        key(h, app, Key::Enter);
        assert_eq!(app.voices.new_lines.draft(id).unwrap().kept[0].take, 2);

        let was = app.voices.new_lines.draft(id).unwrap().take(2).unwrap().seed;
        key(h, app, Key::A);
        app.new_line_run(Duration::from_secs(10));
        assert_ne!(app.voices.new_lines.draft(id).unwrap().take(2).unwrap().seed, was, "said another way");
        assert_eq!(app.voice_made("cortana").unwrap().len(), 4, "and the one before is still on the list");
        key(h, app, Key::C);
        assert!(app.sound_state().playing, "a real line, then the take");
    });
}

#[test]
fn the_arrows_go_down_the_lines_and_only_a_made_one_is_removed() {
    said("voice-lines", |h, app, _| {
        key(h, app, Key::DownArrow);
        assert_eq!(app.voices.view.picked, Some(Pick::Made(3)), "the newest first");
        assert!(has(h, "###voice-fact-0"), "the pane says what it is");
        key(h, app, Key::Delete);
        press(h, app, "###voice-remove-ok");
        assert_eq!(app.voice_made("cortana").unwrap().len(), 2);
        assert_eq!(app.voices.view.picked, None);

        app.voices.view.picked = Some(Pick::Real(FIRST.into()));
        frames(h, app, 2);
        key(h, app, Key::Delete);
        assert!(!has(h, "###voice-remove-ok"), "the game's own are not asked about");
        press(h, app, "###voice-picked-act");
        assert_eq!(draft(app, "cortana").unwrap().how.like.as_deref(), Some(FIRST));
        assert_eq!(app.voices.view.picked, None, "the new line is in front again");
    });
}

#[test]
fn a_made_line_comes_back_as_the_new_one() {
    said("voice-open", |h, app, id| {
        app.voices.view.picked = Some(Pick::Made(2));
        frames(h, app, 2);
        key(h, app, Key::Enter);
        let open = app.voices.new_lines.open.unwrap();
        assert_ne!(open, id);
        assert_eq!(draft(app, "cortana").unwrap().text, "Hold on, Chief.");
        assert!(has(h, "###voice-take-1-keep"));
    });
}

#[test]
fn a_voice_that_is_not_set_up_shows_its_steps() {
    page("voice-setup", false, |h, app| {
        assert_eq!(app.voices.pane, Shows::Setup);
        press(h, app, "###voice-step-read-level");
        // They are read beside the window.
        for _ in 0..500 {
            if app.voice_facts("cortana").unwrap().summary.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            frames(h, app, 1);
        }
        assert!(app.voice_facts("cortana").unwrap().summary.is_some(), "her lines were read");
        assert!(has(h, "###voice-step-listen"));
        assert!(has(h, "###voice-step-teach"), "what cannot be done yet is there, with why");
        key(h, app, Key::Key1);
        assert_eq!(app.voices.pane, Shows::Lines);
        key(h, app, Key::Key2);
        assert_eq!(app.voices.pane, Shows::Setup);
        assert!(has(h, "pane-voice-properties>##voice-cast-ends"));
    });
}

#[test]
fn a_mac_that_cannot_speak_says_so_over_the_takes() {
    page("voice-mute", true, |h, app| {
        let mut mute = crate::voice::fake::FakeLauncher::ready();
        mute.mute = true;
        app.voices.set_launcher(std::sync::Arc::new(mute));
        app.voice_look_again("cortana");
        app.voices.pane = Shows::Lines;
        frames(h, app, 3);
        assert!(has(h, "###voice-to-setup"));
        press(h, app, "###voice-to-setup");
        assert_eq!(app.voices.pane, Shows::Setup);
        press(h, app, "###voice-step-announcer");
        assert_eq!(app.voices.doc.as_deref(), Some(crate::app::voices::ANNOUNCER), "it goes there, and does not speak for her");
    });
}

#[test]
fn another_voice_is_a_press_away_and_has_its_own_line() {
    said("voice-other", |h, app, id| {
        press(h, app, "###voices-johnson");
        assert_eq!(app.voices.doc.as_deref(), Some("johnson"));
        assert!(!has(h, "###voice-take-1"), "her takes are not his");
        press(h, app, "###voices-cortana");
        assert_eq!(app.voices.new_lines.open, Some(id));
        assert!(has(h, "###voice-take-1"));
    });
}

#[test]
fn a_new_line_starts_with_one_key_and_the_old_one_waits() {
    page("voice-next", true, |h, app| {
        app.new_line_start(None, Some("cortana"), "", "Stay close.").unwrap();
        frames(h, app, 2);
        key(h, app, Key::N);
        let open = draft(app, "cortana").expect("another is open");
        assert!(open.text.is_empty());
        let rows = app.voice_rows("cortana", crate::app::voice_lines::Shown::ToSay, "").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].words.as_deref(), Some("Stay close."));
    });
}
