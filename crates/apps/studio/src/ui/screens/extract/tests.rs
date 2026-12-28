//! The page as it is used, headless, over an invented map with one sound.

use dear_imgui_rs::Key;
use map::TagId;

use super::*;
use crate::api::sound::tests::sound_map;
use crate::app::map_cards_tests::Temp;
use crate::app::tag_tests;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Press, Step};

const TOOLS_AT: &str = "tools-extract>";
const DOC: &str = "screen-extract>";
const TAGS_AT: &str = "pane-extract-tags>";
const OPTIONS_AT: &str = "pane-extract-options>";

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Press::Left)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

fn has(h: &Headless, part: &str) -> bool {
    h.scene.find(part).is_ok()
}

/// `test` on the page over the map, with the sound's tag.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App, TagId, &Temp)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let t = Temp::new(name);
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, sound_map(), tag_tests::registry());
    app.audition.headless = true;
    app.dispatch(Action::OpenPage("extract".into()));
    frames(&mut h, &mut app, 4);
    let sound = app.extract_candidates().into_iter().find(|i| i.kind == Kind::Sound).expect("the sound").tag;
    test(&mut h, &mut app, sound, &t);
}

#[test]
fn with_no_map_the_page_says_so_and_offers_home() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let t = Temp::new("extract-none");
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenPage("extract".into()));
    frames(&mut h, &mut app, 4);
    assert!(has(&h, &format!("{DOC}###extract-no-map")));
    assert_eq!(off(&app), Some("Pick tags at the left first"));
    press(&mut h, &mut app, &format!("{DOC}###extract-no-map"));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Home));
}

#[test]
fn the_empty_preview_finds_tags_and_keeps_the_destination_actions_together() {
    page("extract-layout", |h, app, _, _| {
        let bounds = |id: &str| h.scene.find(id).unwrap().0;
        let tags = bounds("win:pane-extract-tags");
        let properties = bounds("win:pane-extract-options");
        let path = bounds("##extract-out");
        let choose = bounds("###extract-pick-folder");
        let show = bounds("###extract-show-folder");
        assert_eq!(tags[2] - tags[0], size::EXTRACT_TAGS);
        assert!(path[2] - path[0] > (properties[2] - properties[0]) * 0.8);
        assert!(choose[2] <= show[0] && choose[1] == show[1] && path[3] <= choose[1]);
        press(h, app, &format!("{DOC}###extract-no-pick"));
        h.step(app, &Step::Type("a tag name".into())).unwrap();
        frames(h, app, 3);
        assert_eq!(app.extract.query, "a tag name");
        assert!(app.extract.picked.is_empty(), "search never picks everything");
    });
}

#[test]
fn a_long_destination_opens_for_editing_without_losing_its_prefix() {
    page("extract-long-destination", |h, app, _, t| {
        let path = t.0.join("long-folder-name".repeat(12)).join("Coagulation");
        app.extract.out = path.display().to_string();
        frames(h, app, 3);
        press(h, app, &format!("{OPTIONS_AT}##extract-out"));
        h.step(app, &Step::Type("-next".into())).unwrap();
        frames(h, app, 3);
        assert_eq!(app.extract_out(), path.with_file_name("Coagulation-next"));
    });
}

#[test]
fn destinations_under_home_display_and_accept_a_tilde() {
    let Some(home) = std::env::home_dir() else { return };
    let path = home.join("Documents").join("Extract");
    let mut app = App::new();
    app.extract.out = folder_name(&path);
    assert!(app.extract.out.starts_with('~'));
    assert_eq!(app.extract_out(), path);
}

