//! What a press on an entry does ([`Ask`]). Nothing here takes a change out
//! of a journal: going back is a change of its own, so it can be undone too.

use std::collections::BTreeMap;
use std::path::Path;

use ::workspace::journal::back::{Holds, State, unwind, wrote_since};
use ::workspace::journal::{self, Change, Journal, Note, Row};
use hostfs as fs;

use super::read::{MAP, Source, key, of_the_level};
use super::{Ask, Choice, Clash, Thing, detail, says};
use crate::App;
use crate::app::changes_history::{author, ms_of};
use crate::app::dates::date_line;
use crate::app::frame::plural;
use crate::app::package_doc;
use crate::app::package_journal::{dir_of, record};

/// What a point is called until it is given a name.
const POINT: &str = "Save point";
/// What the point is called that trying something goes back to.
const TRYING: &str = "Before trying something";

/// The last change of each package that has one.
pub(super) type Marks = BTreeMap<String, String>;

/// Files that were brought in one after the other.
#[derive(Clone, Debug)]
#[cfg_attr(not(feature = "native"), expect(dead_code, reason = "a page brings in no file by its path"))]
pub(super) struct Batch {
    /// The save point before the first.
    point: u64,
    first: String,
    more: usize,
    /// How things stood after the last.
    marks: Marks,
}

/// What is said of what waits.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Verdict {
    Keep,
    Discard,
    /// To be made again, changed so.
    Change(String),
}

/// The SHA-256 of a file of the package in `dir`, as it is now.
pub(super) fn sha_in(dir: &Path) -> impl Fn(&str) -> Option<String> + '_ {
    |file| fs::read(dir.join(file)).ok().map(|bytes| content_hash::Sha256::of(&bytes).to_string())
}

/// Takes the rows of `changes` (the oldest first) that `only` picks back in
/// `state`, the newest first, and says how many went. A place that changed
/// again since goes back where `choose` says so, which is asked once for a
/// place.
fn take_back(
    state: &mut State,
    changes: &[Change],
    only: &dyn Fn(&str, &Row) -> bool,
    sha: &dyn Fn(&str) -> Option<String>,
    choose: &mut dyn FnMut(&str, &Row) -> bool,
) -> Result<usize, String> {
    let mut asked: Vec<(&Row, bool)> = Vec::new();
    let mut went = 0;
    for change in changes.iter().rev() {
        for (n, row) in change.rows.iter().enumerate().rev() {
            let id = detail::row_id(change, n);
            if !only(&id, row) {
                continue;
            }
            let goes = match asked.iter().find(|(first, _)| first.overlaps(row)) {
                Some((_, goes)) => *goes,
                None => match state.holds(row, sha) {
                    Holds::After => true,
                    Holds::Before => false,
                    Holds::Other => {
                        let goes = choose(&id, row);
                        asked.push((row, goes));
                        goes
                    }
                },
            };
            if goes {
                state.put_back(row)?;
                went += 1;
            }
        }
    }
    Ok(went)
}

impl App {
    /// Do what the History page, or an entry shown elsewhere, asks for.
    pub fn run_past(&mut self, ask: Ask) {
        self.past_follow();
        // What clashes is read here and now, before `turn` looks for it.
        if let Ask::Undo { key, thing: None } | Ask::Again(key) | Ask::Keep(key) = &ask {
            self.inline(|app| app.past_read_detail(key, key));
        }
        let Some(ask) = self.past.turn(ask) else { return };
        if self.past.fixed {
            self.past.asked = Some(ask);
            return;
        }
        if let Err(why) = self.past_act(ask) {
            self.error(why);
        }
    }

