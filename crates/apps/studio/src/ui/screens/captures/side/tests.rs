use std::path::Path;

use dear_imgui_rs::Key as K;

use crate::app::App;
use crate::app::films::{ClipRow, Key, tests::write_film};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

const START: &str = "captures-side>##captures-clip-from-field";
const END: &str = "captures-side>##captures-clip-to-field";
const FIRST: &str = "captures-side>###captures-clip-0";
const SECOND: &str = "captures-side>###captures-clip-1";

fn properties(test: impl FnOnce(&mut Headless, &mut App, &Path, [ClipRow; 2])) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new("capture-properties");
    let root = dir.0.join("data");
    let films = root.join("films");
    std::fs::create_dir_all(&films).unwrap();
    let film = films.join("main.h2film");
    write_film(&film, "ascension", 30 * 120);
    write_film(&films.join("other.h2film"), "lockout", 30 * 120);
    let mut app = App::new();
    app.set_data_root(root.clone());
    app.films.rescan_now(&root);
    let first = app.films.add_clip(&film, 20 * 30, 40 * 30, Some("Opening")).unwrap();
    let second = app.films.add_clip(&film, 60 * 30, 80 * 30, Some("The bridge")).unwrap();
    app.dispatch(crate::app::Action::OpenFilms);
    app.show_film(&film);
    app.films.pick(Some(Key::of_clip(&first)));
    h.frames(&mut app, 4).unwrap();
    test(&mut h, &mut app, &film, [first, second]);
}

fn click(h: &mut Headless, app: &mut App, target: &str) {
    h.step(app, &Step::Click(target.to_owned(), Button::Left)).unwrap();
}

fn key(h: &mut Headless, app: &mut App, key: K) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    h.frames(app, 3).unwrap();
}

fn picked(app: &App) -> &ClipRow {
    app.films.clip_at(app.films.selected().expect("a capture is picked")).expect("the picked clip still exists")
}

#[test]
fn keyboard_entry_keeps_the_chosen_clip_and_escape_cancels() {
    properties(|h, app, _, [first, _]| {
        let steps = app.films.steps(true).count();
        for (finish, from) in [(K::Escape, 20 * 30), (K::Enter, 25 * 30)] {
            click(h, app, START);
            assert!(crate::ui::kit::number::number_typing().is_some(), "the start field has the keyboard");
            h.step(app, &Step::Key(K::End, 1)).unwrap();
            h.step(app, &Step::Key(K::Backspace, 12)).unwrap();
            h.step(app, &Step::Type("25".into())).unwrap();
            assert_eq!(picked(app).clip.from_tick, first.clip.from_tick, "typing leaves the saved clip alone");
            key(h, app, finish);
            assert_eq!(picked(app).clip.from_tick, from);
            assert_eq!(picked(app).clip.to_tick, first.clip.to_tick);
            assert_eq!(app.films.steps(true).count(), steps + usize::from(finish == K::Enter));
            assert!(h.scene.find(START).is_ok());
            assert!(h.scene.find(END).is_ok());
        }
    });
}

#[test]
fn scrubbing_writes_one_undo_step_only_on_release() {
    properties(|h, app, _, [first, _]| {
        let steps = app.films.steps(true).count();
        let (_, [x, y]) = h.scene.find(START).unwrap();
        for cancel in [true, false] {
            h.mouse([x, y], false);
            h.frames(app, 1).unwrap();
            h.mouse([x, y], true);
            h.frames(app, 1).unwrap();
            for dx in [12.0, 21.0, 30.0] {
                h.mouse([x + dx, y], true);
                h.frames(app, 1).unwrap();
                assert_eq!(picked(app), &first, "the saved range stays put through a scrub");
                assert_eq!(app.films.steps(true).count(), steps);
            }
            if cancel {
                key(h, app, K::Escape);
            }
            h.mouse([x + 30.0, y], false);
            h.frames(app, 3).unwrap();
            if cancel {
                assert_eq!(picked(app), &first);
                assert_eq!(app.films.steps(true).count(), steps);
            }
        }
        assert!(picked(app).clip.from_tick > first.clip.from_tick);
        assert_eq!(picked(app).clip.to_tick, first.clip.to_tick);
        assert_eq!(app.films.steps(true).count(), steps + 1);
        app.films.step(true).unwrap();
        assert_eq!(app.films.clip_at(&Key::of_clip(&first)), Some(&first));
    });
}

#[test]
fn siblings_pick_the_editor_and_keep_its_film_context() {
    properties(|h, app, film, [first, second]| {
        for part in ["captures-side>###captures-game", "captures-side>###captures-who-band", FIRST, SECOND] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        click(h, app, SECOND);
        assert_eq!(picked(app), &second);
        key(h, app, K::UpArrow);
        assert_eq!(picked(app), &first);
        assert!(app.pairing.requests.is_empty());

        let other_film = film.with_file_name("other.h2film");
        let other = app.films.add_clip(&other_film, 30, 90, Some("Elsewhere")).unwrap();
        app.films.pick(Some(Key::of_clip(&other)));
        h.frames(app, 3).unwrap();
        assert!(h.scene.find(START).is_err(), "another film's clip has no fields in this film");
        assert!(h.scene.find(FIRST).is_ok());
        assert!(h.scene.find(SECOND).is_ok());
    });
}