#[test]
fn a_tag_is_picked_and_written_and_its_files_are_listed() {
    page("extract-run", |h, app, sound, t| {
        app.extract.out = t.0.join("out").display().to_string();
        assert!(has(h, &format!("{DOC}###extract-no-pick")));
        assert!(!has(h, &format!("{OPTIONS_AT}###extract-obj")), "kind options appear with the first pick");
        press(h, app, &format!("{TAGS_AT}###extract-tag-{:x}", sound.0));
        assert_eq!(app.extract.picked, [sound]);
        assert!(has(h, &format!("{OPTIONS_AT}###extract-flac")));
        assert!(!has(h, &format!("{OPTIONS_AT}###extract-obj")), "a sound has no shape");
        press(h, app, &format!("{DOC}###extract-line-0"));
        assert!(has(h, &format!("{DOC}###extract-file-0-0")), "what it will write is listed before");
        assert!(!t.0.join("out").exists(), "and nothing is written yet");

        key(h, app, Key::E);
        frames(h, app, 4);
        assert!(app.extract.job.is_none(), "the run ended");
        assert_eq!(app.extract.last.len(), 1);
        assert_eq!(app.extract.last[0].error, None);
        assert!(app.extract.last[0].files.iter().all(|f| f.is_file()));
        assert!(has(h, &format!("{DOC}###extract-line-0")), "the page went to what was written");
        app.extract.out = t.0.join("next").display().to_string();
        frames(h, app, 2);
        assert_eq!(app.extract_result_root(), Some(t.0.join("out").as_path()));
        assert!(has(h, &format!("{DOC}###extract-written-root")));
        assert!(has(h, &format!("{DOC}###extract-file-0-0")));
        let arrow = format!("{DOC}###extract-line-0@{},{}", crate::ui::kit::row::row_inset() + size::ICON * 0.5, size::BAND * 0.5);
        press(h, app, &arrow);
        assert!(!has(h, &format!("{DOC}###extract-file-0-0")), "fold the result");
        press(h, app, &arrow);
        assert!(has(h, &format!("{DOC}###extract-file-0-0")), "open the result again");
        assert!(!t.0.join("next").exists());
        press(h, app, &format!("{TOOLS_AT}###extract-view-0"));
        press(h, app, &format!("{DOC}##extract-line-0-trail"));
        assert!(app.extract.picked.is_empty(), "let go from the list of what is picked");
    });
}

#[test]
fn the_keys_pick_show_one_kind_and_find() {
    page("extract-keys", |h, app, sound, _| {
        key(h, app, Key::K);
        assert_eq!(app.extract.kinds, [Kind::Sound]);
        key(h, app, Key::A);
        assert_eq!(app.extract.picked, [sound], "only what is shown is picked");
        for _ in Kind::ALL {
            key(h, app, Key::K);
        }
        assert!(app.extract.kinds.is_empty(), "after the last kind the list shows them all");
        key(h, app, Key::X);
        assert!(app.extract.picked.is_empty());
        key(h, app, Key::F);
        h.step(app, &Step::Type("no such tag".into())).unwrap();
        frames(h, app, 3);
        assert_eq!(app.extract.query, "no such tag");
        press(h, app, &format!("{TAGS_AT}###extract-none"));
        assert!(app.extract.query.is_empty() && has(h, &format!("{TAGS_AT}###extract-tag-{:x}", sound.0)));
    });
}

#[test]
fn a_box_picks_an_extract_tag_and_escape_leaves_the_original_picks() {
    page("extract-box", |h, app, sound, _| {
        key(h, app, Key::K);
        let (rect, _) = h.scene.find(&format!("{TAGS_AT}###extract-tag-{:x}", sound.0)).unwrap();
        let first = [rect[0] + 8.0, rect[1] + 4.0];
        let last = [rect[0] + 20.0, rect[3] - 4.0];
        let sweep = |h: &mut Headless, app: &mut App| {
            for (at, down) in [(first, false), (first, true), (last, true)] {
                h.mouse(at, down);
                frames(h, app, 2);
            }
        };
        sweep(h, app);
        key(h, app, Key::Escape);
        h.mouse(last, false);
        frames(h, app, 2);
        assert!(app.extract.picked.is_empty());
        sweep(h, app);
        h.mouse(last, false);
        frames(h, app, 2);
        assert_eq!(app.extract.picked, [sound]);
    });
}

/// A pick is of one map: its number is another tag in the next.
#[test]
fn another_map_starts_with_nothing_picked() {
    let mut app = App::new();
    let mut list = list::List::default();
    list.read(&mut app);
    app.extract.picked.push(TagId(7));
    list.read(&mut app);
    assert_eq!(app.extract.picked, [TagId(7)], "the same map");
    let t = Temp::new("extract-maps");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, sound_map(), tag_tests::registry());
    app.extract.picked.push(TagId(7));
    list.read(&mut app);
    assert!(app.extract.picked.is_empty());
}
