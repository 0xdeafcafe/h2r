//! The Tag Explorer's level scope (docs/apps/studio/frame.md, "Map tags"):
//! the tags the open map holds, its scenario among them, as one list in one
//! scroll. With nothing narrowing it the list opens on what a person
//! reaches for first, **Recent**, **Edited** and **This level** (the
//! scenario, its structures and skies, then the weapons, vehicles and
//! bipeds), then **All types**, one folded group a class; words, a class or
//! Find uses list every group with a match ([`by_type`]). The By folder,
//! Related and Similar arrangements are [`views`]. The arrangement and the
//! classes are picked in the filter's menu ([`filters`]), Find uses keeps
//! the tags that reach one, and the tags of the placements selected in the
//! view are marked. The tag under the pointer shows its relations: the rows
//! that use it and the rows it uses say so, and its placements are outlined
//! in the viewport. A click opens the tag in the preview tab (the next click
//! replaces it); **Open in a tab** and Cmd/Ctrl-click give it a tab of its
//! own, and a row drags to a reference field, the viewport or a palette. The
//! state is `app.frame.map_tags` (`app::map_tags`), which `chain.layout`
//! sets too.
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{ListClipper, Ui};
use map::TagId;

use super::kit::feedback;
use super::kit::icon::Icon;
use super::kit::menu::{self, MenuRow};
use super::kit::row::Row;
use super::kit::tokens::size;
use super::kit::touch::scroll;
use super::tag_explorer::{self, Ask};
use super::tags::class;
use crate::app::graph::Address;
use crate::app::map_tags::{self, Arrange, CLASSES, Group, MapTags};
use crate::app::tag_doc::TagEntry;
use crate::app::{Action, App, Doc, TagAction, TagDoc};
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
    by_type: ByType,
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

    /// The tag in front, else the one on the chain, else the one last
    /// clicked here.
    fn active(&self, app: &App) -> Option<TagId> {
        match app.front_doc() {
            Some(Doc::Tag(id)) => Some(id),
            _ => None,
        }
        .or_else(|| match &app.frame.chain.current()?.address {
            Address::Tag { key, .. } if key.group.0 != *b"scnr" => {
                app.tags.tags().iter().find(|t| t.group == key.group && t.name == key.path).map(|t| t.id)
            }
            _ => None,
        })
        .or_else(|| self.views.last.filter(|id| app.tags.tag(*id).is_some()))
    }
}

/// The classes that lead the menu, by [`map_tags::Class::id`]; the others
/// follow in [`CLASSES`] order.
const LEADING: [&str; 5] = ["weapon", "vehicle", "biped", "bitmap", "model"];

/// The groups whose tags **This level** lists one by one: the scenario,
/// its structures and its skies.
const LEVEL_TAGS: [[u8; 4]; 3] = [*b"scnr", *b"sbsp", *b"sky "];

/// The groups **This level** folds after them: the sandbox a level is
/// played with.
const LEVEL_GROUPS: [[u8; 4]; 3] = [*b"weap", *b"vehi", *b"bipd"];

/// The most tags **Recent** lists.
const RECENT: usize = 5;

/// What a row asked for, applied once the list is drawn.
enum Pick {
    /// A click: the tag in the preview tab.
    Edit(TagId),
    /// **Open in a tab** (the row's menu): the tag's whole editor in a kept tab.
    Tab { address: String, id: TagId },
    /// Cmd/Ctrl-click: a kept tab beside the front one.
    Beside(TagId),
    Reveal(String),
    Uses(TagId),
    /// List the neighbors of a tag: **Centre on**, or a row's menu.
    Show(Arrange, tags::repo::TagKey),
}

