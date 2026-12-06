//! Package document and item authoring controls (docs/apps/studio/studio-flow.md).


use crate::theme;
use crate::ui::controls;
use dear_imgui_rs::{Ui, WindowKey};
use serde_json::{Value, json};
use studio_proto::method as m;

use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::app::{Action, App};
use crate::app::edit_target::slug_of;

#[derive(Default)]
pub(super) struct PackageUi {
    new_name: String,
    map_choices: std::collections::BTreeMap<String, Option<String>>,
    name: String,
}

/// Prefer the current level unless every applicable item names other maps.
fn initial_map<'a>(
    maps: impl Iterator<Item = &'a String> + Clone,
    open: Option<&str>,
    items: &[Value],
) -> Option<&'a str> {
    let changes = items.iter().filter(|item| item["changes_map"] == true);
    let named = |map: &str| changes.clone().any(|item| {
        item["maps"].as_array().is_some_and(|names| names.iter()
            .filter_map(Value::as_str).any(|n| map.eq_ignore_ascii_case(n)))
    });
    if let Some(current) = open.and_then(|open| maps.clone().find(|m| m.eq_ignore_ascii_case(open)))
        && (named(current) || changes.clone().any(|i| i["maps"].is_string()))
    {
        return Some(current);
    }
    maps.clone().find(|m| named(m)).map(String::as_str)
}

fn patch_row(ui: &Ui, item: &Value, asset: &str, tag: &str) -> bool {
    let open = controls::ghost(ui, "Open tag", &format!("open-{asset}"));
    ui.same_line();
    ui.text_wrapped(tag);
    for edit in item["edits"].as_array().into_iter().flatten() {
        for field in edit["set"].as_array().into_iter().flatten() {
            if let Some(path) = field["path"].as_str() {
                ui.text_wrapped(format!("{path} = {}", field["value"]));
            }
        }
        for block in edit["block"].as_array().into_iter().flatten() {
            if let (Some(op), Some(path)) = (block["op"].as_str(), block["path"].as_str()) {
                ui.text_wrapped(format!("{op} {path}"));
            }
        }
    }
    if let Some(why) = item["edits_error"].as_str() {
        ui.text_wrapped(why);
    }
    let maps = &item["maps"];
    let scope = match maps.as_str() {
        Some("all") => "Every map that uses this tag".to_owned(),
        Some(class) => format!("{class} maps that use this tag"),
        None => {
            let names = maps.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>();
            format!("Selected maps: {}", names.join(", "))
        }
    };
    ui.text_wrapped(scope);
    open
}

fn command(actions: &mut Vec<Action>, method: &'static str, params: Value) {
    actions.push(Action::PackageCommand { method, params });
}

pub(super) fn new_package(ui: &Ui, name: &mut String, actions: &mut Vec<Action>) {
    if ui.button("New package...") {
        name.clear();
        ui.open_popup("##new-package");
    }
    if let Some(_popup) = ui.begin_popup("##new-package") {
        ui.input_text("Name", name).build();
        let trimmed = name.trim();
        let _disabled = ui.begin_disabled_with_cond(trimmed.is_empty());
        if ui.button("Create") {
            command(actions, m::PACKAGE_NEW, json!({"id": slug_of(trimmed), "name": trimmed}));
            ui.close_current_popup();
        }
    }
}

/// A button with the reason it is off in its tooltip.
fn button(ui: &Ui, label: &str, enabled: bool, reason: &str) -> bool {
    let guard = ui.begin_disabled_with_cond(!enabled);
    let clicked = ui.button(label);
    drop(guard);
    if !enabled && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED) {
        ui.tooltip_text(reason);
    }
    clicked
}

