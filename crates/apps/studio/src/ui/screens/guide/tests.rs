use dear_imgui_rs::Key;

use super::*;
use crate::app::guide::START;
use crate::app::map_cards_tests::Temp;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

const WIDE: [f32; 2] = [1440.0, 900.0];

fn click(label: &str) -> Step {
    Step::Click(label.into(), Button::Left)
}

fn begun(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.open_page("guide").unwrap();
    app
}

#[test]
fn a_card_shows_what_it_opens_and_read_opens_its_page() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("guide-card");
    let mut app = begun(&t);
    h.capture(&mut app, 4).unwrap();
    assert_eq!(app.page_title(app.front_page()), "Getting started");
    for id in ["###guide-page-sound", "###guide-step-disc", "###guide-make-game-type"] {
        h.scene.find(id).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    h.step(&mut app, &click("###guide-make-sound")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.guide_page(), START, "a press on the card only picks it");
    h.step(&mut app, &click("###guide-read")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.guide_page(), "make-sound");
    assert!(h.scene.find("###guide-make-sound").is_err() && h.scene.find("win:pane-guide-guide-opens").is_err());
    // Its editor's page is the next to read, and its tab has that name.
    h.step(&mut app, &click("###guide-next-sound")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!((app.guide_page(), app.page_title(app.front_page()).as_str()), ("sound", "Sound"));
}

#[test]
fn the_keys_go_between_cards_read_and_go_home() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("guide-keys");
    let mut app = begun(&t);
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &Step::Key(Key::RightArrow, 1)).unwrap();
    h.step(&mut app, &Step::Key(Key::Space, 1)).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.guide_page(), "make-building");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Home));
}

#[test]
fn the_search_lists_the_pages_that_say_it() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("guide-find");
    let mut app = begun(&t);
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &click("##guide-find")).unwrap();
    h.step(&mut app, &Step::Type("waveform".into())).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.scene.find("###guide-page-sound").unwrap();
    assert!(h.scene.find("###guide-page-sky").is_err() && h.scene.find("###guide-folder-Make").is_err());
    h.step(&mut app, &Step::Type(" zzz".into())).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.step(&mut app, &click("###guide-none")).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.scene.find("###guide-page-sky").unwrap();
}

/// Every page draws, wide and narrow.
#[test]
fn every_page_draws() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1000.0, 700.0], 1.0) else { return };
    let t = Temp::new("guide-all");
    let mut app = begun(&t);
    for shelf in [Shelf::Alone, Shelf::Make, Shelf::Editors, Shelf::Keeping] {
        for id in guide::pages(shelf) {
            app.open_guide(id).unwrap();
            h.capture(&mut app, 2).unwrap();
            assert_eq!(app.guide_page(), id);
        }
    }
}

#[test]
fn a_step_past_the_last_card_stays() {
    assert_eq!([step(9, true, 1), step(7, true, 5), step(2, false, 5), step(7, false, 5)], [9, 7, 2, 2]);
}

#[test]
fn the_guide_bar_copies_the_article_fits_the_page_and_follows_history() {
    use crate::app::interact::Clip;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("guide-bar");
    let mut app = begun(&t);
    app.open_guide("sound").unwrap();
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &click("##guide-copy")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(matches!(app.clip(), Some(Clip::Text(words)) if words.starts_with("# Sound") && words.contains("What is where")));
    h.step(&mut app, &click("##guide-fit")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(h.scene.find("###guide-page-sound").is_err());
    h.step(&mut app, &click("##guide-back")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.guide_page(), START);
    h.scene.find("###guide-step-disc").unwrap();
    h.step(&mut app, &click("##guide-forward")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(app.guide_page(), "sound");
    h.step(&mut app, &click("##guide-fit")).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.scene.find("###guide-page-sound").unwrap();
}

#[test]
fn a_try_makes_practice_and_its_buttons_empty_it_and_throw_it_away() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    // Tall enough for the whole right pane, whose foot Practice is.
    let Ok(mut h) = Headless::new([1440.0, 1500.0], 1.0) else { return };
    let t = Temp::new("guide-practice");
    let mut app = begun(&t);
    h.capture(&mut app, 4).unwrap();
    // The one thing to make that needs no level, and so no disc.
    h.step(&mut app, &click("###guide-make-game-type-try")).unwrap();
    h.capture(&mut app, 3).unwrap();
    assert!(app.practice().things.is_some() && app.practice().saves);
    assert_ne!(app.front_page(), Page::Link(LinkPage::Guide), "its editor is in front");
    app.open_page("guide").unwrap();
    h.capture(&mut app, 3).unwrap();
    h.step(&mut app, &click("###guide-practice-again")).unwrap();
    h.capture(&mut app, 3).unwrap();
    assert!(app.practice().things == Some(0) && app.practice().before, "a clean one, and the old one kept");
    h.step(&mut app, &click("###guide-practice-throw")).unwrap();
    h.capture(&mut app, 3).unwrap();
    assert!(app.practice().things.is_none() && !app.practice().saves);
    assert!(h.scene.find("###guide-practice-throw").is_err());
}

#[test]
fn the_outline_picks_a_card_and_shows_what_it_opens() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("guide-outline");
    let mut app = begun(&t);
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &click("On this page###guide-right-")).unwrap();
    h.capture(&mut app, 3).unwrap();
    h.step(&mut app, &click("###guide-outline-hud")).unwrap();
    h.capture(&mut app, 3).unwrap();
    assert!(h.scene.find("win:pane-guide-guide-opens").is_ok(), "what it opens is in front");
}
