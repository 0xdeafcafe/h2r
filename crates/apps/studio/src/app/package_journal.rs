//! Studio's side of a package's journal (docs/tools/workspace/package-journal.md):
//! who writes, the change each package write appends, and reading, renaming
//! and reverting a change. The format, the rows and the revert's plan are
//! `workspace::journal`; the writes are `App::patches_write_as` (a Save's
//! patches) and `package_doc`'s: its item saves (`put_source`,
//! `put_item_file`) and its manifest edits (`Wrote`).
//!
//! The author is the window's owner unless the call came in on the socket:
//! `Api::take` runs a socket call inside [`as_by`] with the caller's name.
#[cfg(feature = "native")]
use std::cell::RefCell;
#[cfg(feature = "native")]
use std::path::{Path, PathBuf};

#[cfg(feature = "native")]
use ::workspace::journal::{self, Change, Note, Row};
#[cfg(feature = "native")]
use ::workspace::patches::Patch;
use serde::Serialize;

#[cfg(feature = "native")]
use super::package_doc;
#[cfg(feature = "native")]
use super::patch_store::SCRATCH;
#[cfg(feature = "native")]
use super::tag_changes::SaveReceipt;
#[cfg(feature = "native")]
use crate::App;

#[cfg(feature = "native")]
thread_local! {
    static BY: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAST: RefCell<Option<ChangeRef>> = const { RefCell::new(None) };
}

/// Who a package write made now is by: `owner`, or the socket caller
/// [`as_by`] names.
#[cfg(feature = "native")]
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

#[cfg(feature = "native")]
impl ChangeRef {
    pub(crate) fn new(package: &str, change: &Change) -> Self {
        Self { package: package.to_owned(), id: change.id.clone(), name: change.name.clone() }
    }
}

/// The change the last package write recorded on this thread.
#[cfg(feature = "native")]
pub fn last_change() -> Option<ChangeRef> {
    LAST.with(|l| l.borrow().clone())
}

/// Append `rows` to package folder `dir`'s journal as one change by
/// [`by`], now; the change is the last one ([`last_change`]).
#[cfg(feature = "native")]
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

/// The folder of local package `pkg`; `None` for `scratch` before it is
/// made.
#[cfg(feature = "native")]
pub(crate) fn dir_of(data: &Path, pkg: &str) -> Result<Option<PathBuf>, String> {
    match package_doc::local_dir(data, pkg) {
        Ok(d) => Ok(Some(d)),
        Err(_) if pkg == SCRATCH && !data.join(::workspace::PACKAGES_DIR).join(SCRATCH).exists() => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(feature = "native")]
fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

#[cfg(feature = "native")]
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
        let data = self.data_root();
        let dir = dir_of(&data, pkg)?.ok_or_else(|| format!("{pkg} has no change {id:?}"))?;
        let j = journal::read(&dir)?;
        let list = self.patches_read(pkg)?;
        let sha = |f: &str| std::fs::read(dir.join(f)).ok().map(|b| content_hash::Sha256::of(&b).to_string());
        let plan = journal::plan_revert(&j, id, &list, &sha)?;
        // Read and checked before anything is written.
        let manifest = if plan.manifest.is_empty() {
            None
        } else {
            let held = package_doc::manifest_of(&data, pkg).map_err(|e| e.to_string())?;
            Some(journal::undo_manifest(id, &plan.manifest, &held)?)
        };
        let mut undo = Vec::new();
        for f in &plan.files {
            let bytes = f.sha.as_deref().map(|s| journal::blob(&dir, s)).transpose()?;
            undo.push((f, bytes));
        }
        // The manifest goes back between the files that come back, which its
        // items may name, and the files that go, which none may name.
        let (back, gone): (Vec<_>, Vec<_>) = undo.into_iter().partition(|(_, bytes)| bytes.is_some());
        let restore = |files: Vec<(&journal::FileUndo, Option<Vec<u8>>)>| {
            files.into_iter().try_for_each(|(f, bytes)| {
                package_doc::restore_file(&data, pkg, &f.file, f.item.as_ref(), bytes.as_deref()).map_err(|e| e.to_string())
            })
        };
        restore(back)?;
        if let Some((manifest, _)) = &manifest {
            package_doc::restore_manifest(&data, pkg, manifest).map_err(|e| e.to_string())?;
        }
        restore(gone)?;
        let note = Note { name: Some(plan.name.clone()), reverts: Some(id.to_owned()), ..Note::default() };
        let mut files: Vec<Row> = plan.files.iter().map(|f| f.row.clone()).collect();
        files.extend(manifest.into_iter().flat_map(|(_, rows)| rows));
        let before = journal::read(&dir)?.changes.len();
        match plan.patches {
            Some(list) => {
                self.patches_write_as(pkg, &list, note, files)?;
            }
            None => {
                record(pkg, &dir, note, files)?;
                self.packages_changed();
            }
        }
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
#[cfg(feature = "native")]
pub(crate) fn rows_between(before: &[Patch], after: &[Patch]) -> usize {
    journal::diff_patches(before, after).len()
}
