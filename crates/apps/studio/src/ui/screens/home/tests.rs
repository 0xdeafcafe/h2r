use std::path::{Path, PathBuf};
use std::time::Duration;

use dear_imgui_rs::Key;
use serde_json::{Value, json};

use crate::app::draft_journal::Recovered;
use crate::app::frame::{Drawer, LibraryScope};
use crate::app::level_catalog::What;
use crate::app::map_cards_tests::Temp;
use crate::app::string_drafts::DraftKey;
use crate::app::tags_side::Opened;
use crate::app::{App, ToolKind};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::theme::{self, Theme};

const WIDE: [f32; 2] = [1440.0, 900.0];

/// A ready disc may start in the empty document area. Open Home explicitly.
fn scanned(t: &Temp) -> App {
    let mut app = crate::app::level_catalog_tests::scanned(t);
    app.dispatch(crate::app::Action::ShowHome);
    app
}

fn click(label: &str) -> Step {
    Step::Click(label.into(), Button::Left)
}

/// ick over its own data and an empty disc folder.
fn bare(t: &Temp, name: &str) -> App {
    let folder = t.0.join("no-discs");
    std::fs::create_dir_all(&folder).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join(name));
    app.set_content_folder(folder);
    assert!(app.content_wait(Duration::from_secs(10)));
    app
}

/// A folder with one map in it.
fn a_source(t: &Temp) -> PathBuf {
    let source = t.0.join("source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("loose.map"), scenario_edit::fixture::fixture()).unwrap();
    source
}

/// A saved session under `data`, as the last run wrote it.
fn session(data: &Path, snap: Value) {
    let dir = data.join("studio");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("session.json"), snap.to_string()).unwrap();
}

/// The labels of what is drawn whose id starts with `id`.
fn drawn(h: &Headless, id: &str) -> Vec<String> {
    let id = format!("###{id}");
    h.scene.items.iter().filter(|i| i.label.contains(&id)).map(|i| i.label.clone()).collect()
}

/// The names in the list of what was open.
fn rows(h: &Headless) -> Vec<String> {
    drawn(h, "home-was-").iter().map(|l| l.split("###").next().unwrap_or_default().to_owned()).collect()
}

