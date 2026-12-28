use scenario_edit::fixture;
use sky_weather::When;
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

fn now(app: &App) -> (Weather, f32) {
    let now = app.weather_now().expect("a sky");
    (now.weather, now.amount)
}

#[test]
fn words_give_a_level_its_weather_in_one_step_and_undo_takes_it_all_back() {
    let (_t, mut app) = open("weather-words");
    let (sky, fog) = (app.level_sky().cloned(), app.session.fog().cloned());
    let done = app.weather_words("raining at dusk").unwrap();
    assert_eq!(done.is, "Rain, 18:50");
    assert_eq!(app.weather_said().as_deref(), Some("Rain, 18:50"));
    assert_ne!(app.session.fog().cloned(), fog, "a level of the disc has its air in its fog");
    assert!(app.environment_undo_redo(true));
    assert_eq!((app.level_sky().cloned(), app.session.fog().cloned()), (sky, fog));
    assert!(!app.environment_undo_redo(true), "it was the one step");
    assert!(app.environment_undo_redo(false));
    assert_eq!(app.weather_said().as_deref(), Some("Rain, 18:50"));
}

#[test]
fn a_locked_row_is_left_alone_until_it_is_let_go() {
    let (_t, mut app) = open("weather-locked");
    app.weather_set(&Pick::of(Weather::Fair, 0.5)).unwrap();
    let (wind, air) = (app.level_sky().unwrap().wind.clone(), app.session.fog().unwrap().air.clone());
    app.weather_lock(Row::Wind, true);
    app.weather_lock(Row::Fog, true);
    let done = app.weather_set(&Pick::of(Weather::Storm, 1.0)).unwrap();
    assert!(!done.rows.contains(&Row::Wind) && !done.rows.contains(&Row::Fog), "{:?}", done.rows);
    assert_eq!((&app.level_sky().unwrap().wind, &app.session.fog().unwrap().air), (&wind, &air));
    app.weather_lock(Row::Wind, false);
    assert_eq!(app.weather_locked(), [Row::Fog]);
    app.weather_set(&Pick::of(Weather::Storm, 1.0)).unwrap();
    assert_ne!(app.level_sky().unwrap().wind, wind);
}

#[test]
fn a_drag_of_how_much_is_one_step() {
    let (_t, mut app) = open("weather-much");
    assert!(app.weather_much(0.4, true).is_err(), "there is no weather yet");
    app.weather_set(&Pick::of(Weather::Rain, 0.2)).unwrap();
    for (n, amount) in [0.3, 0.5, 0.9].into_iter().enumerate() {
        app.weather_much(amount, n == 0).unwrap();
    }
    assert!((now(&app).1 - 0.9).abs() < 0.01);
    assert!(app.environment_undo_redo(true));
    assert!((now(&app).1 - 0.2).abs() < 0.01);
}

#[test]
fn words_that_mean_nothing_change_nothing_and_are_named() {
    let (_t, mut app) = open("weather-unknown");
    let sky = app.level_sky().cloned();
    let why = app.weather_words("elephants").unwrap_err();
    assert!(why.contains("elephants"), "{why}");
    assert_eq!(app.level_sky().cloned(), sky);
    let done = app.weather_words("elephants in the snow").unwrap();
    assert!(done.notes.iter().any(|note| note.contains("elephants")));
    assert_eq!(now(&app).0, Weather::Snow);
}

#[test]
fn the_sky_before_the_last_change_is_shown_and_not_put_back() {
    let (_t, mut app) = open("weather-before");
    assert_eq!(app.sky_before(), Err(NOT_CHANGED));
    app.weather_set(&Pick { hour: Some(When::Noon), ..Pick::of(Weather::Clear, 0.7) }).unwrap();
    assert_eq!(app.sky_before(), Err(BUILT_WITH), "it had none of its own");
    let clear = app.level_sky().cloned().unwrap();
    app.weather_words("raining at dusk").unwrap();
    let rain = app.level_sky().cloned();
    assert_eq!(app.sky_before().as_deref(), Ok("Clear, 12:00"));
    app.sky_before_show();
    assert_eq!(*app.sky_asked().expect("it is in the picture"), clear);
    assert_eq!(app.level_sky().cloned(), rain, "the level keeps its own");
    assert!(app.environment_undo_redo(true));
    assert_eq!(app.sky_before(), Err(BUILT_WITH), "the step before is the newest now");
}

#[test]
fn a_weather_that_is_pointed_at_is_in_the_picture_alone() {

    let (_t, mut app) = open("weather-trying");
    app.weather_set(&Pick { hour: Some(When::Noon), ..Pick::of(Weather::Clear, 0.7) }).unwrap();
    let sky = app.level_sky().cloned();
    for _ in 0..4_000 {
        app.weather_show(Weather::Storm);
        level_docs::tick(&mut app, Instant::now());
        if app.pairing.environment.own.look().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let worn = app.pairing.environment.own.look().expect("it was never drawn");
    assert_eq!(sky_weather::now(&worn.sky, 12.0).weather, Weather::Storm);
    assert_eq!(app.level_sky().cloned(), sky, "the level keeps its own");
    app.show_nothing();
    level_docs::tick(&mut app, Instant::now());
    assert!(app.pairing.environment.own.look().is_none());
}

#[test]
fn a_weather_keeps_the_sky_the_level_was_built_with() {
    use sky_edit::{Backdrop, Cut, Kind, Layer, Piece};
    let (_t, mut app) = open("weather-own-sky");
    let cliffs = Layer::new("cliffs", Kind::Piece(Piece::new(Cut::Own { mesh: "cliffs".into() }, [90.0, 0.0, 4.0])));
    app.weather_built_with(Sky { backdrop: Backdrop::Plain([0.0; 3].into()), horizon: false, layers: vec![cliffs.clone()], ..Sky::default() });
    app.weather_set(&Pick::of(Weather::Rain, 0.7)).unwrap();
    assert_eq!(app.level_sky().unwrap().layer("cliffs"), Some(&cliffs));
}

#[test]
fn a_sky_that_cannot_be_opened_is_not_replaced() {
    let (_t, mut app) = open("weather-no-disc");
    app.pairing.environment.own.has_a_sky_tag();
    let why = app.weather_set(&Pick::of(Weather::Rain, 0.7)).unwrap_err();
    assert!(why.contains("nothing was changed"), "{why}");
    assert_eq!(app.level_sky(), None);
}
