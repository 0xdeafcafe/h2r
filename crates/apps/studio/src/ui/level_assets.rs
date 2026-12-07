//! Map-scoped asset lists and their editors beside the World viewport.
use dear_imgui_rs::{ItemHoveredFlags, ListClipper, Ui, WindowFlags};
use map::{FourCC, TagId};
use tags::records::{BitmapHeader, BitmapImage};
use tags::repo::TagKey;
use tags::wire::BinaryRecord;

use crate::app::graph::Address;
use crate::app::tag_doc::{Access, TagDoc, TagEntry};
use crate::app::textures::BitmapAction;
use crate::app::{Action, App, Doc, tag_api};
use crate::theme;
use crate::viewport::Gpu;

use super::{Studio, controls, modeling, tags::preview::Visual, textures};

/// The Bitmaps tab's width from which the editor's tools sit in a column
/// beside the canvas, and that column's width.
const WIDE_EDITOR: f32 = 640.0;
const TOOLS_WIDTH: f32 = 300.0;

#[derive(Default)]
pub(super) struct Panel {
    bitmaps: Catalog,
    models: Catalog,
    bitmap: Option<(u64, TagId)>,
    model: Option<(u64, TagId)>,
    usage: Option<ModelUsage>,
    hover: Visual,
    model_preview: Visual,
}

struct ModelUsage {
    version: (u64, u64, u64, TagId),
    label: String,
    render: Option<TagId>,
}

#[derive(Default)]
struct Catalog {
    query: String,
    version: Option<(u64, u64, String)>,
    rows: Vec<TagId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bitmap,
    Model,
}

impl Kind {
    fn accepts(self, group: FourCC) -> bool {
        match self {
            Self::Bitmap => group.0 == *b"bitm",
            Self::Model => matches!(&group.0, b"hlmt" | b"mode"),
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Bitmap => "bitmaps",
            Self::Model => "models",
        }
    }
}

impl Catalog {
    fn refresh(&mut self, app: &App, kind: Kind) {
        let version = (app.session.world_rev(), app.tags.rev(), self.query.clone());
        if self.version.as_ref() == Some(&version) {
            return;
        }
        let query = self.query.to_lowercase();
        self.rows = app
            .tags
            .tags()
            .iter()
            .filter(|tag| {
                kind.accepts(tag.group)
                    && (query.is_empty() || tag.name.to_lowercase().contains(&query))
            })
            .map(|tag| tag.id)
            .collect();
        self.version = Some(version);
    }
}

/// Read image zero's metadata through the same generated codecs as the texture
/// editor. Listing a map's bitmaps never loads their pixel buffers.
fn bitmap_info(doc: &TagDoc, entry: &TagEntry) -> Option<String> {
    if entry.size < BitmapHeader::SIZE as u32 {
        return None;
    }
    let bytes = doc.read(entry.id, entry.address, BitmapHeader::SIZE as u32)?;
    let header = BitmapHeader::decode(&bytes).ok()?;
    if header.images.count == 0 {
        return None;
    }
    let bytes = doc.read(entry.id, header.images.address, BitmapImage::SIZE as u32)?;
    let image = BitmapImage::decode(&bytes).ok()?;
    if image.signature != FourCC(*b"bitm").as_u32() {
        return None;
    }
    Some(format!(
        "{}×{}  {:?}",
        image.width,
        image.height,
        tags::PixelFormat::from(image.format.0)
    ))
}

/// The three-pane Textures workspace owns the same editable image as the dock.
fn open_textures(app: &mut App, id: TagId, actions: &mut Vec<Action>) {
    app.fields_only.remove(&id);
    app.frame.chain.restore(None);
    actions.push(Action::OpenDoc(Doc::Tag(id)));
}

