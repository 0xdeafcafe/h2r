//! The tag page's outline (docs/apps/studio/tag-editing.md, "The outline"):
//! a tree of the tag's schema, not of its bytes. The sections (Weapon,
//! Item, Object) with their field counts, then each block with its
//! element count, then the element the form shows and its child blocks,
//! built one level per open node. The type's own section comes first
//! (**Own fields first**, per tab, on by default); storage order is one
//! click away in the outline's menu. A click scrolls the form there.
//!
//! [`nodes`] is the model (pure over the document, what `tag.outline`
//! answers); [`draw`] draws it in the outline pane. [`results`] is the
//! seam the field search fills: until it does, the outline column holds
//! the flat hit list while a search is on.

use std::collections::BTreeSet;

use dear_imgui_rs::Ui;
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Field, Kind, Layout};

use crate::app::tag_api;
use crate::app::tag_doc::TagDoc;
use crate::app::{Action, App, NavAction};
use crate::app::disc::DiscAction;
use crate::fields::{self, row};
use crate::theme;

/// The outline's head.
const OUTLINE: &str = "Outline";
/// Fields an outline reads looking for unsaved changes in one build: past
/// it a node is left unmarked rather than the frame slowed.
const MARK_BUDGET: usize = 20_000;
/// Empty blocks a section has before they fold to one **Empty lists** node.
const EMPTY_FOLD: usize = 3;

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Section,
    Block,
    Element,
    /// A section's unnamed fields, folded to one node.
    Unnamed,
    /// A section's empty blocks, folded to one node.
    Empty,
}

impl NodeKind {
    pub fn id(self) -> &'static str {
        match self {
            NodeKind::Section => "section",
            NodeKind::Block => "block",
            NodeKind::Element => "element",
            NodeKind::Unnamed => "unnamed",
            NodeKind::Empty => "empty",
        }
    }
}

/// Where a click on a node takes the form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// Focus the field at this `tag.set` path.
    Field(String),
    /// Show element `index` of the list at `list`, and go there.
    Element { list: String, index: u32 },
    /// Open every Unnamed fields group.
    ShowUnnamed,
    /// Only open or fold the node.
    None,
}

/// One row of the outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Its key in the tab's open set (`s:item`, `b:parts`, `e:`).
    pub key: String,
    pub depth: usize,
    pub kind: NodeKind,
    pub label: String,
    /// Fields on a section, elements on a block, folded rows otherwise.
    pub count: Option<u32>,
    /// Open, folded, or a leaf (`None`).
    pub open: Option<bool>,
    /// Unsaved changes inside.
    pub marked: bool,
    pub target: Target,
}

impl Node {
    pub fn json(&self) -> Value {
        json!({
            "key": self.key,
            "depth": self.depth,
            "kind": self.kind.id(),
            "label": self.label,
            "count": self.count,
            "open": self.open,
            "marked": self.marked,
            "path": match &self.target {
                Target::Field(p) => Some(p.clone()),
                Target::Element { list, index } => Some(format!("{list}[{index}]")),
                _ => None,
            },
        })
    }
}

/// What the outline is built with: the tab's order and open nodes, and
/// the element each list shows (the form's).
pub struct Ask<'a> {
    pub own_first: bool,
    /// Keys flipped from their default: a section is open unless its key
    /// is in it, a block or a fold is open only when its key is.
    pub flipped: &'a BTreeSet<String>,
    pub shown: &'a fields::form::Shown,
}

/// Whether the node with `key` is open: sections open by default, the
/// rest folded.
pub fn is_open(key: &str, flipped: &BTreeSet<String>) -> bool {
    key.starts_with("s:") != flipped.contains(key)
}

/// The order of a tag's sections: storage order (as their first fields
/// lie), or the type's own first, each parent after the type it holds
/// (`""` before `item` before `item.obje`).
pub fn section_order(fields: &[Field], own_first: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in fields {
        if !out.contains(&f.section) {
            out.push(f.section.clone());
        }
    }
    if own_first {
        let depth = |s: &String| if s.is_empty() { 0 } else { s.split('.').count() };
        out.sort_by_key(depth);
    }
    out
}

