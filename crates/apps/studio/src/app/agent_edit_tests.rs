//! Agent requests (`app::agent_edit`): the pure plans, and a real request
//! over the invented map of `shell_tests`, its steps made by the same
//! window commands `tag.set` runs.

use agent_proto::Response;
use map::TagId;
use scenario_edit::encounters::{Target as Element, Val};
use scenario_edit::fixture;
use serde_json::{Value, json};
use studio_proto::method as m;

use super::*;
use crate::api::Api;
use crate::assistant::requests::EditContext;
use crate::assistant::tests::Fakes;
use crate::app::encounters::EncounterAction;
use crate::app::review::{Kind, State as Verdict, Target};
use crate::app::shell_tests::{self, Temp, kit_id};
use crate::app::tag_tests::weap_id;
use crate::app::{Action, Doc};

fn context(map: &str, package: Option<&str>) -> EditContext {
    EditContext {
        map: map.into(),
        package: package.map(str::to_owned),
        scope: format!("this scenario only ({map})"),
    }
}

#[test]
fn a_request_is_stale_once_another_map_or_package_is_open() {
    let asked = context("a10", Some("street-pass"));
    assert_eq!(stale_reason(&asked, Some("a10"), Some("street-pass")), None);
    assert!(stale_reason(&asked, Some("b30"), Some("street-pass")).unwrap().contains("map b30"));
    assert!(stale_reason(&asked, None, Some("street-pass")).unwrap().contains("no map"));
    let other = stale_reason(&asked, Some("a10"), None).unwrap();
    assert!(other.contains("no package") && other.contains("street-pass"), "{other}");
}

#[test]
fn a_tag_request_admits_only_its_tag() {
    let key = r"weap:objects\rifle";
    let tag = Subject::Tag(key.into());
    assert!(in_scope(&tag, m::TAG_SET, &json!({"tag": key, "path": "speed"})).is_ok());
    // An id is checked after the call, by the steps it made.
    assert!(in_scope(&tag, m::TAG_SET, &json!({"tag": "0xe1230003"})).is_ok());
    assert!(in_scope(&tag, m::TAG_SET, &json!({"tag": r"itmc:kit"})).is_err());
    // An edit of the tag as a document is an edit of the tag.
    assert!(in_scope(&tag, m::EFFECT_EDIT, &json!({"tag": key, "edits": []})).is_ok());
    assert!(in_scope(&tag, m::SHADER_EDIT, &json!({"tag": r"shad:kit", "edits": []})).is_err());
    assert!(in_scope(&tag, m::SHADER_GRAPH_EDIT, &json!({"graph": 1, "edits": []})).is_err());
    assert!(in_scope(&tag, m::ENCOUNTERS_EDIT, &json!({"op": "set"})).is_err());
    assert!(in_scope(&tag, m::DOC_UNDO, &json!({"doc": key})).is_err());
    assert!(in_scope(&tag, m::DOC_UNDO, &json!({"doc": "map"})).is_err());
    assert!(in_scope(&tag, m::DOC_UNDO, &json!({"doc": "model"})).is_err());
    assert!(in_scope(&tag, m::REVIEW_ADD, &json!({"target": {"tag": key}})).is_ok());
    assert!(in_scope(&tag, m::REVIEW_ADD, &json!({"target": {"tag": "itmc:kit"}})).is_err());
}

