//! Live Campaign Evolved folder inventory (docs/apps/studio/agent-api/agent-api.md).

use std::path::PathBuf;

use serde_json::Value;
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

const OPEN: MethodDef = def(
    "campaign-evolved.scan.open",
    "Open a folder of Campaign Evolved containers for a live, read-only inventory. Indexing and tag decoding happen on a worker; poll campaign-evolved.scan.state for updates. Opening another source cancels this scan.",
    r#"{"path":"string (folder)","definitions?":"string (directory of tag definition JSON)","discard?":"boolean"}"#,
    r#"{"id":"integer","cursor":"integer","done":"boolean","has_more":"boolean","opens_pending":"integer","assets_processed":"integer","containers_found":"integer","containers_indexed":"integer","assets_total":"integer","assets_decoded":"integer","current":"string|null","events":"[object]"}"#,
    r#"{"path":"$PAKS","definitions":"$DEFINITIONS"}"#,
);
const STATE: MethodDef = def(
    "campaign-evolved.scan.state",
    "Read a live folder inventory. Pass the cursor from the preceding response to receive only subsequent events; cursor 0 starts from the first page. Keep polling while has_more is true. The counters and current work are a fresh snapshot.",
    r#"{"cursor?":"integer (default 0)"}"#,
    r#"{"id":"integer","cursor":"integer","done":"boolean","has_more":"boolean","opens_pending":"integer","assets_processed":"integer","containers_found":"integer","containers_indexed":"integer","assets_total":"integer","assets_decoded":"integer","current":"string|null","events":"[object]"}"#,
    r#"{"cursor":0}"#,
);

const ASSET_OPEN: MethodDef = def(
    "campaign-evolved.scan.asset.open",
    "Schedule a deferred indexed tag asset for decoding on a worker. Poll campaign-evolved.scan.state for its opening and opened or error events. Opening another source cancels the work.",
    r#"{"container":"string (container path from scan events)","name":"string (asset name from scan events)"}"#,
    r#"{"id":"integer","container":"string","name":"string","status":"scheduled"}"#,
    r#"{"container":"$PAKS/pakchunk0-Windows.utoc","name":"Tags/example-scen"}"#,
);

pub struct EvolvedScanApi;
impl Provider for EvolvedScanApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![OPEN, STATE, ASSET_OPEN]
    }
    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            "campaign-evolved.scan.open" => Some(open(app, &p)),
            "campaign-evolved.scan.state" => Some(state(app, &p)),
            "campaign-evolved.scan.asset.open" => Some(open_asset(app, &p)),
            _ => None,
        }
    }
}

fn open(app: &mut App, p: &P) -> Reply {
    let path = PathBuf::from(p.str("path")?);
    let definitions = p.opt_str("definitions")?.map(PathBuf::from);
    let discard = p.bool("discard")?;
    if !path.is_dir() {
        return Err(err(
            code::INVALID_PARAMS,
            format!("{} is not a folder", path.display()),
        ));
    }
    if let Some(defs) = &definitions {
        if !defs.is_dir() {
            return Err(err(
                code::INVALID_PARAMS,
                format!("{} is not a definitions folder", defs.display()),
            ));
        }
    }
    app.campaign_evolved_scan_request = Some(definitions);
    let result = app.perform(crate::app::Action::OpenSource(path), discard);
    app.campaign_evolved_scan_request = None;
    result.map_err(|why| err(code::REFUSED, why.to_string()))?;
    let scan = app.campaign_evolved_scan.as_ref().ok_or_else(|| {
        err(code::FAILED, "source opened without starting a Campaign Evolved scan")
    })?;
    Ok(scan.snapshot(0))
}

fn state(app: &App, p: &P) -> Reply {
    let cursor = p.opt_usize("cursor")?.unwrap_or(0);
    let scan = app
        .campaign_evolved_scan
        .as_ref()
        .ok_or_else(|| err(code::NO_DOCUMENT, "no Campaign Evolved folder scan is open"))?;
    Ok(scan.snapshot(cursor))
}

fn open_asset(app: &App, p: &P) -> Reply {
    let container = p.str("container")?;
    let name = p.str("name")?;
    let scan = app
        .campaign_evolved_scan
        .as_ref()
        .ok_or_else(|| err(code::NO_DOCUMENT, "no Campaign Evolved folder scan is open"))?;
    scan.open_asset(container, name)
        .map_err(|why| err(code::REFUSED, why))?;
    Ok(
        serde_json::json!({"id": scan.id(), "container": container, "name": name, "status": "scheduled"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_before_start_and_reports_no_scan() {
        let mut app = App::new();
        let mut api = super::super::Api::new();
        assert_eq!(
            api.call(&mut app, "campaign-evolved.scan.state", json!({}))
                .unwrap_err()
                .code,
            code::NO_DOCUMENT
        );
        assert_eq!(
            api.call(
                &mut app,
                "campaign-evolved.scan.open",
                json!({"path":"/path/that/does/not/exist"})
            )
            .unwrap_err()
            .code,
            code::INVALID_PARAMS
        );
        assert_eq!(
            api.call(
                &mut app,
                "campaign-evolved.scan.asset.open",
                json!({"container":"missing.utoc","name":"Tags/missing-scen"})
            )
            .unwrap_err()
            .code,
            code::NO_DOCUMENT
        );
        assert!(app.campaign_evolved_scan.is_none());
    }

    #[test]
    fn invalid_replacement_keeps_existing_scan() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        let mut api = super::super::Api::new();
        let first = api.call(&mut app, "campaign-evolved.scan.open", json!({"path":dir.path()})).unwrap();
        assert_eq!(api.call(&mut app, "campaign-evolved.scan.open", json!({"path":dir.path().join("missing")})).unwrap_err().code, code::INVALID_PARAMS);
        let state = api.call(&mut app, "campaign-evolved.scan.state", json!({})).unwrap();
        assert_eq!(first["id"], state["id"]);
        assert!(app.campaign_evolved_scan_request.is_none());
    }

    #[test]
    fn open_and_poll_return_cursor_and_container_errors() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bad.pak"), b"bad").unwrap();
        let mut app = App::new();
        let mut api = super::super::Api::new();
        let opened = api
            .call(&mut app, "campaign-evolved.scan.open", json!({"path":dir.path()}))
            .unwrap();
        assert!(opened["id"].is_number());
        assert_eq!(
            h1_store::key::Game::all().get(app.imports.tab),
            Some(&::campaign_evolved_import::game())
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let finished = loop {
            let result = api
                .call(&mut app, "campaign-evolved.scan.state", json!({"cursor":0}))
                .unwrap();
            if result["done"] == true {
                break result;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert_eq!(finished["containers_found"], 1);
        assert_eq!(
            api.call(
                &mut app,
                "campaign-evolved.scan.asset.open",
                json!({
                    "container": dir.path().join("bad.pak"), "name": "Tags/missing-scen"
                })
            )
            .unwrap_err()
            .code,
            code::REFUSED
        );

        assert!(
            finished["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["status"] == "error")
        );
        let empty = api
            .call(
                &mut app,
                "campaign-evolved.scan.state",
                json!({"cursor":finished["cursor"]}),
            )
            .unwrap();
        assert!(empty["events"].as_array().unwrap().is_empty());
    }
}