/// Whether the outline has somewhere to go: two places at least among the
/// tag's sections and its named lists. A tag of one section and no list
/// (a sound's Sound, 13 fields) has nothing to navigate, so the page
/// draws no outline and gives the form its width.
pub fn navigable(doc: &TagDoc, tag: TagId) -> bool {
    let Some(layout) = doc.layout(tag) else { return false };
    let sections = section_order(&layout.fields, false).len();
    let lists = layout.fields.iter().filter(|f| f.named && matches!(f.kind, Kind::Block(_))).count();
    sections + lists >= 2
}

/// The outline's rows for `tag`, from its root. Empty when the tag has no
/// layout here.
pub fn nodes(doc: &TagDoc, tag: TagId, ask: &Ask) -> Vec<Node> {
    let (Some(t), Some(layout)) = (doc.tag(tag), doc.layout(tag)) else {
        return Vec::new();
    };
    let layout = layout.clone();
    let at = t.address;
    let mut budget = if doc.is_changed(tag) { MARK_BUDGET } else { 0 };
    let mut out = Vec::new();
    for section in section_order(&layout.fields, ask.own_first) {
        let here: Vec<&Field> = layout.fields.iter().filter(|f| f.section == section).collect();
        let named: Vec<&Field> = here.iter().copied().filter(|f| f.named).collect();
        let fields_n = named.iter().filter(|f| !matches!(f.kind, Kind::Block(_))).count();
        let unnamed = here.iter().filter(|f| !f.named && !matches!(f.kind, Kind::Pad { .. })).count();
        let key = format!("s:{section}");
        let open = is_open(&key, ask.flipped);
        let label = if section.is_empty() {
            row::kind_name(doc, t.group)
        } else {
            row::section_label(doc, &layout, &section)
        };
        let first = named.first().or(here.first()).map(|f| tag_api::step_name(&layout, f));
        out.push(Node {
            key,
            depth: 0,
            kind: NodeKind::Section,
            label,
            count: Some(fields_n as u32),
            open: Some(open),
            marked: here.iter().any(|f| changed(doc, tag, at, f, &mut budget)),
            target: first.map_or(Target::None, Target::Field),
        });
        if !open {
            continue;
        }
        let blocks: Vec<&Field> = named.iter().copied().filter(|f| matches!(f.kind, Kind::Block(_))).collect();
        let empty: Vec<&Field> = blocks.iter().copied().filter(|f| count(doc, tag, at, f) == Some(0)).collect();
        let fold = empty.len() >= EMPTY_FOLD;
        for f in blocks.iter().copied().filter(|f| !fold || !empty.contains(f)) {
            block(doc, tag, at, &layout, f, "", 1, ask, &mut budget, &mut out);
        }
        if fold {
            let key = format!("e:{section}");
            let open = is_open(&key, ask.flipped);
            out.push(Node {
                key,
                depth: 1,
                kind: NodeKind::Empty,
                label: "Empty lists".into(),
                count: Some(empty.len() as u32),
                open: Some(open),
                marked: false,
                target: Target::None,
            });
            if open {
                for f in empty {
                    block(doc, tag, at, &layout, f, "", 2, ask, &mut budget, &mut out);
                }
            }
        }
        if unnamed > 0 {
            out.push(Node {
                key: format!("u:{section}"),
                depth: 1,
                kind: NodeKind::Unnamed,
                label: "Unnamed".into(),
                count: Some(unnamed as u32),
                open: None,
                marked: false,
                target: Target::ShowUnnamed,
            });
        }
    }
    out
}

