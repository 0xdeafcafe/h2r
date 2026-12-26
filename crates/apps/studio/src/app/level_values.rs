//! A tag's values for one level over its values everywhere
//! (docs/apps/studio/editor-tags.md, "Everywhere, or one level").
//!
//! A tag belongs to every map that uses it. An edit is for **Everywhere**
//! or for **Only** the level it is made on, and both can stand: the level's
//! value is a `set` line of a patch that names the map, over the line of a
//! patch for every map (`workspace::patch_layers`).
//!
//! - The reach in force ([`App::reach_in_force`]) is what the tag's header
//!   says: the last one chosen for the level, else the bench's.
//! - Each edit's reach is noted by the bytes it wrote ([`ReachNotes`]), so
//!   a choice made later changes later edits only. A field with a value of
//!   the level's own keeps it: an edit changes that value, whatever the
//!   header says, until it is moved.
//! - [`LevelIndex`] is what the packages give the map, by layer, read again
//!   when a package changes.
//! - [`App::field_values`] reads a field's value here and everywhere,
//!   [`App::level_move`] moves one between them, [`App::level_clear`]
//!   takes the level's away.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ::workspace::patch_layers::{self, Draft, in_list, same};
use ::workspace::patches::Filed;
use ::workspace::{SetLine, TagEdit};
use content::package::{MapScope, Maps};
use map::TagId;
use serde_json::{Value, json};
use tags::registry::Field;

use super::edit_lines::{self, Item, LineKind, Lines};
use super::edit_target::{self, TagsOf};
use super::field_addr::FieldPath;
use super::package_journal::ChangeRef;
use super::tag_api;
use super::tag_doc::TagDoc;
use crate::App;

pub use ::workspace::patch_layers::Layer as Reach;

/// The word the API and the packages' notes use.
pub fn word(r: Reach) -> &'static str {
    match r {
        Reach::Everywhere => "everywhere",
        Reach::Level => "level",
    }
}

pub fn from_word(s: &str) -> Option<Reach> {
    [Reach::Everywhere, Reach::Level].into_iter().find(|r| word(*r) == s)
}

/// The header's words: `Everywhere`, `Only zanzibar`.
pub fn label(r: Reach, map: &str) -> String {
    match r {
        Reach::Everywhere => "Everywhere".to_owned(),
        Reach::Level => format!("Only {map}"),
    }
}

#[derive(Clone, Copy, Debug)]
struct Noted {
    seq: u64,
    reach: Reach,
    /// The value was moved there, or its call said so: it goes there even
    /// where the level has a value of its own.
    asked: bool,
}

/// What each edit of a document was for, by the bytes it wrote.
#[derive(Debug, Default)]
pub struct ReachNotes {
    seq: u64,
    spans: BTreeMap<(TagId, u32, u32), Noted>,
}

impl ReachNotes {
    fn note(&mut self, tag: TagId, at: u32, len: u32, reach: Reach, asked: bool) {
        // A value that was moved stays moved while it is edited on.
        let noted = match self.of(tag, at, len) {
            Some(n) if n.asked && !asked => n,
            _ => Noted { seq: 0, reach, asked },
        };
        self.seq += 1;
        self.spans.insert((tag, at, len), Noted { seq: self.seq, ..noted });
    }

    /// The newest note over any of the bytes.
    fn of(&self, tag: TagId, at: u32, len: u32) -> Option<Noted> {
        self.spans
            .range((tag, 0, 0)..=(tag, u32::MAX, u32::MAX))
            .filter(|((_, a, l), _)| *a < at.saturating_add(len.max(1)) && at < a.saturating_add((*l).max(1)))
            .map(|(_, n)| *n)
            .max_by_key(|n| n.seq)
    }

    /// A value of a restored draft that was for every map.
    pub(super) fn everywhere(&mut self, tag: TagId, at: u32, len: u32) {
        self.note(tag, at, len, Reach::Everywhere, true);
    }

