use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::frame::LibraryScope;
use crate::app::level_catalog::What;
use crate::app::level_catalog_tests::scanned;
use crate::app::map_cards_tests::Temp;
use crate::app::tags_side::Opened;
use crate::app::{App, ToolKind};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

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

/// The levels drawn under the lead.
fn pictures(h: &Headless) -> Vec<String> {
    h.scene.items.iter().filter(|i| i.label.contains("###get-started-recent-")).map(|i| i.label.clone()).collect()
}

#[test]
fn with_no_disc_the_page_asks_for_one_and_opens_what_it_is_given() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = Temp::new("start-first");
    let source = a_source(&t);
    // Typed, and dropped on the window.
    for dropped in [false, true] {
        let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
        let mut app = bare(&t, if dropped { "dropped" } else { "typed" });
        app.load_session_snapshot();
        h.capture(&mut app, 4).unwrap();
        for id in ["win:screen-start", "##start-disc", "###get-started-new", "###get-started-open", "###start-devices"] {
            h.scene.find(id).unwrap();
        }
        assert!(h.scene.find("###get-started-continue").is_err(), "no session, nothing to carry on with");
        assert!(h.scene.find("###start-disc-use").is_err(), "nothing to use yet");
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
/// for the disc whose tags are read, and the page goes back to the levels.
#[test]
fn the_tags_ask_for_the_disc_and_the_levels_come_back() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
    let t = Temp::new("start-tags");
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
    h.scene.find("win:pane-start-library").unwrap();
    h.step(&mut app, &click("Set up tag library###tags-setup")).unwrap();
    h.capture(&mut app, 2).unwrap();
    assert!(app.home_front());
    h.scene.find("##start-disc").unwrap();
}

/// An ordinary start opens on the page. Carry on says what it reopens, is
/// off while what it needs is gone, and applies only on the click.
#[test]
fn only_a_session_that_checks_out_is_carried_on() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
    let t = Temp::new("start-continue");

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
    assert!(app.home_front());
    h.step(&mut app, &click("###get-started-continue")).unwrap();
    assert_ne!(app.tool, ToolKind::Hud);
    assert!(app.continue_check().is_some_and(|plan| !plan.ok()));
    h.step(&mut app, &click("###start-find")).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.scene.find("##start-disc").expect("Find it asks where the disc is");
}

#[test]
fn after_a_run_that_did_not_end_start_safe_is_beside_carry_on() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
    let t = Temp::new("start-interrupted");
    let data = t.0.join("data");
    session(&data, json!({"tool": ToolKind::Hud.title()}));
    std::fs::write(data.join("studio").join("running.marker"), "not a process").unwrap();
    let mut app = bare(&t, "data");
    app.begin_run(true);
    app.load_session_snapshot();
    h.capture(&mut app, 4).unwrap();
    h.scene.find("Start safe###workspace-safe-start").unwrap();
    assert!(h.scene.find("###get-started-forget").is_err(), "Start safe stands for Forget");
    h.step(&mut app, &click("###get-started-continue")).unwrap();
    assert_eq!(app.tool, ToolKind::Hud);
    assert!(app.frame.safe_start.is_none());
    app.end_run();
}

/// Open is the one level picker. With nothing to list its empty state opens
/// a source, so a first start reaches a level without tags or packages.
#[test]
fn open_is_the_level_picker_and_its_empty_state_opens_a_source() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
    let t = Temp::new("start-open");
    let mut app = bare(&t, "data");
    h.capture(&mut app, 4).unwrap();
    h.step(&mut app, &click("###get-started-open")).unwrap();
    h.capture(&mut app, 3).unwrap();
    let source = a_source(&t);
    h.step(&mut app, &click("##here-source-path")).unwrap();
    h.step(&mut app, &Step::Type(source.display().to_string())).unwrap();
    h.step(&mut app, &click("Open###here-source-open")).unwrap();
    app.wait_loads();
    assert_eq!(app.source().map(|s| s.path().to_owned()), Some(source));
}

/// Levels to start with while none was opened, then those opened: the last
/// one large, the others under it until they are taken off the list.
#[test]
fn the_levels_opened_take_the_place_of_those_to_start_with() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1440.0, 900.0], 1.0) else { return };
    let t = Temp::new("start-levels");
    let mut app = scanned(&t);
    let open = |app: &App, title: &str| {
        let catalog = app.level_catalog("");
        let mut entries = catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries);
        let found = entries.find_map(|e| match &e.what {
            What::Open(with) if e.title == title => Some(Opened::of(with)),
            _ => None,
        });
        found.unwrap_or_else(|| panic!("no level {title}"))
    };
    h.capture(&mut app, 4).unwrap();
    assert!(h.scene.find("###start-lead").is_err(), "nothing was opened");
    assert!(pictures(&h).len() > 1, "levels to start with: {:?}", pictures(&h));

    let (first, last) = (open(&app, "mymap"), open(&app, "ascension"));
    app.remember_level(first);
    app.remember_level(last);
    h.capture(&mut app, 2).unwrap();
    h.scene.find("###start-lead").unwrap();
    h.scene.find("###get-started-pick-up").unwrap();
    let before = pictures(&h);
    assert_eq!(before.len(), 1, "the other one: {before:?}");
    h.step(&mut app, &Step::Click(before[0].clone(), Button::Right)).unwrap();
    h.capture(&mut app, 2).unwrap();
    h.step(&mut app, &click("###menu-start-menu-forget")).unwrap();
    assert_eq!(app.recent_levels().len(), 1);
}

#[test]
fn the_tick_says_whether_the_page_shows_when_ick_opens() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut h) = Headless::new([1024.0, 600.0], 1.0) else { return };
    let t = Temp::new("start-shown");
    let mut app = bare(&t, "data");
    h.capture(&mut app, 4).unwrap();
    for hidden in [true, false] {
        h.step(&mut app, &click("###start-shown")).unwrap();
        assert_eq!(app.frame.start_hidden, hidden);
    }
}