/// A block's node at `depth` in the element at `at` (whose path is
/// `prefix`, with its trailing dot), and when it is open the element the
/// form shows and that element's own blocks.
#[allow(clippy::too_many_arguments)]
fn block(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &Layout,
    f: &Field,
    prefix: &str,
    depth: usize,
    ask: &Ask,
    budget: &mut usize,
    out: &mut Vec<Node>,
) {
    let Kind::Block(child) = &f.kind else { return };
    let path = format!("{prefix}{}", tag_api::step_name(layout, f));
    let key = format!("b:{path}");
    let n = count(doc, tag, at, f).unwrap_or(0);
    let open = n > 0 && is_open(&key, ask.flipped);
    out.push(Node {
        key,
        depth,
        kind: NodeKind::Block,
        label: row::label(f),
        count: Some(n),
        open: (n > 0).then_some(open),
        marked: changed(doc, tag, at, f, budget),
        target: Target::Field(path.clone()),
    });
    if !open {
        return;
    }
    let Some((n, first)) = doc.block(tag, at + f.offset, child) else { return };
    let index = ask.shown.element(tag, &path).min(n.saturating_sub(1));
    let element_at = first + index * child.size;
    let title = row::element_title(doc, tag, element_at, child);
    out.push(Node {
        key: format!("el:{path}"),
        depth: depth + 1,
        kind: NodeKind::Element,
        label: row::element_text(index, title.as_deref()),
        count: None,
        open: None,
        marked: false,
        target: Target::Element { list: path.clone(), index },
    });
    let prefix = format!("{path}[{index}].");
    for g in child.fields.iter().filter(|g| g.named && matches!(g.kind, Kind::Block(_))) {
        block(doc, tag, element_at, child, g, &prefix, depth + 2, ask, budget, out);
    }
}

/// A block field's element count.
fn count(doc: &TagDoc, tag: TagId, at: u32, f: &Field) -> Option<u32> {
    let Kind::Block(child) = &f.kind else { return None };
    doc.block(tag, at + f.offset, child).map(|(n, _)| n)
}

/// Whether `f` of the element at `at` differs from the loaded file, its
/// list's elements included, within `budget` fields read.
fn changed(doc: &TagDoc, tag: TagId, at: u32, f: &Field, budget: &mut usize) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    let w = f.kind.width();
    let differs = doc.read(tag, at + f.offset, w).is_some_and(|now| match doc.read_origin(tag, at, f.offset, w) {
        Ok(Some(file)) => now.as_slice() != file,
        Ok(None) => false,
        Err(_) => true,
    });
    if differs {
        return true;
    }
    let Kind::Block(child) = &f.kind else { return false };
    let Some((n, first)) = doc.block(tag, at + f.offset, child) else { return false };
    (0..n).any(|i| child.fields.iter().any(|g| changed(doc, tag, first + i * child.size, g, budget)))
}

/// The outline in its pane: its menu row (**Own fields first**, **Show
/// unnamed fields**), the tree, and at its foot the count of changed rows
/// with **Show**, which filters the form to them.
pub fn draw(ui: &Ui, app: &mut App, st: &mut super::TagsUi, id: TagId, actions: &mut Vec<Action>) {
    menu_row(ui, app);
    let doc = app.shown_tags();
    let ask = Ask {
        own_first: app.tag_views.live.own_first,
        flipped: &app.tag_views.live.outline_open,
        shown: &st.panel.settings.form,
    };
    let list = nodes(doc, id, &ask);
    if list.is_empty() {
        ui.text_disabled("ick has no field names for this tag.");
        return;
    }
    // The node the selected field is in, marked as the form's place.
    let here = st
        .panel
        .selected
        .as_ref()
        .filter(|s| s.tag == id)
        .and_then(|s| holding(doc, id, &s.path, &list));
    let mut clicked = None;
    for (i, node) in list.iter().enumerate() {
        let count = node.count.map(|n| n.to_string());
        let row = theme::TreeRow {
            depth: node.depth,
            open: node.open,
            selected: here == Some(i),
            icon: None,
            label: &node.label,
            note: None,
            trailing: count.as_deref(),
        };
        if theme::tree_row(ui, &format!("##outline-{i}-{}", node.key), row) {
            clicked = Some(i);
        }
        if node.marked {
            let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
            let x = max[0] - 4.0;
            ui.get_window_draw_list()
                .add_circle([x, (min[1] + max[1]) * 0.5], 3.0, theme::WARN)
                .filled(true)
                .build();
            ui.set_item_tooltip("Unsaved changes inside");
        }
    }
    // The Changes account's count, the write chip's number.
    let unsaved = super::changes::unsaved(app, &mut st.changes, id);
    if let Some(words) = row::unsaved_words(Some(unsaved)) {
        theme::section_gap(ui);
        ui.text_disabled(&words);
        ui.same_line();
        if crate::ui::controls::ghost(ui, "Show", "outline-show-changed") {
            let mut settings = st.panel.settings.clone();
            settings.changed = true;
            st.panel.set_settings(settings);
        }
        ui.set_item_tooltip("Filter the form to the changed rows");
    }
    if let Some(i) = clicked {
        follow(app, st, id, &list[i], actions);
    }
}

