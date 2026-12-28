use std::sync::Arc;

use dear_imgui_rs::Key;

use super::super::{rows::Day, sample::NOW};
use super::*;
use crate::app::App;
use crate::app::past::{Book, Past};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};

const DAY: u64 = 86_400_000;

fn entry(key: &str, at: u64, stands: Stands) -> Entry {
    Entry { key: key.into(), words: key.into(), at, stands, edits: 1, ..Entry::default() }
}

fn book() -> Book {
    Book::new(
        [
            entry("waiting", NOW, Stands::Waiting),
            entry("unsaved", NOW, Stands::Unsaved),
            entry("newer", NOW, Stands::Kept),
            entry("checkpoint", NOW, Stands::Point { by_itself: false }),
            entry("older", NOW - 3 * DAY, Stands::Kept),
        ]
        .into_iter()
        .map(Arc::new)
        .collect(),
    )
}

#[test]
fn a_fold_keeps_the_count_and_heading_offset_through_refresh() {
    let book = book();
    let mut rows = Rows::default();
    let mut list = List::default();
    rows.read(&book, &Filter::default(), NOW);
    list.stand(&rows);
    assert_eq!(rows.entries().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    let offset = list.tops[4];

    let day = Day::at(NOW);
    rows.toggle(day);
    // The local date stays folded when "Today" changes to a different label.
    rows.read(&book, &Filter::default(), NOW + 2 * DAY);
    list.stand(&rows);
    assert_eq!(rows.entries().collect::<Vec<_>>(), [0, 1, 4]);
    assert_eq!(list.tops[4], offset);
    assert!(matches!(rows.get(4), (Row::Head { count: 1, .. }, Some(id)) if *id == day));
    assert!(matches!(&rows.get(5).0, Row::Head { .. }));
    assert_eq!(list.tops[5], offset + HEAD);

    rows.toggle(day);
    assert_eq!(rows.entries().collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
}

#[test]
fn of_twenty_thousand_rows_only_those_in_sight_are_drawn() {
    let book = Book::new((0..20_000).map(|n| Arc::new(entry(&n.to_string(), NOW, Stands::Kept))).collect());
    let mut rows = Rows::default();
    rows.read(&book, &Filter::default(), NOW);
    let mut list = List::default();
    list.stand(&rows);
    let room = 10.0 * MOMENT;
    for scrolled in [0.0, 3.0 * MOMENT, 9_000.0 * MOMENT, 19_990.0 * MOMENT] {
        let shown = list.sight([scrolled, scrolled + room]);
        assert!(shown.len() <= 14, "{} rows at {scrolled}", shown.len());
        assert!(list.tops[shown.start] <= scrolled && list.tops[shown.end] >= (scrolled + room).min(list.tops[rows.visible().len()]), "{shown:?} at {scrolled}");
    }
    assert_eq!(list.sight([0.0, room]).start, 0);
    list.stand(&Rows::default());
    assert!(list.sight([0.0, room]).is_empty());
}

#[test]
fn a_waiting_edit_has_the_same_metadata_as_a_saved_edit() {
    let mut entry = entry("waiting", NOW, Stands::Waiting);
    entry.by = "Relay".into();
    let one_edit = format!("Relay, {}", hour(NOW));
    assert_eq!(about(&entry), one_edit);
    entry.stands = Stands::Kept;
    assert_eq!(about(&entry), one_edit);
    entry.edits = 2;
    assert_eq!(about(&entry), format!("{one_edit} · 2 edits"));
}

#[test]
fn pressing_a_day_folds_its_rows_and_the_keyboard_skips_them() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.past = Past::invented(NOW);
    app.past.book = Some(Arc::new(book()));
    app.past.pick(Some("unsaved".into()));
    app.open_page("history").unwrap();
    h.frames(&mut app, 4).unwrap();

    let day = format!("###{}", Day::at(NOW).id());
    let top = h.scene.find(&day).unwrap().0[1];
    let waiting = h.scene.find("###history-waiting").unwrap().0;
    let unsaved = h.scene.find("###history-unsaved").unwrap().0;
    let saved = h.scene.find("###history-newer").unwrap().0;
    for rect in [waiting, unsaved, saved] {
        assert_eq!(rect[3] - rect[1], MOMENT);
    }
    assert!(h.scene.items.iter().any(|item| item.label == "Save point: checkpoint###history-checkpoint"));

    h.step(&mut app, &Step::Click(day.clone(), Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.past.page.picked.as_deref(), Some("unsaved"));
    assert_eq!(h.scene.find(&day).unwrap().0[1], top);
    assert!(h.scene.find("###history-newer").is_err());
    assert!(h.scene.find("###history-checkpoint").is_err());

    h.step(&mut app, &Step::Key(Key::DownArrow, 1)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert_eq!(app.past.page.picked.as_deref(), Some("older"));
    assert!(h.scene.find("###history-older").is_ok());

    h.step(&mut app, &Step::Click(day, Button::Left)).unwrap();
    h.frames(&mut app, 3).unwrap();
    assert!(h.scene.find("###history-newer").is_ok());
    assert!(h.scene.find("###history-checkpoint").is_ok());
}
