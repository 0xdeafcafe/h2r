//! The shared, progressive browser for one Campaign Evolved container or a folder.
use crate::ui::kit::words;
use std::{cell::RefCell, collections::HashMap, path::Path};
use dear_imgui_rs::{ListClipper, TableColumnWidth, Ui};
use serde_json::Value;
use crate::{app::{App, campaign_evolved_scan::Scan}, theme};
use crate::ui::kit::{feedback, field::Combo, row::Table, tips::Tip};

#[derive(Default)]
struct Rows {
    scan_id: u64,
    cursor: usize,
    containers: Vec<Value>,
    container_index: HashMap<String, usize>,
    assets: Vec<Value>,
    asset_index: HashMap<(String, String), usize>,
    files: Vec<Value>,
    classes: [std::collections::BTreeSet<String>; 2],
    container: Option<String>,
    kind: usize,
    status: usize,
    class: String,
    revision: usize,
    cached: Option<(usize, String, Option<String>, usize, usize, String, bool)>,
    visible: Vec<usize>,
    error: Option<String>,
}
thread_local! { static ROWS: RefCell<Rows> = RefCell::new(Rows::default()); }
fn text<'a>(v: &'a Value, key: &str) -> &'a str { v[key].as_str().unwrap_or("") }
fn short(name: &str) -> &str { name.rsplit('/').next().unwrap_or(name) }
fn status(v: &Value) -> &str {
    if v["error"].is_string() { "Error" }
    else if v["status"] == "opening" { "Loading" }
    else if v["deferred"].is_string() { "On demand" }
    else if v["status"] == "indexed" { "Indexed" }
    else { "Ready" }
}
fn container_label(path: &str) -> String {
    let file = Path::new(path);
    let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or(path);
    let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
    let format = if ext.eq_ignore_ascii_case("utoc") { "IoStore" } else { "Pak" };
    if name.eq_ignore_ascii_case("pakchunk510-Windows") { format!("E10 · {format}") }
    else if name.eq_ignore_ascii_case("pakchunk0-Windows") { format!("Shared data · {format}") }
    else { format!("{}.{}", name.strip_suffix("-Windows").unwrap_or(name), ext) }
}
impl Rows {
    fn poll(&mut self, scan: &Scan) -> Value {
        if self.scan_id != scan.id() {
            let legacy = scan.source().extension().is_some_and(|s| s.eq_ignore_ascii_case("pak"));
            *self = Self { scan_id: scan.id(), kind: usize::from(legacy), ..Self::default() };
        }
        let state = scan.snapshot(self.cursor);
        if let Some(events) = state["events"].as_array() {
            for event in events {
                match text(event, "kind") {
                    "container" => {
                        let key = text(event, "path").to_owned();
                        if let Some(&i) = self.container_index.get(&key) {
                            // Status-only updates retain the indexed metadata.
                            if let Some(fields) = event.as_object() { self.containers[i].as_object_mut().unwrap().extend(fields.clone()); }
                        } else { self.container_index.insert(key, self.containers.len()); self.containers.push(event.clone()); }
                    }
                    "files" => if let Some(files) = event["files"].as_array() {
                        for file in files {
                            let mut file = file.clone(); file["container"] = event["path"].clone();
                            file["class"] = Value::String(Path::new(text(&file, "name")).extension().and_then(|e| e.to_str()).unwrap_or("file").into());
                            self.classes[1].insert(text(&file, "class").to_owned());
                            file["status"] = Value::String("indexed".into()); self.files.push(file);
                        }
                    },
                    "asset" => {
                        if !text(event, "class").is_empty() {
                            self.classes[0].insert(text(event, "class").to_owned());
                        }
                        let key = (text(event, "container").to_owned(), text(event, "name").to_owned());
                        if let Some(&i) = self.asset_index.get(&key) {
                            if event["status"] == "opening" { self.assets[i]["status"] = event["status"].clone(); }
                            else if self.assets[i]["status"] != "opened" || event["status"] == "opened" { self.assets[i] = event.clone(); }
                        } else { self.asset_index.insert(key, self.assets.len()); self.assets.push(event.clone()); }
                    }
                    "error" => self.error = Some(text(event, "error").to_owned()),
                    _ => {}
                }
                self.revision += 1;
            }
        }
        self.cursor = state["cursor"].as_u64().unwrap_or(0) as usize;
        state
    }
    fn filter(&mut self, query: &str, only_errors: bool) {
        let query = query.trim().to_lowercase();
        let key = (self.revision, query.clone(), self.container.clone(), self.kind, self.status, self.class.clone(), only_errors);
        if self.cached.as_ref() == Some(&key) { return; }
        let entries = if self.kind == 0 { &self.assets } else { &self.files };
        self.visible = entries.iter().enumerate().filter(|(_, row)| {
            self.container.as_ref().is_none_or(|c| text(row, "container") == c)
                && (self.class.is_empty() || text(row, "class") == self.class)
                && (!only_errors || row["error"].is_string())
                && match self.status { 1 => status(row) == "Ready", 2 => status(row) == "On demand", 3 => status(row) == "Error", _ => true }
                && query.split_whitespace().all(|word| text(row, "name").to_lowercase().contains(word) || text(row, "class").to_lowercase().contains(word))
        }).map(|(i, _)| i).collect();
        self.cached = Some(key);
    }
}

