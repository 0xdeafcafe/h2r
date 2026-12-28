//! The one-page form (docs/apps/studio/editor-tags.md, "The form"): the Tags
//! tool's shape of the field panel. Every list of the element shown is a
//! header on the page ([`super::block_bar`]) that folds, with a picker
//! in its title or beside the fields of the chosen entry, so a tag
//! reads top to bottom on one scroll; and a section whose struct has a
//! `doc=` gets its note over its fields.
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
use crate::app::{BlockOp, TagAction, TagDoc, TagWrite};
use crate::theme;
use crate::ui::kit::form::sheet;
use crate::ui::kit::layout::{self, Pad};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words::paragraph;

/// Which bars are open and the element each shows, by tag and the list's
/// `tag.set` path (`parts`, `parts[0].bones`). A list not in it is folded
/// and shows its first element. Not saved with the layout: a list this view
/// has not decided yet takes the state its kind was last left in
/// ([`Shown::decide`], [`super::Settings::open_lists`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    open: BTreeMap<u32, BTreeSet<String>>,
    /// The lists whose open state this view has set, by tag.
    decided: BTreeMap<u32, BTreeSet<String>>,
    element: BTreeMap<u32, BTreeMap<String, u32>>,
    /// One request from tag.form, consumed by the next drawing of this list.
    pub(crate) picker: Option<Picker>,
    /// The index typed into a list's **Move to** box, until it is used.
    move_to: BTreeMap<(u32, String), String>,
    /// Each list's element table and comparison, as it was left
    /// ([`super::table::View`]); a list not in it has the defaults.
    table: BTreeMap<(u32, String), super::table::View>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picker {
    pub tag: TagId,
    pub path: String,
    pub picked: Vec<u32>,
    pub search: Option<String>,
}

impl Shown {
    /// The named lists whose folds the tab has set.
    pub(crate) fn restart_folds(&self, tag: TagId) -> impl Iterator<Item = (&str, bool)> {
        self.decided.get(&tag.0).into_iter().flatten().map(move |path| (path.as_str(), self.is_open(tag, path)))
    }

    pub fn is_open(&self, tag: TagId, path: &str) -> bool {
        self.open.get(&tag.0).is_some_and(|s| s.contains(path))
    }

    /// Open or fold the list at `path`. Whether that changed anything.
    pub fn set_open(&mut self, tag: TagId, path: &str, open: bool) -> bool {
        self.decided.entry(tag.0).or_default().insert(path.to_owned());
        if open {
            return self.open.entry(tag.0).or_default().insert(path.to_owned());
        }
        if self.picker.as_ref().is_some_and(|p| p.tag == tag && p.path == path) {
            self.picker = None;
        }
        let changed = self.open.get_mut(&tag.0).is_some_and(|s| s.remove(path));
        self.open.retain(|_, s| !s.is_empty());
        changed
    }

