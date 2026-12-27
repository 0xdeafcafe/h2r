//! The book read from what there is: every package's journal, what waits
//! for a verdict, what is not saved, the save points, and the commits of a
//! package that is kept in a repository. It is read again when one of them
//! changed, and a journal only when that journal did.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use ::workspace::journal::back::State;
use ::workspace::journal::{self, Change};
use hostfs as fs;

#[cfg(not(feature = "native"))]
use super::alone::Commits;
#[cfg(feature = "native")]
use super::commits::Commits;
use super::points::{Points, SavePoint};
use super::{Book, Detail, Entry, Kind, Stands, Who, detail, says};
use crate::App;
use crate::app::changes_history::{author, ms_of};
use crate::app::package_doc;
use crate::app::package_journal::dir_of;
use crate::app::patch_store::SCRATCH;
use crate::app::pending_edits::PendingEdit;

/// Changes of one save are written within so many milliseconds.
const TOGETHER: u64 = 3_000;
/// The most entries whose details, and their pictures, are held.
const DETAILS: usize = 24;
/// The most things of an entry whose cards have a picture before they are
/// picked.
const CARDS: usize = 12;

/// Where an entry comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// Changes of a package, the oldest first.
    Changes { package: String, ids: Vec<String> },
    /// What waits for a verdict.
    Review(u64),
    Unsaved(PendingEdit),
    Point(u64),
    /// A commit of the repository package `package` is kept in.
    Commit { package: String, id: String },
}

/// A package's journal as it was read last.
#[derive(Clone, Debug)]
pub(super) struct Kept {
    stamp: Option<(SystemTime, u64)>,
    pub changes: Arc<Vec<Change>>,
}

/// What the book was read of.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    root: PathBuf,
    packages: u64,
    reviews: (u64, usize, usize),
    unsaved: Vec<(PendingEdit, String)>,
    /// The newest step of what is placed, and of the tags.
    steps: (Option<u64>, Option<u64>),
    points: usize,
    commits: u64,
}

/// What History keeps to read less.
#[derive(Clone, Debug, Default)]
pub(super) struct Reading {
    key: Option<Key>,
    pub journals: HashMap<String, Kept>,
    pub sources: HashMap<String, Source>,
    pub points: Points,
    /// The data root the points are of.
    points_of: Option<PathBuf>,
    /// Counts up as they change.
    points_rev: usize,
    pub commits: Commits,
    /// The entries whose small picture was made, or that have none.
    pub tried: std::collections::HashSet<String>,
    /// Where the sound that plays began, a share of it, and its length in
    /// seconds.
    pub sounding: Option<(f32, f32)>,
}

impl Reading {
    /// Read everything again.
    pub fn forget(&mut self) {
        self.key = None;
    }
}

/// Who made a change that is `by` in its journal, and their name where the
/// journal has one.
fn who(by: &str) -> (Who, String) {
    match by {
        journal::OWNER => (Who::You, String::new()),
        "chat" => (Who::Assistant, String::new()),
        "director" => (Who::Director, String::new()),
        "agent" => (Who::Agent, String::new()),
        other => (Who::Agent, author(other.strip_prefix("agent:").unwrap_or(other)).to_owned()),
    }
}

