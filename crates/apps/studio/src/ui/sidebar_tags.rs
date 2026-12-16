//! The tag library sidebar's **This scenario** scope (docs/apps/studio/frame.md, "Map
//! tags"): the tags the open map holds, its scenario among them, as one
//! list in one scroll. With nothing narrowing it the list opens on what a
//! person reaches for first, **Recent**, **Edited** and **This level**
//! (the scenario, its structures and skies, then the weapons, vehicles
//! and bipeds), then **All types**, one folded group a tag type; words, a
//! type chip or Find uses list every group with a match ([`by_type`]).
//! The Path, Related and Similar arrangements are [`views`]. One row of
//! type chips, the rest in a searchable picker, and the path filter narrow
//! it, Find uses keeps the tags that reach one, and the tags of the
//! placements selected in the view are marked. The tag under the pointer
//! (else the one being edited) shows its relations: the rows that use it
//! and the rows it uses are marked, and its placements are outlined in the
//! viewport. A click opens the tag in the preview tab (the next click
//! replaces it); **Open in a tab** and Cmd/Ctrl-click give it a tab of its own, and a row drags to a reference field, the
//! viewport or a palette. The state is `app.frame.map_tags`
//! (`app::map_tags`), which `chain.layout` sets too.
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, StyleVar, Ui};
use map::TagId;

use super::controls::{self, drawer};
use crate::app::graph::Address;
use crate::app::map_tags::{self, Arrange, CLASSES, Group, MapTags};
use crate::app::tag_doc::{Access, TagEntry};
use crate::app::{Action, App, Doc, NavAction, TagAction, TagDoc};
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
    /// The relations of the tag in focus (the hovered row, else the tag
    /// being edited), by document revision.
    related: Option<((u64, TagId), Related)>,
    /// The tag whose placements the viewport outlines for the list.
    outlined: Option<TagId>,
    /// The words in the type picker's search box.
    type_query: String,
    by_type: ByType,
    edit: Edit,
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

/// A list narrower than this, points, leaves the scope mark to the hover
/// card, so the name has the room.
const SCOPE_AT: f32 = 400.0;

/// The type chips that lead the row, by [`map_tags::Class::id`]; the other
/// chips follow in [`CLASSES`] order.
const LEADING: [&str; 5] = ["weapon", "vehicle", "biped", "bitmap", "model"];

/// The type picker's width, points.
const PICKER_W: f32 = 240.0;

/// The gap between chips, points: the drawer kit's.
const GAP: f32 = drawer::GAP;

/// The groups whose tags **This level** lists one by one: the scenario,
/// its structures and its skies.
const LEVEL_TAGS: [[u8; 4]; 3] = [*b"scnr", *b"sbsp", *b"sky "];

/// The groups **This level** folds after them: the sandbox a level is
/// played with.
const LEVEL_GROUPS: [[u8; 4]; 3] = [*b"weap", *b"vehi", *b"bipd"];

/// The most tags **Recent** lists.
const RECENT: usize = 5;

/// The editor's share of the tool's height under the list.
const EDIT_SHARE: f32 = 0.6;

/// What a row asked for, applied once the list is drawn.
enum Pick {
    /// A click: the tag's fields under the list, beside the World.
    Edit(TagId),
    /// **Open in a tab** (the row's menu, the editor's head): the tag's
    /// whole editor in a kept tab.
    Tab { address: String, id: TagId },
    /// Cmd/Ctrl-click: a kept tab beside the front one.
    Beside(TagId),
    Reveal(String),
    Uses(TagId),
    /// List the neighbors of a tag: **Centre on**, or a row's menu.
    Show(Arrange, tags::repo::TagKey),
}

impl super::Studio {
    /// The Map home's Scenario tags tool: the map's name and count, the
    /// search, the arrangement and the type chips, then the list and,
    /// while a tag is being edited, its fields under it.
    pub(super) fn map_tags_tool(&mut self, ui: &Ui, app: &mut App) {
        let count = app.tags.tags().len();
        let map = crate::app::places::here_map(app).unwrap_or_default();
        drawer::section_note(ui, &map, None, &format!("{} tags", super::library::grouped(count)));
        self.map_tag_list(ui, app);
    }

