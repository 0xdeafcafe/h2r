//! The Map home's **Map tags** tool (docs/apps/studio/frame.md, "Map
//! tags"): the tags the open map holds, its scenario among them, by type
//! (each group's header names the type once, over a dense table of name,
//! size and a mark: Edited, a package's, or, in a wide list, **This
//! scenario only**), or as the path, related and similar lists ([`views`]).
//! One row of type chips, the rest in a searchable picker, and the path
//! filter narrow it, Find uses keeps the tags that reach one, and the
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

use dear_imgui_rs::{Condition, ListClipper, TableColumnFlags, TableColumnWidth, TableFlags, TreeNodeFlags, Ui};
use map::TagId;

use super::controls;
use crate::app::graph::Address;
use crate::app::map_tags::{self, Arrange, CLASSES, Group, MapTags};
use crate::app::{App, Doc};
use crate::theme;

mod views;

use views::{Out, RowContext};

/// What the list last grouped, and for what: the document's revision and
/// tag count, the filters, and the Find uses set.
type Listed = ((u64, usize, MapTags), Vec<Group>);

#[derive(Default)]
pub struct SidebarTagsUi {
    converted: super::library::converted::Results,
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
    /// The words in the type picker's search box.
    type_query: String,
    views: views::State,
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

/// A list narrower than this, points, leaves the scope mark to the hover
/// card, so the name has the room.
const SCOPE_AT: f32 = 400.0;

/// The type chips that lead the row, by [`map_tags::Class::id`]; the other
/// chips follow in [`CLASSES`] order.
const LEADING: [&str; 5] = ["weapon", "vehicle", "biped", "bitmap", "model"];

/// The type picker's width, points.
const PICKER_W: f32 = 240.0;

/// The gap between chips, points.
const GAP: f32 = 4.0;

/// What a row asked for, applied once the list is drawn.
enum Pick {
    /// A click (a preview) or a double-click (a kept tab).
    Open { address: String, id: TagId, keep: bool },
    /// Cmd/Ctrl-click: a kept tab beside the front one.
    Beside(TagId),
    Reveal(String),
    /// Alt-click or the row menu: the raw fields, not the tag's editor.
    Fields(String),
    Uses(TagId),
    /// List the neighbors of a tag: **Centre on**, or a row's menu.
    Show(Arrange, tags::repo::TagKey),
}

impl super::Studio {
    /// The Map home's Map tags tool: the map's name and count, then the
    /// list at the height left.
    pub(super) fn map_tags_tool(&mut self, ui: &Ui, app: &mut App) {
        let count = app.tags.tags().len();
        let map = crate::app::places::here_map(app).unwrap_or_default();
        theme::group_header(ui, &format!("Tags in {map}  {}", super::library::grouped(count)));
        self.map_tag_list(ui, app, false);
    }

