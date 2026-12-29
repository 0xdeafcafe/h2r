//! The book read from what there is: every package's journal, what waits
//! for a verdict, what is not saved, the save points, and the commits of a
//! package that is kept in a repository. It is read again when one of them
//! changed, and a journal only when that journal did.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ::workspace::journal::back::State;
use ::workspace::journal::pages::last_id;
use ::workspace::journal::{self, Change};
use hostfs as fs;

#[cfg(not(feature = "native"))]
use super::alone::{Coming, Commits, Shots};
#[cfg(feature = "native")]
use super::commits::Commits;
use super::kept::{Kept, Listed, Of, Reader, stamp_of};
use super::maps::Maps;
#[cfg(feature = "native")]
use super::pages::Coming;
use super::points::{Points, SavePoint};
#[cfg(feature = "native")]
use super::shots::Shots;
use super::{Book, Detail, Entry, Kind, Stands, Who, detail, says};
use crate::App;
use crate::app::changes_history::{author, ms_of};
use crate::app::kept_read::Kept as Aside;
use crate::app::package_doc;
use crate::app::package_journal::dir_of;
use crate::app::patch_store::SCRATCH;
use crate::app::pending_edits::PendingEdit;

/// Changes of one save are written within so many milliseconds.
const TOGETHER: u64 = 3_000;
/// Journals that are no larger than this together are read as they are
/// asked for: that takes less than a frame.
const AT_ONCE: u64 = 128 * 1024;
/// The most entries whose details, and their pictures, are held.
const DETAILS: usize = 24;
/// The most things of an entry whose cards have a picture before they are
/// picked.
const CARDS: usize = 12;

/// What a map is called where packages are named, and its entries: no
/// package's id has a colon.
pub(super) const MAP: &str = "map:";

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
    /// What was done to a map, by its number among those (`maps`).
    Map(u64),
}

/// What the book was read of.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    root: PathBuf,
    packages: u64,
    /// Counts up as more of the journals is read.
    journals: u64,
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
    /// The packages' revision the journals were last asked for at.
    journals_at: Option<u64>,
    journals_rev: u64,
    /// The number of the last reading of a journal.
    turn: u64,
    coming: Coming,
    /// Where each entry comes from that is of no journal, by its key.
    pub sources: HashMap<String, Source>,
    pub points: Points,
    /// The data root the points are of.
    points_of: Option<PathBuf>,
    pub maps: Maps,
    /// Counts up as the points or the maps change.
    points_rev: usize,
    /// The files that were brought in last.
    pub batch: Option<super::act::Batch>,
    pub commits: Commits,
    pub shots: Shots,
    /// The entries whose small picture was made, or that have none.
    pub tried: std::collections::HashSet<String>,
    /// The next of those, read beside the window.
    pub picture: Aside<String, super::small::Made>,
    /// The files that say what an entry did, by where its detail is kept and
    /// the packages' revision.
    files: Aside<(String, u64), Files>,
    /// The detail that was made of those files as they were before.
    older: Option<String>,
    /// The detail that was in front when a package changed.
    before: Option<(String, Arc<Detail>)>,
    /// The sides of a file of a detail: its package, its thing and itself.
    sides: Aside<(String, String, Option<super::KeptFile>), super::Thing>,
    /// Where the sound that plays began, a share of it, and its length in
    /// seconds.
    pub sounding: Option<(f32, f32)>,
}

impl Reading {
    /// Make the book again, and look whether a journal is another.
    pub fn forget(&mut self) {
        self.key = None;
        self.journals_at = None;
    }

    /// Where entry `key` comes from.
    pub fn source(&self, key: &str) -> Option<Source> {
        if let Some(source) = self.sources.get(key) {
            return Some(source.clone());
        }
        let (package, _) = key.strip_prefix("change:")?.split_once('/')?;
        let (_, ids) = self.journals.get(package)?.entry(key)?;
        Some(Source::Changes { package: package.to_owned(), ids: ids.clone() })
    }

    /// The points or the maps are others.
    pub fn changed(&mut self) {
        self.points_rev += 1;
    }

    /// Whether entry `key`, of a journal or a map, came after save point
    /// `point`.
    fn is_after(&self, key: &str, point: &SavePoint) -> bool {
        let (package, ids) = match self.source(key) {
            Some(Source::Changes { package, ids }) => (package, ids),
            Some(Source::Map(n)) => return self.maps.is_after(n, &point.marks),
            _ => return false,
        };
        // An id counts up.
        let nth = |id: &String| (id.len(), id.clone());
        match (point.marks.get(&package), ids.last()) {
            (Some(mark), Some(id)) => nth(id) > nth(mark),
            _ => true,
        }
    }