    fn past_act(&mut self, ask: Ask) -> Result<(), String> {
        match ask {
            Ask::Rename { key, words } => self.past_rename(&key, &words),
            Ask::Save(key) => match self.past_source(&key)? {
                Source::Unsaved(edit) => {
                    let why = self.save_pending(&[edit]).into_iter().next().map(|(_, why)| why);
                    why.map_or(Ok(()), Err)
                }
                _ => Err("That is saved already".into()),
            },
            Ask::Keep(key) => self.past_verdict(&key, Verdict::Keep),
            Ask::Discard(key) => match self.past_source(&key)? {
                // It is what dropping goes back to.
                Source::Point(id) if self.past.reading.points.trying().is_some_and(|p| p.id == id) => {
                    Err("You are trying something from this save point. Keep it or drop it first".into())
                }
                Source::Point(id) => self.past_forget(id, true),
                _ => self.past_verdict(&key, Verdict::Discard),
            },
            Ask::Say { key, words } => self.past_verdict(&key, Verdict::Change(words)),
            Ask::LeaveOut { key, thing, out } => self.past_leave_out(&key, thing, out),
            Ask::Again(key) => match self.past_source(&key)? {
                Source::Point(id) => self.past_forget(id, false),
                Source::Review(id) => self.past_review_again(id),
                _ => self.past_undo(&key),
            },
            Ask::Undo { key, thing: None } | Ask::Settle(key) => self.past_undo(&key),
            Ask::Undo { key, thing: Some(thing) } => self.past_undo_part(&key, thing, None),
            Ask::UndoValue { key, thing, value } => self.past_undo_part(&key, thing, Some(value)),
            Ask::BringBack { key, thing } => self.past_bring_back(&key, thing),
            Ask::Point(words) => self.past_point(&words, false),
            Ask::Try => self.past_try(),
            Ask::Tried { keep } => self.past_tried(keep),
            Ask::Open(key) => self.past_open(&key),
            Ask::Play(from) => self.past_play(from),
            // `turn` answers these.
            Ask::Pick(_) | Ask::Look(_) | Ask::Choose { .. } => Ok(()),
        }
    }

    pub(super) fn past_source(&self, key: &str) -> Result<Source, String> {
        self.past.reading.source(key).ok_or_else(|| "That is not in the history by now".to_owned())
    }

    /// Package `package`'s folder, which has a journal.
    fn past_dir(&self, package: &str) -> Result<std::path::PathBuf, String> {
        dir_of(&self.data_root(), package)?.ok_or_else(|| format!("{} is not here by now", self.package_name(package)))
    }

    fn past_rename(&mut self, key: &str, words: &str) -> Result<(), String> {
        match self.past_source(key)? {
            Source::Changes { package, ids } => {
                let first = ids.first().ok_or("That has no change")?;
                // Empty, the journal's own name stands, and the page's words
                // are then of what it did.
                let own = self.change_read(&package, first)?;
                let name = if words.is_empty() { journal::name_of(&own.rows) } else { words.to_owned() };
                self.change_rename(&package, first, &name).map(|_| ())
            }
            Source::Point(id) => self.past_points(|points| {
                points.rename(id, if words.is_empty() { POINT } else { words });
            }),
            Source::Unsaved(_) => Err("Save it first: the name goes with what is saved".into()),
            Source::Review(_) => Err("Keep it first: the name goes with what is saved".into()),
            Source::Commit { .. } => Err("A version saved outside Studio keeps the words it was made with".into()),
            Source::Map(n) => self.past_map_rename(n, words),
        }
    }

    /// The changes of `package` that are taken back to undo the entry of
    /// `ids`, or, where it is undone, to do it again: those that undid it.
    pub(super) fn past_going(&mut self, package: &str, ids: &[String]) -> Vec<Change> {
        // What took them back came after them.
        let all = self.past_back_to(package, ids.first());
        let gone = super::read::undone(all.changes());
        let by = |id: &String| all.changes().rev().find(|c| c.reverts.as_ref() == Some(id) && !gone.contains(c.id.as_str()));
        let mut going: Vec<Change> = if ids.iter().all(|id| gone.contains(id.as_str())) {
            ids.iter().filter_map(by).cloned().collect()
        } else {
            all.changes().filter(|c| ids.contains(&c.id)).cloned().collect()
        };
        going.sort_by_key(|c| all.changes().position(|a| a.id == c.id));
        going
    }