/// How `title` of the catalogue opens.
fn level(app: &App, title: &str) -> Opened {
    let catalog = app.level_catalog("");
    let mut entries = catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries);
    let found = entries.find_map(|e| match &e.what {
        What::Open(with) if e.title == title => Some(Opened::of(with)),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no level {title}"))
}

#[test]
fn with_no_disc_the_page_asks_for_one_and_opens_what_it_is_given() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("home-first");
    let source = a_source(&t);
    // Typed, and dropped on the window.
    for dropped in [false, true] {
        let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
        let mut app = bare(&t, if dropped { "dropped" } else { "typed" });
        app.load_session_snapshot();
        h.capture(&mut app, 4).unwrap();
        for id in ["win:screen-home", "##start-disc", "###get-started-open", "###start-devices", "###home-topic-sound", "###home-disc"] {
            h.scene.find(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        }
        assert!(crate::probe::says("status-row", "No disc"));
        assert!(!crate::probe::says("status-row", "Nothing open"));
        let field = h.scene.find("##start-disc").unwrap().0;
        let choose = h.scene.find("###start-disc-file").unwrap().0;
        let panel = h.scene.find("win:home-page").unwrap().0;
        assert_eq!([field[0] - panel[0], field[1] - panel[1], choose[2] - field[0]], [48.0, 100.0, 640.0]);
        assert!(h.scene.find("###start-disc-folder").is_err(), "both pickers share Choose");
        assert_eq!(drawn(&h, "home-news-").len(), 5, "four entries and All of it");
        assert!(crate::probe::says("home-side", "Your disc"));
        assert!(h.scene.find("###get-started-continue").is_err(), "no session, nothing to carry on with");
        assert!(h.scene.find("###start-disc-use").is_err(), "nothing to use yet");
        assert!(rows(&h).is_empty() && h.scene.find("##home-find").is_err(), "the list has nothing to say yet");
        if dropped {
            app.take_file(source.clone());
            assert!(app.source().is_none(), "it is the page's answer");
        } else {
            h.step(&mut app, &click("##start-disc")).unwrap();
            h.step(&mut app, &Step::Type(source.display().to_string())).unwrap();
            h.capture(&mut app, 2).unwrap();
            h.step(&mut app, &click("###start-disc-use")).unwrap();
        }
        h.capture(&mut app, 2).unwrap();
        app.wait_loads();
        assert_eq!(app.source().map(|s| s.path().to_owned()), Some(source.clone()));
    }
}

/// With levels to open, the row under Needs you and the empty library ask
/// for the disc whose tags are read, and the page goes back to the list.
#[test]
fn the_tags_ask_for_the_disc_and_the_list_comes_back() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-tags");
    let mut app = scanned(&t);
    h.capture(&mut app, 4).unwrap();
    assert!(h.scene.find("##start-disc").is_err(), "there are levels to open");
    h.step(&mut app, &click("###home-tags-setup")).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.scene.find("##start-disc").unwrap();
    h.step(&mut app, &click("###workspace-home-back")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(h.scene.find("##start-disc").is_err());

    app.show_library(Some(LibraryScope::Everything));
    h.capture(&mut app, 3).unwrap();
    h.scene.find("win:pane-home-library").unwrap();
    h.step(&mut app, &click("Set up tag library###tags-setup")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(app.home_front());
    h.scene.find("##start-disc").unwrap();
}

/// An ordinary start opens on the page. Carry on applies only on the click,
/// and while the disc is gone the page asks where it went in its place.
#[test]
fn only_a_session_that_checks_out_is_carried_on() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-continue");

    session(&t.0.join("kept"), json!({"tool": ToolKind::Hud.title()}));
    let mut app = bare(&t, "kept");
    app.load_session_snapshot();
    h.capture(&mut app, 4).unwrap();
    assert!(app.home_front());
    assert_ne!(app.tool, ToolKind::Hud, "an ordinary start applies nothing");
    h.step(&mut app, &click("###get-started-continue")).unwrap();
    assert_eq!(app.tool, ToolKind::Hud);
    assert!(app.continue_check().is_none());

    session(&t.0.join("gone"), json!({"tool": ToolKind::Hud.title(), "source": t.0.join("gone.iso")}));
    let mut app = bare(&t, "gone");
    app.load_session_snapshot();
    h.capture(&mut app, 4).unwrap();
    assert!(app.home_front() && app.continue_check().is_some_and(|plan| !plan.ok()));
    assert!(h.scene.find("###get-started-continue").is_err(), "it cannot be opened");
    h.scene.find("###home-trouble-package").unwrap();
    h.step(&mut app, &click("###start-find")).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.scene.find("##start-disc").expect("Find it asks where the disc is");
}

#[test]
fn after_a_run_that_did_not_end_it_can_be_carried_on_started_safe_or_left() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-interrupted");
    for (press, tool, before) in [("get-started-continue", true, false), ("workspace-safe-start", false, true), ("get-started-forget", false, false)] {
        let data = t.0.join(press);
        session(&data, json!({"tool": ToolKind::Hud.title()}));
        std::fs::write(data.join("studio").join("running.marker"), "not a process").unwrap();
        let mut app = bare(&t, press);
        app.begin_run(true);
        app.load_session_snapshot();
        h.capture(&mut app, 4).unwrap();
        for id in ["###get-started-continue", "Start safe###workspace-safe-start", "Leave it###get-started-forget"] {
            h.scene.find(id).unwrap();
        }
        h.step(&mut app, &click(&format!("###{press}"))).unwrap();
        app.settle_continue();
        assert_eq!(app.tool == ToolKind::Hud, tool, "{press}");
        assert!(app.frame.safe_start.is_none() && app.continue_check().is_none(), "{press}");
        assert_eq!(app.before_safe_start().is_some(), before, "{press}: Start safe keeps it to go back to");
        app.end_run();
    }
}

