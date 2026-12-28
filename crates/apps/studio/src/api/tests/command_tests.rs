//! The popup uses these two methods over the same registry as the socket.
use super::*;

#[test]
fn list_and_run_the_registered_method_with_typed_arguments() {
    let dir = Temp::new("command-method");
    let mut app = app(&dir);
    let mut api = Api::new();
    let search = json!({"query":"> shell.front"});
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, search.clone());
    let row = rows["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "method:shell.front")
        .unwrap();
    assert!(row["enabled"].as_bool().unwrap());
    assert!(
        row["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "tab" && f["required"] == false)
    );
    let run = |args: Value| json!({"query":search["query"], "id":row["id"], "params":args});
    let invalid = api.call(&mut app, m::COMMAND_RUN, run(json!({"tab":"missing"})));
    assert_eq!(code_of(invalid), code::INVALID_PARAMS);
    let result = call(
        &mut api,
        &mut app,
        m::COMMAND_RUN,
        run(json!({"tab":"home"})),
    );
    assert_eq!(result["result"]["front"], "home");
    assert!(app.home_front());
}

#[test]
fn listed_navigation_is_bound_to_its_destination_and_kind() {
    let dir = Temp::new("command-panel");
    let mut app = app(&dir);
    let mut api = Api::new();
    let rows = call(
        &mut api,
        &mut app,
        m::COMMAND_LIST,
        json!({"query":">scene outliner"}),
    );
    let panel = rows["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "panel")
        .unwrap();
    let mut request =
        json!({"query":">scene outliner", "id":panel["id"], "params":{"panel":"log"}});
    assert_eq!(
        code_of(api.call(&mut app, m::COMMAND_RUN, request.clone())),
        code::INVALID_PARAMS
    );
    request.as_object_mut().unwrap().remove("params");
    let result = call(&mut api, &mut app, m::COMMAND_RUN, request.clone());
    assert_eq!(result["result"]["panel"], "outliner");
    assert_eq!(app.level_tab(), Some(crate::app::level_tab::LevelTab::Outliner));
    request["query"] = json!("#scene outliner");
    assert_eq!(
        code_of(api.call(&mut app, m::COMMAND_RUN, request)),
        code::INVALID_PARAMS
    );
}

/// `users_of` takes a tag, and says when nothing has been read to look in.
#[test]
fn what_uses_a_tag_needs_the_index() {
    let dir = Temp::new("command-users");
    let mut app = app(&dir);
    let mut api = Api::new();
    let mut ask = |of: &str| code_of(api.call(&mut app, m::COMMAND_LIST, json!({"query": "", "users_of": of})));
    assert_eq!(ask("no such thing"), code::INVALID_PARAMS);
    assert_eq!(ask("weap:objects\\test\\blaster"), code::NOT_YET);
}

/// `/` lists the switches with which way each stands, `?` the keys.
#[test]
fn settings_and_keys_are_listed_by_their_own_letter() {
    let dir = Temp::new("command-settings");
    let mut app = app(&dir);
    let mut api = Api::new();
    let list = |api: &mut Api, app: &mut App, q: &str| call(api, app, m::COMMAND_LIST, json!({"query": q}))["entries"].as_array().unwrap().clone();
    let on = |rows: &[Value]| rows.iter().find(|r| r["id"] == "menu:allow-growth").unwrap()["on"].clone();
    let rows = list(&mut api, &mut app, "/growing");
    assert!(rows.iter().all(|r| r["kind"] == "setting"));
    assert_eq!(on(&rows), app.session.allow_growth());
    call(&mut api, &mut app, m::COMMAND_RUN, json!({"query": "/growing", "id": "menu:allow-growth"}));
    let rows = list(&mut api, &mut app, "/growing");
    assert_eq!(on(&rows), app.session.allow_growth());
    let keys = list(&mut api, &mut app, "?undo");
    assert!(!keys.is_empty() && keys.iter().all(|r| r["kind"] == "help"));
}

#[test]
fn the_window_can_drop_old_searches_and_socket_order_is_the_same() {
    let dir = Temp::new("command-typing");
    let mut app = app(&dir);
    let mut api = Api::new();
    api.begin_command_bar();
    for query in ["h", "he", "hel", "hell"] {
        drop(api.list_commands(&mut app, &json!({"query":query})).unwrap());
    }
    let pending = api.list_commands(&mut app, &json!({"query":"hello"})).unwrap();
    // The following socket request completes after the pending request.
    let before = crate::app::commands::Content::read(&app, None);
    let miss = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query":"hello"}));
    assert!(before.current(&app), "listing does not invalidate its own index");
    assert_eq!(miss["entries"], json!([]));
    assert_eq!(pending.take().unwrap().unwrap(), miss);
    let guide = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query":"getting started"}));
    assert!(guide["entries"].as_array().unwrap().iter().any(|e| e["id"] == "guide:start"));
    call(&mut api, &mut app, m::COMMAND_RUN, json!({"query":"getting started", "id":"guide:start"}));
    assert_eq!(app.guide_page(), "start");
    let hidden = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query":"shell.front"}));
    assert!(hidden["entries"].as_array().unwrap().iter().all(|e| e["kind"] != "method" && e["kind"] != "help"));
}

/// With a tag open, an exact field label ranks before a path or value.
/// Nested list fields carry their
/// crumbs; a reference matches by the referenced tag's name; `=` keeps
/// values only. Running a field row shows and focuses that field in the
/// Tags tool and clears the panel's search.
#[test]
fn the_open_tags_fields_lead_the_bar_and_running_one_focuses_it() {
    use crate::app::tag_tests;
    let t = Temp::new("command-fields");
    let (mut app, ..) = tag_tests::app_described(&t.0);
    let mut api = Api::new();
    let weap = format!("{:#010x}", tag_tests::weap_id().0);
    let fields = |api: &mut Api, app: &mut App, q: &str| -> Vec<Value> {
        let rows = call(api, app, m::COMMAND_LIST, json!({"query": q, "limit": 50}));
        rows["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "field")
            .cloned()
            .collect()
    };
    let paths = |rows: &[Value]| -> Vec<String> {
        rows.iter().map(|r| r["field"]["path"].as_str().unwrap().to_owned()).collect()
    };
    // No tag selected: no field rows.
    if app.shown_tags().selected.is_none() {
        assert!(fields(&mut api, &mut app, "speed").is_empty());
    }
    call(&mut api, &mut app, m::TAG_VIEW, json!({"tag": weap, "search": "kit"}));

    // By label: the field row is the first entry, with its value and kind.
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query": "speed"}));
    let first = &rows["entries"][0];
    assert_eq!(first["kind"], "field");
    assert_eq!(first["label"], "Speed");
    assert_eq!(first["field"]["path"], "speed");
    assert_eq!(first["field"]["value"], "2.5");
    assert_eq!(first["field"]["type"], "Decimal number");
    assert_eq!(first["field"]["on"], "label");
    assert_eq!(first["field"]["tag"], "weap: objects\\test\\blaster");

    // By value, in a nested list: parts[0].value is 7.
    let seven = fields(&mut api, &mut app, "7");
    assert_eq!(paths(&seven), ["parts[0].value"]);
    assert_eq!(seven[0]["field"]["on"], "value");
    assert_eq!(seven[0]["field"]["crumbs"], json!(["Parts 0  kit"]));
    // A reference by the referenced tag's name.
    let kit = fields(&mut api, &mut app, "kit");
    assert_eq!(paths(&kit), ["parts[0].item"]);
    assert_eq!(kit[0]["field"]["on"], "value");
    // A choice: mode's value is Auto.
    let auto = fields(&mut api, &mut app, "auto");
    assert_eq!(paths(&auto), ["mode"]);
    assert_eq!(auto[0]["field"]["on"], "value");
    // "parts" names the list by its label, ahead of the fields inside it
    // that it names only by their path.
    let parts = fields(&mut api, &mut app, "parts");
    assert_eq!(parts[0]["field"]["path"], "parts");
    assert_eq!(parts[0]["field"]["on"], "label");
    assert!(parts[1..].iter().all(|r| r["field"]["on"] == "name"));
    assert_eq!(parts.len(), 5);
    // `=` scopes to values: "loud" is the flags' value; no value says
    // "speed"; only field rows answer.
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query": "=loud"}));
    assert_eq!(paths(rows["entries"].as_array().unwrap()), ["flags"]);
    assert!(fields(&mut api, &mut app, "=speed").is_empty());
    assert_eq!(paths(&fields(&mut api, &mut app, "=9")), ["parts[1].value"]);
    // `:` scopes to its fields, and lists them all with nothing typed; `in`
    // names the tag, whichever is open.
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query": ":", "limit": 50}));
    let every = paths(rows["entries"].as_array().unwrap());
    assert!(every.len() > 5 && every.contains(&"speed".to_owned()), "{every:?}");
    let within = json!({"query": "", "in": "weap:objects\\test\\blaster", "limit": 50});
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, within);
    assert_eq!(paths(rows["entries"].as_array().unwrap()), every);
    let missing = api.call(&mut app, m::COMMAND_LIST, json!({"query": "", "in": "weap:no\\such"}));
    assert_eq!(code_of(missing), code::INVALID_PARAMS);

    // Running a row goes there: tag.view's field, the search cleared.
    let id = seven[0]["id"].clone();
    call(&mut api, &mut app, m::COMMAND_RUN, json!({"query": "7", "id": id}));
    let location = app.nav_location();
    assert_eq!(location.tag(), Some(tag_tests::weap_id()));
    assert_eq!(location.path.as_deref(), Some("parts[0].value"));
    assert_eq!(app.tool, crate::ToolKind::Tags);
    assert!(app.tag_fields.search.is_empty());
}

/// `tag.find` reports what matched each hit and its value text, and
/// `ranked` puts the label matches first.
#[test]
fn tag_find_ranks_and_reports_what_matched() {
    use crate::app::tag_tests;
    let t = Temp::new("tag-find-ranked");
    let (mut app, ..) = tag_tests::app_described(&t.0);
    let mut api = Api::new();
    let weap = format!("{:#010x}", tag_tests::weap_id().0);
    let found = call(&mut api, &mut app, m::TAG_FIND, json!({"tag": weap, "query": "=auto"}));
    assert_eq!(found["hits"][0]["path"], "mode");
    assert_eq!(found["hits"][0]["on"], "value");
    assert_eq!(found["hits"][0]["value_text"], "Auto");
    // "item" is the list's value (`2 items`) and each element's Item by
    // label. Unranked, the walk's order: the list first; ranked, the
    // label hits first.
    let walk = call(&mut api, &mut app, m::TAG_FIND, json!({"tag": weap, "query": "item"}));
    let ranked =
        call(&mut api, &mut app, m::TAG_FIND, json!({"tag": weap, "query": "item", "ranked": true}));
    let on = |v: &Value| -> Vec<String> {
        v["hits"].as_array().unwrap().iter().map(|h| h["on"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(on(&walk), ["value", "label", "label"]);
    assert_eq!(on(&ranked), ["label", "label", "value"]);
    assert_eq!(ranked["hits"][2]["path"], "parts");
}