#[test]
fn a_squad_request_admits_only_edits_of_its_squad() {
    let squad = Subject::Squad { scenario: r"scnr:a10".into(), index: 2, name: "grunts".into() };
    let set = |target: Value| json!({"op": "set", "target": target, "fields": {}});
    assert!(in_scope(&squad, m::ENCOUNTERS_EDIT, &set(json!({"kind": "squad", "index": 2}))).is_ok());
    assert!(in_scope(&squad, m::ENCOUNTERS_EDIT, &set(json!({"kind": "start", "squad": 2, "index": 0}))).is_ok());
    assert!(in_scope(&squad, m::ENCOUNTERS_EDIT, &set(json!({"kind": "squad", "index": 3}))).is_err());
    assert!(in_scope(&squad, m::ENCOUNTERS_EDIT, &set(json!({"kind": "zone", "index": 0}))).is_err());
    let add = |squad: u64| json!({"op": "add", "kind": "start", "squad": squad, "position": [0, 0, 0]});
    assert!(in_scope(&squad, m::ENCOUNTERS_EDIT, &add(2)).is_ok());
    assert!(in_scope(&squad, m::ENCOUNTERS_EDIT, &add(1)).is_err());
    assert!(in_scope(&squad, m::ENCOUNTERS_EDIT, &json!({"op": "fill", "zone": 0, "area": 0})).is_err());
    assert!(in_scope(&squad, m::TAG_SET, &json!({"tag": "scnr:a10"})).is_err());
    // A renamed squad is the same request.
    assert!(squad.same(&Subject::Squad { scenario: r"scnr:a10".into(), index: 2, name: "elites".into() }));
}

#[test]
fn a_squad_request_may_remove_its_spawns_but_not_the_squad() {
    let squad = Subject::Squad { scenario: r"scnr:a10".into(), index: 2, name: "grunts".into() };
    let remove = |target: Value| in_scope(&squad, m::ENCOUNTERS_EDIT, &json!({"op": "remove", "target": target}));
    assert!(remove(json!({"kind": "start", "squad": 2, "index": 0})).is_ok());
    assert!(remove(json!({"kind": "start", "squad": 1, "index": 0})).is_err());
    assert!(remove(json!({"kind": "squad", "index": 2})).unwrap_err().contains("would take its number"));
    assert!(remove(json!({"kind": "squad", "index": 1})).is_err());
}

#[test]
fn a_rollback_takes_the_chats_steps_but_never_over_the_owners() {
    let (tag, other) = (TagId(1), TagId(2));
    let ours = [11, 13];
    // The owner's older step of the tag, and a newer one of another tag.
    let steps = [(Some(tag), 9), (Some(tag), 11), (Some(other), 12), (Some(tag), 13)];
    assert_eq!(rollback_plan(&steps, &ours, tag), Ok(2));
    // The owner edited the tag after the assistant did.
    let after = [(Some(tag), 11), (Some(tag), 12), (Some(tag), 13)];
    assert!(rollback_plan(&after, &ours, tag).unwrap_err().contains("you edited"));
    // A squashed import over several tags counts as the owner's.
    let squashed = [(Some(tag), 11), (None, 12)];
    assert!(rollback_plan(&squashed, &ours, tag).is_err());
    assert!(rollback_plan(&[(Some(tag), 9)], &ours, tag).is_err(), "nothing left");
}

#[test]
fn the_chats_steps_group_only_when_nothing_sits_between_them() {
    let t = Some(TagId(1));
    assert_eq!(group_plan(&[(t, 9), (t, 11), (t, 13)], &[11, 13]), Ok(Some(1)));
    assert_eq!(group_plan(&[(t, 9), (t, 11)], &[11]), Ok(None));
    assert!(group_plan(&[(t, 11), (t, 12), (t, 13)], &[11, 13]).is_err());
    assert!(group_plan(&[(t, 9)], &[11]).is_err());
}

