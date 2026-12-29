//! The way down to the selected field, at the left of the tag's bar
//! (docs/apps/studio/design/tags.md, "The bar"): the section, the tag, each
//! list and entry, then the field. The last step is plain.
//! A press goes there; an entry's opens the list of its fellows. A right
//! click on any step lists what stands beside it: the tags of its folder,
//! the other sections, lists or fields.

use dear_imgui_rs::{Key, ListClipper, Ui};
use map::TagId;

use crate::app::tag_doc::TagDoc;
use crate::app::{Action, App, kinds, tag_api};
use crate::fields::row;
use crate::ui::kit::popup_anchor;
use crate::ui::kit::field::search;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as k, size};
use crate::ui::kit::touch::scroll;
use crate::ui::tags::{TagsUi, class, go_to, go_to_tag, outline};

const PICK_LIST: &str = "##tag-path-picker";
/// The rows a list shows before it scrolls and can be searched.
const ROWS: usize = 12;
const LIST_W: f32 = size::RIGHT.0;

/// What a crumb names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrumbKind {
    /// The section the row sits in, by its name in the layout (`Item`).
    Section { name: String },
    /// A list, by its `tag.set` path (`parts`).
    Block { path: String },
    /// Element `index` of the list at `list`, of `count`.
    Element { list: String, index: u32, count: u32 },
    /// The row itself.
    Field,
    /// The tag itself.
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crumb {
    pub text: String,
    pub kind: CrumbKind,
}

/// The element a field's `tag.set` path is in (`parts[1].bones[0].name`
/// is in `parts[1].bones[0]`; `flags` in the root, `""`).
pub fn element_of(path: &str) -> &str {
    let mut depth = 0;
    let mut cut = None;
    for (i, c) in path.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '.' if depth == 0 => cut = Some(i),
            _ => {}
        }
    }
    cut.map_or("", |i| &path[..i])
}

/// The words on a section's bar: a section with no name of its own is the
/// tag's kind.
pub(super) fn section_words(doc: &TagDoc, tag: TagId, layout: &tags::registry::Layout, section: &str) -> String {
    match doc.tag(tag) {
        Some(t) if section.is_empty() => row::kind_name(doc, t.group),
        _ => row::section_label(doc, layout, section),
    }
}

/// The crumbs of the row at `path` of `tag`: its section when it is in
/// one, each list and element it is under, then the row.
pub fn crumbs(doc: &TagDoc, tag: TagId, path: &str) -> Vec<Crumb> {
    let mut out = Vec::new();
    let steps = tag_api::element_steps(doc, tag, element_of(path)).unwrap_or_default();
    // The section of the root field the row is under.
    let root = steps.first().map(|s| &s.field);
    let field = tag_api::resolve(doc, tag, path).ok().map(|(_, _, f)| f);
    let section_of = root.or(field.as_ref()).map(|f| f.section.clone());
    if let (Some(section), Some(layout)) = (section_of, doc.layout(tag)) {
        let text = section_words(doc, tag, layout, &section);
        out.push(Crumb { text, kind: CrumbKind::Section { name: section } });
    }
    let mut up = doc.tag(tag).map(|t| t.address);
    for s in &steps {
        let list = s.path.rsplit_once('[').map_or(s.path.clone(), |(l, _)| l.to_owned());
        let count = match (&s.field.kind, up) {
            (tags::registry::Kind::Block(child), Some(at)) => doc.block(tag, at + s.field.offset, child).map_or(0, |(n, _)| n),
            _ => 0,
        };
        out.push(Crumb { text: row::label(&s.field), kind: CrumbKind::Block { path: list.clone() } });
        let title = row::element_title(doc, tag, s.at, &s.layout);
        out.push(Crumb {
            text: row::element_text(s.index, title.as_deref()),
            kind: CrumbKind::Element { list, index: s.index, count },
        });
        up = Some(s.at);
    }
    if let Some(f) = field {
        let kind = if matches!(f.kind, tags::registry::Kind::Block(_)) {
            CrumbKind::Block { path: path.to_owned() }
        } else {
            CrumbKind::Field
        };
        out.push(Crumb { text: row::label(&f), kind });
    }
    out
}