/// Levels to start with while none was opened, then those opened: the last
/// one large, the others under it.
#[test]
fn the_levels_opened_take_the_place_of_those_to_start_with() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-levels");
    let mut app = scanned(&t);
    h.capture(&mut app, 4).unwrap();
    assert!(h.scene.find("###start-lead").is_err() && rows(&h).is_empty(), "nothing was opened");
    assert!(drawn(&h, "get-started-recent-").len() > 1, "levels to start with");

    let (first, last) = (level(&app, "Mymap"), level(&app, "ascension"));
    app.remember_level(first);
    app.remember_level(last);
    h.capture(&mut app, 2).unwrap();
    assert!(drawn(&h, "get-started-recent-").is_empty());
    h.scene.find("###get-started-pick-up").unwrap();
    assert_eq!(rows(&h), ["Mymap"]);
    // A press picks it, and it is told about at the top.
    h.step(&mut app, &click(&drawn(&h, "home-was-")[0])).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(drawn(&h, "start-lead")[0].starts_with("Mymap"));
    assert_eq!(rows(&h), ["Mymap"], "nothing moves under the pointer");
}

#[test]
fn what_is_taken_off_the_list_can_be_put_back() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-off");
    let mut app = scanned(&t);
    for title in ["Mymap", "ascension"] {
        let with = level(&app, title);
        app.remember_level(with);
    }
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &Step::Click(drawn(&h, "home-was-")[0].clone(), Button::Right)).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.step(&mut app, &click("###menu-home-menu-forget")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(rows(&h).is_empty());
    assert!(drawn(&h, "start-lead")[0].starts_with("ascension"));
    assert_eq!(app.recent_levels().len(), 1);
    app.work_put_back();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(rows(&h), ["Mymap"]);

    // The same by the keys: down picks the first, Delete takes it off.
    h.step(&mut app, &Step::Key(Key::DownArrow, 1)).unwrap();
    h.step(&mut app, &Step::Key(Key::Delete, 1)).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(rows(&h).is_empty());
    assert!(drawn(&h, "start-lead")[0].starts_with("ascension"));
    assert_eq!(app.work_taken_off(), Some("Mymap"));
}

#[test]
fn the_switch_and_the_search_narrow_the_list_and_say_when_nothing_is_left() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-find");
    let mut app = scanned(&t);
    for title in ["Mymap", "ascension"] {
        let with = level(&app, title);
        app.remember_level(with);
    }
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &click("###home-show-1")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(rows(&h), ["ascension", "Mymap"], "with no lead over them both are listed");
    h.step(&mut app, &click("###home-show-2")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(rows(&h).is_empty());
    h.step(&mut app, &click("###home-none")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(rows(&h), ["Mymap"]);

    h.step(&mut app, &click("##home-find")).unwrap();
    h.step(&mut app, &Step::Type("asc".into())).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(rows(&h), ["ascension"]);
    h.step(&mut app, &Step::Type("zz".into())).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(rows(&h).is_empty());
    h.scene.find("###home-none").expect("the way on to a search of everything");
}

#[test]
fn five_things_that_need_you_show_and_the_rest_when_asked() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-needs");
    let mut app = scanned(&t);
    for n in 0..6 {
        let key = DraftKey { id: format!("line-{n}"), map: "ascension".into(), language: "english".into(), package: "scratch".into() };
        app.string_drafts.recovered.push(Recovered { key, text: format!("Line {n}"), at: 0, file: t.0.join("drafts.json") });
    }
    app.jobs.set_program(t.0.join("absent-h2"));
    app.start_job("h2-help", &json!({})).unwrap();
    h.capture(&mut app, 4).unwrap();
    let texts = |h: &Headless| drawn(h, "get-started-recover-").iter().filter(|l| !l.ends_with("-go") && !l.ends_with("-other")).count();
    assert!(texts(&h) < 5, "five rows, and the ones that are worse come first: {}", texts(&h));
    assert_eq!(drawn(&h, "home-job-").len(), 2, "its words and its answer");
    h.step(&mut app, &click("###home-needs-more")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(texts(&h), 7, "each of the six, and all at once");
    // A press on the words shows what it said last.
    let words = drawn(&h, "home-job-").into_iter().find(|l| l.ends_with("-go")).unwrap();
    h.step(&mut app, &click(&words)).unwrap();
    assert_eq!(app.frame.drawer, Some(Drawer::Jobs));
}

/// What the agent asks is not lost behind what can wait.
#[test]
fn what_waits_for_a_yes_or_no_is_over_what_can_wait() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-asks");
    let mut app = scanned(&t);
    for n in 0..6 {
        let key = DraftKey { id: format!("line-{n}"), map: "ascension".into(), language: "english".into(), package: "scratch".into() };
        app.string_drafts.recovered.push(Recovered { key, text: format!("Line {n}"), at: 0, file: t.0.join("drafts.json") });
    }
    let ask = json!({"kind": "tag", "title": "Look at the Warthog", "note": "Its top speed was changed", "target": {"tag": "vehi:objects\\vehicles\\warthog\\warthog"}});
    crate::api::Api::isolated().call(&mut app, "review.add", ask).unwrap();
    h.capture(&mut app, 4).unwrap();
    h.scene.find("###start-review").expect("it is one of the five that show");
    h.scene.find("###home-needs-more").expect("the others wait");
}