#[test]
fn changes_name_each_field_with_both_values() {
    let original = json!({"speed": 1.5, "mode": "off", "flags": ["loud"], "parts": [{"value": 1}, {"value": 2}]});
    let proposed = json!({"speed": 2.0, "mode": "off", "flags": ["loud", "quiet"], "parts": [{"value": 1}, {"value": 7}, {"value": 0}]});
    let (rows, more) = changes(&original, &proposed);
    assert_eq!(more, 0);
    let row = |p: &str| rows.iter().find(|c| c.path == p).cloned();
    assert_eq!(row("speed").map(|c| (c.original, c.proposed)), Some(("1.5".into(), "2.0".into())));
    assert_eq!(row("flags").map(|c| c.proposed), Some(r#"["loud","quiet"]"#.into()), "a leaf list is one row");
    assert_eq!(row("parts").map(|c| (c.original, c.proposed)), Some(("2 elements".into(), "3 elements".into())));
    assert_eq!(row("parts[1].value").map(|c| c.proposed), Some("7".into()));
    assert!(row("mode").is_none() && row("parts[0].value").is_none(), "unchanged fields are not rows");

    let many: serde_json::Map<String, Value> = (0..MAX_CHANGES + 5).map(|i| (format!("f{i}"), json!(i))).collect();
    let (rows, more) = changes(&json!({}), &Value::Object(many));
    assert_eq!((rows.len(), more), (MAX_CHANGES, 5));
}

/// The request as the window would send it, about the kit.
fn send(app: &mut App) -> (u64, String) {
    app.dispatch(Action::OpenDoc(Doc::Tag(kit_id())));
    let (key, context) = app.active_tag_context().expect("the kit can be edited");
    if app.chat_socket.is_none() {
        Fakes::install(app);
    }
    let ask = Ask { scope: AskScope { subject: Subject::Tag(key.clone()), context }, request: "more of them".into() };
    (app.agent_ask(ask).unwrap(), key)
}

/// One call of the assistant's as `api::Api::take` runs it: the gate, the call, the
/// attribution. `run` stands for the call's work.
fn chat(app: &mut App, method: &str, params: Value, run: impl FnOnce(&mut App) -> Value) -> Result<Value, String> {
    app.agent_gate(method, &params).map_err(|e| e.message)?;
    let watch = app.agent_watch();
    let result = run(app);
    let mut reply = Some(Response::ok(json!(1), result));
    if let Some(w) = watch {
        app.agent_attribute(w, method, &params, &mut reply);
    }
    let reply = reply.unwrap();
    match reply.error {
        Some(e) => Err(e.message),
        None => Ok(reply.result.unwrap_or_default()),
    }
}

fn count(app: &App) -> Value {
    tag_api::read_tag(&app.tags, kit_id()).unwrap()["fields"]["count"].clone()
}

#[test]
fn a_chat_edit_is_compared_grouped_and_rolled_back_with_its_review() {
    let t = Temp::new("agent-request");
    let mut app = shell_tests::app(&t.0);
    let asked = Fakes::install(&mut app);
    let (id, key) = send(&mut app);
    let message = asked.sent().remove(0);
    assert!(message.contains(&format!("Agent request #{id}")) && message.contains(&key), "{message}");
    let before = count(&app);

    // Nothing staged: review.add is refused.
    let review = json!({"kind": "tag", "title": "more", "target": {"tag": key}});
    assert!(chat(&mut app, m::REVIEW_ADD, review.clone(), |_| json!({})).unwrap_err().contains("nothing is staged"));
    for method in [m::DOC_UNDO, m::TAG_TAKE, m::TAG_IMPORT, m::PACKAGE_ENABLE, m::SHELL_MENU, "future.write"] {
        assert!(app.agent_gate(method, &json!({"tag": key})).is_err(), "{method}");
    }
    // Two edits of the kit, as tag.set makes them.
    for n in [5, 6] {
        let p = json!({"tag": key, "path": "count", "value": n});
        chat(&mut app, m::TAG_SET, p, |app| {
            shell_tests::set(app, kit_id(), "count", json!(n));
            json!({"value": n})
        })
        .unwrap();
    }
    let view = app.agent_view(&Subject::Tag(key.clone())).unwrap();
    assert_eq!(view.calls, 2);
    assert_eq!(view.changes.len(), 1, "{:?}", view.changes);
    assert_eq!(view.changes[0].path, "count");
    assert_eq!(view.changes[0].proposed, "6");
    assert!(view.roll_back.is_ok() && view.group.is_ok(), "{view:?}");

    chat(&mut app, m::CHECK_RUN, json!({}), |_| json!({"counts":{"error":0,"warning":2}})).unwrap();
    assert!(app.agent_view(&Subject::Tag(key.clone())).unwrap().notes.iter().any(|n| n.contains("2 warnings")));
    // review.add links the review and makes the edits one undo step.
    let item = app.review_add(Kind::Tag, "more", "", Some(Target::Tag(key.clone())), None).unwrap();
    chat(&mut app, m::REVIEW_ADD, review, |_| json!({"id": item})).unwrap();
    let view = app.agent_view(&Subject::Tag(key.clone())).unwrap();
    assert_eq!(view.phase, Phase::Proposed);
    assert!(app.agent_gate(m::TAG_SET, &json!({"tag":key})).is_err());
    assert_eq!(view.review, Some((item, Verdict::Pending)));
    assert!(view.group.is_err(), "already one step");
    let ours: Vec<_> = app.tags.undo_steps().into_iter().filter(|s| s.1 > app.agent_edits.get(id).unwrap().mark).collect();
    assert_eq!(ours.len(), 1, "one undo step: {ours:?}");

    // Saving stays the owner's.
    assert!(chat(&mut app, m::DOC_SAVE, json!({}), |_| json!({})).unwrap_err().contains("owner"));

    // The owner's Roll back takes the edit back and discards the review;
    // nothing is accepted.
    app.agent_action(AgentAction::RollBack(id));
    assert_eq!(count(&app), before);
    assert_eq!(app.agent_edits.get(id).unwrap().phase, Phase::RolledBack);
    assert_eq!(app.reviews.get(item).unwrap().state, Verdict::Discarded);
    // A closed request binds the assistant no more.
    assert!(app.agent_gate(m::DOC_SAVE, &json!({})).is_ok());
}

#[test]
fn an_edit_of_another_tag_is_refused_before_the_write() {
    let t = Temp::new("agent-scope");
    let mut app = shell_tests::app(&t.0);
    let (id, _) = send(&mut app);
    let speed = |app: &App| tag_api::read_tag(&app.tags, weap_id()).unwrap()["fields"]["speed"].clone();
    let was = speed(&app);
    // A numeric ID for another tag must be refused before dispatch.
    let p = json!({"tag": format!("{:#010x}", weap_id().0), "path": "speed", "value": 9.0});
    let why = chat(&mut app, m::TAG_SET, p, |app| {
        let _ = app;
        panic!("the foreign tag must never receive an edit")
    })
    .unwrap_err();
    assert!(why.contains("outside the request"), "{why}");
    assert_eq!(speed(&app), was, "undone");
    assert!(app.agent_edits.get(id).unwrap().calls.is_empty());
}

#[test]
fn the_owners_later_edit_holds_back_the_rollback() {
    let t = Temp::new("agent-owner");
    let mut app = shell_tests::app(&t.0);
    let (id, key) = send(&mut app);
    let p = json!({"tag": key, "path": "count", "value": 5});
    chat(&mut app, m::TAG_SET, p, |app| {
        shell_tests::set(app, kit_id(), "count", json!(5));
        json!({})
    })
    .unwrap();
    // The owner, in the window: not a call of the assistant's.
    shell_tests::set(&mut app, kit_id(), "count", json!(8));
    let view = app.agent_view(&Subject::Tag(key)).unwrap();
    assert!(view.notes.iter().any(|n| n.contains("You edited")), "{:?}", view.notes);
    assert!(view.roll_back.is_err());
    assert!(app.agent_roll_back(id).is_err());
    assert_eq!(count(&app), json!(8), "the owner's edit stays");
    // Ending keeps both.
    app.agent_action(AgentAction::End(id));
    assert_eq!(app.agent_edits.get(id).unwrap().phase, Phase::Ended);
    assert!(app.agent_edits.open().is_none());
}

#[test]
fn a_new_request_ends_the_open_one() {
    let t = Temp::new("agent-next");
    let mut app = shell_tests::app(&t.0);
    let (first, _) = send(&mut app);
    let (second, _) = send(&mut app);
    assert_eq!(app.agent_edits.get(first).unwrap().phase, Phase::Ended);
    assert_eq!(app.agent_edits.open().map(|r| r.id), Some(second));
}

#[test]
fn a_stale_request_refuses_the_chats_edit() {
    let t = Temp::new("agent-stale");
    let mut app = shell_tests::app(&t.0);
    let (id, key) = send(&mut app);
    // The owner moved to another package since.
    app.opened_package = Some("street-pass".into());
    let p = json!({"tag": key, "path": "count", "value": 5});
    let e = app.agent_gate(m::TAG_SET, &p).unwrap_err();
    assert_eq!(e.data.as_ref().unwrap()["reason"], "stale");
    assert_eq!(e.data.as_ref().unwrap()["request"], id);
    assert!(app.agent_roll_back(id).is_err());
    // Reads stay open.
    assert!(app.agent_gate(m::TAG_READ, &json!({"tag": key})).is_ok());
}

/// A window over the invented campaign encounter, with a request about its
/// first squad.
fn send_squad(t: &Temp) -> (App, Subject) {
    let map = t.0.join("encounters.map");
    std::fs::write(&map, fixture::fixture_with_encounters()).unwrap();
    let mut app = App::new();
    app.set_data_root(t.0.join("data"));
    app.dispatch(Action::OpenSource(map));
    let context = context(app.loaded_map().expect("a map is open"), None);
    let subject = Subject::Squad { scenario: "scnr:test".into(), index: 0, name: "grunts".into() };
    Fakes::install(&mut app);
    let ask = Ask { scope: AskScope { subject: subject.clone(), context }, request: "call them elites".into() };
    app.agent_ask(ask).unwrap();
    (app, subject)
}

fn set_name(name: &str) -> Value {
    json!({"op": "set", "target": {"kind": "squad", "index": 0}, "fields": {"name": name}})
}

/// The assistant's rename, through the API's own `encounters.edit`.
fn chat_rename(app: &mut App, name: &str) -> Result<Value, String> {
    let params = set_name(name);
    chat(app, m::ENCOUNTERS_EDIT, params.clone(), |app| {
        Api::new().call(app, m::ENCOUNTERS_EDIT, params).unwrap()
    })
}

fn review_squad() -> Value {
    json!({"kind": "tag", "title": "squad", "target": {"tag": "scnr:test"}})
}

#[test]
fn the_chats_own_rename_keeps_the_squad_request() {
    let t = Temp::new("agent-squad-rename");
    let (mut app, subject) = send_squad(&t);
    chat_rename(&mut app, "vanguard").unwrap();
    chat_rename(&mut app, "rearguard").unwrap();
    assert_eq!(app.agent_view(&subject).unwrap().calls, 2);
    let request = app.agent_edits.open().unwrap();
    assert_eq!(request.scope.subject.label(), "Squad rearguard (#0)");
    chat(&mut app, m::REVIEW_ADD, review_squad(), |_| json!({"id": 1})).unwrap();
    assert_eq!(app.agent_edits.open().unwrap().phase, Phase::Proposed);
}

#[test]
fn the_owners_rename_of_the_squad_still_makes_the_request_stale() {
    let t = Temp::new("agent-squad-owner");
    let (mut app, _) = send_squad(&t);
    chat_rename(&mut app, "vanguard").unwrap();
    let fields = vec![("name".to_owned(), Val::Text("mine".into()))];
    assert!(app.encounter_apply(EncounterAction::Set { target: Element::Squad(0), fields }).is_ok());
    for (method, params) in [(m::REVIEW_ADD, review_squad()), (m::ENCOUNTERS_EDIT, set_name("vanguard"))] {
        let e = app.agent_gate(method, &params).unwrap_err();
        assert_eq!(e.data.unwrap()["reason"], "stale", "{method}");
    }
}

#[test]
fn the_chat_cannot_remove_the_requested_squad() {
    let t = Temp::new("agent-squad-remove");
    let (mut app, _) = send_squad(&t);
    let p = json!({"op": "remove", "target": {"kind": "squad", "index": 0}});
    let why = chat(&mut app, m::ENCOUNTERS_EDIT, p, |_| panic!("the squad must never be removed")).unwrap_err();
    assert!(why.contains("would take its number"), "{why}");
    assert_eq!(app.session.encounters().unwrap().now.squads[0].name(), "grunts");
}