    /// The Map tags column beside one of the open map's tags on the Bench:
    /// its name and count, a button that hides it (Cmd+L shows it again),
    /// then the list, the tag in front marked.
    pub(super) fn map_tags_column(&mut self, ui: &Ui, app: &mut App) {
        let count = app.tags.tags().len();
        theme::group_header_reserving(ui, &format!("Scenario tags  {}", super::library::grouped(count)), theme::control_h());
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
        theme::search(ui, filter, "Path, type · h1 / h3", &mut app.frame.map_tags.text, width);
        if let Some(game) = super::library::converted::game(&app.frame.map_tags.text) {
            st.release(app);
            let query = app.frame.map_tags.text.clone();
            st.converted.draw(ui, app, &query, game);
            return;
        }
        st.converted = Default::default();
        let arrange_id = if fill { "map-tags-column-view" } else { "sidebar-tags-view" };
        views::switch(ui, &mut app.frame.map_tags, arrange_id);
        chips(ui, app, &mut st.type_query, if fill { "map-tags-column" } else { "sidebar-tags" });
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
            let label = |g: map::FourCC| group_title(&crate::fields::row::kind_name(doc, g), g);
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
        // The tag the path tree reveals and an anchor starts from: the one in
        // front, else the one on the chain, else the one last clicked here.
        let active = match app.front_doc() {
            Some(Doc::Tag(id)) => Some(id),
            _ => None,
        }
        .or_else(|| match &app.frame.chain.current()?.address {
            Address::Tag { key, .. } if key.group.0 != *b"scnr" => {
                app.tags.tags().iter().find(|t| t.group == key.group && t.name == key.path).map(|t| t.id)
            }
            _ => None,
        })
        .or(front)
        .or_else(|| st.views.last.filter(|id| app.tags.tag(*id).is_some()));
        let anchor = if app.frame.map_tags.arrange.anchored() {
            views::settle(&mut app.frame.map_tags, app.tags.tags(), active)
        } else {
            None
        };
        let cx = RowContext {
            index: app.index_now(),
            here: crate::app::places::here_map(app),
            marks: st.package_marks.as_ref().map(|(_, m)| m),
            related,
            placed: &placed,
            front,
            narrow: width < SCOPE_AT,
        };
        let mut out = Out::default();
        let prefix = if fill { "map-tags-column" } else { "sidebar-tags" };

        match app.frame.map_tags.arrange {
            Arrange::Path => st.views.path(ui, app, only.as_ref(), &cx, active, prefix, &mut out),
            Arrange::Related | Arrange::Similar => {
                st.views.neighbors(ui, app, only.as_ref(), &cx, anchor, active, prefix, &mut out);
            }
            Arrange::Type => {
                let Some((_, groups)) = &st.listed else { return };
                if app.frame.map_tags.narrowed() {
                    let shown = groups.iter().map(|g| g.tags.len()).sum();
                    ui.text_disabled(map_tags::count_text(shown, app.tags.tags().len()));
                }
                let filtered = !app.frame.map_tags.text.trim().is_empty();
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
                        let kind = plural_title(&group_title(&crate::fields::row::kind_name(doc, g.group), g.group));
                        let header = format!("{kind}  {}", super::library::grouped(g.tags.len()));
                        let holds_placed = g.tags.iter().any(|&i| placed.contains(&tags[i].id));
                        if filtered || (reveal && holds_placed) {
                            ui.set_next_item_open(true);
                        } else if Some(g.group) == first {
                            ui.set_next_item_open_with_cond(true, Condition::FirstUseEver);
                        }
                        let id = format!("{prefix}-{}", crate::app::kinds::group_id(g.group));
                        let glyph = muted(theme::type_glyph::tag(g.group));
                        let Some(_node) =
                            theme::tree_node_with_glyph(ui, &id, &header, TreeNodeFlags::empty(), Some(glyph))
                        else {
                            continue;
                        };
                        let Some(_table) = table(ui, g.tags.len()) else { continue };
                        for row in ListClipper::new(g.tags.len()).begin(ui).iter() {
                            let t = &tags[g.tags[row]];
                            let (mark, selected) = cx.mark(doc, t);
                            let writable = t.access == crate::app::tag_doc::Access::Edit;
                            let leaf = crate::app::tag_tree::leaf(&t.name);
                            // A converted tag says which game it is from.
                            let label = t.group_label();
                            let suffix = mark.or_else(|| label.split_once('·').map(|(_, game)| game));
                            ui.table_next_row();
                            ui.table_next_column();
                            let clicked = super::outliner::instance_row(
                                ui,
                                &format!("{row_prefix}-{:08x}", t.id.0),
                                leaf,
                                suffix,
                                !writable && mark.is_none(),
                                selected,
                            );
                            cx.gestures(ui, t, "", clicked, &mut out);
                            ui.table_next_column();
                            theme::cell_right_coloured(ui, &map_tags::size_text(t.size), theme::DIM);
                        }
                    }
                };
                theme::panel_body(ui, if fill { "##map-tags-column" } else { "##map-tags-tool" }, body);
            }
        }
        let Out { pick, hovered, hovered_id } = out;
        st.hover = hovered_id;
        if hovered.is_some() {
            app.frame.hovered = hovered;
        }

