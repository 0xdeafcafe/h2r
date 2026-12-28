//! The Playlists screen as a person works it: opening some, adding a map,
//! what typing and the keys do, and the way to Live.

use std::sync::Arc;

use hopper_edit::map_variants::levels;
use hopper_edit::players::Players;

use super::*;
use crate::app::live_account::tests::{Fake, serving};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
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

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

/// Type `words` over the ones in the field `part`.
fn write(h: &mut Headless, app: &mut App, part: &str, words: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Double)).unwrap_or_else(|e| panic!("{part}: {e}"));
    h.step(app, &Step::Type(words.into())).unwrap();
    key(h, app, Key::Enter);
}

/// `test` on the page, an admin signed in to a Live that serves the
/// built-in playlists. `open` opens those.
fn page(name: &str, open: bool, test: impl FnOnce(&mut Headless, &mut App, &Arc<Fake>)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    let (live, fake) = serving();
    app.live_account = live;
    if open {
        app.dispatch(Action::NewDefaultHopper);
    }
    app.dispatch(Action::OpenPage("playlists".into()));
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app, &fake);
}

fn playlist(app: &App) -> EditHopper {
    shown(app).expect("a playlist is open")
}

fn card(app: &App, n: usize) -> String {
    format!("screen-playlists>###playlist-entry-{}", playlist(app).records[n].key)
}

