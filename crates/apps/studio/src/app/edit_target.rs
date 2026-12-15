//! Edits go to the edit target (docs/apps/studio/studio-redesign.md, "Editing a
//! disc asset"). The edit target is a local package
//! (`<data>/packages/target.txt`, `package_doc::target`). Every change to
//! the open map's tags is written there as scoped patches
//! (`patches.yaml`, `workspace::patches`), by [`edit_lines`] and
//! `workspace::patches::journal` after each write, undo and redo. The file
//! is the journal: an undo that takes a field back to the file's bytes
//! takes out the patch line the document wrote, also after the package was
//! saved. A new patch takes the maps of the bench's scope
//! (`App::default_maps`).
//!
//! The journal takes out only lines the document wrote to that package
//! (`EditState::owned`). A line already in the package stays, also on a tag
//! the document changes, and so do patches that do not reach the open map.
//! Choosing another package writes nothing: the lines the document held
//! until then belong to the earlier package (`EditState::base`), and the
//! new target gets only what changes after the switch.
//! Save looks for those earlier lines in the packages they were written
//! to, names where they are, and counts one no package holds as not saved.
//!
//! Without a target, edits to the map's tags go to the local package
//! `scratch` (`App::patch_package`), made on the first write and named in
//! the global bar all the same; nothing asks first. Saving an item (a
//! variant, a script, a voice line) with no target still asks for a package
//! in the picker, and the agent API answers `NO_TARGET` for those.
use std::collections::{BTreeMap, BTreeSet};

use ::workspace::{SetLine, TagEdit};
use ::workspace::patches::{Patch, Receipt};
use content::package::{ALWAYS_ON, MapScope, Maps};

use super::edit_lines;
use super::package_doc;
use super::tag_doc::TagAction;
use super::Action;
use crate::App;

/// What an edit without a target says; the API's `NO_TARGET` message.
pub const NO_TARGET: &str = "there is no edit target: package.target {id} sets one (or the window's first edit asks)";

/// The answer to the first-edit picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditChoice {
    /// An existing local package.
    Existing(String),
    /// A new package of this display name, its id made from it ([`slug_of`]).
    New(String),
    /// A new package of this display name (0) and id (1): the picker's
    /// free id when the name's own is taken ([`NewPackage::Taken`]).
    NewAs(String, String),
    /// Drop the change that asked.
    Cancel,
}

/// The first-edit picker while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picker {
    /// The name typed for **New package...**: kept when Create fails.
    pub new_name: String,
    /// What is waiting on the choice, as the picker heads it: `Choose
    /// where to save the playlist file`. `None` when nothing waits.
    pub why: Option<String>,
    /// Why the last choice did not set the target, said under the name
    /// until the name changes.
    pub error: Option<String>,
    /// The name field takes the keyboard on the picker's next frame.
    pub focus: bool,
}

/// What **Create and use package** makes of a typed name, checked as it is
/// typed so the picker says it before anything closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewPackage {
    /// No name yet.
    Empty,
    /// A package of this id can be made.
    Free(String),
    /// A package has the name's id already: `name` is its display name,
    /// `local` whether it is a local package edits can go to instead, and
    /// `free` the first numbered id that no package has.
    Taken { id: String, name: String, local: bool, free: String },
}

impl NewPackage {
    /// Why Create is off, or `None` when it can make the package.
    pub fn refusal(&self) -> Option<String> {
        match self {
            Self::Empty => Some("Enter a package name".to_owned()),
            Self::Free(_) => None,
            Self::Taken { id, .. } => Some(format!("Package ID {id} already exists")),
        }
    }
}