        match pick {
            Some(Pick::Open { address, id, keep }) => {
                st.views.last = Some(id);
                // A single click previews; a double-click keeps the tab the
                // first click opened, or opens it kept.
                if keep {
                    app.pin_doc(Doc::Tag(id));
                    app.frame.tab_open = crate::app::frame::TabOpen::Keep;
                } else {
                    app.frame.tab_open = crate::app::frame::TabOpen::Preview;
                }
                let map = crate::app::places::here_map(app);
                super::library::open_editor(app, &address, map.as_deref());
            }
            Some(Pick::Fields(address)) => {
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
            Some(Pick::Show(arrange, key)) => {
                views::choose(&mut app.frame.map_tags, arrange);
                app.frame.map_tags.anchor = Some(key);
            }
            None => {}
        }
    }
}

/// Which of the chips of `widths` stand in one row `room` points wide, in
/// order: every chip when they fit; else, leaving `more` points for the
/// picker's button, the ones that are on first, then the others as they
/// come. Each width carries the gap before it.
fn row_chips(widths: &[f32], on: &[bool], room: f32, more: f32) -> Vec<usize> {
    if widths.iter().sum::<f32>() <= room {
        return (0..widths.len()).collect();
    }
    let mut left = room - more;
    let mut shown = Vec::new();
    for wanted in [true, false] {
        for (i, w) in widths.iter().enumerate() {
            if on[i] == wanted && *w <= left {
                left -= w;
                shown.push(i);
            }
        }
    }
    shown.sort_unstable();
    shown
}

/// A tag group's name for its header: the registry's or the kind's word,
/// else (where `name` is only the raw group code) its file kind in words,
/// else the code without padding.
fn group_title(name: &str, group: map::FourCC) -> String {
    if name != tags::defs::fourcc_text(group) {
        return name.to_owned();
    }
    let Some(known) = crate::app::kinds::extension_known(group) else {
        return String::from_utf8_lossy(&group.0).trim().to_owned();
    };
    let mut words = known.replace('_', " ");
    if let Some(first) = words.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    words
}

/// The header's plural; fog has none.
fn plural_title(title: &str) -> String {
    if title.to_ascii_lowercase().ends_with("fog") {
        title.to_owned()
    } else {
        crate::app::kinds::plural_word(title)
    }
}

