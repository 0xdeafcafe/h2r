//! The working package: the local package saves go to, its picker, and a
//! new one made from a typed name (docs/apps/studio/frame.md, "Saves to").
//! What a save writes there is `app::edit_target`'s for the tags and each
//! document's own.

use std::path::PathBuf;
use std::sync::Mutex;

use content::package::ALWAYS_ON;
use timeline::host_clock::Instant;

use super::package_doc;
use super::package_set::STAMP_EVERY;
use super::patch_store::{SCRATCH, package_label};
use super::slug::slug_of;
use crate::App;

/// The edit target read last: when, of which data root, and what it was.
pub(crate) type Seen = Mutex<Option<(Instant, PathBuf, Option<String>)>>;

/// The answer to the package picker (the bar's **New package...**).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditChoice {
    /// An existing local package.
    Existing(String),
    /// A new package of this display name, its id made from it ([`slug_of`]).
    New(String),
    /// A new package of this display name (0) and id (1): the picker's
    /// free id when the name's own is taken ([`NewPackage::Taken`]).
    NewAs(String, String),
    /// Close the picker, the working package as it was.
    Cancel,
}

/// The package picker while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picker {
    /// Search stays independent of the name of a package being made.
    pub find: String,
    /// The name typed for **New package...**: kept when Create fails.
    pub new_name: String,
    pub selected: Option<String>,
    /// With no search hits there is no selection until New package is pressed.
    pub creating: bool,
    /// Inline validation starts on leaving the name or trying to submit.
    pub checked_name: bool,
    /// Why the last choice did not set the target, said under the name
    /// until the name changes.
    pub error: Option<String>,
    /// The name field takes the keyboard on the picker's next frame.
    pub focus: bool,
}

impl Picker {
    /// Open the picker in `slot`, its name field taking the keyboard.
    pub fn open(slot: &mut Option<Picker>) {
        slot.get_or_insert_with(|| Picker { focus: true, creating: true, ..Picker::default() });
    }

    pub(crate) fn refusal(&self, app: &App) -> Option<String> {
        if self.creating {
            new_package(&self.new_name, &app.known_packages()).refusal()
        } else {
            self.selected.is_none().then(|| "Choose a package or make one".to_owned())
        }
    }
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

impl App {
    /// The edit target: a local package. The bar draws it every frame, and
    /// reading it loads every package's manifest, so it is read at most once
    /// a second (as the package set is, `package_set::STAMP_EVERY`) and
    /// again at once after Studio writes packages (`packages_changed`).
    pub fn edit_target(&self) -> Option<String> {
        let root = self.data_root();
        let mut seen = self.edit_target_seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, of, target)) = seen.as_ref()
            && *of == root
            && at.elapsed() < STAMP_EVERY
        {
            return target.clone();
        }
        let target = package_doc::target(&root);
        *seen = Some((Instant::now(), root, target.clone()));
        target
    }

    /// The next [`Self::edit_target`] reads it again.
    pub(in crate::app) fn forget_edit_target(&self) {
        *self.edit_target_seen.lock().unwrap_or_else(|e| e.into_inner()) = None;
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

    /// [`super::Action::ChooseEditTarget`].
    pub(in crate::app) fn choose_edit_target(&mut self, choice: EditChoice) {
        let data = self.data_root();
        // A failed Create keeps the name as typed, and says why under it.
        let typed = match &choice {
            EditChoice::New(name) | EditChoice::NewAs(name, _) => name.clone(),
            _ => String::new(),
        };
        let picked = match choice {
            EditChoice::Cancel => {
                self.edits.picker = None;
                return;
            }
            EditChoice::Existing(id) => Ok(id),
            EditChoice::New(name) => {
                let id = slug_of(&name);
                package_doc::new(&data, &id, name.trim()).map(|_| id)
            }
            EditChoice::NewAs(name, id) => package_doc::new(&data, &id, name.trim()).map(|_| id),
        };
        // Unsorted is where saves go with no package chosen.
        let named = |id: &str| (id != SCRATCH).then(|| id.to_owned());
        let set = picked.and_then(|id| package_doc::edit_target(&data, named(&id).as_deref(), id == SCRATCH).map(|_| id));
        match set {
            Ok(id) => {
                self.packages_changed();
                self.edits.picker = None;
                self.info(format!("edits go to {}", package_label(&id)));
                self.sync_edit_lines();
            }
            Err(e) => {
                self.edits.picker = Some(Picker { new_name: typed, error: Some(e.to_string()), focus: true, creating: true, ..Picker::default() });
                self.error(e.to_string());
            }
        }
    }
}
