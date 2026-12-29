//! Studio's side of a package's journal (docs/tools/workspace/package-journal.md):
//! who writes, the change each package write appends, and reading, renaming
//! and reverting a change. The format, the rows and the revert's plan are
//! `workspace::journal`; the writes are `App::patches_write_as` (a Save's
//! patches) and `package_doc`'s: its item saves (`put_source`,
//! `put_item_file`) and its manifest edits (`Wrote`). A file that is brought
//! in and a new tag are written by others, and recorded by [`Added`].
//!
//! The author is the window's owner unless the call came in on the socket:
//! `Api::take` runs a socket call inside [`as_by`] with the caller's name.
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use ::workspace::journal::{self, Change, Note, Row};
use ::workspace::patches::Patch;
use content::package::{MANIFEST_FILE, Manifest};
use hostfs::{self as fs, PathExt};
use serde::Serialize;

use super::package_doc;
use super::patch_store::SCRATCH;
#[cfg(feature = "native")]
use super::tag_changes::SaveReceipt;
use crate::App;

thread_local! {
    static BY: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST: RefCell<Option<ChangeRef>> = const { RefCell::new(None) };
}

/// Who a package write made now is by: `owner`, or the socket caller
/// [`as_by`] names.
pub fn by() -> String {
    BY.with(|b| b.borrow().clone()).unwrap_or_else(|| journal::OWNER.to_owned())
}

/// Run `f` with package writes made by `who`.
#[cfg(feature = "native")]
pub(crate) fn as_by<R>(who: &str, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let old = self.0.take();
            BY.with(|b| *b.borrow_mut() = old);
        }
    }
    let _restore = Restore(BY.with(|b| b.borrow_mut().replace(who.to_owned())));
    f()
}

/// A change by its package and id, with its name: what a Save's reply and
/// receipt name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangeRef {
    pub package: String,
    pub id: String,
    pub name: String,
}

impl ChangeRef {
    pub(crate) fn new(package: &str, change: &Change) -> Self {
        Self { package: package.to_owned(), id: change.id.clone(), name: change.name.clone() }
    }
}

/// The change the last package write recorded on this thread.
pub fn last_change() -> Option<ChangeRef> {
    LAST.with(|l| l.borrow().clone())
}

/// Append `rows` to package folder `dir`'s journal as one change by
/// [`by`], now; the change is the last one ([`last_change`]).
pub(crate) fn record(pkg: &str, dir: &Path, note: Note, rows: Vec<Row>) -> Result<Option<Change>, String> {
    let c = journal::record(dir, &by(), &journal::now(), note, rows)
        .map_err(|e| format!("{pkg} was written, but its journal was not: {e}"))?;
    if let Some(c) = &c {
        LAST.with(|l| {
            *l.borrow_mut() = Some(ChangeRef::new(pkg, c))
        });
    }
    Ok(c)
}

/// What a write that goes file by file on its own puts into a package, for
/// its journal: the items that are new after it, with their files. It holds
/// the manifest as it was.
pub(crate) struct Added(Manifest);

impl Added {
    /// What the package in `dir` is before the write.
    pub(crate) fn before(dir: &Path) -> Result<Self, String> {
        manifest_in(dir).map(Self)
    }

    /// Records the write as one change of package `pkg`.
    pub(crate) fn record(self, pkg: &str, dir: &Path) -> Result<(), String> {
        let not = |e: String| format!("{pkg} was written, but its journal was not: {e}");
        let now = manifest_in(dir).map_err(not)?;
        let files = |m: &Manifest| -> BTreeSet<String> { m.items.iter().flat_map(|i| i.source.iter().chain(&i.inputs)).cloned().collect() };
        let mut rows = Vec::new();
        for file in files(&now).difference(&files(&self.0)) {
            if let Ok(bytes) = fs::read(dir.join(file)) {
                rows.extend(journal::file_row(dir, file, None, None, Some(&bytes)).map_err(not)?);
            }
        }
        rows.extend(journal::diff_manifest(&self.0, &now).map_err(not)?);
        record(pkg, dir, Note::default(), rows).map(drop)
    }
}