    /// Takes `kept` as what package `package`'s journal says, unless it was
    /// read again since.
    fn keep(&mut self, package: String, kept: Kept) {
        if self.journals.get(&package).is_none_or(|had| had.turn <= kept.turn) {
            self.journals.insert(package, kept);
            self.journals_rev += 1;
        }
    }
}

/// Who made a change that is `by` in its journal, and their name where the
/// journal has one.
pub(super) fn who(by: &str) -> (Who, String) {
    match by {
        journal::OWNER => (Who::You, String::new()),
        "chat" => (Who::Assistant, String::new()),
        "director" => (Who::Director, String::new()),
        "agent" => (Who::Agent, String::new()),
        other => (Who::Agent, author(other.strip_prefix("agent:").unwrap_or(other)).to_owned()),
    }
}

/// Whether `change` writes a field that `with` wrote already. One save writes
/// a field once, so this is another save, however soon after it came: the
/// value between the two can be gone back to.
fn writes_again(with: &[&Change], change: &Change) -> bool {
    let is_field = |row: &&journal::Row| matches!(row, journal::Row::Field(_));
    let mut was = with.iter().flat_map(|c| &c.rows).filter(is_field);
    was.any(|was| change.rows.iter().filter(is_field).any(|row| row.overlaps(was)))
}

/// The changes of a journal as entries: those of one save together. Each
/// with the ids it is of, the oldest first. The oldest changes may be
/// missing, where they are not read yet.
pub(super) fn entries<'a>(package: &str, name: &str, changes: impl Iterator<Item = &'a Change>) -> Vec<Listed> {
    let changes: Vec<&Change> = changes.collect();
    let mut out: Vec<(Entry, Vec<&Change>)> = Vec::new();
    // The entry each change is in, by its id.
    let mut within: HashMap<&str, usize> = HashMap::with_capacity(changes.len());
    for change in changes.iter().copied() {
        let at = ms_of(&change.at).unwrap_or(0);
        // The entry it took back.
        let of = |change: &Change| change.reverts.as_ref().map(|id| within.get(id.as_str()).copied());
        let joins = out.last().is_some_and(|(entry, with)| {
            let first = with[0];
            let same = first.by == change.by && of(first) == of(change);
            let moved = first.moved_to == change.moved_to && first.moved_from == change.moved_from;
            at.abs_diff(entry.at) <= TOGETHER && same && moved && (given(change).is_none() || given(change) == given(first)) && !writes_again(with, change)
        });
        match out.last_mut().filter(|_| joins) {
            Some((_, with)) => with.push(change),
            None => {
                let (who, by) = who(&change.by);
                let entry = Entry { key: key(package, &change.id), who, by, at, package: name.to_owned(), ..Entry::default() };
                out.push((entry, vec![change]));
            }
        }
        within.insert(&change.id, out.len() - 1);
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
        let Some(at) = within.get(of).copied().filter(|at| *at < n) else {
            // It is not read yet. The journal's own name says what it was.
            if !out[n].0.named {
                let was = out[n].1[0].name.trim_start_matches("Reverted \"").trim_end_matches('"');
                out[n].0.words = format!("Undid: {was}");
            }
            continue;
        };
        // Some of the changes saved together, or all of them.
        let taken: HashSet<&str> = out[n].1.iter().filter_map(|c| c.reverts.as_deref()).collect();
        let part: Vec<&Change> = out[at].1.iter().copied().filter(|c| taken.contains(c.id.as_str())).collect();
        let part = (part.len() < out[at].1.len()).then(|| says::of(part.iter().flat_map(|c| &c.rows)).0);
        let of = out[at].0.clone();
        let back = &mut out[n].0;
        if !back.named {
            let (did, was) = match of.words.strip_prefix("Undid: ") {
                Some(words) => ("Did again", words),
                None => ("Undid", of.words.as_str()),
            };
            back.words = format!("{did}: {}", part.as_deref().unwrap_or(was));
        }
        out[at].0.about = format!("Undone {}", crate::app::dates::date_line(out[n].0.at));
    }
    let gone = undone(changes.iter().copied());
    let entries = out.into_iter().map(|(mut entry, with)| {
        if with.iter().all(|c| gone.contains(c.id.as_str())) {
            entry.stands = Stands::Undone;
        } else {
            entry.about.clear();
        }
        (Arc::new(entry), with.into_iter().map(|c| c.id.clone()).collect())
    });
    entries.collect()
}

