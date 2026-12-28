//! Finding and moving around the map's scripts, and the drafts being typed
//! (docs/apps/studio/rich-editors.md, "Scripts"): the search over names and
//! source, the steps back through the definitions shown, a definition's
//! outline, and what a draft becomes when the map changes under it. All
//! plain data; `ui::screens::script` draws it.

use std::collections::BTreeMap;

use hs::Item;

use super::{Entry, Link, LinkKind, Loaded};
use crate::app::rules_edit::Edit;

#[path = "nav_code.rs"]
pub mod code;

/// Which definitions the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Scripts,
    Globals,
}

impl Filter {
    fn takes(self, item: Item) -> bool {
        match self {
            Filter::All => true,
            Filter::Scripts => matches!(item, Item::Script(_)),
            Filter::Globals => matches!(item, Item::Global(_)),
        }
    }
}

/// One definition the search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// The index into the entries searched.
    pub entry: usize,
    pub item: Item,
    /// The first line of the source that matched, 0-based, and its text,
    /// when the name did not.
    pub line: Option<(usize, String)>,
}

/// The definitions that match `query`, any case: the name itself first,
/// then names that start with it, names that hold it, and last the ones
/// whose source does. Table order within each; every definition for an
/// empty query.
pub fn search(entries: &[Entry], query: &str, filter: Filter) -> Vec<Hit> {
    let want = query.trim().to_lowercase();
    let mut found: Vec<(u8, Hit)> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| filter.takes(e.source.item))
        .filter_map(|(entry, e)| {
            let name = e.source.name.to_lowercase();
            let hit = |line| Hit {
                entry,
                item: e.source.item,
                line,
            };
            if want.is_empty() || name == want {
                Some((0, hit(None)))
            } else if name.starts_with(&want) {
                Some((1, hit(None)))
            } else if name.contains(&want) {
                Some((2, hit(None)))
            } else {
                e.source
                    .source
                    .lines()
                    .enumerate()
                    .find(|(_, l)| l.to_lowercase().contains(&want))
                    .map(|(n, l)| (3, hit(Some((n, l.trim().to_owned())))))
            }
        })
        .collect();
    found.sort_by_key(|(rank, h)| (*rank, h.entry));
    found.into_iter().map(|(_, h)| h).collect()
}

/// The hit `delta` rows from the selected one, held at the ends; the first
/// (or, going up, the last) when the selection is not among them.
pub fn step(hits: &[Hit], selected: Option<Item>, delta: i32) -> Option<Item> {
    if hits.is_empty() {
        return None;
    }
    let last = hits.len() as i32 - 1;
    let at = match hits.iter().position(|h| Some(h.item) == selected) {
        Some(i) => (i as i32 + delta).clamp(0, last),
        None if delta < 0 => last,
        None => 0,
    };
    Some(hits[at as usize].item)
}

/// One name a definition refers to: its first link and how often.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub kind: LinkKind,
    pub name: String,
    pub count: usize,
    /// The first link's index in the entry's links.
    pub link: usize,
}

/// A definition's outline: what it refers to, scripts and globals first,
/// in the order the source first names them.
pub fn references(links: &[Link]) -> Vec<Reference> {
    let mut out: Vec<Reference> = Vec::new();
    for (i, l) in links.iter().enumerate() {
        match out
            .iter_mut()
            .find(|r| r.kind == l.kind && r.name == l.name)
        {
            Some(r) => r.count += 1,
            None => out.push(Reference {
                kind: l.kind,
                name: l.name.clone(),
                count: 1,
                link: i,
            }),
        }
    }
    out.sort_by_key(|r| LinkKind::ALL.iter().position(|k| *k == r.kind));
    out
}

/// Where a name in a definition's text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goes {
    /// The entry's link with this index.
    Link(usize),
    /// A definition the map's text of the entry does not name.
    Item(Item),
}

/// Where the name at byte `at` of `text` goes: `text` is `e`'s source, or a
/// draft of it.
pub fn goes(l: &Loaded, e: &Entry, text: &str, at: usize) -> Option<Goes> {
    if text == e.source.source {
        let link = e.links.iter().position(|k| (k.start..k.end).contains(&at));
        return link.map(Goes::Link);
    }
    let word = word_at(text, at)?;
    let link = e.links.iter().position(|k| k.name == word);
    link.map(Goes::Link).or_else(|| l.find(word).filter(|i| *i != e.source.item).map(Goes::Item))
}