/// The changes of a journal as entries: those of one save together. Each
/// with the ids it is of, the oldest first.
pub(super) fn entries(package: &str, name: &str, changes: &[Change]) -> Vec<(Entry, Vec<String>)> {
    let mut out: Vec<(Entry, Vec<&Change>)> = Vec::new();
    for change in changes {
        let at = ms_of(&change.at).unwrap_or(0);
        // The entry it took back.
        let of = |change: &Change| change.reverts.as_ref().map(|id| out.iter().position(|(_, with)| with.iter().any(|c| c.id == *id)));
        let joins = out.last().is_some_and(|(entry, with)| {
            let first = with[0];
            let same = first.by == change.by && of(first) == of(change);
            let moved = first.moved_to == change.moved_to && first.moved_from == change.moved_from;
            at.abs_diff(entry.at) <= TOGETHER && same && moved && (given(change).is_none() || given(change) == given(first))
        });
        match out.last_mut().filter(|_| joins) {
            Some((_, with)) => with.push(change),
            None => {
                let (who, by) = who(&change.by);
                let entry = Entry { key: key(package, &change.id), who, by, at, package: name.to_owned(), ..Entry::default() };
                out.push((entry, vec![change]));
            }
        }
    }
    for (entry, with) in &mut out {
        let (words, kind) = says::of(with.iter().flat_map(|c| &c.rows));
        entry.edits = with.iter().map(|c| c.rows.len()).sum();
        entry.kind = kind;
        // What was moved to another package is named by Studio.
        entry.named = given(with[0]).is_some() && with[0].moved_to.is_none() && with[0].moved_from.is_none();
        entry.words = given(with[0]).map_or(words, str::to_owned);
    }
    // What took something back is said by what it took.
    for n in 0..out.len() {
        let Some(of) = out[n].1.iter().find_map(|c| c.reverts.as_deref()) else { continue };
        let Some(at) = out[..n].iter().position(|(_, with)| with.iter().any(|c| c.id == of)) else { continue };
        let of = out[at].0.clone();
        let back = &mut out[n].0;
        if !back.named {
            back.words = match of.words.strip_prefix("Undid: ") {
                Some(words) => format!("Did again: {words}"),
                None => format!("Undid: {}", of.words),
            };
        }
        out[at].0.about = format!("Undone {}", crate::app::dates::date_line(out[n].0.at));
    }
    let gone = undone(changes);
    let entries = out.into_iter().map(|(mut entry, with)| {
        if with.iter().all(|c| gone.contains(&c.id.as_str())) {
            entry.stands = Stands::Undone;
        } else {
            entry.about.clear();
        }
        (entry, with.into_iter().map(|c| c.id.clone()).collect())
    });
    entries.collect()
}

/// The ids of the changes that a revert that stands took back.
pub(super) fn undone(changes: &[Change]) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for change in changes.iter().rev() {
        if let Some(of) = &change.reverts
            && !out.contains(&change.id.as_str())
        {
            out.push(of);
        }
    }
    out
}

/// The name somebody gave `change`, where it is not the journal's own.
pub(super) fn given(change: &Change) -> Option<&str> {
    let own = change.reverts.is_some() && change.name.starts_with("Reverted \"");
    (!own && change.name != journal::name_of(&change.rows)).then_some(change.name.as_str())
}

pub(super) fn key(package: &str, id: &str) -> String {
    format!("change:{package}/{id}")
}

fn point_entry(point: &SavePoint) -> Entry {
    Entry {
        key: format!("point:{}", point.id),
        words: point.words.clone(),
        named: !point.by_itself,
        at: point.at,
        stands: Stands::Point { by_itself: point.by_itself },
        kind: Kind::Package,
        ..Entry::default()
    }
}

impl App {
    /// Reads the book again where something changed. The page and every
    /// place that shows an entry call it before they look.
    pub fn past_follow(&mut self) {
        // The tests' own book stands still.
        if self.past.fixed {
            return;
        }
        let root = self.data_root();
        if self.past.reading.points_of.as_ref() != Some(&root) {
            self.past.reading.points = Points::read(&root).unwrap_or_else(|why| {
                self.error(why);
                Points::default()
            });
            self.past.reading.points_of = Some(root.clone());
            self.past.reading.key = None;
        }
        self.past_heard();
        let packages = self.package_sets.rev();
        let fresh = self.past.reading.key.as_ref().is_none_or(|k| k.packages != packages || k.root != root);
        let key = Key {
            root,
            packages,
            reviews: self.past_reviews_rev(fresh),
            unsaved: self.unsaved_rows(),
            steps: (self.session.step_serial(), self.tags.undo_steps().last().map(|(_, serial)| *serial)),
            points: self.past.reading.points_rev,
            commits: self.past_commits_rev(),
        };
        if self.past.reading.key.as_ref() == Some(&key) {
            return;
        }
        let unsaved = key.unsaved.clone();
        self.past.reading.key = Some(key);
        // What was looked at may stand in another way by now. What a commit
        // did stays as it was.
        self.past.details.retain(|key, _| key.starts_with("commit:") || (!fresh && key.starts_with("change:")));
        self.past.book = Some(Arc::new(self.read_book(&unsaved)));
        let gone = self.past.page.picked.as_deref().is_some_and(|key| self.past.book.as_ref().is_some_and(|b| b.entry(key).is_none()));
        if gone {
            self.past.page.picked = None;
            self.past.page.then = None;
            self.past.page.choosing = false;
        }
    }