    /// The tag's edits are saved: a later one asks again.
    pub(super) fn settle(&mut self, tag: TagId) {
        for (_, n) in self.spans.range_mut((tag, 0, 0)..=(tag, u32::MAX, u32::MAX)) {
            n.asked = false;
        }
    }
}

/// One line a package gives the map.
#[derive(Clone, Debug)]
pub struct Held {
    pub package: String,
    pub patch: String,
    pub line: SetLine,
    /// The patch names its maps.
    pub level: bool,
}

/// The `set` lines the local packages give one map, as the build applies
/// them, by tag and path.
#[derive(Debug, Default)]
pub struct LevelIndex {
    fields: BTreeMap<(String, String), Vec<Held>>,
    /// The lists a patch for this map alone adds to, removes from or
    /// reorders: an entry's number there is not its number elsewhere.
    lists: BTreeSet<(String, String)>,
}

impl LevelIndex {
    /// The level's own value: the last line, when its patch names the map.
    pub fn level(&self, key: &(String, String)) -> Option<&Held> {
        self.fields.get(key)?.last().filter(|h| h.level)
    }

    pub fn everywhere(&self, key: &(String, String)) -> Option<&Held> {
        self.fields.get(key)?.iter().rev().find(|h| !h.level)
    }

    /// What the packages other than `pkg` give.
    pub(super) fn without(&self, key: &(String, String), pkg: &str) -> Option<&Held> {
        self.fields.get(key)?.iter().rev().find(|h| h.package != pkg)
    }

    /// The level's own list that `path` is in, if one is.
    pub fn own_list(&self, tag: &str, path: &str) -> Option<&str> {
        self.lists.iter().find(|(t, l)| t == tag && (l == path || in_list(path, l))).map(|(_, l)| l.as_str())
    }

    /// The tags with a value of this level's own, for the gold dot, and how
    /// many each has.
    pub fn tags(&self) -> BTreeMap<&str, usize> {
        let mut out = BTreeMap::new();
        for ((tag, _), held) in &self.fields {
            if held.last().is_some_and(|h| h.level) {
                *out.entry(tag.as_str()).or_default() += 1;
            }
        }
        for (tag, _) in &self.lists {
            *out.entry(tag.as_str()).or_default() += 1;
        }
        out
    }
}

/// A field's value on the open level and on every other map.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldValues {
    pub tag: TagId,
    pub tag_ref: String,
    /// The field as an edit line names it.
    pub path: String,
    /// What the tab shows.
    pub here: Value,
    /// None where it cannot be told: `why` says so.
    pub everywhere: Option<Value>,
    pub why: Option<String>,
    pub disc: Value,
    /// Which layer the value here is of; none when it is the disc's.
    pub reach: Option<Reach>,
    /// The value here is not saved yet.
    pub unsaved: bool,
    /// The package and patch that hold it, when they do.
    pub package: Option<String>,
    pub patch: Option<String>,
}

/// What a list holds of the open level's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListLevel {
    /// The values in it, its nested lists' included.
    pub values: usize,
    /// Its entries were added, removed or reordered for the level alone.
    pub entries: bool,
}

impl ListLevel {
    /// The bar's words: `its entries and 2 values only in this map`.
    pub fn words(&self) -> String {
        let values = match self.values {
            1 => "1 value".to_owned(),
            n => format!("{n} values"),
        };
        match (self.entries, self.values) {
            (true, 0) => "its entries only in this map".to_owned(),
            (true, _) => format!("its entries and {values} only in this map"),
            _ => format!("{values} only in this map"),
        }
    }
}

impl FieldValues {
    pub fn is_level(&self) -> bool {
        self.reach == Some(Reach::Level)
    }

    /// The row's grey words: `7.0 everywhere else`.
    pub fn words(&self) -> Option<String> {
        let v = self.everywhere.as_ref().filter(|_| self.is_level())?;
        let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
        Some(format!("{v} everywhere else"))
    }
}

