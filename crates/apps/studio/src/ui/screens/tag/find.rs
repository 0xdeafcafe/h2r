//! What **Find a field** found (docs/apps/studio/tag-fields.md, "Finding a
//! field"), at the left of the form, or in its place where there is no room
//! for both. One row a field, under the section or the lists it stands in.
//! Up and Down walk them from the search box and the form follows; Return
//! goes to the form, Escape puts the list away.
//!
//! The names come from the tag's schema: every field once, however many
//! entries hold it, whole on any tag. The values are walked a budget at a
//! time and wait for **Continue** after [`STRETCH`] entries. The same words
//! can be looked for in every tag of every level (`app::disc_values`).
//! Each tab keeps its own words, its place in the list and what the search
//! looks in (`TagView::find`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use dear_imgui_rs::{FocusedFlags, Key, ListClipper, MouseButton, PopupQueryFlags, Ui, WindowHoveredFlags};
use map::TagId;
use timeline::host_clock::Instant;

use super::path::{element_of, section_words};
use crate::app::disc::DiscAction;
use crate::app::frame::plural;
use crate::app::tag_view::{FindKey, FindMode, FindScope};
use crate::app::{Action, App, TagDoc, kinds, tag_api};
use crate::fields::find::{self, Schema, ValueWalk};
use crate::fields::{Link, Settings, row as field_row};
use crate::play::issues::IssueIndex;
use crate::theme;
#[cfg(feature = "native")]
use crate::ui::issue_marks;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::keys as kit_keys;
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pane;
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::row::{self, Row, Rows};
use crate::ui::kit::tokens::{self as k, size, space};
use crate::ui::kit::touch::text;
use crate::ui::library::{group_code, grouped};
use crate::ui::tags::{TagsUi, changes, go_to, keys};

/// The entries a walk of the values reaches before it waits for
/// **Continue**.
const STRETCH: usize = 5_000;
/// A frame's time for that walk.
const FRAME_BUDGET: Duration = Duration::from_millis(4);
/// Entries walked between two looks at the clock.
const STEP: usize = 64;
/// The names whose value is read: the first screens of them.
const VALUES_READ: usize = 200;

/// What the list was made for.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    find: FindKey,
    mode: FindMode,
    unnamed: bool,
    /// Changed fields only, and how many there are.
    changed: Option<usize>,
}

/// One field found.
struct Line {
    /// Its path, a name's with `[]` for each list: one row's alone.
    key: String,
    /// The section, or the lists, it stands in.
    group: String,
    label: String,
    /// The entry that holds it, or how many do.
    of: String,
    value: String,
    /// Where the form goes; none for a field no entry holds.
    path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// The name of a line's group.
    Group(usize),
    Line(usize),
}

/// How far the walk of the values is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Walk {
    searched: usize,
    total: usize,
    done: bool,
    /// It waits for **Continue**.
    paused: bool,
}

/// The list, kept from frame to frame.
#[derive(Default)]
pub(in crate::ui) struct Found {
    asked: Option<Asked>,
    lines: Vec<Line>,
    items: Vec<Item>,
    /// The hits of the walk that are in `lines`.
    taken: usize,
    walk: Walk,
    /// The words every tag was asked for.
    everywhere: Option<String>,
    /// The search box has the keyboard (`bar`).
    pub(super) typing: bool,
    /// The box was just gone to: a list put away for the form comes back.
    pub(super) shown_again: bool,
    /// There is no room for the form beside the list.
    pub(super) alone: bool,
    /// For the status bar, while the keys walk the list.
    pub(super) said: Option<String>,
}

impl Found {
    /// The lines in the order they are drawn.
    fn in_order(&self) -> impl DoubleEndedIterator<Item = usize> {
        self.items.iter().filter_map(|i| match i {
            Item::Line(n) => Some(*n),
            Item::Group(_) => None,
        })
    }

    /// The line `by` from the one selected, the ends joined.
    fn stepped(&self, selected: Option<&str>, by: isize) -> Option<usize> {
        let order: Vec<usize> = self.in_order().collect();
        let len = order.len() as isize;
        let at = selected.and_then(|key| order.iter().position(|n| self.lines[*n].key == key));
        let next = match at {
            _ if len == 0 => return None,
            Some(at) => (at as isize + by).rem_euclid(len),
            None if by < 0 => len - 1,
            None => 0,
        };
        Some(order[next as usize])
    }
}