    fn read_book(&mut self, unsaved: &[(PendingEdit, String)]) -> Book {
        let mut all: Vec<(Entry, Source)> = Vec::new();
        for (package, name) in self.past_packages() {
            let changes = self.past_changes(&package);
            for (entry, ids) in entries(&package, &name, &changes) {
                all.push((entry, Source::Changes { package: package.clone(), ids }));
            }
        }
        all.extend(self.past_commit_entries());
        let (waits, dropped): (Vec<_>, Vec<_>) = self.past_reviews().into_iter().partition(|(entry, _)| entry.stands == Stands::Waiting);
        all.extend(dropped);
        all.extend(self.past.reading.points.all.iter().map(|p| (point_entry(p), Source::Point(p.id))));
        // Of two at one time the one read later is the later.
        all.sort_by_key(|(entry, _)| entry.at);
        let now = self.past.now_ms();
        for (edit, label) in unsaved.iter().rev() {
            let entry = Entry { at: now, package: self.package_name(&self.patch_package(None)), ..self.past_unsaved(edit, label) };
            all.push((entry, Source::Unsaved(edit.clone())));
        }
        all.extend(waits);
        all.reverse();
        let reading = &mut self.past.reading;
        reading.sources = all.iter().map(|(entry, source)| (entry.key.clone(), source.clone())).collect();
        Book { entries: all.into_iter().map(|(entry, _)| entry).collect() }
    }

    /// The packages whose changes are files here, by id and name.
    pub(super) fn past_packages(&self) -> Vec<(String, String)> {
        let mut out = self.local_packages();
        if !out.iter().any(|(id, _)| id == SCRATCH) {
            out.push((SCRATCH.to_owned(), String::new()));
        }
        for (id, name) in &mut out {
            if name.is_empty() || id == SCRATCH {
                *name = self.package_name(id);
            }
        }
        out
    }

    /// Package `package`'s changes, read where its journal is another by now.
    pub(super) fn past_changes(&mut self, package: &str) -> Arc<Vec<Change>> {
        let file = dir_of(&self.data_root(), package).ok().flatten().map(|dir| journal::path(&dir));
        let stamp = file.and_then(|f| fs::metadata(f).ok()).and_then(|m| Some((m.modified().ok()?, m.len())));
        if let Some(kept) = self.past.reading.journals.get(package).filter(|k| stamp.is_some() && k.stamp == stamp) {
            return kept.changes.clone();
        }
        let changes = Arc::new(self.change_list(package).unwrap_or_else(|why| {
            self.error(format!("The history of {package} does not read: {why}"));
            Vec::new()
        }));
        self.past.reading.journals.insert(package.to_owned(), Kept { stamp, changes: changes.clone() });
        changes
    }

    /// An edit that is not saved, in words.
    fn past_unsaved(&mut self, edit: &PendingEdit, label: &str) -> Entry {
        let rows = self.past_draft_rows(edit);
        let key = format!("unsaved:{edit:?}");
        let entry = Entry { key, words: label.to_owned(), stands: Stands::Unsaved, edits: rows.len(), ..Entry::default() };
        if rows.is_empty() {
            return entry;
        }
        let (words, kind) = says::of(&rows);
        Entry { words, kind, ..entry }
    }

    /// The changed fields of the open level's tags, where `edit` is those.
    pub(super) fn past_draft_rows(&mut self, edit: &PendingEdit) -> Vec<journal::Row> {
        if !of_the_level(edit) {
            return Vec::new();
        }
        let records = self.tag_records(None, false);
        let yaml = |v: &serde_json::Value| (!v.is_null()).then(|| serde_yaml_ng::to_value(v).ok()).flatten();
        let doc = &self.tags;
        let row = |r: crate::app::tag_changes::Record| {
            Some(journal::Row::Field(journal::FieldRow {
                patch: String::new(),
                key: crate::app::edit_lines::tag_ref(doc, r.addr.tag)?,
                field: r.addr.path.as_str().to_owned(),
                maps: Default::default(),
                disc: yaml(&r.disc),
                before: yaml(&r.saved),
                after: yaml(&r.draft),
            }))
        };
        records.into_iter().filter(|r| r.state.is_unsaved()).filter_map(row).collect()
    }

    /// Reads what entry `key` changed, once, for the page to show; what
    /// changed since, while the past is looked at.
    pub fn past_detail(&mut self, key: &str) {
        let shown = self.past.shown_key(key);
        self.past_read_detail(key, &shown);
    }

