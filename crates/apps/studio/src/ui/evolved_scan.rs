//! Live, read-only inventory of a Campaign Evolved folder.
//!
//! The worker publishes an append-only event stream. Keep the cursor and
//! rows here so drawing a frame never copies the entire shared-pool index.
use std::cell::RefCell;
use std::collections::HashMap;

use dear_imgui_rs::{ListClipper, Ui};
use serde_json::Value;

use crate::app::App;
use crate::theme;

#[derive(Default)]
struct Rows {
    scan_id: Value,
    cursor: usize,
    containers: Vec<Value>,
    container_index: HashMap<String, usize>,
    files: Vec<(String, Value)>,
    assets: Vec<Value>,
    asset_index: HashMap<(String, String), usize>,
    open_error: Option<String>,
    errors: Vec<Value>,
}

thread_local! {
    static ROWS: RefCell<Rows> = RefCell::new(Rows::default());
}

fn string<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub(super) fn draw(ui: &Ui, app: &App) {
    let Some(scan) = app.evolved_scan() else {
        return;
    };
    ROWS.with(|rows| {
        let mut rows = rows.borrow_mut();
        let mut state = scan.snapshot(rows.cursor);
        if state["id"] != rows.scan_id {
            *rows = Rows {
                scan_id: state["id"].clone(),
                ..Rows::default()
            };
            state = scan.snapshot(0);
        }
        if let Some(events) = state["events"].as_array() {
            for event in events {
                match string(event, "kind") {
                    "container" => {
                        let path = string(event, "path").to_owned();
                        if let Some(&i) = rows.container_index.get(&path) {
                            rows.containers[i] = event.clone();
                        } else {
                            let i = rows.containers.len();
                            rows.containers.push(event.clone());
                            rows.container_index.insert(path, i);
                        }
                    }
                    "files" => {
                        let path = string(event, "path");
                        if let Some(files) = event["files"].as_array() {
                            rows.files
                                .extend(files.iter().map(|file| (path.to_owned(), file.clone())));
                        }
                    }
                    "asset" => {
                        let key = (string(event, "container").to_owned(), string(event, "name").to_owned());
                        if let Some(&i) = rows.asset_index.get(&key) {
                            if string(event, "status") == "opening" {
                                rows.assets[i]["status"] = Value::String("opening".into());
                            } else {
                                rows.assets[i] = event.clone();
                            }
                        } else {
                            let i = rows.assets.len();
                            rows.assets.push(event.clone());
                            rows.asset_index.insert(key, i);
                        }
                    }
                    "error" => rows.errors.push(event.clone()),
                    _ => {}
                }
            }
        }
        rows.cursor = state["cursor"].as_u64().unwrap_or(0) as usize;

        theme::section(ui, "Campaign Evolved folder");
        let phase = if state["has_more"].as_bool().unwrap_or(false)
            && state["done"].as_bool().unwrap_or(false)
        {
            "Showing results"
        } else if state["done"].as_bool().unwrap_or(false) {
            "Done"
        } else {
            "Loading"
        };
        ui.text(format!(
            "{phase} · containers indexed {} / {} · assets decoded {} / {}",
            state["containers_indexed"],
            state["containers_found"],
            state["assets_decoded"],
            state["assets_total"]
        ));
        if let Some(current) = state["current"].as_str().filter(|s| !s.is_empty()) {
            ui.text_disabled(current);
        }
        for error in &rows.errors {
            ui.text_colored(
                theme::WARN,
                format!("{}: {}", string(error, "path"), string(error, "error")),
            );
        }
        if theme::fold(
            ui,
            &format!("Containers ({})##evolved-containers", rows.containers.len()),
            true,
        ) {
            for container in &rows.containers {
                ui.text_wrapped(&format!(
                    "{} · {}",
                    string(container, "path"),
                    string(container, "status")
                ));
                if let Some(error) = container["error"].as_str() {
                    ui.text_colored(theme::WARN, error);
                }
            }
        }
        if let Some(error) = &rows.open_error { ui.text_colored(theme::WARN, error); }
        if theme::fold(
            ui,
            &format!("Assets ({})##evolved-assets", rows.assets.len()),
            true,
        ) {
            ui.text_disabled("Select an asset to open it");
            ui.child_window("##evolved-asset-rows")
                .size([0.0, 200.0])
                .build(ui, || {
                    for i in ListClipper::new(rows.assets.len()).begin(ui).iter() {
                        let asset = &rows.assets[i];
                        let detail = asset["error"]
                            .as_str()
                            .or_else(|| asset["deferred"].as_str())
                            .map(|s| format!(" · {s}"))
                            .unwrap_or_default();
                        let group = string(asset, "group");
                        let version = asset["version"]
                            .as_u64()
                            .map(|n| format!("v{n}"))
                            .unwrap_or_default();
                        let facts = asset["facts"]["blocks"]
                            .as_array()
                            .map(|blocks| {
                                blocks
                                    .iter()
                                    .map(|b| format!("{}: {}", string(b, "name"), b["count"]))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .filter(|s| !s.is_empty())
                            .map(|s| format!(" · {s}"))
                            .unwrap_or_default();
                        let label = format!(
                            "{} · {} · {group} {version} · {} B · {}{facts}{detail}##evolved-asset-{i}",
                            string(asset, "name"),
                            string(asset, "class"),
                            asset["size"], string(asset, "status")
                        );
                        if ui.selectable(label) {
                            let result = scan.open_asset(string(asset, "container"), string(asset, "name"));
                            rows.open_error = result.err();
                        }
                    }
                });
        }
        if theme::fold(
            ui,
            &format!("Files ({})##evolved-files", rows.files.len()),
            false,
        ) {
            ui.child_window("##evolved-file-rows")
                .size([0.0, 200.0])
                .build(ui, || {
                    for i in ListClipper::new(rows.files.len()).begin(ui).iter() {
                        let (container, file) = &rows.files[i];
                        ui.text(format!(
                            "{} · {} · {} B",
                            container,
                            string(file, "name"),
                            file["size"]
                        ));
                    }
                });
        }
    });
}
