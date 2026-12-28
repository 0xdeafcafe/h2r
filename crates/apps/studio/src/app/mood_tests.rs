use scenario_edit::fixture;
use sky_edit::{Backdrop, Cut, Fog, Kind, Layer, Piece, Sky};
use timeline::host_clock::Instant;

use super::super::environment::level_docs;
use super::super::level_file::tests::Temp;
use super::*;

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"DECR"));
    let mut app = t.open();
    level_docs::tick(&mut app, Instant::now());
    (t, app)
}

/// A level whose own sky is a dome and cliffs, as the disc has them.
fn with_a_sky(name: &str) -> (Temp, App) {
    let (t, mut app) = open(name);
    let piece = |id: &str| Layer::new(id, Kind::Piece(Piece::new(Cut::Own { mesh: id.into() }, [90.0, 0.0, 4.0])));
    let sky = Sky {
        backdrop: Backdrop::Plain([0.0; 3].into()),
        horizon: false,
        layers: vec![piece("dome"), piece("cliffs")],
        fog: vec![Fog::everywhere("air", 20.0, 500.0, 0.4)],
        ..Sky::default()
    };
    app.weather_built_with(sky);
    (t, app)
}

fn pieces(app: &App) -> Vec<String> {
    app.level_sky().expect("a sky").layers.iter().filter(|l| matches!(l.kind, Kind::Piece(_))).map(|l| l.id.clone()).collect()
}

#[test]
fn a_mood_keeps_the_levels_own_sky_and_undo_takes_all_of_it_back() {
    let (_t, mut app) = with_a_sky("mood-own-sky");
    let was = (app.level_sky().cloned(), app.session.fog().cloned(), app.pairing.environment.draft.clone());
    app.mood_set(Ask::of(Mood::GoldenHour)).unwrap();
    assert_eq!(pieces(&app), ["dome", "cliffs"]);
    assert_eq!(app.mood_said().as_deref(), Some("Golden hour"));
    assert_ne!(app.pairing.environment.draft.grade, Grade::default());
    assert!(app.environment_undo_redo(true));
    assert_eq!((app.level_sky().cloned(), app.session.fog().cloned(), app.pairing.environment.draft.clone()), was);
    assert_eq!(app.mood_said(), None);
    assert!(!app.environment_undo_redo(true), "it was the one step");
    assert!(app.environment_undo_redo(false));
    assert_eq!(app.mood_said().as_deref(), Some("Golden hour"));
    assert_ne!(app.pairing.environment.draft.grade, Grade::default(), "Redo brings the contrast back too");
}

#[test]
fn a_drag_of_how_strong_is_one_step_and_keeps_what_was_changed_by_hand() {
    let (_t, mut app) = with_a_sky("mood-strong");
    assert!(app.mood_strong(0.4, true).is_err(), "there is no mood yet");
    app.mood_set(Ask::of(Mood::Dust)).unwrap();
    app.level_sky_edit(&sky_edit::Op::Number { name: "wind.speed".into(), value: 9.0.into() }).unwrap();
    let changed = |app: &mut App| app.mood_rows().into_iter().filter(|r| r.changed).map(|r| r.row).collect::<Vec<_>>();
    assert_eq!(changed(&mut app), [Row::Wind]);
    for (n, strong) in [0.7, 0.5, 0.3].into_iter().enumerate() {
        app.mood_strong(strong, n == 0).unwrap();
    }
    let wind = |app: &App| sky_edit::day::at(&app.level_sky().unwrap().wind.speed, 12.0);
    assert_eq!(wind(&app), 9.0);
    assert!(app.environment_undo_redo(true));
    assert_eq!(app.mood_now().unwrap().strong, level_mood::USUAL, "the drag was one step");
    app.mood_set(Ask::of(Mood::BigStorm)).unwrap();
    assert_ne!(wind(&app), 9.0, "another mood brings its own");
}

#[test]
fn a_mood_that_is_pointed_at_is_in_the_picture_alone() {
    let (_t, mut app) = with_a_sky("mood-show");
    let was = app.level_sky().cloned();
    app.mood_show(Mood::MoonlitNight);
    assert!(app.sky_asked().expect("it is in the picture").layer("cliffs").is_some());
    assert_eq!(app.level_sky().cloned(), was);
}

#[test]
fn retail_lighting_says_what_it_leaves_out() {
    let (_t, mut app) = with_a_sky("mood-retail");
    app.mood_set(Ask::of(Mood::BigStorm)).unwrap();
    app.pairing.engine.lighting = Some(Lighting::Retail);
    let off = |app: &mut App, row: Row| app.mood_rows().into_iter().find(|r| r.row == row).unwrap().off;
    assert_eq!(off(&mut app, Row::Falls), Some(RETAIL));
    assert_eq!(off(&mut app, Row::Contrast), Some(RETAIL));
    assert_eq!(off(&mut app, Row::Tint), None);
    assert_eq!(off(&mut app, Row::Water), Some(NO_WATER));
}
