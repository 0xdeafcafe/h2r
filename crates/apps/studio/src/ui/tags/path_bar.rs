//! The path bar (docs/apps/studio/tag-editing.md, "The path bar"): pinned
//! under the toolbar, it names the selected field with its section, blocks
//! and elements (`Item › Predicted resources 23 › 4 battle_rifle_lod ›
//! Weight`). With nothing selected it reads the tag's kind name alone, in
//! faint text: no crumbs and no Copy. The last crumb is plain emphasised
//! text, never a tab's underline. A block's crumb goes to the block; an
//! element's opens that level's element picker; `⎘` at the right copies
//! the path. Too long, the middle crumbs fold to `…`; the first and the
//! last two always show. On a narrow page **Jump to** replaces the
//! outline when there are at least two destinations.

use dear_imgui_rs::{ListClipper, Ui};
use map::TagId;

use crate::app::tag_doc::TagDoc;
use crate::app::{Action, App, tag_api};
use crate::fields::row;
use crate::theme;
use crate::ui::controls;

/// Elements an element crumb's picker lists before it asks for a filter.
const PICKER_ROWS: usize = 12;

/// What a crumb names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrumbKind {
    /// The section the row sits in (`Item`).
    Section,
    /// A list, by its `tag.set` path (`parts`).
    Block { path: String },
    /// Element `index` of the list at `list`, of `count`.
    Element { list: String, index: u32, count: u32 },
    /// The row itself.
    Field,
    /// The tag's kind name, alone while nothing is selected.
    Kind,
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
        let text = match doc.tag(tag) {
            Some(t) if section.is_empty() => row::kind_name(doc, t.group),
            _ => row::section_label(doc, layout, &section),
        };
        out.push(Crumb { text, kind: CrumbKind::Section });
    }
    let mut up = doc.tag(tag).map(|t| t.address);
    for s in &steps {
        let list = s.path.rsplit_once('[').map_or(s.path.clone(), |(l, _)| l.to_owned());
        let count = match (&s.field.kind, up) {
            (tags::registry::Kind::Block(child), Some(at)) => doc.block(tag, at + s.field.offset, child).map_or(0, |(n, _)| n),
            _ => 0,
        };
        out.push(Crumb { text: format!("{} {count}", row::label(&s.field)), kind: CrumbKind::Block { path: list.clone() } });
        let title = row::element_title(doc, tag, s.at, &s.layout);
        out.push(Crumb {
            text: row::element_text(s.index, title.as_deref()),
            kind: CrumbKind::Element { list, index: s.index, count },
        });
        up = Some(s.at);
    }
    if let Some(f) = field.filter(|f| !matches!(f.kind, tags::registry::Kind::Block(_))) {
        out.push(Crumb { text: row::label(&f), kind: CrumbKind::Field });
    }
    out
}

/// Which crumbs show in `room` points, given each one's width and the
/// width of a `… ▾` fold: all when they fit, else the first and the last
/// two always and as many before those as fit. Answers the shown indices;
/// a gap between two of them is folded.
pub fn fold(widths: &[f32], fold_w: f32, room: f32) -> Vec<usize> {
    let n = widths.len();
    if widths.iter().sum::<f32>() <= room || n <= 3 {
        return (0..n).collect();
    }
    let mut keep = vec![0, n - 2, n - 1];
    let mut used = widths[0] + widths[n - 2] + widths[n - 1] + fold_w;
    for i in (1..n - 2).rev() {
        if used + widths[i] > room {
            break;
        }
        used += widths[i];
        keep.push(i);
    }
    keep.sort_unstable();
    keep
}

/// The path the bar names, and whether the author selected it: the
/// selected field's path, else the form's top row (whose crumbs stop
/// before the field, [`trail`]).
pub fn shown_path(app: &App, st: &super::TagsUi, id: TagId) -> (String, bool) {
    match st.panel.selected.as_ref().filter(|s| s.tag == id) {
        Some(s) => (s.path.clone(), true),
        None => (app.tag_views.live.top_row.clone().unwrap_or_default(), false),
    }
}

/// The crumbs the bar shows for `path`: every one for a field the author
/// selected, else the tag's kind name alone, never a place nobody picked.
pub fn trail(doc: &TagDoc, tag: TagId, path: &str, selected: bool) -> Vec<Crumb> {
    if selected {
        return crumbs(doc, tag, path);
    }
    let text = doc.tag(tag).map(|t| row::kind_name(doc, t.group)).unwrap_or_default();
    vec![Crumb { text, kind: CrumbKind::Kind }]
}