/// The outline's head: **Outline** as a section head (the title in the
/// Medium font, a hairline, `⋯` at the right on the same centre line,
/// `sheet::section_head`'s look), the `⋯` opening the outline's menu: the
/// order of its sections.
fn menu_row(ui: &Ui, app: &mut App) {
    let view = &mut app.tag_views.live;
    let at = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let h = theme::control_h();
    let title_w = {
        let _medium = theme::push_medium(ui);
        ui.calc_text_size(OUTLINE)[0]
    };
    let (start, width) = super::grid::side_head(at, w, h);
    let place = crate::ui::controls::sheet::HeadPlace::measured(start, width, h, title_w, 0.0, ui.text_line_height());
    ui.set_cursor_screen_pos(place.title);
    {
        let _medium = theme::push_medium(ui);
        ui.text(OUTLINE);
    }
    let [x0, _, y] = place.rule;
    let x1 = place.dots[0] - crate::ui::controls::sheet::GAP;
    if x1 > x0 {
        ui.get_window_draw_list().add_line([x0, y], [x1, y], theme::RULE).build();
    }
    ui.set_cursor_screen_pos(place.dots);
    if theme::inset_dots(ui, "##tag-outline-more", "The outline's order", h) {
        crate::ui::controls::open_popup_below(ui, "##tag-outline-menu");
    }
    let gap = super::grid::GAP - ui.clone_style().item_spacing()[1];
    ui.set_cursor_screen_pos([at[0], at[1] + super::grid::HEAD_H + gap]);
    ui.dummy([1.0, 0.0]);
    if let Some(_menu) = crate::ui::controls::begin_popup_below(ui, "##tag-outline-menu") {
        for (label, own) in [("Own fields first##outline-own-first", true), ("Storage order", false)] {
            if crate::theme::menu_item(ui, label, None, view.own_first == own, None) {
                view.own_first = own;
            }
        }
    }
}

