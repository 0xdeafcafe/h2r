//! Unsaved string edits, owned by the app: the Text pane and the agent API
//! (`strings.set {stage: true}`, `strings.draft.*`) draft into it, and a
//! switch of map, language or package never drops one. A draft is keyed by
//! map, language, string id and the package a save writes to
//! (docs/apps/studio/agent-api/agent-api-extensions.md, "Strings").
//!
//! Each draft keeps when it last changed, and while a journal is set (a
//! window run, `App::start_draft_journal`) every change writes the drafts
//! to it, so a run that does not end leaves them to recover
//! (`app/draft_journal.rs`).
//!
//! Undo and Redo on the Strings page step through the drafts
//! (`EditOwner::Strings`). A save does not end that: Undo after one brings
//! the words that were there before back as a draft.

use std::collections::BTreeMap;
#[cfg(feature = "native")]
use std::path::PathBuf;

mod restart;
pub(super) use restart::KeptDrafts;

/// One drafted string: the map and language it is for, the id in the
/// canonical hex `strings.list` gives, and the package a save writes to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize)]
pub struct DraftKey {
    pub map: String,
    pub language: String,
    pub id: String,
    pub package: String,
}

/// Which drafts to read, save or discard: every field set must match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftFilter {
    pub map: Option<String>,
    pub language: Option<String>,
    pub id: Option<String>,
    pub package: Option<String>,
}

impl DraftFilter {
    pub fn is_empty(&self) -> bool {
        self.map.is_none() && self.language.is_none() && self.id.is_none() && self.package.is_none()
    }

    pub fn matches(&self, key: &DraftKey) -> bool {
        let is = |want: &Option<String>, have: &str| want.as_deref().is_none_or(|w| w == have);
        is(&self.map, &key.map)
            && is(&self.language, &key.language)
            && is(&self.id, &key.id)
            && is(&self.package, &key.package)
    }
}

/// The drafts of one map, language and package: one row of the
/// unsaved-edits list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftGroup {
    pub map: String,
    pub language: String,
    pub package: String,
}

impl DraftGroup {
    /// The filter that picks this group's drafts.
    pub fn filter(&self) -> DraftFilter {
        DraftFilter {
            map: Some(self.map.clone()),
            language: Some(self.language.clone()),
            package: Some(self.package.clone()),
            id: None,
        }
    }
}

/// How many steps Undo keeps.
const STEPS: usize = 200;

/// What one draft was before a step.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
struct Change {
    key: DraftKey,
    /// `None` is no draft: the game shows what the map or the package has.
    was: Option<String>,
    /// What the game showed then, if it is known: once a save has changed
    /// that, going back to it takes a draft.
    shown: Option<String>,
}

/// One undo step: its name ("Edit flag_taken") and what it changed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
struct Step {
    name: String,
    changes: Vec<Change>,
}

/// A change of the level's names (`App::string_apply`), in its place among
/// the steps of the words.
#[derive(Clone, Copy, Debug)]
struct NameStep {
    /// The number the map's step has.
    serial: u64,
    /// How many steps of the words were made before it.
    after: usize,
    undone: bool,
}

#[derive(Default)]
pub struct StringDrafts {
    drafts: BTreeMap<DraftKey, String>,
    /// The group Review in the unsaved-edits list asked the Strings page
    /// to show, until the page takes it (`ui::screens::strings`).
    pub show: Option<DraftGroup>,
    /// The group the Strings page lists (its map, language and package),
    /// set each frame the page draws its list: what File > Save and Cmd+S
    /// write there (`App::save_shown_strings`). **Save all** on the page
    /// writes the rest.
    pub listed: Option<DraftGroup>,
    /// When each draft last changed, in Unix seconds: what the journal
    /// keeps and the recovery list shows.
    stamps: BTreeMap<DraftKey, u64>,
    /// The journal every change is written to, while one is set
    /// (`draft_journal::JOURNAL`).
    #[cfg(feature = "native")]
    pub(crate) journal: Option<PathBuf>,
    /// Drafts a run that did not end left in its journal, not yet put back
    /// or dropped: Home's recovery list (`draft_journal`).
    #[cfg(feature = "native")]
    pub(crate) recovered: Vec<super::draft_journal::Recovered>,
    /// What the previous window's journal held when it was set aside.
    #[cfg(feature = "native")]
    pub(super) previous_journal: super::draft_journal::Previous,
    /// The window can hold the process open if the restart checkpoint
    /// cannot be written.
    #[cfg(feature = "native")]
    pub(super) carry_on_restart: bool,
    /// Bumped by each string write (`strings.set`, `strings.reset`,
    /// `strings.draft.save`): the Strings page lists again when it moves,
    /// so a save from the menu or the agent API never leaves the old text
    /// showing.
    revision: u64,
    /// Also includes typing, undo and discard. Re-filtering a table does
    /// not require rereading the level's language tables.
    edits: u64,
    undo: Vec<Step>,
    redo: Vec<Step>,
    names: Vec<NameStep>,
    /// The draft that is being typed: what is typed next is the same step.
    typing: Option<DraftKey>,
}

