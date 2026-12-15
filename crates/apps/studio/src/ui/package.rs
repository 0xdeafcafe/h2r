//! Package document and item authoring controls (docs/apps/studio/studio-flow.md).


use crate::theme::{self, ButtonKind};
use crate::ui::controls::{self, HeadAction, PageHead};
use dear_imgui_rs::{SelectableFlags, TableColumnFlags, TableColumnWidth, Ui, WindowKey};
use serde_json::{Value, json};
use studio_proto::method as m;

use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::app::{Action, App};
use crate::app::edit_target::slug_of;

/// The widest the page's column grows (its header, rows and items table:
/// `controls::page_column`), and the items' Kind column.
const ITEMS_MAX_W: f32 = 760.0;
const KIND_W: f32 = 96.0;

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
    if crate::theme::ButtonKind::Secondary.draw(ui, "New package…") {
        name.clear();
        ui.open_popup("##new-package");
    }
    if let Some(_popup) = ui.begin_popup("##new-package") {
        ui.input_text("Name", name).build();
        let trimmed = name.trim();
        let _disabled = ui.begin_disabled_with_cond(trimmed.is_empty());
        if crate::theme::ButtonKind::Primary.draw(ui, "Create") {
            command(actions, m::PACKAGE_NEW, json!({"id": slug_of(trimmed), "name": trimmed}));
            ui.close_current_popup();
        }
    }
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
        // The header, its rows and the items share one column, so the
        // commands end where the table ends however wide the window.
        controls::page_column(ui, "##package-page", ITEMS_MAX_W, || {
            let id = read["id"].as_str().unwrap_or_default();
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
            let enabled = read["on"] == true;
            let local = read["editable"] == true;
            // One heading (the package's name), a secondary line with its id
            // and origin, and one wrapping group of the package's commands:
            // the kit's header, as every page has.
            let title = app.doc_title(crate::app::Doc::Package);
            let origin = read["origin"].as_str().unwrap_or_default();
            let path = if origin.is_empty() { id.to_owned() } else { format!("{id}  \u{b7}  {origin}") };
            let play_off = if !enabled {
                Some("Enable the package to preview it")
            } else if map.is_none() {
                Some("Choose the map to preview")
            } else {
                None
            };
            let target_off = if !local {
                Some("Built-in packages are read-only")
            } else if read["target"] == true {
                Some("Already the edit target")
            } else {
                None
            };
            let commands = [
                HeadAction { text: "Build", id: "package-build", kind: ButtonKind::Primary, off: app.source().is_none().then_some("Open a map source first") },
                HeadAction { text: "Play", id: "package-play", kind: ButtonKind::Secondary, off: play_off },
                HeadAction { text: "Publish\u{2026}", id: "package-publish", kind: ButtonKind::Secondary, off: Some("Publishing needs Live package support (PK14)") },
                HeadAction {
                    text: "Export\u{2026}",
                    id: "package-export",
                    kind: ButtonKind::Secondary,
                    off: (!(local && dialogs)).then_some("Export is available for local packages in the window"),
                },
                HeadAction { text: "Set as edit target", id: "package-target", kind: ButtonKind::Secondary, off: target_off },
            ];
            let clicked = controls::page_header(ui, &PageHead {
                glyph: (theme::icon::PACKAGE, theme::DIM),
                title: &title,
                kind: "package",
                path: &path,
                write: None,
                actions: &commands,
            });
            match clicked {
                Some(0) => {
                    let mut params = json!({"id": id});
                    if let Some(map) = map {
                        params["map"] = json!(map);
                    }
                    command(actions, m::PACKAGE_BUILD, params);
                }
                Some(1) => command(actions, m::PACKAGE_PLAY, json!({"id": id, "map": map})),
                Some(3) => {
                    if let Some(path) = rfd::FileDialog::new().pick_folder() {
                        command(actions, m::PACKAGE_EXPORT, json!({"id": id, "out": path.join(id)}));
                    }
                }
                Some(4) => command(actions, m::PACKAGE_TARGET, json!({"id": id})),
                _ => {}
            }
            if let Some(why) = read["why"].as_str() {
                controls::note(ui, why, Some(theme::DIM));
            }
            // The map Build and Play take, its label on the picker's centre
            // line, then the package's own switches.
            ui.align_text_to_frame_padding();
            ui.text("Map");
            ui.same_line();
            if let Some(_combo) = theme::combo(ui, "##map", map.unwrap_or("All applicable maps"), 160.0) {
                if ui.menu_item("All applicable maps") {
                    st.map_choices.insert(id.to_owned(), None);
                }
                for name in maps.clone() {
                    if ui.menu_item(name) {
                        st.map_choices.insert(id.to_owned(), Some(name.clone()));
                    }
                }
            }
            if local {
                ui.same_line();
                let mut on = enabled;
                if theme::checkbox(ui, "Enabled", &mut on) {
                    command(actions, m::PACKAGE_ENABLE, json!({"id": id, "on": on}));
                }
            }
            ui.same_line();
            new_package(ui, &mut st.new_name, actions);

            // The items: aligned Name and Kind columns at a readable width.
            if controls::page_section(ui, "package-items", "Items", Some(items.len()), true) {
                let width = ui.content_region_avail()[0].min(ITEMS_MAX_W);
                let flags = theme::table_flags();
                let mut open_asset = None;
                if let Some(_t) = ui.begin_table_with_sizing("##package-items", 2, flags, [width, 0.0], 0.0) {
                    ui.table_setup_column("Name", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
                    ui.table_setup_column("Kind", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(KIND_W)));
                    theme::table_head(ui, &[]);
                    // A row the list pitch, its text on the row's centre line.
                    let row_h = theme::row_h();
                    let _align = ui.push_style_var(dear_imgui_rs::StyleVar::SelectableTextAlign([0.0, 0.5]));
                    for item in items {
                        let Some(asset) = item["asset"].as_str() else { continue };
                        let source = item["source"].as_str().unwrap_or(asset);
                        let kind = item["kind"].as_str().unwrap_or_default();
                        ui.table_next_row();
                        ui.table_next_column();
                        let open = if kind == "edits" && let Some(tag) = item["tag"].as_str() {
                            patch_row(ui, item, asset, tag)
                        } else {
                            let open = ui
                                .selectable_config(format!("{source}##{asset}"))
                                .flags(SelectableFlags::SPAN_ALL_COLUMNS)
                                .size([0.0, row_h])
                                .build();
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
                        ui.table_next_column();
                        ui.set_cursor_pos([ui.cursor_pos()[0], ui.cursor_pos()[1] + ((row_h - ui.text_line_height()) * 0.5).round()]);
                        ui.text_disabled(kind);
                        if open {
                            open_asset = Some(item);
                        }
                    }
                }
                if let Some(item) = open_asset
                    && let Some(asset) = item["asset"].as_str()
                {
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
                    if crate::theme::ButtonKind::Secondary.draw(ui, "Rename") {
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
