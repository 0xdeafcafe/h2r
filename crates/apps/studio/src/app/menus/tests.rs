use super::places::{Place, name_of};
use super::*;

const OURS: &str = "signin-code";

#[test]
fn a_new_preview_starts_with_a_player_shield_and_sensor_without_binoculars() {
    let mut app = App::new();
    let player = Front::Hud(r"ui\hud\masterchief".to_owned());
    let state = app.menus_hud_state(&player);
    assert!(state.gate);
    assert_eq!(state.masks()[0] & 0x1c00, 0x1800);
    let mut through_glass = state.clone();
    through_glass.words[0] |= 0x0400;
    app.dispatch(Action::HudState(Box::new(through_glass)));
    assert_ne!(app.menus_hud_state(&player).masks()[0] & 0x0400, 0);
}

#[test]
fn every_view_and_size_has_a_word_of_its_own() {
    for view in View::ALL {
        assert_eq!(View::from_key(view.key()), Some(view));
    }
    for size in Size::ALL {
        assert_eq!(Size::from_key(size.key()), Some(size));
    }
}

#[test]
fn a_window_of_ones_own_keeps_to_its_ends() {
    let mut app = App::new();
    app.run_menus(MenusAction::Own(9000));
    assert_eq!((app.menus.size, app.menus.window().size), (Size::Own, [OWN[1], 480]));
    app.run_menus(MenusAction::Own(1));
    assert_eq!(app.menus.window().size, [OWN[0], 480]);
}

#[test]
fn all_sizes_have_the_shapes_of_the_game_and_a_phone() {
    let mut menus = Menus::default();
    let sizes = |menus: &Menus| menus.windows().iter().map(|w| w.size).collect::<Vec<_>>();
    let all = sizes(&menus);
    assert_eq!(&all[..3], &WINDOWS.map(|w| w.size));
    assert_eq!(all.len(), 4);
    (menus.size, menus.own) = (Size::Own, 1001);
    assert_eq!(sizes(&menus)[4], [1001, 480]);
    menus.own = WINDOWS[1].size[0];
    assert_eq!(sizes(&menus).len(), 4, "one that is there already is not there twice");
}

#[test]
fn a_size_shows_one_window_again() {
    let mut app = App::new();
    app.run_menus(MenusAction::AllSizes(true));
    assert!(app.shapes_shown());
    app.run_menus(MenusAction::Size(Size::Wide));
    assert!(!app.shapes_shown());
    assert_eq!(app.menus_windows().unwrap().len(), 1);
    app.run_menus(MenusAction::Size(Size::Tv));
    assert!(app.menus_windows().is_none(), "the picture is the window");
}

#[test]
fn string_ids_stand_in_for_whichever_words_there_are() {
    let mut app = App::new();
    app.run_menus(MenusAction::Say(Say::In(Language::German)));
    app.run_menus(MenusAction::Ids(true));
    assert_eq!(app.menus.said(), Say::Ids);
    app.run_menus(MenusAction::Ids(false));
    assert_eq!(app.menus.said(), Say::In(Language::German));
    assert_eq!(app.menus.language, Language::German, "it is the one that is typed");
    app.run_menus(MenusAction::Say(Say::Longest));
    assert_eq!(app.menus.language, Language::German);
}

#[test]
fn the_players_say_whose_corner_a_hud_has() {
    let mut app = App::new();
    for (players, mode) in [(1, Mode::Full), (2, Mode::Half), (3, Mode::Quarter), (4, Mode::Quarter)] {
        app.run_menus(MenusAction::Players(players));
        assert_eq!(app.hud.state.mode, mode, "{players}");
    }
}

#[test]
fn design_opens_the_one_picked_and_another_view_leaves_it_picked() {
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    app.open_page("ui").unwrap();
    let front = Front::Ours(OURS.to_owned());
    app.run_menus(MenusAction::Pick(front.clone()));
    assert_eq!((app.menus_view(), app.menus_picked()), (View::Screens, Some(front.clone())));
    app.run_menus(MenusAction::View(View::Design));
    assert_eq!((app.menus_view(), app.menus_open()), (View::Design, Some(front.clone())));
    app.run_menus(MenusAction::View(View::Flow));
    assert_eq!((app.menus_view(), app.menus_open()), (View::Flow, None));
    assert_eq!(app.menus_picked(), Some(front));
}

#[test]
fn a_place_is_where_a_player_meets_it() {
    let menu = |tag: &str| Place::of(&Front::Menu(tag.to_owned()));
    assert_eq!(menu(r"ui\screens\game_shell\main_menu\main_menu"), Place::MainMenu);
    assert_eq!(menu(r"ui\screens\multiplayer\mp_menu\mp_menu"), Place::InGame);
    assert_eq!(Place::of(&Front::Hud("x".into())), Place::Hud);
    assert_eq!(name_of(&Front::Menu(r"ui\screens\a\pause_menu_screen".into())), "Pause menu");
}

#[test]
fn every_screen_of_ours_is_in_one_place() {
    let mut app = App::new();
    let all = app.menus_screens();
    let count = all.iter().map(|(_, rows)| rows.len()).sum::<usize>();
    assert!(count > 20, "{count}");
    let names: std::collections::HashSet<_> = all.iter().flat_map(|(_, rows)| rows).map(|row| row.front.clone()).collect();
    assert_eq!(names.len(), count);
    assert!(all.windows(2).all(|two| two[0].0 < two[1].0), "in the order a player comes to them");
}

/// The first screen drawn beside the table of strings opens the menus'
/// document, and what is typed in the table is taken back on either page.
#[cfg(feature = "native")]
#[test]
fn the_strings_stay_the_page_when_a_screen_is_picked_and_undo_has_their_words() {
    use crate::app::string_drafts::DraftKey;
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    app.open_page("strings").unwrap();
    app.dispatch(Action::Menus(MenusAction::Pick(Front::Ours(OURS.to_owned()))));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Strings));
    app.sync_bench();
    assert_eq!(app.front_page(), Page::Link(LinkPage::Strings), "the next frame keeps the Strings page in front");
    let typed = |app: &mut App| {
        let key = DraftKey { map: "tiny".into(), language: "en".into(), id: "0x01".into(), package: "mine".into() };
        app.string_drafts.set(key, "Hi".into());
        app.dispatch(Action::Undo);
        assert!(app.string_drafts.is_empty(), "{:?}", app.front_page());
    };
    typed(&mut app);
    app.open_page("ui").unwrap();
    assert_eq!(app.front_page(), Page::Doc(Doc::Ui));
    typed(&mut app);
}

/// A menu stayed picked with nothing drawing it, so whatever was asked of it
/// was "still being read" for ever.
#[cfg(feature = "native")]
#[test]
fn a_closed_page_picks_nothing_and_the_same_screen_draws_again() {
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    let front = Front::Ours(OURS.to_owned());
    for _ in 0..2 {
        app.open_page("ui").unwrap();
        app.dispatch(Action::Menus(MenusAction::Pick(front.clone())));
        assert_eq!(app.menus_picked(), Some(front.clone()));
        assert!(app.menus_motion(&front).is_some(), "{:?}", app.ui_screens.last);
        app.close_doc(Doc::Ui);
        assert_eq!(app.menus_picked(), None);
    }
}