    /// Settle the open state of a list this view has not set yet: open
    /// when `remembered` (its kind was last left open). Whether that
    /// changed anything; a list already set keeps its state.
    pub fn decide(&mut self, tag: TagId, path: &str, remembered: bool) -> bool {
        if self.decided.get(&tag.0).is_some_and(|s| s.contains(path)) {
            return false;
        }
        self.set_open(tag, path, remembered);
        true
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

    /// What is typed into the **Move to** box of the list at `path`.
    pub fn move_draft(&self, tag: TagId, path: &str) -> String {
        self.move_to.get(&(tag.0, path.to_owned())).cloned().unwrap_or_default()
    }

    /// Keep `text` in that box; empty keeps nothing.
    pub fn set_move_draft(&mut self, tag: TagId, path: &str, text: String) {
        let key = (tag.0, path.to_owned());
        if text.is_empty() {
            self.move_to.remove(&key);
        } else {
            self.move_to.insert(key, text);
        }
    }

    /// The element table of the list at `path`, as it was left.
    pub fn table(&self, tag: TagId, path: &str) -> super::table::View {
        self.table.get(&(tag.0, path.to_owned())).cloned().unwrap_or_default()
    }

    /// Keep the element table of the list at `path`; the defaults keep
    /// nothing.
    pub fn set_table(&mut self, tag: TagId, path: &str, view: super::table::View) {
        let key = (tag.0, path.to_owned());
        if view == super::table::View::default() {
            self.table.remove(&key);
        } else {
            self.table.insert(key, view);
        }
    }

    /// Fold every list of `tag` at or under the element with `prefix`
    /// (`""` for the root, `parts[1].` for an element).
    pub fn fold_under(&mut self, tag: TagId, prefix: &str) {
        if self.picker.as_ref().is_some_and(|p| p.tag == tag && p.path.starts_with(prefix)) {
            self.picker = None;
        }
        if let Some(s) = self.open.get_mut(&tag.0) {
            s.retain(|path| !path.starts_with(prefix));
        }
        self.open.retain(|_, s| !s.is_empty());
    }

    /// Follow a new order of the list at `path` (`order`, the old indices):
    /// the element it shows stays shown, and what was open in each element,
    /// picked in it or typed goes with it.
    pub fn reordered(&mut self, tag: TagId, path: &str, order: &[u32]) {
        let to = |i: u32| order.iter().position(|&from| from == i).map(|p| p as u32);
        let went = |p: &str| -> Option<String> {
            let (i, rest) = p.strip_prefix(path)?.strip_prefix('[')?.split_once(']')?;
            Some(format!("{path}[{}]{rest}", to(i.parse().ok()?)?))
        };
        for by_tag in [&mut self.open, &mut self.decided] {
            if let Some(s) = by_tag.get_mut(&tag.0) {
                *s = std::mem::take(s).into_iter().map(|p| went(&p).unwrap_or(p)).collect();
            }
        }
        if let Some(m) = self.element.get_mut(&tag.0) {
            *m = std::mem::take(m).into_iter().map(|(p, i)| (went(&p).unwrap_or(p), i)).collect();
        }
        let key = |(t, p): (u32, String)| if t == tag.0 { (t, went(&p).unwrap_or(p)) } else { (t, p) };
        self.move_to = std::mem::take(&mut self.move_to).into_iter().map(|(k, v)| (key(k), v)).collect();
        self.table = std::mem::take(&mut self.table).into_iter().map(|(k, v)| (key(k), v)).collect();
        if let Some(v) = self.table.get_mut(&(tag.0, path.to_owned())) {
            v.compare = v.compare.and_then(&to);
        }
        if let Some(i) = to(self.element(tag, path)) {
            self.set_element(tag, path, i);
        }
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

/// The index typed for a move of `moving` elements in a list of `n`: the
/// place the first of them takes, counted from 0 as the chips and
/// `parts[0]` paths are.
pub fn move_index(text: &str, n: u32, moving: u32) -> Result<u32, String> {
    let last = n.saturating_sub(moving);
    text.trim()
        .parse()
        .ok()
        .filter(|&to| to <= last)
        .ok_or_else(|| format!("type an index from 0 to {last}"))
}

/// The old indices in their new order when the elements `chunk` of a list
/// of `n` move together, in the list's order, so the first lands at `to`.
/// The others keep their order.
pub fn moved_order(n: u32, chunk: &[u32], to: u32) -> Vec<u32> {
    let (moved, mut order): (Vec<u32>, Vec<u32>) = (0..n).partition(|i| chunk.contains(i));
    let at = (to as usize).min(order.len());
    order.splice(at..at, moved);
    order
}

/// One write, so one undo step, that puts the elements of the list at
/// `address` in `order` ([`moved_order`]). None when they are there
/// already or are outside the tag's address space.
pub fn reorder(
    doc: &TagDoc,
    tag: TagId,
    path: &str,
    address: u32,
    child: &Layout,
    order: &[u32],
) -> Option<TagAction> {
    if order.iter().copied().eq(0..order.len() as u32) {
        return None;
    }
    let size = child.size as usize;
    let now = doc.read(tag, address, order.len() as u32 * child.size)?;
    let bytes = order
        .iter()
        .flat_map(|&i| &now[i as usize * size..][..size])
        .copied()
        .collect();
    Some(TagAction::Write(TagWrite {
        tag,
        address,
        bytes,
        label: format!("move elements of {path}"),
        merge: None,
    }))
}

/// Where a list's shown element is in it: `1 of 2`, `1 of 8,895` (grouped
/// as the list's count is), or `Empty`.
pub fn position(count: u32, shown: u32) -> String {
    if count == 0 {
        "Empty".to_owned()
    } else {
        let group = crate::app::tag_structure::thousands;
        format!("{} of {}", group(shown + 1), group(count))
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
            "opens": super::table::Opens::of(self.count).id(),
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
        let path = format!("{prefix}{}", crate::app::tag_api::step_name(layout, f));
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

/// A note over a section's rows, dim, as wide as its names and values.
pub(super) fn note_line(ui: &Ui, text: &str) {
    layout::column(ui, |column| {
        column.inset(
            Pad { left: sheet::LEAD, top: size::form_field(), right: sheet::LEAD, bottom: space::GROUP },
            |note| {
                note.put(|width| paragraph(ui, text, theme::DIM, width.min(sheet::label_width() + sheet::VALUE)));
            },
        );
    });
}

impl Cx<'_, '_> {
    /// Notes the lists of the element shown for the search row's expand
    /// and collapse buttons
    /// ([`PanelState::apply_expand`]).
    pub(super) fn form_head(&mut self, layout: &Layout) {
        let lists: Vec<String> = layout
            .fields
            .iter()
            .filter(|f| matches!(f.kind, Kind::Block(_)))
            .map(|f| format!("{}{}", self.prefix, crate::app::tag_api::step_name(layout, f)))
            .collect();
        if !lists.is_empty() {
            self.st.expandable = Some((self.tag, self.prefix.clone(), lists));
        }
    }
}

/// What the search row's two icon buttons asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expand {
    All,
    None,
}

impl super::PanelState {
    /// Whether the open element has lists to open or fold (seen on the
    /// last frame).
    pub fn expandable(&self, tag: TagId) -> bool {
        self.expandable.as_ref().is_some_and(|(t, ..)| *t == tag)
    }

    /// Open every list of the element shown, or fold them and the lists
    /// inside them, in `settings`.
    pub fn apply_expand(&self, tag: TagId, settings: &mut super::Settings, what: Expand) {
        let Some((t, prefix, lists)) = self.expandable.as_ref().filter(|(t, ..)| *t == tag) else {
            return;
        };
        match what {
            Expand::All => {
                for path in lists {
                    settings.form.set_open(*t, path, true);
                }
            }
            Expand::None => settings.form.fold_under(*t, prefix),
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

    /// A new order takes the shown element, and what is open in each, to
    /// where the elements went.
    #[test]
    fn a_new_order_keeps_the_element_shown() {
        let mut shown = Shown::default();
        shown.set_element(tag(), "modes", 1);
        shown.set_open(tag(), "modes[1].classes", true);
        shown.set_element(tag(), "modes[1].classes", 4);
        shown.set_open(tag(), "sounds", true);
        // 0 a, 1 b, 2 c become c, a, b.
        shown.reordered(tag(), "modes", &[2, 0, 1]);
        assert_eq!(shown.element(tag(), "modes"), 2);
        assert!(shown.is_open(tag(), "modes[2].classes") && !shown.is_open(tag(), "modes[1].classes"));
        assert_eq!(shown.element(tag(), "modes[2].classes"), 4);
        assert!(shown.is_open(tag(), "sounds"), "another list stays");
        // The first element is shown without being kept: it is followed too.
        let mut first = Shown::default();
        first.reordered(tag(), "modes", &[2, 0, 1]);
        assert_eq!(first.element(tag(), "modes"), 1);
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
        assert!(!shown.is_open(tag(), "parts"), "folded again");
        assert_eq!(shown.element(tag(), "parts"), 0);
        // Set once, a list keeps its state over what its kind was left as.
        assert!(!shown.decide(tag(), "parts", true), "already set");
        assert!(!shown.is_open(tag(), "parts"));
        assert!(shown.decide(tag(), "sounds", true), "a list not set yet");
        assert!(shown.is_open(tag(), "sounds"));
        assert!(!shown.decide(tag(), "sounds", false));
        assert!(shown.is_open(tag(), "sounds"));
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
        assert!(!shown.is_open(tag(), "parts") && !shown.is_open(tag(), "sounds"));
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
        assert_eq!(position(8895, 0), "1 of 8,895");
    }

    /// The invented weapon's page: one bar, `parts`, full (two elements
    /// in room for two), so Add, Insert and Duplicate say why they are
    /// off and the two deletions are on; emptied, only Delete all is off
    /// for its own reason.
    #[test]
    fn a_bar_says_which_of_its_commands_are_on() {
        let dir = std::env::temp_dir().join(format!("h2studio-form-bars-{}", std::process::id()));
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
        // The list head counts slots, the picker counts from the shown tab.
        assert_eq!(crate::app::tag_structure::count_words(bar.count, bar.capacity), "2 of 2");
        assert_eq!(bar.json()["buttons"]["add"], full.unwrap());
        assert_eq!(bar.json()["position"], "1 of 2");
        assert_eq!(bar.json()["opens"], "list");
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
        assert_eq!(crate::app::tag_structure::count_words(bar.count, bar.capacity), "0 of 2");
        assert!(bar.json()["buttons"]["add"].is_null());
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
        assert!(app.tags.in_project(weap), "the edits brought the tag into the project");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_move_index_is_checked_against_the_room_for_the_chunk() {
        assert_eq!(move_index(" 4 ", 5, 1), Ok(4));
        assert_eq!(move_index("3", 5, 2), Ok(3));
        for bad in ["4", "-1", "", "x"] {
            assert_eq!(move_index(bad, 5, 2), Err("type an index from 0 to 3".to_owned()), "{bad:?}");
        }
    }

    #[test]
    fn a_chunk_moves_together_and_the_rest_keep_their_order() {
        assert_eq!(moved_order(5, &[1], 3), [0, 2, 3, 1, 4]);
        assert_eq!(moved_order(5, &[3], 0), [3, 0, 1, 2, 4]);
        assert_eq!(moved_order(5, &[0, 2], 3), [1, 3, 4, 0, 2]);
        assert_eq!(moved_order(5, &[4, 1], 1), [0, 1, 4, 2, 3]);
        assert_eq!(moved_order(3, &[1], 1), [0, 1, 2]);
    }

    #[test]
    fn a_move_is_one_undo_step() {
        let dir = std::env::temp_dir().join(format!("h2studio-form-move-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app(&dir);
        let weap = tag_tests::weap_id();
        let layout = app.tags.layout(weap).unwrap().clone();
        let (pair, child) = layout
            .fields
            .iter()
            .find_map(|f| match &f.kind {
                Kind::Block(child) if f.name == "parts" => Some((tag_tests::WEAP + f.offset, child.clone())),
                _ => None,
            })
            .unwrap();
        let (n, address) = app.tags.block(weap, pair, &child).unwrap();
        let bytes = |app: &crate::App| app.tags.read(weap, address, n * child.size).unwrap().to_vec();
        let before = bytes(&app);
        assert!(reorder(&app.tags, weap, "parts", address, &child, &[0, 1]).is_none());

        let steps = app.tags.undo_len();
        let action = reorder(&app.tags, weap, "parts", address, &child, &moved_order(n, &[0], 1)).unwrap();
        app.dispatch(crate::app::Action::Tag(action));
        let size = child.size as usize;
        assert_eq!(bytes(&app), [&before[size..], &before[..size]].concat());
        assert_eq!(app.tags.undo_len(), steps + 1);
        app.dispatch(crate::app::Action::Undo);
        assert_eq!(bytes(&app), before);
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
