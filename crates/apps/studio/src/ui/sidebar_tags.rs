//! The Map home's **Map tags** tool (docs/apps/studio/frame.md, "Map
//! tags"): the tags the open map holds, its scenario among them, by type,
//! each group a dense table like the Outliner's (name, type, size, and a
//! mark: Edited, a package's, or **This map only**). Type chips and the
//! path filter narrow it, Find uses keeps the tags that reach one, and the
//! tags of the placements selected in the view are marked. The tag under
//! the pointer (else the one on the Bench) shows its relations: the rows
//! that use it and the rows it uses are marked, and its placements are
//! outlined in the viewport. While one of the map's tags is on the Bench
//! the same list stands beside it as the Map tags column, the open tag
//! marked. A click previews the tag in a tab, a double-click keeps the tab,
//! Cmd/Ctrl-click opens it in a tab beside the front one, and a row drags
//! to a reference field, the viewport or a palette. The state is
//! `app.frame.map_tags` (`app::map_tags`), which `chain.layout` sets too.
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{Condition, ListClipper, MouseButton, TableColumnFlags, TableColumnWidth, TableFlags, TreeNodeFlags, Ui};
use map::TagId;

use super::controls;
use crate::app::graph::Address;
use crate::app::map_tags::{self, CLASSES, Group, MapTags};
use crate::app::{App, Doc};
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
    /// The row under the pointer as the last frame drew it.
    hover: Option<TagId>,
    /// The relations of the tag in focus (the hovered row, else the tag on
    /// the Bench), by document revision.
    related: Option<((u64, TagId), Related)>,
    /// The tag whose placements the viewport outlines for the list.
    outlined: Option<TagId>,
}

/// What a tag is linked to in the open map.
#[derive(Default)]
struct Related {
    /// The tags that reach it.
    users: HashSet<TagId>,
    /// The tags it refers to.
    used: HashSet<TagId>,
    /// The placements whose tag reaches it.
    placements: Vec<(scenario_edit::BlockKind, usize)>,
}

impl SidebarTagsUi {
    /// The list is not shown: the viewport's outlines it asked for go.
    pub(super) fn release(&mut self, app: &mut App) {
        self.hover = None;
        if self.outlined.take().is_some() && app.frame.map_tags.uses_of.is_none() {
            app.set_highlighted_uses(Vec::new());
        }
    }
}

/// The Map tags column's width beside a tag on the Bench, points.
pub(super) const COLUMN_W: f32 = 260.0;

/// What a row asked for, applied once the list is drawn.
enum Pick {
    /// A click (a preview) or a double-click (a kept tab).
    Open { address: String, id: TagId, keep: bool },
    /// Cmd/Ctrl-click: a kept tab beside the front one.
    Beside(TagId),
    Reveal(String),
    Uses(TagId),
}

impl super::Studio {
    /// The Map home's Map tags tool: the map's name and count, then the
    /// list at the height left.
    pub(super) fn map_tags_tool(&mut self, ui: &Ui, app: &mut App) {
        let count = app.tags.tags().len();
        let map = crate::app::places::here_map(app).unwrap_or_default();
        theme::group_header(ui, &format!("Tags in {map}  {count}"));
        self.map_tag_list(ui, app, false);
    }

    /// The Map tags column beside one of the open map's tags on the Bench:
    /// its name and count, a button that hides it (Cmd+L shows it again),
    /// then the list, the tag in front marked.
    pub(super) fn map_tags_column(&mut self, ui: &Ui, app: &mut App) {
        let count = app.tags.tags().len();
        theme::group_header_reserving(ui, &format!("Scenario tags  {count}"), theme::control_h());
        ui.same_line_with_pos(ui.cursor_pos()[0] + ui.content_region_avail()[0] - theme::control_h());
        if theme::icon_button(ui, theme::icon::CLOSE, "map-tags-column-hide", "Hide the scenario's tags (Cmd+L shows them)", false) {
            app.frame.tags_column_hidden = true;
        }
        self.map_tag_list(ui, app, true);
    }