    /// [`Self::past_detail`], as `shown` of [`Past::shown_key`].
    ///
    /// [`Past::shown_key`]: super::Past::shown_key
    pub(super) fn past_read_detail(&mut self, key: &str, shown: &str) {
        if self.past.fixed {
            return;
        }
        if !self.past.details.contains_key(shown) {
            let Some(source) = self.past.reading.sources.get(key).cloned() else { return };
            let detail = match &source {
                _ if shown != key => self.past_since(&source, key),
                Source::Changes { package, ids } => self.past_saved_detail(package, ids),
                Source::Unsaved(edit) => self.past_unsaved_detail(edit),
                Source::Review(id) => self.past_review_detail(*id),
                Source::Commit { package, id } => self.past_commit_detail(package, id),
                Source::Point(_) => Detail::default(),
            };
            // The pictures of those looked at before are let go.
            if self.past.details.len() >= DETAILS {
                self.past.details.clear();
            }
            self.past.details.insert(shown.to_owned(), Arc::new(detail));
        }
        self.past_sides(shown);
    }

    /// Reads the sides of one file of detail `shown`: of the thing in front,
    /// then of the others, for their cards.
    fn past_sides(&mut self, shown: &str) {
        let front = self.past.page.thing;
        let Some(detail) = self.past.details.get(shown) else { return };
        let waits = |n: &usize| detail.things.get(*n).and_then(|t| t.file.as_ref()).is_some_and(|f| !f.read);
        let front = front.min(detail.things.len().saturating_sub(1));
        let Some(n) = std::iter::once(front).chain(0..detail.things.len().min(CARDS)).find(waits) else { return };
        let (package, file) = (detail.things[n].package.clone(), detail.things[n].file.clone().unwrap_or_default());
        let dir = dir_of(&self.data_root(), &package).ok().flatten();
        let sides = dir.map_or_else(Default::default, |dir| detail::sides_of_file(&dir, &file));
        if let Some(detail) = self.past.details.get_mut(shown) {
            let thing = &mut Arc::make_mut(detail).things[n];
            thing.sides = sides;
            thing.file = Some(super::KeptFile { read: true, ..file });
        }
    }

    /// What every package changed after entry `key`: how it was then, and
    /// how it is now.
    fn past_since(&mut self, source: &Source, key: &str) -> Detail {
        let mut things = Vec::new();
        for (package, _) in self.past_packages() {
            let later = self.past_later(source, key, &package);
            if !later.is_empty() {
                let changes = self.past_picked(&package, &later);
                things.extend(detail::things(&package, &changes, None, &|_| None));
            }
        }
        detail::drop_same(&mut things);
        Detail { things, ..Detail::default() }
    }

    /// The changes `ids` of `package`, the oldest first.
    pub(super) fn past_picked(&mut self, package: &str, ids: &[String]) -> Vec<Change> {
        self.past_changes(package).iter().filter(|c| ids.contains(&c.id)).cloned().collect()
    }

    fn past_saved_detail(&mut self, package: &str, ids: &[String]) -> Detail {
        let changes = self.past_picked(package, ids);
        let dir = dir_of(&self.data_root(), package).ok().flatten();
        let state = self.past_state(package).ok();
        let sha = |file: &str| dir.as_ref().and_then(|dir| fs::read(dir.join(file)).ok()).map(|b| content_hash::Sha256::of(&b).to_string());
        let going = self.past_going(package, ids);
        let clashes = state.as_ref().map_or_else(Vec::new, |state| self.past_clashes(package, &going, state));
        Detail { things: detail::things(package, &changes, state.as_ref(), &sha), clashes, ..Detail::default() }
    }

    /// Package `package` as it stands.
    pub(super) fn past_state(&self, package: &str) -> Result<State, String> {
        let manifest = package_doc::manifest_of(&self.data_root(), package).map_err(|e| e.to_string())?;
        Ok(State::new(self.patches_read(package)?, manifest))
    }

    fn past_unsaved_detail(&mut self, edit: &PendingEdit) -> Detail {
        let rows = self.past_draft_rows(edit);
        let change = Change { id: "unsaved".into(), name: String::new(), at: String::new(), by: String::new(), reverts: None, moved_from: None, moved_to: None, rows };
        let mut things = detail::things("", &[change], None, &|_| None);
        if of_the_level(edit) {
            let steps: Vec<(u64, String)> = self.session.unsaved_steps().map(|(serial, name)| (serial, name.to_owned())).collect();
            if !steps.is_empty() {
                things.push(super::Thing {
                    id: "level".into(),
                    name: "What stands in the level".into(),
                    note: crate::app::frame::plural(steps.len(), "step", "steps"),
                    kind: Kind::Level,
                    values: steps.into_iter().enumerate().map(|(n, step)| step_value(n, step)).collect(),
                    ..super::Thing::default()
                });
            }
        }
        for value in things.iter_mut().flat_map(|t| &mut t.values).filter(|v| v.id.starts_with("unsaved/")) {
            value.off = Some("Undo takes it back, or its own form puts it back alone".to_owned());
        }
        Detail { things, ..Detail::default() }
    }

