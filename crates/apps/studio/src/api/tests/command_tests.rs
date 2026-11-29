//! The popup uses these two methods over the same registry as the socket.
use super::*;

#[test]
fn list_and_run_the_registered_method_with_typed_arguments() {
    let dir = Temp::new("command-method");
    let mut app = app(&dir);
    let mut api = Api::new();
    let search = json!({"query":"> shell.scope"});
    let rows = call(&mut api, &mut app, m::COMMAND_LIST, search.clone());
    let row = rows["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "method:shell.scope")
        .unwrap();
    assert!(row["enabled"].as_bool().unwrap());
    assert!(
        row["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "scope" && f["required"] == false)
    );
    let run = |args: Value| json!({"query":search["query"], "id":row["id"], "params":args});
    let invalid = api.call(&mut app, m::COMMAND_RUN, run(json!({"scope":"missing"})));
    assert_eq!(code_of(invalid), code::INVALID_PARAMS);
    let result = call(
        &mut api,
        &mut app,
        m::COMMAND_RUN,
        run(json!({"scope":"disc"})),
    );
    assert_eq!(result["result"]["scope"], "disc");
    assert_eq!(app.scope().id(), "disc");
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