impl super::Studio {
    /// The open level's tags under the pane's title, `foot` left under
    /// them. `changed` is how many tags are changed.
    pub(super) fn map_tags_tool(&mut self, ui: &Ui, app: &mut App, changed: usize, foot: f32) {
        app.sync_tags();
        let st = &mut self.sidebar_tags;
        // A Find uses tag the document no longer has lists every tag again.
        if let Some(id) = app.frame.map_tags.uses_of
            && app.tags.tag(id).is_none()
        {
            app.frame.map_tags.uses_of = None;
            app.set_highlighted_uses(Vec::new());
        }
        let active = st.active(app);
        let narrowed = !app.frame.map_tags.classes.is_empty() || app.frame.map_tags.uses_of.is_some();
        let reveal = active.is_none().then_some("Open or pick a tag first");
        let ask = tag_explorer::tools(ui, narrowed, reveal, |ui| filters(ui, app));
        match ask {
            Some(Ask::All) => show_all(app),
            Some(Ask::Refresh) => {
                (st.listed, st.uses, st.related, st.package_marks) = (None, None, None, None);
                st.views.forget();
            }
            Some(Ask::Reveal) => {
                app.frame.map_tags.text.clear();
                views::choose(&mut app.frame.map_tags, Arrange::Path);
                if let Some(t) = active.and_then(|id| app.tags.tag(id)) {
                    st.views.reveal(t);
                }
            }
            Some(Ask::New) => {
                if let Some(map) = crate::app::places::here_map(app) {
                    let of = active.and_then(|id| app.tags.tag(id)).map(views::address_of);
                    let context = of.map(|a| crate::app::assets::NewTagContext::of_tag(&a)).unwrap_or_default();
                    super::new_tag::open_with(app, crate::app::assets::NewTagScope::Map(map), context);
                }
            }
            None => {}
        }
        // Cmd+L and Cmd+F in the sidebar take this filter.
        let focus = std::mem::take(&mut app.frame.library.focus);
        tag_explorer::search(ui, "sidebar-tags-filter", &mut app.frame.map_tags.text, focus);
        if let Some(game) = super::library::converted::game(&app.frame.map_tags.text) {
            st.release(app);
            let query = app.frame.map_tags.text.clone();
            let height = tag_explorer::list_height(ui, foot);
            theme::inset_pane(ui, "##tag-converted", [0.0, height], || st.converted.draw(ui, app, &query, game));
            return;
        }
        st.converted = Default::default();
        tag_explorer::scopes(ui, app, changed);
        self.map_tag_list(ui, app, foot);
    }