fn manifest_in(dir: &Path) -> Result<Manifest, String> {
    let file = dir.join(MANIFEST_FILE);
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Manifest::from_toml(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// The folder of local package `pkg`; `None` for `scratch` before it is
/// made.
#[track_caller]
pub(crate) fn dir_of(data: &Path, pkg: &str) -> Result<Option<PathBuf>, String> {
    // Its folder is made with its name, so the others need not be asked.
    if pkg == SCRATCH && !data.join(::workspace::PACKAGES_DIR).join(SCRATCH).fs_exists() {
        return Ok(None);
    }
    package_doc::local_dir(data, pkg).map(Some).map_err(|e| e.to_string())
}

#[cfg(feature = "native")]
fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

impl App {
    /// Package `pkg`'s journal, oldest change first; none for a package
    /// with no journal.
    pub fn change_list(&self, pkg: &str) -> Result<Vec<Change>, String> {
        match dir_of(&self.data_root(), pkg)? {
            Some(dir) => journal::read(&dir).map(|j| j.changes),
            None => Ok(Vec::new()),
        }
    }

    /// Change `id` of package `pkg`.
    pub fn change_read(&self, pkg: &str, id: &str) -> Result<Change, String> {
        self.change_list(pkg)?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| format!("{pkg} has no change {id:?}"))
    }

    /// Give change `id` of package `pkg` the name `name`.
    pub fn change_rename(&mut self, pkg: &str, id: &str, name: &str) -> Result<Change, String> {
        let dir = dir_of(&self.data_root(), pkg)?.ok_or_else(|| format!("{pkg} has no change {id:?}"))?;
        let c = journal::rename(&dir, id, name)?;
        self.packages_changed();
        Ok(c)
    }

    /// Revert change `id` of package `pkg`: each row's before value goes
    /// back, as a new change (`Reverted "…"`) that names it. Refused, with
    /// why, when a later change wrote a place it wrote.
    pub fn change_revert(&mut self, pkg: &str, id: &str) -> Result<Change, String> {
        self.change_revert_as(pkg, id, None, false)
    }

    /// Reverts changes `ids` of package `pkg`, the last of them first, each
    /// as a change called `name`. `ids` are then those, so that this again is
    /// redo. One that is refused leaves the package as it was, and `ids` the
    /// changes that made it so. A later change that was reverted since is in
    /// no one's way ([`journal::standing`]). The mix that owns these changes
    /// restores its audition takes once the package is back.
    pub(super) fn changes_revert(&mut self, pkg: &str, ids: &mut Vec<String>, name: &str) -> Result<(), String> {
        let mut made = Vec::new();
        for (at, id) in ids.iter().enumerate().rev() {
            match self.change_revert_as(pkg, id, Some(name), true) {
                Ok(change) => made.push((at, change.id)),
                Err(why) => {
                    for (at, id) in made.into_iter().rev() {
                        let again = self.change_revert_as(pkg, &id, None, true);
                        ids[at] = again.map_err(|e| format!("{why}. Could not put {pkg} back as it was: {e}"))?.id;
                    }
                    return Err(why);
                }
            }
        }
        *ids = made.into_iter().map(|(_, id)| id).collect();
        Ok(())
    }

    /// [`Self::change_revert`], or as a step of Undo called `name`
    /// ([`Self::changes_revert`]).
    fn change_revert_as(&mut self, pkg: &str, id: &str, name: Option<&str>, keep_audition: bool) -> Result<Change, String> {
        let data = self.data_root();
        let dir = dir_of(&data, pkg)?.ok_or_else(|| format!("{pkg} has no change {id:?}"))?;
        let mut j = journal::read(&dir)?;
        if name.is_some() {
            j = journal::standing(&j, id);
        }
        let list = self.patches_read(pkg)?;
        let sha = |f: &str| fs::read(dir.join(f)).ok().map(|b| content_hash::Sha256::of(&b).to_string());
        let plan = journal::plan_revert(&j, id, &list, &sha)?;
        // Read and checked before anything is written.
        let manifest = if plan.manifest.is_empty() {
            None
        } else {
            let held = package_doc::manifest_of(&data, pkg).map_err(|e| e.to_string())?;
            Some(journal::undo_manifest(id, &plan.manifest, &held)?)
        };
        let gave = self.packages_gave();
        let mut undo = Vec::new();
        for f in &plan.files {
            let bytes = f.sha.as_deref().map(|s| journal::blob(&dir, s)).transpose()?;
            undo.push((f, bytes));
        }
        if !undo.is_empty() || manifest.is_some() {
            // At once: a file or an item may name another that comes back.
            package_doc::restore(&data, pkg, &undo, manifest.as_ref().map(|(m, _)| m)).map_err(|e| e.to_string())?;
        }
        let note = Note { name: Some(name.map_or_else(|| plan.name.clone(), str::to_owned)), reverts: Some(id.to_owned()), ..Note::default() };
        let mut files: Vec<Row> = plan.files.iter().map(|f| f.row.clone()).collect();
        files.extend(manifest.into_iter().flat_map(|(_, rows)| rows));
        let before = journal::read(&dir)?.changes.len();
        let names: Vec<String> = plan.files.iter().map(|f| f.file.clone()).collect();
        match plan.patches {
            Some(list) => {
                self.patches_write_as(pkg, &list, note, files)?;
            }
            None => {
                record(pkg, &dir, note, files)?;
                self.packages_changed();
            }
        }
        if keep_audition {
            self.note_sound_files_back(pkg, &names)?;
        } else {
            self.sound_files_back(pkg, &names)?;
        }
        self.cinematic_files_back(pkg, &names);
        self.follow_packages(gave, name.unwrap_or(&plan.name));
        let after = journal::read(&dir)?;
        after
            .changes
            .get(before)
            .cloned()
            .ok_or_else(|| format!("reverting {id} wrote nothing: what it changed is already back"))
    }

    /// Move the Saved lines of tag `tag` from package `from` to package
    /// `to`: copied and verified as [`App::copy_changes`] does, then taken
    /// out of `from`. Each package's journal records its side
    /// (`Moved 3 rows from Unsorted`, `Moved 3 rows to reach-br`).
    #[cfg(feature = "native")]
    pub fn move_changes(&mut self, tag: &str, from: &str, to: &str) -> Result<SaveReceipt, String> {
        let receipt = self.copy_changes_as(tag, from, to, |n| Note {
            name: Some(format!("Moved {} from {}", plural(n, "row"), super::patch_store::package_label(from))),
            moved_from: Some(from.to_owned()),
            ..Note::default()
        })?;
        if !receipt.clean() {
            return Ok(receipt);
        }
        let before = self.patches_read(from)?;
        let mut list = before.clone();
        list.retain(|p| !(p.tag == tag && p.on));
        let n = journal::diff_patches(&before, &list).len();
        let note = Note {
            name: Some(format!("Moved {} to {}", plural(n, "row"), super::patch_store::package_label(to))),
            moved_to: Some(to.to_owned()),
            ..Note::default()
        };
        self.patches_write_as(from, &list, note, Vec::new())?;
        Ok(receipt)
    }
}

/// The rows writing `after` over `before` records: what a move names.
pub(crate) fn rows_between(before: &[Patch], after: &[Patch]) -> usize {
    journal::diff_patches(before, after).len()
}