/// The bar, `width` wide, from the document grid's edge (`grid::EDGE`):
/// **Jump to** in place of a navigable outline, then the selected field's crumbs and
/// `⎘` at the right, or the kind name alone in faint text. The last crumb,
/// where the form is, reads in plain emphasised text; no crumb carries a
/// tab's underline.
pub fn draw(ui: &Ui, app: &mut App, st: &mut super::TagsUi, id: TagId, show_jump: bool, actions: &mut Vec<Action>) {
    let [x0, y0] = ui.cursor_pos();
    let width = ui.content_region_avail()[0];
    let (path, selected) = shown_path(app, st, id);
    let list = trail(app.shown_tags(), id, &path, selected);
    app.tag_views.live.path_bar = list.iter().map(|c| c.text.clone()).collect();
    if show_jump {
        if controls::ghost(ui, "Jump to…", "tag-path-sections") {
            st.jump.open = true;
        }
        ui.set_item_tooltip(super::keys::tip("Jump to a section or field", "jump"));
        ui.same_line();
    } else if selected {
        // The first crumb's text, not its hover fill, stands on the edge.
        ui.set_cursor_pos([x0 - theme::space().bar_control_pad, y0]);
    }
    if !selected {
        // Nothing picked: the kind name, faint, and nothing to copy, on
        // the controls' line.
        ui.align_text_to_frame_padding();
        let name = list.first().map_or("", |c| c.text.as_str());
        ui.text_colored(theme::FAINT, name);
        return;
    }
    let copy_w = theme::control_h();
    let sep = 13.0;
    let widths: Vec<f32> = list.iter().map(|c| theme::tab_width(ui, &c.text, None) + sep).collect();
    let fold_w = ui.calc_text_size("\u{2026}")[0] + 2.0 * theme::BADGE_PAD + 16.0 + sep;
    let room = (x0 + width - ui.cursor_pos()[0] - copy_w - 8.0).max(0.0);
    let shown = fold(&widths, fold_w, room);
    let mut go = None;
    let mut last = None;
    for &i in &shown {
        if let Some(prev) = last {
            controls::crumb_separator(ui);
            if i > prev + 1 {
                if let Some(_menu) = controls::menu(ui, "\u{2026}", "tag-path-fold", "The levels between") {
                    for (k, c) in list.iter().enumerate().take(i).skip(prev + 1) {
                        if ui.selectable_config(format!("{}##fold-{k}", c.text)).build() {
                            go = Some(k);
                        }
                    }
                }
                controls::crumb_separator(ui);
            }
        }
        last = Some(i);
        let c = &list[i];
        match &c.kind {
            CrumbKind::Element { list: block, index, count } => {
                let popup = format!("##tag-path-pick-{i}");
                if crumb(ui, &c.text, i, i + 1 == list.len()) {
                    crate::ui::controls::open_popup_below(ui, &popup);
                }
                ui.set_item_tooltip("Pick another element of this list");
                if let Some(_p) = crate::ui::controls::begin_popup_below(ui, &popup)
                    && let Some(k) = element_picker(ui, app.shown_tags(), id, block, *index, *count)
                {
                    pick(app, st, id, block, k, actions);
                    ui.close_current_popup();
                }
            }
            _ => {
                if crumb(ui, &c.text, i, i + 1 == list.len()) {
                    go = Some(i);
                }
            }
        }
    }
    ui.same_line_with_pos(x0 + width - copy_w);
    if controls::tool(ui, theme::icon::COPY, "tag-path-bar-copy", false, false) && !path.is_empty() {
        crate::ui::interact::set_system_text(ui, &path);
    }
    ui.set_item_tooltip("Copy path");
    if let Some(i) = go {
        match &list[i].kind {
            CrumbKind::Block { path } => super::go_to(app, id, path, actions),
            CrumbKind::Element { list: block, index, .. } => pick(app, st, id, block, *index, actions),
            CrumbKind::Section | CrumbKind::Field | CrumbKind::Kind => {
                if !path.is_empty() {
                    super::go_to(app, id, &path, actions);
                }
            }
        }
    }
}

/// One crumb: the one where the form is in plain emphasised text, the ones
/// above it dim; each a button with the hover fill, none underlined.
fn crumb(ui: &Ui, text: &str, i: usize, here: bool) -> bool {
    let id = format!("tag-path-{i}");
    if here { controls::crumb_here(ui, text, &id) } else { controls::breadcrumb(ui, text, &id, false) }
}

/// The elements of the list at `list` to pick from, the one shown marked.
fn element_picker(ui: &Ui, doc: &TagDoc, id: TagId, list: &str, on: u32, count: u32) -> Option<u32> {
    let Ok((at, _, f)) = tag_api::resolve(doc, id, list) else { return None };
    let tags::registry::Kind::Block(child) = &f.kind else { return None };
    let (_, first) = doc.block(id, at + f.offset, child)?;
    let mut picked = None;
    let rows = (count as usize).min(PICKER_ROWS) as f32;
    theme::fixed_pane(ui, "##tag-path-picker", [320.0, rows * theme::row_h()], || {
        for i in ListClipper::new(count as usize).begin(ui).iter() {
            let i = i as u32;
            let title = row::element_title(doc, id, first + i * child.size, child);
            if ui
                .selectable_config(format!("{}##element-{i}", row::element_text(i, title.as_deref())))
                .selected(i == on)
                .build()
            {
                picked = Some(i);
            }
        }
    });
    picked
}

