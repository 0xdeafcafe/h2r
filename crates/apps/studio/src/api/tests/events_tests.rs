//! `events.*` over the invented level with a volume named `yard`
//! (`scenario_edit::fixture::fixture_with_named_volumes`): a script
//! started, an event made, read back, changed and undone, and what is
//! refused.

use super::*;

fn open(t: &Temp) -> (Api, App) {
    let mut app = app(t);
    let mut api = Api::new();
    let map = t.path("arena.map");
    std::fs::write(&map, fixture::fixture_with_named_volumes()).unwrap();
    call(&mut api, &mut app, m::SOURCE_OPEN, json!({"path": map.display().to_string()}));
    (api, app)
}

fn ambush() -> Value {
    json!({
        "name": "ambush",
        "when": {"enters": {"area": "yard", "who": "players"}},
        "delay": 60,
        "repeat": "once",
        "actions": [{"message": {"to": "all", "text": "Behind you"}}, "checkpoint"],
    })
}

#[test]
fn an_event_is_made_read_back_changed_and_undone() {
    let t = Temp::new("events-api");
    let (mut api, mut app) = open(&t);
    let v = call(&mut api, &mut app, m::EVENTS_LIST, json!({}));
    assert_eq!((&v["state"], &v["events"]), (&json!("no_script"), &json!([])));
    assert!(v["why"].as_str().unwrap().contains("Start a script"));
    assert!(v["names"].as_array().unwrap().contains(&json!({"name": "yard", "kind": "an area"})), "{v}");
    let made = json!({"op": "add", "value": ambush()});
    assert_eq!(code_of(api.call(&mut app, m::EVENTS_EDIT, made.clone())), code::REFUSED);

    call(&mut api, &mut app, m::EVENTS_EDIT, json!({"op": "start"}));
    let v = call(&mut api, &mut app, m::EVENTS_EDIT, made);
    assert_eq!((&v["event"], &v["problems"], &v["unsaved"]), (&json!(0), &json!([]), &json!(true)));
    let v = call(&mut api, &mut app, m::EVENTS_LIST, json!({}));
    let e = &v["events"][0];
    assert_eq!(e["value"], ambush(), "what was sent comes back");
    assert_eq!(e["when"], "a player enters yard");
    assert_eq!(e["if"], "always");
    assert_eq!((&e["after"], &e["repeat"]), (&json!("2 s"), &json!("Once")));
    assert_eq!(e["do"], "Message “Behind you”, checkpoint");
    let rules = call(&mut api, &mut app, m::RULES_GET, json!({"text": true}));
    assert!(rules.to_string().contains("on enter(yard"), "{rules}");

    let v = call(&mut api, &mut app, m::EVENTS_SELECT, json!({"event": 0, "action": 1}));
    assert_eq!(v, json!({"event": 0, "action": 1, "skill": "normal", "squads": []}));
    let v = call(&mut api, &mut app, m::EVENTS_SELECT, json!({"skill": "heroic"}));
    assert_eq!((&v["event"], &v["skill"]), (&json!(0), &json!("heroic")), "the pick stays");
    let mut later = ambush();
    later["delay"] = json!(300);
    call(&mut api, &mut app, m::EVENTS_EDIT, json!({"op": "set", "event": 0, "value": later}));
    app.dispatch(Action::UndoIn(crate::app::ToolKind::Scenario));
    let v = call(&mut api, &mut app, m::EVENTS_LIST, json!({"search": "behind once"}));
    assert_eq!(v["events"][0]["after"], "2 s");
    let v = call(&mut api, &mut app, m::EVENTS_LIST, json!({"search": "squad"}));
    assert_eq!(v["events"], json!([]));
}

#[test]
fn a_wrong_request_and_a_refused_one_change_nothing() {
    let t = Temp::new("events-api-refused");
    let (mut api, mut app) = open(&t);
    call(&mut api, &mut app, m::EVENTS_EDIT, json!({"op": "start"}));
    call(&mut api, &mut app, m::EVENTS_EDIT, json!({"op": "add", "value": ambush()}));
    let text = app.rules.text.clone();
    let mut nowhere = ambush();
    nowhere["when"] = json!({"enters": {"area": "yart", "who": "players"}});
    for (params, want) in [
        (json!({"op": "set", "event": 0, "value": nowhere}), code::REFUSED),
        (json!({"op": "add", "value": ambush()}), code::REFUSED),
        (json!({"op": "set", "event": 0, "value": {"name": "ambush"}}), code::INVALID_PARAMS),
        (json!({"op": "remove", "event": 4}), code::INVALID_PARAMS),
        (json!({"op": "stop"}), code::INVALID_PARAMS),
    ] {
        assert_eq!(code_of(api.call(&mut app, m::EVENTS_EDIT, params.clone())), want, "{params}");
    }
    assert_eq!(app.rules.text, text);
    assert_eq!(code_of(api.call(&mut app, m::EVENTS_TRY, json!({"event": 0}))), code::REFUSED, "no game");
}
