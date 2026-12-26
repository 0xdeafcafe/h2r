//! The Map home's Geometry tool: the structure's areas and the mesh tools of
//! the one picked.
use dear_imgui_rs::Ui;
use tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::theme;
use crate::viewport::Gpu;

use super::{Studio, controls, modeling};

impl Studio {
    pub(super) fn level_bsp(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        if super::level_editors::reference_tags(ui, app, "Structure BSPs", &[b"sbsp"]) {
            if let Some(view) = app.halo1_view() {
                ui.text_disabled(format!(
                    "{} faces · {} material parts",
                    view.tris.len(),
                    view.art.parts.len()
                ));
            }
            return;
        }
        app.sync_tags();
        let groups = app.bsp_groups();
        let mut open = None;
        for entry in app
            .tags
            .tags()
            .iter()
            .filter(|t| t.group.0 == *b"sbsp" && !groups.iter().any(|g| g.tag == t.id))
        {
            let _id = ui.push_id(entry.name.as_str());
            theme::type_glyph::lead(ui, theme::type_glyph::tag(entry.group));
            ui.text_wrapped(&entry.name);
            if controls::action(ui, "Open full editor", "open-bsp-fields") {
                open = Some(TagKey::new(entry.group, &entry.name));
            }
        }
        if let Some(key) = open {
            app.hop_to(Address::tag(&key), "data");
            return;
        }
        if groups.is_empty() {
            ui.text_disabled("No editable BSP areas in this level");
            return;
        }
        let area = app.areas.selected.and_then(|selected| {
            groups
                .iter()
                .flat_map(|group| group.clusters.iter().chain(&group.instances))
                .find(|row| row.target == selected)
        });
        // The grid has the pane until an area is picked, and steps back
        // to a few rows of cells while one is edited.
        let editing = area.is_some_and(|row| app.modeling.session.active == Some(row.target));
        let avail = ui.content_region_avail()[1];
        let height = match (area.is_some(), editing) {
            (_, true) => (avail * 0.22).min(150.0),
            (true, _) => avail * 0.5,
            _ => avail * 0.9,
        };
        theme::fixed_pane(ui, "level-bsp-areas", [0.0, height.max(90.0)], || {
            super::areas::picker(ui, app, "level-dock", actions);
        });
        // The whole BSP as one mesh: its own strip, no one area.
        if app.bsp.whole.is_some() {
            theme::group_header(ui, "Whole BSP");
            super::bsp_edit::whole_rows(ui, app, actions);
            return;
        }
        if let Some(row) = area {
            theme::group_header(ui, &row.label);
            // Not in edit mode: the verb that opens it, in step as the tab
            // has it (docs/apps/studio/bsp-editing.md).
            if app.modeling.session.active != Some(row.target) {
                super::bsp_edit::closed(ui, app, row.target, row.local, actions);
                return;
            }
            // One strip, then the tool panel: the mode, the kind, Undo
            // and Redo are each drawn once.
            super::bsp_edit::rows(ui, app, actions);
            modeling::edit_body(ui, app, &mut self.modeling, row.target, gpu, &mut self.map_list, actions);
        }
    }
}