impl StringDrafts {
    /// Draft `text` for `key`, one undo step.
    pub fn set(&mut self, key: DraftKey, text: String) {
        if self.drafts.get(&key) == Some(&text) {
            return;
        }
        let name = format!("Edit {}", key.id);
        self.push(name, vec![self.now(&key, None)]);
        self.put(&key, Some(text));
    }

    /// Draft `texts`, all as the one undo step `name`. How many changed.
    pub fn set_many(&mut self, texts: Vec<(DraftKey, String)>, name: String) -> usize {
        let texts: Vec<_> = texts.into_iter().filter(|(key, text)| self.drafts.get(key) != Some(text)).collect();
        if texts.is_empty() {
            return 0;
        }
        self.push(name, texts.iter().map(|(key, _)| self.now(key, None)).collect());
        let changed = texts.len();
        for (key, text) in texts {
            self.put(&key, Some(text));
        }
        changed
    }

    /// What the page's field holds for `key`, whose name is `name`: `None`
    /// when that is what the game shows already (`shown`). All that is
    /// typed until [`Self::seal`] is one step.
    pub fn typed(&mut self, key: &DraftKey, text: Option<String>, shown: &str, name: &str) {
        if self.get(key) == text.as_deref() {
            return;
        }
        if self.typing.as_ref() != Some(key) || self.undo.is_empty() {
            self.push(format!("Edit {name}"), vec![self.now(key, Some(shown))]);
            self.typing = Some(key.clone());
        }
        self.put(key, text);
    }

    /// Drop `key`'s draft, one step. `shown` is what the game shows, where
    /// that is known.
    pub fn put_back(&mut self, key: &DraftKey, shown: Option<&str>, name: &str) {
        if self.drafts.contains_key(key) {
            self.push(format!("Put back {name}"), vec![self.now(key, shown)]);
            self.put(key, None);
        }
    }

    /// The typing is over: the next edit is a step of its own.
    pub fn seal(&mut self) {
        self.typing = None;
    }

    fn now(&self, key: &DraftKey, shown: Option<&str>) -> Change {
        Change { key: key.clone(), was: self.drafts.get(key).cloned(), shown: shown.map(str::to_owned) }
    }

    fn push(&mut self, name: String, changes: Vec<Change>) {
        self.typing = None;
        self.redo.clear();
        self.names.retain(|n| !n.undone);
        if self.undo.len() == STEPS {
            self.undo.remove(0);
            for n in &mut self.names {
                n.after = n.after.saturating_sub(1);
            }
        }
        self.undo.push(Step { name, changes });
    }

    fn put(&mut self, key: &DraftKey, text: Option<String>) {
        match text {
            Some(text) => self.set_at(key.clone(), text, super::dates::now()),
            None => {
                self.remove(key);
            }
        }
    }

    /// The level's names were changed, as step `serial` of the map.
    pub(super) fn names_changed(&mut self, serial: u64) {
        self.typing = None;
        self.redo.clear();
        self.names.retain(|n| !n.undone);
        self.names.push(NameStep { serial, after: self.undo.len(), undone: false });
    }

    /// The change of the level's names that Undo (`undo`), or Redo, comes to
    /// before the next step of the words.
    pub(super) fn next_names(&self, undo: bool) -> Option<u64> {
        let made = self.undo.len();
        let next = if undo {
            self.names.iter().rev().find(|n| !n.undone).filter(|n| n.after >= made)
        } else {
            self.names.iter().find(|n| n.undone).filter(|n| n.after <= made || self.redo.is_empty())
        };
        next.map(|n| n.serial)
    }