/// The lines under the names of their groups, a group where its first line
/// stands.
fn in_groups(lines: &[Line]) -> Vec<Item> {
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let group = *at.entry(line.group.as_str()).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(n);
    }
    groups.into_iter().flat_map(|g| std::iter::once(Item::Group(g[0])).chain(g.into_iter().map(Item::Line))).collect()
}

/// Whether the list shows: there are words to look for or the form shows
/// the changed fields alone, and the list was not put away for the form.
/// New words bring it back.
pub(super) fn open(app: &mut App, st: &mut TagsUi) -> bool {
    let settings = &st.panel.settings;
    let find = &mut app.tag_views.live.find;
    find.hidden &= !std::mem::take(&mut st.found.shown_again);
    if settings.search.is_empty() && !settings.changed {
        find.last_query.clear();
        find.hidden = false;
        st.found.said = None;
        return false;
    }
    if find.last_query != settings.search {
        find.hidden = false;
        find.selected = None;
        find.allow = Some(STRETCH);
        // Words typed into an entry shown alone start in that entry.
        if find.last_query.is_empty() && app.browsing().is_none() && app.nav_location().element.is_some_and(|e| !e.is_empty()) {
            app.tag_views.live.find.scope = FindScope::Element;
        }
        app.tag_views.live.find.last_query = settings.search.clone();
    }
    if app.tag_views.live.find.hidden {
        st.found.said = None;
    }
    !app.tag_views.live.find.hidden
}

/// Empty the search, and show every field again.
fn close(app: &mut App, st: &mut TagsUi) {
    let mut settings = st.panel.settings.clone();
    settings.search.clear();
    settings.changed = false;
    st.panel.set_settings(settings);
    st.panel.store(app);
    st.found.everywhere = None;
}

/// The path of the entry the search is kept to, "" for the whole tag.
fn scope(app: &App, id: TagId) -> String {
    if app.tag_views.live.find.scope == FindScope::Tag || app.browsing().is_some() {
        return String::new();
    }
    let location = app.nav_location();
    if location.tag() == Some(id) { location.element.unwrap_or_default() } else { String::new() }
}

/// Read what the words name, where it changed since the last frame.
fn read(app: &mut App, st: &mut TagsUi, id: TagId) {
    let query = st.panel.settings.search.clone();
    let (mode, unnamed, link) = (app.tag_views.live.find.mode, st.panel.settings.unnamed, st.panel.link);
    let root = scope(app, id);
    let steps = tag_api::element_steps(app.shown_tags(), id, &root).unwrap_or_default();
    let root = steps.last().map_or(String::new(), |s| s.path.clone());
    let refs = mode == FindMode::Refs;
    let find = FindKey { tag: id, rev: app.shown_tags().rev(), root: root.clone(), query: query.clone(), refs };
    if st.panel.settings.changed {
        let words = query.trim_start().trim_start_matches('=');
        let records = changes::records(app, &mut st.changes, Some(id), false).to_vec();
        let kept = find::changed(&records, id, &root, words);
        let asked = Asked { find, mode, unnamed, changed: Some(kept.len()) };
        if st.found.asked.as_ref() != Some(&asked) {
            st.found.lines = kept.into_iter().map(|r| changed_line(app.shown_tags(), id, r)).collect();
            st.found.items = in_groups(&st.found.lines);
            (st.found.asked, st.found.walk) = (Some(asked), Walk { done: true, ..Walk::default() });
        }
        return;
    }
    let asked = Asked { find: find.clone(), mode, unnamed, changed: None };
    let fresh = st.found.asked.as_ref() != Some(&asked);
    if fresh {
        let named = mode == FindMode::Names && !query.trim_start().starts_with('=');
        st.found.lines = if named { name_lines(app, id, &steps, &root, &query, unnamed, link) } else { Vec::new() };
        (st.found.asked, st.found.taken) = (Some(asked), 0);
    }
    // Other words, another entry or an edit drop the walk under way.
    let kept = app.tag_views.live.find.walk.take().filter(|(of, _)| *of == find);
    let mut walk = kept.map_or_else(|| ValueWalk::new(app.shown_tags(), id, steps, &query, refs, unnamed), |(_, walk)| walk);
    let allow = app.tag_views.live.find.allow;
    {
        #[cfg(feature = "native")]
        let issues = if app.browsing().is_some() { IssueIndex::empty() } else { issue_marks::issues(app) };
        #[cfg(not(feature = "native"))]
        let issues = IssueIndex::empty();
        let start = Instant::now();
        while !walk.done && allow.is_none_or(|a| walk.searched < a) && start.elapsed() < FRAME_BUDGET {
            let room = allow.map_or(STEP, |a| (a - walk.searched).min(STEP));
            walk.step(app.shown_tags(), link, issues, room);
        }
    }
    let hits = walk.hits.len();
    if hits > st.found.taken {
        // A name found with its one value stands there already.
        let named: HashSet<String> = st.found.lines.iter().filter(|l| l.key.starts_with('*') && !l.value.is_empty()).filter_map(|l| l.path.clone()).collect();
        for hit in &walk.hits[st.found.taken..] {
            let path = hit.row["path"].as_str().unwrap_or_default();
            if named.contains(path) {
                continue;
            }
            let (group, of) = place(app.shown_tags(), id, path);
            let label = hit.row["label"].as_str().unwrap_or_default().to_owned();
            st.found.lines.push(Line { key: path.to_owned(), group, label, of, value: hit.value.clone(), path: Some(path.to_owned()) });
        }
    }
    if fresh || hits > st.found.taken {
        st.found.items = in_groups(&st.found.lines);
    }
    st.found.taken = hits;
    st.found.walk = Walk {
        searched: walk.searched,
        total: walk.total,
        done: walk.done,
        paused: !walk.done && allow.is_some_and(|a| walk.searched >= a),
    };
    app.tag_views.live.find.walk = Some((find, walk));
}

