//! The Games page as a person works it: what stands in it in each state,
//! and what a press and a key do. No disc is read and nothing is converted.

use cmd_import::{Install, Kind, Scan, Source};

use super::*;
use crate::app::content_sources::{Found, source_id};
use crate::app::games::tests::{source, stored};
use crate::app::home_attention::failed_import_fixture;
use crate::app::map_cards_tests::Temp;
use crate::app::shortcuts::Context;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

const LIST: &str = "win:screen-games";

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

fn has(h: &Headless, part: &str) -> bool {
    h.scene.find(part).is_ok()
}

/// `test` on the page over `sources`, with Halo 2 as it was converted.
fn page(name: &str, sources: Vec<Source>, test: impl FnOnce(&mut Headless, &mut App, Vec<String>)) {
    with(
        name,
        move |t, app| {
            let ids = sources.iter().map(source_id).collect();
            let found = Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]);
            app.set_content_for_shot(found.with_state(Kind::Halo2Xbox, Install::UpToDate));
            ids
        },
        test,
    );
}

fn with<T>(name: &str, ready: impl FnOnce(&Temp, &mut App) -> T, test: impl FnOnce(&mut Headless, &mut App, T)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let t = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let out = ready(&t, &mut app);
    app.open_page("games").unwrap();
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app, out);
}

fn three() -> Vec<Source> {
    vec![
        source(Kind::Halo2Xbox, "/discs/halo2.iso", &["ascension", "lockout", "zanzibar"]),
        source(Kind::Halo1Ce, "/discs/custom", &["timberland"]),
        source(Kind::Halo3Xbox, "/discs/halo3.iso", &["010_jungle"]),
    ]
}

fn on(app: &mut App) -> Option<String> {
    let rows = app.games_rows();
    app.games_picked(&rows).map(|r| r.id.clone())
}

#[test]
fn the_page_has_its_list_its_levels_and_its_panes() {
    page("games-parts", three(), |h, app, ids| {
        for part in [LIST, "win:pane-games-levels", "win:pane-games-details", "###games-add", "###games-look", "##games-find", "###games-show-0"] {
            assert!(has(h, part), "{part}");
        }
        for id in &ids {
            assert!(has(h, &format!("###games-row-{id}")), "{id}");
            let label = format!("games-row-{id}");
            assert_eq!(h.controls.iter().filter(|c| c.label == label).count(), 1, "one grid audit for {id}");
        }
        for n in 0..3 {
            assert!(has(h, &format!("###games-level-{n}")), "the levels of the first, {n}");
        }
        assert!(has_keys(app) && Context::ALL.contains(&Context::Games));
    });
}

#[test]
fn two_lines_per_game_and_two_complete_rows_of_levels() {
    let names = [
        "ascension", "lockout", "zanzibar", "beavercreek", "burial_mounds", "coagulation",
        "colossus", "cyclotron", "foundation", "headlong", "midship", "waterworks",
    ];
    page("games-fit", vec![source(Kind::Halo2Xbox, "/discs/halo2.iso", &names)], |h, _, ids| {
        let bounds = |id: &str| h.scene.find(id).unwrap().0;
        let row = bounds(&format!("###games-row-{}", ids[0]));
        let action = bounds(&format!("###games-row-{}-act", ids[0]));
        assert_eq!(row[3] - row[1], 36.0);
        assert_eq!((action[1], action[3]), (row[1], row[3]));
        assert!(has(h, "###games-size-name"), "Details keeps the source size beside the full table");
        let levels = bounds("win:pane-games-levels");
        let first = bounds("###games-level-0");
        let last = bounds("###games-level-11");
        assert!(last[1] >= first[3] && last[3] <= levels[3] - size::FOOT_TAB, "{first:?} {last:?} {levels:?}");
    });
}

