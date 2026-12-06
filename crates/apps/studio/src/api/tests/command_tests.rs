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
fn listed_navigation_is_bound_to_its_destination_and_mode() {
    let dir = Temp::new("command-panel");
    let mut app = app(&dir);
    let mut api = Api::new();
    let rows = call(
        &mut api,
        &mut app,
        m::COMMAND_LIST,
        json!({"query":":scene outliner"}),
    );
    let panel = rows["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "panel")
        .unwrap();
    let mut request =
        json!({"query":":scene outliner", "id":panel["id"], "params":{"panel":"log"}});
    assert_eq!(
        code_of(api.call(&mut app, m::COMMAND_RUN, request.clone())),
        code::INVALID_PARAMS
    );
    request.as_object_mut().unwrap().remove("params");
    let result = call(&mut api, &mut app, m::COMMAND_RUN, request.clone());
    assert_eq!(result["result"]["panel"], "outliner");
    assert_eq!(app.command_panel.as_deref(), Some("outliner"));
    request["query"] = json!(">scene outliner");
    assert_eq!(
        code_of(api.call(&mut app, m::COMMAND_RUN, request)),
        code::INVALID_PARAMS
    );
}

#[test]
fn chat_prefix_returns_the_chat_providers_status() {
    let dir = Temp::new("command-chat");
    let mut app = app(&dir);
    let mut api = Api::new();
    let q = "? where is the viewport";
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, json!({"query":q}));
    let rows = rows["entries"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let e = api
        .call(
            &mut app,
            m::COMMAND_RUN,
            json!({"query":q, "id":rows[0]["id"]}),
        )
        .unwrap_err();
    assert_eq!(e.code, code::NOT_YET);
    assert_eq!(e.data.unwrap()["method"], m::AI_ASK);

    struct Chat;
    impl Provider for Chat {
        fn methods(&self) -> Vec<MethodDef> {
            vec![def(
                m::AI_ASK,
                "Ask chat",
                r#"{"prompt":"string"}"#,
                "{}",
                "null",
            )]
        }

        fn call(&mut self, _: &mut App, method: &str, params: &Value) -> Option<Reply> {
            (method == m::AI_ASK).then(|| Ok(json!({"received": params["prompt"]})))
        }
    }
    api.register(Box::new(Chat));
    let result = call(
        &mut api,
        &mut app,
        m::COMMAND_RUN,
        json!({"query":q, "id":rows[0]["id"]}),
    );
    assert_eq!(result["result"]["received"], "where is the viewport");
}

/// With a tag open, `command.list` puts its fields first, best match
/// first: a label before a path or value; nested list fields carry their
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