/// [`NewPackage`] for `name` over the packages there are, `(id, name,
/// local)`. The ids Studio keeps for itself (`ALWAYS_ON`) are taken too.
/// The write checks again (`package_doc::new`).
pub fn new_package(name: &str, known: &[(String, String, bool)]) -> NewPackage {
    if name.trim().is_empty() {
        return NewPackage::Empty;
    }
    let owner = |id: &str| {
        known
            .iter()
            .find(|(k, _, _)| k == id)
            .map(|(_, name, local)| (name.clone(), *local))
            .or_else(|| ALWAYS_ON.contains(&id).then(|| (id.to_owned(), false)))
    };
    let id = slug_of(name);
    let Some((name, local)) = owner(&id) else {
        return NewPackage::Free(id);
    };
    let free = (2..)
        .map(|n| {
            let tail = format!("-{n}");
            let head: String = id.chars().take(40 - tail.len()).collect();
            format!("{}{tail}", head.trim_end_matches('-'))
        })
        .find(|candidate| owner(candidate).is_none())
        .expect("a numbered id is free");
    NewPackage::Taken { id, name, local, free }
}

/// Where edits go, and what is waiting for it.
#[derive(Default)]
pub struct EditState {
    /// Whether edits go to the target: the Studio sets it
    /// ([`App::edits_to_target`]); a document held in a test without a data
    /// root of its own does not touch the user's packages.
    armed: bool,
    /// The picker, open while a change waits for a target.
    pub picker: Option<Picker>,
    /// The change the picker was opened for.
    held: Option<TagAction>,
    pub(super) held_asset: Option<super::assets::CreateAsset>,
    pub(crate) new_tag: Option<super::assets::NewTagDraft>,
    held_save: Option<HeldSave>,
    /// The package the journal below is for: a change of target starts a
    /// new one, so the switch itself writes nothing.
    for_pkg: Option<String>,
    /// The lines this document wrote to `for_pkg`, by tag (`group:path`)
    /// and field path: the only lines its journal may take out.
    owned: BTreeSet<(String, String)>,
    /// The lines the document held when edits began going to `for_pkg`:
    /// an earlier package's, so they are not copied into this one.
    base: Vec<TagEdit>,
    /// The packages the journal wrote to before `for_pkg`, oldest first:
    /// where Save looks for the lines of `base`.
    earlier: Vec<String>,
    /// The document's lines at the last journal.
    last: Vec<TagEdit>,
    /// The map's tag document the journal is for.
    rev: Option<u64>,
    /// Notices already shown, so each is said once.
    said: BTreeSet<String>,
    /// Save left edits a package cannot hold: the window offers Export
    /// map... for them (`App::take_export_offer`).
    export_offer: bool,
}

/// What the edit target holds of the open map's tag changes after a
/// journal ([`App::journal_edit_lines`]).
#[derive(Debug, Default)]
pub(super) struct Journalled {
    /// Every tag change is a line in the package.
    pub held: bool,
    /// What a line cannot say, so is in no package.
    pub skipped: Vec<String>,
}

/// What the build makes of the lines a document wrote to a package on the
/// open map, from the package's receipt rather than the lines asked for
/// ([`tally`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Tally {
    /// Lines whose patch applies on the map.
    pub applied: usize,
    /// Each patch holding such a line that does not apply, with why.
    pub skipped: Vec<String>,
}

enum HeldSave {
    Document(Action),
    Prompt,
    /// The Pending edits list's Save all (`None`) or one row's Save,
    /// waiting on a package: it runs again once one is picked.
    List(Option<super::pending_edits::PendingEdit>),
}

impl EditState {
    pub(super) fn uses_target(&self) -> bool {
        self.armed
    }

    /// Open the first-edit picker with nothing held, its name field taking
    /// the keyboard.
    pub fn open_picker(&mut self) {
        self.picker.get_or_insert_with(|| Picker { focus: true, ..Picker::default() });
    }

    /// Open the picker for a save that waits on it, headed with `why`.
    fn ask_for_save(&mut self, why: String) {
        self.picker.get_or_insert_with(|| Picker { focus: true, ..Picker::default() }).why = Some(why);
    }
}

/// The picker's heading for a save of `what` that waits on a package, and
/// the line the Log keeps. A choice, not a refusal: nothing went wrong.
fn save_question(what: &str) -> String {
    format!("Choose where to save {what}: it is saved as an item of a package, so pick one or make one")
}