/// Where the field at `path` stands: the words of its section, or of the
/// lists over it, and the names of the entries that hold it.
fn place(doc: &TagDoc, id: TagId, path: &str) -> (String, String) {
    let steps = tag_api::element_steps(doc, id, element_of(path)).unwrap_or_default();
    if steps.is_empty() {
        let field = tag_api::resolve(doc, id, path).ok();
        return (field.map(|(_, layout, f)| section_words(doc, id, &layout, &f.section)).unwrap_or_default(), String::new());
    }
    let lists: Vec<String> = steps.iter().map(|s| field_row::label(&s.field)).collect();
    let name = |s: &tag_api::ElementStep| field_row::element_title(doc, id, s.at, &s.layout).unwrap_or_else(|| s.index.to_string());
    let entries: Vec<String> = steps.iter().map(name).collect();
    (lists.join(" \u{203a} "), entries.join(" \u{203a} "))
}

/// The names the words fit, the best first: a field once, with its value
/// where one entry holds it.
fn name_lines(app: &mut App, id: TagId, steps: &[tag_api::ElementStep], root: &str, query: &str, unnamed: bool, link: Link) -> Vec<Line> {
    let key = FindKey { tag: id, rev: app.shown_tags().rev(), root: root.to_owned(), query: String::new(), refs: false };
    let cached = app.tag_views.live.find.schema.as_ref().filter(|(of, _)| *of == key).map(|(_, s)| s.clone());
    let schema = cached.unwrap_or_else(|| {
        let read = Arc::new(Schema::of(app.shown_tags(), id, steps));
        app.tag_views.live.find.schema = Some((key, read.clone()));
        read
    });
    let doc = app.shown_tags();
    let hits = schema.find(query, unnamed);
    let single = hits.iter().map(|h| &schema.fields[h.at]).filter(|f| f.elements == 1).filter_map(|f| f.first.as_deref());
    let values = values(doc, id, single.take(VALUES_READ), link);
    hits.iter()
        .map(|h| {
            let f = &schema.fields[h.at];
            let (group, entry) = match &f.first {
                Some(path) => place(doc, id, path),
                None => (f.lists.join(" \u{203a} "), String::new()),
            };
            let (of, value) = match (f.elements, &f.first) {
                (0, _) | (_, None) => ("no entries".to_owned(), String::new()),
                (1, Some(path)) => (entry, values.get(path).cloned().unwrap_or_default()),
                (n, _) => (format!("{} entries", grouped(n)), String::new()),
            };
            // The star keeps a name's key apart from the path of a value.
            Line { key: format!("*{}", f.pattern), group, label: f.label.clone(), of, value, path: f.first.clone() }
        })
        .collect()
}

