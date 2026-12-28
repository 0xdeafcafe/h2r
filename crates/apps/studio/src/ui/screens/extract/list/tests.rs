use dear_imgui_rs::Key;

use super::*;
use crate::api::sound::tests::sound_map;
use crate::app::Action;
use crate::app::map_cards_tests::Temp;
use crate::app::tag_tests;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use crate::ui::kit::row::row_inset;

const PANE: &str = "pane-extract-tags";

fn item(n: u32, kind: Kind, name: &str) -> Item {
    Item { tag: TagId(n), id: format!("{}:{name}", kind.id()), name: name.into(), group: kind.id().into(), kind }
}

#[test]
fn a_press_picks_and_lets_go_and_shift_picks_the_run() {
    let mut app = App::new();
    let all = vec![
        item(1, Kind::Bitmap, "b\\one"),
        item(2, Kind::Sound, "a\\two"),
        item(3, Kind::Sound, "a\\three"),
        item(4, Kind::Bitmap, "b\\four"),
    ];
    let at = all.iter().enumerate().map(|(n, i)| (i.tag, n)).collect();
    let mut list = List { shown: all.clone(), all, at, ..List::default() };
    list.take(&mut app, Pick::One(TagId(3)));
    list.take(&mut app, Pick::To(TagId(1)));
    assert_eq!(app.extract.picked, [TagId(3), TagId(1)], "the sounds stand before the pictures");
    assert_eq!(list.picked(&app)[Kind::Sound as usize], 1);
    list.take(&mut app, Pick::One(TagId(3)));
    assert_eq!(app.extract.picked, [TagId(1)]);
    list.take(&mut app, Pick::Kind(Kind::Bitmap));
    assert_eq!(app.extract.picked, [TagId(1), TagId(4)], "one that was picked is picked once");
    list.take(&mut app, Pick::Drop(Kind::Bitmap));
    assert!(app.extract.picked.is_empty());
    list.pick_shown(&mut app);
    assert_eq!(app.extract.picked.len(), 4);
    assert_eq!((folder("a\\b\\c"), folder("c")), ("b", ""));
}

#[test]
fn only_repeated_names_of_the_same_type_need_a_folder() {
    let rows = [
        item(1, Kind::Sound, r"engines\fast"),
        item(2, Kind::Sound, r"motors\fast"),
        item(3, Kind::Bitmap, r"icons\fast"),
        item(4, Kind::Sound, r"motors\idle"),
    ];
    assert_eq!(repeated(&rows), HashSet::from([TagId(1), TagId(2)]));
    assert!(repeated(&rows[1..]).is_empty());
}

fn page(name: &str, check: impl FnOnce(&mut Headless, &mut App, TagId, TagId)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let temp = Temp::new(name);
    let (mut app, ..) = tag_tests::app_with_registry(&temp.0, sound_map(), tag_tests::registry());
    app.audition.headless = true;
    let candidates = app.extract_candidates();
    let tag = |kind| candidates.iter().find(|item| item.kind == kind).unwrap().tag;
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    app.dispatch(Action::OpenPage("extract".into()));
    h.frames(&mut app, 4).unwrap();
    check(&mut h, &mut app, tag(Kind::Sound), tag(Kind::Scenario));
}

fn step(h: &mut Headless, app: &mut App, step: Step) {
    h.step(app, &step).unwrap();
    h.frames(app, 3).unwrap();
}

fn row(tag: TagId) -> String {
    format!("{PANE}>###extract-tag-{:x}", tag.0)
}

fn shows_count(h: &Headless, expected: &str) -> bool {
    h.controls.iter().any(|control| control.window.contains(PANE) && control.shown == expected)
}

#[test]
fn the_tick_and_keyboard_toggle_picks_and_arrows_only_move_focus() {
    page("extract-list-picks", |h, app, sound, scenario| {
        let target = format!("{}@{},{}", row(sound), row_inset() + size::CHECK * 0.5, size::TABLE_ROW * 0.5);
        step(h, app, Step::Click(target, Button::Left));
        assert_eq!(app.extract.picked, [sound]);
        assert!(!shows_count(h, "1 picked outside this filter"));
        assert!(h.scene.find(&row(sound)).is_ok());

        step(h, app, Step::Key(Key::DownArrow, 1));
        assert_eq!(app.extract.picked, [sound]);
        step(h, app, Step::Key(Key::Space, 1));
        assert_eq!(app.extract.picked, [sound, scenario]);
        assert!(!shows_count(h, "2 picked outside this filter"));
        step(h, app, Step::Key(Key::Space, 1));
        assert_eq!(app.extract.picked, [sound]);
    });
}

#[test]
fn searching_and_choosing_a_kind_keep_a_pick_hidden_by_the_filter() {
    page("extract-list-filters", |h, app, sound, scenario| {
        step(h, app, Step::Click(row(scenario), Button::Left));
        step(h, app, Step::Click(format!("{PANE}>###extract-kind"), Button::Left));
        step(h, app, Step::Click("###menu-extract-kind-1".into(), Button::Left));
        assert_eq!(app.extract.kinds, [Kind::Sound]);
        assert_eq!(app.extract.picked, [scenario]);
        assert!(h.scene.find(&row(sound)).is_ok());
        assert!(h.scene.find(&row(scenario)).is_err());
        assert!(shows_count(h, "1 picked outside this filter"));

        step(h, app, Step::Click(format!("{PANE}>##extract-find"), Button::Left));
        step(h, app, Step::Type("no such tag".into()));
        assert_eq!(app.extract.query, "no such tag");
        assert_eq!(app.extract.kinds, [Kind::Sound]);
        assert_eq!(app.extract.picked, [scenario]);
        assert!(h.scene.find(&row(sound)).is_err());
        assert!(shows_count(h, "1 picked outside this filter"));
    });
}