pub(super) fn window(
    ui: &Ui,
    app: &App,
    key: &WindowKey,
    st: &mut PackageUi,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    super::frame::pane(ui.window(key), dear_imgui_rs::WindowFlags::empty()).build(|| {
        let Some(read) = &app.package_document.read else {
            states::panel(ui, app, Panel::Package);
            return;
        };
        let id = read["id"].as_str().unwrap_or_default();
        ui.text(app.doc_title(crate::app::Doc::Package));
        ui.text_disabled(format!("{id}  ·  {}", read["origin"].as_str().unwrap_or_default()));
        if let Some(why) = read["why"].as_str() {
            ui.text_wrapped(why);
        }
        let pack_maps = app.mappack_maps();
        let maps = app.maps().iter().chain(pack_maps.iter().filter(|name| !app.maps().contains(name)));
        let items = read["items"].as_array().map_or(&[][..], Vec::as_slice);
        let selected = |choices: &std::collections::BTreeMap<String, Option<String>>| {
            match choices.get(id) {
                Some(Some(name)) => maps.clone().find(|m| m.eq_ignore_ascii_case(name)).map(String::as_str),
                Some(None) => None,
                None => initial_map(maps.clone(), app.loaded_map(), items),
            }
        };
        let map = selected(&st.map_choices);
        ui.text("Map");
        ui.same_line();
        if let Some(_combo) = theme::combo(ui, "##map", &map.unwrap_or("All applicable maps"), 160.0) {
            if ui.menu_item("All applicable maps") {
                st.map_choices.insert(id.to_owned(), None);
            }
            for name in maps.clone() {
                if ui.menu_item(name) {
                    st.map_choices.insert(id.to_owned(), Some(name.clone()));
                }
            }
        }
        let map = selected(&st.map_choices);
        if button(ui, "Build", app.source().is_some(), "Open a map source first") {
            let mut params = json!({"id": id});
            if let Some(map) = map {
                params["map"] = json!(map);
            }
            command(actions, m::PACKAGE_BUILD, params);
        }
        ui.same_line();
        let enabled = read["on"] == true;
        if button(ui, "Play", enabled && map.is_some(),
            if enabled { "Choose the map to preview" } else { "Enable the package to preview it" })
        {
            command(actions, m::PACKAGE_PLAY, json!({"id": id, "map": map}));
        }
        ui.same_line();
        button(ui, "Publish...", false, "Publishing needs Live package support (PK14)");
        ui.same_line();
        let local = read["editable"] == true;
        if local {
            let mut on = enabled;
            if theme::checkbox(ui, &"Enabled", &mut on) {
                command(actions, m::PACKAGE_ENABLE, json!({"id": id, "on": on}));
            }
            ui.same_line();
        }
        if button(ui, "Export...", local && dialogs, "Export is available for local packages in the window")
            && let Some(path) = rfd::FileDialog::new().pick_folder()
        {
            command(actions, m::PACKAGE_EXPORT, json!({"id": id, "out": path.join(id)}));
        }
        if button(
            ui,
            "Set as edit target",
            local && read["target"] != true,
            if local { "Already the edit target" } else { "Built-in packages are read-only" },
        ) {
            command(actions, m::PACKAGE_TARGET, json!({"id": id}));
        }
        ui.same_line();
        new_package(ui, &mut st.new_name, actions);
        ui.separator();

        ui.text(format!("Items ({})", items.len()));
        for item in items {
            let Some(asset) = item["asset"].as_str() else { continue };
            let source = item["source"].as_str().unwrap_or(asset);
            let kind = item["kind"].as_str().unwrap_or_default();
            let open = if kind == "edits" && let Some(tag) = item["tag"].as_str() {
                patch_row(ui, item, asset, tag)
            } else {
                let open = ui.selectable_config(format!("{source}  ({kind})##{asset}")).build();
                if ui.is_item_hovered() {
                    ui.tooltip(|| {
                        ui.text(format!("Kind: {kind}"));
                        ui.text(format!("Maps: {}", item["maps"]));
                        ui.text(format!("Scope: {}", item["scope"]));
                        ui.text(format!("Builds: {}", item["builds"]));
                    });
                }
                open
            };
            if open {
                let maps = item["maps"].as_array();
                let map = maps
                    .and_then(|names| {
                        let mut names = names.iter().filter_map(Value::as_str);
                        if let Some(open) = app.loaded_map()
                            && names.clone().any(|name| name.eq_ignore_ascii_case(open))
                        {
                            return Some(open);
                        }
                        names.find(|name| app.maps().iter().chain(&pack_maps).any(|map| map.eq_ignore_ascii_case(name)))
                    })
                    .map(str::to_owned);
                actions.push(Action::OpenAsset { asset: asset.to_owned(), map });
            }
        }
        if let Some(_manifest) = theme::tree_node(ui, "Manifest", "Manifest", dear_imgui_rs::TreeNodeFlags::empty()) {
            if local && controls::ghost(ui, "Rename...", "Rename...") {
                st.name = app.doc_title(crate::app::Doc::Package);
                ui.open_popup("##rename-package");
            }
            if let Some(_popup) = ui.begin_popup("##rename-package") {
                ui.input_text("Name", &mut st.name).build();
                let name = st.name.trim();
                let _disabled = ui.begin_disabled_with_cond(name.is_empty());
                if ui.button("Rename") {
                    command(actions, m::PACKAGE_SET, json!({"id": id, "path": "name", "value": name}));
                    ui.close_current_popup();
                }
            }
            for (label, value) in [("Package", &read["package"]), ("Credit", &read["credit"]), ("Lock", &read["lock"])] {
                ui.text_disabled(label);
                ui.text_wrapped(serde_json::to_string_pretty(value).unwrap_or_default());
            }
        }
        if let Some(findings) = read["problems"].as_array().filter(|rows| !rows.is_empty()) {
            ui.separator();
            ui.text("Problems");
            for finding in findings {
                ui.text_wrapped(finding["message"].as_str().unwrap_or_default());
            }
        }
        if let Some((method, result)) = &app.package_document.result {
            ui.separator();
            ui.text_disabled(method);
            match result {
                Ok(value) => ui.text_wrapped(serde_json::to_string_pretty(value).unwrap_or_default()),
                Err(message) => ui.text_wrapped(message),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_prefers_the_open_map_when_its_scope_allows_it() {
        let maps = ["alpha".to_owned(), "beta".to_owned()];
        let open = Some("ALPHA");
        let everywhere = json!({"changes_map":true, "maps":"all"});
        let beta = json!({"changes_map":true, "maps":["BETA"]});
        let data = json!({"changes_map":false, "maps":"all"});
        assert_eq!(initial_map(maps.iter(), open, &[beta.clone(), everywhere]), Some("alpha"));
        assert_eq!(initial_map(maps.iter(), open, &[data, beta]), Some("beta"));
        let absent = json!({"changes_map":true, "maps":["gamma"]});
        assert_eq!(initial_map(maps.iter(), open, &[absent]), None);
    }
}