/// The value at each of `paths` as the form shows it, each entry read once.
fn values<'p>(doc: &TagDoc, id: TagId, paths: impl Iterator<Item = &'p str>, link: Link) -> HashMap<String, String> {
    let mut by_entry: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for path in paths {
        by_entry.entry(element_of(path)).or_default().push(path);
    }
    let mut out = HashMap::new();
    for (entry, paths) in by_entry {
        let Ok((at, layout, _)) = tag_api::resolve(doc, id, paths[0]) else { continue };
        let prefix = if entry.is_empty() { String::new() } else { format!("{entry}.") };
        let cx = field_row::Context { link, issues: IssueIndex::empty(), prefix: &prefix };
        for r in field_row::rows(doc, id, at, &layout, &cx) {
            if paths.contains(&r.path.as_str()) {
                out.insert(r.path.clone(), find::value_text(doc, id, at, &r));
            }
        }
    }
    out
}

fn changed_line(doc: &TagDoc, id: TagId, r: &crate::app::tag_changes::Record) -> Line {
    let path = r.addr.path.field().to_owned();
    let words = r.addr.path.words();
    let label = words.rsplit_once(" \u{203a} ").map_or(words.as_str(), |(_, label)| label).to_owned();
    let (group, of) = place(doc, id, &path);
    let value = changes::value_words(&r.draft);
    Line { key: r.addr.path.as_str().to_owned(), group, label, of, value, path: Some(path) }
}

/// What the keyboard asked of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pressed {
    Step(isize),
    ToForm,
    Close,
}

/// The keys of the list, from the search box or with the list in front;
/// ⌘G and ⇧⌘G from the form as well.
fn pressed(ui: &Ui, typing: bool) -> Option<Pressed> {
    if ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) {
        return None;
    }
    match keys::pressed(ui) {
        Some("find_next") => return Some(Pressed::Step(1)),
        Some("find_previous") => return Some(Pressed::Step(-1)),
        _ => {}
    }
    // While the keys go from part to part, a row's own are its own.
    let here = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) && !ui.io().want_text_input() && !kit_keys::steering();
    if !typing && !here {
        return None;
    }
    [(Key::DownArrow, Pressed::Step(1)), (Key::UpArrow, Pressed::Step(-1))]
        .into_iter()
        .find_map(|(key, does)| ui.is_key_pressed(key).then_some(does))
        .or_else(|| (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)).then_some(Pressed::ToForm))
        .or_else(|| (here && ui.is_key_pressed(Key::Escape)).then_some(Pressed::Close))
}

/// `9 fields with`: how many of what.
fn count_words(n: usize, changed: bool, values: bool, entry: bool, asked: bool) -> String {
    let what = match (changed, values) {
        (true, _) => plural(n, "changed field", "changed fields"),
        (_, true) => plural(n, "value", "values"),
        _ => plural(n, "field", "fields"),
    };
    let here = if entry { " in this entry" } else { "" };
    let with = if asked { " with" } else { "" };
    format!("{what}{here}{with}")
}

