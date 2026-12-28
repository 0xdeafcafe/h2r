//! The looks of the level's own water (docs/apps/studio/water-and-sky.md, "The
//! Water tool").

use level_mood::{Ask, Mood, Row};
use timeline::host_clock::Instant;
use water_edit::Shape;

use super::*;
use crate::app::level_file;
use crate::app::shell_tests::{Temp, level_app};

fn sheet(x: f32) -> Shape {
    Shape::Rectangle { at: [x, 0.0], size: [4.0; 2], turn: 0.0, z: 1.0 }
}

/// A level with one sheet of water, a lake.
fn app(t: &Temp) -> (App, String) {
    let mut app = level_app(&t.0);
    let id = app.pool_new(sheet(0.0)).unwrap();
    (app, id)
}

fn look(app: &App, id: &str) -> Look {
    let name = app.water_look_of(Some(id)).unwrap();
    app.level_water().unwrap().look(&name).unwrap()
}

fn preset(name: &str) -> Look {
    Look::preset(name).unwrap()
}

#[test]
fn a_look_by_a_share_with_another_in_it_is_a_step_each() {
    let t = Temp::new("water-look");
    let (mut app, id) = app(&t);
    let on = Some(id.as_str());
    app.water_look_pick(on, "sea", false).unwrap();
    assert_eq!(look(&app, &id), preset("sea"), "a card gives all of its look");
    for (n, strong) in [0.9, 0.7, 0.5].into_iter().enumerate() {
        app.water_look_strong(on, strong, n == 0).unwrap();
    }
    assert!(look(&app, &id).waves.height < preset("sea").waves.height);
    app.water_look_mix(on, Some(("ice melt".into(), 0.2)), true).unwrap();
    let now = app.water_look_now("sea").unwrap();
    assert_eq!((now.wear.strong, now.wear.mix.clone()), (0.5, Some(("ice melt".to_owned(), 0.2))));
    assert!(now.changed.is_empty() && now.off.is_none());
    assert!(app.environment_undo_redo(true));
    assert!(app.environment_undo_redo(true));
    assert_eq!((look(&app, &id), app.water_look_now("sea").unwrap().wear), (preset("sea"), Wear::whole("sea")), "the drag was one step");
    assert!(app.water_look_strong(None, 0.5, true).is_err(), "the next water has none yet");
    assert!(app.water_look_mix(on, Some(("soup".into(), 0.2)), true).is_err());
}

#[test]
fn what_is_locked_or_changed_by_hand_stays() {
    let t = Temp::new("water-look-hand");
    let (mut app, id) = app(&t);
    let on = Some(id.as_str());
    app.water_look_lock(Part::Colour, true).unwrap();
    app.water_look_pick(on, "sea", false).unwrap();
    let is = look(&app, &id);
    assert_eq!((is.colour, is.clarity), (preset("lake").colour, preset("sea").clarity));
    app.pools_do(&[Op::PutLook { look: Look { shine: 0.4, ..is }, at: None }]).unwrap();
    assert_eq!(app.water_look_now("sea").unwrap().changed, [Part::Colour, Part::Shine]);
    app.water_look_strong(on, 0.5, true).unwrap();
    let is = look(&app, &id);
    assert_eq!((is.colour, is.shine), (preset("lake").colour, 0.4));
    app.water_look_back(on, Part::Shine).unwrap();
    assert_eq!(app.water_look_now("sea").unwrap().changed, [Part::Colour]);
}

#[test]
fn all_water_takes_a_look_together_and_words_change_it() {
    let t = Temp::new("water-look-all");
    let (mut app, id) = app(&t);
    let other = app.pool_new(sheet(9.0)).unwrap();
    app.water_look_pick(Some(&id), "marsh", true).unwrap();
    assert_eq!((look(&app, &id), look(&app, &other)), (preset("marsh"), preset("marsh")));
    assert!(app.environment_undo_redo(true));
    assert_eq!(look(&app, &other), preset("lake"), "and it is one step");
    let unknown = app.water_look_words(Some(&id), "a rough dark sea with penguins", false).unwrap();
    assert!(unknown[0].contains("penguins"));
    let is = look(&app, &id);
    assert!(is.waves.height > preset("sea").waves.height && is.colour[1] < preset("sea").colour[1]);
    assert_eq!(look(&app, &other), preset("lake"));
    assert!(app.water_look_words(Some(&id), "elephants", false).is_err());
}

#[test]
fn water_goes_with_the_mood_until_it_is_told_not_to() {
    let t = level_file::tests::Temp::with("water-look-mood", &scenario_edit::fixture::fixture_with_spare(*b"DECR"));
    let mut app = t.open();
    level_docs::tick(&mut app, Instant::now());
    let id = app.pool_new(sheet(0.0)).unwrap();
    app.water_look_strong(Some(&id), 0.5, true).unwrap();
    let half = look(&app, &id);
    app.mood_set(Ask { strong: 1.0, ..Ask::of(Mood::BigStorm) }).unwrap();
    assert_eq!(look(&app, &id), Look { name: "lake".into(), ..preset("sea") });
    let now = app.water_look_now("lake").unwrap();
    assert_eq!((now.mood.as_deref(), now.changed.len()), (Some("Big storm"), 0));
    assert!(now.off.is_some_and(|why| why.contains("Goes with the mood")));
    // Off, it has the mood it had and takes no other.
    app.water_go_with_mood(false).unwrap();
    assert_eq!(app.mood_locked(), [Row::Water]);
    app.mood_set(Ask { strong: 1.0, ..Ask::of(Mood::Tropical) }).unwrap();
    assert_eq!(look(&app, &id).colour, preset("sea").colour);
    app.water_go_with_mood(true).unwrap();
    assert_eq!(look(&app, &id).colour, preset("shallows").colour);
    app.mood_clear().unwrap();
    assert_eq!((look(&app, &id), app.water_look_now("lake").unwrap().wear.strong), (half, 0.5), "and it is as it was before any mood");
}