/// What a list of the level's values was read for ([`App::level_stamp`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    map: Option<String>,
    load: Option<u64>,
    reach: Option<Reach>,
    /// The document's edits, the packages' and the values moved.
    revs: [u64; 3],
}

fn why_own(list: &str) -> String {
    format!("this level has its own entries in {list}, so a value in them is the level's")
}

/// The path an edit line names the field at `path` by, with the field and
/// its element's address.
fn line_path(doc: &TagDoc, tag: TagId, path: &str) -> Result<(FieldPath, u32, Field), String> {
    let asked = FieldPath::new(path);
    let (at, layout, f) = tag_api::resolve(doc, tag, asked.descriptor().as_str())?;
    let element = FieldPath::new(tag_api::named_path(doc, tag, asked.element_path())?);
    let named = element.of_field(&layout, &f);
    Ok((if asked.is_data() { named.data() } else { named }, at, f))
}

/// The value of a field's bytes in the form its edit line takes.
fn line_value(doc: &TagDoc, tag: TagId, path: &FieldPath, at: u32, f: &Field, bytes: Option<Vec<u8>>) -> Value {
    match bytes {
        None => Value::Null,
        Some(b) if path.is_data() || path.offset().is_some() => json!(::workspace::hex_text(&b)),
        Some(b) => tag_api::value_of(doc, tag, at, f, &b),
    }
}

/// A data reference's payload as the disc has it.
fn disc_payload(doc: &TagDoc, tag: TagId, pair: u32) -> Option<Vec<u8>> {
    let p = doc.read_disc(tag, pair, 8)?;
    let word = |at: usize| u32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
    match word(0) {
        0 => Some(Vec::new()),
        n => doc.read_disc(tag, word(4), n),
    }
}

impl App {
    /// What an edit of `tag` (`<group>:<path>`) is for: the last choice made
    /// for the map document `of` is of, else where the bench's edits go.
    pub fn reach_in_force(&self, of: TagsOf, tag: &str) -> Reach {
        let map = self.map_of(of);
        if let Some(r) = map.as_ref().and_then(|m| self.edits.reach.get(m)) {
            return *r;
        }
        match self.resolve_of(of) {
            TagsOf::Browsed => Reach::Level,
            TagsOf::Open => match self.default_maps(tag) {
                Maps::Names(_) => Reach::Level,
                Maps::Scope(_) => Reach::Everywhere,
            },
        }
    }

    /// The header's choice, for the map the Tags tool shows: the edits from
    /// here on.
    pub fn set_reach(&mut self, reach: Reach) -> Result<(), String> {
        let map = self.map_of(self.shown_of()).ok_or("open a map first")?;
        self.edits.reach.insert(map, reach);
        Ok(())
    }

    /// Note what the edit made since `was` (`TagDoc::undo_len`,
    /// `TagDoc::rev`) is for: the reach in force. Called before its steps
    /// are squashed into one.
    pub(super) fn note_reach(&mut self, of: TagsOf, was: (usize, u64)) {
        let doc = self.tags_of(of);
        if doc.rev() == was.1 {
            return;
        }
        // A drag goes on in the step it began.
        let mark = if doc.undo_len() > was.0 { was.0 } else { doc.undo_len().saturating_sub(1) };
        let written = doc.written_since(mark);
        let force: Vec<Reach> = written
            .iter()
            .map(|(t, _)| self.reach_in_force(of, &edit_lines::tag_ref(self.tags_of(of), *t).unwrap_or_default()))
            .collect();
        let notes = self.fresh_notes(of);
        for ((tag, spans), reach) in written.into_iter().zip(force) {
            for (at, len) in spans {
                notes.reaches.note(tag, at, len, reach, false);
            }
        }
    }

    /// The unsaved value of the field at `path` is for `reach`.
    pub(crate) fn ask_reach(&mut self, tag: TagId, path: &str, reach: Reach) -> Result<(), String> {
        let of = self.shown_of();
        let a = tag_api::addr(self.tags_of(of), tag, path)?;
        self.fresh_notes(of).reaches.note(tag, a.at, a.len, reach, true);
        // The recovery file says which lines are for every map.
        self.sync_edit_lines();
        Ok(())
    }

