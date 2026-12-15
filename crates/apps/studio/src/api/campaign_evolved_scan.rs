//! Live Campaign Evolved folder inventory (docs/apps/studio/agent-api/agent-api.md).

use std::path::PathBuf;

use serde_json::Value;
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

const OPEN: MethodDef = def(
    "campaign-evolved.scan.open",
    "Open one Campaign Evolved container or a folder for a live, read-only inventory. Indexing and tag decoding happen on a worker; poll campaign-evolved.scan.state for updates. Opening another source cancels this scan.",
    r#"{"path":"string (.utoc, .pak or folder)","definitions?":"string (directory of tag definition JSON)","discard?":"boolean"}"#,
    r#"{"id":"integer","cursor":"integer","done":"boolean","has_more":"boolean","opens_pending":"integer","assets_processed":"integer","containers_found":"integer","containers_indexed":"integer","assets_total":"integer","assets_decoded":"integer","assets_deferred":"integer","errors":"integer","source":"string","current":"string|null","events":"[object]"}"#,
    r#"{"path":"$PAKS","definitions":"$DEFINITIONS"}"#,
);
const STATE: MethodDef = def(
    "campaign-evolved.scan.state",
    "Read a live folder inventory. Pass the cursor from the preceding response to receive only subsequent events; cursor 0 starts from the first page. Keep polling while has_more is true. The counters and current work are a fresh snapshot.",
    r#"{"cursor?":"integer (default 0)"}"#,
    r#"{"id":"integer","cursor":"integer","done":"boolean","has_more":"boolean","opens_pending":"integer","assets_processed":"integer","containers_found":"integer","containers_indexed":"integer","assets_total":"integer","assets_decoded":"integer","assets_deferred":"integer","errors":"integer","source":"string","current":"string|null","events":"[object]"}"#,
    r#"{"cursor":0}"#,
);

const ASSET_OPEN: MethodDef = def(
    "campaign-evolved.scan.asset.open",
    "Schedule a deferred indexed tag asset for decoding on a worker. Poll campaign-evolved.scan.state for its opening and opened or error events. Opening another source cancels the work.",
    r#"{"container":"string (container path from scan events)","name":"string (asset name from scan events)"}"#,
    r#"{"id":"integer","container":"string","name":"string","status":"scheduled"}"#,
    r#"{"container":"$PAKS/pakchunk0-Windows.utoc","name":"Tags/example-scen"}"#,
);
const SELECT: MethodDef = def(
    "campaign-evolved.scan.asset.select",
    "Select an indexed asset in the main read-only inspector without decoding it. The source browser stays open.",
    r#"{"container":"string","name":"string"}"#,
    r#"{"asset":"object"}"#,
    r#"{"container":"$PAKS/pakchunk510-Windows.utoc","name":"Tags/example-scenario"}"#,
);
const INSPECT: MethodDef = def(
    "campaign-evolved.scan.asset.state",
    "Read the selected asset's metadata and bounded root fields after asset.open completes.",
    "{}",
    r#"{"asset":"object|null"}"#,
    "{}",
);
const FILE_SELECT: MethodDef = def(
    "campaign-evolved.scan.file.select",
    "Select an indexed package file in the main read-only inspector. Shows metadata without executing or decoding Unreal packages.",
    r#"{"container":"string","name":"string"}"#,
    r#"{"asset":"object"}"#,
    r#"{"container":"$PAKS/pakchunk1-Windows.pak","name":"WwiseAudio/example.wem"}"#,
);
const VIEW: MethodDef = def(
    "campaign-evolved.scan.view",
    "Read or change the source browser's container, file kind, type and state filters. Empty container/type strings mean all. Search and errors-only use imports.view.",
    r#"{"container?":"string","kind?":"tags|files","type?":"string","state?":"all|ready|on_demand|error"}"#,
    r#"{"container":"string","kind":"tags|files","type":"string","state":"string"}"#,
    r#"{"state":"on_demand"}"#,
);
const DEFINITIONS: MethodDef = def(
    "campaign-evolved.definitions",
    "Read the definitions folder, or validate and remember a folder containing scnr and sbsp schemas. Applies when the next source or import opens; does not start an import.",
    r#"{"path?":"string (schema JSON folder)"}"#,
    r#"{"path":"string|null","saved":"boolean"}"#,
    "{}",
);

