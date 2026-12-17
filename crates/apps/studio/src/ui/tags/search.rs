//! The tag page's field search (docs/apps/studio/tag-editing.md, "Finding
//! a field"): its results beside the form, in the outline column (in the
//! form on a narrow page), while the head's **Find a field** holds a
//! query or **Changed** is on.
//!
//! Chips pick what it looks through: **Names** (the schema: every field of
//! every layout once, with where it lives and how many elements hold it,
//! complete and instant on any tag), then its **Values**; **Values** alone
//! (a query starting `=` too); **Changed** (the change records, not a
//! walk); **Refs** (the values of references). **In:** picks the scope:
//! the whole tag, or the element the form shows. The value walk streams a
//! time budget per frame and prints its frontier, `Searched 5,000 of
//! 19,365 · Triangles`, then waits for **Continue** or **Search all**:
//! it never stops on its own short of the last element.
//!
//! A result is two lines: its label and its value on the first, each
//! clipped in its own column with a gutter between ([`columns`]), so a
//! value never prints over its label; its crumbs on the second, folded in
//! the middle; the whole text on hover. A click (or Enter) takes the form
//! there and the list stays; Up and Down, Cmd+G and Shift+Cmd+G step it;
//! Escape gives the outline back with the query kept. Each tab keeps its
//! own query, chips, scope, results and selection (`TagView::find`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use dear_imgui_rs::{Key, Ui};
use map::TagId;

use crate::app::tag_view::{FindKey, FindMode, FindScope};
use crate::app::{Action, App, tag_api};
use crate::fields::find::{self, Schema, ValueWalk};
use crate::play::issues::IssueIndex;
use crate::theme;
use crate::ui::controls;

/// The gutter between a result's label and its value.
pub const GUTTER: f32 = 8.0;
/// The value column's most.
const VALUE_MAX: f32 = 180.0;
/// The elements a value walk reaches before it waits for **Continue**.
pub const STRETCH: usize = 5_000;
/// A frame's time for the value walk.
const FRAME_BUDGET: Duration = Duration::from_millis(4);
/// Elements walked between two looks at the clock.
const STEP: usize = 64;
/// Name hits listed before **Show all**.
const NAMES_SHOWN: usize = 40;

/// Where a result's label and value stand in a row `width` wide, points
/// from its left: `(x, w)` each, the value at the right, a [`GUTTER`]
/// between them. They never overlap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    pub label: (f32, f32),
    pub value: (f32, f32),
}

pub fn columns(width: f32) -> Columns {
    let width = width.max(0.0);
    let value = (width * 0.4).min(VALUE_MAX).min((width - GUTTER).max(0.0));
    let label = (width - value - GUTTER).max(0.0);
    Columns { label: (0.0, label), value: (label + GUTTER, value) }
}

/// What the last frame drew: each result's label and value rectangles,
/// screen points `[x0, y0, x1, y1]`, for the layout tests.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub rows: Vec<([f32; 4], [f32; 4])>,
}

/// One result as drawn.
struct Line {
    /// Its key: the path (a name hit's pattern), unique in the list.
    key: String,
    label: String,
    value: String,
    crumbs: String,
    /// Where a click takes the form.
    path: Option<String>,
}

/// The scope's element path: the element the navigation shows on this
/// tag, else the root.
fn shown_element(app: &App, id: TagId) -> String {
    if app.browsing().is_some() {
        return String::new();
    }
    let location = app.nav_location();
    if location.tag() == Some(id) { location.element.unwrap_or_default() } else { String::new() }
}

