//! The Captures screen as a person works it: what stands in it, and what a
//! press and a key do. No game runs.

use super::*;
use crate::app::films::tests::{write_film, write_png};
use crate::app::films::{Kind, ShotMeta};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str, button: Button) {
    h.step(app, &Step::Click(part.to_owned(), button)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: K) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

/// `test` on the library of a data root with two films and a screenshot of
/// the first of them. Its paths are the films', the longest first, and the
/// screenshot's.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App, [PathBuf; 3])) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let root = dir.0.join("data");
    std::fs::create_dir_all(root.join("films/screenshots")).unwrap();
    let [long, short] = ["long", "short"].map(|n| root.join(format!("films/{n}.h2film")));
    write_film(&long, "lockout", 30 * 600);
    write_film(&short, "ascension", 30 * 60);
    let shot = root.join("films/screenshots/film-1.png");
    let meta = ShotMeta { map: Some("lockout".into()), film: Some(long.display().to_string()), ..ShotMeta::default() };
    write_png(&shot, 64, 36, &meta.texts());
    let mut app = App::new();
    app.set_data_root(root.clone());
    app.films.rescan_now(&root);
    app.dispatch(crate::app::Action::OpenFilms);
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app, [long, short, shot]);
}

fn there(h: &Headless, parts: &[&str]) {
    for part in parts {
        assert!(h.scene.find(part).is_ok(), "{part}");
    }
}

#[test]
fn the_library_has_its_tools_its_pictures_and_its_panes() {
    page("captures-parts", |h, app, _| {
        there(
            h,
            &[
                "win:screen-captures",
                "win:pane-captures-show",
                "win:pane-captures-properties",
                "tools-captures>##captures-find",
                "tools-captures>##captures-refresh",
                "captures-grid>##captures-item-0",
                "captures-grid>##captures-item-1",
            ],
        );
        assert_eq!(context(app), Some(Context::Captures));
    });
}

#[test]
fn a_press_picks_and_a_level_narrows() {
    page("captures-pick", |h, app, [long, ..]| {
        app.films.kind = Kind::Films;
        frames(h, app, 2);
        press(h, app, "captures-grid>##captures-item-0", Button::Left);
        assert_eq!(app.films.selected(), Some(&Key::File(long.clone())), "the newest is first");
        assert!(app.pairing.requests.is_empty(), "a pick starts nothing");
        key(h, app, K::RightArrow);
        assert_ne!(app.films.selected(), Some(&Key::File(long)), "the arrows go on");
        // The levels are in the order of their names: Ascension first.
        press(h, app, "captures-show>##captures-level-0", Button::Left);
        assert_eq!(app.films.only.map.as_deref(), Some("ascension"));
        assert_eq!(app.films.items().len(), 1);
        press(h, app, "captures-show>##captures-level-0", Button::Left);
        assert!(!app.films.only.any(), "pressed again it shows all");
    });
}

#[test]
fn a_film_is_deleted_once_it_is_said_yes_to() {
    page("captures-delete", |h, app, [_, short, _]| {
        app.films.kind = Kind::Films;
        frames(h, app, 2);
        for answer in ["cancel", "ok"] {
            press(h, app, "captures-grid>##captures-item-1", Button::Left);
            key(h, app, K::Delete);
            assert!(short.is_file(), "it is asked first");
            if answer == "cancel" {
                press(h, app, "##captures-delete-cancel", Button::Left);
                assert!(short.is_file());
            }
        }
        press(h, app, "##captures-delete-ok", Button::Left);
        assert!(!short.exists());
        assert_eq!(app.films.films.len(), 1);
    });
}

#[test]
fn a_clip_is_marked_and_saved_with_no_game() {
    page("captures-clip", |h, app, [long, ..]| {
        app.show_film(&long);
        frames(h, app, 4);
        there(h, &["win:screen-captures", "win:pane-captures-list", "win:pane-captures-timeline", "win:pane-captures-properties"]);
        assert_eq!(context(app), Some(Context::Film));
        for (part, times) in [("captures-on", 2), ("captures-in", 1), ("captures-on", 3), ("captures-out", 1), ("captures-save", 1)] {
            for _ in 0..times {
                press(h, app, &format!("pane-captures-timeline>##{part}"), Button::Left);
            }
        }
        let clip = &app.films.clips.first().expect("a clip was saved").clip;
        assert_eq!((clip.from_tick, clip.to_tick), (20 * 30, 50 * 30));
        assert!(app.pairing.requests.is_empty(), "nothing was started");
        assert!(matches!(app.films.selected(), Some(Key::Clip { .. })), "it is picked");
        there(h, &["##captures-clip-name-field", "##captures-clip-0", "##captures-in", "##captures-out", "##captures-take", "##captures-camera-0", "##captures-camera-2"]);
        press(h, app, "##captures-fit", Button::Left);
        assert!(matches!(app.films.selected(), Some(Key::Clip { .. })));
        // Undo takes it out of Theater's list again.
        app.films.step(true).unwrap();
        assert!(app.films.clips.is_empty());
    });
}

#[test]
fn a_screenshot_opens_large_and_goes_back() {
    page("captures-shot", |h, app, [.., shot]| {
        app.dispatch(crate::app::Action::OpenShot(shot));
        frames(h, app, 4);
        there(h, &["win:screen-captures", "win:pane-captures-properties", "tools-captures>##captures-fit"]);
        assert_eq!(context(app), Some(Context::Captures));
        press(h, app, "##captures-all", Button::Left);
        there(h, &["win:pane-captures-show"]);
    });
}

#[test]
fn a_film_that_is_gone_says_so() {
    page("captures-gone", |h, app, [long, ..]| {
        app.show_film(&long.with_file_name("none.h2film"));
        frames(h, app, 4);
        press(h, app, "screen-captures>##captures-gone", Button::Left);
        there(h, &["win:pane-captures-show"]);
    });
}