/// The list, over the whole of the window it is drawn in.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, actions: &mut Vec<Action>) {
    let _face = pane::window::face(ui);
    let query = st.panel.settings.search.clone();
    st.found.everywhere.take_if(|words| *words != query);
    if st.found.everywhere.is_some() {
        return everywhere(ui, app, st, &query, actions);
    }
    read(app, st, id);
    let mut dock = Dock::new(ui, Area::here(ui, ui.content_region_avail()));
    let changed = st.panel.settings.changed;
    let entry = !scope(app, id).is_empty();
    let count = st.found.in_order().count();
    let mode = app.tag_views.live.find.mode;
    let values = mode != FindMode::Names || query.trim_start().starts_with('=');

    let key = if st.panel.block_keys { None } else { pressed(ui, st.found.typing) };
    st.panel.block_keys |= key.is_some();
    let heading = dock.cut(Edge::Top, Len::Is(size::PANE_TOOLS));
    let title = count_words(count, changed, values, entry, !query.is_empty());
    let shut = heading.draw(ui, |_| row::found(ui, "tag-found-close", &title, &query)).unwrap_or_default();
    if shut || key == Some(Pressed::Close) {
        return close(app, st);
    }
    let selected = app.tag_views.live.find.selected.clone();
    // The line to go to, and whether the keys go to the form with it.
    let mut go: Option<(usize, bool)> = match key {
        Some(Pressed::Step(by)) => st.found.stepped(selected.as_deref(), by).map(|n| (n, false)),
        Some(Pressed::ToForm) => {
            let on = st.found.in_order().find(|n| Some(st.found.lines[*n].key.as_str()) == selected.as_deref());
            on.or_else(|| st.found.in_order().next()).map(|n| (n, true))
        }
        _ => None,
    };
    let stepped = go.map(|(n, _)| n);

    let body = dock.rest();
    if count == 0 && st.found.walk.done {
        if body.draw(ui, |area| nothing(ui, app, st, &query, area.size(), actions)).unwrap_or_default() {
            return;
        }
    } else {
        let focused = st.found.typing || ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        body.scroll(ui, "##tag-found-rows", |column| {
            go = column.put(|_| hits(ui, &st.found, selected.as_deref(), stepped, focused)).or(go);
        });
    }
    let search_all = !query.is_empty() && !changed;
    if results_menu(ui, app, &st.found.walk, heading, entry, search_all) {
        search_everywhere(st, &query, actions);
        return;
    }

    let walk = st.found.walk;
    st.found.said = (st.found.typing || selected.is_some() || go.is_some())
        .then(|| format!("{} found. Up and Down walk them, Return goes to the form.", count_words(count, changed, values, entry, false)));
    if !walk.done {
        let progress = format!("{} of {} entries", grouped(walk.searched), grouped(walk.total));
        st.found.said = Some(if walk.paused {
            format!("Searched {progress}. Right-click the results to continue.")
        } else {
            format!("Searching values. {progress}.")
        });
    }
    let Some((n, to_form)) = go else { return };
    let line = &st.found.lines[n];
    app.tag_views.live.find.selected = Some(line.key.clone());
    if let Some(path) = line.path.clone() {
        go_to(app, id, &path, actions);
        // From the keyboard the field wears the outline, and Return gives
        // it the keys.
        if key.is_some() || to_form {
            st.panel.cursor_from_keys();
        }
        // With no room for both, the form takes the place of the list.
        app.tag_views.live.find.hidden = st.found.alone && (to_form || key.is_none());
    }
}

/// Draw the visible results and bring a result selected by the keys into view.
fn hits(ui: &Ui, found: &Found, selected: Option<&str>, stepped: Option<usize>, focused: bool) -> Option<(usize, bool)> {
    Rows::default().within(ui, || {
        let mut go = None;
        let mut rows = ListClipper::new(found.items.len()).items_height(size::row()).begin(ui);
        let at = stepped.and_then(|n| found.items.iter().position(|i| *i == Item::Line(n)));
        if let Some(at) = at {
            rows.include_item_by_index(at);
        }
        for i in rows.iter() {
            let n = match found.items[i] {
                Item::Group(n) => {
                    row::group(ui, &found.lines[n].group);
                    continue;
                }
                Item::Line(n) => n,
            };
            let line = &found.lines[n];
            let on = stepped.map_or(Some(line.key.as_str()) == selected, |s| s == n);
            let off = line.path.is_none().then_some("No entry holds it: add one to its list first");
            let id = format!("tag-hit-{}", line.key);
            let hit = Row::new(&id, &line.label).of(&line.of).note(&line.value).list().does("Goes to the field").selected(on, focused).off(off).show(ui);
            if at == Some(i) {
                ui.set_scroll_here_y(0.5);
            }
            if hit.clicked || hit.opened {
                go = Some((n, hit.opened));
            }
        }
        go
    })
}

/// Nothing has the words: say so, and offer the same search over every tag.
/// Whether the list is put away for it.
fn nothing(ui: &Ui, app: &mut App, st: &mut TagsUi, query: &str, area: [f32; 2], actions: &mut Vec<Action>) -> bool {
    if st.panel.settings.changed {
        let act = Some(("Show every field", "Shows the fields that have not changed too"));
        let words = if query.is_empty() { "No field has changed" } else { "No changed field with that word" };
        let shown = feedback::empty(ui, "tag-found-every", Icon::Search, words, "", act, area);
        if shown {
            close(app, st);
        }
        return shown;
    }
    let hint = match app.tag_views.live.find.mode {
        FindMode::Names => "Its names and values were searched",
        FindMode::Values => "Its values were searched, not its names",
        FindMode::Refs => "Only its references were searched",
    };
    let act = Some(("Search every tag", EVERYWHERE));
    if feedback::empty(ui, "tag-found-nothing", Icon::Search, "No field with that word", hint, act, area) {
        search_everywhere(st, query, actions);
        return true;
    }
    false
}

