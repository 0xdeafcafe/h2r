//! History over real packages (docs/apps/studio/design/history.md): what was
//! saved is an entry, everything goes back to a save point as a new entry,
//! that goes back too, and a value that changed again since is a choice.

use super::*;
use crate::app::package_doc;
use crate::app::package_journal::as_by;
use crate::app::past::{Ask, Entry, Stands, Who};
use crate::app::tag_tests::{app as tags_app, weap_id};

struct Works {
    app: App,
    api: Api,
    tag: String,
}

impl Works {
    /// The invented weapon open, edits going to package `mine`.
    fn new(t: &Temp) -> Self {
        let (mut app, _, _) = tags_app(&t.0);
        app.edits_to_target();
        let data = app.data_root();
        package_doc::new(&data, "mine", "Mine").unwrap();
        package_doc::edit_target(&data, Some("mine"), false).unwrap();
        let tag = format!("weap:{}", app.tags.tag(weap_id()).unwrap().name);
        Self { app, api: Api::new(), tag }
    }

    fn save_speed(&mut self, v: f64) -> String {
        call(&mut self.api, &mut self.app, m::TAG_SET, json!({"tag": self.tag, "path": "speed", "value": v}));
        let saved = call(&mut self.api, &mut self.app, m::TAG_SAVE, json!({"tag": self.tag}));
        let id = saved["change"]["id"].as_str().unwrap_or_else(|| panic!("no journal entry for the save: {saved}"));
        assert_eq!(saved["change"]["package"], "mine");
        format!("change:mine/{id}")
    }

    fn speed(&self) -> Option<f64> {
        let list = self.app.patches_read("mine").unwrap();
        list.iter().flat_map(|p| p.set.iter()).find(|l| l.path == "speed").and_then(|l| l.value.as_f64())
    }

    fn entry(&mut self, is: impl Fn(&Entry) -> bool) -> Entry {
        self.app.past_follow();
        let book = self.app.past.book.clone().unwrap();
        book.entries().iter().find(|e| is(e)).map(|e| Entry::clone(e)).unwrap_or_else(|| panic!("not in {:?}", book.entries()))
    }
}

#[test]
fn everything_goes_back_to_a_save_point_and_that_goes_back_too() {
    let t = Temp::new("past-point");
    let mut w = Works::new(&t);
    w.save_speed(4.0);
    w.app.run_past(Ask::Point("Four".into()));
    as_by("agent:s1", || w.save_speed(5.0));
    let point = w.entry(|e| e.words == "Four");
    assert_eq!(point.stands, Stands::Point { by_itself: false });
    assert_eq!(w.entry(|e| e.who == Who::Agent).package, "Mine");

    // Looked at, it shows what is different since, and changes nothing.
    w.app.run_past(Ask::Look(Some(point.key.clone())));
    w.app.past_detail(&point.key);
    let since = w.app.past.front().unwrap().1.unwrap().clone();
    assert_eq!(since.things.len(), 1, "{since:?}");
    assert_eq!((since.things[0].package.as_str(), since.things[0].values.len()), ("mine", 1));
    assert_eq!(w.speed(), Some(5.0));

    let had = w.app.change_list("mine").unwrap().len();
    w.app.run_past(Ask::BringBack { key: point.key, thing: None });
    assert_eq!((w.speed(), w.app.past.page.then.clone()), (Some(4.0), None));
    assert_eq!(w.app.change_list("mine").unwrap().len(), had + 1, "it is a change of its own");
    let back = w.app.past.page.picked.clone().unwrap();
    w.app.run_past(Ask::Undo { key: back, thing: None });
    assert_eq!(w.speed(), Some(5.0));
}

#[test]
fn what_changed_again_since_is_chosen_and_a_value_goes_back_alone() {
    let t = Temp::new("past-clash");
    let mut w = Works::new(&t);
    let mine = w.save_speed(4.0);
    let theirs = as_by("agent:s1", || w.save_speed(5.0));
    assert_eq!(w.entry(|e| e.key == mine).who, Who::You);
    assert_eq!(w.entry(|e| e.key == theirs).who, Who::Agent);

    w.app.run_past(Ask::Undo { key: mine.clone(), thing: None });
    assert!(w.app.past.page.choosing);
    assert_eq!((w.app.past.details[&mine].clashes.len(), w.speed()), (1, Some(5.0)), "nothing goes before it is chosen");
    w.app.run_past(Ask::Choose { key: mine.clone(), clash: None, takes_back: false });
    w.app.run_past(Ask::Settle(mine));
    assert_eq!(w.speed(), Some(5.0), "it stays as it is");

    w.app.run_past(Ask::UndoValue { key: theirs, thing: 0, value: 0 });
    assert_eq!(w.speed(), Some(4.0));
}

#[test]
fn what_was_tried_is_dropped_at_once() {
    let t = Temp::new("past-try");
    let mut w = Works::new(&t);
    w.save_speed(4.0);
    w.app.run_past(Ask::Try);
    assert!(w.app.past.trying().is_some());
    w.save_speed(6.0);
    w.app.run_past(Ask::Tried { keep: false });
    assert_eq!((w.speed(), w.app.past.trying().is_none()), (Some(4.0), true));
}

#[test]
fn a_save_point_that_was_forgotten_is_put_back_and_one_in_use_stays() {
    let t = Temp::new("past-forget");
    let mut w = Works::new(&t);
    w.save_speed(4.0);
    w.app.run_past(Ask::Point("Four".into()));
    let key = w.entry(|e| e.words == "Four").key;
    w.app.run_past(Ask::Discard(key.clone()));
    assert_eq!(w.entry(|e| e.key == key).stands, Stands::Undone);
    w.app.run_past(Ask::Again(key.clone()));
    assert_eq!(w.entry(|e| e.key == key).stands, Stands::Point { by_itself: false });

    w.app.run_past(Ask::Try);
    let from = w.entry(|e| e.is_point() && e.key != key).key;
    w.app.run_past(Ask::Discard(from.clone()));
    assert!(w.app.past.trying().is_some() && w.entry(|e| e.key == from).is_point());
}
