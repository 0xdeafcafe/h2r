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
//!
//! Without a target, edits to the map's tags go to the local package
//! `scratch` (`App::patch_package`), made on the first write and named in
//! the global bar all the same; nothing asks first. Saving an item (a
//! variant, a script, a voice line) with no target still asks for a package
//! in the picker, and the agent API answers `NO_TARGET` for those.
use std::collections::{BTreeMap, BTreeSet};

use ::workspace::TagEdit;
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
    /// The document's lines the package holds.
    pub lines: usize,
    /// What a line cannot say, so is in no package.
    pub skipped: Vec<String>,
}

enum HeldSave {
    Document(Action),
    Prompt,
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
    let in_base = |tag: &str, l: &::workspace::SetLine| {
        base.iter()
            .filter(|b| b.tag == tag)
            .flat_map(|b| b.set.iter())
            .any(|b| b.path == l.path && b.value == l.value)
    };
    now.iter()
        .filter_map(|e| {
            let set: Vec<_> = e.set.iter().filter(|l| !in_base(&e.tag, l)).cloned().collect();
            (!set.is_empty()).then(|| TagEdit { set, ..e.clone() })
        })
        .collect()
}

impl App {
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

    pub(super) fn hold_target_save(&mut self, action: Action) {
        self.edits.held_save = Some(HeldSave::Document(action));
        self.edits.open_picker();
        self.error(NO_TARGET);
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
                        HeldSave::Prompt => self.resolve(super::Answer::Save),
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
                self.edits.picker = Some(Picker { new_name: typed, error: Some(e.to_string()), focus: true });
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
            return Ok(Journalled { held: now.changed.is_empty(), lines: 0, skipped: now.skipped });
        }
        let (all, skipped) = self.doc_lines();
        let id = self.patch_package(None);
        if self.edits.for_pkg.as_deref() != Some(id.as_str()) {
            // Choosing a package changes only where later edits go: what
            // the document held until now is the earlier package's, and
            // nothing already in this one is the document's to take out.
            if self.edits.for_pkg.is_some() {
                self.edits.base = std::mem::take(&mut self.edits.last);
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
        let mut lines = 0;
        for e in &now {
            for l in &e.set {
                self.edits.owned.insert((e.tag.clone(), l.path.clone()));
                lines += 1;
            }
        }
        Ok(Journalled { held: skipped.is_empty(), lines, skipped })
    }

    /// The document's changes, and what a line cannot say of them (each
    /// named in the log once). A new tag document starts a new journal.
    fn doc_lines(&mut self) -> (Vec<TagEdit>, Vec<String>) {
        if self.edits.rev != self.tags.for_rev {
            self.edits.rev = self.tags.for_rev;
            self.edits.owned.clear();
            self.edits.base.clear();
            self.edits.last.clear();
        }
        let now = edit_lines::of_doc(&self.tags);
        for why in &now.skipped {
            if self.edits.said.insert(why.clone()) {
                self.error(format!("not recorded as an edit line: {why}"));
            }
        }
        (now.edits, now.skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::{EditChoice, NewPackage, new_package, slug_of};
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
}