    /// The controls, the list at the height left, and the editor.
    fn map_tag_list(&mut self, ui: &Ui, app: &mut App) {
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
        if st.edit.tag.is_some_and(|id| app.tags.tag(id).is_none()) {
            st.edit.close();
        }

        let width = ui.content_region_avail()[0];
        theme::search(ui, "##sidebar-tags-filter", "Path, type · h1 / h3", &mut app.frame.map_tags.text, width);
        if let Some(game) = super::library::converted::game(&app.frame.map_tags.text) {
            st.release(app);
            let query = app.frame.map_tags.text.clone();
            st.converted.draw(ui, app, &query, game);
            return;
        }
        st.converted = Default::default();
        views::switch(ui, &mut app.frame.map_tags, "sidebar-tags-view");
        chips(ui, app, &mut st.type_query, "sidebar-tags");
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

        // The tag being edited under the list is its selected row.
        let front = st.edit.tag;
        // Relations: the row under the pointer, else the tag being edited.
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
        // front, else the one on the chain, else the one being edited, else
        // the one last clicked here.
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
        let prefix = "sidebar-tags";
        // The editor's room under the list.
        let reserve = if front.is_some() { (ui.content_region_avail()[1] * EDIT_SHARE).round() } else { 0.0 };

        match app.frame.map_tags.arrange {
            Arrange::Path => st.views.path(ui, app, only.as_ref(), &cx, active, prefix, reserve, &mut out),
            Arrange::Related | Arrange::Similar => {
                st.views.neighbors(ui, app, only.as_ref(), &cx, anchor, active, prefix, reserve, &mut out);
            }
            Arrange::Type => {
                let Some((_, groups)) = &st.listed else { return };
                if app.frame.map_tags.narrowed() {
                    let shown = groups.iter().map(|g| g.tags.len()).sum();
                    ui.text_disabled(map_tags::count_text(shown, app.tags.tags().len()));
                }
                let recent = app.saved_tags(true);
                by_type(ui, app, groups, &recent, &mut st.by_type, &cx, reveal, reserve, &mut out);
            }
        }
        let Out { pick, hovered, hovered_id } = out;
        st.hover = hovered_id;
        if hovered.is_some() {
            app.frame.hovered = hovered;
        }
        let pick = pick.or(edit_pane(ui, app, &mut st.edit));

        match pick {
            Some(Pick::Edit(id)) => {
                st.views.last = Some(id);
                // The open map's selected tag, kept among the recent ones.
                app.dispatch(Action::InspectorTag(TagAction::Select(id)));
                // A click opens the tag in the preview tab: the next click
                // replaces it; Enter, a double-click or an edit keeps it.
                if let Some(address) = app.tags.tag(id).map(views::address_of) {
                    app.frame.tab_open = crate::app::frame::TabOpen::Preview;
                    let map = crate::app::places::here_map(app);
                    super::library::open_editor(app, &address, map.as_deref());
                }
            }
            Some(Pick::Tab { address, id }) => {
                st.views.last = Some(id);
                app.pin_doc(Doc::Tag(id));
                app.frame.tab_open = crate::app::frame::TabOpen::Keep;
                let map = crate::app::places::here_map(app);
                super::library::open_editor(app, &address, map.as_deref());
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

/// The Type arrangement's state: the groups opened, and while words filter
/// (which open every group with a match) the ones shut.
#[derive(Default)]
struct ByType {
    open: HashSet<map::FourCC>,
    shut: HashSet<map::FourCC>,
    shut_for: String,
    /// The tags changed in this session, by document revision.
    edited: Option<(u64, Vec<TagId>)>,
}

/// Where a tag row stands, for its id and its look.
#[derive(Clone, Copy)]
enum Place {
    /// In its group's fold: no glyph, the group's header names the type.
    Group,
    /// In a section of mixed types, named for the row's id: with its glyph.
    Mixed(&'static str),
}

/// One line of the Type list. Every line is [`theme::row_h`] high, so one
/// clipper draws the whole list in one scroll.
enum Line<'a> {
    Head(&'static str, Option<usize>),
    Group(&'a Group, bool),
    Tag(&'a TagEntry, Place),
}

/// The Type list's lines: with nothing narrowing it, **Recent**, **Edited**
/// and **This level** over **All types**; else every group with a match.
fn lines<'a>(
    doc: &'a TagDoc,
    groups: &'a [Group],
    recent: &[TagId],
    edited: &[TagId],
    narrowed: bool,
    open: impl Fn(&Group) -> bool,
) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    let fold = move |lines: &mut Vec<Line<'a>>, g: &'a Group| {
        let open = open(g);
        lines.push(Line::Group(g, open));
        if open {
            lines.extend(g.tags.iter().filter_map(|&i| doc.tags().get(i)).map(|t| Line::Tag(t, Place::Group)));
        }
    };
    if narrowed {
        for g in groups {
            fold(&mut lines, g);
        }
        return lines;
    }
    let tags = move |ids: &[TagId]| -> Vec<&'a TagEntry> { ids.iter().filter_map(|id| doc.tag(*id)).collect() };
    let recent = tags(&recent[..recent.len().min(RECENT)]);
    if !recent.is_empty() {
        lines.push(Line::Head("Recent", None));
        lines.extend(recent.into_iter().map(|t| Line::Tag(t, Place::Mixed("recent"))));
    }
    let edited = tags(edited);
    if !edited.is_empty() {
        lines.push(Line::Head("Edited", Some(edited.len())));
        lines.extend(edited.into_iter().map(|t| Line::Tag(t, Place::Mixed("edited"))));
    }
    let find = move |code: &[u8; 4]| groups.iter().find(|g| g.group.0 == *code);
    let level: Vec<&Group> = LEVEL_TAGS.iter().filter_map(|c| find(c)).collect();
    let sandbox: Vec<&Group> = LEVEL_GROUPS.iter().filter_map(|c| find(c)).collect();
    if !level.is_empty() || !sandbox.is_empty() {
        lines.push(Line::Head("This level", None));
        for g in level {
            lines.extend(g.tags.iter().filter_map(|&i| doc.tags().get(i)).map(|t| Line::Tag(t, Place::Mixed("tag"))));
        }
        for g in sandbox {
            fold(&mut lines, g);
        }
    }
    let rest: Vec<&Group> =
        groups.iter().filter(|g| !LEVEL_TAGS.contains(&g.group.0) && !LEVEL_GROUPS.contains(&g.group.0)).collect();
    if !rest.is_empty() {
        lines.push(Line::Head("All types", Some(rest.len())));
        for g in rest {
            fold(&mut lines, g);
        }
    }
    lines
}

/// A row's mark in its tone: a relation in the accent, an edit in the
/// warning ink, the rest faint.
fn mark_ink(mark: &str) -> [f32; 4] {
    match mark {
        "uses it" | "used by it" => theme::ACCENT,
        "Edited" => theme::WARN,
        _ => theme::FAINT,
    }
}

/// A byte total as a size: the list's own words up to 4 GB.
fn total_text(bytes: u64) -> String {
    match u32::try_from(bytes) {
        Ok(b) => map_tags::size_text(b),
        Err(_) => format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0)),
    }
}

/// The Type arrangement: every line in one scroll, `reserve` points left
/// under it for the editor. A group's header carries its chevron, type
/// glyph, plural name, count and total size; its rows are in by one glyph
/// column, their names under the group's name, each size in the column of
/// the group's total.
#[allow(clippy::too_many_arguments)]
fn by_type(
    ui: &Ui,
    app: &App,
    groups: &[Group],
    recent: &[TagId],
    st: &mut ByType,
    cx: &RowContext<'_>,
    reveal: bool,
    reserve: f32,
    out: &mut Out,
) {
    let doc = &app.tags;
    let view = &app.frame.map_tags;
    let filtered = !view.text.trim().is_empty();
    let narrowed = view.narrowed();
    // A new filter opens every match again.
    if st.shut_for != view.text {
        st.shut.clear();
        st.shut_for.clone_from(&view.text);
    }
    // A new selection in the view opens the groups of its tags.
    if reveal {
        for g in groups.iter().filter(|g| g.tags.iter().any(|&i| doc.tags().get(i).is_some_and(|t| cx.placed.contains(&t.id)))) {
            st.open.insert(g.group);
            st.shut.remove(&g.group);
        }
    }
    if st.edited.as_ref().is_none_or(|(rev, _)| *rev != doc.rev()) {
        let changed = doc.tags().iter().filter(|t| doc.is_changed(t.id)).map(|t| t.id).collect();
        st.edited = Some((doc.rev(), changed));
    }
    let edited = st.edited.as_ref().map(|(_, e)| e.as_slice()).unwrap_or_default();
    let one = groups.len() == 1;
    let open = |g: &Group| {
        if filtered {
            !st.shut.contains(&g.group)
        } else {
            one || st.open.contains(&g.group)
        }
    };
    let lines = lines(doc, groups, recent, edited, narrowed, open);
    let mut toggle = None;
    let inset = controls::row_inset();
    theme::panel_body_above(ui, "##map-tags-tool", reserve, || {
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([ui.clone_style().item_spacing()[0], 0.0]));
        if lines.is_empty() {
            ui.text_disabled(if doc.tags().is_empty() { "No tags" } else { "No tags match" });
            return;
        }
        for i in ListClipper::new(lines.len()).begin(ui).iter() {
            match &lines[i] {
                Line::Head(title, count) => {
                    ui.indent_by(inset);
                    drawer::section(ui, title, *count);
                    ui.unindent_by(inset);
                }
                Line::Group(g, open) => {
                    let kind = plural_title(&group_title(&crate::fields::row::kind_name(doc, g.group), g.group));
                    let count = super::library::grouped(g.tags.len());
                    let bytes: u64 = g.tags.iter().filter_map(|&i| doc.tags().get(i)).map(|t| u64::from(t.size)).sum();
                    let total = total_text(bytes);
                    let id = format!("{kind}###sidebar-tags-{}", crate::app::kinds::group_id(g.group));
                    let (shape, tone) = muted(theme::type_glyph::tag(g.group));
                    let hit = drawer::Row::new(&id, &kind)
                        .fold(*open)
                        .glyph(shape, tone)
                        .note(&count, theme::FAINT)
                        .meta(&total, theme::FAINT)
                        .draw(ui);
                    if hit.clicked {
                        toggle = Some(g.group);
                    }
                }
                Line::Tag(t, place) => {
                    let (mark, selected) = cx.mark(doc, t);
                    let writable = t.access == Access::Edit;
                    let leaf = crate::app::tag_tree::leaf(&t.name);
                    // A converted tag says which game it is from.
                    let label = t.group_label();
                    let note = mark.or_else(|| label.split_once('·').map(|(_, game)| game.trim()));
                    let size = map_tags::size_text(t.size);
                    let id = match place {
                        Place::Group => format!("{leaf}###sidebar-tag-{:08x}", t.id.0),
                        Place::Mixed(section) => format!("{leaf}###sidebar-{section}-{:08x}", t.id.0),
                    };
                    let mut row = drawer::Row::new(&id, leaf)
                        .ink(if writable || mark.is_some() { theme::TEXT } else { theme::DIM })
                        .meta(&size, theme::FAINT)
                        .selected(selected)
                        // The hover card has the whole path.
                        .tip("");
                    if let Some(note) = note {
                        row = row.note(note, mark_ink(note));
                    }
                    row = match place {
                        Place::Group => row.indent(2),
                        Place::Mixed(_) => {
                            let (shape, tone) = muted(theme::type_glyph::tag(t.group));
                            row.indent(1).glyph(shape, tone)
                        }
                    };
                    let hit = row.draw(ui);
                    cx.gestures(ui, t, "", hit.clicked, out);
                }
            }
        }
    });
    if let Some(group) = toggle {
        let set = if filtered { &mut st.shut } else { &mut st.open };
        if !set.remove(&group) {
            set.insert(group);
        }
    }
}

/// The tag edited under the list, beside the World.
#[derive(Default)]
struct Edit {
    tag: Option<TagId>,
    /// The tags a reference's **Open** left, for Back.
    trail: Vec<TagId>,
    panel: crate::fields::PanelState,
    /// The document the panel's state was drawn for.
    panel_for: Option<u64>,
}

impl Edit {
    /// Edit `id`, picked in the list.
    fn open(&mut self, id: TagId) {
        if self.tag != Some(id) {
            self.trail.clear();
        }
        self.tag = Some(id);
    }

    /// Follow a reference to `id`; Back returns.
    fn hop(&mut self, id: TagId) {
        if let Some(now) = self.tag.filter(|now| *now != id) {
            self.trail.push(now);
        }
        self.tag = Some(id);
    }

    fn close(&mut self) {
        self.tag = None;
        self.trail.clear();
    }
}

/// The tag a field panel's command goes to when it opens a tag (a
/// reference's **Open**): the editor follows it in place, no tab opens.
fn hop_target(app: &App, action: &Action) -> Option<TagId> {
    use crate::app::shell::Dest;
    let id = match action {
        Action::Tag(TagAction::Select(id)) | Action::InspectorTag(TagAction::Select(id)) => Some(*id),
        Action::Navigate(NavAction::Go { tag, .. } | NavAction::Follow { tag, .. }) => Some(*tag),
        Action::Go(Dest::Doc(Doc::Tag(id))) => Some(*id),
        Action::Go(Dest::Key(key)) => match Address::parse(key).ok()? {
            Address::Tag { key, .. } => {
                app.tags.tags().iter().find(|t| t.group == key.group && t.name == key.path).map(|t| t.id)
            }
            _ => None,
        },
        _ => None,
    };
    id.filter(|id| app.tags.tag(*id).is_some())
}

/// The editor under the list: a rule, then a head with Back (after a
/// reference was followed), the type glyph and name, **Open in a tab** and
/// Close, a faint line of type, size and path, then the tag's fields in a
/// scroll of their own. Every edit goes to the open map's document as the
/// inspector's do (`Action::InspectorTag`), so the World shows it live.
fn edit_pane(ui: &Ui, app: &mut App, ed: &mut Edit) -> Option<Pick> {
    let id = ed.tag?;
    let Some(t) = app.tags.tag(id).cloned() else {
        ed.close();
        return None;
    };
    if ed.panel_for != app.tags.for_rev {
        ed.panel_for = app.tags.for_rev;
        ed.panel = crate::fields::PanelState::default();
    }
    let mut pick = None;
    let h = theme::control_h();
    {
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0].max(1.0);
        let y = y.round() + 0.5;
        theme::paint().add_line([x, y], [x + w, y], theme::RULE).build();
        ui.dummy([w, 1.0]);
    }
    let mut back = false;
    if !ed.trail.is_empty() {
        back = theme::chevron_button(ui, "sidebar-tag-edit-back", "Back to the tag this one was opened from", theme::Chevron::Left);
        ui.same_line_with_spacing(0.0, GAP);
    }
    let [x, y] = ui.cursor_screen_pos();
    let room = (ui.content_region_avail()[0] - 2.0 * (h + GAP)).max(1.0);
    ui.dummy([room, h]);
    {
        let dl = theme::paint();
        let ty = (y + (h - ui.text_line_height()) * 0.5).round();
        let (shape, tone) = theme::type_glyph::tag(t.group);
        let gw = ui.calc_text_size(shape)[0];
        dl.add_text([x, ty], tone, shape);
        let left = x + gw.max(16.0) + GAP;
        let _medium = theme::push_medium(ui);
        let name = theme::fit(ui, crate::app::tag_tree::leaf(&t.name), (x + room - left).max(0.0));
        dl.add_text([left, ty], theme::TEXT, &name);
    }
    ui.same_line_with_spacing(0.0, GAP);
    if theme::icon_button(ui, theme::icon::MAXIMIZE, "sidebar-tag-edit-tab", "Open in a tab: the tag's whole editor", false) {
        pick = Some(Pick::Tab { address: views::address_of(&t), id });
    }
    ui.same_line_with_spacing(0.0, GAP);
    if theme::icon_button(ui, theme::icon::CLOSE, "sidebar-tag-edit-close", "Close the editor", false) {
        ed.close();
        return pick;
    }
    let detail = format!("{} · {} · {}", t.group_label(), map_tags::size_text(t.size), t.name);
    controls::readout(ui, &theme::fit_middle(ui, &detail, ui.content_region_avail()[0]), Some(theme::FAINT));
    match t.access {
        Access::Edit => {}
        Access::Read(why) | Access::None(why) => controls::note(ui, why, Some(theme::WARN)),
    }

    let mut actions = Vec::new();
    ed.panel.follow(app);
    {
        let doc = &app.tags;
        let panel = &mut ed.panel;
        theme::panel_body(ui, "##map-tags-form", || crate::fields::panel(ui, doc, id, &[], panel, &mut actions));
    }
    ed.panel.store(app);
    for action in actions {
        match hop_target(app, &action) {
            Some(next) => ed.hop(next),
            None => app.dispatch(super::inspector::tag_action(action)),
        }
    }
    if back && let Some(prev) = ed.trail.pop() {
        ed.tag = Some(prev);
    }
    pick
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
    let more = GAP + controls::menu_width(ui, "+99 (9 on)");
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
