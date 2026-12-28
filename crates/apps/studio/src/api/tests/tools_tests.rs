//! `tools.call` (docs/apps/studio/agent-api/studio-tools.md): what an AI is
//! told, what its edits leave behind, and what stays the owner's.

use super::*;
use crate::api::scope;
use crate::api::tools::gate;

pub(super) const BLASTER: &str = r"weap:objects\test\blaster";

/// A level with an invented weapon: speed 2.5, mode auto, two parts.
pub(super) fn weapon(t: &Temp) -> App {
    let map = t.path("weapon.map");
    std::fs::write(&map, crate::app::tag_tests::map()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.tags = crate::app::TagDoc::new(crate::app::tag_tests::registry());
    app.dispatch(Action::OpenSource(map));
    assert!(app.session.is_open());
    app
}

pub(super) fn tool(api: &mut Api, app: &mut App, name: &str, arguments: Value) -> Value {
    let said = call(api, app, m::TOOLS_CALL, json!({"name": name, "arguments": arguments}));
    // However it went, what was read cannot end its own block.
    let text = said["text"].as_str().unwrap();
    assert!(text.matches("</studio-data>").count() <= 1, "{text}");
    said
}

/// It, when it worked.
pub(super) fn good(api: &mut Api, app: &mut App, name: &str, arguments: Value) -> Value {
    let said = tool(api, app, name, arguments.clone());
    assert!(said["failed"].is_null(), "{name} {arguments}: {said}");
    said
}

fn speed(api: &mut Api, app: &mut App) -> Value {
    good(api, app, "read", json!({"id": BLASTER, "path": "speed"}))["data"]["value"].clone()
}

#[test]
fn every_gated_method_is_one_studio_has() {
    let methods = Api::new().methods();
    for (name, ..) in gate::GATED {
        assert!(methods.iter().any(|d| d.name == *name), "{name}");
        assert!(!scope::OWNER_ONLY.contains(name), "{name} is a verdict already");
    }
}

#[test]
fn the_list_is_the_tools_a_client_is_shown() {
    let t = Temp::new("tools-list");
    let (mut api, mut app) = (Api::new(), app(&t));
    let listed = call(&mut api, &mut app, m::TOOLS_LIST, json!({}));
    let names: Vec<&str> = listed["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.join(", "), studio_proto::tools::names());
    // Each of them answers, if only with what it wants.
    for name in names {
        tool(&mut api, &mut app, name, json!({}));
    }
    assert_eq!(code_of(api.call(&mut app, m::TOOLS_CALL, json!({"name": "burn"}))), code::INVALID_PARAMS);
}

#[test]
fn what_is_the_owners_stays_theirs_however_it_is_asked() {
    let t = Temp::new("tools-gates");
    let (mut api, mut app) = (Api::new(), app(&t));
    let there = t.path("there.png");
    std::fs::write(&there, b"the owner's").unwrap();
    let there = there.display().to_string();
    for (method, params, why) in [
        ("image.generate", json!({}), "paid"),
        ("map.share", json!({}), "publishing"),
        (m::PACKAGE_ENABLE, json!({"id": "a"}), "verdict"),
        ("games.delete", json!({}), "deleting"),
        (m::VIEW_SNAPSHOT, json!({"out": there}), "saving_over"),
        (m::DOC_OPEN, json!({"map": "example", "discard": true}), "deleting"),
    ] {
        let said = tool(&mut api, &mut app, "call", json!({"method": method, "params": params}));
        assert_eq!(said["failed"], true, "{method}");
        assert_eq!(said["refused"]["why"], why, "{method}: {said}");
        assert_eq!(said["refused"]["owner"]["method"], method);
        assert!(!said["refused"]["owner"]["words"].as_str().unwrap().is_empty());
        // The same from Studio's own assistant.
        let e = api.call_as_chat(&mut app, method, params, Some("c1")).unwrap_err();
        assert_eq!(e.data.as_ref().unwrap()["why"], why, "{method}");
    }
    assert_eq!(std::fs::read(t.path("there.png")).unwrap(), b"the owner's");
    // Through a row of the command bar.
    let said = tool(&mut api, &mut app, "call", json!({"method": "command.run", "params": {"id": "method:image.generate", "query": ">image.generate"}}));
    assert_eq!(said["failed"], true, "{said}");
    // The owner's own call is held to none of it.
    assert!(api.call(&mut app, m::DOC_OPEN, json!({"map": "example", "discard": true})).is_ok());
    // A tool is no way round to a tool.
    let said = tool(&mut api, &mut app, "call", json!({"method": m::TOOLS_CALL, "params": {"name": "context"}}));
    assert_eq!(said["failed"], true);
}

#[test]
fn a_dry_run_says_what_would_change_and_changes_nothing() {
    let t = Temp::new("tools-dry");
    let (mut api, mut app) = (Api::new(), weapon(&t));
    let steps = app.edit_steps(true, 9);
    let edits = json!([{"id": BLASTER, "path": "speed", "times": 2}, {"id": BLASTER, "path": "parts", "do": "duplicate", "index": 0}]);
    let said = good(&mut api, &mut app, "change", json!({"edits": edits, "dry_run": true}));
    let rows = &said["data"]["rows"];
    assert_eq!((&rows[0]["was"], &rows[0]["now"]), (&json!(2.5), &json!(5.0)), "{said}");
    assert_eq!((&said["data"]["dry_run"], &said["data"]["step"]), (&json!(true), &Value::Null));
    assert_eq!(said["data"]["subject"], BLASTER);
    assert_eq!(speed(&mut api, &mut app), 2.5);
    assert_eq!(app.edit_steps(true, 9), steps);
    assert_eq!(app.unsaved_count(), 0);
}

#[test]
fn a_change_is_one_step_and_history_takes_it_back() {
    let t = Temp::new("tools-change");
    let (mut api, mut app) = (Api::new(), weapon(&t));
    let was = flag_position(&app);
    let edits = json!([
        {"id": BLASTER, "path": "speed", "value": 4.0},
        {"id": BLASTER, "path": "mode", "value": "off"},
        {"id": "netgame_flags[0]", "position": [7, 8, 9]},
    ]);
    let said = good(&mut api, &mut app, "change", json!({"edits": edits, "label": "make it quick"}));
    assert!(said["data"]["step"].is_u64(), "{said}");
    assert_eq!((speed(&mut api, &mut app), flag_position(&app)), (json!(4.0), [7.0, 8.0, 9.0]));
    let steps = good(&mut api, &mut app, "history", json!({}));
    assert_eq!(steps["data"]["made_with_change"], json!(["make it quick"]));

    good(&mut api, &mut app, "history", json!({"do": "undo"}));
    assert_eq!((speed(&mut api, &mut app), flag_position(&app)), (json!(2.5), was));
    good(&mut api, &mut app, "history", json!({"do": "redo"}));
    assert_eq!((speed(&mut api, &mut app), flag_position(&app)), (json!(4.0), [7.0, 8.0, 9.0]));

    // The owner's own step on top is theirs.
    call(&mut api, &mut app, m::SCENARIO_MOVE, json!({"block": "netgame_flags", "index": 0, "position": [1, 1, 1]}));
    let said = tool(&mut api, &mut app, "history", json!({"do": "undo"}));
    assert_eq!(said["failed"], true, "{said}");
    assert_eq!(flag_position(&app), [1.0, 1.0, 1.0]);
}

#[test]
fn one_refused_edit_keeps_all_of_them_out() {
    let t = Temp::new("tools-refused");
    let (mut api, mut app) = (Api::new(), weapon(&t));
    let edits = json!([
        {"id": BLASTER, "path": "speed", "value": 4.0},
        {"id": BLASTER, "path": "mode", "value": "sideways"},
        {"id": BLASTER, "path": "nothing", "value": 1},
    ]);
    let said = tool(&mut api, &mut app, "change", json!({"edits": edits}));
    assert_eq!((&said["failed"], &said["refused"]["why"]), (&json!(true), &json!("edit")), "{said}");
    let rows = said["data"]["rows"].as_array().unwrap();
    assert_eq!(rows.iter().filter(|row| row["refused"].is_string()).count(), 2);
    assert_eq!(speed(&mut api, &mut app), 2.5);
    assert!(app.edit_steps(true, 9).is_empty());
}

#[test]
fn a_thing_is_found_by_plain_words_and_read_by_its_id() {
    let t = Temp::new("tools-find");
    let (mut api, mut app) = (Api::new(), weapon(&t));
    let found = good(&mut api, &mut app, "find", json!({"query": "how fast is it", "id": BLASTER}));
    assert_eq!(found["data"]["rows"][0]["path"], "speed", "{found}");
    let flag = good(&mut api, &mut app, "read", json!({"id": "netgame_flags[0]"}));
    assert!(flag["data"]["fields"]["position"].is_array(), "{flag}");
    let list = good(&mut api, &mut app, "read", json!({"id": BLASTER, "path": "parts"}));
    assert_eq!(list["data"]["total"], 2, "{list}");
    let level = good(&mut api, &mut app, "read", json!({"id": "level"}));
    assert!(level["data"]["placed"].as_array().unwrap().iter().any(|row| row["id"] == "netgame_flags"));
    let method = good(&mut api, &mut app, "help", json!({"method": "scenario.move"}));
    assert!(method["data"]["example"]["position"].is_array());
    // What does not fit says what does.
    let past = tool(&mut api, &mut app, "read", json!({"id": "netgame_flags[9999]"}));
    assert!(past["data"]["error"].as_str().unwrap().contains("from 0"));
    let wrong = tool(&mut api, &mut app, "call", json!({"method": "scenario.move", "params": {"blok": "x"}}));
    assert!(wrong["data"]["example"]["position"].is_array(), "{wrong}");
}

#[test]
fn a_squad_is_changed_by_its_fields() {
    let t = Temp::new("tools-squad");
    let map = t.path("squads.map");
    std::fs::write(&map, fixture::fixture_with_encounters()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    app.dispatch(Action::OpenSource(map));
    let mut api = Api::new();
    let read = good(&mut api, &mut app, "read", json!({"id": "squad[0]"}));
    assert_eq!(read["data"]["name"], "grunts");
    let said = good(&mut api, &mut app, "change", json!({"edits": [{"id": "squad[0]", "path": "normal_count", "value": 7}]}));
    assert_eq!(said["data"]["rows"][0]["now"], 7, "{said}");
    good(&mut api, &mut app, "history", json!({"do": "undo"}));
    let read = good(&mut api, &mut app, "read", json!({"id": "squad[0]"}));
    let count = read["data"]["fields"].as_array().unwrap().iter().find(|f| f["path"] == "normal_count").unwrap()["value"].clone();
    assert_eq!(count, said["data"]["rows"][0]["was"]);
}

#[test]
fn a_note_is_there_the_next_time_and_the_owners_is_left_alone() {
    use crate::app::assistant_notes::{By, NoteEdit};
    let t = Temp::new("tools-notes");
    let (mut api, mut app) = (Api::new(), app(&t));
    let package = app.patch_package(None);
    app.assistants.change_notes(&package, By::Owner, &[NoteEdit::Add("Night, never day".into())]).unwrap();
    let edits = json!({"edits": [{"id": "notes", "value": "The red base is called Alpha"}], "dry_run": true});
    good(&mut api, &mut app, "change", edits.clone());
    assert_eq!(app.assistants.notes(&package).len(), 1);
    let steps = app.edit_steps(true, 9);
    let said = good(&mut api, &mut app, "change", json!({"edits": edits["edits"]}));
    assert_eq!((&said["data"]["rows"][0]["id"], &said["data"]["rows"][0]["was"]), (&json!("note:2"), &Value::Null));
    assert_eq!(app.edit_steps(true, 9), steps, "a note is no edit of the level");
    // The next conversation starts with them.
    let (mut api, said) = (Api::new(), good(&mut Api::new(), &mut app, "context", json!({})));
    let notes = &said["data"]["notes"];
    assert_eq!((&notes[0]["by"], &notes[1]["by"]), (&json!("owner"), &json!("assistant")), "{said}");
    for (edits, why) in [
        (json!([{"id": "note:2", "do": "remove"}, {"id": "note:1", "value": "Day"}]), "owner's own"),
        (json!([{"id": "note:9", "do": "remove"}]), "no note:9"),
        (json!([{"id": "notes"}]), "the note's words"),
        (json!([{"id": "notes", "value": "a"}, {"id": "netgame_flags[0]", "position": [1, 2, 3]}]), "of their own"),
    ] {
        let said = tool(&mut api, &mut app, "change", json!({"edits": edits}));
        assert_eq!(said["failed"], true, "{said}");
        assert!(said["data"].to_string().contains(why), "{why}: {said}");
    }
    assert_eq!(good(&mut api, &mut app, "read", json!({"id": "notes"}))["data"]["rows"].as_array().unwrap().len(), 2);
    let raw = api.call(&mut app, m::NOTES_WRITE, json!({"note": 1}));
    assert_eq!(code_of(raw), code::REFUSED, "nobody is the owner over the socket");
    good(&mut api, &mut app, "change", json!({"edits": [{"id": "note:2", "do": "remove"}]}));
    assert_eq!(app.assistants.notes(&package).len(), 1);
}

#[test]
fn context_names_what_is_open_and_selected() {
    let t = Temp::new("tools-context");
    let (mut api, mut app) = (Api::new(), app(&t));
    app.dispatch(Action::Select(Some((BlockKind::NetgameFlags, 0))));
    let said = good(&mut api, &mut app, "context", json!({}));
    assert_eq!(said["data"]["level"], "example");
    assert_eq!(said["data"]["selected"][0]["id"], "netgame_flags[0]", "{said}");
    let mut empty = App::new();
    let said = good(&mut api, &mut empty, "context", json!({}));
    assert!(said["data"]["level"].is_null());
    let said = tool(&mut api, &mut empty, "read", json!({"id": "level"}));
    assert_eq!(said["failed"], true);
}