/// What a held save writes, in the picker's words.
fn save_what(action: &Action) -> &'static str {
    match action {
        Action::SaveHopper => "this playlist file",
        Action::SaveRules => "this rules script",
        Action::SaveAnimation { .. } => "this animation",
        Action::SaveVoiceLines(_) | Action::SaveVoiceClip { .. } | Action::KeepNewLine { .. } => "these voice lines",
        Action::SaveVrGrip(_) => "this VR pose",
        _ => "this document",
    }
}

/// A package id from a display name: lowercase letters, digits and `-`.
pub fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "my-edits".to_owned()
    } else {
        slug.chars().take(40).collect::<String>().trim_end_matches('-').to_owned()
    }
}

/// The lines of `now` that are not in `base` as they are: a field set again
/// to another value counts, one still at `base`'s value does not.
fn lines_since(now: &[TagEdit], base: &[TagEdit]) -> Vec<TagEdit> {
    now.iter()
        .filter_map(|e| {
            let set: Vec<_> = e.set.iter().filter(|l| !in_lines(base, &e.tag, l)).cloned().collect();
            (!set.is_empty()).then(|| TagEdit { set, ..e.clone() })
        })
        .collect()
}

/// Whether `lines` set `l`'s field of `tag` to `l`'s value.
fn in_lines(lines: &[TagEdit], tag: &str, l: &SetLine) -> bool {
    lines
        .iter()
        .filter(|b| b.tag == tag)
        .flat_map(|b| b.set.iter())
        .any(|b| b.path == l.path && b.value == l.value)
}

/// Whether a patch of `list` that `receipt` applies on `map` sets `l`'s
/// field of `tag` to `l`'s value.
fn applies(list: &[Patch], receipt: &Receipt, map: &str, tag: &str, l: &SetLine) -> bool {
    let Some(on_map) = receipt
        .maps
        .iter()
        .find(|(m, _)| m.eq_ignore_ascii_case(map))
        .map(|(_, r)| r)
    else {
        return false;
    };
    list.iter().any(|p| {
        p.on
            && p.tag == tag
            && on_map.applies.contains(&p.id)
            && p.set.iter().any(|x| x.path == l.path && x.value == l.value)
    })
}

/// "1 tag edit", "3 tag edits".
pub(super) fn tag_edits(n: usize) -> String {
    if n == 1 { "1 tag edit".to_owned() } else { format!("{n} tag edits") }
}

/// The lines of `list` the document wrote (`owns`, by tag and field path),
/// counted by what `receipt` gives map `map`: a patch that applies counts
/// its lines; one its guard skips, that is off, whose tag the map lacks or
/// that does not reach the map is named with why.
pub(super) fn tally(
    list: &[Patch],
    owns: &dyn Fn(&str, &str) -> bool,
    receipt: &Receipt,
    map: &str,
) -> Tally {
    let on_map = receipt
        .maps
        .iter()
        .find(|(m, _)| m.eq_ignore_ascii_case(map))
        .map(|(_, r)| r);
    let mut out = Tally::default();
    for p in list {
        let lines: Vec<&str> = p
            .set
            .iter()
            .filter(|l| owns(&p.tag, &l.path))
            .map(|l| l.path.as_str())
            .collect();
        if lines.is_empty() {
            continue;
        }
        let why = match on_map {
            _ if !p.on => Some("the patch is off".to_owned()),
            Some(r) if r.applies.contains(&p.id) => None,
            Some(r) => Some(match r.skips.iter().find(|s| s.patch == p.id) {
                Some(s) => s.why.clone(),
                None if r.lacks.contains(&p.id) => format!("{map} lacks the tag"),
                None => format!("it does not reach {map}"),
            }),
            None => Some(format!("it does not reach {map}")),
        };
        match why {
            None => out.applied += lines.len(),
            Some(why) => out.skipped.push(format!(
                "{} ({} of {}), which the build skips on {map}: {why}",
                p.id,
                lines.join(", "),
                p.tag
            )),
        }
    }
    out
}

impl App {
    /// [`tally`] of package `id`'s patches on disk for map `map`, over the
    /// lines this document wrote there.
    pub(super) fn target_tally(&mut self, id: &str, map: &str) -> Result<Tally, String> {
        let (list, receipt) = self.patches_receipt(id)?;
        let owned = &self.edits.owned;
        let owns = |tag: &str, path: &str| owned.contains(&(tag.to_owned(), path.to_owned()));
        Ok(tally(&list, &owns, &receipt, map))
    }

