//! Game content as a person works it: the cards, the list and the pane,
//! and what a press on each does.

use super::*;
use crate::app::game_setup::game_type::Lens;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str, button: Button) {
    h.step(app, &Step::Click(part.to_owned(), button)).unwrap_or_else(|e| panic!("{part}: {e}"));
    frames(h, app, 3);
}

/// `test` on the page, with the game's own game types and the examples.
fn page(test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.open_page("game-content").unwrap();
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

fn cards(h: &Headless) -> usize {
    h.scene.items.iter().filter(|i| i.label.contains("###content-row-")).count()
}

#[test]
fn the_page_has_its_tools_its_cards_and_its_panes() {
    page(|h, app| {
        for part in [
            "tools-game-content>##content-new",
            "tools-game-content>##content-playtest",
            "tools-game-content>##content-search",
            "screen-game-content>###content-row-type:slayer",
            "pane-game-content-types>###content-from-built-in",
            "win:pane-game-content-about",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.find("###content-about-open").is_err(), "nothing is picked yet");
        press(h, app, "screen-game-content>###content-row-type:slayer", Button::Left);
        assert_eq!(app.game_setup.content_selected.as_deref(), Some("type:slayer"));
        assert_eq!(app.front_doc(), Some(Doc::GameContent), "one press only picks it");
        assert!(h.scene.find("pane-game-content-about>###content-about-open").is_ok());
        assert!(h.scene.find("pane-game-content-about>###content-preset-0").is_ok(), "its presets are listed");
    });
}

#[test]
fn a_double_press_opens_the_script_and_a_preset_its_own_page() {
    page(|h, app| {
        press(h, app, "screen-game-content>###content-row-type:slayer", Button::Double);
        assert_eq!(app.front_doc(), Some(Doc::Rules));
        assert_eq!(app.game_setup.game_type.lens, Lens::Rules);
        app.open_page("game-content").unwrap();
        frames(h, app, 3);
        press(h, app, "pane-game-content-about>###content-preset-1", Button::Left);
        assert_eq!(app.game_setup.game_type.lens, Lens::Presets);
        let second = app.game_content_rows().into_iter().find(|r| r.id == "type:slayer").unwrap().presets[1].clone();
        assert_eq!(app.game_setup.presets.selected, Some(second));
    });
}

#[test]
fn the_list_narrows_the_cards_and_a_type_in_it_is_picked() {
    page(|h, app| {
        let all = cards(h);
        press(h, app, "pane-game-content-types>###content-from-example", Button::Left);
        assert_eq!(app.game_setup.content_origin, Some(Origin::Example));
        assert!(cards(h) > 0 && cards(h) < all);
        press(h, app, "pane-game-content-types>###content-type-type:ctf", Button::Left);
        assert_eq!(app.game_setup.content_origin, None, "its card is not among the examples");
        assert_eq!(app.game_setup.content_selected.as_deref(), Some("type:ctf"));
    });
}

#[test]
fn a_search_with_nothing_offers_the_way_back() {
    page(|h, app| {
        app.game_setup.content_query = "no such game type".into();
        frames(h, app, 3);
        assert_eq!(cards(h), 0);
        press(h, app, "screen-game-content>###content-no-match", Button::Left);
        assert!(app.game_setup.content_query.is_empty() && cards(h) > 0);
    });
}

#[test]
fn with_none_of_your_own_the_page_offers_to_start_one() {
    page(|h, app| {
        press(h, app, "pane-game-content-types>###content-from-package", Button::Left);
        press(h, app, "screen-game-content>###content-none-yours", Button::Left);
        press(h, app, "###rules-new-blank", Button::Double);
        assert_eq!(app.front_doc(), Some(Doc::Rules), "the new script is on its own page");
    });
}

#[test]
fn play_waits_for_a_level_and_says_so() {
    let mut app = App::new();
    let rows = app.game_content_rows();
    let slayer = rows.iter().find(|r| r.id == "type:slayer").unwrap();
    assert_eq!(app.game_content_refusal(slayer, RowAction::Playtest).as_deref(), Some("Open a level first: the game plays it there"));
}

#[test]
fn the_groups_are_the_packages_then_the_games_own() {
    let mut app = App::new();
    let mut rows = app.game_content_rows();
    let mut mine = rows[0].clone();
    (mine.origin, mine.source, mine.title) = (Origin::Package, "Package harbour".into(), "Mine".into());
    rows.push(mine);
    let names: Vec<String> = groups(&rows).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["harbour", "Built in", "Examples"]);
}

#[test]
fn switching_collections_preserves_the_picked_type() {
    page(|h, app| {
        press(h, app, "screen-game-content>###content-row-type:slayer", Button::Left);
        press(h, app, "tools-game-content>###content-collection-0", Button::Left);
        assert!(objects::showing(app));
        assert!(h.scene.items.iter().any(|i| i.label.contains("object-search")));
        assert!(h.scene.find("win:pane-game-content-objects").is_ok(), "the object catalogue has its own shelf");
        assert!(h.scene.find("pane-game-content-types>###object-game-types-built-in-Built in").is_ok(), "built-in game types have a branch in Content");
        press(h, app, "tools-game-content>###content-collection-1", Button::Left);
        assert_eq!(app.game_setup.content_selected.as_deref(), Some("type:slayer"));
        assert!(h.scene.find("pane-game-content-about>###content-about-open").is_ok());
    });
}