pub(super) fn draw(ui: &Ui, app: &mut App, query: &str, only_errors: bool) {
    let Some(scan) = app.campaign_evolved_scan().cloned() else {
        crate::ui::kit::feedback::empty_card(ui, ui.content_region_avail(), theme::icon::PACKAGE,
            "No Campaign Evolved source open", "Open one pak or a folder to browse its assets.", None);
        return;
    };
    ROWS.with(|rows| {
        let mut rows = rows.borrow_mut();
        let before = scan.inspection().map(|v| (v["container"].clone(),v["name"].clone()));
        let state = rows.poll(&scan);
        let view = scan.view();
        rows.container = view["container"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
        rows.kind = usize::from(view["kind"] == "files");
        rows.class = text(&view, "type").to_owned();
        rows.status = match text(&view, "state") { "ready" => 1, "on_demand" => 2, "error" => 3, _ => 0 };
        words::wrapped(ui, scan.source().display().to_string());
        if state["done"] == true {
            words::wrapped(ui, format!("{} containers indexed · {} package files", state["containers_indexed"], rows.files.len()));
            if state["assets_total"].as_u64().unwrap_or(0) > 0 || state["errors"].as_u64().unwrap_or(0) > 0 {
                words::wrapped(ui, format!("{} ready · {} on demand · {} errors", state["assets_decoded"], state["assets_deferred"], state["errors"]));
            }
        } else {
            words::wrapped(ui, format!("{} / {} containers indexed · {} / {} assets processed", state["containers_indexed"], state["containers_found"], state["assets_processed"], state["assets_total"]));
            let total = state["assets_total"].as_u64().unwrap_or(0);
            if total > 0 {
                let progress = state["assets_processed"].as_u64().unwrap_or(0) as f32 / total as f32;
                feedback::progress(ui, ui.content_region_avail()[0], Some(progress));
            }
        }
        if state["has_more"] == true { words::muted(ui, "Receiving results…"); }
        if let Some(error) = &rows.error { words::wrapped(ui, error); }
        const FILTER_WIDTH: f32 = 140.0;
        crate::ui::kit::bar::action_group(ui, |row| {
            let kinds = ["Halo tags", "All package files"];
            let tip = Tip::new("Contents", "Shows the Halo tags or all the files in the packages");
            let kind = row.item(FILTER_WIDTH, |ui| {
                Combo::from_label("##campaign-evolved-kind", tip, kinds[rows.kind], FILTER_WIDTH).choose(ui, &kinds, rows.kind)
            });
            if let Some(kind) = kind.filter(|&kind| kind != rows.kind) {
                rows.kind = kind;
                rows.class.clear();
            }
            let states = ["All states", "Ready", "On demand", "Errors"];
            let tip = Tip::new("State", "Filters the entries by whether they are ready, on demand or have errors");
            if let Some(status) = row.item(FILTER_WIDTH, |ui| {
                Combo::from_label("##campaign-evolved-state", tip, states[rows.status], FILTER_WIDTH).choose(ui, &states, rows.status)
            }) {
                rows.status = status;
            }
            let mut classes: Vec<_> = std::iter::once("All types".to_owned()).chain(rows.classes[rows.kind].iter().cloned()).collect();
            if !rows.class.is_empty() && !classes.contains(&rows.class) {
                classes.push(rows.class.clone());
            }
            let class = if rows.class.is_empty() { 0 } else { classes.iter().position(|c| *c == rows.class).unwrap_or(0) };
            let labels: Vec<_> = classes.iter().map(String::as_str).collect();
            let tip = Tip::new("Type", "Shows every type or only the selected type");
            if let Some(class) = row.item(FILTER_WIDTH, |ui| {
                Combo::from_label("##campaign-evolved-type", tip, labels[class], FILTER_WIDTH).choose(ui, &labels, class)
            }) {
                rows.class = if class == 0 { String::new() } else { classes[class].clone() };
            }
        });
        let wide = ui.content_region_avail()[0] >= 650.0;
        let height = ui.content_region_avail()[1].max(crate::ui::kit::tokens::density::row_h() * 4.0);
        if wide {
            crate::ui::kit::pane::window::fixed(ui, "##campaign-evolved-containers", [200.0, height], || containers(ui, &mut rows));
            ui.same_line();
        } else {
            let names: Vec<_> = std::iter::once("All containers".to_owned()).chain(rows.containers.iter().map(|c| container_label(text(c, "path")))).collect();
            let selected = rows.container.as_ref().and_then(|c| rows.containers.iter().position(|v| text(v, "path") == c)).map_or(0, |i| i + 1);
            let labels: Vec<_> = names.iter().map(String::as_str).collect();
            let tip = Tip::new("Container", "Shows the entries in one package or in all containers");
            let width = ui.content_region_avail()[0];
            if let Some(selected) = Combo::from_label("##campaign-evolved-container", tip, labels[selected], width).choose(ui, &labels, selected) {
                rows.container = selected.checked_sub(1).map(|i| text(&rows.containers[i], "path").to_owned());
            }
        }
        rows.filter(query, only_errors);
        let available = ui.content_region_avail();
        crate::ui::kit::pane::window::fixed(ui, "##campaign-evolved-entries", [available[0], if wide { height } else { available[1].max(crate::ui::kit::tokens::density::row_h() * 3.0) }], || entries(ui, &scan, &mut rows));
        let next = serde_json::json!({"container":rows.container.as_deref().unwrap_or(""),
            "kind":if rows.kind == 0 {"tags"} else {"files"},"type":rows.class,
            "state":(["all","ready","on_demand","error"][rows.status])});
        if next != view { rows.error = scan.set_view(next).err(); }
        let after = scan.inspection().map(|v| (v["container"].clone(),v["name"].clone()));
        if after.is_some() && before != after { app.campaign_evolved_inspect_selection(); }
    });
}
fn containers(ui: &Ui, rows: &mut Rows) {
    if crate::ui::kit::row::list_row(ui, "All containers", rows.container.is_none()) { rows.container = None; }
    for container in &rows.containers {
        let path = text(container, "path");
        let label = format!("{}###container-{path}", container_label(path));
        if crate::ui::kit::row::list_row(ui, &label, rows.container.as_deref() == Some(path)) { rows.container = Some(path.to_owned()); }
        crate::ui::kit::tips::tooltip_data(ui, &[path, text(container, "status")]);
    }
}
fn entries(ui: &Ui, scan: &Scan, rows: &mut Rows) {
    if let Some(container) = rows.container.as_ref().and_then(|path| rows.container_index.get(path)).map(|&i| &rows.containers[i]) {
        if let Some(error) = container["error"].as_str() { words::wrapped(ui, error); }
        else { words::muted(ui, text(container, "mount")); }
    }
    words::muted(ui, format!("{} matching entries", rows.visible.len()));
    let columns = if ui.content_region_avail()[0] >= 440.0 { 4 } else { 2 };
    let selected = scan.inspection();
    if let Some(table) = Table::data(ui, "##campaign-evolved-table", columns, [0.0; 2]) {
        table.column("Name", Some(TableColumnWidth::Stretch(3.0)));
        if columns == 4 {
            table.column("Type", Some(TableColumnWidth::Stretch(1.0)));
            table.column("Size", Some(TableColumnWidth::Fixed(76.0)));
        }
        table.column("State", Some(TableColumnWidth::Fixed(76.0)));
        table.head(&[]);
        let entries = if rows.kind == 0 { &rows.assets } else { &rows.files };
        for visible in ListClipper::new(rows.visible.len()).begin(ui).iter() {
            let i = rows.visible[visible];
            let asset = &entries[i];
            let name = text(asset, "name");
            let container = text(asset, "container");
            table.row(crate::ui::kit::tokens::density::row_h());
            table.next_cell();
            let picked = selected.as_ref().is_some_and(|s| text(s, "container") == container && text(s, "name") == name);
            let shown = crate::ui::kit::words::fit(ui, short(name), ui.content_region_avail()[0]);
            let label = format!("{shown}###source-{}-{i}", rows.kind);
            let tip = Tip::new(name, "Shows this entry in the inspector").note(container);
            if table.pick(&label, &tip, picked, 0.0) {
                let result = if rows.kind == 0 { scan.select_asset(container, name) } else { scan.select_file(container, name) };
                rows.error = result.err();
            }
            if columns == 4 {
                table.next_cell(); words::body(ui, text(asset, "class"));
                table.next_cell(); crate::ui::kit::row::cell_right(ui, &human_bytes(asset["size"].as_u64().unwrap_or(0)));
            }
            table.next_cell();
            words::coloured(ui, if asset["error"].is_string() { theme::WARN } else { theme::DIM }, status(asset));
        }
    }
}
fn human_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 { format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0)) }
    else if bytes >= 1024 { format!("{:.1} KiB", bytes as f64 / 1024.0) }
    else { format!("{bytes} B") }
}