/// The results, while a query or **Changed** is on and Escape has not
/// given the outline back. Whether it drew them.
pub fn results(ui: &Ui, app: &mut App, st: &mut super::TagsUi, id: TagId, actions: &mut Vec<Action>) -> bool {
    let query = st.panel.settings.search.clone();
    let changed = st.panel.settings.changed;
    let find = &mut app.tag_views.live.find;
    if query.is_empty() && !changed {
        find.last_query.clear();
        find.hidden = false;
        return false;
    }
    let fresh = find.last_query != query;
    if fresh {
        find.hidden = false;
        find.selected = None;
        find.allow = Some(STRETCH);
        find.last_query = query.clone();
    }
    if find.hidden {
        return false;
    }
    let element = shown_element(app, id);
    if fresh && query.len() == 1 && !element.is_empty() {
        // A search opened from inside a list starts at that element.
        app.tag_views.live.find.scope = FindScope::Element;
    }
    st.search_drawn.rows.clear();
    head(ui, app, st, !element.is_empty());
    let root = match app.tag_views.live.find.scope {
        FindScope::Tag => String::new(),
        FindScope::Element => element,
    };
    let steps = tag_api::element_steps(app.shown_tags(), id, &root).unwrap_or_default();
    let root = steps.last().map_or(String::new(), |s| s.path.clone());
    let width = ui.content_region_avail()[0];
    let mut lines: Vec<(&'static str, Vec<Line>)> = Vec::new();
    let mut frontier = None;
    if changed {
        lines.push(("CHANGED", changed_lines(app, st, id, &root, &query)));
    } else {
        let mode = app.tag_views.live.find.mode;
        let values_only = query.trim_start().starts_with('=');
        if mode == FindMode::Names && !values_only {
            lines.push(("FIELDS", name_lines(app, id, &steps, &root, &query, st.panel.settings.unnamed)));
        }
        let (hits, line) = value_lines(app, st, id, steps, &root, &query, mode == FindMode::Refs);
        lines.push(("VALUES", hits));
        frontier = Some(line);
    }
    let total: usize = lines.iter().map(|(_, l)| l.len()).sum();
    // Keyboard: Up and Down in the list, Cmd+G and Shift+Cmd+G anywhere
    // on the page, Escape gives the outline back.
    let keys: Vec<&str> = lines.iter().flat_map(|(_, l)| l.iter().map(|x| x.key.as_str())).collect();
    let mut go: Option<String> = None;
    let step = if st.panel.block_keys { None } else { keyboard(ui) };
    st.panel.block_keys |= step.is_some();
    if let Some(by) = step
        && !keys.is_empty()
    {
        let find = &mut app.tag_views.live.find;
        let at = find.selected.as_deref().and_then(|s| keys.iter().position(|k| *k == s));
        let next = match at {
            None if by > 0 => 0,
            None => keys.len() - 1,
            Some(i) => (i as isize + by).rem_euclid(keys.len() as isize) as usize,
        };
        find.selected = Some(keys[next].to_owned());
        go = lines.iter().flat_map(|(_, l)| l.iter()).find(|l| l.key == keys[next]).and_then(|l| l.path.clone());
    }
    if !st.panel.block_keys && ui.is_key_pressed(Key::Escape) && !ui.io().want_text_input() && ui.is_window_focused() {
        st.panel.block_keys = true;
        app.tag_views.live.find.hidden = true;
    }
    let selected = app.tag_views.live.find.selected.clone();
    for (title, list) in &lines {
        if *title == "VALUES" && list.is_empty() && frontier.as_ref().is_some_and(|f: &Frontier| f.searched == 0 && f.done) {
            continue;
        }
        theme::section_gap(ui);
        ui.text_disabled(format!("{title} \u{b7} {}", list.len()));
        for (i, line) in list.iter().enumerate() {
            if *title == "FIELDS" && i == NAMES_SHOWN {
                ui.text_disabled(format!("{} more: type more of the name", list.len() - NAMES_SHOWN));
                break;
            }
            let on = selected.as_deref() == Some(line.key.as_str());
            if row(ui, line, on, step.is_some(), width, &mut st.search_drawn) {
                app.tag_views.live.find.selected = Some(line.key.clone());
                go = line.path.clone();
            }
        }
        if *title == "VALUES"
            && let Some(f) = &frontier
        {
            frontier_line(ui, app, f);
        }
    }
    if total == 0 && frontier.as_ref().is_none_or(|f| f.done) {
        nothing(ui, app, st, &query);
    }
    if let Some(path) = go {
        super::go_to(app, id, &path, actions);
    }
    st.panel.store(app);
    true
}

/// The chips and the scope.
fn head(ui: &Ui, app: &mut App, st: &mut super::TagsUi, inside: bool) {
    let mut settings = st.panel.settings.clone();
    let find = &mut app.tag_views.live.find;
    let on = if settings.changed {
        2
    } else {
        match find.mode {
            FindMode::Names => 0,
            FindMode::Values => 1,
            FindMode::Refs => 3,
        }
    };
    if let Some(i) = controls::segmented(ui, &["Names", "Values", "Changed", "Refs"], "find-mode", on) {
        settings.changed = i == 2;
        find.mode = match i {
            1 => FindMode::Values,
            3 => FindMode::Refs,
            _ if i == 2 => find.mode,
            _ => FindMode::Names,
        };
        st.panel.set_settings(settings);
    }
    let scope = match find.scope {
        FindScope::Tag => "In: Whole tag",
        FindScope::Element => "In: This element",
    };
    if let Some(_menu) = controls::menu(ui, scope, "find-scope", "Where the search looks") {
        if ui.selectable_config("Whole tag").selected(find.scope == FindScope::Tag).build() {
            find.scope = FindScope::Tag;
        }
        let off = theme::off_if(ui, !inside, "Open a list element in the form to search within it");
        if ui.selectable_config("This element").selected(find.scope == FindScope::Element).build() {
            find.scope = FindScope::Element;
        }
        off.end();
        ui.set_item_tooltip("The element the form shows, and its lists");
    }
}

/// Up or Down with the list focused, Cmd+G or Shift+Cmd+G: the step.
fn keyboard(ui: &Ui) -> Option<isize> {
    let io = ui.io();
    if ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP) {
        return None;
    }
    match super::keys::pressed(ui) {
        Some("find_next") => return Some(1),
        Some("find_previous") => return Some(-1),
        _ => {}
    }
    if io.want_text_input() || !ui.is_window_focused() {
        return None;
    }
    if ui.is_key_pressed(Key::DownArrow) {
        Some(1)
    } else if ui.is_key_pressed(Key::UpArrow) {
        Some(-1)
    } else {
        None
    }
}