/// The ids of the changes that a revert that stands took back.
pub(super) fn undone<'a>(changes: impl DoubleEndedIterator<Item = &'a Change>) -> HashSet<&'a str> {
    let mut out = HashSet::new();
    for change in changes.rev() {
        if let Some(of) = &change.reverts
            && !out.contains(change.id.as_str())
        {
            out.insert(of.as_str());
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
        stands: match point.forgotten {
            true => Stands::Undone,
            false => Stands::Point { by_itself: point.by_itself },
        },
        about: if point.forgotten { "You took this save point off the list. It is gone when ick closes".into() } else { String::new() },
        kind: Kind::Package,
        ..Entry::default()
    }
}

/// `thing` with the two sides of its file.
fn sides_read(dir: Option<&Path>, mut thing: super::Thing) -> super::Thing {
    crate::perf::reads_files("a file of the history, before and after");
    let Some(dir) = dir else { return thing };
    // Of a level's document it is the level that is seen.
    if !detail::read_level(dir, &mut thing)
        && let Some(file) = &thing.file
    {
        thing.sides = detail::sides_of_file(dir, file);
    }
    thing
}

/// The files a detail is made of, to be read.
enum FilesOf {
    /// These of a package's folder.
    Hashes(PathBuf, Vec<String>),
    #[cfg(feature = "native")]
    Commit(super::commits::Whole),
}

/// What those files say.
#[derive(Debug, Default)]
pub(super) struct Files {
    /// The SHA-256 of what each holds, `None` for one that is not there.
    hashes: HashMap<String, Option<String>>,
    /// All of what a commit did.
    commit: Option<Detail>,
}

impl FilesOf {
    fn read(self) -> Files {
        crate::perf::reads_files("the files an entry of the history changed");
        match self {
            FilesOf::Hashes(dir, names) => {
                let sha = super::act::sha_in(&dir);
                Files { hashes: names.into_iter().map(|name| (name.clone(), sha(&name))).collect(), commit: None }
            }
            #[cfg(feature = "native")]
            FilesOf::Commit(commit) => Files { commit: Some(commit.detail()), ..Files::default() },
        }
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
        self.past_points_read();
        self.past_heard();
        self.past_drawn();
        let packages = self.package_sets.rev();
        self.past_journals(packages);
        let fresh = self.past.reading.key.as_ref().is_none_or(|k| k.packages != packages || k.root != root);
        let key = Key {
            root,
            packages,
            journals: self.past.reading.journals_rev,
            reviews: self.past_reviews_rev(fresh),
            unsaved: self.unsaved_rows(),
            steps: (self.session.step_serial(), self.tags.undo_steps().last().map(|(_, serial)| *serial)),
            points: self.past.reading.points_rev,
            commits: self.past_commits_rev(),
        };
        if self.past.reading.key.as_ref() == Some(&key) {
            return;
        }
        // What was looked at may stand in another way by now. What a commit
        // did stays as it was, and so does what the files of a journal hold.
        if fresh
            && let Some(shown) = self.past.page.picked.as_deref().map(|key| self.past.shown_key(key))
            && let Some(was) = self.past.details.get(&shown)
        {
            self.past.reading.before = Some((shown, Arc::clone(was)));
        }
        self.past.details.retain(|key, _| key.starts_with("commit:") || (!fresh && key.starts_with("change:")));
        // Until the newest of every journal is there, the list is as it was.
        if self.past_packages().iter().any(|(id, _)| !self.past.reading.journals.contains_key(id)) {
            return;
        }
        let unsaved = key.unsaved.clone();
        self.past.reading.key = Some(key);
        self.past.book = Some(Arc::new(self.read_book(&unsaved)));
        let gone = self.past.page.picked.as_deref().is_some_and(|key| self.past.book.as_ref().is_some_and(|b| b.entry(key).is_none()));
        if gone {
            self.past.page.picked = None;
            self.past.page.then = None;
            self.past.page.choosing = false;
        }
    }