    /// The document's lines from before edits went to package `id`
    /// (`EditState::base`, still at the value they had then), each looked
    /// for in `id` and the packages the journal wrote to before, newest
    /// first: `(package, lines)` for those a package holds and its build
    /// applies on `map`, and each line no package holds. Choosing another
    /// package writes nothing, so Save checks these where they were written
    /// rather than counting the new target as holding them.
    pub(super) fn earlier_tally(&mut self, id: &str, map: &str) -> (Vec<(String, usize)>, Vec<String>) {
        let base = &self.edits.base;
        let before: Vec<(String, SetLine)> = self
            .edits
            .last
            .iter()
            .flat_map(|e| {
                e.set
                    .iter()
                    .filter(move |l| in_lines(base, &e.tag, l))
                    .map(move |l| (e.tag.clone(), l.clone()))
            })
            .collect();
        if before.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let mut homes = vec![id.to_owned()];
        homes.extend(self.edits.earlier.iter().rev().filter(|p| *p != id).cloned());
        let read: Vec<(String, Vec<Patch>, Receipt)> = homes
            .into_iter()
            .filter_map(|p| self.patches_receipt(&p).ok().map(|(list, r)| (p, list, r)))
            .collect();
        let mut held: Vec<(String, usize)> = Vec::new();
        let mut missed = Vec::new();
        for (tag, l) in &before {
            match read.iter().find(|(_, list, r)| applies(list, r, map, tag, l)) {
                Some((p, ..)) => match held.iter_mut().find(|(h, _)| h == p) {
                    Some((_, n)) => *n += 1,
                    None => held.push((p.clone(), 1)),
                },
                None => missed.push(format!(
                    "{} of {tag}, made before edits went to {id}: no package it was written to holds it for {map}",
                    l.path
                )),
            }
        }
        (held, missed)
    }

    /// Take back the tag steps past `mark` (an undo-length mark) for a
    /// command that was refused after it changed something, and write the
    /// journal again: a refused command leaves the tags, the session's
    /// patches and the edit target as they were.
    pub(crate) fn roll_back_tags(&mut self, mark: usize) {
        if self.tags.undo_len() > mark {
            self.tags.rollback(mark);
            self.push_tag_patches();
        }
    }

    /// Make edits go to the edit target: the Studio's setting.
    pub fn edits_to_target(&mut self) {
        self.edits.armed = true;
    }