    /// The list at the height left: the Map tags tool's (`fill` false), or
    /// the column's beside a tag on the Bench, whose ids differ.
    fn map_tag_list(&mut self, ui: &Ui, app: &mut App, fill: bool) {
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
        let filter = if fill { "##map-tags-column-filter" } else { "##sidebar-tags-filter" };
        theme::search(ui, filter, "Filter tags by path", &mut app.frame.map_tags.text, width);
        chips(ui, app, if fill { "map-tags-column" } else { "sidebar-tags" });
        if let Some(id) = app.frame.map_tags.uses_of {
            let name = app.tags.tag(id).map_or("?", |t| crate::app::tag_tree::leaf(&t.name)).to_owned();
            ui.align_text_to_frame_padding();
            controls::readout(ui, &format!("Uses of {name}"), None);
            ui.same_line();
            if controls::ghost(ui, "Show all tags", if fill { "map-tags-column-all" } else { "sidebar-tags-all" }) {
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

        // The tag on the Bench is the column's selected row: the document
        // in front, or the scenario while its tag lenses are shown.
        let front = match (app.front_doc(), app.frame.chain.current()) {
            (Some(Doc::Tag(id)), _) if fill => Some(id),
            (_, Some(link)) if fill => match &link.address {
                Address::Tag { key, .. } if key.group.0 == *b"scnr" => {
                    app.tags.tags().iter().find(|t| t.group == key.group && t.name == key.path).map(|t| t.id)
                }
                _ => None,
            },
            _ => None,
        };
        // Relations: the row under the pointer, else the tag on the Bench.
        let focus = st.hover.take().or(front).filter(|id| app.tags.tag(*id).is_some());
        if let Some(id) = focus {
            let key = (app.tags.rev(), id);
            if st.related.as_ref().is_none_or(|(k, _)| *k != key) {
                let found = crate::app::tag_api::uses(&app.tags, app.session.scenario(), id);
                let related = Related {
                    users: found.tags.iter().map(|u| u.tag).collect(),
                    used: app.tags.tag_refs(id, app.session.scenario()).links.iter().map(|l| l.tag).collect(),
                    placements: found.placements.iter().map(|p| (p.kind, p.index)).collect(),
                };
                st.related = Some((key, related));
            }
        }
        // The viewport outlines the focus tag's placements; Find uses keeps its own.
        if app.frame.map_tags.uses_of.is_some() {
            st.outlined = None;
        } else if focus != st.outlined {
            let placements = match (&st.related, focus) {
                (Some(((_, of), related)), Some(id)) if *of == id => related.placements.clone(),
                _ => Vec::new(),
            };
            app.set_highlighted_uses(placements);
            st.outlined = focus;
        }
        let related = match (&st.related, focus) {
            (Some(((_, of), related)), Some(id)) if *of == id => Some((id, related)),
            _ => None,
        };
        let index = app.index_now();
        let here = crate::app::places::here_map(app);

        let Some((_, groups)) = &st.listed else { return };
        let marks = st.package_marks.as_ref().map(|(_, m)| m);
        let filtered = !app.frame.map_tags.text.trim().is_empty();
        let mut pick = None;
        let mut hovered = None;
        let mut hovered_id = None;
        let prefix = if fill { "map-tags-column" } else { "sidebar-tags" };
        let row_prefix = if fill { "map-tags-column-tag" } else { "sidebar-tag" };
        let doc = &app.tags;
        let body = || {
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
                let id = format!("{prefix}-{}", crate::app::kinds::group_id(g.group));
                let glyph = theme::type_glyph::tag(g.group);
                let Some(_node) = theme::tree_node_with_glyph(ui, &id, &header, TreeNodeFlags::empty(), Some(glyph)) else {
                    continue;
                };
                let Some(_table) = table(ui, g.tags.len()) else { continue };
                for row in ListClipper::new(g.tags.len()).begin(ui).iter() {
                    let t = &tags[g.tags[row]];
                    let address = format!("tag:{}:{}", tags::defs::fourcc_text(t.group), t.name);
                    // One map holds it: an edit of it stays in this map.
                    let maps = index.as_ref().and_then(|ix| {
                        ix.reach(&Address::tag(&tags::repo::TagKey::new(t.group, &t.name)))
                    });
                    let local = match (&maps, &here) {
                        (Some(maps), Some(here)) => maps.len() == 1 && maps[0] == *here,
                        _ => false,
                    };
                    let relation = related.and_then(|(of, r)| {
                        if of == t.id {
                            None
                        } else if r.users.contains(&t.id) {
                            Some("uses it")
                        } else if r.used.contains(&t.id) {
                            Some("used by it")
                        } else {
                            None
                        }
                    });
                    let mark = if relation.is_some() {
                        relation
                    } else if doc.is_changed(t.id) {
                        Some("Edited")
                    } else if let Some(mark) = marks.and_then(|m| m.get(&address).copied()) {
                        Some(mark)
                    } else if local {
                        Some("This scenario only")
                    } else {
                        None
                    };
                    let writable = t.access == crate::app::tag_doc::Access::Edit;
                    let leaf = crate::app::tag_tree::leaf(&t.name);
                    let size = map_tags::size_text(t.size);
                    ui.table_next_row();
                    ui.table_next_column();
                    let clicked = super::outliner::instance_row(
                        ui,
                        &format!("{row_prefix}-{:08x}", t.id.0),
                        leaf,
                        mark,
                        !writable && mark.is_none(),
                        placed.contains(&t.id) || front == Some(t.id) || relation.is_some(),
                    );
                    super::interact::drag_source(ui, leaf, || crate::app::interact::Payload::Tag(address.clone()));
                    if ui.is_item_hovered() {
                        hovered = Address::parse(&address).ok();
                        hovered_id = Some(t.id);
                        let shared = match &maps {
                            Some(_) if local => " · This scenario only: an edit stays in this scenario".to_owned(),
                            Some(maps) => format!(" · shared by {} maps: an edit is This scenario's until the scope chip says All scenarios", maps.len()),
                            None => String::new(),
                        };
                        ui.set_item_tooltip(format!(
                            "{} · {} · {size}{shared} · click previews, double-click keeps, drag to place",
                            t.name,
                            t.group_label()
                        ));
                    }
                    if clicked {
                        let io = ui.io();
                        pick = Some(if io.key_ctrl() || io.key_super() {
                            Pick::Beside(t.id)
                        } else {
                            Pick::Open {
                                address: address.clone(),
                                id: t.id,
                                keep: ui.is_mouse_double_clicked(MouseButton::Left),
                            }
                        });
                    }
                    if let Some(_menu) = ui.begin_popup_context_item() {
                        if ui.menu_item("Copy path") {
                            super::interact::set_system_text(ui, &t.name);
                        }
                        if ui.menu_item("Open in Tags") {
                            pick = Some(Pick::Reveal(address.clone()));
                        }
                        if ui.menu_item("Find uses") {
                            pick = Some(Pick::Uses(t.id));
                        }
                    }
                    ui.table_next_column();
                    ui.text_disabled(t.group_label());
                    ui.table_next_column();
                    theme::cell_right_coloured(ui, &size, theme::DIM);
                }
            }
        };
        theme::panel_body(ui, if fill { "##map-tags-column" } else { "##map-tags-tool" }, body);
        st.hover = hovered_id;
        if hovered.is_some() {
            app.frame.hovered = hovered;
        }

        match pick {
            Some(Pick::Open { address, id, keep }) => {
                // A single click previews; a double-click keeps the tab the
                // first click opened, or opens it kept.
                if keep {
                    app.pin_doc(Doc::Tag(id));
                    app.frame.tab_open = crate::app::frame::TabOpen::Keep;
                } else {
                    app.frame.tab_open = crate::app::frame::TabOpen::Preview;
                }
                let map = crate::app::places::here_map(app);
                super::library::open_fields(app, &address, map.as_deref());
            }
            Some(Pick::Beside(id)) => {
                app.open_tag_beside(id);
            }
            // The Tags home at the same tag: its global view.
            Some(Pick::Reveal(address)) => {
                if let Ok(a) = Address::parse(&address) {
                    super::frame::open_in_tags(app, &mut self.library, &a);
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
fn chips(ui: &Ui, app: &mut App, prefix: &str) {
    const GAP: f32 = 4.0;
    let present: HashSet<map::FourCC> = app.tags.tags().iter().map(|t| t.group).collect();
    let held: Vec<&'static map_tags::Class> = CLASSES
        .iter()
        .filter(|c| app.frame.map_tags.classes.contains(c.id) || c.groups.iter().any(|g| present.contains(&map::FourCC(*g))))
        .collect();
    let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    let view = &mut app.frame.map_tags;
    let mut click = None;
    if controls::filter_chip(ui, None, "All", &format!("{prefix}-type-all"), view.classes.is_empty()) {
        click = Some(None);
    }
    for c in held {
        let glyph = theme::type_glyph::tag(c.group());
        let w = controls::filter_chip_width(ui, Some(glyph.0), c.label);
        if ui.item_rect_max()[0] + GAP + w <= right {
            ui.same_line_with_spacing(0.0, GAP);
        }
        if controls::filter_chip(ui, Some(glyph), c.label, &format!("{prefix}-type-{}", c.id), view.classes.contains(c.id)) {
            click = Some(Some(c.id));
        }
    }
    if let Some(id) = click {
        view.toggle(id);
    }
}

/// One group's table: Name, Type and Size, at most eight rows tall before
/// it scrolls, as the Outliner's instance tables are.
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
    theme::table_head(ui, &[2]);
    Some(table)
}