/// The path the bar names, and whether the author selected it: the
/// selected field's path, else the form's top row (whose crumbs stop
/// before the field, [`trail`]).
pub fn shown_path(app: &App, st: &TagsUi, id: TagId) -> (String, bool) {
    match st.panel.selected.as_ref().filter(|s| s.tag == id) {
        Some(s) => (s.path.clone(), true),
        None => (app.tag_views.live.top_row.clone().unwrap_or_default(), false),
    }
}

/// The kind and the tag until a row is selected. Its section then leads
/// the path, leaving the field or entry at the end.
pub fn trail(doc: &TagDoc, tag: TagId, path: &str, selected: bool) -> Vec<Crumb> {
    let mut out = if selected { crumbs(doc, tag, path) } else { Vec::new() };
    if out.is_empty() && let Some(t) = doc.tag(tag) {
        out.push(Crumb { text: row::kind_name(doc, t.group), kind: CrumbKind::Section { name: String::new() } });
    }
    let after_section = usize::from(matches!(out.first().map(|c| &c.kind), Some(CrumbKind::Section { .. })));
    out.insert(after_section, Crumb { text: tag_api::display_name(doc, tag), kind: CrumbKind::Tag });
    out
}

/// The list row is selected when the author picks an entry. Show the
/// entry the form is editing, even before one of its fields is picked.
fn current_entry(doc: &TagDoc, tag: TagId, path: &str, index: u32) -> Option<Crumb> {
    let (at, _, field) = tag_api::resolve(doc, tag, path).ok()?;
    let tags::registry::Kind::Block(child) = field.kind else { return None };
    let (count, first) = doc.block(tag, at + field.offset, &child)?;
    let index = index.min(count.checked_sub(1)?);
    let title = row::element_title(doc, tag, first + index * child.size, &child);
    Some(Crumb {
        text: row::element_text(index, title.as_deref()),
        kind: CrumbKind::Element { list: path.to_owned(), index, count },
    })
}

/// Where a row of a step's list goes.
#[derive(Clone, Debug, PartialEq)]
enum Go {
    Tag(TagId),
    /// A field or a list, by its path.
    Path(String),
    /// An entry of the step's own list.
    Entry(u32),
}

/// One thing beside a step.
#[derive(Clone, Debug, PartialEq)]
struct Near {
    words: String,
    go: Go,
    /// It is the step's own.
    on: bool,
    icon: Option<Icon>,
}

/// The list a step opened, and what was typed to find a row of it.
#[derive(Default)]
pub(in crate::ui) struct Beside {
    step: usize,
    find: String,
    /// What `shown` was read for.
    read: Option<String>,
    shown: Vec<u32>,
    /// The rows, but for entries: a list can have thousands, named as they
    /// are drawn.
    rows: Vec<Near>,
}