const EVERYWHERE: &str = "Looks for the words in the values of every tag of every level";

fn search_everywhere(st: &mut TagsUi, query: &str, actions: &mut Vec<Action>) {
    st.found.everywhere = Some(query.to_owned());
    // `everywhere` says why the page looks no further than its one map.
    if cfg!(not(feature = "native")) {
        return;
    }
    let query = query.trim_start().trim_start_matches('=').to_owned();
    actions.push(Action::Disc(DiscAction::Search { query, any: false }));
    actions.push(Action::Disc(DiscAction::Values));
}

/// Look for `query` in every tag, as **Find who else sets it** asks.
pub(super) fn others(app: &mut App, st: &mut TagsUi, query: String, actions: &mut Vec<Action>) {
    let settings = Settings { search: query.clone(), changed: false, ..st.panel.settings.clone() };
    st.panel.set_settings(settings);
    let find = &mut app.tag_views.live.find;
    find.last_query.clone_from(&query);
    find.hidden = false;
    find.selected = None;
    search_everywhere(st, &query, actions);
}

/// The words of a search of every tag for a field, by its name.
#[cfg(feature = "native")]
fn asked_field(query: &str) -> Option<String> {
    let field = query.split_whitespace().find_map(|word| word.strip_prefix("field:"))?;
    Some(crate::app::field_addr::FieldPath::new(field.to_owned()).words())
}

/// Search commands in the results pane's menu. Whether to search every tag.
fn results_menu(ui: &Ui, app: &mut App, walk: &Walk, heading: Area, entry: bool, every: bool) -> bool {
    if !walk.paused && !entry && !every {
        return false;
    }
    const MENU: &str = "##tag-found-options";
    if crate::ui::kit::touch::posed().is_none() {
        let pointer = ui.is_window_hovered_with_flags(WindowHoveredFlags::CHILD_WINDOWS) && ui.is_mouse_clicked(MouseButton::Right);
        let io = ui.io();
        let key = if io.key_shift() { Key::F10 } else { Key::Menu };
        let keyboard = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS)
            && !io.want_text_input() && !io.key_ctrl() && !io.key_super() && !io.key_alt()
            && ui.is_key_pressed_with_repeat(key, false);
        if pointer {
            menu::open_here(ui, MENU);
        } else if keyboard {
            let (min, [_, bottom]) = heading.corners();
            menu::open_at(ui, MENU, Some(Rect { min, max: [min[0], bottom] }));
        }
    }
    let Some(_menu) = menu::popup(ui, MENU) else { return false };
    if walk.paused {
        menu::group(ui, &format!("{} of {} entries searched", grouped(walk.searched), grouped(walk.total)));
        let more = MenuRow::from_label("Continue###tag-found-more").does("Searches the values of the next 5,000 entries").show(ui);
        let all = MenuRow::from_label("Search all###tag-found-all").does("Searches the values of every entry").show(ui);
        if more || all {
            app.tag_views.live.find.allow = more.then_some(walk.searched + STRETCH);
        }
    }
    if entry && MenuRow::from_label("Search the whole tag###tag-found-whole").does("Looks outside this entry too").show(ui) {
        app.tag_views.live.find.scope = FindScope::Tag;
    }
    every && MenuRow::from_label("Search every tag###tag-found-everywhere").does(EVERYWHERE).show(ui)
}

/// A field of some tag that has the words, and the levels it is in.
#[cfg(feature = "native")]
struct Far<'a> {
    hit: &'a crate::app::disc_values::Hit,
    tag: String,
    maps: Vec<(&'a str, u32)>,
}

/// The hits with one line for a field that is the same in several levels,
/// a tag's together.
#[cfg(feature = "native")]
fn far<'a>(hits: &'a [crate::app::disc_values::Hit]) -> Vec<Far<'a>> {
    let mut out: Vec<Far<'a>> = Vec::new();
    let mut at: HashMap<(&str, &str, &str, &str), usize> = HashMap::new();
    for hit in hits {
        let n = *at.entry((hit.group.as_str(), hit.path.as_str(), hit.field.as_str(), hit.display.as_str())).or_insert_with(|| {
            out.push(Far { hit, tag: kinds::file_name(&hit.name, group_code(&hit.group)), maps: Vec::new() });
            out.len() - 1
        });
        out[n].maps.push((hit.map.as_str(), hit.tag));
    }
    let mut order: HashMap<(&str, &str), usize> = HashMap::new();
    for f in &out {
        let next = order.len();
        order.entry((f.hit.group.as_str(), f.hit.path.as_str())).or_insert(next);
    }
    out.sort_by_key(|f| order[&(f.hit.group.as_str(), f.hit.path.as_str())]);
    out
}