/// The atom byte `at` of `text` is in, without its quotes.
fn word_at(text: &str, at: usize) -> Option<&str> {
    let ends = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | ';');
    if text.get(at..)?.starts_with(ends) {
        return None;
    }
    let from = text[..at].rfind(ends).map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
    let to = text[at..].find(ends).map_or(text.len(), |i| at + i);
    (from < to).then(|| &text[from..to])
}

/// What **New** calls a global among the kinds of script.
pub const GLOBAL: &str = "global";

/// A definition with nothing in it yet, for **New**: a global that is
/// false, or a script of `kind` that does nothing.
pub fn starter(l: &Loaded, kind: &str, name: &str) -> String {
    if kind == GLOBAL {
        return format!("(global boolean {name} false)");
    }
    let index = l.catalog.script_kinds().iter().position(|k| k == kind);
    let gives = if index.is_some_and(|k| hs::script_kind_has_type(k as u16)) { "void " } else { "" };
    format!("(script {kind} {gives}{name}\n  none)")
}

/// Why `name` cannot be that of a new global, or (not `global`) script.
pub fn name_refusal(l: &Loaded, global: bool, name: &str) -> Option<&'static str> {
    let taken = |e: &Entry| matches!(e.source.item, Item::Global(_)) == global && e.source.name == name;
    if name.is_empty() {
        Some("Give it a name first")
    } else if name.len() > 31 {
        Some("A name is at most 31 letters")
    } else if name.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '"' | ';')) {
        Some("A name has no spaces, brackets, quotes or semicolons")
    } else if l.entries.iter().any(taken) {
        Some(if global { "The level has a global by that name" } else { "The level has a script by that name" })
    } else {
        None
    }
}

/// The definitions shown before the one showing, for **Back**.
#[derive(Clone, Debug, Default)]
pub struct History {
    at: Option<Item>,
    back: Vec<Item>,
}

/// The most steps **Back** keeps.
const HISTORY: usize = 32;

impl History {
    /// The selection as it is now, however it got there.
    pub fn note(&mut self, shown: Option<Item>) {
        let Some(shown) = shown else {
            return;
        };
        if self.at == Some(shown) {
            return;
        }
        if let Some(was) = self.at.replace(shown) {
            self.back.push(was);
            if self.back.len() > HISTORY {
                self.back.remove(0);
            }
        }
    }

    /// Where **Back** goes, if anywhere.
    pub fn last(&self) -> Option<Item> {
        self.back.last().copied()
    }

    /// Takes the step back; the next [`Self::note`] of it adds nothing.
    pub fn back(&mut self) -> Option<Item> {
        let to = self.back.pop()?;
        self.at = Some(to);
        Some(to)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What a draft belongs to: the map, whether it is a global, and the name.
/// Table indices are not part of it, since a compile may move them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub map: String,
    pub global: bool,
    pub name: String,
}

impl Key {
    pub fn of(map: &str, entry: &Entry) -> Self {
        Self {
            map: map.to_owned(),
            global: matches!(entry.source.item, Item::Global(_)),
            name: entry.source.name.clone(),
        }
    }

    /// The draft in words, as the unsaved-edits list and the history name
    /// it: `HaloScript draft <name> (<map>)`.
    pub fn title(&self) -> String {
        format!("HaloScript draft {} ({})", self.name, self.map)
    }
}

/// A compile a draft asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    /// `ScriptsTool::compiles` once it has run.
    pub compile: u64,
    /// The draft's revision that was sent.
    pub revision: u64,
    /// It writes the map (Save), rather than only checking.
    pub apply: bool,
}

/// One definition's source being edited.
#[derive(Clone, Debug)]
pub struct Draft {
    /// The map's source when the draft was started or last agreed with it.
    pub base: String,
    pub text: String,
    /// Counts changes to `text`.
    pub revision: u64,
    /// Changes the text widget's id when Studio replaces the text.
    pub widget: u64,
    /// The map's version changed and the draft has its own changes.
    pub conflict: bool,
    pub asked: Option<Asked>,
    pub caret: Caret,
    /// Selection and text undo for this definition.
    pub(crate) code_editor: crate::ui::kit::code::Editor,
}