impl Studio {
    fn level_asset_list(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        kind: Kind,
        selected: Option<TagId>,
    ) -> Option<TagId> {
        let panel = &mut self.level_assets;
        let catalog = match kind {
            Kind::Bitmap => &mut panel.bitmaps,
            Kind::Model => &mut panel.models,
        };
        let name = kind.noun();
        theme::search(
            ui,
            &format!("level-{name}-search"),
            &format!("Filter {name}"),
            &mut catalog.query,
            ui.content_region_avail()[0],
        );
        catalog.refresh(app, kind);
        if catalog.rows.is_empty() {
            if let Some(reason) = app.tags.error.as_ref() {
                ui.text_wrapped(reason);
            } else if catalog.query.is_empty() {
                ui.text_disabled(format!("No {name} in this level"));
            } else {
                ui.text_disabled(format!("No matching {name}"));
            }
            return None;
        }
        let count = catalog.rows.len();
        let mut pick = None;
        let pitch = theme::row_h() + ui.clone_style().item_spacing()[1];
        let available_rows = (ui.content_region_avail()[1] / pitch) as usize;
        let cap = if selected.is_some() {
            (available_rows / 3).clamp(3, 10)
        } else {
            available_rows.saturating_sub(2).max(3)
        };
        theme::bounded_list(
            ui,
            &format!("##level-{name}"),
            0.0,
            pitch,
            count,
            cap,
            || {
                for index in ListClipper::new(count).begin(ui).iter() {
                    let id = catalog.rows[index];
                    let Some(tag) = app.tags.tag(id) else {
                        continue;
                    };
                    let metadata = match kind {
                        Kind::Bitmap => app
                            .textures
                            .reshape
                            .get(&(id, 0))
                            .map(|r| format!("{}×{}  {:?}", r.width, r.height, r.format))
                            .or_else(|| bitmap_info(&app.tags, tag))
                            .unwrap_or_else(|| tag.elsewhere.clone().unwrap_or_else(|| "—".into())),
                        Kind::Model => crate::app::kinds::group_word(tag.group)
                            .unwrap_or("Model")
                            .to_owned(),
                    };
                    let row = theme::TreeRow {
                        selected: selected == Some(id),
                        icon: Some(theme::type_glyph::tag(tag.group)),
                        label: tag_api::path_leaf(&tag.name).unwrap_or(&tag.name),
                        trailing: Some(&metadata),
                        ..Default::default()
                    };
                    if theme::tree_row(ui, &format!("asset-{}", id.0), row) {
                        pick = Some(id);
                    }
                    if ui.is_item_hovered_with_flags(ItemHoveredFlags::DELAY_NORMAL)
                        && let Some(_tip) = ui.begin_tooltip()
                    {
                        let key = TagKey::new(tag.group, &tag.name);
                        ui.text(&key.path);
                        if kind == Kind::Bitmap {
                            panel.hover.draw(
                                ui,
                                app,
                                &key,
                                gpu,
                                &mut self.map_list,
                                "level-bitmap-hover",
                                160.0,
                            );
                        }
                    }
                }
            },
        );
        pick
    }

    pub(super) fn level_bitmaps(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        if super::level_editors::reference_tags(ui, app, "Bitmap tags", &[b"bitm"]) {
            return;
        }
        app.sync_tags();
        app.sync_textures();
        let world = app.session.world_rev();
        let selected = self
            .level_assets
            .bitmap
            .filter(|(rev, _)| *rev == world)
            .map(|(_, id)| id)
            .or(app.textures.selected);
        let picked = self.level_asset_list(ui, app, gpu, Kind::Bitmap, selected);
        let Some(id) = picked.or(selected) else {
            return;
        };
        let Some(tag) = app.tags.tag(id) else { return };
        let shared = matches!(tag.access, Access::None(_));
        if picked.is_some() {
            self.level_assets.bitmap = Some((world, id));
            if !shared {
                actions.push(Action::Bitmap(BitmapAction::Select { tag: id, image: 0 }));
            }
        }
        if controls::action(ui, "Open full editor", "level-bitmaps-open") {
            if shared {
                let key = TagKey::new(tag.group, &tag.name);
                super::frame::hop_lens(app, Address::tag(&key), "fields");
            } else {
                open_textures(app, id, actions);
            }
            return;
        }
        if let Access::None(why) = &tag.access {
            ui.text_wrapped(
                tag.elsewhere
                    .as_ref()
                    .map_or_else(|| why.to_string(), |map| format!("Image data in {map}")),
            );
        } else if app.textures.selected == Some(id) && app.textures.layer().is_some() {
            // The editor: its tools and settings in a column beside the
            // canvas when the dock is wide enough, else folded above it
            // (docs/apps/studio/texture-editor.md).
            if ui.content_region_avail()[0] >= WIDE_EDITOR {
                theme::panel_pane(ui, "level-bitmap-tools", TOOLS_WIDTH, WindowFlags::empty(), || {
                    textures::inspector(ui, app, &mut self.textures, self.dialogs, actions);
                });
                ui.same_line();
            } else if theme::fold(ui, "Tools and image##level-bitmap-settings", false) {
                textures::inspector(ui, app, &mut self.textures, self.dialogs, actions);
            }
            // A zoomed canvas can be larger than the dock in both directions.
            theme::panel_pane(
                ui,
                "level-bitmap-canvas",
                0.0,
                WindowFlags::HORIZONTAL_SCROLLBAR,
                || {
                    textures::canvas(ui, app, &mut self.textures, &self.fonts, gpu, actions);
                },
            );
        }
    }