#[test]
fn a_press_picks_a_game_and_the_arrows_go_on_to_its_levels() {
    page("games-pick", three(), |h, app, ids| {
        press(h, app, &format!("###games-row-{}", ids[1]), Button::Left);
        assert_eq!(on(app).as_ref(), Some(&ids[1]));
        assert!(has(h, "###games-convert"), "what it needs is said at the right");
        assert!(app.content_progress().is_none(), "a pick starts nothing");
        key(h, app, K::UpArrow);
        assert_eq!(on(app).as_ref(), Some(&ids[0]));
        key(h, app, K::RightArrow);
        assert_eq!(app.imports.picked.as_deref(), Some("ascension"));
        key(h, app, K::RightArrow);
        assert_eq!(app.imports.picked.as_deref(), Some("lockout"));
        key(h, app, K::LeftArrow);
        key(h, app, K::LeftArrow);
        assert_eq!(app.imports.picked, None, "left of the first is the list again");
        key(h, app, K::DownArrow);
        assert_eq!(on(app).as_ref(), Some(&ids[1]));
    });
}

#[test]
fn a_level_let_go_on_the_tabs_opens_and_one_that_waits_does_not() {
    page("games-drag", three(), |h, app, ids| {
        let drag = |h: &mut Headless, app: &mut App, level: usize, to: &str| {
            for step in [Step::Hover(format!("###games-level-{level}")), Step::Down, Step::Move(to.into()), Step::Up, Step::Wait(2)] {
                h.step(app, &step).unwrap();
            }
        };
        drag(h, app, 1, LIST);
        assert!(app.recent_levels().is_empty(), "the list takes nothing");
        drag(h, app, 1, "win:##document-tabs");
        let opened: Vec<String> = app.recent_levels().iter().map(|r| r.with.to_json_pub()["map"].to_string()).collect();
        assert!(opened.len() == 1 && opened[0].contains("lockout"), "{opened:?}");
        app.open_page("games").unwrap();
        frames(h, app, 3);
        press(h, app, &format!("###games-row-{}", ids[2]), Button::Left);
        drag(h, app, 0, "win:##document-tabs");
        assert_eq!(app.recent_levels().len(), 1, "it opens once it is converted");
    });
}

#[test]
fn a_search_finds_a_level_and_its_game() {
    page("games-find", three(), |h, app, ids| {
        app.imports.query = "zanzi".into();
        frames(h, app, 3);
        assert!(has(h, &format!("###games-row-{}", ids[0])) && !has(h, &format!("###games-row-{}", ids[2])));
        assert!(has(h, "###games-level-0") && !has(h, "###games-level-1"), "only the level that fits");
        app.imports.query = "nothing at all".into();
        frames(h, app, 3);
        press(h, app, "###games-everything", Button::Left);
        assert!(app.imports.query.is_empty() && has(h, &format!("###games-row-{}", ids[2])));
    });
}

#[test]
fn a_level_that_failed_says_why_and_can_be_left_alone() {
    with(
        "games-red",
        |_, app| failed_import_fixture(app),
        |h, app, ()| {
            for part in ["###games-retry", "###games-leave", "###games-show-log"] {
                assert!(has(h, part), "{part}");
            }
            press(h, app, "###games-show-log", Button::Left);
            assert!(has(h, "win:pane-games-log"));
            press(h, app, "###games-show-1", Button::Left);
            assert_eq!(app.imports.show, Show::Needs);
            for _ in 0..3 {
                press(h, app, "###games-leave", Button::Left);
            }
            assert!(app.games_rows().iter().all(|r| !r.needs()));
            assert!(has(h, "###games-everything"), "nothing needs anybody any more");
            // It would only fail: there is no Halo 2 to stand on.
            app.imports.show = Show::All;
            frames(h, app, 2);
            key(h, app, K::U);
            assert!(has(h, "###games-heard"), "why it did not start is said over the list");
            press(h, app, "###games-heard", Button::Left);
            assert_eq!(app.games.said, None);
        },
    );
}

