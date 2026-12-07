//! The level sidebar's Hierarchy | Tags switch and its Tags list
//! (docs/apps/studio/frame.md, "Level sidebar"): the open map's tags by
//! type, each group a dense table like the Hierarchy's (name, type, size,
//! a mark when edited). Type chips and the path filter narrow it, Find uses
//! keeps the tags that reach one, and the tags of the placements selected
//! in the view are marked. A click opens the tag on the chain. The state is
//! `app.frame.map_tags` (`app::map_tags`), which `chain.layout` sets too.
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{Condition, ListClipper, TableColumnFlags, TableColumnWidth, TableFlags, TreeNodeFlags, Ui};
use map::TagId;

use super::controls;
use crate::app::frame::Drawer;
use crate::app::graph::Address;
use crate::app::map_tags::{self, CLASSES, Group, MapTags, Sidebar};
use crate::app::App;
use crate::theme;

/// What the list last grouped, and for what: the document's revision and
/// tag count, the filters, and the Find uses set.
type Listed = ((u64, usize, MapTags), Vec<Group>);

#[derive(Default)]
pub struct SidebarTagsUi {
    listed: Option<Listed>,
    /// The tags that reach the Find uses tag, by document revision.
    uses: Option<((u64, TagId), HashSet<TagId>)>,
    /// Package marks by tag address, for the package set they were read from.
    package_marks: Option<(Arc<::workspace::GameSet>, BTreeMap<String, &'static str>)>,
    /// The selection the list last opened groups for.
    selection_seen: Vec<(scenario_edit::BlockKind, usize)>,
}

/// The switch above the level sidebar's list, in the section header's place.
pub(super) fn switch(ui: &Ui, app: &mut App) -> Sidebar {
    theme::section_gap(ui);
    let at = Sidebar::ALL.iter().position(|s| *s == app.frame.map_tags.sidebar).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &Sidebar::ALL.map(Sidebar::label), "level-sidebar", at) {
        app.frame.map_tags.sidebar = Sidebar::ALL[i];
    }
    app.frame.map_tags.sidebar
}

/// What a row asked for, applied once the list is drawn.
enum Pick {
    Open(String),
    Reveal(String),
    Uses(TagId),
}