    /// Takes entry `key` back, or does it again: where it clashes, as it was
    /// chosen.
    fn past_undo(&mut self, key: &str) -> Result<(), String> {
        let (package, ids) = match self.past_source(key)? {
            Source::Changes { package, ids } => (package, ids),
            Source::Unsaved(edit) => return self.past_drop(&edit),
            // What an assistant made clashes with the owner's own.
            Source::Review(_) => return self.past_verdict(key, Verdict::Keep),
            Source::Point(_) | Source::Commit { .. } => return Err("There is nothing of it to undo".into()),
            Source::Map(n) => return self.past_map_undo(n),
        };
        let chosen: BTreeMap<String, bool> = match self.past.details.get(key) {
            Some(detail) => detail.clashes.iter().map(|c| (c.id.clone(), c.takes_back.unwrap_or(false))).collect(),
            None => BTreeMap::new(),
        };
        let going = self.past_going(&package, &ids);
        let last = going.last().map(|c| c.id.clone()).ok_or("That is not in the history by now")?;
        if chosen.values().all(|back| *back) {
            // One change of the journal for each, which names it, so that
            // the list can say what was taken back.
            for change in going.iter().rev() {
                let note = Note { name: Some(format!("Reverted \"{}\"", change.name)), reverts: Some(change.id.clone()), ..Note::default() };
                self.past_take_back(&package, std::slice::from_ref(change), &|_, _| true, &mut |_, _| true, note)?;
            }
        } else {
            let note = Note { name: Some(format!("Undid a part of: {}", self.past_words(key))), ..Note::default() };
            self.past_take_back(&package, &going, &|_, _| true, &mut |id, _| chosen.get(id).copied().unwrap_or(false), note)?;
        }
        // Nothing was written where it was all back already.
        if self.past_changes(&package).changes().next_back().is_some_and(|c| c.id == last) {
            self.info("It is as it was already");
        }
        Ok(())
    }

    /// Thing `thing` of entry `key`, as the page shows it.
    fn past_part(&mut self, key: &str, thing: usize) -> Result<Thing, String> {
        self.inline(|app| app.past_detail(key));
        let shown = self.past.shown_key(key);
        self.past.details.get(&shown).and_then(|d| d.things.get(thing)).cloned().ok_or_else(|| "That is not in it by now".to_owned())
    }

    /// Takes one thing of entry `key` back, or one value of it.
    fn past_undo_part(&mut self, key: &str, thing: usize, value: Option<usize>) -> Result<(), String> {
        let part = self.past_part(key, thing)?;
        let one = match value {
            Some(at) => Some(part.values.get(at).cloned().ok_or("That value is not in it by now")?),
            None => None,
        };
        if let Some(why) = one.as_ref().and_then(|v| v.off.clone()) {
            return Err(why);
        }
        let source = self.past_source(key)?;
        let since = self.past.shown_key(key) != key;
        if part.id.starts_with(MAP) {
            // A map goes back whole.
            return match source {
                Source::Map(n) if !since => self.past_map_undo(n),
                _ => self.past_map_back(&source, key, &part),
            };
        }
        let changes = match &source {
            _ if since => Some((part.package.clone(), self.past_later(&source, key, &part.package))),
            Source::Changes { package, ids } => Some((package.clone(), ids.clone())),
            _ => None,
        };
        match (changes, source) {
            (Some((package, ids)), _) => {
                let changes = self.past_picked(&package, &ids);
                let what = one.as_ref().map_or_else(|| part.name.clone(), |v| format!("{}, {}", part.name, v.name));
                let note = Note { name: Some(format!("Put back: {what}")), ..Note::default() };
                let only = |id: &str, row: &Row| match &one {
                    Some(value) => detail::is_of(value, id),
                    None => says::of_row(row).id == part.id,
                };
                // What was pressed is what is meant: it goes back even where
                // it changed again.
                let mut since = 0;
                let mut count = |_: &str, _: &Row| {
                    since += 1;
                    true
                };
                self.past_take_back(&package, &changes, &only, &mut count, note)?;
                if since > 0 {
                    self.info(format!("Put back over what {} became since. That is in the list too", plural(since, "value", "values")));
                }
                Ok(())
            }
            (None, Source::Unsaved(edit)) => {
                let step = one.and_then(|v| v.id.strip_prefix("step/").map(str::to_owned));
                match step {
                    Some(_) if self.map_step(true) => Ok(()),
                    _ => {
                        self.review_pending(&edit);
                        Ok(())
                    }
                }
            }
            _ => Err("There is nothing of it to put back".into()),
        }
    }

    /// An edit that is not saved, dropped: the open level's by Undo, so that
    /// Redo has it again. Another opens where it is edited.
    fn past_drop(&mut self, edit: &crate::app::pending_edits::PendingEdit) -> Result<(), String> {
        if !of_the_level(edit) {
            self.review_pending(edit);
            self.info("Undo takes it back here, step by step");
            return Ok(());
        }
        let waits = |app: &Self| app.pending_edits(crate::app::pending_edits::Scope::Exit).contains(edit);
        if !waits(&*self) {
            return Ok(());
        }
        let mut steps = 0;
        while waits(&*self) && self.map_step(true) {
            steps += 1;
        }
        if waits(&*self) {
            return Err("Not all of it could be undone. What is left is in the list".into());
        }
        self.info(format!("Undid {}. Redo has them", plural(steps, "step", "steps")));
        Ok(())
    }