/// Where there is no room for three columns the right one goes under the
/// middle one, and every name stays whole.
#[test]
fn in_a_narrow_window_what_needs_you_goes_under_the_list() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("home-narrow");
    for (size, beside) in [(WIDE, true), ([900.0, 700.0], false)] {
        let Ok(mut h) = Headless::new(size, 1.0) else { return };
        let mut app = scanned(&t);
        h.capture(&mut app, 4).unwrap();
        assert_eq!(h.scene.windows.iter().any(|w| w.name.contains("home-side")), beside, "{size:?}");
        let (topic, _) = h.scene.find("###home-topic-level").unwrap();
        if beside {
            let (starters, _) = h.scene.find("###get-started-more-levels").unwrap();
            assert!(starters[3] < topic[1], "the starter levels stand above Getting started");
        }
    }
}

#[test]
fn home_card_grid_fits_1000_1440_and_2000_points() {
    use super::parts::{CARD_H, across_count};
    use crate::ui::kit::layout::{Area, Len, Pad};
    use crate::ui::kit::tokens::space;
    // The longest line of the cards, "Shape, damage,", is about 78 points. At
    // 1440 with the Library out the middle is 240 narrower.
    for (width, middle, across, photo) in [(600., 350., 2, 56.), (1000., 750., 4, 56.), (1440., 646., 4, 46.), (1440., 862., 5, 56.), (2000., 1446., 5, 56.)] {
        let grid = Area::new([0.; 2], [middle, 400.]).pad(Pad::all(space::EDGE));
        assert_eq!(across_count(grid.width(), |room| room >= 78.0), (across, photo), "{width} pt");
        let rows = grid.rows(&[Len::Is(CARD_H); 2], space::ICON);
        let cards = rows[0].columns(&vec![Len::REST; across], space::ICON);
        assert_eq!(cards[0].corners().0, [8., 8.]);
        assert_eq!(cards[across - 1].corners().1, [middle - 8., 70.]);
        assert_eq!(rows[1].corners().0[1], 74.);
        for pair in cards.windows(2) {
            assert_eq!(pair[0].corners().1[0] + 4., pair[1].corners().0[0]);
            assert!((pair[0].width() - pair[1].width()).abs() <= 1.);
        }
    }
}