/// The node of `list` the field at `path` is in: the deepest list or
/// element holding it, else its section.
pub fn holding(doc: &TagDoc, tag: TagId, path: &str, list: &[Node]) -> Option<usize> {
    let inside = |p: &str| {
        path.strip_prefix(p)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.') || rest.starts_with('['))
    };
    let deepest = list
        .iter()
        .enumerate()
        .filter(|(_, n)| match (&n.kind, &n.target) {
            (NodeKind::Block, Target::Field(p)) => inside(p),
            (NodeKind::Element, Target::Element { list, index }) => inside(&format!("{list}[{index}]")),
            _ => false,
        })
        .max_by_key(|(_, n)| n.depth)
        .map(|(i, _)| i);
    if deepest.is_some() {
        return deepest;
    }
    let layout = doc.layout(tag)?;
    let root = path.split(['.', '[']).next()?;
    let f = layout.fields.iter().find(|f| tag_api::step_name(layout, f) == root)?;
    let key = format!("s:{}", f.section);
    list.iter().position(|n| n.key == key)
}

/// A click on `node`: open or fold it, and take the form there. A list's
/// node opens or folds the form's list with it.
fn follow(app: &mut App, st: &mut super::TagsUi, id: TagId, node: &Node, actions: &mut Vec<Action>) {
    if node.open.is_some() {
        let flipped = &mut app.tag_views.live.outline_open;
        if !flipped.remove(&node.key) {
            flipped.insert(node.key.clone());
        }
    }
    let mut settings = st.panel.settings.clone();
    let path = match &node.target {
        Target::Field(path) => {
            if node.kind == NodeKind::Block
                && let Some(open) = node.open
            {
                settings.form.set_open(id, path, !open);
            }
            Some(path.clone())
        }
        Target::Element { list, index } => {
            settings.form.set_open(id, list, true);
            settings.form.set_element(id, list, *index);
            Some(list.clone())
        }
        Target::ShowUnnamed => {
            settings.unnamed = true;
            None
        }
        Target::None => None,
    };
    st.panel.set_settings(settings);
    let Some(path) = path else { return };
    match app.browsing() {
        Some(map) => actions.push(Action::Disc(DiscAction::Open { map: map.to_owned(), tag: id, field: Some(path) })),
        None => actions.push(Action::Navigate(NavAction::Go { tag: id, path: Some(path), element: None })),
    }
}

/// While a search or **Changed** is on, the outline column holds the field
/// search's results beside the form (`super::search`). Whether it drew
/// them.
pub fn results(ui: &Ui, app: &mut App, st: &mut super::TagsUi, id: TagId, actions: &mut Vec<Action>) -> bool {
    super::search::results(ui, app, st, id, actions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_tests;

    fn field(name: &str, section: &str) -> Field {
        Field {
            offset: 0,
            name: name.into(),
            section: section.into(),
            named: true,
            reserved: false,
            kind: Kind::Int { bytes: 4, signed: false, count: 1 },
            meaning: String::new(),
            doc: None,
            applies: None,
            label: None,
            unit: None,
            axes: Vec::new(),
            view: None,
            range: None,
        }
    }

    #[test]
    fn own_fields_come_first_and_storage_order_is_one_switch_away() {
        let fields = [field("flags", "item.obje"), field("mass", "item"), field("heat", "")];
        assert_eq!(section_order(&fields, false), ["item.obje", "item", ""]);
        assert_eq!(section_order(&fields, true), ["", "item", "item.obje"]);
    }

    #[test]
    fn sections_open_and_blocks_fold_by_default() {
        let mut flipped = BTreeSet::new();
        assert!(is_open("s:item", &flipped));
        assert!(!is_open("b:parts", &flipped));
        flipped.insert("s:item".to_owned());
        flipped.insert("b:parts".to_owned());
        assert!(!is_open("s:item", &flipped));
        assert!(is_open("b:parts", &flipped));
    }

    #[test]
    fn a_block_lists_its_count_and_opens_to_the_element_shown() {
        let dir = std::env::temp_dir().join(format!("h2-outline-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let shown = fields::form::Shown::default();
        let mut flipped = BTreeSet::new();
        let list = nodes(&app.tags, weap, &Ask { own_first: true, flipped: &flipped, shown: &shown });
        assert_eq!(list.first().map(|n| n.kind), Some(NodeKind::Section), "{list:?}");
        let parts = list.iter().find(|n| n.key == "b:parts").expect("the parts block");
        assert!(parts.count.is_some_and(|n| n > 1), "{parts:?}");
        assert_eq!(parts.open, Some(false));
        flipped.insert("b:parts".to_owned());
        let list = nodes(&app.tags, weap, &Ask { own_first: true, flipped: &flipped, shown: &shown });
        let at = list.iter().position(|n| n.key == "b:parts").unwrap();
        assert_eq!(list[at + 1].kind, NodeKind::Element);
        assert_eq!(list[at + 1].target, Target::Element { list: "parts".into(), index: 0 });
        assert!(list.iter().all(|n| !n.marked), "an unchanged tag marks nothing");
        // The selected field's place: the element holding it, the list
        // when its element is not the one listed, else its section.
        assert_eq!(holding(&app.tags, weap, "parts[0].item", &list), Some(at + 1));
        assert_eq!(holding(&app.tags, weap, "parts[1].item", &list), Some(at));
        assert_eq!(holding(&app.tags, weap, "parts", &list), Some(at));
        let speed = holding(&app.tags, weap, "speed", &list).expect("a root field's section");
        assert_eq!(list[speed].kind, NodeKind::Section);
        assert_eq!(holding(&app.tags, weap, "partsx", &list).map(|i| list[i].kind), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