    /// Reads the save points of the data root, once.
    pub(super) fn past_points_read(&mut self) {
        let root = self.data_root();
        if self.past.reading.points_of.as_ref() == Some(&root) {
            return;
        }
        self.past.reading.points = Points::read(&root).unwrap_or_else(|why| {
            self.error(why);
            Points::default()
        });
        self.past.reading.maps = Maps::read(&root).unwrap_or_else(|why| {
            self.error(why);
            Maps::default()
        });
        self.past.reading.changed();
        self.past.reading.points_of = Some(root);
        // The journals held are of the other root too.
        self.past.reading.journals.clear();
        self.past.reading.coming = Coming::default();
        self.past.reading.forget();
    }

    /// Has the journals read that are others by now: at once where they are
    /// short, else on a thread, the newest changes first.
    fn past_journals(&mut self, packages: u64) {
        if self.past.reading.journals_at != Some(packages) {
            self.past.reading.journals_at = Some(packages);
            let all = self.past_packages();
            let had = self.past.reading.journals.len();
            self.past.reading.journals.retain(|package, _| all.iter().any(|(id, _)| id == package));
            self.past.reading.journals_rev += u64::from(self.past.reading.journals.len() != had);
            let list: Vec<Of> = all.into_iter().filter_map(|(package, name)| self.past_stale(package, name)).collect();
            let size: u64 = list.iter().filter_map(|of| of.stamp).map(|stamp| stamp.len).sum();
            if size <= AT_ONCE {
                for of in list {
                    self.past_read_whole(of);
                }
            } else if let Err(why) = self.past.reading.coming.read(list) {
                self.error(why);
            }
        }
        for (package, page) in self.past.reading.coming.take() {
            self.past_page(package, page);
        }
    }

    /// Package `package`'s journal to read, where it is another by now or was
    /// not read to its end.
    fn past_stale(&mut self, package: String, name: String) -> Option<Of> {
        let dir = dir_of(&self.data_root(), &package).ok().flatten();
        let stamp = stamp_of(dir.as_deref());
        let had = self.past.reading.journals.get(&package);
        if had.is_some_and(|k| k.whole && k.stamp == stamp && k.name == name) {
            return None;
        }
        // Another name is on every entry, so they are made again.
        let known = had.map(Kept::known).unwrap_or_default();
        self.past.reading.turn += 1;
        Some(Of { package, name, dir, stamp, turn: self.past.reading.turn, known })
    }

    fn past_page(&mut self, package: String, page: Result<Kept, String>) {
        let kept = page.unwrap_or_else(|why| {
            self.error(format!("The history of {} does not read: {why}", self.package_name(&package)));
            // It is not read again until it is another.
            let stamp = stamp_of(dir_of(&self.data_root(), &package).ok().flatten().as_deref());
            Kept { name: self.package_name(&package), stamp, whole: true, turn: self.past.reading.turn, ..Kept::default() }
        });
        self.past.reading.keep(package, kept);
    }

    fn past_read_whole(&mut self, of: Of) {
        let package = of.package.clone();
        let page = Reader::new(of).step(usize::MAX);
        self.past_page(package, page);
    }

    /// Waits until every journal is read to its end, and makes the book.
    pub fn past_wait(&mut self) {
        self.past_follow();
        while let Some((package, page)) = self.past.reading.coming.wait() {
            self.past_page(package, page);
        }
        self.past_follow();
    }