    /// Undo (`undo`), or Redo, took step `serial` of the names.
    pub(super) fn names_stepped(&mut self, serial: u64, undo: bool) {
        if let Some(n) = self.names.iter_mut().find(|n| n.serial == serial) {
            n.undone = undo;
        }
    }

    pub fn can_step(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// The names of the steps, the next one to take first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = &str> {
        let steps = if undo { &self.undo } else { &self.redo };
        steps.iter().rev().map(|s| s.name.as_str())
    }

    /// Take one step back, or forward again. Its name.
    pub fn step(&mut self, undo: bool) -> Option<String> {
        self.typing = None;
        let step = if undo { self.undo.pop() } else { self.redo.pop() }?;
        // What a draft goes back to is what the step that comes back here
        // was changed from.
        let back = step.changes.iter().map(|c| self.now(&c.key, c.shown.as_deref())).collect();
        for c in &step.changes {
            self.put(&c.key, c.was.clone());
        }
        let name = step.name.clone();
        let to = if undo { &mut self.redo } else { &mut self.undo };
        to.push(Step { name: step.name, changes: back });
        Some(name)
    }

    /// `key`'s text was written to its package: its draft is spent, and a
    /// step back to what the game showed before is a draft of that.
    pub(crate) fn saved(&mut self, key: &DraftKey) {
        self.remove(key);
        self.typing = None;
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            for c in step.changes.iter_mut().filter(|c| c.key == *key && c.was.is_none()) {
                c.was = c.shown.take();
            }
            step.changes.retain(|c| c.key != *key || c.was.is_some());
        }
        self.undo.retain(|s| !s.changes.is_empty());
        self.redo.retain(|s| !s.changes.is_empty());
        self.wrote();
    }

    /// `key`'s text was written to its package with no draft of it first,
    /// one step. Undo brings back what the game showed before, `was`, as a
    /// draft.
    pub(crate) fn written_over(&mut self, key: &DraftKey, was: String) {
        self.saved(key);
        self.push(format!("Edit {}", key.id), vec![Change { key: key.clone(), was: Some(was), shown: None }]);
    }

    /// The package's own text for `key`, which was `words`, was taken out.
    /// Undo brings it back as a draft.
    pub(crate) fn taken_out(&mut self, key: &DraftKey, words: String) {
        let was = self.remove_text(key).or(Some(words));
        self.push("Use the game's text".to_owned(), vec![Change { key: key.clone(), was, shown: None }]);
        self.wrote();
    }

    fn remove_text(&mut self, key: &DraftKey) -> Option<String> {
        let had = self.drafts.get(key).cloned();
        self.remove(key);
        had
    }

    /// [`Self::set`] with the time it changed, and no step: a recovered
    /// draft keeps its own.
    pub fn set_at(&mut self, key: DraftKey, text: String, at: u64) {
        if self.drafts.get(&key) == Some(&text) {
            return;
        }
        self.stamps.insert(key.clone(), at);
        self.drafts.insert(key, text);
        self.edits = self.edits.wrapping_add(1);
        self.persist();
    }

    /// When `key`'s draft last changed.
    pub fn changed_at(&self, key: &DraftKey) -> Option<u64> {
        self.stamps.get(key).copied()
    }

    /// Write the drafts to the journal, when one is set.
    fn persist(&self) {
        #[cfg(feature = "native")]
        if let Some(path) = &self.journal
            && let Err(why) = super::draft_journal::write(path, self)
        {
            eprintln!("h2studio: unsaved text was not journaled to {}: {why}", path.display());
        }
    }

    pub fn get(&self, key: &DraftKey) -> Option<&str> {
        self.drafts.get(key).map(String::as_str)
    }

    /// Drop one draft; whether there was one.
    pub fn remove(&mut self, key: &DraftKey) -> bool {
        self.stamps.remove(key);
        let had = self.drafts.remove(key).is_some();
        if had {
            self.edits = self.edits.wrapping_add(1);
            self.persist();
        }
        had
    }

    pub fn len(&self) -> usize {
        self.drafts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.drafts.is_empty()
    }

    /// A string write landed: the listings read before it are out of date.
    pub fn wrote(&mut self) {
        self.revision += 1;
    }

    /// How many string writes have landed: a listing read at another
    /// revision is out of date.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn edit_revision(&self) -> u64 {
        self.revision.wrapping_add(self.edits)
    }

    /// The drafts `filter` matches, in key order.
    pub fn matching(&self, filter: &DraftFilter) -> Vec<(DraftKey, String)> {
        self.drafts
            .iter()
            .filter(|(k, _)| filter.matches(k))
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect()
    }

    /// How many drafts `filter` matches.
    pub fn count(&self, filter: &DraftFilter) -> usize {
        self.drafts.keys().filter(|k| filter.matches(k)).count()
    }

    /// The drafts by map, language and package, with how many each holds,
    /// in key order: the rows of the unsaved-edits list
    /// (`app/pending_edits.rs`) and the page's Unsaved pane.
    pub fn groups(&self) -> Vec<(DraftGroup, usize)> {
        let mut out: Vec<(DraftGroup, usize)> = Vec::new();
        for key in self.drafts.keys() {
            let group = DraftGroup { map: key.map.clone(), language: key.language.clone(), package: key.package.clone() };
            match out.iter_mut().find(|(g, _)| *g == group) {
                Some((_, n)) => *n += 1,
                None => out.push((group, 1)),
            }
        }
        out
    }

    /// Drop the drafts `filter` matches, one step; how many went.
    pub fn discard(&mut self, filter: &DraftFilter) -> usize {
        let before = self.drafts.len();
        let changes: Vec<Change> = self.drafts.keys().filter(|k| filter.matches(k)).map(|k| self.now(k, None)).collect();
        if !changes.is_empty() {
            let n = changes.len();
            self.push(format!("Discard {n} string{}", if n == 1 { "" } else { "s" }), changes);
        }
        self.drafts.retain(|k, _| !filter.matches(k));
        self.stamps.retain(|k, _| !filter.matches(k));
        let gone = before - self.drafts.len();
        if gone > 0 {
            self.persist();
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(map: &str, language: &str, package: &str) -> DraftKey {
        DraftKey {
            map: map.into(),
            language: language.into(),
            id: "0x08000001".into(),
            package: package.into(),
        }
    }

    #[test]
    fn a_draft_is_keyed_by_map_language_id_and_package() {
        let mut d = StringDrafts::default();
        d.set(key("a", "en", "scratch"), "one".into());
        d.set(key("a", "fr", "scratch"), "deux".into());
        d.set(key("b", "en", "scratch"), "three".into());
        d.set(key("a", "en", "mine"), "four".into());
        assert_eq!(d.len(), 4);
        assert_eq!(d.get(&key("a", "en", "scratch")), Some("one"));
        d.set(key("a", "en", "scratch"), "uno".into());
        assert_eq!(d.len(), 4);
        assert_eq!(d.get(&key("a", "en", "scratch")), Some("uno"));
    }

    #[test]
    fn typing_is_one_step_and_a_discard_comes_back_whole() {
        let mut d = StringDrafts::default();
        let (en, fr) = (key("a", "en", "scratch"), key("a", "fr", "scratch"));
        for text in ["H", "Hi"] {
            d.typed(&en, Some(text.into()), "Hello", "greeting");
        }
        d.seal();
        d.typed(&en, Some("Hi!".into()), "Hello", "greeting");
        d.set(fr.clone(), "Salut".into());
        assert_eq!(d.steps(true).collect::<Vec<_>>(), ["Edit 0x08000001", "Edit greeting", "Edit greeting"]);
        assert_eq!(d.discard(&DraftFilter::default()), 2);
        assert_eq!(d.step(true).as_deref(), Some("Discard 2 strings"));
        assert_eq!((d.get(&en), d.get(&fr)), (Some("Hi!"), Some("Salut")));
        d.step(true);
        d.step(true);
        assert_eq!((d.get(&en), d.get(&fr)), (Some("Hi"), None));
        d.step(true);
        assert!(d.is_empty() && !d.can_step().0);
        d.step(false);
        assert_eq!(d.get(&en), Some("Hi"), "forward again");
        d.typed(&en, None, "Hello", "greeting");
        assert!(d.is_empty() && !d.can_step().1, "a new edit ends what was undone");
    }

    #[test]
    fn undo_after_a_save_drafts_what_was_there_before() {
        let mut d = StringDrafts::default();
        let en = key("a", "en", "scratch");
        d.typed(&en, Some("Hi".into()), "Hello", "greeting");
        d.saved(&en);
        assert!(d.is_empty());
        d.step(true);
        assert_eq!(d.get(&en), Some("Hello"));
        d.step(false);
        assert_eq!(d.get(&en), None, "the package has it");
        d.taken_out(&en, "Hi".into());
        assert_eq!(d.step(true).as_deref(), Some("Use the game's text"));
        assert_eq!(d.get(&en), Some("Hi"));
        // One staged by a call, which says nothing of what was shown.
        let fr = key("a", "fr", "scratch");
        d.set(fr.clone(), "Salut".into());
        let before = d.steps(true).count();
        d.saved(&fr);
        assert_eq!(d.steps(true).count(), before - 1, "there is nothing to go back to");
    }

    #[test]
    fn a_change_of_the_names_keeps_its_place_among_the_words() {
        let mut d = StringDrafts::default();
        let en = key("a", "en", "scratch");
        d.set(en.clone(), "One".into());
        d.names_changed(7);
        assert_eq!(d.next_names(true), Some(7));
        d.set(en.clone(), "Two".into());
        assert_eq!(d.next_names(true), None, "the word is newer");
        d.step(true);
        assert_eq!(d.next_names(true), Some(7));
        d.names_stepped(7, true);
        assert_eq!(d.next_names(true), None);
        d.step(true);
        assert_eq!(d.next_names(false), None, "the first word comes back before it");
        d.step(false);
        assert_eq!(d.next_names(false), Some(7));
        d.set(en, "Three".into());
        d.step(true);
        assert_eq!(d.next_names(false), None, "a newer word ended it");
    }

    #[test]
    fn a_text_written_at_once_is_a_step_of_its_own() {
        let mut d = StringDrafts::default();
        let en = key("a", "en", "scratch");
        d.written_over(&en, "Hello".into());
        assert!(d.is_empty() && d.can_step().0);
        assert_eq!(d.step(true).as_deref(), Some("Edit 0x08000001"));
        assert_eq!(d.get(&en), Some("Hello"));
        d.step(false);
        assert!(d.is_empty(), "the package has it");
    }

    #[test]
    fn a_filter_picks_drafts_and_discard_takes_only_those() {
        let mut d = StringDrafts::default();
        d.set(key("a", "en", "scratch"), "one".into());
        d.set(key("a", "fr", "scratch"), "deux".into());
        d.set(key("b", "en", "scratch"), "three".into());
        let a = DraftFilter { map: Some("a".into()), ..Default::default() };
        assert_eq!(d.count(&a), 2);
        assert_eq!(d.matching(&a).len(), 2);
        let fr = DraftFilter { map: Some("a".into()), language: Some("fr".into()), ..Default::default() };
        assert_eq!(d.discard(&fr), 1);
        assert_eq!(d.len(), 2);
        assert!(DraftFilter::default().is_empty());
        assert_eq!(d.discard(&DraftFilter::default()), 2);
        assert!(d.is_empty());
    }

    #[test]
    fn groups_count_drafts_by_map_language_and_package() {
        let mut d = StringDrafts::default();
        d.set(key("a", "en", "scratch"), "one".into());
        d.set(DraftKey { id: "0x08000002".into(), ..key("a", "en", "scratch") }, "two".into());
        d.set(key("a", "fr", "scratch"), "deux".into());
        d.set(key("a", "en", "mine"), "mine".into());
        let groups = d.groups();
        let count = |map: &str, language: &str, package: &str| {
            groups
                .iter()
                .find(|(g, _)| g.map == map && g.language == language && g.package == package)
                .map(|(_, n)| *n)
        };
        assert_eq!(groups.len(), 3);
        assert_eq!(count("a", "en", "scratch"), Some(2));
        assert_eq!(count("a", "fr", "scratch"), Some(1));
        assert_eq!(count("a", "en", "mine"), Some(1));
        let (en, _) = groups.iter().find(|(g, n)| g.package == "scratch" && *n == 2).unwrap();
        assert_eq!(d.discard(&en.filter()), 2);
        assert_eq!(d.len(), 2);
    }
}
