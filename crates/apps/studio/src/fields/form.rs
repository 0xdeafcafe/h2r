//! The one-page form (docs/apps/studio/editor-tags.md, "The form"): the Tags
//! tool's shape of the field panel. Every list of the element shown is a
//! bar on the page ([`super::block_bar`]) that folds, with the element it
//! shows picked from a drop-down and the fields of that element under it,
//! so a tag reads top to bottom on one scroll; a section whose struct has
//! a `doc=` gets its note in a box over its fields; and a tag the first
//! edit brought into the project shows a chip.
//!
//! [`Shown`] is which bars are open and which element each shows. It is
//! kept with the panel's settings ([`super::Settings::form`]), so the
//! window and `tag.form` drive the same state. [`bars`] is the page's bars
//! as data: what the window draws and what `tag.form` answers.
use std::collections::{BTreeMap, BTreeSet};

use dear_imgui_rs::Ui;
use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Kind, Layout};

use super::{Cx, row};
use crate::app::{BlockOp, TagDoc};
use crate::play::LinkTone;
use crate::theme;

/// The chip of a tag that is in the project.
pub const IN_PROJECT: &str = "In project";
/// What the chip says on hover.
pub const IN_PROJECT_WHY: &str = "This tag differs from the disc's: its changes are the project's. \
     Undoing them all gives the disc's tag back.";

/// The chip the form shows for `tag`: none for a tag as the disc ships it.
pub fn project_chip(doc: &TagDoc, tag: TagId) -> Option<&'static str> {
    doc.in_project(tag).then_some(IN_PROJECT)
}

/// Which bars are open and the element each shows, by tag and the list's
/// `tag.set` path (`parts`, `parts[0].bones`). A list not in it is folded
/// and shows its first element. Not saved with the layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    open: BTreeMap<u32, BTreeSet<String>>,
    element: BTreeMap<u32, BTreeMap<String, u32>>,
}

impl Shown {
    pub fn is_open(&self, tag: TagId, path: &str) -> bool {
        self.open.get(&tag.0).is_some_and(|s| s.contains(path))
    }

    /// Open or fold the list at `path`. Whether that changed anything.
    pub fn set_open(&mut self, tag: TagId, path: &str, open: bool) -> bool {
        if open {
            return self.open.entry(tag.0).or_default().insert(path.to_owned());
        }
        let changed = self.open.get_mut(&tag.0).is_some_and(|s| s.remove(path));
        self.open.retain(|_, s| !s.is_empty());
        changed
    }

    /// The element the list at `path` shows: the first unless another was
    /// picked. A caller clamps it to the list's count.
    pub fn element(&self, tag: TagId, path: &str) -> u32 {
        self.element
            .get(&tag.0)
            .and_then(|m| m.get(path))
            .copied()
            .unwrap_or(0)
    }

    /// Show element `index` of the list at `path`. Whether that changed
    /// anything.
    pub fn set_element(&mut self, tag: TagId, path: &str, index: u32) -> bool {
        if self.element(tag, path) == index {
            return false;
        }
        if index == 0 {
            if let Some(m) = self.element.get_mut(&tag.0) {
                m.remove(path);
            }
            self.element.retain(|_, m| !m.is_empty());
        } else {
            self.element
                .entry(tag.0)
                .or_default()
                .insert(path.to_owned(), index);
        }
        true
    }

    /// Fold every list of `tag` at or under the element with `prefix`
    /// (`""` for the root, `parts[1].` for an element).
    pub fn fold_under(&mut self, tag: TagId, prefix: &str) {
        if let Some(s) = self.open.get_mut(&tag.0) {
            s.retain(|path| !path.starts_with(prefix));
        }
        self.open.retain(|_, s| !s.is_empty());
    }

    /// Follow a block command on the list at `path`, which had `n`
    /// elements and showed `shown`: a new element is the one shown, with
    /// the bar open; a deletion keeps the place (the element that moved
    /// down, else the last).
    pub fn after(&mut self, tag: TagId, path: &str, op: &BlockOp, n: u32, shown: u32) {
        let to = match *op {
            BlockOp::Add => n,
            BlockOp::Insert(i) => i,
            BlockOp::Duplicate(i) => i + 1,
            BlockOp::Remove(_) => shown.min(n.saturating_sub(2)),
            BlockOp::Clear => 0,
        };
        self.set_element(tag, path, to);
        if matches!(op, BlockOp::Add | BlockOp::Insert(_) | BlockOp::Duplicate(_)) {
            self.set_open(tag, path, true);
        }
    }
}