    /// What the packages give `map`, by layer; kept until a package changes.
    pub(crate) fn level_index(&mut self, map: &str) -> Arc<LevelIndex> {
        if !self.edits.uses_target() {
            return Arc::default();
        }
        let rev = self.package_sets.rev();
        if let Some((m, r, index)) = &self.edits.level_index
            && m == map
            && *r == rev
        {
            return index.clone();
        }
        let mut out = LevelIndex::default();
        for (package, p) in self.patches_on(map) {
            let level = matches!(p.maps, Maps::Names(_));
            for b in &p.block {
                // A line before the change counted other entries.
                out.fields.retain(|(t, path), _| *t != p.tag || !in_list(path, &b.path));
                if level {
                    out.lists.insert((p.tag.clone(), b.path.clone()));
                }
            }
            for l in p.set {
                out.fields.entry((p.tag.clone(), l.path.clone())).or_default().push(Held {
                    package: package.clone(),
                    patch: p.id.clone(),
                    line: l,
                    level,
                });
            }
        }
        let index = Arc::new(out);
        // Reading a package can itself note one that changed.
        self.edits.level_index = Some((map.to_owned(), self.package_sets.rev(), index.clone()));
        index
    }

    /// What tag `e`'s `block` lines are for: the level where one is in a
    /// list the level has its own entries in, else the reach in force.
    pub(super) fn block_reach(&self, of: TagsOf, index: &LevelIndex, e: &TagEdit) -> Reach {
        if e.block.iter().any(|b| index.own_list(&e.tag, &b.path).is_some()) {
            return Reach::Level;
        }
        self.reach_in_force(of, &e.tag)
    }

    /// What each `set` line of `lines` is for, by tag and line path.
    pub(super) fn line_reaches(
        &self,
        of: TagsOf,
        index: &LevelIndex,
        lines: &Lines,
    ) -> BTreeMap<(String, String), Reach> {
        let sets = lines.items.iter().filter(|i| i.kind == LineKind::Set);
        sets.map(|i| ((i.tag_ref.clone(), i.line.clone()), self.line_reach(of, index, lines, i))).collect()
    }

    fn line_reach(&self, of: TagsOf, index: &LevelIndex, lines: &Lines, i: &Item) -> Reach {
        if index.own_list(&i.tag_ref, &i.line).is_some() {
            return Reach::Level;
        }
        // An entry of a list that changed goes where the change goes.
        if let Some(e) = lines.edits.iter().find(|e| e.tag == i.tag_ref)
            && e.block.iter().any(|b| in_list(&i.line, &b.path))
        {
            return self.block_reach(of, index, e);
        }
        let noted = self.notes_ref(of).reaches.of(i.addr.tag, i.addr.at, i.addr.len);
        match noted {
            Some(n) if n.asked => n.reach,
            _ if index.level(&(i.tag_ref.clone(), i.line.clone())).is_some() => Reach::Level,
            Some(n) => n.reach,
            None => self.reach_in_force(of, &i.tag_ref),
        }
    }