    /// Makes everything as it was after entry `key`, or one thing of it.
    fn past_bring_back(&mut self, key: &str, thing: Option<usize>) -> Result<(), String> {
        let source = self.past_source(key)?;
        let words = self.past_words(key);
        if let Some(thing) = thing {
            let part = self.past_part(key, thing)?;
            if part.id.starts_with(MAP) {
                return self.past_map_back(&source, key, &part);
            }
            if part.package.is_empty() {
                return Err("There is nothing of it to bring back".into());
            }
            let later = self.past_later(&source, key, &part.package);
            let changes = self.past_picked(&part.package, &later);
            let name = format!("{} as it was at: {words}", part.name);
            let only = |_: &str, row: &Row| says::of_row(row).id == part.id;
            let note = Note { name: Some(name), ..Note::default() };
            return self.past_take_back(&part.package, &changes, &only, &mut |_, _| true, note);
        }
        self.past_own_point(&format!("Before going back to: {words}"))?;
        // What packages have for a map goes with it, so the maps are first.
        let mut went = self.past_maps_go(&source, key, None)?;
        for (package, _) in self.past_packages() {
            let later = self.past_later(&source, key, &package);
            if later.is_empty() {
                continue;
            }
            let all = self.past_back_to(&package, later.first());
            let before = self.past_state(&package)?;
            let journal = Journal { format: journal::FORMAT, changes: all.changes().cloned().collect() };
            let (after, left) = unwind(&journal, before.clone(), |c| later.contains(&c.id));
            if let Some(why) = left.first() {
                self.error(format!("Not all of {} went back: {why}", self.package_name(&package)));
            }
            let note = Note { name: Some(format!("Back to: {words}")), ..Note::default() };
            if self.past_write(&package, &before, &after, note)? {
                went.push(self.package_name(&package));
            }
        }
        self.past.page.then = None;
        self.past.reading.forget();
        if went.is_empty() {
            self.info("Everything is already as it was then");
        } else {
            self.info(format!("Went back, in {}. It is a new entry, so it can be undone", went.join(", ")));
        }
        Ok(())
    }

    /// Makes the map `part` is as it was after entry `key`.
    fn past_map_back(&mut self, source: &Source, key: &str, part: &Thing) -> Result<(), String> {
        let went = self.past_maps_go(source, key, Some(part))?;
        self.past.page.then = None;
        self.past_follow();
        match went.first() {
            Some(title) => self.info(format!("{title} is as it was then. That is a new entry, so it can be undone")),
            None => self.info("It is as it was already"),
        }
        Ok(())
    }

    /// The changes of `package` that came after entry `key`.
    pub(super) fn past_later(&mut self, source: &Source, key: &str, package: &str) -> Vec<String> {
        // The change it came right after, where that is known by its id.
        let mark = match source {
            Source::Changes { package: of, ids } if of == package => Some(ids.last().cloned()),
            Source::Point(id) => Some(self.past.reading.points.get(*id).and_then(|p| p.marks.get(package)).cloned()),
            _ => None,
        };
        let ids = |changes: &mut dyn Iterator<Item = &Change>| changes.map(|c| c.id.clone()).collect::<Vec<String>>();
        if let Some(mark) = mark {
            let all = self.past_back_to(package, mark.as_ref());
            let from = mark.and_then(|id| all.changes().position(|c| c.id == id)).map_or(0, |at| at + 1);
            return ids(&mut all.changes().skip(from));
        }
        let at = self.past.book.as_ref().and_then(|b| b.entry(key)).map_or(0, |e| e.at);
        let later = |c: &&Change| ms_of(&c.at).unwrap_or(0) > at;
        // One that is not later has to be there to know that all are.
        let known = self.past.reading.journals.get(package).and_then(|k| k.changes().next().filter(|c| !later(c)).map(|c| c.id.clone()));
        let all = self.past_back_to(package, known.as_ref());
        ids(&mut all.changes().skip_while(|c| !later(c)))
    }