/// The name hits: one per field of the schema, however many elements
/// hold it.
fn name_lines(app: &mut App, id: TagId, steps: &[tag_api::ElementStep], root: &str, query: &str, unnamed: bool) -> Vec<Line> {
    let key = FindKey { tag: id, rev: app.shown_tags().rev(), root: root.to_owned(), query: String::new(), refs: false };
    let cached = app.tag_views.live.find.schema.as_ref().filter(|(k, _)| *k == key).map(|(_, s)| s.clone());
    let schema = match cached {
        Some(s) => s,
        None => {
            let s = Arc::new(Schema::of(app.shown_tags(), id, steps));
            app.tag_views.live.find.schema = Some((key, s.clone()));
            s
        }
    };
    schema
        .find(query, unnamed)
        .into_iter()
        .map(|h| {
            let f = &schema.fields[h.at];
            let held = match f.elements {
                0 => "no elements".to_owned(),
                1 => String::new(),
                n => format!("{} elements", thousands(n)),
            };
            Line {
                key: format!("name:{}", f.pattern),
                label: f.label.clone(),
                value: held,
                crumbs: if f.lists.is_empty() { "The tag".to_owned() } else { f.lists.join(" \u{203a} ") },
                path: f.first.clone(),
            }
        })
        .collect()
}

/// Where the value walk is.
struct Frontier {
    searched: usize,
    total: usize,
    list: Option<String>,
    hits: usize,
    done: bool,
    /// Waiting for **Continue**.
    paused: bool,
}