    /// File the draft of `map` in `list`, each value for the maps it is for
    /// (`workspace::patch_layers::file_layers`). The maps in words come with
    /// it, for the receipt. `forced`: the Save asked for one layer for all.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn file_layers(
        &self,
        of: TagsOf,
        map: &str,
        pkg: &str,
        list: &mut Vec<::workspace::patches::Patch>,
        lines: &Lines,
        index: &LevelIndex,
        resets: &[(String, String)],
        reaches: &dyn Fn(&Maps) -> bool,
        forced: Option<Reach>,
    ) -> (Filed, String) {
        let mut layers = self.line_reaches(of, index, lines);
        let mut blocks: BTreeMap<&str, Reach> =
            lines.edits.iter().map(|e| (e.tag.as_str(), self.block_reach(of, index, e))).collect();
        if let Some(f) = forced {
            // Entries of a list of the level's own have no place elsewhere.
            for ((tag, path), r) in &mut layers {
                if index.own_list(tag, path).is_none() {
                    *r = f;
                }
            }
            for e in &lines.edits {
                if e.block.iter().all(|b| index.own_list(&e.tag, &b.path).is_none()) {
                    blocks.insert(e.tag.as_str(), f);
                }
            }
        }
        // The disc's value of each line: the value itself where the draft is
        // back at it.
        let mut disc = BTreeMap::new();
        for e in &lines.edits {
            for l in &e.set {
                let back = lines.items.iter().any(|i| i.reset && i.tag_ref == e.tag && i.line == l.path);
                let v = if back { Some(l.value.clone()) } else { l.from.clone() };
                disc.insert((e.tag.clone(), l.path.clone()), v);
            }
        }
        let own = || Maps::Names(vec![map.to_owned()]);
        let filed = patch_layers::file_layers(
            list,
            &lines.edits,
            resets,
            &Draft {
                map,
                reaches,
                blocks: &|t| match blocks.get(t) {
                    Some(Reach::Everywhere) => Maps::Scope(MapScope::All),
                    _ => own(),
                },
                layer: &|t, p| layers.get(&(t.to_owned(), p.to_owned())).copied().unwrap_or(Reach::Level),
                under: &|t, p| {
                    let key = (t.to_owned(), p.to_owned());
                    match index.without(&key, pkg) {
                        Some(h) => Some(h.line.value.clone()),
                        None => disc.get(&key).cloned().flatten(),
                    }
                },
            },
        );
        let level = layers.values().filter(|r| **r == Reach::Level).count();
        let words = match (level, layers.len() - level) {
            (0, 0) => edit_target::maps_words(&match blocks.values().next() {
                Some(Reach::Everywhere) => Maps::Scope(MapScope::All),
                _ => own(),
            }),
            (0, _) => edit_target::maps_words(&Maps::Scope(MapScope::All)),
            (_, 0) => edit_target::maps_words(&own()),
            (n, _) => format!("every map, {n} for {}", edit_target::maps_words(&own())),
        };
        (filed, words)
    }

    /// The field at `path` of a tag the Tags tool shows: its value on this
    /// level and everywhere.
    pub(crate) fn field_values(&mut self, tag: TagId, path: &str) -> Result<FieldValues, String> {
        let of = self.shown_of();
        let map = self.map_of(of).ok_or("open a map first")?;
        let index = self.level_index(&map);
        let lines = edit_lines::of_one(self.tags_of(of), tag);
        self.values_of(of, &index, &lines, tag, path)
    }

    fn values_of(
        &self,
        of: TagsOf,
        index: &LevelIndex,
        lines: &Lines,
        tag: TagId,
        path: &str,
    ) -> Result<FieldValues, String> {
        let doc = self.tags_of(of);
        let tag_ref = edit_lines::tag_ref(doc, tag).ok_or("the map gives the tag no path, so no package can hold its values")?;
        let (line, at, f) = line_path(doc, tag, path)?;
        let a = tag_api::addr(doc, tag, path)?;
        let read = |bytes| line_value(doc, tag, &line, at, &f, bytes);
        let here = read(doc.read(tag, a.at, a.len));
        let item = lines.items.iter().find(|i| i.kind == LineKind::Set && i.addr.tag == tag && i.line == line.as_str());
        let key = (tag_ref.clone(), line.as_str().to_owned());
        let changed = item.map(|i| self.line_reach(of, index, lines, i));
        let own = index.own_list(&tag_ref, line.as_str());
        let moved = lines.edits.iter().any(|e| e.tag == tag_ref && e.block.iter().any(|b| in_list(line.as_str(), &b.path)));
        let disc = match item {
            // The element that lay here on the disc is another.
            _ if moved => Value::Null,
            _ if line.is_data() => read(disc_payload(doc, tag, at + f.offset)),
            Some(i) if !i.disc.is_null() => i.disc.clone(),
            _ => read(doc.read_disc(tag, a.at, a.len)),
        };
        let held = index.everywhere(&key).and_then(|h| serde_json::to_value(&h.line.value).ok());
        let (everywhere, why) = match own {
            Some(list) => (None, Some(why_own(list))),
            None if moved => (None, Some("its list has unsaved changes, so its entries' numbers here are not those everywhere".to_owned())),
            None if changed == Some(Reach::Everywhere) => (Some(here.clone()), None),
            None => (Some(held.clone().unwrap_or_else(|| disc.clone())), None),
        };
        let apart = |v: &Option<Value>| v.as_ref().is_none_or(|v| !same_json(v, &here));
        let reach = match changed {
            Some(Reach::Everywhere) => Some(Reach::Everywhere),
            Some(Reach::Level) if apart(&everywhere) => Some(Reach::Level),
            None if own.is_some() || index.level(&key).is_some() => Some(Reach::Level),
            _ => held.is_some().then_some(Reach::Everywhere),
        };
        let from = match (item, reach) {
            (None, Some(Reach::Level)) => index.level(&key),
            (None, Some(Reach::Everywhere)) => index.everywhere(&key),
            _ => None,
        };
        Ok(FieldValues {
            tag,
            path: key.1.clone(),
            here,
            everywhere,
            why,
            disc,
            reach,
            unsaved: item.is_some(),
            package: from.map(|h| h.package.clone()),
            patch: from.map(|h| h.patch.clone()),
            tag_ref,
        })
    }

    /// What [`Self::level_values`] answers from: the same until one of
    /// them may differ.
    pub(crate) fn level_stamp(&self) -> Stamp {
        let of = self.shown_of();
        let doc = self.tags_of(of);
        let map = self.map_of(of);
        Stamp {
            reach: map.as_ref().and_then(|m| self.edits.reach.get(m)).copied(),
            map,
            load: doc.for_rev,
            revs: [doc.rev(), self.package_sets.rev(), self.notes_ref(of).reaches.seq],
        }
    }

    /// Every value of the shown map's own, saved or not, of tag `only` or
    /// of every tag, by tag and path.
    pub(crate) fn level_values(&mut self, only: Option<TagId>) -> Result<Vec<FieldValues>, String> {
        let of = self.shown_of();
        let map = self.map_of(of).ok_or("open a map first")?;
        let index = self.level_index(&map);
        let doc = self.tags_of(of);
        let mut lines = match only {
            Some(t) => BTreeMap::from([(t, edit_lines::of_one(doc, t))]),
            None => {
                let changed = doc.tags().iter().filter(|t| doc.is_changed(t.id));
                changed.map(|t| (t.id, edit_lines::of_one(doc, t.id))).collect()
            }
        };
        let mut asked: BTreeSet<(TagId, String)> = BTreeSet::new();
        for (tag, l) in &lines {
            let sets = l.items.iter().filter(|i| i.kind == LineKind::Set);
            asked.extend(sets.map(|i| (*tag, i.line.clone())));
        }
        for (tag_ref, path) in index.fields.keys() {
            if index.level(&(tag_ref.clone(), path.clone())).is_none() && index.own_list(tag_ref, path).is_none() {
                continue;
            }
            if let Some(tag) = edit_target::tag_by_ref(doc, tag_ref)
                && only.is_none_or(|o| o == tag)
            {
                asked.insert((tag, path.clone()));
            }
        }
        let mut out = Vec::new();
        for (tag, path) in asked {
            let l = lines.entry(tag).or_default();
            // A line whose field is gone (its entry was removed) is no row.
            if let Ok(v) = self.values_of(of, &index, l, tag, &path)
                && v.is_level()
            {
                out.push(v);
            }
        }
        out.sort_by(|a, b| (&a.tag_ref, &a.path).cmp(&(&b.tag_ref, &b.path)));
        Ok(out)
    }

    /// What each of `lists` of a tag holds of the open level's own, for the
    /// lists that hold any: a folded list says so on its bar.
    pub(crate) fn list_levels(&mut self, tag: TagId, lists: &[String]) -> Result<BTreeMap<String, ListLevel>, String> {
        let of = self.shown_of();
        let map = self.map_of(of).ok_or("open a map first")?;
        let index = self.level_index(&map);
        let values = self.level_values(Some(tag))?;
        let doc = self.tags_of(of);
        let Some(tag_ref) = edit_lines::tag_ref(doc, tag) else { return Ok(BTreeMap::new()) };
        let edits = edit_lines::of_one(doc, tag).edits;
        let changed = |list: &str| {
            let mut own = edits.iter().filter(|e| e.tag == tag_ref && e.block.iter().any(|b| b.path == list));
            own.any(|e| self.block_reach(of, &index, e) == Reach::Level)
        };
        let of_list = |list: &String| {
            let l = ListLevel {
                values: values.iter().filter(|v| in_list(&v.path, list)).count(),
                entries: index.own_list(&tag_ref, list).is_some() || changed(list),
            };
            (l != ListLevel::default()).then(|| (list.clone(), l))
        };
        Ok(lists.iter().filter_map(of_list).collect())
    }

    /// Take the level's own value of a field away: it is what it is
    /// everywhere again. An edit, one undo step, saved with the draft.
    pub(crate) fn level_clear(&mut self, tag: TagId, path: &str) -> Result<FieldValues, String> {
        let v = self.field_values(tag, path)?;
        if let Some(why) = &v.why {
            return Err(why.clone());
        }
        if !v.is_level() {
            return Err(format!("{} has no value of this level's own", v.path));
        }
        let every = v.everywhere.clone().ok_or("what it is everywhere is not known")?;
        if every.is_null() {
            return Err("the value everywhere cannot be read".into());
        }
        if same_json(&every, &v.here) {
            // The two are one value: only the level's line goes.
            self.refile(&v, Reach::Level)?;
        } else {
            let edit = TagEdit {
                tag: v.tag_ref.clone(),
                was: None,
                block: Vec::new(),
                set: vec![SetLine::from_json(&v.path, &every)?],
            };
            self.tag_step(format!("{} as it is everywhere", v.path), |app| {
                match edit_target::apply_edit(app.shown_tags_mut(), &edit).into_iter().next() {
                    Some(why) => Err(why),
                    None => Ok(()),
                }
            })?;
            // Saved, the level has a line of its own still: Save takes it out.
            if self.field_values(tag, path)?.unsaved {
                self.ask_reach(tag, path, Reach::Level)?;
            }
        }
        self.field_values(tag, path)
    }

    /// Move the value of a field to the level alone, or to everywhere. An
    /// unsaved value is saved there; one that is saved moves in its package
    /// at once, and the change is the package's history to take back.
    pub(crate) fn level_move(
        &mut self,
        tag: TagId,
        path: &str,
        to: Reach,
    ) -> Result<(FieldValues, Option<ChangeRef>), String> {
        let v = self.field_values(tag, path)?;
        if let Some(why) = &v.why {
            return Err(why.clone());
        }
        if v.reach.is_none() {
            return Err(format!("{} has the disc's value: there is none of ours to move", v.path));
        }
        if v.reach == Some(to) {
            return Err(match to {
                Reach::Everywhere => format!("{} has this value everywhere already", v.path),
                Reach::Level => format!("{} has this value on this level only already", v.path),
            });
        }
        let change = if v.unsaved {
            self.ask_reach(tag, path, to)?;
            None
        } else {
            self.refile(&v, to)?
        };
        Ok((self.field_values(tag, path)?, change))
    }

    /// Put the saved value `v` in layer `to` of the package that holds it.
    fn refile(&mut self, v: &FieldValues, to: Reach) -> Result<Option<ChangeRef>, String> {
        let map = self.map_of(self.shown_of()).ok_or("open a map first")?;
        let pkg = v.package.clone().ok_or("no package here holds the value")?;
        let index = self.level_index(&map);
        let key = (v.tag_ref.clone(), v.path.clone());
        let class = self.map_classes().ok().and_then(|c| c.get(&map).copied());
        let reaches = |m: &Maps| match m {
            Maps::Scope(MapScope::All) => true,
            Maps::Scope(s) => class.is_none_or(|c| c == *s),
            Maps::Names(n) => n.iter().any(|x| x.eq_ignore_ascii_case(&map)),
        };
        let mut list = self.patches_read(&pkg)?;
        if to == Reach::Level && !v.is_level() {
            patch_layers::keep_for(&mut list, &v.tag_ref, &v.path, &map, &reaches)?;
        } else {
            let held = index.level(&key).ok_or("the level's own value is not in a package")?;
            let disc = SetLine::from_json(&v.path, &v.disc)?.value;
            let resets = if same(&disc, &held.line.value) { vec![key.clone()] } else { Vec::new() };
            let edit =
                TagEdit { tag: v.tag_ref.clone(), was: None, block: Vec::new(), set: vec![held.line.clone()] };
            let under = index.without(&key, &pkg).map_or(disc, |h| h.line.value.clone());
            patch_layers::file_layers(
                &mut list,
                &[edit],
                &resets,
                &Draft {
                    map: &map,
                    reaches: &reaches,
                    blocks: &|_| Maps::Names(vec![map.clone()]),
                    layer: &|_, _| to,
                    under: &|_, _| Some(under.clone()),
                },
            );
        }
        let where_to = match to {
            Reach::Everywhere => "everywhere".to_owned(),
            Reach::Level => format!("only on {map}"),
        };
        let name = format!("{} {where_to}", FieldPath::new(v.path.as_str()).words());
        let note = ::workspace::journal::Note { name: Some(name), ..Default::default() };
        self.patches_write_recorded(&pkg, &list, note, Vec::new()).map(|(_, change)| change)
    }
}