    /// [`take_back`] of `changes` of `package`, written as one change.
    fn past_take_back(
        &mut self,
        package: &str,
        changes: &[Change],
        only: &dyn Fn(&str, &Row) -> bool,
        choose: &mut dyn FnMut(&str, &Row) -> bool,
        note: Note,
    ) -> Result<(), String> {
        let dir = self.past_dir(package)?;
        let before = self.past_state(package)?;
        let mut after = before.clone();
        let went = take_back(&mut after, changes, only, &sha_in(&dir), choose)?;
        if went > 0 {
            self.past_write(package, &before, &after, note)?;
        }
        self.past.page.choosing = false;
        Ok(())
    }

    /// Writes package `package` as `after`, as one change of its journal.
    /// Whether that changed anything.
    fn past_write(&mut self, package: &str, before: &State, after: &State, note: Note) -> Result<bool, String> {
        let data = self.data_root();
        let dir = self.past_dir(package)?;
        let now = |file: &str| {
            let bytes = fs::read(dir.join(file)).ok()?;
            Some((content_hash::Sha256::of(&bytes).to_string(), bytes.len() as u64))
        };
        let size = |sha: &str| journal::blob(&dir, sha).ok().map(|bytes| bytes.len() as u64);
        let files = after.files_to_write(&now, &size);
        let mut rows: Vec<Row> = files.iter().map(|f| f.row.clone()).collect();
        rows.extend(journal::diff_manifest(&before.manifest, &after.manifest)?);
        let patches = !journal::diff_patches(&before.patches, &after.patches).is_empty();
        if rows.is_empty() && !patches {
            return Ok(false);
        }
        // Read before anything is written, and what is written over kept.
        let (mut puts, mut were) = (Vec::new(), Vec::new());
        for file in &files {
            puts.push((file, file.sha.as_deref().map(|sha| journal::blob(&dir, sha)).transpose()?));
            let held = fs::read(dir.join(&file.file)).ok();
            if let Some(bytes) = &held {
                journal::keep(&dir, bytes)?;
            }
            were.push((file, held));
        }
        let gave = self.packages_gave();
        let label = note.name.clone().unwrap_or_else(|| "go back in History".to_owned());
        let had = self.past_changes(package).changes().len();
        if !rows.is_empty() {
            package_doc::restore(&data, package, &puts, Some(&after.manifest)).map_err(|e| e.to_string())?;
        }
        if patches {
            if let Err(why) = self.patches_write_as(package, &after.patches, note, rows) {
                if !were.is_empty() || after.manifest != before.manifest {
                    package_doc::restore(&data, package, &were, Some(&before.manifest)).map_err(|e| format!("{why}. Could not put its files back: {e}"))?;
                }
                return Err(why);
            }
        } else {
            record(package, &dir, note, rows)?;
            self.packages_changed();
        }
        let names: Vec<String> = files.iter().map(|f| f.file.clone()).collect();
        self.sound_files_back(package, &names)?;
        self.cinematic_files_back(package, &names);
        self.follow_packages(gave, &label);
        if let Some(made) = self.past_changes(package).changes().nth(had).map(|c| c.id.clone()) {
            self.past_made(package, &made);
        }
        Ok(true)
    }

    /// Change `id` of `package` is what was just done: it is picked.
    fn past_made(&mut self, package: &str, id: &str) {
        self.past.page.choosing = false;
        self.past.page.then = None;
        self.past.reading.forget();
        self.past_follow();
        self.past_select_save(package, id);
    }

    pub(in crate::app) fn past_select_save(&mut self, package: &str, id: &str) {
        let found = self.past_changes(package).holding(id).map(|(entry, _)| entry.key.clone());
        self.past.pick(Some(found.unwrap_or_else(|| key(package, id))));
    }

    fn past_words(&self, key: &str) -> String {
        self.past.book.as_ref().and_then(|b| b.entry(key)).map_or_else(String::new, |e| e.words.clone())
    }

    /// From here on something is tried: a point to go back to, until it is
    /// kept or dropped.
    fn past_try(&mut self) -> Result<(), String> {
        if self.past.reading.points.trying().is_some() {
            return Err("You are trying something already. Keep it or drop it first".into());
        }
        self.past_point(TRYING, true)
    }