/// The value hits so far, walking on for this frame's budget.
#[allow(clippy::too_many_arguments)]
fn value_lines(
    app: &mut App,
    st: &super::TagsUi,
    id: TagId,
    steps: Vec<tag_api::ElementStep>,
    root: &str,
    query: &str,
    refs: bool,
) -> (Vec<Line>, Frontier) {
    let key = FindKey { tag: id, rev: app.shown_tags().rev(), root: root.to_owned(), query: query.to_owned(), refs };
    // A newer keystroke (or revision, scope or chip) drops the older walk.
    let mut walk = match app.tag_views.live.find.walk.take() {
        Some((k, w)) if k == key => w,
        _ => {
            app.tag_views.live.find.allow = Some(STRETCH);
            ValueWalk::new(app.shown_tags(), id, steps, query, refs, st.panel.settings.unnamed)
        }
    };
    let allow = app.tag_views.live.find.allow;
    {
        let issues = if app.browsing().is_some() { IssueIndex::empty() } else { super::inspector::issues(app) };
        let start = Instant::now();
        while !walk.done && allow.is_none_or(|a| walk.searched < a) && start.elapsed() < FRAME_BUDGET {
            let room = allow.map_or(STEP, |a| (a - walk.searched).min(STEP));
            walk.step(app.shown_tags(), st.panel.link, issues, room);
        }
    }
    let lines = walk
        .hits
        .iter()
        .map(|h| {
            let path = h.row["path"].as_str().unwrap_or_default().to_owned();
            Line {
                key: path.clone(),
                label: h.row["label"].as_str().unwrap_or_default().to_owned(),
                value: h.value.clone(),
                crumbs: {
                    let c: Vec<&str> = h.breadcrumbs.iter().skip(1).map(String::as_str).collect();
                    if c.is_empty() { "The tag".to_owned() } else { c.join(" \u{203a} ") }
                },
                path: Some(path),
            }
        })
        .collect();
    let frontier = Frontier {
        searched: walk.searched,
        total: walk.total,
        list: walk.frontier(),
        hits: walk.hits.len(),
        done: walk.done,
        paused: !walk.done && allow.is_some_and(|a| walk.searched >= a),
    };
    app.tag_views.live.find.walk = Some((key, walk));
    (lines, frontier)
}

/// The changed fields from the records: complete on any tag.
fn changed_lines(app: &mut App, st: &mut super::TagsUi, id: TagId, root: &str, query: &str) -> Vec<Line> {
    let query = query.trim_start().trim_start_matches('=');
    let records = super::changes::records(app, &mut st.changes, Some(id), false);
    find::changed(records, id, root, query)
        .into_iter()
        .map(|r| {
            let words = r.addr.path.words();
            let (crumbs, label) = match words.rsplit_once(" \u{203a} ") {
                Some((c, l)) => (c.to_owned(), l.to_owned()),
                None => ("The tag".to_owned(), words.clone()),
            };
            Line {
                key: r.addr.path.as_str().to_owned(),
                label,
                value: super::changes::value_words(&r.draft),
                crumbs: format!("{crumbs} \u{b7} {}", super::changes::state_words(r)),
                path: Some(r.addr.path.field().to_owned()),
            }
        })
        .collect()
}

/// `19,365`.
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The walk's frontier: `Searched 5,000 of 19,365 · Triangles · 0 hits`,
/// with **Continue** and **Search all** while it waits.
fn frontier_line(ui: &Ui, app: &mut App, f: &Frontier) {
    if f.done && f.total == 0 {
        return;
    }
    let mut words = if f.done {
        format!("Searched all {}", thousands(f.total))
    } else {
        format!("Searched {} of {}", thousands(f.searched), thousands(f.total))
    };
    if let Some(list) = &f.list {
        words.push_str(&format!(" \u{b7} {list}"));
    }
    words.push_str(&format!(" \u{b7} {}", if f.hits == 1 { "1 hit".to_owned() } else { format!("{} hits", f.hits) }));
    ui.text_wrapped(&words);
    if f.paused {
        if controls::action(ui, "Continue", "find-continue") {
            let find = &mut app.tag_views.live.find;
            find.allow = Some(f.searched + STRETCH);
        }
        ui.set_item_tooltip(format!("Search the next {} list items", thousands(STRETCH)));
        ui.same_line();
        if controls::ghost(ui, "Search all", "find-all") {
            app.tag_views.live.find.allow = None;
        }
        ui.set_item_tooltip("Search to the last list item");
    }
}