/// What stands beside `crumb` of the way down to `path`; nothing for an
/// entry, whose list is read as it is drawn.
fn beside(doc: &TagDoc, id: TagId, crumb: &Crumb, path: &str, own_first: bool) -> Vec<Near> {
    let near = |words: String, path: String, on: bool| Near { words, go: Go::Path(path), on, icon: None };
    // The fields of the entry `path` is in, each with its own path.
    let fields = |path: &str, want: &dyn Fn(&tags::registry::Field) -> bool, on: &dyn Fn(&str) -> bool| -> Vec<Near> {
        let Ok((_, layout, _)) = tag_api::resolve(doc, id, path) else { return Vec::new() };
        let entry = element_of(path);
        let prefix = if entry.is_empty() { String::new() } else { format!("{entry}.") };
        let wanted = layout.fields.iter().filter(|f| f.named && want(f));
        wanted
            .map(|f| {
                let to = format!("{prefix}{}", tag_api::step_name(&layout, f));
                let on = on(&to);
                near(row::label(f), to, on)
            })
            .collect()
    };
    match &crumb.kind {
        CrumbKind::Tag => {
            let Some(own) = doc.tag(id) else { return Vec::new() };
            let folder = |name: &str| name.rsplit_once('\\').map(|(folder, _)| folder.to_ascii_lowercase());
            let here = folder(&own.name);
            let leaf = |name: &str| name.rsplit('\\').next().unwrap_or(name).to_owned();
            let mut out: Vec<Near> = doc
                .tags()
                .iter()
                .filter(|t| folder(&t.name) == here)
                .map(|t| Near { words: kinds::file_name(&leaf(&t.name), t.group), go: Go::Tag(t.id), on: t.id == id, icon: Some(class::icon(t.group)) })
                .collect();
            out.sort_by(|a, b| a.words.cmp(&b.words));
            out
        }
        CrumbKind::Section { name } => {
            let Some(layout) = doc.layout(id) else { return Vec::new() };
            let first = |section: &String| layout.fields.iter().find(|f| f.section == *section).map(|f| tag_api::step_name(layout, f));
            outline::section_order(&layout.fields, own_first)
                .iter()
                .filter_map(|s| Some(near(section_words(doc, id, layout, s), first(s)?, s == name)))
                .collect()
        }
        CrumbKind::Block { path } => {
            let list = |f: &tags::registry::Field| matches!(f.kind, tags::registry::Kind::Block(_));
            fields(path, &list, &|to| to == path)
        }
        CrumbKind::Field => {
            let section = tag_api::resolve(doc, id, path).map(|(_, _, f)| f.section).unwrap_or_default();
            let own = |f: &tags::registry::Field| f.section == section && !matches!(f.kind, tags::registry::Kind::Block(_));
            fields(path, &own, &|to| to == path)
        }
        CrumbKind::Element { .. } => Vec::new(),
    }
}

/// The rows of `count` whose words have every word of `typed`.
fn fitting(count: usize, typed: &str, words: &dyn Fn(u32) -> String) -> Vec<u32> {
    let wanted: Vec<String> = typed.split_whitespace().map(str::to_lowercase).collect();
    let fits = |i: &u32| {
        let words = words(*i).to_lowercase();
        wanted.iter().all(|w| words.contains(w.as_str()))
    };
    (0..count as u32).filter(|i| wanted.is_empty() || fits(i)).collect()
}

/// The tag, and the way down to the field selected in it.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut TagsUi, id: TagId, room: f32, actions: &mut Vec<Action>) {
    let (path, selected) = shown_path(app, st, id);
    let mut list = trail(app.shown_tags(), id, &path, selected);
    let form = &st.panel.settings.form;
    if matches!(list.last().map(|c| &c.kind), Some(CrumbKind::Block { .. }))
        && form.is_open(id, &path)
        && let Some(entry) = current_entry(app.shown_tags(), id, &path, form.element(id, &path))
    {
        list.push(entry);
    }
    app.tag_views.live.path_bar = list.iter().map(|c| c.text.clone()).collect();
    let own_first = app.tag_views.live.own_first;
    // The kit paints the last step in the normal text colour.
    let words: Vec<_> = list.iter().map(|c| (c.text.as_str(), k::LINK)).collect();
    if let Some(form::CrumbHit { step, at, menu }) = form::crumb_row(ui, "tag-path", &words, Some("lists what stands beside it"), room) {
        let kind = &list[step].kind;
        if !menu {
            // The form may stand there already.
            crate::ui::kit::touch::acted_on("go_to_step", &list[step].text);
        }
        match kind {
            _ if menu || matches!(kind, CrumbKind::Element { .. }) => {
                let rows = beside(app.shown_tags(), id, &list[step], &path, own_first);
                st.beside = Beside { step, rows, ..Beside::default() };
                popup_anchor::open_popup_from(ui, PICK_LIST, at);
            }
            CrumbKind::Tag => form::to_top("tag-form"),
            CrumbKind::Section { name } => {
                let first = app.shown_tags().layout(id).and_then(|l| l.fields.iter().find(|f| f.section == *name)).map(|f| f.name.clone());
                if let Some(first) = first {
                    go_to(app, id, &first, actions);
                } else {
                    form::to_top("tag-form");
                }
            }
            CrumbKind::Block { path } => go_to(app, id, path, actions),
            CrumbKind::Field | CrumbKind::Element { .. } => go_to(app, id, &path, actions),
        }
    }
    let Some(_list) = menu::popup(ui, PICK_LIST) else { return };
    let Some(crumb) = list.get(st.beside.step) else { return };
    let Some(go) = pick(ui, app.shown_tags(), id, crumb, &mut st.beside) else { return };
    match (go, &crumb.kind) {
        (Go::Tag(tag), _) => go_to_tag(app, tag, actions),
        (Go::Path(path), _) => go_to(app, id, &path, actions),
        (Go::Entry(index), CrumbKind::Element { list, .. }) => show_entry(app, st, id, list, index, actions),
        (Go::Entry(_), _) => {}
    }
    ui.close_current_popup();
}

