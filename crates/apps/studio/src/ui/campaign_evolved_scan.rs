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
use super::controls::drawer;

#[derive(Default)]
struct Rows {
    scan_id: Value,
    cursor: usize,
    containers: Vec<Value>,
    container_index: HashMap<String, usize>,
    files: Vec<(String, Value)>,
    assets: Vec<Value>,
    asset_index: HashMap<(String, String), usize>,
    selected: Option<usize>,
    open_error: Option<String>,
    errors: Vec<Value>,
}

thread_local! {
    static ROWS: RefCell<Rows> = RefCell::new(Rows::default());
}

fn string<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub(super) fn draw(ui: &Ui, app: &App, query: &str, only_problems: bool) {
    draw_body(ui, app, query, only_problems, false);
}

/// A selection belongs to one scan only; replacing the source clears it.
pub(super) fn picked(app: &App) -> bool {
    let Some(scan) = app.campaign_evolved_scan() else { return false };
    let id = scan.id();
    ROWS.with(|rows| { let rows = rows.borrow(); rows.scan_id.as_u64() == Some(id) && rows.selected.is_some() })
}

pub(super) fn detail(ui: &Ui, app: &mut App) {
    use crate::app::frame::Drawer;
    let name = ROWS.with(|rows| {
        let rows = rows.borrow();
        rows.selected.and_then(|i| rows.assets.get(i)).map(|a| string(a, "name").to_owned()).unwrap_or_default()
    });
    let mark = drawer::mark(app, Drawer::Imports);
    let mut head = drawer::head(ui, "Imports", Some(&mark));
    let back = "‹ Assets";
    let width = theme::action_width(ui, &format!("{back}###campaign-evolved-back"), theme::ButtonKind::Ghost);
    if head.item(width, |ui| super::controls::ghost(ui, back, "campaign-evolved-back")) {
        ROWS.with(|rows| rows.borrow_mut().selected = None);
        head.end();
        return;
    }
    head.summary(&[(name, theme::TEXT), ("Read only".into(), theme::FAINT)]);
    head.end();
    let height = ui.content_region_avail()[1].max(4.0 * theme::row_h());
    theme::fixed_pane(ui, "##campaign-evolved-asset-detail", [0.0, height], || draw_body(ui, app, "", false, true));
}

fn draw_body(ui: &Ui, app: &App, query: &str, only_problems: bool, detail: bool) {
    let Some(scan) = app.campaign_evolved_scan() else {
        drawer::empty(ui, crate::theme::icon::PACKAGE, "No Campaign Evolved folder open", "Open a folder of paks to inspect its contents.", None);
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

        if detail {
            if let Some(error) = &rows.open_error { ui.text_colored(theme::WARN, error); }
            if let Some(asset) = rows.selected.and_then(|i| rows.assets.get(i)) {
                drawer::section(ui, "Asset", None);
                for (title, key) in [("Container", "container"), ("Class", "class"), ("Group", "group"), ("Version", "version"), ("Size", "size"), ("Status", "status"), ("Facts", "facts"), ("Deferred", "deferred"), ("Error", "error")] {
                    let value = &asset[key];
                    if !value.is_null() {
                        let value = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
                        ui.text_wrapped(&format!("{title}: {value}"));
                    }
                }
            }
            return;
        }
        drawer::section(ui, "Campaign Evolved folder", Some(rows.containers.len()));
        let phase = if state["has_more"].as_bool().unwrap_or(false)
            && state["done"].as_bool().unwrap_or(false)
        {
            "Showing results"
        } else if state["done"].as_bool().unwrap_or(false) {
            "Done"
        } else {
            "Loading"
        };
        let progress = format!(
            "{phase} · containers indexed {} / {} · assets decoded {} / {}",
            state["containers_indexed"],
            state["containers_found"],
            state["assets_decoded"],
            state["assets_total"]
        );
        drawer::Row::new("campaign-evolved-progress", &progress).draw(ui);
        if let Some(current) = state["current"].as_str().filter(|s| !s.is_empty()) {
            ui.text_disabled(current);
        }
        for error in &rows.errors {
            ui.text_colored(
                theme::WARN,
                format!("{}: {}", string(error, "path"), string(error, "error")),
            );
        }
        if let Some(error) = &rows.open_error { ui.text_colored(theme::WARN, error); }
        let query = query.to_lowercase();
        if theme::fold(
            ui,
            &format!("Containers ({})##campaign-evolved-containers", rows.containers.len()),
            true,
        ) {
            for container in &rows.containers {
                let path = string(container, "path");
                let status = string(container, "status");
                if (!query.is_empty() && !path.to_lowercase().contains(&query)) || (only_problems && container["error"].is_null()) { continue; }
                drawer::Row::new(path, path).meta(status, theme::FAINT).draw(ui);
                if let Some(error) = container["error"].as_str() {
                    ui.text_colored(theme::WARN, error);
                }
            }
        }
        if theme::fold(
            ui,
            &format!("Assets ({})##campaign-evolved-assets", rows.assets.len()),
            true,
        ) {
            ui.text_disabled("Select an asset to open it");
            let visible: Vec<usize> = rows.assets.iter().enumerate().filter(|(_, asset)| {
                (!only_problems || !asset["error"].is_null() || !asset["deferred"].is_null())
                    && (query.is_empty() || string(asset, "name").to_lowercase().contains(&query) || string(asset, "class").to_lowercase().contains(&query))
            }).map(|(i, _)| i).collect();
            ui.child_window("##campaign-evolved-asset-rows")
                .size([0.0, 200.0])
                .build(ui, || {
                    for row in ListClipper::new(visible.len()).begin(ui).iter() {
                        let i = visible[row];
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
                            "{} · {} · {group} {version} · {} B · {}{facts}{detail}",
                            string(asset, "name"),
                            string(asset, "class"),
                            asset["size"], string(asset, "status")
                        );
                        if drawer::Row::new(&format!("campaign-evolved-asset-{i}"), &label).draw(ui).clicked {
                            let result = scan.open_asset(string(asset, "container"), string(asset, "name"));
                            rows.open_error = result.err();
                            rows.selected = Some(i);
                        }
                    }
                });
        }
        if !only_problems && theme::fold(
            ui,
            &format!("Files ({})##campaign-evolved-files", rows.files.len()),
            false,
        ) {
            let visible: Vec<usize> = rows.files.iter().enumerate().filter(|(_, (container, file))| query.is_empty() || container.to_lowercase().contains(&query) || string(file, "name").to_lowercase().contains(&query)).map(|(i, _)| i).collect();
            ui.child_window("##campaign-evolved-file-rows")
                .size([0.0, 200.0])
                .build(ui, || {
                    for row in ListClipper::new(visible.len()).begin(ui).iter() {
                        let i = visible[row];
                        let (container, file) = &rows.files[i];
                        let title = string(file, "name");
                        let size = format!("{} B", file["size"]);
                        drawer::Row::new(&format!("campaign-evolved-file-{i}"), title)
                            .meta(&size, theme::FAINT).tip(&format!("{container}: {title}"))
                            .draw(ui);
                    }
                });
        }
    });
}