/// [`same`] of two values as JSON.
fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_json(a, b)),
        _ => a == b || matches!((a.as_f64(), b.as_f64()), (Some(x), Some(y)) if x == y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_edit_of_a_field_says_what_it_is_for() {
        let tag = TagId(1);
        let mut n = ReachNotes::default();
        assert!(n.of(tag, 0, 4).is_none());
        n.note(tag, 0, 16, Reach::Level, false);
        n.note(tag, 4, 4, Reach::Everywhere, false);
        assert_eq!(n.of(tag, 0, 4).unwrap().reach, Reach::Level);
        assert_eq!(n.of(tag, 4, 4).unwrap().reach, Reach::Everywhere);
        assert!(n.of(tag, 16, 4).is_none());
        assert!(n.of(TagId(2), 4, 4).is_none());
    }

    #[test]
    fn a_moved_value_stays_moved_until_it_is_saved() {
        let tag = TagId(1);
        let mut n = ReachNotes::default();
        n.note(tag, 0, 4, Reach::Everywhere, true);
        n.note(tag, 0, 4, Reach::Level, false);
        assert_eq!(n.of(tag, 0, 4).unwrap().reach, Reach::Everywhere);
        n.settle(tag);
        n.note(tag, 0, 4, Reach::Level, false);
        assert_eq!(n.of(tag, 0, 4).unwrap().reach, Reach::Level);
    }

    #[test]
    fn a_lists_own_reads_in_words() {
        let words = |values, entries| ListLevel { values, entries }.words();
        assert_eq!(words(1, false), "1 value only in this map");
        assert_eq!(words(0, true), "its entries only in this map");
        assert_eq!(words(2, true), "its entries and 2 values only in this map");
    }

    #[test]
    fn a_reach_reads_in_words() {
        assert_eq!(label(Reach::Level, "zanzibar"), "Only zanzibar");
        assert_eq!(from_word("everywhere"), Some(Reach::Everywhere));
        assert_eq!(from_word("here"), None);
    }
}