#[test]
fn a_level_that_is_picked_can_be_converted_by_itself() {
    page("games-one", three(), |h, app, ids| {
        // Another game is on, so what is asked for waits.
        app.install_for_test(&ids[1], None);
        press(h, app, &format!("###games-row-{}", ids[2]), Button::Left);
        key(h, app, K::RightArrow);
        assert!(has(h, "###games-level-convert"), "its details offer it");
        press(h, app, "###games-level-convert", Button::Left);
        assert_eq!(app.games_json()["waiting"], serde_json::json!([ids[2]]));
        assert!(!has(h, "###games-level-leave"), "it did not fail");
    });
}

#[test]
fn a_box_offers_to_convert_the_picked_levels_together() {
    let mut sources = three();
    sources[2] = source(Kind::Halo3Xbox, "/discs/halo3.iso", &["010_jungle", "020_base"]);
    page("games-box", sources, |h, app, ids| {
        // Let the conversion wait without reading a source or writing a level.
        app.install_for_test(&ids[1], None);
        press(h, app, &format!("###games-row-{}", ids[2]), Button::Left);
        let (first, _) = h.scene.find("###games-level-0").unwrap();
        let (_, second) = h.scene.find("###games-level-1").unwrap();
        h.mouse([first[0] - 3.0, first[1] - 3.0], true);
        frames(h, app, 1);
        h.mouse(second, true);
        frames(h, app, 1);
        h.mouse(second, false);
        frames(h, app, 3);
        assert!(has(h, "Convert 2 picked###games-convert-picked"));
        press(h, app, "###games-convert-picked", Button::Left);
        assert_eq!(app.games_json()["waiting"], serde_json::json!([ids[2]]));
    });
}

#[test]
fn a_level_is_started_from_another_once_it_has_a_name() {
    page("games-start-page", three(), |h, app, _| {
        key(h, app, K::RightArrow);
        assert!(!has(h, "games-level-file"), "picking a level does not open its menu");
        assert!(has(h, "###games-level-start"), "its details offer it");
        press(h, app, "###games-level-start", Button::Left);
        assert!(has(h, "###games-start-ok"));
        press(h, app, "###games-start-cancel", Button::Left);
        assert!(!has(h, "###games-start-ok") && app.new_map_running().is_none(), "nothing was made");
        // The disc of this list is not there, which is said in the dialog.
        press(h, app, "###games-level-start", Button::Left);
        press(h, app, "###games-start-ok", Button::Left);
        assert!(has(h, "###games-start-ok") && app.new_map_running().is_none(), "it stays open, with the reason");
    });
}

#[test]
fn a_level_that_lacks_a_file_can_have_it_copied_in() {
    let ready = |t: &Temp, app: &mut App| {
        let store = ::content::store::tags_root(&t.0.join("data")).join("halo1");
        std::fs::create_dir_all(&store).unwrap();
        let why = "timberland.map: needs bitmaps.map (4 bitmap tags) in one folder; none has them (looked in /discs/custom)";
        std::fs::write(store.join("errors.txt"), format!("error\ttimberland\tscnr\ttimberland\t{why}\n")).unwrap();
        app.imports_forget();
        app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources: three(), unknown: vec![] }, vec![]).with_state(Kind::Halo2Xbox, Install::UpToDate));
        [0, 1].map(|n| source_id(&three()[n]))
    };
    with("games-copy-in-page", ready, |h, app, [halo2, id]| {
        assert_eq!(on(app).as_ref(), Some(&id), "the game that needs somebody is picked first");
        assert!(has(h, "###games-copy-in"));
        press(h, app, &format!("###games-row-{halo2}"), Button::Left);
        assert!(!has(h, "###games-copy-in"), "Halo 2 lacks nothing");
        press(h, app, &format!("###games-row-{id}"), Button::Left);
        assert!(has(h, "###games-copy-in") && !has(h, "###games-retry"), "the banner offers to find the file");
        press(h, app, &format!("###games-row-{id}"), Button::Right);
        assert!(has(h, "###games-copy-in") && has(h, "###games-retry"));
        assert!(has(h, "###games-show-log"));
        key(h, app, K::Escape);
        app.games.said = Some(crate::app::games::Said::NotCopied("There is no bitmaps.map at /halo".to_owned()));
        frames(h, app, 3);
        press(h, app, "###games-heard", Button::Left);
        assert!(app.games.said.is_none());
        // Something else is converted, so what is asked for waits.
        app.install_for_test("something else", None);
        assert!(has(h, "###games-try-failed") && has(h, "###games-do-all"));
        press(h, app, "###games-try-failed", Button::Left);
        assert_eq!(app.games_json()["waiting"], serde_json::json!([id]));
    });
}