/// Show element `index` of the list at `list`, and take the form there.
fn pick(app: &mut App, st: &mut super::TagsUi, id: TagId, list: &str, index: u32, actions: &mut Vec<Action>) {
    let mut settings = st.panel.settings.clone();
    settings.form.set_open(id, list, true);
    settings.form.set_element(id, list, index);
    st.panel.set_settings(settings);
    super::go_to(app, id, list, actions);
}

/// One search for the outline's heads and the schema's fields, including
/// those in folded sections and in the first element of nested lists.
#[derive(Default)]
pub(super) struct Jump {
    pub open: bool,
    query: String,
    index: usize,
    entries: Vec<(String, String)>,
}

pub(super) fn jump(ui: &Ui, app: &mut App, st: &mut super::TagsUi, id: TagId, actions: &mut Vec<Action>) {
    let Jump { open, query, index, entries } = &mut st.jump;
    let mut go = None;
    controls::dialog(ui, "Jump to###tag-jump", open, [440.0, 360.0], [680.0, 520.0], || {
        let opening = ui.is_window_appearing();
        if opening {
            query.clear();
            *index = 0;
            entries.clear();
            let empty = std::collections::BTreeSet::new();
            let ask = super::outline::Ask {
                own_first: app.tag_views.live.own_first,
                flipped: &empty,
                shown: &st.panel.settings.form,
            };
            for node in super::outline::nodes(app.shown_tags(), id, &ask) {
                if node.depth == 0 && let super::outline::Target::Field(path) = node.target {
                    entries.push((format!("{} · Section", node.label), path));
                }
            }
            let schema = crate::fields::find::Schema::of(app.shown_tags(), id, &[]);
            for f in schema.fields {
                if let Some(path) = f.first {
                    let label = if f.lists.is_empty() { f.label } else { format!("{} › {}", f.lists.join(" › "), f.label) };
                    entries.push((label, path));
                }
            }
        }
        let width = ui.content_region_avail()[0];
        if theme::search_focus(ui, "##jump-filter", "Section, field or path", query, width, opening) {
            *index = 0;
        }
        let search = query.to_lowercase();
        let hits: Vec<_> = entries.iter().filter(|(label, path)| {
            let words = format!("{label} {path}").to_lowercase();
            search.split_whitespace().all(|word| words.contains(word))
        }).collect();
        if hits.is_empty() {
            ui.text_disabled("No matching section or field");
            return false;
        }
        let up = ui.is_key_pressed(dear_imgui_rs::Key::UpArrow);
        let down = ui.is_key_pressed(dear_imgui_rs::Key::DownArrow);
        *index = index.saturating_sub(usize::from(up)).saturating_add(usize::from(down)).min(hits.len() - 1);
        let enter = ui.is_key_pressed(dear_imgui_rs::Key::Enter);
        theme::fixed_pane(ui, "##jump-list", [0.0, 0.0], || {
            for (i, (label, path)) in hits.into_iter().enumerate() {
                let current = *index == i;
                if controls::list_row(ui, &format!("{label}##jump-{i}"), current) || (current && enter) {
                    go = Some(path.clone());
                }
                if current && (up || down) {
                    ui.set_scroll_here_y(0.5);
                }
            }
        });
        go.is_some()
    });
    if let Some(path) = go {
        app.tag_views.live.find.hidden = true;
        super::go_to(app, id, &path, actions);
    }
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
    fn a_long_path_folds_its_middle_and_keeps_the_first_and_last_two() {
        let widths = [80.0; 9];
        let shown = fold(&widths, 30.0, 400.0);
        assert_eq!(shown.first(), Some(&0));
        assert_eq!(&shown[shown.len() - 2..], &[7, 8]);
        assert!(shown.len() < 9, "{shown:?}");
        let used: f32 = shown.iter().map(|i| widths[*i]).sum::<f32>() + 30.0;
        assert!(used <= 400.0, "{shown:?}");
        assert_eq!(fold(&widths, 30.0, 1000.0), (0..9).collect::<Vec<_>>(), "all fit");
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
        assert!(matches!(kinds[0], CrumbKind::Section), "{list:?}");
        assert!(matches!(kinds[1], CrumbKind::Block { path } if path == "parts"), "{list:?}");
        assert!(matches!(kinds[2], CrumbKind::Element { index: 1, .. }), "{list:?}");
        assert!(list[1].text.starts_with("Parts "), "the list's count beside its name: {list:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