/// A type glyph toned halfway to the dim ink: the hue still tells the
/// type, and the names stay the brightest thing in the list.
fn muted((shape, colour): (&'static str, [f32; 4])) -> (&'static str, [f32; 4]) {
    (shape, std::array::from_fn(|i| (colour[i] + theme::DIM[i]) * 0.5))
}

/// One row of type chips: All, then as many of the types the map holds (or
/// that are on) as fit, the rest behind a `+N` picker with a search box.
fn chips(ui: &Ui, app: &mut App, query: &mut String, prefix: &str) {
    let present: HashSet<map::FourCC> = app.tags.tags().iter().map(|t| t.group).collect();
    let mut held: Vec<&'static map_tags::Class> = CLASSES
        .iter()
        .filter(|c| app.frame.map_tags.classes.contains(c.id) || c.groups.iter().any(|g| present.contains(&map::FourCC(*g))))
        .collect();
    held.sort_by_key(|c| LEADING.iter().position(|id| *id == c.id).unwrap_or(LEADING.len()));
    let room = ui.content_region_avail()[0];
    let view = &mut app.frame.map_tags;
    let mut click = None;
    let width = |c: &map_tags::Class| {
        let glyph = theme::type_glyph::tag(c.group());
        controls::filter_chip_width(ui, Some(glyph.0), c.label)
    };
    let widths: Vec<f32> = held.iter().map(|c| GAP + width(c)).collect();
    let on: Vec<bool> = held.iter().map(|c| view.classes.contains(c.id)).collect();
    let all = controls::filter_chip_width(ui, None, "All");
    // The picker's button at its longest: text, chevron and padding.
    let more = GAP + ui.calc_text_size("+99 (9 on) ▾")[0] + 16.0;
    let shown = row_chips(&widths, &on, room - all, more);
    if controls::filter_chip(ui, None, "All", &format!("{prefix}-type-all"), view.classes.is_empty()) {
        click = Some(None);
    }
    let chip = |c: &map_tags::Class, id: String, on: bool| {
        controls::filter_chip(ui, Some(muted(theme::type_glyph::tag(c.group()))), c.label, &id, on)
    };
    for &i in &shown {
        let c = held[i];
        ui.same_line_with_spacing(0.0, GAP);
        if chip(c, format!("{prefix}-type-{}", c.id), on[i]) {
            click = Some(Some(c.id));
        }
    }
    let hidden = held.len() - shown.len();
    if hidden > 0 {
        let hidden_on = (0..held.len()).filter(|i| on[*i] && !shown.contains(i)).count();
        let label = match hidden_on {
            0 => format!("+{hidden}"),
            n => format!("+{hidden} ({n} on)"),
        };
        ui.same_line_with_spacing(0.0, GAP);
        if let Some(_popup) = controls::menu(ui, &label, &format!("{prefix}-type-more"), "All tag types") {
            theme::search(ui, &format!("##{prefix}-type-query"), "Find a type", query, PICKER_W);
            let wanted = query.trim().to_ascii_lowercase();
            let mut used = 0.0;
            for (i, c) in held.iter().enumerate() {
                if !c.label.to_ascii_lowercase().contains(&wanted) {
                    continue;
                }
                if used > 0.0 && used + widths[i] <= PICKER_W {
                    ui.same_line_with_spacing(0.0, GAP);
                } else {
                    used = 0.0;
                }
                used += widths[i];
                if chip(c, format!("{prefix}-pick-{}", c.id), on[i]) {
                    click = Some(Some(c.id));
                }
            }
        }
    }
    if let Some(id) = click {
        view.toggle(id);
    }
}

/// One group's table: Name and Size, at most eight rows tall before it
/// scrolls. The group's header names the type.
fn table(ui: &Ui, count: usize) -> Option<impl Drop + '_> {
    let pad = ui.clone_style().cell_padding()[1];
    let height = count.min(8) as f32 * (ui.text_line_height() + 2.0 * pad) + 2.0 * pad;
    let table = ui.begin_table_with_sizing("##sidebar-tags-table", 2, TableFlags::SCROLL_Y, [0.0, height], 0.0)?;
    for (heading, width) in [
        ("Name", TableColumnWidth::Stretch(1.0)),
        ("Size", TableColumnWidth::Fixed(ui.calc_text_size("999.9 KB")[0])),
    ] {
        ui.table_setup_column(heading, TableColumnFlags::NONE, Some(width));
    }
    Some(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_chip_row_keeps_what_is_on_and_leaves_room_for_the_picker() {
        let widths = [60.0; 5];
        let off = [false; 5];
        assert_eq!(row_chips(&widths, &off, 300.0, 40.0), [0, 1, 2, 3, 4]);
        assert_eq!(row_chips(&widths, &off, 170.0, 40.0), [0, 1]);
        // A chip that is on is in the row, still in order.
        assert_eq!(row_chips(&widths, &[false, false, false, false, true], 170.0, 40.0), [0, 4]);
        assert!(row_chips(&widths, &off, 40.0, 40.0).is_empty());
    }

    #[test]
    fn groups_are_named_in_words_not_codes() {
        let title = |code: &[u8; 4]| {
            let group = map::FourCC(*code);
            plural_title(&group_title(&tags::defs::fourcc_text(group), group))
        };
        // `fog ` prints as hex (666f6720) as a raw code.
        assert_eq!(title(b"fog "), "Planar fog");
        assert_eq!(title(b"<fx>"), "Effect collections");
        assert_eq!(title(b"MGS2"), "Light volumes");
        assert_eq!(title(b"zz  "), "zzs");
        assert_eq!(group_title("Bitmap", map::FourCC(*b"bitm")), "Bitmap");
    }
}
