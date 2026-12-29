//! A call never leaves the question about unsaved changes behind it.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{A_NEW_LEVEL, OR_CLOSE, answered, may_ask, over_unsaved};
use crate::api::Api;
use crate::app::shell_tests as tabbed;
use crate::app::{Action, App, Doc};

/// An app with a change to its level that is not saved.
fn changed(t: &tabbed::Temp) -> App {
    let mut app = tabbed::app(&t.0);
    tabbed::set(&mut app, tabbed::kit_id(), "count", json!(9));
    assert!(app.doc_dirty(Doc::Map));
    app
}

fn dialog(api: &mut Api, app: &mut App, id: &str) -> Option<Value> {
    let listed = api.call(app, m::SHELL_DIALOGS, json!({})).unwrap();
    listed["dialogs"].as_array().unwrap().iter().find(|d| d["id"] == id).cloned()
}

#[test]
fn a_new_map_over_unsaved_changes_is_refused_and_asks_nothing() {
    let t = tabbed::Temp::new("new-over-unsaved");
    let mut app = changed(&t);
    let mut api = Api::new();
    let name = app.unsaved_before(&Action::OpenPackageEntry("yard".into())).remove(0);

    let refused = api.call(&mut app, m::MAP_NEW, json!({"name": "Yard"})).unwrap_err();
    assert_eq!(refused.code, code::UNSAVED);
    for says in [name.as_str(), "doc.save", "\"discard\": true"] {
        assert!(refused.message.contains(says), "{says} in {}", refused.message);
    }
    assert!(app.pending().is_none() && app.new_map_running().is_none());
    assert_eq!(dialog(&mut api, &mut app, "unsaved"), None);

    // With `discard` it goes on to what else is in its way, and a build that
    // cannot start loses nothing.
    let refused = api.call(&mut app, m::MAP_NEW, json!({"name": "Yard", "discard": true})).unwrap_err();
    assert_eq!(refused.code, code::REFUSED, "{}", refused.message);
    assert!(app.doc_dirty(Doc::Map) && app.pending().is_none());
}

#[test]
fn only_a_call_that_leaves_the_level_is_refused_over_its_changes() {
    let t = tabbed::Temp::new("over-unsaved");
    let app = changed(&t);
    assert_eq!(over_unsaved(&app, A_NEW_LEVEL, OR_CLOSE).unwrap_err().code, code::UNSAVED);
    let saved = tabbed::Temp::new("over-saved");
    assert!(over_unsaved(&tabbed::app(&saved.0), A_NEW_LEVEL, OR_CLOSE).is_ok());
}

/// Whatever a call did, a question it raised is its refusal.
#[test]
fn a_question_a_call_raised_is_its_refusal() {
    let t = tabbed::Temp::new("asked-by-call");
    let mut app = changed(&t);
    app.dispatch(Action::CloseDoc(Doc::Map));
    assert!(app.pending().is_some());
    let e = answered(&mut app, Ok(json!({"made": 1}))).unwrap_err();
    assert_eq!(e.code, code::UNSAVED);
    let data = e.data.unwrap();
    assert_eq!(data["done"], json!({"made": 1}));
    assert_eq!(data["unsaved"].as_array().unwrap().len(), 1);
    assert!(app.pending().is_none() && app.session.is_open());

    assert_eq!(answered(&mut app, Ok(json!(1))).unwrap(), json!(1), "with no question it is the answer");
    assert!(may_ask(m::STUDIO_RESTART) && !may_ask(m::MAP_NEW));
}

/// The person's question is listed with its words, a call that has nothing
/// to do with it leaves it, and closing it is its Cancel.
#[test]
fn the_open_question_is_listed_and_can_be_cancelled() {
    let t = tabbed::Temp::new("listed-question");
    let mut app = changed(&t);
    let mut api = Api::new();
    assert_eq!(dialog(&mut api, &mut app, "unsaved"), None);

    app.dispatch(Action::CloseDoc(Doc::Map));
    let asked = dialog(&mut api, &mut app, "unsaved").expect("listed while it waits");
    let asks = app.unsaved_asks().unwrap();
    assert_eq!(asked["open"], true);
    assert_eq!(asked["unsaved"], json!(asks.unsaved));
    assert!(asked["asks"].as_str().unwrap().starts_with(&asks.question));

    let opened = api.call(&mut app, m::SHELL_DIALOG, json!({"id": "unsaved"})).unwrap_err();
    assert_eq!(opened.code, code::REFUSED);
    assert!(app.pending().is_some());

    let closed = api.call(&mut app, m::SHELL_DIALOG, json!({"id": "unsaved", "open": false})).unwrap();
    assert_eq!((&closed["id"], &closed["open"]), (&json!("unsaved"), &json!(false)));
    assert!(app.pending().is_none() && app.session.is_open() && app.doc_dirty(Doc::Map));
    assert_eq!(dialog(&mut api, &mut app, "unsaved"), None);
}
