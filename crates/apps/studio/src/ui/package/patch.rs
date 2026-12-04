//! Package a changed field from the tag document in front.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;
use map::TagId;
use serde_json::json;
use tags::repo::TagRepo;

use crate::app::edit_lines;
use crate::app::edit_target::slug_of;
use crate::app::{Action, App};

#[derive(Default)]
pub(in crate::ui) struct PatchPicker {
    revision: Option<u64>,
    edit: Option<workspace::TagEdit>,
    path: String,
    package: Option<String>,
    name: String,
    maps: Vec<String>,
    selected: BTreeSet<String>,
    everywhere: bool,
}

impl PatchPicker {
    fn open(app: &App, target: Option<&str>) -> Self {
        let mut maps = crate::app::disc_search::map_names(app);
        maps.extend(app.mappack_maps());
        if let Ok(extracted) = TagRepo::open(app.tags_root()).and_then(|repo| repo.maps()) {
            maps.extend(extracted);
        }
        maps.sort_by_key(|map| map.to_ascii_lowercase());
        maps.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let current = app.loaded_map().and_then(|name| {
            maps.iter()
                .find(|map| map.eq_ignore_ascii_case(name))
                .cloned()
        });
        Self {
            package: target
                .map(str::to_owned)
                .or_else(|| app.local_packages().into_iter().next().map(|(id, _)| id)),
            selected: current.into_iter().collect(),
            everywhere: true,
            maps,
            ..Self::default()
        }
    }

    fn destination(&mut self, ui: &Ui, app: &App) -> Option<String> {
        let locals = app.local_packages();
        let package = self
            .package
            .as_ref()
            .and_then(|id| locals.iter().find(|(p, _)| p == id));
        if let Some(_combo) = ui.begin_combo(
            "Package",
            package.map_or("New package...", |(_, n)| n.as_str()),
        ) {
            for (id, name) in &locals {
                if ui.menu_item(format!("{name}##{id}")) {
                    self.package = Some(id.clone());
                }
            }
            if ui.menu_item("New package...") {
                self.package = None;
            }
        }
        if let Some(id) = &self.package {
            return locals
                .iter()
                .any(|(local, _)| local == id)
                .then(|| id.clone());
        }
        ui.input_text("Package name", &mut self.name).build();
        let name = self.name.trim();
        if name.is_empty() {
            return None;
        }
        let id = slug_of(name);
        if app.package_set().listed.iter().any(|p| p.id == id) {
            ui.text_disabled(format!("Package ID {id} is already in use."));
            return None;
        }
        Some(id)
    }

    fn scope(&mut self, ui: &Ui) {
        if ui.radio_button_bool("Every map that uses this tag", self.everywhere) {
            self.everywhere = true;
        }
        if ui.radio_button_bool("Selected maps", !self.everywhere) {
            self.everywhere = false;
        }
        if !self.everywhere {
            let height = ui.frame_height_with_spacing() * self.maps.len().clamp(1, 6) as f32;
            if let Some(_list) = ui
                .list_box_config("##patch-maps")
                .size([0.0, height])
                .begin(ui)
            {
                for map in &self.maps {
                    let mut checked = self.selected.contains(map);
                    if ui.checkbox(map, &mut checked) {
                        if checked {
                            self.selected.insert(map.clone());
                        } else {
                            self.selected.remove(map);
                        }
                    }
                }
            }
        }
    }
}

pub(in crate::ui) fn draw(
    ui: &Ui,
    app: &App,
    tag: TagId,
    target: Option<&str>,
    st: &mut PatchPicker,
    actions: &mut Vec<Action>,
) {
    let _tag = ui.push_id(tag.0 as usize);
    let project = app.edit_project().map(|(name, _)| name);
    let copy = target.is_some() || project.is_some();
    let label = if copy {
        "Copy field to package..."
    } else {
        "Package field..."
    };
    if ui.button(label) {
        *st = PatchPicker::open(app, target);
        ui.open_popup("##package-field");
    }
    let Some(_popup) = ui.begin_popup("##package-field") else {
        return;
    };
    if st.revision != Some(app.tags.rev()) {
        st.revision = Some(app.tags.rev());
        st.edit = edit_lines::of_tag(&app.tags, tag);
    }
    let Some(edit) = &st.edit else {
        ui.text_disabled("This tag has no changed fields that a patch can store.");
        return;
    };
    ui.text(&edit.tag);
    if let Some(project) = project {
        ui.text_disabled(format!("The original edit is in project {project}."));
    } else if let (Some(target), Some(map)) = (target, app.loaded_map()) {
        ui.text_disabled(format!("The original edit is in {target} for {map}."));
    }
    if !edit.set.iter().any(|line| line.path == st.path)
        && let Some(first) = edit.set.first()
    {
        st.path = first.path.clone();
    }
    if let Some(_fields) = ui.begin_combo("Changed field", &st.path) {
        for line in &edit.set {
            if ui.menu_item(&line.path) {
                st.path = line.path.clone();
            }
        }
    }
    let Some(line) = edit.set.iter().find(|line| line.path == st.path) else {
        return;
    };
    if let Ok(value) = serde_json::to_string(&line.value) {
        ui.text_wrapped(format!("Value: {value}"));
    }
    let tag = edit.tag.clone();
    st.scope(ui);
    let destination = st.destination(ui, app);
    let ready = destination.is_some() && (st.everywhere || !st.selected.is_empty());
    let _disabled = ui.begin_disabled_with_cond(!ready);
    if ui.button(if copy { "Copy patch" } else { "Add patch" })
        && let Some(id) = destination
    {
        let maps = if st.everywhere {
            json!("all")
        } else {
            json!(&st.selected)
        };
        let mut params = json!({"id": id, "tag": tag, "path": st.path, "maps": maps});
        if st.package.is_none() {
            params["name"] = json!(st.name.trim());
        }
        super::command(actions, studio_proto::method::PACKAGE_PATCH_ADD, params);
        ui.close_current_popup();
    }
}