#[test]
fn with_nothing_open_the_page_says_where_playlists_come_from() {
    page("playlists-closed", false, |h, app, _| {
        assert!(!has_keys(app));
        for from in ["live", "lineup", "file", "blank"] {
            assert!(h.scene.find(&format!("screen-playlists>###playlist-from-{from}")).is_ok(), "{from}");
        }
        press(h, app, "screen-playlists>###playlist-from-live", Button::Left);
        assert!(app.hoppers.is_open() && has_keys(app));
        assert_eq!(playlist(app).title, "Rumble Pit");
        for part in ["win:pane-playlists-list", "win:pane-playlists-about", "tools-playlists>##playlist-add", "pane-playlists-list>###playlist-15"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
    });
}

#[test]
fn playlist_search_resets_keep_the_file_and_active_slot() {
    page("playlists-reset", true, |h, app, _| {
        let before = playlist(app);
        for (search, reset) in [
            ("pane-playlists-list>##playlist-find", "pane-playlists-list>###playlist-find-reset"),
            ("tools-playlists>##playlist-filter", "screen-playlists>###playlist-empty"),
        ] {
            press(h, app, search, Button::Left);
            h.step(app, &Step::Type("no such playlist".into())).unwrap();
            frames(h, app, 3);
            press(h, app, reset, Button::Left);
            assert!(h.scene.find("pane-playlists-list>###playlist-0").is_ok());
            assert!(h.scene.find(&card(app, 0)).is_ok());
            assert_eq!(playlist(app), before);
        }
    });
}

#[test]
fn playlist_groups_follow_the_descriptor_and_preserve_slot_numbers() {
    page("playlists-groups", true, |_, app, _| {
        let mut h = playlist(app);
        let slot = h.index;
        h.hopper_type = HopperType::Clan.raw();
        assert!(Section::of(&h) == Section::Ranked);
        h.hopper_type = HopperType::UnrankedTeams.raw();
        assert!(Section::of(&h) == Section::Unranked);
        h.clear = true;
        assert!(Section::of(&h) == Section::Free);
        assert_eq!(h.index, slot);
    });
}

#[test]
fn several_maps_are_added_from_one_list() {
    page("playlists-add", true, |h, app, _| {
        let was = playlist(app).records.len();
        press(h, app, "tools-playlists>##playlist-add", Button::Left);
        let (map, _) = levels().next().unwrap();
        for n in 1..=2 {
            press(h, app, &format!("###playlist-add-level-{map}"), Button::Left);
            let now = playlist(app).records;
            assert_eq!((now.len(), now.last().unwrap().id), (was + n, map));
        }
        key(h, app, Key::Escape);
        assert!(h.scene.find("pane-playlists-about>###playlist-level").is_ok(), "the new one is picked");
    });
}

#[test]
fn a_weight_typed_is_one_step_to_undo() {
    page("playlists-weight", true, |h, app, _| {
        let (was, id) = (playlist(app).records[0].weight(), playlist(app).records[0].key);
        write(h, app, &format!("screen-playlists>##playlist-weight-{id}"), "250");
        assert_eq!(playlist(app).records[0].weight(), 250);
        app.dispatch(Action::Undo);
        assert_eq!(playlist(app).records[0].weight(), was);
        assert!(!app.hoppers.can_undo());
    });
}

#[test]
fn the_keys_change_the_map_picked() {
    page("playlists-keys", true, |h, app, _| {
        let keys = |app: &App| playlist(app).records.iter().map(|r| r.key).collect::<Vec<_>>();
        let was = keys(app);
        let first = card(app, 0);
        press(h, app, &first, Button::Left);
        key(h, app, Key::Delete);
        assert_eq!(keys(app), was[1..], "taken out");
        key(h, app, Key::Delete);
        assert_eq!(keys(app), was[2..], "the next one was picked");
        key(h, app, Key::N);
        assert!(h.scene.find("##playlist-add-find").is_ok(), "N opens the levels to add");
        key(h, app, Key::Escape);
    });
}

#[test]
fn a_title_past_its_room_stays_as_typed_until_it_is_shortened() {
    page("playlists-title", true, |h, app, _| {
        // Two words: a double click picks one of them.
        app.hoppers.edit(|all| all[0].title = "Pit".into());
        frames(h, app, 2);
        write(h, app, "pane-playlists-about>##playlist-title", "The Rumble Pit of old");
        assert_eq!(playlist(app).title, "Pit", "the rejected draft is separate from the saved title");
        press(h, app, "pane-playlists-about>###playlist-title-cut", Button::Left);
        assert_eq!(playlist(app).title, "The Rumble Pit ");
        assert!(app.hoppers.errors().is_empty());
    });
}

#[test]
fn f2_on_a_playlist_edits_its_title() {
    page("playlists-f2", true, |h, app, _| {
        press(h, app, "pane-playlists-list>###playlist-0", Button::Left);
        key(h, app, Key::F2);
        h.hold(Key::ModCtrl, true);
        key(h, app, Key::A);
        h.hold(Key::ModCtrl, false);
        h.step(app, &Step::Type("Courtyard".into())).unwrap();
        key(h, app, Key::Enter);
        assert_eq!(playlist(app).title, "Courtyard");
        app.dispatch(Action::Undo);
        assert_eq!(playlist(app).title, "Rumble Pit");
    });
}

#[test]
fn sizes_that_would_not_fit_take_the_others_with_them() {
    page("playlists-players", true, |h, app, _| {
        write(h, app, "pane-playlists-about>##playlist-fewest", "9");
        let Some(Players::Alone { fewest, most }) = players::of(&playlist(app)) else { panic!("Rumble Pit has no teams") };
        assert!(fewest == 9 && most >= 9, "{fewest} to {most}");
        assert!(app.hoppers.errors().is_empty());
    });
}

#[test]
fn a_playlist_taken_off_comes_back() {
    page("playlists-kinds", true, |h, app, _| {
        press(h, app, "pane-playlists-list>###playlist-0", Button::Right);
        press(h, app, "###menu-playlist-off", Button::Left);
        assert!(playlist(app).clear);
        press(h, app, "screen-playlists>###playlist-restore", Button::Left);
        assert!(!playlist(app).clear && playlist(app).title == "Rumble Pit");
    });
}

#[test]
fn an_unused_slot_becomes_a_playlist() {
    // The built-in lineup fills every slot; a blank set has them all free.
    page("playlists-blank", false, |h, app, _| {
        press(h, app, "screen-playlists>###playlist-from-blank", Button::Left);
        press(h, app, "pane-playlists-list>###playlist-3", Button::Left);
        assert!(model::is_unused(&playlist(app)));
        let kind = &live_proto::hopper::defaults::templates()[0];
        press(h, app, &format!("screen-playlists>###playlist-kind-{}", kind.playlist_id), Button::Left);
        let made = playlist(app);
        assert_eq!((made.index, made.title.as_str(), made.records.len()), (3, kind.title, 1));
    });
}

#[test]
fn nothing_is_published_before_it_was_compared() {
    page("playlists-live", true, |h, app, fake| {
        let first = fake.playlists.lock().unwrap().clone();
        app.dispatch(Action::EditPlaylist(PlaylistEdit::Weight { playlist: 0, entry: 0, weight: 77 }));
        frames(h, app, 3);
        // The status line has no way to it until they are compared.
        let status_link = |h: &Headless| h.scene.find("##status-row>###live").is_ok();
        assert!(!app.playlist_live.read());
        assert!(!status_link(h));
        assert!(h.scene.find("win:pane-playlists-live").is_ok());
        press(h, app, "pane-playlists-live>###playlist-publish", Button::Left);
        assert_eq!(fake.playlists.lock().unwrap().bytes, first.bytes, "it is off until they are compared");
        press(h, app, "pane-playlists-live>###playlist-compare", Button::Left);
        assert_eq!(app.playlist_changes().len(), 1);
        assert!(status_link(h));
        assert!(h.scene.find("pane-playlists-live>###playlist-change-0").is_ok());
        press(h, app, "pane-playlists-live>###playlist-publish", Button::Left);
        assert_ne!(fake.playlists.lock().unwrap().bytes, first.bytes, "{:?}", app.playlist_live.last);
        press(h, app, "pane-playlists-live>###playlist-put-back", Button::Left);
        assert_eq!(fake.playlists.lock().unwrap().bytes, first.bytes, "{:?}", app.playlist_live.last);
    });
}

#[test]
fn nobody_but_an_admin_sees_them() {
    page("playlists-admin", true, |h, app, _| {
        app.live_account.sign_out().unwrap();
        frames(h, app, 3);
        assert!(h.scene.find("screen-playlists>###playlist-not-admin").is_ok());
        assert!(h.scene.find("win:pane-playlists-list").is_err());
    });
}

#[test]
fn the_weight_bar_changes_the_draft_and_the_filter_leaves_the_odds_alone() {
    page("playlists-bar", true, |h, app, _| {
        let before = playlist(app);
        let id = before.records[0].key;
        let part = format!("screen-playlists>##playlist-odds-{id}");
        let ([x, y, right, bottom], _) = h.scene.find(&part).unwrap();
        let start = before.records[0].weight();
        let fraction = if start > 100 { 0.06 } else { 0.93 };
        press(h, app, &format!("{},{}", x + (right - x) * fraction, (y + bottom) * 0.5), Button::Left);
        let after = playlist(app);
        assert_ne!(after.records[0].weight(), start);
        assert!(h.scene.find(&part).is_ok());
        let chances = model::chances(&after);
        let level = hopper_edit::map_variants::level_name(after.records[0].id);
        press(h, app, "tools-playlists>##playlist-filter", Button::Left);
        h.step(app, &Step::Type(level.to_string())).unwrap();
        frames(h, app, 3);
        assert!(h.scene.find(&part).is_ok());
        assert_eq!(chances, model::chances(&playlist(app)));
        key(h, app, Key::Escape);
        app.dispatch(Action::Undo);
        frames(h, app, 3);
        assert_eq!(playlist(app).records[0].weight(), start);
        assert!(h.scene.find(&part).is_ok());
    });
}