    /// The last change of each package there is, for a save point.
    pub(super) fn past_marks(&mut self) -> BTreeMap<String, String> {
        let packages = self.past_packages();
        packages.into_iter().filter_map(|(id, _)| Some((id.clone(), self.past_changes(&id).last()?.id.clone()))).collect()
    }

    /// Changes the save points with `edit` and keeps them.
    pub(super) fn past_points(&mut self, edit: impl FnOnce(&mut Points)) -> Result<(), String> {
        self.past_follow();
        let mut points = self.past.reading.points.clone();
        edit(&mut points);
        points.write(&self.data_root())?;
        self.past.reading.points = points;
        self.past.reading.points_rev += 1;
        Ok(())
    }
}

/// A step of Undo as a value of its own: only the newest goes back alone.
fn step_value(n: usize, (serial, name): (u64, String)) -> super::Value {
    let mut letters = name.chars();
    let name = letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect());
    let off = (n > 0).then(|| "Undo the ones over it first: this one is under them".to_owned());
    super::Value { id: format!("step/{serial}"), name, off, ..super::Value::default() }
}

/// Whether `edit` is of the open level or its tags, which one Undo holds.
#[cfg(feature = "native")]
pub(super) fn of_the_level(edit: &PendingEdit) -> bool {
    use crate::app::ToolKind;
    matches!(edit, PendingEdit::Tool(ToolKind::Scenario | ToolKind::Tags | ToolKind::Textures))
}

#[cfg(not(feature = "native"))]
pub(super) fn of_the_level(edit: &PendingEdit) -> bool {
    use crate::app::shell::Doc;
    matches!(edit, PendingEdit::Tags | PendingEdit::Doc(Doc::Map))
}

#[cfg(test)]
mod tests {
    use ::workspace::journal::{FieldRow, Row};

    use super::*;

    const RIFLE: &str = "weap:objects\\weapons\\rifle\\battle_rifle\\battle_rifle";

    fn change(n: u32, at: &str, field: &str) -> Change {
        let row = FieldRow { patch: "p-0001".into(), key: RIFLE.into(), field: field.into(), maps: Default::default(), disc: Some(1.0.into()), before: None, after: Some(2.0.into()) };
        let rows = vec![Row::Field(row)];
        Change { id: format!("c-{n:04}"), name: journal::name_of(&rows), at: format!("2026-12-26T{at}Z"), by: "owner".into(), reverts: None, moved_from: None, moved_to: None, rows }
    }

    #[test]
    fn what_was_saved_together_is_one_entry() {
        let list = [change(1, "10:00:00", "damage"), change(2, "10:00:01", "mass"), change(3, "10:05:00", "scale")];
        let entries = entries("br", "BR", &list);
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].0.words.as_str(), entries[0].1.len()), ("Battle rifle hits harder and is heavier", 2));
        assert_eq!((entries[0].0.key.as_str(), entries[0].0.edits), ("change:br/c-0001", 2));
    }

    #[test]
    fn what_was_undone_says_so_until_it_is_done_again() {
        let back = |n: u32, at: &str, of: &str| Change { reverts: Some(of.into()), name: format!("Reverted \"{of}\""), ..change(n, at, "damage") };
        let mut list = vec![change(1, "10:00:00", "damage"), back(2, "11:00:00", "c-0001")];
        let all = entries("br", "BR", &list);
        assert_eq!((all[0].0.stands, all[1].0.stands), (Stands::Undone, Stands::Kept));
        assert_eq!(all[1].0.words, "Undid: Battle rifle hits harder");
        assert!(all[0].0.about.starts_with("Undone "));
        list.push(back(3, "12:00:00", "c-0002"));
        let all = entries("br", "BR", &list);
        assert_eq!([all[0].0.stands, all[1].0.stands, all[2].0.stands], [Stands::Kept, Stands::Undone, Stands::Kept]);
        assert_eq!(all[2].0.words, "Did again: Battle rifle hits harder");
        assert!(all[0].0.about.is_empty());
    }

    #[test]
    fn a_name_somebody_gave_stands() {
        let mut one = change(1, "10:00:00", "damage");
        one.name = "Try the old damage".into();
        one.by = "agent:codex".into();
        let entry = &entries("br", "BR", &[one])[0].0;
        assert_eq!((entry.words.as_str(), entry.named, entry.who_words()), ("Try the old damage", true, "codex"));
    }
}