/// Why each of a bar's five commands is off, none for one that is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    pub add: Option<&'static str>,
    pub insert: Option<&'static str>,
    pub duplicate: Option<&'static str>,
    pub delete: Option<&'static str>,
    pub delete_all: Option<&'static str>,
}

/// The five commands of the list at `pair` showing element `shown`:
/// Insert puts a blank element before it, Duplicate copies it and Delete
/// removes it. `read_only` (the row's reason) turns all five off.
pub fn buttons(
    doc: &TagDoc,
    tag: TagId,
    pair: u32,
    child: &Layout,
    shown: u32,
    read_only: Option<&'static str>,
) -> Buttons {
    let why = |op: BlockOp| read_only.or_else(|| doc.block_refusal(tag, pair, child, &op));
    Buttons {
        add: why(BlockOp::Add),
        insert: why(BlockOp::Insert(shown)),
        duplicate: why(BlockOp::Duplicate(shown)),
        delete: why(BlockOp::Remove(shown)),
        delete_all: why(BlockOp::Clear),
    }
}

/// Where a list's shown element is in it: `1 of 2`, or `Empty`.
pub fn position(count: u32, shown: u32) -> String {
    if count == 0 {
        "Empty".to_owned()
    } else {
        format!("{} of {count}", shown + 1)
    }
}

/// One list of an element, as its bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// The list's `tag.set` path.
    pub path: String,
    /// The name in words.
    pub label: String,
    pub count: u32,
    pub capacity: u32,
    pub open: bool,
    /// The element shown and its row text (`0  kit`); none when empty.
    pub element: Option<(u32, String)>,
    pub buttons: Buttons,
}

impl Bar {
    pub fn json(&self) -> Value {
        json!({
            "path": self.path,
            "label": self.label,
            "count": self.count,
            "capacity": self.capacity,
            "open": self.open,
            "element": self.element.as_ref().map(|(i, _)| *i),
            "element_text": self.element.as_ref().map(|(_, text)| text.clone()),
            "position": position(self.count, self.element.as_ref().map_or(0, |(i, _)| *i)),
            "buttons": {
                "add": self.buttons.add,
                "insert": self.buttons.insert,
                "duplicate": self.buttons.duplicate,
                "delete": self.buttons.delete,
                "delete_all": self.buttons.delete_all,
            },
        })
    }
}

/// The bars of the element at `at` laid out by `layout`, in the page's
/// order: one per list whose elements the tag's address space holds.
/// `prefix` is the element's path with its trailing dot (empty for the
/// root).
pub fn bars(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &Layout,
    prefix: &str,
    shown: &Shown,
) -> Vec<Bar> {
    let refusal = doc.refusal(tag);
    let mut out = Vec::new();
    for f in &layout.fields {
        let Kind::Block(child) = &f.kind else {
            continue;
        };
        let pair = at + f.offset;
        let Some((count, address)) = doc.block(tag, pair, child) else {
            continue;
        };
        let path = format!("{prefix}{}", f.name);
        let scene = doc.scene_block(tag, pair).is_some();
        let read_only = row::reason(&f.kind, scene, refusal);
        let element = (count > 0).then(|| {
            let i = shown.element(tag, &path).min(count - 1);
            let title = row::element_title(doc, tag, address + i * child.size, child);
            (i, row::element_text(i, title.as_deref()))
        });
        let at_element = element.as_ref().map_or(0, |(i, _)| *i);
        out.push(Bar {
            label: row::label(f),
            count,
            capacity: doc.capacity(tag, pair),
            open: count > 0 && shown.is_open(tag, &path),
            element,
            buttons: buttons(doc, tag, pair, child, at_element, read_only),
            path,
        });
    }
    out
}

/// A section's note: its embedded struct's `doc=`.
pub fn note<'l>(layout: &'l Layout, section: &str) -> Option<&'l str> {
    layout.section_notes.get(section).map(String::as_str)
}

/// The notes of an element's sections, in the page's order: `{section,
/// title, text}`.
pub fn notes(layout: &Layout) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for f in &layout.fields {
        if f.section.is_empty() || !seen.insert(f.section.as_str()) {
            continue;
        }
        if let Some(text) = note(layout, &f.section) {
            out.push(json!({
                "section": f.section,
                "title": row::section_title(layout, &f.section),
                "text": text,
            }));
        }
    }
    out
}

/// Space inside a note's box, in points.
const NOTE_PAD: f32 = 6.0;

