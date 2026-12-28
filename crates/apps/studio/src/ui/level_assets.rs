//! The Map home's Geometry tool: the structure's areas and the mesh tools of
//! the one picked.
use crate::ui::kit::words;
use dear_imgui_rs::Ui;
use tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::tips;
use crate::viewport::Gpu;

use super::{Studio, modeling};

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
                words::muted(ui, format!(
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
            crate::ui::kit::icon::lead(ui, theme::type_glyph::tag(entry.group));
            words::wrapped(ui, &entry.name);
            if tips::told(ui, crate::ui::kit::button::action(ui, "Open full editor", "open-bsp-fields"), "Opens the level's structure tag with every field it has") {
                open = Some(TagKey::new(entry.group, &entry.name));
            }
        }
        if let Some(key) = open {
            app.hop_to(Address::tag(&key), "data");
            return;
        }
        if groups.is_empty() {
            words::muted(ui, "No editable BSP areas in this level");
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
        crate::ui::kit::pane::window::fixed(ui, "level-bsp-areas", [0.0, height.max(90.0)], || {
            super::areas::picker(ui, app, "level-dock", actions);
        });
        // The whole level is the Geometry tool's own pane
        // (`screens/world/geometry`): this is one area opened by itself.
        if let Some(row) = area.filter(|_| editing) {
            crate::ui::kit::words::group_header(ui, &row.label);
            modeling::edit_body(ui, app, &mut self.modeling, row.target, gpu, &mut self.map_list, actions);
        }
    }
}