/// The fields of every tag of every level whose value has the words.
#[cfg(feature = "native")]
fn everywhere(ui: &Ui, app: &mut App, st: &mut TagsUi, query: &str, actions: &mut Vec<Action>) {
    let mut dock = Dock::new(ui, Area::here(ui, ui.content_region_avail()));
    st.found.said = None;
    let reading = app.disc.value_job.is_some();
    let empty = crate::app::disc_values::Results::default();
    let results = app.disc.values.as_ref().unwrap_or(&empty);
    let lines = far(&results.hits);
    let field = asked_field(query);
    let count = plural(lines.len(), "value", "values");
    let (count, asked) = match &field {
        Some(field) => (format!("{count} of"), field.as_str()),
        None => (format!("{count} in every tag with"), query),
    };
    let escape = !st.panel.block_keys && pressed(ui, false) == Some(Pressed::Close);
    let shut = dock.top(size::PANE_TOOLS, |_| row::found(ui, "tag-found-close", &count, asked)).unwrap_or_default();
    if shut || escape {
        st.panel.block_keys |= escape;
        return close(app, st);
    }
    if reading {
        dock.top(space::GROUP, |bar| feedback::progress_labelled(ui, bar.size(), None, k::ACCENT, ""));
    }
    let note = match (reading, &app.disc.error, results.problems.as_slice()) {
        (true, ..) => Some("Reading every level".to_owned()),
        (_, Some(why), _) => Some(why.clone()),
        (_, _, [_, ..]) => Some(format!("{} could not be read", plural(results.problems.len(), "level", "levels"))),
        _ if results.truncated => Some("Only the first are listed: add a word".to_owned()),
        _ => None,
    };
    let back = dock.cut(Edge::Bottom, Len::Is(size::FORM_ROW));
    let note = note.map(|words| (dock.cut(Edge::Bottom, Len::Is(size::FORM_ROW)), words));
    dock.cut(Edge::Bottom, Len::Is(space::GROUP));
    let body = dock.rest();
    let mut go = None;
    if lines.is_empty() && !reading {
        let words = if field.is_some() { "No tag sets it" } else { "No tag has that value" };
        body.draw(ui, |area| feedback::empty(ui, "tag-found-nowhere", Icon::Search, words, "", None, area.size()));
    }
    let mut items: Vec<Item> = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        if n == 0 || (&lines[n - 1].hit.group, &lines[n - 1].hit.path) != (&line.hit.group, &line.hit.path) {
            items.push(Item::Group(n));
        }
        items.push(Item::Line(n));
    }
    if !items.is_empty() {
        body.scroll(ui, "##tag-found-far", |column| {
            column.put(|_| {
                for i in ListClipper::new(items.len()).items_height(size::ROW).begin(ui).iter() {
                    match items[i] {
                        Item::Group(n) => row::group(ui, &lines[n].tag),
                        Item::Line(n) => {
                            let line = &lines[n];
                            let field = crate::app::field_addr::FieldPath::new(line.hit.field.clone()).words();
                            let of = match line.maps.as_slice() {
                                [(map, _)] => (*map).to_owned(),
                                maps => plural(maps.len(), "level", "levels"),
                            };
                            let id = format!("tag-far-{n}");
                            let hit = Row::new(&id, &field).of(&of).note(&line.hit.display).list().does("Opens the tag at the field").show(ui);
                            if hit.clicked || hit.opened {
                                go = Some(n);
                            }
                        }
                    }
                }
            });
        });
    }
    let inset = Pad::sides(space::EDGE, 0.0);
    if let Some((note, words)) = note {
        note.pad(inset).draw(ui, |area| {
            let ([x, y], _) = area.corners();
            text(ui, &theme::paint(), x, y, area.height(), area.width(), k::DIM, &words);
        });
    }
    let back = back.pad(inset).draw(ui, |area| {
        let button = Button::new("tag-found-back", "Search this tag alone", "Goes back to the fields of the tag in front").tone(Tone::Link);
        button.width(button.natural(ui).min(area.width())).show(ui)
    }).unwrap_or_default();
    if let Some(n) = go {
        // The open level's own, where it has the tag.
        let line = &lines[n];
        let open = app.loaded_map();
        let own = line.maps.iter().find(|(map, _)| open.is_some_and(|open| open.eq_ignore_ascii_case(map)));
        if let Some((map, tag)) = own.or(line.maps.first()) {
            actions.push(Action::Disc(DiscAction::Open { map: (*map).to_owned(), tag: TagId(*tag), field: Some(line.hit.field.clone()) }));
        }
    }
    if back {
        st.found.everywhere = None;
    }
}

