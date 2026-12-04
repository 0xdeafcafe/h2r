//! `ui.reload` (docs/apps/studio/benches.md, B2): screen docs the editor
//! changed, shown in place of the baked ones without a restart.
//!
//! The params carry each screen's YAML text, as `screens/<name>.yaml` holds
//! it. All are parsed and checked against the design first
//! ([`ScreenDoc::parse`]); none is installed unless every one is good, so a
//! reload is one change or none. A screen already open keeps what it drew:
//! the next open reads the new doc (`ui_kit::data::screen`).
use std::collections::BTreeMap;

use agent::Access;
use agent_proto::{RpcError, code, method};
use serde_json::{Value, json};

use crate::ui_kit::data::{self, ScreenDoc};

/// Reads `{screens: {<name>: "<yaml>"}}`.
fn screens_of(params: &Value) -> Result<BTreeMap<String, String>, RpcError> {
    let invalid = |why: String| RpcError::new(code::INVALID_PARAMS, why);
    let Some(obj) = params.as_object() else {
        return Err(invalid("ui.reload wants {screens: {<name>: \"<yaml>\"}}".into()));
    };
    if let Some(k) = obj.keys().find(|k| k.as_str() != "screens") {
        return Err(invalid(format!("ui.reload takes screens only, not {k:?}")));
    }
    let screens = obj
        .get("screens")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| invalid("screens: wants an object of at least one screen name to YAML".into()))?;
    let mut out = BTreeMap::new();
    for (name, text) in screens {
        let text = text
            .as_str()
            .ok_or_else(|| invalid(format!("screens.{name}: wants the YAML text")))?;
        out.insert(name.clone(), text.to_owned());
    }
    Ok(out)
}

/// Parses every screen, then installs them all; the names reloaded.
pub fn reload(params: &Value) -> Result<Vec<String>, RpcError> {
    let texts = screens_of(params)?;
    let mut docs = Vec::new();
    for (name, text) in &texts {
        let doc = ScreenDoc::parse(name, text, data::design())
            .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{e}")))?;
        docs.push(doc);
    }
    for doc in docs {
        data::reload(doc).map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("{e}")))?;
    }
    Ok(texts.into_keys().collect())
}

/// Registers `ui.reload` on `agent`.
pub fn install(agent: &agent::Agent) {
    agent.add_method(method::UI_RELOAD, Access::Act, |params| {
        reload(&params).map(|names| json!({"reloaded": names}))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "screen: test.ui_reload\nkind: list\nlayout: controls\nwidgets:\n  title:\n    component: title\n    text: \"Reloaded\"\n";

    /// A reload shows the new text for the screen; a bad one in the same
    /// call installs nothing; the params are checked by name.
    #[test]
    fn a_reload_is_every_screen_or_none() {
        data::forget_reloads();
        let bad = GOOD.replace("test.ui_reload", "test.ui_reload_bad").replace("component: title", "component: nope");
        let e = reload(&json!({"screens": {"test.ui_reload": GOOD, "test.ui_reload_bad": bad}}))
            .unwrap_err();
        assert_eq!(e.code, code::INVALID_PARAMS);
        assert!(data::screen("test.ui_reload").is_none(), "none installed");

        let names = reload(&json!({"screens": {"test.ui_reload": GOOD}})).unwrap();
        assert_eq!(names, ["test.ui_reload"]);
        let doc = data::screen("test.ui_reload").unwrap();
        assert_eq!(doc.widget("title").unwrap().text.as_deref(), Some("Reloaded"));
        data::forget_reloads();

        for p in [json!(null), json!({}), json!({"screens": {}}), json!({"screens": {"a": 3}}), json!({"x": 1})] {
            assert_eq!(reload(&p).unwrap_err().code, code::INVALID_PARAMS, "{p}");
        }
    }
}