#[test]
fn home_layout_shows_getting_started_and_real_recent_work_at_three_widths() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for width in [1000.0, 1440.0, 2000.0] {
        for appearance in [Theme::Light, Theme::Dark] {
            let _appearance = theme::photograph(appearance);
            let Ok(mut h) = Headless::new([width, 900.0], 1.0) else { return };
            let t = Temp::new("home-widths");
            let mut app = scanned(&t);
            h.capture(&mut app, 4).unwrap();
            assert!(rows(&h).is_empty() && h.scene.find("###start-lead").is_err());
            assert!(h.scene.find("##home-find").is_err());
            let opened = level(&app, "ascension");
            app.remember_level(opened);
            let (rgba, [pixels, _]) = h.capture(&mut app, 4).unwrap();
            let rect = |id: &str| h.scene.find(id).unwrap().0;
            let [x, y, ..] = rect("win:home-page");
            let hero = rect("###start-lead");
            assert!(rows(&h).is_empty(), "the lead has no duplicate");
            assert!(crate::probe::says("status-row", "disc"));
            assert!(!crate::probe::says("status-row", "Nothing open"));
            assert!(crate::probe::says("home-page", "You had it open"));
            assert!(!crate::probe::says("home-page", "No changes recorded"));
            // A card's line breaks where its room ends, so no two words of it
            // are sure to stand on one line.
            for word in ["Ground,", "bases", "starts"] {
                assert!(crate::probe::says("home-page", word), "{word} at {width}");
            }
            assert_eq!(hero, [x + 12.0, y + 40.0, x + 260.0, y + 180.0]);
            let carry = rect("###get-started-pick-up");
            assert_eq!([carry[0], carry[1], carry[3]], [x + 276.0, y + 160.0, hero[3]]);
            assert_eq!(rect("###start-alone")[0], carry[2] + 8.0);
            for id in ["###home-show-0", "###home-show-1", "###home-show-2", "###home-show-3", "##home-find"] {
                let filter = rect(id);
                assert!(filter[1] >= y && filter[3] <= y + 28.0, "{id} in the band");
            }
            // With no disc a topic without a level's picture has its small
            // icon on the plain face, and nothing drawn round it. Both places are in
            // the narrower of its two pictures too.
            let pixel = |x: f32, y: f32| {
                let start = 4 * (y as usize * pixels as usize + x as usize);
                [rgba[start], rgba[start + 1], rgba[start + 2]]
            };
            for id in ["model", "sound", "voice", "hud"] {
                let [left, top, ..] = rect(&format!("###home-topic-{id}"));
                assert_eq!(pixel(left + 12.0, top + 15.0), pixel(left + 44.0, top + 41.0), "{id}");
            }
            let card = rect("###home-topic-level");
            assert_eq!([card[0], card[1], card[3]], [x + 8.0, y + 229.0, y + 291.0]);
            if width == WIDE[0] {
                // The Library is folded to its name at the left edge.
                let [left, top, _, foot] = rect("win:home-ways");
                assert_eq!([left, top, x, y], [29.0, 108.0, 269.0, 108.0]);
                assert_eq!(x - left, 240.0);
                assert_eq!(rect("win:home-side")[0] - x, 863.0);
                for (id, offset) in [("###home-new-level", 32.0), ("###get-started-open", 312.0), ("###home-guide", 472.0)] {
                    assert_eq!(rect(id), [left, top + offset, left + 239.0, top + offset + 24.0]);
                }
                assert_eq!(rect("###home-games")[1], foot - 30.0);
                assert_eq!(card, [277.0, 337.0, 443.0, 399.0]);
                let cards: Vec<_> = crate::app::guide::TOPICS.iter().map(|t| rect(&format!("###home-topic-{}", t.id))).collect();
                for row in cards.chunks_exact(5) {
                    assert_eq!([row[0][0], row[4][2]], [277.0, 1123.0]);
                    assert!(row.windows(2).all(|pair| pair[0][2] + 4.0 == pair[1][0]));
                }
                assert_eq!(cards[5][1], cards[0][3] + 4.0);
            }

            let t = Temp::new("home-history");
            let studio = t.0.join("data/studio");
            std::fs::create_dir_all(&studio).unwrap();
            std::fs::write(
                studio.join("work.json"),
                json!([
                    {"key": "tag:vehi:rover", "kind": "tag", "group": "vehi", "title": "Rover", "at": 20},
                    {"key": "package:practice", "kind": "package", "title": "Practice", "at": 10}
                ])
                .to_string(),
            )
            .unwrap();
            let mut app = scanned(&t);
            let opened = level(&app, "ascension");
            app.remember_level(opened);
            h.capture(&mut app, 4).unwrap();
            assert_eq!(rows(&h), ["Rover", "Practice"]);
            assert!(crate::probe::says("home-page", "Vehicle"));
            assert!(crate::probe::says("home-page", "No changes recorded"));
            let (recent, _) = h.scene.find("###home-was-tag:vehi:rover||").unwrap();
            assert_eq!([recent[0], recent[1], recent[3]], [x, y + 193.0, y + 233.0]);
            let (after, _) = h.scene.find("###home-topic-level").unwrap();
            assert_eq!([after[0], after[1], after[3]], [card[0], card[1] + 80.0, card[3] + 80.0]);
            // At the narrowest what waits is under the cards, so the page may
            // be long enough now for a bar, and the cards stand beside that.
            assert!(after[2] == card[2] || width == 1000.0, "{after:?} {card:?}");
        }
    }
}