/// The step's list, the one shown marked; a long one can be searched. What
/// was picked in it.
fn pick(ui: &Ui, doc: &TagDoc, id: TagId, crumb: &Crumb, st: &mut Beside) -> Option<Go> {
    let entries = match &crumb.kind {
        CrumbKind::Element { list, index, count } => {
            let (at, _, f) = tag_api::resolve(doc, id, list).ok()?;
            let tags::registry::Kind::Block(child) = f.kind else { return None };
            let (_, first) = doc.block(id, at + f.offset, &child)?;
            Some((first, child, *index, *count))
        }
        _ => None,
    };
    let count = entries.as_ref().map_or(st.rows.len(), |(.., count)| *count as usize);
    let rows = std::mem::take(&mut st.rows);
    let words = |i: u32| match &entries {
        Some((first, child, ..)) => row::element_text(i, row::element_title(doc, id, first + i * child.size, child).as_deref()),
        None => rows[i as usize].words.clone(),
    };
    let is_on = |i: u32| entries.as_ref().map_or_else(|| rows[i as usize].on, |(_, _, on, _)| *on == i);
    let opening = ui.is_window_appearing();
    if count > ROWS {
        if opening {
            ui.set_keyboard_focus_here();
        }
        search(ui, "tag-path-find", Tip::new("Find in the list", "Lists the rows with these words"), "Find in the list", &mut st.find, LIST_W);
    }
    if st.read.as_ref() != Some(&st.find) {
        st.shown = fitting(count, &st.find, &words);
        st.read = Some(st.find.clone());
    }
    let mut picked = None;
    if st.shown.is_empty() {
        menu::group(ui, if count == 0 { "Nothing stands beside it" } else { "Nothing with those words" });
    } else {
        let tall = st.shown.len().min(ROWS) as f32 * size::dialog_row();
        scroll(ui, "##tag-path-entries", [LIST_W, tall], || {
            if opening && let Some(at) = st.shown.iter().position(|i| is_on(*i)) {
                ui.set_scroll_y((at as f32 - 2.0).max(0.0) * size::dialog_row());
            }
            for n in ListClipper::new(st.shown.len()).items_height(size::dialog_row()).begin(ui).iter() {
                let i = st.shown[n];
                let (words, row_id) = (words(i), format!("element-{i}"));
                let mut line = MenuRow::new(&row_id, &words).does(if entries.is_some() { "Shows this entry of the list" } else { "Goes to it" }).radio(is_on(i));
                if let Some(icon) = entries.is_none().then(|| rows[i as usize].icon).flatten() {
                    line = line.icon(icon);
                }
                if line.show(ui) {
                    picked = Some(i);
                }
            }
        });
        // Return in the search takes the first it found.
        if count > ROWS && !st.find.is_empty() && ui.is_key_pressed(Key::Enter) {
            picked = picked.or(st.shown.first().copied());
        }
    }
    let go = picked.map(|i| if entries.is_some() { Go::Entry(i) } else { rows[i as usize].go.clone() });
    st.rows = rows;
    go
}