    pub(super) fn level_models(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        actions: &mut Vec<Action>,
    ) {
        if super::level_editors::reference_tags(ui, app, "Model tags", &[b"mod2", b"mode"]) {
            return;
        }
        app.sync_tags();
        let world = app.session.world_rev();
        let selected = self
            .level_assets
            .model
            .filter(|(rev, _)| *rev == world)
            .map(|(_, id)| id);
        let picked = self.level_asset_list(ui, app, gpu, Kind::Model, selected);
        let Some(id) = picked.or(selected) else {
            return;
        };
        self.level_assets.model = Some((world, id));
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
        if controls::action(ui, "Open full editor", "level-model-open") {
            super::frame::hop(app, Address::tag(&key));
            return;
        }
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
        let height = ui.content_region_avail()[1] * if area.is_some() { 0.4 } else { 0.9 };
        theme::fixed_pane(ui, "level-bsp-areas", [0.0, height.max(90.0)], || {
            super::areas::picker(ui, app, "level-dock", actions);
        });
        if let Some(row) = area {
            theme::group_header(ui, &row.label);
            // Not in edit mode: the verb that opens it, in step as the tab
            // has it (docs/apps/studio/bsp-editing.md).
            if app.modeling.session.active != Some(row.target) {
                super::bsp_edit::closed(ui, row.target, row.local, actions);
                return;
            }
            super::bsp_edit::rows(ui, app, actions);
            modeling::edit_target(
                ui,
                app,
                &mut self.modeling,
                row.target,
                row.local,
                gpu,
                &mut self.map_list,
                actions,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::map_cards_tests::Temp;
    use scenario_edit::fixture;

    #[test]
    fn level_lists_filter_real_tags_and_read_image_metadata_without_opening_a_canvas() {
        let temp = Temp::new("level-asset-catalog");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        let path = temp.0.join("floor.map");
        std::fs::write(&path, fixture::fixture_with_textured_bsp()).unwrap();
        app.dispatch(Action::OpenSource(path));
        app.sync_tags();
        let mut list = Catalog::default();
        list.refresh(&app, Kind::Bitmap);
        assert_eq!(list.rows, [fixture::id(7), fixture::id(8)]);
        let floor = app.tags.tag(list.rows[0]).unwrap();
        assert_eq!(
            bitmap_info(&app.tags, floor).as_deref(),
            Some("4×4  Argb8888")
        );
        assert!(app.textures.open.is_empty());
        let id = floor.id;
        app.sync_bench();
        app.fields_only.insert(id);
        let mut actions = Vec::new();
        open_textures(&mut app, id, &mut actions);
        for action in actions {
            app.dispatch(action);
        }
        app.sync_bench();
        assert_eq!(app.front_doc(), Some(Doc::Tag(id)));
        assert_eq!(app.surface(), crate::app::Surface::Textures);
        assert!(app.frame.chain.current().is_none());
        assert_eq!(app.textures.selected, Some(id));
        list.query = "LIGHTMAP".into();
        list.refresh(&app, Kind::Bitmap);
        assert_eq!(list.rows, [fixture::id(8)]);

        let other = temp.0.join("crate.map");
        std::fs::write(&other, fixture::fixture_with_object_collision()).unwrap();
        app.dispatch(Action::OpenSource(other));
        app.sync_tags();
        list.refresh(&app, Kind::Bitmap);
        assert!(list.rows.is_empty());
        let mut models = Catalog::default();
        models.refresh(&app, Kind::Model);
        assert_eq!(models.rows, [fixture::id(5)]);
    }
}