/// A section's note in a box, under the section's rule.
pub(super) fn note_box(ui: &Ui, text: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    ui.dummy([0.0, (NOTE_PAD - ui.clone_style().item_spacing()[1]).max(0.0)]);
    ui.indent_by(NOTE_PAD);
    {
        let _dim = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
        ui.text_wrapped(text);
    }
    ui.unindent_by(NOTE_PAD);
    let bottom = ui.item_rect_max()[1] + NOTE_PAD;
    ui.get_window_draw_list()
        .add_rect([x, y], [x + width, bottom], theme::RULE)
        .rounding(3.0)
        .build();
    ui.dummy([0.0, NOTE_PAD]);
}

impl Cx<'_, '_> {
    /// The page's first line: the project chip, then **Expand all** and
    /// **Collapse all** over the lists of the element shown. Nothing for
    /// an element with no list and no chip.
    pub(super) fn form_head(&mut self, layout: &Layout) {
        let ui = self.ui;
        let lists: Vec<String> = layout
            .fields
            .iter()
            .filter(|f| matches!(f.kind, Kind::Block(_)))
            .map(|f| format!("{}{}", self.prefix, f.name))
            .collect();
        let chip = self.prefix.is_empty().then(|| project_chip(self.doc, self.tag)).flatten();
        if lists.is_empty() && chip.is_none() {
            return;
        }
        if let Some(chip) = chip {
            theme::link_badge(ui, LinkTone::View, chip);
            if ui.is_item_hovered() {
                ui.set_item_tooltip(IN_PROJECT_WHY);
            }
        }
        if lists.is_empty() {
            return;
        }
        self.expand = Some(lists);
    }