/// Where the text widget's cursor is and what it is to do next.
#[derive(Clone, Debug, Default)]
pub struct Caret {
    /// The cursor's byte, as the widget last reported it.
    pub at: usize,
    /// A change for the widget to take.
    pub edit: Option<Edit>,
    /// Scroll to the cursor when the text is next drawn.
    pub reveal: bool,
    /// The keyboard stays with what asked, not the text.
    pub quiet: bool,
}

impl Draft {
    pub fn new(source: &str) -> Self {
        Self {
            base: source.to_owned(),
            text: source.to_owned(),
            revision: 0,
            widget: 0,
            conflict: false,
            asked: None,
            caret: Caret::default(),
            code_editor: Default::default(),
        }
    }

    pub fn changed(&self) -> bool {
        self.text != self.base
    }

    /// Whether dropping the draft would lose text: its own changes, which
    /// the map's source `now` (`None`: not read) does not hold.
    pub fn unsaved(&self, now: Option<&str>) -> bool {
        self.changed() && now != Some(self.text.as_str())
    }

    /// Takes `text` as the draft.
    pub fn replace(&mut self, text: &str) {
        self.text = text.to_owned();
        self.revision += 1;
        self.widget += 1;
        self.caret = Caret::default();
        self.code_editor = Default::default();
    }

    /// Takes an edit as one undo step and asks the widget to reveal it.
    pub fn apply(&mut self, edit: Edit) {
        crate::app::rules_edit::record_code_edit(&mut self.code_editor, &self.text, self.caret.at, &edit);
        if self.text != edit.text {
            self.revision += 1;
        }
        self.text.clone_from(&edit.text);
        self.caret.at = self.code_editor.buffer.primary().head;
        self.caret.edit = Some(edit);
        self.caret.reveal = true;
    }

    /// Brings `at` into view with the cursor on it. The keyboard stays where
    /// it is.
    pub fn look(&mut self, at: usize) {
        self.caret.at = at.min(self.text.len());
        (self.caret.reveal, self.caret.quiet) = (true, true);
    }

    /// Selects `from..to` and brings it into view.
    pub fn select(&mut self, from: usize, to: usize) {
        let clamp = |mut at: usize| {
            at = at.min(self.text.len());
            while !self.text.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        let (from, to) = (clamp(from), clamp(to));
        self.apply(Edit {
            text: self.text.clone(),
            cursor: to,
            select: Some((from, to)),
        });
    }

    /// Takes the map's version, dropping the draft's changes.
    pub fn take_map(&mut self, now: &str) {
        self.replace(now);
        self.base = now.to_owned();
        self.conflict = false;
        self.asked = None;
    }

    /// Keeps the draft's text over the map's new version.
    pub fn keep(&mut self, now: &str) {
        self.base = now.to_owned();
        self.conflict = false;
    }

    /// Follows the map's source for this definition. `saved` is the compile
    /// the draft asked for having written the map: the map's source is
    /// then the draft as the compiler prints it, comments and layout gone.
    pub fn follow(&mut self, now: &str, saved: bool) {
        let sent = self
            .asked
            .is_some_and(|a| a.apply && a.revision == self.revision);
        if saved && sent {
            if self.text != now {
                self.replace(now);
            }
            self.base = now.to_owned();
            self.conflict = false;
            // Taken once: a later change of the map's is not this save.
            if let Some(a) = &mut self.asked {
                a.apply = false;
            }
        } else if now == self.base {
            self.conflict = false;
        } else if self.text == now {
            self.base = now.to_owned();
            self.conflict = false;
        } else if !self.changed() {
            self.take_map(now);
        } else {
            self.conflict = true;
        }
    }
}

/// Where a compile problem's line and column (both 1-based, the column in
/// UTF-16 units, `hs::Message`) are in `text`, as a byte offset.
pub fn offset(text: &str, line: u32, column: u32) -> usize {
    crate::app::rules_edit::byte_at(
        text,
        ::rules::ide::Position {
            line: line.saturating_sub(1),
            character: column.saturating_sub(1),
        },
    )
}

/// The drafts, one a definition, kept while other definitions are shown.
pub type Drafts = BTreeMap<Key, Draft>;

#[cfg(test)]
#[path = "nav_tests.rs"]
mod tests;