pub struct EvolvedScanApi;
impl Provider for EvolvedScanApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![OPEN, STATE, ASSET_OPEN, SELECT, INSPECT, FILE_SELECT, VIEW, DEFINITIONS]
    }
    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            "campaign-evolved.scan.open" => Some(open(app, &p)),
            "campaign-evolved.open" => Some(open(app, &p)),
            "campaign-evolved.definitions" => Some((|| {
                if let Some(path) = p.opt_str("path")? {
                    app.campaign_evolved_remember_definitions(std::path::Path::new(path))
                        .map_err(|why| err(code::INVALID_PARAMS, why))?;
                    Ok(serde_json::json!({"path":path,"saved":true}))
                } else {
                    Ok(serde_json::json!({"path":app.campaign_evolved_definitions(),"saved":false}))
                }
            })()),
            "campaign-evolved.scan.state" => Some(state(app, &p)),
            "campaign-evolved.scan.asset.open" => Some(open_asset(app, &p)),
            "campaign-evolved.scan.asset.select" => Some(select(app, &p)),
            "campaign-evolved.scan.file.select" => Some((|| {
                let scan = app.campaign_evolved_scan().ok_or_else(|| err(code::NO_DOCUMENT, "no container browser is open"))?;
                let asset = scan.select_file(p.str("container")?, p.str("name")?).map_err(|why| err(code::REFUSED, why))?;
                app.campaign_evolved_inspect_selection();
                Ok(serde_json::json!({"asset":asset}))
            })()),
            "campaign-evolved.scan.asset.state" => Some(Ok(serde_json::json!({"asset":app.campaign_evolved_scan().and_then(|s| s.inspection())}))),
            "campaign-evolved.scan.view" => Some((|| {
                let scan = app.campaign_evolved_scan().ok_or_else(|| err(code::NO_DOCUMENT, "no container browser is open"))?;
                let mut view = scan.view();
                for key in ["container", "kind", "type", "state"] {
                    if let Some(value) = p.opt_str(key)? { view[key] = serde_json::json!(value); }
                }
                scan.set_view(view.clone()).map_err(|why| err(code::INVALID_PARAMS, why))?;
                Ok(view)
            })()),
            _ => None,
        }
    }
}