    fn read_book(&mut self, unsaved: &[(PendingEdit, String)]) -> Book {
        let mut others: Vec<(Entry, Source)> = self.past_commit_entries();
        let (waits, dropped): (Vec<_>, Vec<_>) = self.past_reviews().into_iter().partition(|(entry, _)| entry.stands == Stands::Waiting);
        others.extend(dropped);
        others.extend(self.past.reading.points.all.iter().map(|p| (point_entry(p), Source::Point(p.id))));
        others.extend(self.past.reading.maps.entries());
        let now = self.past.now_ms();
        let mut last: Vec<(Entry, Source)> = Vec::new();
        for (edit, label) in unsaved.iter().rev() {
            let entry = Entry { at: now, package: self.package_name(&self.patch_package(None)), ..self.past_unsaved(edit, label) };
            last.push((entry, Source::Unsaved(edit.clone())));
        }
        last.extend(waits);
        let reading = &mut self.past.reading;
        reading.sources = others.iter().chain(&last).map(|(entry, source)| (entry.key.clone(), source.clone())).collect();
        let mut packages: Vec<&String> = reading.journals.keys().collect();
        packages.sort_unstable();
        let mut all: Vec<Arc<Entry>> = packages.iter().flat_map(|p| reading.journals[*p].listed.iter().map(|(entry, _)| entry.clone())).collect();
        all.extend(others.into_iter().map(|(entry, _)| Arc::new(entry)));
        // Of two at one time the one read later is the later.
        all.sort_by_key(|entry| entry.at);
        // A journal keeps whole seconds. What was changed after a save point
        // comes after it, within its second too.
        for point in &reading.points.all {
            let (second, key) = (point.at / 1000, format!("point:{}", point.id));
            let from = all.partition_point(|entry| entry.at / 1000 < second);
            let Some(mut at) = all[from..].iter().position(|entry| entry.key == key).map(|n| from + n) else { continue };
            while at > from && reading.is_after(&all[at - 1].key, point) {
                all.swap(at - 1, at);
                at -= 1;
            }
        }
        all.extend(last.into_iter().map(|(entry, _)| Arc::new(entry)));
        all.reverse();
        Book { more: reading.journals.values().any(|k| !k.whole), ..Book::new(all) }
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

    /// Package `package`'s journal, every change of it, read here and now
    /// where it is another or is still on its way.
    pub(super) fn past_changes(&mut self, package: &str) -> Kept {
        let name = self.past_packages().into_iter().find(|(id, _)| id == package).map_or_else(|| package.to_owned(), |(_, name)| name);
        if let Some(of) = self.past_stale(package.to_owned(), name) {
            self.past_read_whole(of);
        }
        self.past.reading.journals.get(package).cloned().unwrap_or_default()
    }

    /// Package `package`'s journal back to change `id` at least: as much as
    /// is read, where that has it.
    pub(super) fn past_back_to(&mut self, package: &str, id: Option<&String>) -> Kept {
        let stamp = stamp_of(dir_of(&self.data_root(), package).ok().flatten().as_deref());
        let had = self.past.reading.journals.get(package).filter(|k| k.stamp == stamp);
        let has = had.filter(|k| k.whole || id.is_some_and(|id| k.changes().any(|c| c.id == *id)));
        match has {
            Some(kept) => kept.clone(),
            None => self.past_changes(package),
        }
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
        let had = self.past.details.contains_key(shown);
        if !had || self.past.reading.older.as_deref() == Some(shown) {
            let Some(source) = self.past.reading.source(key) else { return };
            // What the entry did is read of files: until they are in, the page
            // says so, or goes by them as they were last.
            let Some((files, now)) = self.past_files(&source, shown, key) else { return };
            self.past.reading.older = (!now).then(|| shown.to_owned());
            if !had || now {
                self.past_put_detail(&source, key, shown, &files);
            }
        }
        self.past_sides(shown);
        self.past_draw(key, shown);
    }

    fn past_put_detail(&mut self, source: &Source, key: &str, shown: &str, files: &Files) {
        let mut detail = match source {
            _ if shown != key => self.past_since(source, key),
            Source::Changes { package, ids } => self.past_saved_detail(package, ids, files),
            Source::Unsaved(edit) => self.past_unsaved_detail(edit),
            Source::Review(id) => self.past_review_detail(*id),
            Source::Commit { .. } => files.commit.clone().unwrap_or_default(),
            Source::Point(_) => Detail::default(),
            Source::Map(n) => self.past_map_detail(*n),
        };
        let was = self.past.details.remove(shown).or_else(|| self.past.reading.before.take().filter(|(of, _)| of == shown).map(|(_, was)| was));
        if let Some(was) = was {
            detail::read_before(&mut detail.things, &was.things);
        }
        // The pictures of those looked at before are let go.
        if self.past.details.len() >= DETAILS {
            self.past.details.clear();
        }
        self.past.details.insert(shown.to_owned(), Arc::new(detail));
    }

    /// What of files says what the entry of `source` did, read beside the
    /// window where that is drawn, and whether it is of the files as they are
    /// now. None while there is nothing to go by yet.
    fn past_files(&mut self, source: &Source, shown: &str, key: &str) -> Option<(Arc<Files>, bool)> {
        let ask = match source {
            _ if shown != key => return Some((Arc::default(), true)),
            Source::Changes { package, ids } => {
                let mut names: Vec<String> = Vec::new();
                for row in self.past_picked(package, ids).iter().flat_map(|c| &c.rows) {
                    if let journal::Row::File(file) = row
                        && !names.contains(&file.file)
                    {
                        names.push(file.file.clone());
                    }
                }
                let dir = dir_of(&self.data_root(), package).ok().flatten();
                match dir.filter(|_| !names.is_empty()) {
                    Some(dir) => FilesOf::Hashes(dir, names),
                    None => return Some((Arc::default(), true)),
                }
            }
            #[cfg(feature = "native")]
            Source::Commit { package, id } => FilesOf::Commit(super::commits::Whole::of(self, package, id)),
            _ => return Some((Arc::default(), true)),
        };
        // A commit stays as it is.
        let rev = if matches!(source, Source::Commit { .. }) { 0 } else { self.package_sets.rev() };
        let of = (shown.to_owned(), rev);
        let aside = self.reads_kept_aside();
        let files = &mut self.past.reading.files;
        let got = files.get(&of, aside, || move || ask.read()).filter(|((whose, _), _)| whose == shown).map(|(at, read)| (Arc::clone(read), *at == of));
        // One that stopped is shown without them.
        if files.stopped(&of) { Some((got.map(|(read, _)| read).unwrap_or_default(), true)) } else { got }
    }

    /// Whether what entry `key` did is still being read.
    pub fn past_waits(&self, key: &str) -> bool {
        let shown = self.past.shown_key(key);
        !self.past.fixed && !self.past.details.contains_key(&shown) && self.past.reading.files.reads()
    }

    /// Reads the sides of one file of detail `shown`, beside the window where
    /// that is drawn: of the thing in front, then of the others, for their
    /// cards.
    fn past_sides(&mut self, shown: &str) {
        let front = self.past.page.thing;
        let Some(detail) = self.past.details.get(shown) else { return };
        let waits = |n: &usize| detail.things.get(*n).and_then(|t| t.file.as_ref()).is_some_and(|f| !f.read);
        let front = front.min(detail.things.len().saturating_sub(1));
        let Some(n) = std::iter::once(front).chain(0..detail.things.len().min(CARDS)).find(waits) else { return };
        let thing = detail.things[n].clone();
        let data = self.data_root();
        // What a journal kept goes by what is in it.
        let of = (thing.package.clone(), thing.id.clone(), thing.file.clone());
        let aside = self.reads_kept_aside();
        let slot = &mut self.past.reading.sides;
        // The folder is looked up there too: that goes through every package.
        let start = || {
            move || {
                let dir = dir_of(&data, &thing.package).ok().flatten();
                sides_read(dir.as_deref(), thing)
            }
        };
        let read = slot.get(&of, aside, start).filter(|(at, _)| **at == of).map(|(_, read)| Arc::clone(read));
        if read.is_none() && !slot.stopped(&of) {
            return;
        }
        if let Some(detail) = self.past.details.get_mut(shown) {
            let thing = &mut Arc::make_mut(detail).things[n];
            if let Some(read) = read {
                thing.sides = read.sides.clone();
                (thing.places, thing.values, thing.note) = (read.places.clone(), read.values.clone(), read.note.clone());
            }
            thing.file.iter_mut().for_each(|file| file.read = true);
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
        things.extend(self.past_maps_since(source, key));
        Detail { things, ..Detail::default() }
    }

    /// The changes `ids` of `package`, the oldest first.
    pub(super) fn past_picked(&mut self, package: &str, ids: &[String]) -> Vec<Change> {
        self.past_back_to(package, ids.first()).changes().filter(|c| ids.contains(&c.id)).cloned().collect()
    }

    fn past_saved_detail(&mut self, package: &str, ids: &[String], files: &Files) -> Detail {
        let changes = self.past_picked(package, ids);
        let dir = dir_of(&self.data_root(), package).ok().flatten();
        let state = self.past_state(package).ok();
        // One that was not asked for before is read here.
        let sha = |file: &str| match (files.hashes.get(file), &dir) {
            (Some(hash), _) => hash.clone(),
            (None, Some(dir)) => super::act::sha_in(dir)(file),
            (None, None) => None,
        };
        let going = self.past_going(package, ids);
        let clashes = state.as_ref().filter(|_| dir.is_some()).map_or_else(Vec::new, |state| self.past_clashes(package, &going, state, &sha));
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

    /// The last change of each package there is, and of each map, for a save
    /// point.
    pub(super) fn past_marks(&mut self) -> BTreeMap<String, String> {
        let data = self.data_root();
        let last = |id: &str| last_id(&dir_of(&data, id).ok()??).ok()?;
        let mut marks: BTreeMap<String, String> = self.past_packages().into_iter().filter_map(|(id, _)| Some((id.clone(), last(&id)?))).collect();
        self.past_points_read();
        marks.extend(self.past.reading.maps.marks());
        marks
    }

    /// Changes the save points with `edit` and keeps them.
    pub(super) fn past_points(&mut self, edit: impl FnOnce(&mut Points)) -> Result<(), String> {
        self.past_points_read();
        let mut points = self.past.reading.points.clone();
        edit(&mut points);
        points.write(&self.data_root())?;
        self.past.reading.points = points;
        self.past.reading.changed();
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
        let entries = entries("br", "BR", list.iter());
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[0].0.words.as_str(), entries[0].1.len()), ("Battle rifle hits harder and is heavier", 2));
        assert_eq!((entries[0].0.key.as_str(), entries[0].0.edits), ("change:br/c-0001", 2));
    }

    #[test]
    fn a_value_saved_again_at_once_is_an_entry_of_its_own() {
        let list = [change(1, "10:00:00", "damage"), change(2, "10:00:01", "damage"), change(3, "10:00:02", "mass")];
        let entries = entries("br", "BR", list.iter());
        let keys: Vec<_> = entries.iter().map(|(e, with)| (e.key.as_str(), with.len())).collect();
        assert_eq!(keys, [("change:br/c-0001", 1), ("change:br/c-0002", 2)]);
    }

    #[test]
    fn what_was_undone_says_so_until_it_is_done_again() {
        let back = |n: u32, at: &str, of: &str| Change { reverts: Some(of.into()), name: format!("Reverted \"{of}\""), ..change(n, at, "damage") };
        let mut list = vec![change(1, "10:00:00", "damage"), back(2, "11:00:00", "c-0001")];
        let all = entries("br", "BR", list.iter());
        assert_eq!((all[0].0.stands, all[1].0.stands), (Stands::Undone, Stands::Kept));
        assert_eq!(all[1].0.words, "Undid: Battle rifle hits harder");
        assert!(all[0].0.about.starts_with("Undone "));
        assert_eq!(entries("br", "BR", list[1..].iter())[0].0.words, "Undid: c-0001", "what it took back is not read yet");
        list.push(back(3, "12:00:00", "c-0002"));
        let all = entries("br", "BR", list.iter());
        assert_eq!([all[0].0.stands, all[1].0.stands, all[2].0.stands], [Stands::Kept, Stands::Undone, Stands::Kept]);
        assert_eq!(all[2].0.words, "Did again: Battle rifle hits harder");
        assert!(all[0].0.about.is_empty());
    }

    #[test]
    fn one_of_two_saved_together_is_undone_by_its_own_name() {
        let back = Change { reverts: Some("c-0001".into()), name: "Reverted \"c-0001\"".into(), ..change(3, "11:00:00", "damage") };
        let list = [change(1, "10:00:00", "damage"), change(2, "10:00:01", "mass"), back];
        let all = entries("br", "BR", list.iter());
        assert_eq!(all[0].0.words, "Battle rifle hits harder and is heavier");
        assert_eq!(all[1].0.words, "Undid: Battle rifle hits harder", "the other stands");
        assert_eq!(all[0].0.stands, Stands::Kept);
    }

    #[test]
    fn a_name_somebody_gave_stands() {
        let mut one = change(1, "10:00:00", "damage");
        one.name = "Try the old damage".into();
        one.by = "agent:codex".into();
        let entry = entries("br", "BR", [one].iter())[0].0.clone();
        assert_eq!((entry.words.as_str(), entry.named, entry.who_words()), ("Try the old damage", true, "codex"));
    }

    #[cfg(feature = "native")]
    #[test]
    fn the_sides_of_a_file_are_read_off_the_windows_thread() {
        let mut app = App::new();
        app.loads.background = true;
        let file = super::super::KeptFile { name: "notes.txt".into(), ..Default::default() };
        let thing = super::super::Thing { id: "notes".into(), file: Some(file), ..Default::default() };
        app.past.details.insert("one".into(), Arc::new(Detail { things: vec![thing], ..Detail::default() }));
        for _ in 0..5_000 {
            let frame = crate::perf::watched::watch(|| app.past_sides("one"));
            assert_eq!(frame.reads, [""; 0]);
            if app.past.details["one"].things[0].file.as_ref().unwrap().read {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("they were never read");
    }
}