    /// What was tried stays, or everything goes back to where it began.
    fn past_tried(&mut self, keep: bool) -> Result<(), String> {
        let id = self.past.reading.points.trying().ok_or("You are not trying anything")?.id;
        if !keep {
            // What is not saved of it goes too.
            for edit in self.pending_edits(crate::app::pending_edits::Scope::Exit) {
                if of_the_level(&edit) {
                    self.past_drop(&edit)?;
                }
            }
            self.past.reading.forget();
            self.past_follow();
            self.past_bring_back(&format!("point:{id}"), None)?;
        }
        self.past_points(|points| points.tried(id))?;
        self.past_follow();
        if keep {
            self.info("What you tried stays. The point before it is still in the list");
        }
        Ok(())
    }

    /// Takes save point `id` off the list, or puts it back. It stays picked.
    fn past_forget(&mut self, id: u64, off: bool) -> Result<(), String> {
        self.past_points(|points| points.forget(id, off))?;
        self.past_follow();
        Ok(())
    }

    /// Saves everything and names this moment; `trying` where it is one that
    /// something is tried from.
    fn past_point(&mut self, words: &str, trying: bool) -> Result<(), String> {
        let edits = self.pending_edits(crate::app::pending_edits::Scope::Exit);
        let left = self.save_pending(&edits);
        self.past.reading.forget();
        let marks = self.past_marks();
        let mut id = 0;
        let at = crate::app::dates::now_ms();
        self.past_points(|points| {
            id = points.add(if words.is_empty() { POINT } else { words }, at, false, marks);
            if trying {
                points.try_from(id);
            }
        })?;
        self.past_follow();
        let key = format!("point:{id}");
        self.past.pick(Some(key.clone()));
        if words.is_empty() {
            self.past.renames = Some(key);
        }
        match left.first() {
            Some((_, why)) => Err(format!("{} not saved and not in the save point: {why}", plural(left.len(), "edit is", "edits are"))),
            None => Ok(()),
        }
    }

    /// A point ick makes by itself before something big, where anything
    /// changed since the last one.
    pub fn past_own_point(&mut self, words: &str) -> Result<(), String> {
        match self.past_moment() {
            Some((at, marks)) if !marks.is_empty() => self.past_point_of(words, at, marks).map(drop),
            _ => Ok(()),
        }
    }

    /// This moment, for a point of it: when it is, and the last change of
    /// each package.
    fn past_moment(&mut self) -> Option<(u64, Marks)> {
        if self.past.fixed {
            return None;
        }
        self.past_points_read();
        Some((crate::app::dates::now_ms(), self.past_marks()))
    }

    /// The point of ick's own for a moment. `None` where the last one is of
    /// the same.
    fn past_point_of(&mut self, words: &str, at: u64, marks: Marks) -> Result<Option<u64>, String> {
        if self.past.reading.points.last().is_some_and(|p| p.marks == marks) {
            return Ok(None);
        }
        let mut id = 0;
        self.past_points(|points| id = points.add(words, at, true, marks))?;
        Ok(Some(id))
    }

    /// Does `work`, and where that went well leaves a save point of the
    /// moment before it. One that cannot be written is said, and undoes
    /// nothing.
    pub(crate) fn past_around<T, E>(&mut self, words: &str, work: impl FnOnce(&mut Self) -> Result<T, E>) -> Result<T, E> {
        let before = self.past_moment();
        let done = work(self)?;
        if let Some((at, marks)) = before
            && let Err(why) = self.past_point_of(words, at, marks)
        {
            self.error(format!("No save point was made: {why}"));
        }
        self.past.reading.forget();
        Ok(done)
    }

    /// [`Self::past_around`] for `work` that brings `file` into a package.
    /// Files that come one after the other, with nothing else changed between
    /// them, have the point of the first.
    #[cfg(feature = "native")]
    pub(crate) fn past_brings<T, E>(&mut self, file: &Path, work: impl FnOnce(&mut Self) -> Result<T, E>) -> Result<T, E> {
        let before = self.past_moment();
        let done = work(self)?;
        let Some((at, marks)) = before else { return Ok(done) };
        let after = self.past_marks();
        let batch = self.past.reading.batch.take();
        let same = |b: &Batch| b.marks == marks && self.past.reading.points.get(b.point).is_some_and(|p| p.by_itself && !p.forgotten);
        let made = match batch.filter(same) {
            Some(b) => {
                let more = b.more + 1;
                let words = format!("Before {} and {more} more were brought in", b.first);
                self.past_points(|points| points.says(b.point, &words)).map(|()| Some(Batch { more, marks: after, ..b }))
            }
            None => {
                let first = file.file_name().map_or_else(|| "a file".to_owned(), |n| n.to_string_lossy().into_owned());
                let point = self.past_point_of(&format!("Before {first} was brought in"), at, marks);
                point.map(|point| point.map(|point| Batch { point, first, more: 0, marks: after }))
            }
        };
        match made {
            Ok(batch) => self.past.reading.batch = batch,
            Err(why) => self.error(format!("No save point was made: {why}")),
        }
        self.past.reading.forget();
        Ok(done)
    }