fn open(app: &mut App, p: &P) -> Reply {
    let mut path = PathBuf::from(p.str("path")?);
    if path.is_dir() && let Some(map) = p.opt_str("map")? {
        path = crate::app::campaign_evolved_scan::resolve_container(&path, map)
            .ok_or_else(|| err(code::INVALID_PARAMS, "container is not in this folder"))?;
    }
    let definitions = p.opt_str("definitions")?.map(PathBuf::from);
    let discard = p.bool("discard")?;
    if !path.is_dir() && !(path.is_file() && path.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("pak") || s.eq_ignore_ascii_case("utoc"))) {
        return Err(err(
            code::INVALID_PARAMS,
            format!("{} is not a container or folder", path.display()),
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

fn select(app: &mut App, p: &P) -> Reply {
    let scan = app.campaign_evolved_scan().ok_or_else(|| err(code::NO_DOCUMENT, "no container browser is open"))?;
    let asset = scan.select_asset(p.str("container")?, p.str("name")?).map_err(|why| err(code::REFUSED, why))?;
    app.campaign_evolved_inspect_selection();
    Ok(serde_json::json!({"asset":asset}))
}

fn state(app: &App, p: &P) -> Reply {
    let cursor = p.opt_usize("cursor")?.unwrap_or(0);
    let scan = app
        .campaign_evolved_scan
        .as_ref()
        .ok_or_else(|| err(code::NO_DOCUMENT, "no Campaign Evolved folder scan is open"))?;
    Ok(scan.snapshot(cursor))
}

fn open_asset(app: &mut App, p: &P) -> Reply {
    let container = p.str("container")?;
    let name = p.str("name")?;
    let scan = app
        .campaign_evolved_scan
        .as_ref()
        .ok_or_else(|| err(code::NO_DOCUMENT, "no Campaign Evolved folder scan is open"))?;
    scan.open_asset(container, name)
        .map_err(|why| err(code::REFUSED, why))?;
    let id = scan.id();
    app.campaign_evolved_inspect_selection();
    Ok(
        serde_json::json!({"id": id, "container": container, "name": name, "status": "scheduled"}),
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
    fn single_pak_uses_background_scan_and_replacement_cancels_it() {
        let dir = tempfile::tempdir().unwrap();
        let pak = dir.path().join("one.pak");
        std::fs::write(&pak, b"bad").unwrap();
        let mut app = App::new();
        let mut api = super::super::Api::new();
        let first = api.call(&mut app, "campaign-evolved.open", json!({"path":pak})).unwrap();
        assert!(first["id"].is_number());
        let old = app.campaign_evolved_scan().unwrap().clone();
        assert!(old.select_asset("missing", "tag").is_err());
        let second = api.call(&mut app, "campaign-evolved.scan.open", json!({"path":dir.path()})).unwrap();
        assert_ne!(first["id"], second["id"]);
        assert!(old.open_asset("missing", "tag").unwrap_err().contains("cancelled"));
        assert!(api.call(&mut app, "campaign-evolved.scan.asset.state", json!({})).unwrap()["asset"].is_null());
    }

    #[test]
    fn remembered_definitions_are_shared_by_source_browser_and_imports() {
        let data = tempfile::tempdir().unwrap();
        let definitions = data.path().join("definitions");
        let source = data.path().join("source");
        std::fs::create_dir(&definitions).unwrap();
        for (name, group) in [("scenario","scnr"),("scenario_structure_bsp","sbsp")] {
            std::fs::write(definitions.join(format!("{name}.json")), json!({
                "name":name,"tag":group,"version":1,"block":"root",
                "blocks":{"root":{"max_count":1,"struct":"record"}},
                "structs":{"record":{"size":0,"fields":[]}}
            }).to_string()).unwrap();
        }
        std::fs::create_dir(&source).unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        app.campaign_evolved_remember_definitions(&definitions).unwrap();
        let saved: PathBuf = serde_json::from_slice(&std::fs::read(data.path().join("studio/campaign-evolved-definitions.json")).unwrap()).unwrap();
        assert_eq!(saved, definitions);
        let effective = app.campaign_evolved_definitions().unwrap();
        // The explicit UI action must also accept legacy-only/empty folders.
        app.dispatch(crate::app::Action::SelectEvolvedMap { path: source, map: String::new() });
        assert_eq!(app.campaign_evolved_scan().unwrap().definitions(), Some(effective.as_path()));
    }

    #[test]
    fn paks_cannot_be_saved_as_definitions() {
        let data = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        let mut api = super::super::Api::new();
        let error = api.call(&mut app, "campaign-evolved.definitions", json!({"path":data.path()})).unwrap_err();
        assert_eq!(error.code, code::INVALID_PARAMS);
        assert!(error.message.contains("schema JSON"));
        assert!(!data.path().join("studio/campaign-evolved-definitions.json").exists());
        let container = data.path().join("one.utoc");
        std::fs::write(&container, b"bad").unwrap();
        let error = api.call(&mut app, "campaign-evolved.import", json!({
            "container":container,"stem":"e10","definitions":data.path()
        })).unwrap_err();
        assert!(error.message.starts_with("invalid tag definitions:"));
        assert!(!data.path().join("studio/campaign-evolved-definitions.json").exists());
    }

    #[test]
    fn browser_filters_validate_before_replacing_the_view() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        let mut api = super::super::Api::new();
        api.call(&mut app, "campaign-evolved.scan.open", json!({"path":dir.path()})).unwrap();
        let wanted = json!({"kind":"files","state":"error","type":"uasset"});
        let view = api.call(&mut app, "campaign-evolved.scan.view", wanted).unwrap();
        assert_eq!(view["kind"], "files");
        assert_eq!(api.call(&mut app, "campaign-evolved.scan.view", json!({"state":"unknown"})).unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(api.call(&mut app, "campaign-evolved.scan.view", json!({})).unwrap(), view);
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