/// Show entry `index` of the list at `list`, and take the form there.
fn show_entry(app: &mut App, st: &mut TagsUi, id: TagId, list: &str, index: u32, actions: &mut Vec<Action>) {
    let mut settings = st.panel.settings.clone();
    settings.form.set_open(id, list, true);
    settings.form.set_element(id, list, index);
    st.panel.set_settings(settings);
    go_to(app, id, list, actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_in_the_element_its_path_names() {
        assert_eq!(element_of("parts[1].bones[0].name"), "parts[1].bones[0]");
        assert_eq!(element_of("flags"), "");
        assert_eq!(element_of("modes[0].classes[0].types[0].actions[0]"), "modes[0].classes[0].types[0]");
        assert_eq!(element_of(""), "");
    }

    #[test]
    fn a_row_in_a_list_names_its_list_and_element() {
        use crate::app::tag_tests;
        let dir = std::env::temp_dir().join(format!("h2-path-bar-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let list = crumbs(&app.tags, weap, "parts[1].item");
        let kinds: Vec<&CrumbKind> = list.iter().map(|c| &c.kind).collect();
        assert!(matches!(kinds[0], CrumbKind::Section { .. }), "{list:?}");
        assert!(matches!(kinds[1], CrumbKind::Block { path } if path == "parts"), "{list:?}");
        assert!(matches!(kinds[2], CrumbKind::Element { index: 1, .. }), "{list:?}");
        assert_eq!(list[1].text, "Parts");
        let whole = trail(&app.tags, weap, "parts[1].item", true);
        assert_eq!(whole[0], list[0]);
        assert_eq!(whole[1].kind, CrumbKind::Tag);
        assert_eq!(whole[2..], list[1..]);
        let block = trail(&app.tags, weap, "parts", true);
        assert_eq!(block.last(), Some(&list[1]));
        assert_eq!(current_entry(&app.tags, weap, "parts", 1).as_ref(), Some(&list[2]));
        assert_eq!(trail(&app.tags, weap, "parts[1].item", false).len(), 2, "nothing picked: kind and tag");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_step_lists_what_stands_beside_it() {
        use crate::app::tag_tests;
        let dir = std::env::temp_dir().join(format!("h2-path-beside-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let path = "parts[1].value";
        let whole = trail(&app.tags, weap, path, true);
        let near = |n: usize| beside(&app.tags, weap, &whole[n], path, false);
        let one_on = |list: &[Near]| list.iter().filter(|r| r.on).count() == 1;
        // The section, the tag, the list, the entry, the field.
        assert_eq!(whole.len(), 5);
        assert!(near(1).iter().any(|r| r.on && r.go == Go::Tag(weap)));
        assert!(one_on(&near(0)));
        assert!(near(2).iter().any(|r| r.on && r.go == Go::Path("parts".into())));
        assert!(near(3).is_empty(), "entries are read as they are drawn");
        let fields = near(4);
        assert!(fields.iter().any(|r| r.on && r.go == Go::Path(path.into())), "{fields:?}");
        assert!(fields.iter().all(|r| matches!(&r.go, Go::Path(p) if p.starts_with("parts[1]."))), "{fields:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_list_is_narrowed_by_words() {
        let words = |i: u32| ["0  gunner", "1  driver", "2  Gun mount"][i as usize].to_owned();
        assert_eq!(fitting(3, "", &words), [0, 1, 2]);
        assert_eq!(fitting(3, "gun", &words), [0, 2]);
        assert_eq!(fitting(3, "gun mount", &words), [2]);
        assert!(fitting(3, "seat", &words).is_empty());
    }
}