impl super::Studio {
    /// The Tags list under the switch.
    pub(super) fn sidebar_tag_list(&mut self, ui: &Ui, app: &mut App) {
        app.sync_tags();
        if let Some(error) = &app.tags.error {
            super::states::empty(ui, &format!("Tags are unavailable: {error}"));
            return;
        }
        if !app.tags.is_open() {
            super::states::empty(ui, "Open a level to list its tags.");
            return;
        }
        let st = &mut self.sidebar_tags;
        // A Find uses tag the document no longer has lists every tag again.
        if let Some(id) = app.frame.map_tags.uses_of
            && app.tags.tag(id).is_none()
        {
            app.frame.map_tags.uses_of = None;
            app.set_highlighted_uses(Vec::new());
        }

        let width = ui.content_region_avail()[0];
        theme::search(ui, "##sidebar-tags-filter", "Filter tags by path", &mut app.frame.map_tags.text, width);
        chips(ui, app);
        if let Some(id) = app.frame.map_tags.uses_of {
            let name = app.tags.tag(id).map_or("?", |t| crate::app::tag_tree::leaf(&t.name)).to_owned();
            ui.align_text_to_frame_padding();
            controls::readout(ui, &format!("Uses of {name}"), None);
            ui.same_line();
            if controls::ghost(ui, "Show all tags", "sidebar-tags-all") {
                app.frame.map_tags.uses_of = None;
                app.set_highlighted_uses(Vec::new());
            }
        }

        // The groups, read again when the document or the filters change.
        let doc = &app.tags;
        let only = app.frame.map_tags.uses_of.map(|id| {
            let key = (doc.rev(), id);
            if st.uses.as_ref().is_none_or(|(k, _)| *k != key) {
                let found = crate::app::tag_api::uses(doc, app.session.scenario(), id);
                st.uses = Some((key, found.tags.iter().map(|u| u.tag).collect()));
            }
            st.uses.as_ref().map(|(_, set)| set.clone()).unwrap_or_default()
        });
        let key = (doc.rev(), doc.tags().len(), app.frame.map_tags.clone());
        if st.listed.as_ref().is_none_or(|(k, _)| *k != key) {
            let label = |g: map::FourCC| crate::fields::row::kind_name(doc, g);
            let groups = map_tags::groups(doc.tags(), &app.frame.map_tags, only.as_ref(), label);
            st.listed = Some((key, groups));
        }
        let set = app.package_set();
        if st.package_marks.as_ref().is_none_or(|(old, _)| !Arc::ptr_eq(old, &set)) {
            st.package_marks = Some((set.clone(), crate::app::assets::package_tag_marks(&set)));
        }

        // The tags of the placements selected in the view are marked, and
        // a new selection opens their groups.
        let selection = app.session.selection();
        let placed = app.session.scenario().map(|s| map_tags::placed(s, &selection)).unwrap_or_default();
        let reveal = selection != st.selection_seen;
        st.selection_seen = selection;

        let Some((_, groups)) = &st.listed else { return };
        let marks = st.package_marks.as_ref().map(|(_, m)| m);
        let filtered = !app.frame.map_tags.text.trim().is_empty();
        let mut pick = None;
        let selected = !placed.is_empty() || app.session.selected().is_some();
        let doc = &app.tags;
        bounded(ui, selected, || {
            if groups.is_empty() {
                ui.text_disabled(if doc.tags().is_empty() { "No tags" } else { "No tags match" });
                return;
            }
            let first = groups.first().map(|g| g.group);
            for g in groups {
                let tags = doc.tags();
                let kind = crate::app::kinds::plural_word(&crate::fields::row::kind_name(doc, g.group));
                let header = format!("{kind}  ({})", g.tags.len());
                let holds_placed = g.tags.iter().any(|&i| placed.contains(&tags[i].id));
                if filtered || (reveal && holds_placed) {
                    ui.set_next_item_open(true);
                } else if Some(g.group) == first {
                    ui.set_next_item_open_with_cond(true, Condition::FirstUseEver);
                }
                let id = format!("sidebar-tags-{}", crate::app::kinds::group_id(g.group));
                let glyph = theme::type_glyph::tag(g.group);
                let Some(_node) = theme::tree_node_with_glyph(ui, &id, &header, TreeNodeFlags::empty(), Some(glyph)) else {
                    continue;
                };
                let Some(_table) = table(ui, g.tags.len()) else { continue };
                for row in ListClipper::new(g.tags.len()).begin(ui).iter() {
                    let t = &tags[g.tags[row]];
                    let address = format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name);
                    let mark = if doc.is_changed(t.id) {
                        Some("Edited")
                    } else {
                        marks.and_then(|m| m.get(&address).copied())
                    };
                    let writable = t.access == crate::app::tag_doc::Access::Edit;
                    let leaf = crate::app::tag_tree::leaf(&t.name);
                    let size = map_tags::size_text(t.size);
                    ui.table_next_row();
                    ui.table_next_column();
                    let clicked = super::outliner::instance_row(
                        ui,
                        &format!("sidebar-tag-{:08x}", t.id.0),
                        leaf,
                        mark,
                        !writable && mark.is_none(),
                        placed.contains(&t.id),
                    );
                    if ui.is_item_hovered() {
                        app.frame.hovered = Address::parse(&address).ok();
                        ui.set_item_tooltip(format!("{} · {} · {size}", t.name, t.group_label()));
                    }
                    if clicked {
                        pick = Some(Pick::Open(address.clone()));
                    }
                    if let Some(_menu) = ui.begin_popup_context_item() {
                        if ui.menu_item("Copy path") {
                            super::interact::set_system_text(ui, &t.name);
                        }
                        if ui.menu_item("Reveal in Library") {
                            pick = Some(Pick::Reveal(address.clone()));
                        }
                        if ui.menu_item("Find uses") {
                            pick = Some(Pick::Uses(t.id));
                        }
                    }
                    ui.table_next_column();
                    ui.text_disabled(t.group_label());
                    ui.table_next_column();
                    ui.text_disabled(&size);
                }
            }
        });