    /// The list at the height left.
    fn map_tag_list(&mut self, ui: &Ui, app: &mut App, foot: f32) {
        let nothing = match (&app.tags.error, app.tags.is_open()) {
            (Some(error), _) => Some(("The level's tags cannot be read", error.clone())),
            (None, false) => Some(("No level is open", "Open one to list its tags".to_owned())),
            (None, true) => None,
        };
        if let Some((words, hint)) = nothing {
            let area = [ui.content_region_avail()[0], tag_explorer::list_height(ui, foot)];
            feedback::empty(ui, "sidebar-tags-empty", Icon::Level, words, &hint, None, area);
            return;
        }
        let st = &mut self.sidebar_tags;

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

        // Relations: the row under the pointer.
        let focus = st.hover.take().filter(|id| app.tags.tag(*id).is_some());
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
        // The tag the path tree reveals and an anchor starts from.
        let active = st.active(app);
        let anchor = if app.frame.map_tags.arrange.anchored() {
            views::settle(&mut app.frame.map_tags, app.tags.tags(), active)
        } else {
            None
        };
        if app.frame.map_tags.narrowed() {
            let shown = st.listed.as_ref().map_or(0, |(_, groups)| groups.iter().map(|g| g.tags.len()).sum());
            let mut told = map_tags::count_text(shown, app.tags.tags().len());
            if let Some(of) = app.frame.map_tags.uses_of.and_then(|id| app.tags.tag(id)) {
                told = format!("{told} use {}", crate::app::tag_tree::leaf(&of.name));
            }
            if tag_explorer::narrowed(ui, &told) {
                show_all(app);
            }
        }
        let cx = RowContext {
            index: app.index_now(),
            here: crate::app::places::here_map(app),
            marks: st.package_marks.as_ref().map(|(_, m)| m),
            related,
            placed: &placed,
            front: active,
            focused: app.frame.library.inside,
        };
        let mut out = Out::default();
        match app.frame.map_tags.arrange {
            Arrange::Path => st.views.path(ui, app, only.as_ref(), &cx, active, foot, &mut out),
            Arrange::Related | Arrange::Similar => {
                st.views.neighbors(ui, app, only.as_ref(), &cx, anchor, active, foot, &mut out);
            }
            Arrange::Type => {
                let Some((_, groups)) = &st.listed else { return };
                let recent = app.saved_tags(true);
                by_type(ui, app, groups, &recent, &mut st.by_type, &cx, reveal, foot, &mut out);
            }
        }
        let Out { pick, hovered, hovered_id } = out;
        st.hover = hovered_id;
        if hovered.is_some() {
            app.frame.hovered = hovered;
        }

        match pick {
            Some(Pick::Edit(id)) => {
                st.views.last = Some(id);
                // The open map's selected tag, kept among the recent ones.
                app.dispatch(Action::InspectorTag(TagAction::Select(id)));
                // A click opens the tag in the preview tab: the next click
                // replaces it; Enter, a double-click or an edit keeps it.
                if let Some(address) = app.tags.tag(id).map(views::address_of) {
                    let map = crate::app::places::here_map(app);
                    super::library::pick_tag(app, &address, map.as_deref(), Some(id), false, ui.io().key_alt());
                }
            }
            Some(Pick::Tab { address, id }) => {
                st.views.last = Some(id);
                let map = crate::app::places::here_map(app);
                super::library::pick_tag(app, &address, map.as_deref(), Some(id), true, ui.io().key_alt());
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
    /// In its class's fold.
    Group,
    /// In a section of mixed classes, named for the row's id.
    Mixed(&'static str),
}

/// One line of the Type list. Every line is as high as a row, so one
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

/// A byte total as a size: the list's own words up to 4 GB.
fn total_text(bytes: u64) -> String {
    match u32::try_from(bytes) {
        Ok(b) => map_tags::size_text(b),
        Err(_) => format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0)),
    }
}

/// The Type arrangement: every line in one scroll, `foot` points left
/// under it. A class's header has its arrow, icon, plural name and count,
/// its code and total size in the tooltip; its rows stand a level in, each
/// with its size. A row of the mixed sections has its class's code.
#[allow(clippy::too_many_arguments)]
fn by_type(
    ui: &Ui,
    app: &App,
    groups: &[Group],
    recent: &[TagId],
    st: &mut ByType,
    cx: &RowContext<'_>,
    reveal: bool,
    foot: f32,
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
    scroll(ui, "##map-tags-tool", [0.0, tag_explorer::list_height(ui, foot)], || {
        if lines.is_empty() {
            tag_explorer::heading(ui, if doc.tags().is_empty() { "No tags" } else { "No tags match" });
            return;
        }
        for i in ListClipper::new(lines.len()).items_height(size::ROW).begin(ui).iter() {
            match &lines[i] {
                Line::Head(title, None) => tag_explorer::heading(ui, title),
                Line::Head(title, Some(count)) => tag_explorer::heading(ui, &format!("{title}  {}", super::library::grouped(*count))),
                Line::Group(g, open) => {
                    let title = group_title(&crate::fields::row::kind_name(doc, g.group), g.group);
                    let kind = plural_title(&title);
                    let code = crate::app::kinds::group_code_text(g.group);
                    let count = super::library::grouped(g.tags.len());
                    let bytes: u64 = g.tags.iter().filter_map(|&i| doc.tags().get(i)).map(|t| u64::from(t.size)).sum();
                    let does = format!("{code}, {}", total_text(bytes));
                    let id = format!("sidebar-tags-{code}");
                    let hit = Row::new(&id, &kind).icon(class::icon(g.group)).tree(0, Some(*open)).note(&count).does(&does).show(ui);
                    if hit.clicked || hit.fold.is_some() {
                        toggle = Some(g.group);
                    }
                }
                Line::Tag(t, place) => {
                    let (depth, id, rest) = match place {
                        Place::Group => (1, format!("sidebar-tag-{:08x}", t.id.0), map_tags::size_text(t.size)),
                        Place::Mixed(section) => (0, format!("sidebar-{section}-{:08x}", t.id.0), crate::app::kinds::group_code_text(t.group)),
                    };
                    cx.row(ui, doc, t, &id, depth, &rest, "", out);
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

/// A tag group's name for its header: the registry's title or the group
/// table's word, else its lower-case code.
fn group_title(name: &str, group: map::FourCC) -> String {
    if name != tags::defs::fourcc_text(group) {
        return name.to_owned();
    }
    crate::app::kinds::group_label(group)
}

/// The header's plural; fog has none.
fn plural_title(title: &str) -> String {
    if title.to_ascii_lowercase().ends_with("fog") {
        title.to_owned()
    } else {
        crate::app::kinds::plural_word(title)
    }
}

/// Every tag of the level again: the words, the classes and Find uses go.
fn show_all(app: &mut App) {
    app.frame.map_tags.text.clear();
    app.frame.map_tags.classes.clear();
    if app.frame.map_tags.uses_of.take().is_some() {
        app.set_highlighted_uses(Vec::new());
    }
}

/// The rows of the filter's menu: how the tags are arranged, then the
/// classes the level holds (or that are on), any number of them on.
fn filters(ui: &Ui, app: &mut App) {
    menu::group(ui, "Arrange");
    for (i, arrange) in Arrange::ALL.into_iter().enumerate() {
        let (words, does) = match arrange {
            Arrange::Type => ("By class", "The tags under their classes, what a level is made of first"),
            Arrange::Path => ("By folder", "The tags in the folders of their paths"),
            Arrange::Related => ("Related", "What the open tag uses, and what uses it"),
            Arrange::Similar => ("Similar", "Tags of its class that resemble the open one"),
        };
        let on = app.frame.map_tags.arrange == arrange;
        if MenuRow::new(&format!("sidebar-tags-view-{i}"), words).does(does).radio(on).show(ui) {
            views::choose(&mut app.frame.map_tags, arrange);
        }
    }
    menu::rule(ui);
    menu::group(ui, "Classes");
    let present: HashSet<map::FourCC> = app.tags.tags().iter().map(|t| t.group).collect();
    let view = &mut app.frame.map_tags;
    if MenuRow::new("sidebar-tags-type-all", "All classes").does("Lists every tag").radio(view.classes.is_empty()).show(ui) {
        view.toggle(None);
    }
    for c in held(view, &present) {
        let on = view.classes.contains(c.id);
        let id = format!("sidebar-tags-type-{}", c.id);
        let row = MenuRow::new(&id, c.label).does("Lists these, with the others that are on").icon(class::icon(c.group()));
        if row.check(on).show(ui) {
            view.toggle(Some(c.id));
        }
    }
}

/// The classes the menu offers: those of the groups `present` and those
/// that are on, the ones a level is played with first.
fn held(view: &MapTags, present: &HashSet<map::FourCC>) -> Vec<&'static map_tags::Class> {
    let mut held: Vec<&'static map_tags::Class> = CLASSES
        .iter()
        .filter(|c| view.classes.contains(c.id) || c.groups.iter().any(|g| present.contains(&map::FourCC(*g))))
        .collect();
    held.sort_by_key(|c| LEADING.iter().position(|id| *id == c.id).unwrap_or(LEADING.len()));
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_doc::Access;

    #[test]
    fn the_menu_offers_the_classes_the_level_holds_and_those_that_are_on() {
        let present = [*b"bitm", *b"weap", *b"zzzz"].map(map::FourCC).into_iter().collect();
        let ids = |view: &MapTags| held(view, &present).iter().map(|c| c.id).collect::<Vec<_>>();
        let mut view = MapTags::default();
        assert_eq!(ids(&view), ["weapon", "bitmap"]);
        view.toggle(Some("sound"));
        assert_eq!(ids(&view), ["weapon", "bitmap", "sound"]);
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
        assert_eq!(title(b"BIPD"), "Bipeds");
        assert_eq!(title(b"bsdt"), "Breakable surfaces");
    }

    #[test]
    fn by_type_groups_bipd_bipd_and_trailing_space_under_one_header() {
        let entry = |id: u32, code: &[u8; 4], name: &str| TagEntry {
            id: TagId(id),
            group: map::FourCC(*code),
            name: name.into(),
            address: 0,
            size: 16,
            access: Access::Edit,
            bsp: None,
            elsewhere: None,
            format: Default::default(),
        };
        let tags = [
            entry(1, b"BIPD", "characters\\elite"),
            entry(2, b"bipd", "characters\\grunt"),
            entry(3, b"bipd", "characters\\marine"),
            entry(4, b"zz  ", "misc\\thing"),
        ];
        // A trailing space past four bytes in a stored string is trimmed.
        assert_eq!(crate::app::kinds::normalise_group("bipd "), "bipd");
        let label = |g: map::FourCC| group_title(&tags::defs::fourcc_text(g), g);
        let groups = map_tags::groups(&tags, &MapTags::default(), None, label);
        assert_eq!(groups.len(), 2);
        // The first tag's raw group is upper-case; the header still shows `bipd`.
        let biped = groups.iter().find(|g| g.group.0 == *b"BIPD").expect("one biped group");
        assert_eq!(biped.tags, vec![0, 1, 2]);
        let header = |g: &map_tags::Group| {
            let title = group_title(&crate::fields::row::kind_name(&TagDoc::new(tags::registry::Registry::builtin()), g.group), g.group);
            let plural = plural_title(&title);
            let code = crate::app::kinds::group_code_text(g.group);
            if crate::app::kinds::group_word(g.group).is_some() { format!("{plural}  {code}  {}", g.tags.len()) } else { format!("{plural}  {}", g.tags.len()) }
        };
        assert_eq!(header(biped), "Bipeds  bipd  3");
        let other = groups.iter().find(|g| g.group.0 == *b"zz  ").expect("the unnamed group");
        assert_eq!(header(other), "zzs  1");
    }
}