#[test]
fn converted_levels_are_deleted_and_had_back() {
    let ready = |t: &Temp, app: &mut App| {
        let sources = vec![source(Kind::Halo2Xbox, "/discs/halo2.iso", &["lockout"]), source(Kind::Halo3Xbox, "/discs/halo3.iso", &["chill", "guardian"])];
        let id = source_id(&sources[1]);
        app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]).with_state(Kind::Halo2Xbox, Install::UpToDate));
        stored(app, h1_store::key::Game::Halo3, "1", &["chill", "guardian"], &[]);
        app.games.away.disk = Some(100 << 30);
        id
    };
    with("games-delete-page", ready, |h, app, id| {
        let open = |app: &mut App| app.games_rows().iter().find(|r| r.id == id).map(Row::open);
        assert!(!has(h, "###games-delete-some"), "Halo 2 has nothing ick made");
        press(h, app, &format!("###games-row-{id}"), Button::Left);
        key(h, app, K::RightArrow);
        key(h, app, K::Delete);
        assert_eq!(open(app), Some(1), "one level goes at once, since it can come back");
        assert!(has(h, "###games-undo-delete") && has(h, "###games-free-room") && has(h, "###games-level-back"));
        let places = |h: &Headless| ["###games-undo-delete", "###games-level-back"].map(|part| h.scene.find(part).unwrap().1);
        let before = places(h);
        app.wait_games_away();
        frames(h, app, 3);
        assert_eq!(places(h), before, "the room is worked out meanwhile, and moves no button");
        press(h, app, "###games-undo-delete", Button::Left);
        assert_eq!(open(app), Some(2));
        assert!(!has(h, "###games-undo-delete"));

        key(h, app, K::D);
        assert!(has(h, "###games-delete-ok"));
        press(h, app, "###games-delete-ok", Button::Left);
        assert_eq!(open(app), Some(2), "none is ticked");
        press(h, app, "###games-delete-all", Button::Left);
        press(h, app, "###games-delete-ok", Button::Left);
        assert_eq!((open(app), has(h, "###games-delete-ok")), (Some(0), false));
        key(h, app, K::Z);
        assert_eq!(open(app), Some(2));

        // With the disk nearly full it can't be undone, so it is asked.
        app.games.away.disk = Some(1 << 30);
        key(h, app, K::Delete);
        assert!(has(h, "###games-delete-ok") && open(app) == Some(2));
        press(h, app, "###games-delete-cancel", Button::Left);
        assert_eq!((open(app), has(h, "###games-undo-delete")), (Some(2), false));
    });
}

#[test]
fn a_move_of_the_converted_levels_is_gone_on_with_from_the_page() {
    let ready = |t: &Temp, app: &mut App| {
        let data = t.0.join("data");
        std::fs::create_dir_all(data.join("tags")).unwrap();
        std::fs::write(data.join("tags/repo.txt"), "h2 tag repository\n").unwrap();
        std::fs::create_dir_all(t.0.join("big")).unwrap();
        app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources: three(), unknown: vec![] }, vec![]).with_state(Kind::Halo2Xbox, Install::UpToDate));
        ark_install::keep::begin(&data, Some(&t.0.join("big"))).unwrap();
        t.0.join("big")
    };
    with("games-keep-page", ready, |h, app, big| {
        assert!(has(h, "###games-keep-on") && has(h, "###games-keep-leave"), "it was begun, and ick was closed");
        press(h, app, "###games-keep-on", Button::Left);
        app.wait_games_keep();
        frames(h, app, 3);
        assert!(!has(h, "###games-keep-on") && app.games_kept().elsewhere);
        std::fs::rename(&big, big.with_file_name("away")).unwrap();
        app.games_keep_look();
        frames(h, app, 3);
        assert!(has(h, "###games-keep-look") && has(h, "###games-keep-find"));
        std::fs::rename(big.with_file_name("away"), &big).unwrap();
        press(h, app, "###games-keep-look", Button::Left);
        assert!(!has(h, "###games-keep-look"));
    });
}

