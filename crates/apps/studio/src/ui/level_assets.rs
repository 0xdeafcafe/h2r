//! The model editor a model tag opens in (its usage, its preview and its
//! editable mesh sections), and the Map home's Geometry tool: the
//! structure's areas and the mesh tools of the one picked.
use dear_imgui_rs::Ui;
use map::TagId;
use tags::repo::TagKey;

use crate::app::graph::Address;
use crate::app::{Action, App, tag_api};
use crate::theme;
use crate::viewport::Gpu;

use super::{Studio, controls, modeling, tags::preview::Visual};

#[derive(Default)]
pub(super) struct Panel {
    usage: Option<ModelUsage>,
    model_preview: Visual,
}

struct ModelUsage {
    version: (u64, u64, u64, TagId),
    label: String,
    render: Option<TagId>,
}

/// The open map's tag `key` names, when the map is the one shown.
pub(super) fn map_tag(app: &App, key: &TagKey) -> Option<TagId> {
    if app.browsing().is_some() || !app.session.is_open() {
        return None;
    }
    tag_api::find_tag(&app.tags, &::workspace::edits::key_text(key))
}

impl Studio {
    /// A model tag's editor (`hlmt`, `mode`): where the open map uses it,
    /// its preview, and the render model's sections to edit.
    pub(super) fn model_bench(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        id: TagId,
        actions: &mut Vec<Action>,
    ) {
        app.sync_tags();
        let world = app.session.world_rev();
        let Some(t) = app.tags.tag(id) else { return };
        let key = TagKey::new(t.group, &t.name);
        let stamp = (world, app.tags.rev(), app.session.markers_rev(), id);
        if self
            .level_assets
            .usage
            .as_ref()
            .is_none_or(|u| u.version != stamp)
        {
            let uses = tag_api::uses(&app.tags, app.session.scenario(), id);
            // A definition points to the render model whose sections are editable.
            let render = if key.group.0 == *b"mode" {
                Some(id)
            } else {
                app.tags
                    .tag_refs(id, None)
                    .links
                    .into_iter()
                    .find_map(|link| {
                        app.tags
                            .tag(link.tag)
                            .filter(|t| t.group.0 == *b"mode")
                            .map(|t| t.id)
                    })
            };
            self.level_assets.usage = Some(ModelUsage {
                version: stamp,
                label: format!(
                    "{} placements · {} referring tags",
                    uses.placements.len(),
                    uses.tags.len()
                ),
                render,
            });
        }
        let Some(usage) = &self.level_assets.usage else {
            return;
        };
        ui.text_disabled(&usage.label);
        let render = usage.render;
        self.level_assets.model_preview.draw_in_well(
            ui,
            app,
            &key,
            gpu,
            &mut self.map_list,
            "level-model",
            Visual::well_height(ui.content_region_avail()[0]),
        );
        if let Some(render) = render {
            modeling::model_sections(
                ui,
                app,
                &mut self.modeling,
                render,
                gpu,
                &mut self.map_list,
                actions,
            );
        }
    }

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
            super::frame::hop_lens(app, Address::tag(&key), "fields");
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