/// The selected source asset occupies the main inspector, leaving the browser visible.
pub(super) fn inspector(ui: &Ui, app: &mut App, scan: &Scan, asset: &Value) {
    crate::ui::kit::words::group_header(ui, short(text(asset, "name")));
    words::muted(ui, "Campaign Evolved · Read only");
    words::wrapped(ui, text(asset, "name"));
    words::wrapped(ui, text(asset, "container"));
    let mut inspect = false;
    let mut import = false;
    let halo_tag = asset["kind"] == "asset";
    crate::ui::kit::bar::action_group(ui, |actions| {
        if halo_tag && asset["status"] != "opening" { inspect = actions.ghost("Inspect", "campaign-evolved-inspect"); }
        if text(asset, "class") == "scenario"
            && Path::new(text(asset, "container")).file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("pakchunk510-Windows"))
        { import = actions.ghost("Import level…", "campaign-evolved-import-selected"); }
    });
    if inspect && let Err(error) = scan.open_asset(text(asset, "container"), text(asset, "name")) { words::wrapped(ui, error); }
    if import {
        if Path::new(text(asset, "container")).file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("pakchunk510-Windows")) {
            app.imports_show(true, Some(::campaign_evolved_import::game()));
            app.imports.picked = Some("e10".into());
        } else { words::wrapped(ui, "Only E10 can be imported. This scenario can still be inspected."); }
    }
    let column = crate::ui::kit::form::layout::section_column(ui, &[("Type", ""), ("State", ""), ("Size", "")]);
    crate::ui::kit::form::layout::fact_row(ui, "Type", "", text(asset, "class"), column, None);
    crate::ui::kit::form::layout::fact_row(ui, "State", "", status(asset), column, None);
    crate::ui::kit::form::layout::fact_row(ui, "Size", "", &human_bytes(asset["size"].as_u64().unwrap_or(0)), column, None);
    if let Some(scenario) = asset["scenario"].as_object() {
        words::wrapped(ui, format!("{} BSPs · {} player starts · {} trigger volumes", scenario["bsps"], scenario["player_starts"], scenario["trigger_volumes"]));
    }
    if text(asset, "class") == "scenario"
        && !Path::new(text(asset, "container")).file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("pakchunk510-Windows"))
    { words::wrapped(ui, "This scenario can be inspected. Level import currently supports E10."); }
    for key in ["note", "deferred", "error"] {
        if let Some(value) = asset[key].as_str() { words::wrapped(ui, value); }
    }
    if let Some(fields) = asset["fields"].as_array() {
        crate::ui::kit::words::group_header(ui, "Root fields");
        words::muted(ui, "Up to 256 root fields; blocks and buffers show their sizes.");
        for field in fields {
            words::wrapped(ui, format!("{} · {}", text(field, "name"), text(field, "type")));
            words::wrapped(ui, text(field, "value"));
            crate::ui::kit::words::section_gap(ui);
        }
    } else if let Some(blocks) = asset["facts"]["blocks"].as_array() {
        for block in blocks { words::wrapped(ui, format!("{} · {} elements", text(block, "name"), block["count"])); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn filtering_preserves_indices_and_caches_until_rows_change() {
        let mut rows = Rows::default();
        rows.assets = vec![json!({"name":"Tags/E10-scenario","class":"scenario","container":"e10","status":"ready"}), json!({"name":"Tags/A15-scenario","class":"scenario","container":"a15","deferred":"large"})];
        rows.container = Some("e10".into());
        rows.filter("E10 scenario", false); assert_eq!(rows.visible, [0]);
        rows.status = 2; rows.filter("", false); assert!(rows.visible.is_empty());
        rows.container = None; rows.filter("", false); assert_eq!(rows.visible, [1]);
        rows.filter("", true); assert!(rows.visible.is_empty());
    }
}