        match pick {
            Some(Pick::Open(address)) => {
                let map = crate::app::places::here_map(app);
                super::library::open_fields(app, &address, map.as_deref());
            }
            Some(Pick::Reveal(address)) => {
                if let Ok(a) = Address::parse(&address) {
                    self.library.select(&a);
                    app.frame.drawer = Some(Drawer::Library);
                }
            }
            Some(Pick::Uses(id)) => {
                let placements = crate::app::tag_api::uses(&app.tags, app.session.scenario(), id)
                    .placements
                    .iter()
                    .map(|p| (p.kind, p.index))
                    .collect();
                app.frame.map_tags.uses_of = Some(id);
                app.set_highlighted_uses(placements);
            }
            None => {}
        }
    }
}

/// The type chips: All, then each common type the map holds (or that is
/// on), wrapped to the sidebar's width.
fn chips(ui: &Ui, app: &mut App) {
    const GAP: f32 = 4.0;
    let present: HashSet<map::FourCC> = app.tags.tags().iter().map(|t| t.group).collect();
    let held: Vec<&'static map_tags::Class> = CLASSES
        .iter()
        .filter(|c| app.frame.map_tags.classes.contains(c.id) || c.groups.iter().any(|g| present.contains(&map::FourCC(*g))))
        .collect();
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let view = &mut app.frame.map_tags;
    let mut click = None;
    if controls::filter_chip(ui, None, "All", "sidebar-tags-type-all", view.classes.is_empty()) {
        click = Some(None);
    }
    for c in held {
        let glyph = theme::type_glyph::tag(c.group());
        let w = controls::filter_chip_width(ui, Some(glyph.0), c.label);
        if ui.item_rect_max()[0] + GAP + w <= right {
            ui.same_line_with_spacing(0.0, GAP);
        }
        if controls::filter_chip(ui, Some(glyph), c.label, &format!("sidebar-tags-type-{}", c.id), view.classes.contains(c.id)) {
            click = Some(Some(c.id));
        }
    }
    if let Some(id) = click {
        view.toggle(id);
    }
}

/// One group's table: Name, Type and Size, at most eight rows tall before
/// it scrolls, as the Hierarchy's instance tables are.
fn table(ui: &Ui, count: usize) -> Option<impl Drop + '_> {
    let height = ((count.min(8) + 1) as f32) * (ui.text_line_height() + 2.0 * ui.clone_style().cell_padding()[1]);
    let table = ui.begin_table_with_sizing("##sidebar-tags-table", 3, TableFlags::SCROLL_Y, [0.0, height], 0.0)?;
    for (heading, width) in [
        ("Name", TableColumnWidth::Stretch(1.6)),
        ("Type", TableColumnWidth::Fixed(ui.calc_text_size("bitm·h3")[0])),
        ("Size", TableColumnWidth::Fixed(ui.calc_text_size("999.9 KB")[0])),
    ] {
        ui.table_setup_column(heading, TableColumnFlags::NONE, Some(width));
    }
    ui.table_setup_scroll_freeze(0, 1);
    ui.table_headers_row();
    Some(table)
}

/// The list's pane: short lists fit, long ones scroll above Properties,
/// as the Hierarchy does.
fn bounded(ui: &Ui, selected: bool, body: impl FnOnce()) {
    super::outliner::bounded_body(ui, "##sidebar-tags", selected, body);
}