/// The same question in the browser: why it is not answered there.
#[cfg(not(feature = "native"))]
fn everywhere(ui: &Ui, _app: &mut App, st: &mut TagsUi, _query: &str, _actions: &mut Vec<Action>) {
    st.found.said = None;
    let act = Some(("Search this tag alone", "Goes back to the fields of the tag in front"));
    if feedback::empty(ui, "tag-found-nowhere", Icon::Search, "Not in the browser", crate::app::disc::ONE_MAP, act, ui.content_region_avail()) {
        st.found.everywhere = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(key: &str, group: &str) -> Line {
        Line { key: key.into(), group: group.into(), label: key.into(), of: String::new(), value: String::new(), path: Some(key.into()) }
    }

    #[test]
    fn the_lines_stand_under_their_groups_and_the_keys_walk_what_is_drawn() {
        let lines = vec![line("a", "Barrels"), line("b", "Aiming"), line("c", "Barrels")];
        let items = in_groups(&lines);
        assert_eq!(items, [Item::Group(0), Item::Line(0), Item::Line(2), Item::Group(1), Item::Line(1)]);
        let found = Found { lines, items, ..Found::default() };
        assert_eq!(found.stepped(None, 1), Some(0));
        assert_eq!(found.stepped(None, -1), Some(1), "Up from the box goes to the last");
        assert_eq!(found.stepped(Some("a"), 1), Some(2), "as drawn, not as found");
        assert_eq!(found.stepped(Some("b"), 1), Some(0), "round to the first");
        assert_eq!(found.stepped(Some("a"), -1), Some(1));
        assert_eq!(Found::default().stepped(None, 1), None);
    }

    #[test]
    fn the_head_says_how_many_of_what() {
        assert_eq!(count_words(9, false, false, false, true), "9 fields with");
        assert_eq!(count_words(1, false, true, false, true), "1 value with");
        assert_eq!(count_words(3, true, false, true, false), "3 changed fields in this entry");
    }

    #[test]
    fn a_field_that_several_levels_share_is_one_line() {
        let hit = |map: &str, tag, field: &str| crate::app::disc_values::Hit {
            map: map.into(),
            tag,
            group: "weap".into(),
            name: "rifle".into(),
            path: "objects\\rifle".into(),
            field: field.into(),
            value: serde_json::json!(1),
            display: "1".into(),
            target: None,
        };
        let hits = [hit("one", 1, "a"), hit("one", 1, "b"), hit("two", 7, "a")];
        let lines = far(&hits);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].maps, [("one", 1), ("two", 7)]);
        assert_eq!(lines[1].hit.field, "b");
    }

    #[test]
    fn a_field_is_placed_by_its_lists_and_named_by_its_entry() {
        use crate::app::tag_tests;
        let dir = std::env::temp_dir().join(format!("h2-tag-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let (group, entry) = place(&app.tags, weap, "parts[1].value");
        assert_eq!(group, "Parts");
        assert!(!entry.is_empty());
        assert_eq!(place(&app.tags, weap, "speed").1, "", "a field of the tag's own has no entry");
        // Both parts hold a value: one line, no value of either.
        let lines = name_lines(&mut app, weap, &[], "", "value", false, Link::Off);
        let value = lines.iter().find(|l| l.label == "Value").expect("the field both parts hold");
        assert_eq!((value.group.as_str(), value.of.as_str(), value.value.as_str()), ("Parts", "2 entries", ""));
        // The tag's own field shows what it holds.
        let lines = name_lines(&mut app, weap, &[], "", "speed", false, Link::Off);
        assert_eq!(lines[0].value, "2.5");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