    /// The edit target: a local package. The bar draws it every frame, and
    /// reading it loads every package's manifest, so it is read at most once
    /// a second (as the package set is, `package_set::STAMP_EVERY`) and
    /// again at once after Studio writes packages (`packages_changed`).
    pub fn edit_target(&self) -> Option<String> {
        let root = self.data_root();
        let mut seen = self.edit_target_seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, of, target)) = seen.as_ref()
            && *of == root
            && at.elapsed() < super::package_set::STAMP_EVERY
        {
            return target.clone();
        }
        let target = package_doc::target(&root);
        *seen = Some((std::time::Instant::now(), root, target.clone()));
        target
    }

    /// Why an edit cannot be made. An edit with no write target goes to the
    /// local `scratch` package, so there is none.
    pub fn edit_refusal(&self) -> Option<&'static str> {
        None
    }

    /// The local packages the picker lists: `(id, name)`.
    pub fn local_packages(&self) -> Vec<(String, String)> {
        // Listed in menus each frame they are open: the cached set.
        self.package_set()
            .listed
            .iter()
            .filter(|l| l.dir.is_some())
            .map(|l| (l.id.clone(), l.name.clone()))
            .collect()
    }

    /// Every package there is, `(id, name, local)`: the ids a new package
    /// cannot take ([`new_package`]).
    pub fn known_packages(&self) -> Vec<(String, String, bool)> {
        self.package_set()
            .listed
            .iter()
            .map(|l| (l.id.clone(), l.name.clone(), l.dir.is_some()))
            .collect()
    }

    /// A change of the tag editor on its way in: handed back to run. With no
    /// write target it is written to `scratch` (`App::patch_package`); no
    /// picker is asked first.
    pub(super) fn gate_tag_action(&mut self, action: TagAction) -> Option<TagAction> {
        Some(action)
    }

    /// A save with no package to go to: the picker asks, headed with what
    /// waits, and the save runs once one is chosen. The Log keeps the
    /// question as information; the agent API's own refusal is `NO_TARGET`.
    pub(super) fn hold_target_save(&mut self, action: Action) {
        let why = save_question(save_what(&action));
        self.edits.held_save = Some(HeldSave::Document(action));
        self.edits.ask_for_save(why.clone());
        self.info(why);
    }

    /// The Pending edits list's Save all (`row` `None`) or one row's Save
    /// waits on a package for `what`: the picker asks, and the save runs
    /// again with the package picked. Cancel leaves the list as it was.
    pub(super) fn hold_list_save(&mut self, row: Option<super::pending_edits::PendingEdit>, what: &str) {
        let why = save_question(what);
        self.edits.held_save = Some(HeldSave::List(row));
        self.edits.ask_for_save(why.clone());
        self.info(why);
    }

    /// Whether Save asked for Export map... (it left edits a package
    /// cannot hold); asking clears it, so the window opens it once.
    pub fn take_export_offer(&mut self) -> bool {
        std::mem::take(&mut self.edits.export_offer)
    }

    pub(super) fn offer_export(&mut self) {
        self.edits.export_offer = true;
    }

    pub(super) fn hold_prompt_save(&mut self) {
        self.edits.held_save = Some(HeldSave::Prompt);
        self.edits.open_picker();
    }

    /// [`Action::ChooseEditTarget`].
    pub(super) fn choose_edit_target(&mut self, choice: EditChoice) {
        let data = self.data_root();
        // A failed Create keeps the name as typed, and says why under it.
        let typed = match &choice {
            EditChoice::New(name) | EditChoice::NewAs(name, _) => name.clone(),
            _ => String::new(),
        };
        let picked = match choice {
            EditChoice::Cancel => {
                self.edits.picker = None;
                self.edits.held = None;
                self.edits.held_asset = None;
                self.edits.held_save = None;
                return;
            }
            EditChoice::Existing(id) => Ok(id),
            EditChoice::New(name) => {
                let id = slug_of(&name);
                package_doc::new(&data, &id, name.trim()).map(|_| id)
            }
            EditChoice::NewAs(name, id) => package_doc::new(&data, &id, name.trim()).map(|_| id),
        };
        let set = picked.and_then(|id| package_doc::edit_target(&data, Some(id.as_str()), false).map(|_| id));
        match set {
            Ok(id) => {
                self.packages_changed();
                self.edits.picker = None;
                self.info(format!("edits go to {id}"));
                if let Some(save) = self.edits.held_save.take() {
                    match save {
                        HeldSave::Document(action) => self.run(action),
                        HeldSave::Prompt | HeldSave::List(None) => self.resolve(super::Answer::Save),
                        HeldSave::List(Some(row)) => self.save_pending_row(&row),
                    }
                    return;
                }
                match self.edits.held.take() {
                    Some(action) => self.run_map_tag(action),
                    None => self.sync_edit_lines(),
                }
                if let Some(request) = self.edits.held_asset.take() {
                    self.create_in_target(request);
                }
            }
            Err(e) => {
                let why = self.edits.picker.take().and_then(|p| p.why);
                self.edits.picker = Some(Picker { new_name: typed, why, error: Some(e.to_string()), focus: true });
                self.error(e.to_string());
            }
        }
    }

    /// Write the open map's changes to the edit target as patches. Does
    /// nothing with no target, or with edits not going to it.
    pub(super) fn sync_edit_lines(&mut self) {
        if let Err(e) = self.journal_edit_lines() {
            self.error(e);
        }
    }

    /// [`Self::sync_edit_lines`], answering what the package holds of the
    /// document's changes, or why nothing was written.
    pub(super) fn journal_edit_lines(&mut self) -> Result<Journalled, String> {
        if !self.tags.is_open() {
            return Ok(Journalled { held: true, ..Journalled::default() });
        }
        let Some(map) = self.session.map_name().map(str::to_owned) else {
            return Ok(Journalled { held: true, ..Journalled::default() });
        };
        if !self.edits.armed {
            // A test's document: its changes go to no package.
            let now = edit_lines::of_doc(&self.tags);
            return Ok(Journalled { held: now.changed.is_empty(), skipped: now.skipped });
        }
        let (all, skipped) = self.doc_lines();
        let id = self.patch_package(None);
        if self.edits.for_pkg.as_deref() != Some(id.as_str()) {
            // Choosing a package changes only where later edits go: what
            // the document held until now is the earlier package's, and
            // nothing already in this one is the document's to take out.
            if let Some(old) = self.edits.for_pkg.take() {
                self.edits.base = std::mem::take(&mut self.edits.last);
                self.edits.earlier.retain(|p| *p != old);
                self.edits.earlier.push(old);
            }
            self.edits.owned.clear();
            self.edits.for_pkg = Some(id.clone());
        }
        self.edits.last = all.clone();
        let now = lines_since(&all, &self.edits.base);
        let mut list = self
            .patches_read(&id)
            .map_err(|e| format!("{id}'s patches do not read, so no edit was written: {e}"))?;
        let class = self.map_classes().ok().and_then(|c| c.get(&map).copied());
        let reaches = |m: &Maps| match m {
            Maps::Scope(MapScope::All) => true,
            Maps::Scope(s) => class.is_none_or(|c| c == *s),
            Maps::Names(n) => n.iter().any(|x| x.eq_ignore_ascii_case(&map)),
        };
        let defaults: BTreeMap<String, Maps> = now
            .iter()
            .map(|e| (e.tag.clone(), self.default_maps(&e.tag)))
            .collect();
        let maps_for = |tag: &str| {
            defaults
                .get(tag)
                .cloned()
                .unwrap_or_else(|| Maps::Names(vec![map.clone()]))
        };
        let owned = &self.edits.owned;
        let owns = |tag: &str, path: &str| owned.contains(&(tag.to_owned(), path.to_owned()));
        let changed = ::workspace::patches::journal(&mut list, &owns, &now, &reaches, &maps_for);
        if changed {
            self.patches_write(&id, &list)
                .map_err(|e| format!("writing the patches to {id}: {e}"))?;
        }
        for e in &now {
            for l in &e.set {
                self.edits.owned.insert((e.tag.clone(), l.path.clone()));
            }
        }
        Ok(Journalled { held: skipped.is_empty(), skipped })
    }

    /// The document's changes, and what a line cannot say of them (each
    /// named in the log once, as a notice: the change itself is done, and
    /// the command that made it is answered as done). A new tag document starts a new journal.
    fn doc_lines(&mut self) -> (Vec<TagEdit>, Vec<String>) {
        if self.edits.rev != self.tags.for_rev {
            self.edits.rev = self.tags.for_rev;
            self.edits.owned.clear();
            self.edits.base.clear();
            self.edits.earlier.clear();
            self.edits.last.clear();
        }
        let now = edit_lines::of_doc(&self.tags);
        for why in &now.skipped {
            if self.edits.said.insert(why.clone()) {
                self.notice(format!("not recorded as an edit line: {why}"));
            }
        }
        (now.edits, now.skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::{EditChoice, NewPackage, Tally, new_package, slug_of, tally};
    use crate::app::{Action, package_doc};

    #[test]
    fn a_new_name_says_its_id_and_a_taken_one_offers_the_package_and_a_free_id() {
        fn known(rows: &[(&str, &str, bool)]) -> Vec<(String, String, bool)> {
            rows.iter().map(|(i, n, l)| (i.to_string(), n.to_string(), *l)).collect()
        }
        assert_eq!(new_package("  ", &[]), NewPackage::Empty);
        assert_eq!(new_package("  ", &[]).refusal().as_deref(), Some("Enter a package name"));
        assert_eq!(new_package("My day", &[]), NewPackage::Free("my-day".into()));
        let taken = new_package("Review", &known(&[("review", "Review", true), ("review-2", "Other", true)]));
        assert_eq!(
            taken,
            NewPackage::Taken { id: "review".into(), name: "Review".into(), local: true, free: "review-3".into() }
        );
        assert_eq!(taken.refusal().as_deref(), Some("Package ID review already exists"));
        // Studio's own ids are taken though no listed package has them.
        assert!(matches!(new_package("Core", &[]), NewPackage::Taken { local: false, .. }));
        // Two long names that cap to the same id: the free one still fits.
        let long = format!("{}One", "1".repeat(40));
        let id = slug_of(&long);
        let NewPackage::Taken { free, .. } = new_package(&long, &known(&[(id.as_str(), "First", true)])) else {
            panic!("the capped id is taken");
        };
        assert!(free.len() <= 40 && free.ends_with("-2") && content::package::valid_slug(&free), "{free}");
    }

    #[test]
    fn a_create_that_fails_keeps_the_typed_name_and_says_why() {
        let t = crate::app::map_cards_tests::Temp::new("edit-target-dup");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        package_doc::new(&app.data_root(), "review", "Review").unwrap();
        app.edits.open_picker();
        app.dispatch(Action::ChooseEditTarget(EditChoice::New("Review".into())));
        let picker = app.edits.picker.as_ref().expect("the picker stays open");
        assert_eq!(picker.new_name, "Review");
        assert!(picker.error.as_deref().is_some_and(|e| e.contains("review")), "{picker:?}");
        assert!(picker.focus, "the name takes the keyboard again");

        app.dispatch(Action::ChooseEditTarget(EditChoice::NewAs("Review".into(), "review-2".into())));
        assert!(app.edits.picker.is_none());
        assert_eq!(app.edit_target().as_deref(), Some("review-2"));
    }

    #[test]
    fn a_name_becomes_a_package_id() {
        assert_eq!(slug_of("My Edits!"), "my-edits");
        assert_eq!(slug_of("  "), "my-edits");
        assert_eq!(slug_of("Pogo 2"), "pogo-2");
        assert!(content::package::valid_slug(&slug_of("A very long name ".repeat(10).as_str())));
    }

    /// Save counts what the receipt applies on the map, not the lines asked
    /// for: a line its guard skips (a flag field holding another value) is
    /// named with why, and a line the document did not write is not counted.
    #[test]
    fn the_tally_counts_what_the_receipt_applies() {
        use ::workspace::SetLine;
        use ::workspace::patches::{MapReceipt, Patch, Receipt, Skip};
        use content::package::Maps;
        let here = || Maps::Names(vec!["ascension".into()]);
        let line = |path: &str| SetLine::from_json(path, &serde_json::json!(1)).unwrap();
        let tag = "weap:invented\\rifle";
        let list = vec![
            Patch::set("p-0001", tag, here(), line("flags")),
            Patch::set("p-0002", tag, here(), line("speed")),
            Patch::set("p-0003", tag, here(), line("theirs")),
        ];
        let mut receipt = Receipt::default();
        receipt.maps.insert(
            "ascension".into(),
            MapReceipt {
                applies: vec!["p-0002".into(), "p-0003".into()],
                skips: vec![Skip { patch: "p-0001".into(), why: "was 4".into() }],
                lacks: Vec::new(),
            },
        );
        let owns = |_: &str, path: &str| path != "theirs";
        let t = tally(&list, &owns, &receipt, "Ascension");
        assert_eq!(t.applied, 1);
        assert_eq!(t.skipped.len(), 1, "{t:?}");
        assert!(t.skipped[0].starts_with("p-0001 (flags of ") && t.skipped[0].ends_with("was 4"), "{t:?}");
        // Off, or on no map of the receipt: not applied either.
        let mut off = list.clone();
        off[1].on = false;
        assert_eq!(tally(&off, &owns, &receipt, "ascension").applied, 0);
        let none = tally(&list, &owns, &receipt, "lockout");
        assert_eq!(none, Tally { applied: 0, skipped: none.skipped.clone() });
        assert_eq!(none.skipped.len(), 2);
    }
}
