use super::*;
use crate::app::map_cards_tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Press, Step};

const WIDE: [f32; 2] = [1440.0, 900.0];
const ORDER: [&str; 5] = ["shared", "ascension", "lockout", "midship", "zanzibar"];

/// Two of five read, one of them the file the levels share.
fn begun(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.hold_reading(&ORDER, 2);
    app
}

fn click(label: &str) -> Step {
    Step::Click(label.into(), Press::Left)
}

#[test]
fn a_tile_a_level_and_only_one_that_is_read_opens() {
    let t = Temp::new("ready-tiles");
    let app = begun(&t);
    let reading = app.reading().unwrap();
    let shown = tiles(&app, Some(&reading));
    let states: Vec<_> = shown.iter().map(|tile| (tile.stem.as_str(), tile.state)).collect();
    assert_eq!(states, [
        ("ascension", LevelState::Read), ("lockout", LevelState::Now(Some(0.55))),
        ("midship", LevelState::Waiting), ("zanzibar", LevelState::Waiting),
    ]);
    assert!(progress_line(&app, &reading).starts_with("2 of 5 levels read. "));
}

#[test]
fn the_page_shows_the_levels_and_a_press_opens_one_that_is_read() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("ready-press");
    let mut app = begun(&t);
    h.capture(&mut app, 4).unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::GettingReady));
    for id in ["###page-home", "###page-getting-ready", "###ready-ascension", "###ready-zanzibar", "###ready-new", "###ready-home"] {
        h.scene.find(id).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    // Nine across in the drawing: the four are on one line.
    let [first, last] = ["###ready-ascension", "###ready-zanzibar"].map(|id| h.scene.find(id).unwrap().0);
    assert!((last[0] - first[0] - 280.5).abs() <= 1.0 && last[1] == first[1]);

    h.step(&mut app, &click("###ready-zanzibar")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::GettingReady), "it is not read yet");
    h.step(&mut app, &click("###ready-ascension")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_ne!(app.front_page(), Page::Link(LinkPage::GettingReady), "it opens");
}

#[test]
fn the_keys_go_between_the_levels_and_home() {
    assert_eq!(step(None, true, 9, 4), Some(0));
    assert_eq!(step(Some(0), true, 1, 4), Some(1));
    assert_eq!(step(Some(3), true, 1, 4), Some(3));
    assert_eq!(step(Some(1), false, 9, 4), Some(1));
    assert_eq!(step(None, true, 1, 0), None);
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("ready-keys");
    let mut app = begun(&t);
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(app.home_front());
    assert!(app.reading().is_some(), "leaving does not stop it");
}

#[test]
fn the_work_is_paused_and_put_in_front_from_the_page() {
    use crate::app::ready_work::Kind;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("ready-work");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.ready_work.hold(&[(Kind::Palettes, 20, 40, "Zanzibar"), (Kind::Plans, 3, 27, "Lockout")]);
    app.show_getting_ready();
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &click("###ready-pause")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(app.ready_work.is_paused());
    h.step(&mut app, &click("###ready-pause")).unwrap();
    h.step(&mut app, &click("###ready-first-plans")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(!app.ready_work.is_paused());
    assert_eq!(app.ready_work.rows()[0].key, "plans");
}