#[test]
fn try_again_is_only_what_failed() {
    let t = Temp::new("games-again");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    failed_import_fixture(&mut app);
    let store = app.games_rows()[0].store.unwrap();
    app.games_leave_alone(store, "010_jungle", false);
    assert_eq!(again(&app.games_rows()[0]), What::levels(["020_base", "030_outskirts"]));
}

#[test]
fn a_conversion_that_runs_can_not_be_taken_off() {
    page("games-runs", three(), |h, app, ids| {
        app.install_for_test(&ids[2], None);
        press(h, app, &format!("###games-row-{}", ids[2]), Button::Left);
        // By the whole id: "Converted" has one that starts the same.
        assert!(!h.scene.items.iter().any(|i| i.label.ends_with("###games-convert")), "it is under way");
        key(h, app, K::Delete);
        assert!(!has(h, "###games-take-off-ok"));
        press(h, app, &format!("###games-row-{}", ids[1]), Button::Left);
        press(h, app, &format!("###games-row-{}-act", ids[1]), Button::Left);
        assert_eq!(app.games_json()["waiting"], serde_json::json!([ids[1]]), "a second one waits");
    });
}

#[test]
fn a_game_goes_off_the_list_once_it_is_said_yes_to() {
    page("games-off", three(), |h, app, ids| {
        for answer in ["cancel", "ok"] {
            press(h, app, &format!("###games-row-{}", ids[1]), Button::Left);
            key(h, app, K::Delete);
            press(h, app, &format!("###games-take-off-{answer}"), Button::Left);
            assert_eq!(app.games_taken_off(), usize::from(answer == "ok"));
        }
        press(h, app, "###games-put-back", Button::Left);
        assert_eq!(app.games_taken_off(), 0);
    });
}

#[test]
fn with_no_game_the_page_asks_for_the_disc() {
    page("games-none", Vec::new(), |h, app, _| {
        assert!(has(h, "###games-add") && !has(h, "###games-row-evolved"), "one empty page, not a list of what is missing");
        assert!(has(h, "###games-first") && has(h, "###games-downloads"), "a disc is chosen, or looked for");
        assert!(on(app).is_none());
        assert!(!has(h, "win:pane-games-levels") && !has(h, "win:pane-games-details"));
    });
}

#[test]
fn a_folder_dropped_on_the_page_is_one_more_game() {
    page("games-drop", three(), |h, app, _| {
        let folder = crate::app::games::tests::custom_edition(&app.data_root().join("dropped"), &["timberland"]);
        app.take_file(folder.clone());
        frames(h, app, 2);
        assert_eq!(app.games_adding(), Some(folder.as_path()));
    });
}

#[test]
fn cancelling_a_disc_listing_keeps_the_games_already_listed() {
    page("games-drop-cancel", three(), |h, app, ids| {
        let folder = crate::app::games::tests::custom_edition(&app.data_root().join("dropped"), &["timberland"]);
        app.take_file(folder);
        frames(h, app, 2);
        assert!(app.content_scanning());
        assert!(has(h, "###games-add-cancel"));
        press(h, app, "###games-add-cancel", Button::Left);
        assert!(!app.content_scanning());
        assert!(app.games_adding().is_none());
        assert!(has(h, "###games-read-again"));
        assert!(has(h, &format!("###games-row-{}", ids[0])));
    });
}