    /// [`Self::past_own_point`] for what goes on without one: a point that
    /// cannot be written is said, and stops nothing.
    pub(crate) fn past_before(&mut self, words: &str) {
        if let Err(why) = self.past_own_point(words) {
            self.error(format!("No save point was made: {why}"));
        }
    }

    /// Brings what entry `key` is of to the front, where it is edited.
    fn past_open(&mut self, key: &str) -> Result<(), String> {
        let package = match self.past_source(key)? {
            Source::Unsaved(edit) => {
                self.review_pending(&edit);
                return Ok(());
            }
            Source::Review(id) => return self.past_open_review(id),
            Source::Changes { package, .. } | Source::Commit { package, .. } => package,
            Source::Point(_) => return Err("A save point is of everything".into()),
            Source::Map(n) => return self.past_map_open(n),
        };
        let at = self.past.page.thing;
        let id = self.past_part(key, at).or_else(|_| self.past_part(key, 0)).ok().map(|t| t.id);
        let tag = id.as_deref().map(|id| id.split_once('#').map_or(id, |(tag, _)| tag)).filter(|id| id.contains(':'));
        match tag {
            Some(tag) => self.open_page(&format!("tag:{tag}")),
            None => self.open_page(&format!("package:{package}")),
        }
    }

    /// What clashes with taking `changes` of `package` back.
    pub(super) fn past_clashes(&mut self, package: &str, changes: &[Change], state: &State, sha: &dyn Fn(&str) -> Option<String>) -> Vec<Clash> {
        let mut found: Vec<(String, Row)> = Vec::new();
        let mut trial = state.clone();
        let mut see = |id: &str, row: &Row| {
            found.push((id.to_owned(), row.clone()));
            true
        };
        // What it would be after is not needed, only what it asks.
        let _ = take_back(&mut trial, changes, &|_, _| true, sha, &mut see);
        if found.is_empty() {
            return Vec::new();
        }
        // Those after it are all that is looked through.
        let all = self.past_back_to(package, changes.first().map(|c| &c.id));
        let journal = Journal { format: journal::FORMAT, changes: all.changes().cloned().collect() };
        let clash = |(id, row): (String, Row)| {
            let of = says::of_row(&row);
            let since = id.split_once('/').and_then(|(change, _)| wrote_since(&journal, change, &row));
            let note = since.map_or_else(
                || "Changed outside the history".to_owned(),
                |c| format!("{}, {}", author(&c.by), ms_of(&c.at).map_or_else(String::new, date_line)),
            );
            let [now, back] = detail::sides_of(&row, since.and_then(|c| c.rows.iter().rev().find(|r| row.overlaps(r))));
            let name = if row_field(&row).is_empty() { of.name } else { format!("{}, {}", of.name, row_field(&row)) };
            Clash {
                id,
                name,
                kind: of.kind,
                now: Choice { words: now, note, picture: None },
                back: Choice { words: back, note: "As it was before this".into(), picture: None },
                takes_back: None,
            }
        };
        found.into_iter().map(clash).collect()
    }

    /// Leaves thing `thing` of what waits out of what is kept, or takes it in
    /// again.
    fn past_leave_out(&mut self, key: &str, thing: usize, out: bool) -> Result<(), String> {
        let Source::Review(id) = self.past_source(key)? else { return Err("Only what waits can be left out".into()) };
        // The page shows it at once, so it is read again where it is refused.
        self.past_review_leave_out(id, thing, out).inspect_err(|_| {
            self.past.details.remove(key);
        })
    }
}

fn row_field(row: &Row) -> String {
    match row {
        Row::Field(f) => detail::field_words(&f.key, &f.field),
        Row::Header(h) => crate::app::field_addr::FieldPath::new(h.field.as_str()).words(),
        Row::Patch(_) | Row::File(_) | Row::Item(_) => String::new(),
    }
}