/// No result: what was searched, **Clear** and **Search values instead**.
fn nothing(ui: &Ui, app: &mut App, st: &mut super::TagsUi, query: &str) {
    let scope = match app.tag_views.live.find.scope {
        FindScope::Tag => "Whole tag",
        FindScope::Element => "This element",
    };
    let words = if st.panel.settings.changed && query.is_empty() {
        format!("No changed field in {scope}")
    } else {
        format!("No field matches \"{query}\" in {scope}")
    };
    ui.text_wrapped(&words);
    if controls::ghost(ui, "Clear", "find-clear") {
        let mut settings = st.panel.settings.clone();
        settings.search.clear();
        settings.changed = false;
        st.panel.set_settings(settings);
    }
    if app.tag_views.live.find.mode == FindMode::Names && !st.panel.settings.changed {
        ui.same_line();
        if controls::ghost(ui, "Search values instead", "find-values") {
            app.tag_views.live.find.mode = FindMode::Values;
        }
    }
}

/// One result, two lines (module docs), scrolled to when `selected` and
/// `scroll` (a key stepped to it). Whether it was clicked or Enter was
/// pressed on it.
fn row(ui: &Ui, line: &Line, selected: bool, scroll: bool, width: f32, drawn: &mut Drawn) -> bool {
    let h = ui.text_line_height();
    let [x, y] = ui.cursor_screen_pos();
    let clicked = ui
        .selectable_config(format!("##hit-{}", line.key))
        .selected(selected)
        .size([width, 2.0 * h + 2.0])
        .build();
    let entered = ui.is_item_focused() && ui.is_key_pressed(Key::Enter);
    if ui.is_item_hovered() {
        crate::ui::controls::tooltip_data(ui, &[format!("{}  {}", line.label, line.value), line.crumbs.to_string()]);
    }
    if selected && scroll {
        ui.set_scroll_here_y(0.5);
    }
    let cols = columns(width);
    let dl = ui.get_window_draw_list();
    let label = theme::fit(ui, &line.label, cols.label.1);
    let lw = ui.calc_text_size(&label)[0];
    dl.add_text([x + cols.label.0, y], theme::TEXT, &label);
    let value = theme::fit(ui, &line.value, cols.value.1);
    let vw = ui.calc_text_size(&value)[0];
    let vx = x + cols.value.0 + cols.value.1 - vw;
    if !value.is_empty() {
        dl.add_text([vx, y], theme::FAINT, &value);
    }
    let crumbs = theme::fit_middle(ui, &line.crumbs, width);
    dl.add_text([x, y + h], theme::FAINT, &crumbs);
    drawn.rows.push(([x, y, x + lw, y + h], [vx, y, vx + vw, y + h]));
    clicked || entered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_never_stands_over_its_label() {
        // The outline at 1280 and 1920, the narrow panel at 900, and the
        // dragged extremes.
        for w in [160.0, 200.0, 240.0, 320.0, 420.0, 880.0, 30.0, 0.0] {
            let c = columns(w);
            assert!(c.label.0 + c.label.1 + GUTTER <= c.value.0 + 0.01, "{w}: {c:?}");
            assert!(c.value.0 + c.value.1 <= w.max(GUTTER) + 0.01, "{w}: {c:?}");
            assert!(c.label.1 >= 0.0 && c.value.1 >= 0.0);
        }
        // Two fifths of the row, up to the cap.
        assert_eq!(columns(420.0).value.1, 420.0 * 0.4);
        assert_eq!(columns(880.0).value.1, VALUE_MAX);
    }

    #[test]
    fn counts_read_with_thousands() {
        assert_eq!(thousands(19_365), "19,365");
        assert_eq!(thousands(5_000), "5,000");
        assert_eq!(thousands(900), "900");
        assert_eq!(thousands(1_000_000), "1,000,000");
    }
}