#[test]
fn in_a_narrow_window_the_details_are_under_the_list() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([700.0, 780.0], 1.0).unwrap();
    let t = Temp::new("games-narrow");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    let sources = three();
    let id = source_id(&sources[1]);
    app.set_content_for_shot(Found::for_test(t.0.join("disc"), Scan { sources, unknown: vec![] }, vec![]));
    app.open_page("games").unwrap();
    frames(&mut h, &mut app, 4);
    assert!(has(&h, &format!("###games-row-{id}")) && has(&h, &format!("###games-row-{id}-act")), "the action stays on the row");
    let at = |h: &Headless, part: &str| h.scene.find(part).unwrap().0;
    let list = at(&h, LIST);
    let foot = at(&h, "win:pane-games-narrow-levels");
    assert!(foot[1] >= list[3], "under the list, not beside it: {foot:?} {list:?}");
    let left = size::LEFT.0 + 2.0 * size::PANE_GAP;
    assert!(list[0] <= left && list[2] >= 700.0 - 2.0 * size::PANE_GAP, "which has all the width beside the panes at the left: {list:?}");
    for (n, pane) in ["levels", "details", "left-out", "log"].iter().enumerate().rev() {
        press(&mut h, &mut app, &format!("###games-narrow-foot-{n}"), Button::Left);
        assert_eq!(at(&h, &format!("win:pane-games-narrow-{pane}")), foot, "they are tabs of one part: {pane}");
    }
}

#[test]
fn later_puts_the_offer_to_convert_away_and_keeps_the_game() {
    page("games-later", three(), |h, app, ids| {
        press(h, app, &format!("###games-row-{}", ids[1]), Button::Left);
        assert!(has(h, "###games-convert") && has(h, "###games-later"));
        press(h, app, "###games-later", Button::Left);
        assert!(!has(h, "###games-later"), "the offer is put away");
        assert!(has(h, &format!("###games-row-{}", ids[1])), "the game stays");
        assert!(app.content_progress().is_none(), "nothing was started");
    });
}

#[test]
fn a_folder_looked_in_lists_what_it_holds_and_adds_what_is_ticked() {
    page("games-look-page", three(), |h, app, _| {
        let shelf = app.data_root().join("shelf");
        for (dir, map) in [("one", "timberland"), ("two", "gephyrophobia")] {
            crate::app::games::tests::custom_edition(&shelf.join(dir), &[map]);
        }
        for answer in ["cancel", "ok"] {
            app.games_look_in(&shelf);
            app.wait_games_look();
            frames(h, app, 3);
            assert!(has(h, "###games-found-0") && has(h, "###games-found-1"));
            press(h, app, "###games-found-1", Button::Left);
            assert_eq!(app.games_found().unwrap().count(), 1, "a press takes the tick off");
            press(h, app, &format!("###games-found-{answer}"), Button::Left);
            assert!(app.games_found().is_none() && !has(h, "###games-found-0"));
        }
        // The page's games are given and nobody looks for more: from here on
        // the folders are looked at, those just added among them.
        app.set_content_folder(app.content_folder().unwrap());
        assert!(app.content_wait(std::time::Duration::from_secs(10)));
        let listed: Vec<PathBuf> = app.games_rows().iter().map(|r| r.path.clone()).collect();
        assert!(listed.contains(&shelf.join("one")) && !listed.contains(&shelf.join("two")), "{listed:?}");
    });
}

#[test]
fn a_folder_with_nothing_in_it_says_so() {
    page("games-look-empty", three(), |h, app, _| {
        let empty = app.data_root().join("holiday");
        std::fs::create_dir_all(&empty).unwrap();
        app.games_look_in(&empty);
        app.wait_games_look();
        frames(h, app, 3);
        assert!(!has(h, "###games-found-ok") && has(h, "###games-another"));
        press(h, app, "###games-heard", Button::Left);
        assert!(!has(h, "###games-another"));
    });
}