#[test]
fn seven_rows_then_the_count_of_the_rest() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-more");
    let studio = t.0.join("data/studio");
    std::fs::create_dir_all(&studio).unwrap();
    let items: Vec<_> = (1..=9).map(|n| json!({"key": format!("package:p{n}"), "kind": "package", "title": format!("Package {n}"), "at": n})).collect();
    std::fs::write(studio.join("work.json"), json!(items).to_string()).unwrap();
    let mut app = scanned(&t);
    let opened = level(&app, "ascension");
    app.remember_level(opened);
    h.capture(&mut app, 4).unwrap();
    assert_eq!(rows(&h).len(), 7);
    let page = h.scene.find("win:home-page").unwrap().0;
    let card = h.scene.find("###home-topic-level").unwrap().0;
    assert_eq!(card[1] - page[1], 537.0);
    h.step(&mut app, &click("2 more###home-more")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(rows(&h).len(), 9);
    h.step(&mut app, &click("Fewer###home-more")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert_eq!(rows(&h).len(), 7);
}

/// The empty document area names Cmd+O and Cmd+N, and Home is not drawn to
/// answer them there: they are the shell's.
#[test]
fn with_nothing_open_the_shell_answers_the_keys_the_empty_page_names() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new(WIDE, 1.0) else { return };
    let t = Temp::new("home-empty-keys");
    let mut app = crate::app::level_catalog_tests::scanned(&t);
    h.capture(&mut app, 4).unwrap();
    app.close_front_page().unwrap();
    h.capture(&mut app, 3).unwrap();
    assert!(crate::ui::shell::is_empty(&app));
    assert!(h.scene.find("###empty-open").is_ok() && h.scene.find("###empty-new").is_ok());
    let press = |h: &mut Headless, app: &mut App, key| {
        h.hold(Key::ModCtrl, true);
        h.step(app, &Step::Key(key, 1)).unwrap();
        h.hold(Key::ModCtrl, false);
        h.capture(app, 3).unwrap();
        crate::probe::popups()
    };
    assert!(!press(&mut h, &mut app, Key::O).is_empty(), "Cmd+O opens the level picker");
    h.step(&mut app, &Step::Key(Key::Escape, 1)).unwrap();
    h.capture(&mut app, 3).unwrap();
    assert!(crate::probe::popups().is_empty());
    assert!(!app.dialog_open("new-map"));
    press(&mut h, &mut app, Key::N);
    assert!(app.dialog_open("new-map"), "Cmd+N opens New");
}
