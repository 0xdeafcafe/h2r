//! Developer-only edits to the component kit's own values.

use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::{App, ui::kit::look_values as live};

const VALUES: &str = "look.values";
const SET: &str = "look.set";
const RESET: &str = "look.reset";

const METHODS: &[MethodDef] = &[
    def(
        VALUES,
        "Read the native debug kit's token names, built and effective values, and override file problems",
        "{}",
        r#"{"file":"string","ready":"boolean","values":"[{name,kind,built,value,overridden,ends}]","problems":"[string]","last_write":"{id,ok,error}|null"}"#,
        "{}",
    ),
    def(
        SET,
        "Queue a live kit token change to the override file. The result of the write appears in look.values",
        r#"{"name":"string","value":"number|[r,g,b,a]"}"#,
        r#"{"queued":"integer"}"#,
        r#"{"name":"size.BUTTON","value":24}"#,
    ),
    def(
        RESET,
        "Queue removal of one live kit override, or delete the override file when no name is given",
        r#"{"name?":"string"}"#,
        r#"{"queued":"integer"}"#,
        r#"{"name":"theme.ACCENT"}"#,
    ),
];

pub(super) struct LookValues;

impl Provider for LookValues {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            VALUES => start(app).and_then(|()| values()),
            SET => p.str("name").and_then(|name| {
                let t = live::token(name).map_err(|why| err(code::INVALID_PARAMS, why))?;
                let value = serde_json::from_value(params["value"].clone())
                    .map_err(|why| err(code::INVALID_PARAMS, format!("{}: {why}", t.name)))?;
                let value = t.check(value).map_err(|why| err(code::INVALID_PARAMS, why))?;
                queue(app, live::Edit::Set(t.name, value))
            }),
            RESET => p.opt_str("name").and_then(|name| {
                let name = name.map(live::token).transpose()
                    .map_err(|why| err(code::INVALID_PARAMS, why))?.map(|t| t.name);
                queue(app, live::Edit::Reset(name))
            }),
            _ => return None,
        })
    }
}

fn start(app: &App) -> Result<(), agent_proto::RpcError> {
    // The window starts it with an event-loop wake. Headless Studio only
    // needs to drain replies when asked for them.
    live::start(&app.data_root(), || {}).map_err(|why| err(code::REFUSED, why.to_string()))
}

fn queue(app: &App, edit: live::Edit) -> Reply {
    start(app)?;
    live::send(edit)
        .map(|id| json!({"queued": id}))
        .map_err(|why| err(code::REFUSED, why))
}

fn values() -> Reply {
    live::poll();
    let (path, state) = live::snapshot().ok_or_else(|| err(code::REFUSED, "Live values worker is unavailable"))?;
    let values: Vec<_> = live::TOKENS.iter().map(|t| json!({
        "name": t.name,
        "kind": t.kind(),
        "built": t.built,
        "value": state.value(t),
        "overridden": state.values.contains_key(t.name),
        "ends": t.ends,
    })).collect();
    let last_write = state.last_write.as_ref().map(|(id, result)| json!({
        "id": id, "ok": result.is_ok(), "error": result.as_ref().err(),
    }));
    Ok(json!({
        "file": path.display().to_string(),
        "ready": state.ready,
        "values": values,
        "problems": state.problems,
        "last_write": last_write,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn written(api: &mut super::super::Api, app: &mut App, id: u64) -> Value {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let state = api.call(app, VALUES, json!({})).unwrap();
            let write = &state["last_write"];
            if write["id"].as_u64() == Some(id) {
                assert_eq!(write["ok"], true, "{write}");
                return state;
            }
            assert!(Instant::now() < deadline, "live values write {id} did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn button(state: &Value) -> &Value {
        state["values"].as_array().unwrap().iter().find(|t| t["name"] == "size.BUTTON").unwrap()
    }

    #[test]
    fn methods_validate_persist_and_reset_live_values() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(dir.path().into());
        let mut api = super::super::Api::new();

        let why = api.call(&mut app, SET, json!({"name":"size.BUTTON","value":2})).unwrap_err();
        assert_eq!(why.code, code::INVALID_PARAMS);
        let why = api.call(&mut app, RESET, json!({"name":"size.IMAGINARY"})).unwrap_err();
        assert_eq!(why.code, code::INVALID_PARAMS);

        let queued = api.call(&mut app, SET, json!({"name":"size.BUTTON","value":26})).unwrap();
        let state = written(&mut api, &mut app, queued["queued"].as_u64().unwrap());
        assert_eq!(button(&state)["value"], 26.0);
        assert_eq!(button(&state)["overridden"], true);
        let path = dir.path().join("studio/look-values.txt");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "size.BUTTON = 26.0\n");

        let queued = api.call(&mut app, RESET, json!({})).unwrap();
        let state = written(&mut api, &mut app, queued["queued"].as_u64().unwrap());
        assert_eq!(button(&state)["value"], button(&state)["built"]);
        assert_eq!(button(&state)["overridden"], false);
        assert!(!path.exists());
    }
}