    /// Expand all and Collapse all at the right, as ghost buttons: on the
    /// row of the section header `header` when there is one (its rule
    /// stops short of them), else on a row of their own.
    pub(super) fn expand_buttons(&mut self, lists: &[String], header: Option<&str>) {
        let ui = self.ui;
        let style = ui.clone_style();
        let (pad, gap) = (16.0, style.item_spacing()[0]);
        let total = ui.calc_text_size("Expand all")[0] + ui.calc_text_size("Collapse all")[0] + 2.0 * pad + gap;
        if let Some(label) = header {
            theme::group_header_reserving(ui, label, total + 8.0);
            ui.same_line_with_pos(ui.cursor_pos()[0] + ui.content_region_avail()[0] - total);
        } else {
            let room = ui.content_region_avail()[0];
            if room > total {
                let pos = ui.cursor_pos();
                ui.set_cursor_pos([pos[0] + room - total, pos[1]]);
            }
        }
        if crate::ui::controls::ghost(ui, "Expand all", "form-expand") {
            for path in lists {
                self.st.settings.form.set_open(self.tag, path, true);
            }
            self.st.settings_changed = true;
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip("Open every list of this element");
        }
        ui.same_line();
        if crate::ui::controls::ghost(ui, "Collapse all", "form-collapse") {
            let prefix = self.prefix.clone();
            self.st.settings.form.fold_under(self.tag, &prefix);
            self.st.settings_changed = true;
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip("Fold every list of this element, and the lists inside them");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tag_tests;

    fn tag() -> TagId {
        TagId(7)
    }

    #[test]
    fn a_list_is_folded_on_its_first_element_until_told_otherwise() {
        let mut shown = Shown::default();
        assert!(!shown.is_open(tag(), "parts"));
        assert_eq!(shown.element(tag(), "parts"), 0);
        assert!(shown.set_open(tag(), "parts", true));
        assert!(!shown.set_open(tag(), "parts", true), "already open");
        assert!(shown.is_open(tag(), "parts"));
        assert!(!shown.is_open(TagId(8), "parts"), "another tag's list");
        assert!(shown.set_element(tag(), "parts", 3));
        assert!(!shown.set_element(tag(), "parts", 3));
        assert_eq!(shown.element(tag(), "parts"), 3);
        assert!(shown.set_element(tag(), "parts", 0));
        assert!(shown.set_open(tag(), "parts", false));
        assert_eq!(shown, Shown::default(), "nothing is kept for a list as it starts");
    }

    #[test]
    fn collapse_all_folds_the_lists_under_the_element_only() {
        let mut shown = Shown::default();
        for path in ["parts", "parts[1].bones", "parts[1].bones[0].keys", "sounds"] {
            shown.set_open(tag(), path, true);
        }
        shown.fold_under(tag(), "parts[1].");
        assert!(shown.is_open(tag(), "parts"));
        assert!(shown.is_open(tag(), "sounds"));
        assert!(!shown.is_open(tag(), "parts[1].bones"));
        assert!(!shown.is_open(tag(), "parts[1].bones[0].keys"));
        shown.fold_under(tag(), "");
        assert_eq!(shown, Shown::default());
    }

    #[test]
    fn a_block_command_moves_the_element_shown() {
        let mut shown = Shown::default();
        let at = |s: &Shown| (s.is_open(tag(), "parts"), s.element(tag(), "parts"));
        // Three elements, the second shown.
        shown.set_element(tag(), "parts", 1);
        shown.after(tag(), "parts", &BlockOp::Insert(1), 3, 1);
        assert_eq!(at(&shown), (true, 1), "the blank element took the place");
        shown.after(tag(), "parts", &BlockOp::Duplicate(1), 4, 1);
        assert_eq!(at(&shown), (true, 2), "the copy");
        shown.after(tag(), "parts", &BlockOp::Add, 5, 2);
        assert_eq!(at(&shown), (true, 5), "the new last element");
        shown.after(tag(), "parts", &BlockOp::Remove(5), 6, 5);
        assert_eq!(at(&shown), (true, 4), "the last one left");
        shown.after(tag(), "parts", &BlockOp::Remove(1), 5, 1);
        assert_eq!(at(&shown), (true, 1), "the element that moved down");
        shown.after(tag(), "parts", &BlockOp::Clear, 4, 1);
        assert_eq!(at(&shown), (true, 0));
        assert_eq!(position(0, 0), "Empty");
        assert_eq!(position(4, 1), "2 of 4");
    }

    /// The invented weapon's page: one bar, `parts`, full (two elements
    /// in room for two), so Add, Insert and Duplicate say why they are
    /// off and the two deletions are on; emptied, only Delete all is off
    /// for its own reason.
    #[test]
    fn a_bar_says_which_of_its_commands_are_on() {
        let dir = std::env::temp_dir().join(format!("h2-editor-form-bars-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let page = |app: &crate::App, shown: &Shown| {
            let layout = app.tags.layout(weap).unwrap().clone();
            bars(&app.tags, weap, tag_tests::WEAP, &layout, "", shown)
        };
        let mut shown = Shown::default();
        let all = page(&app, &shown);
        assert_eq!(all.len(), 1);
        let bar = &all[0];
        assert_eq!((bar.path.as_str(), bar.label.as_str()), ("parts", "Parts"));
        assert_eq!((bar.count, bar.capacity, bar.open), (2, 2, false));
        assert_eq!(bar.element, Some((0, "0  kit".to_owned())));
        let full = Some(crate::app::tag_doc::GROWTH_REFUSAL);
        assert_eq!(
            bar.buttons,
            Buttons { add: full, insert: full, duplicate: full, delete: None, delete_all: None }
        );
        assert_eq!(bar.json()["position"], "1 of 2");
        assert_eq!(bar.json()["buttons"]["delete"], Value::Null);

        shown.set_open(weap, "parts", true);
        shown.set_element(weap, "parts", 9);
        let bar = page(&app, &shown).remove(0);
        assert!(bar.open);
        assert_eq!(bar.element, Some((1, "1".to_owned())), "clamped to the last element");

        let clear = crate::app::tag_api::block(&app.tags, weap, "parts", BlockOp::Clear).unwrap();
        app.dispatch(crate::app::Action::Tag(clear));
        let bar = page(&app, &shown).remove(0);
        assert_eq!((bar.count, bar.open, bar.element.clone()), (0, false, None));
        assert_eq!(
            bar.buttons,
            Buttons {
                add: None,
                insert: None,
                duplicate: Some("no such element"),
                delete: Some("no such element"),
                delete_all: Some(crate::app::tag_doc::ALREADY_EMPTY),
            }
        );
        assert_eq!(project_chip(&app.tags, weap), Some(IN_PROJECT));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_sections_note_is_its_structs_doc() {
        let mut defs = tags::defs::Defs::default();
        defs.parse_into(
            "notes",
            "struct pair 0x8 title=\"Size class\"\n  0x0 f32 low\n  0x4 f32 high\n\
             group test 0x10\n  0x0 struct size pair doc=\"The wanted size.\"\n  \
             0x8 struct plain pair\n",
        )
        .unwrap();
        let registry = tags::registry::Registry::build(&tags::schema::Schema::default(), &defs);
        let layout = registry.group(map::FourCC(*b"test")).unwrap();
        assert_eq!(note(layout, "size"), Some("The wanted size."));
        assert_eq!(note(layout, "plain"), None);
        assert_eq!(
            notes(layout),
            [json!({"section": "size", "title": "Size class", "text": "The wanted size."})]
        );
    }
}
