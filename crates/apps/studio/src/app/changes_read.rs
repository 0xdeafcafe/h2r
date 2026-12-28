//! What a package's page shows of it, read without the app: its changes over
//! the levels, what other packages set over them, and its past. The window
//! reads it on a thread ([`super::kept_read::Kept`]); an agent's call and
//! the browser read the same there and then.

use std::path::PathBuf;
use std::sync::Arc;

use ::workspace::journal::Change;
use ::workspace::patches::Patch;
use content::package::Item;

use super::changes_disc::{DiscView, against_disc};
use super::changes_rows::{PackageRows, rows_of};
use super::package_journal;
use super::package_stack::{Override, overrides};
use super::patch_store::over::Over;
use crate::App;

/// A package, and everything of the app reading it takes.
pub(super) struct Reading {
    data: PathBuf,
    package: String,
    /// The packages that are on, in the order they load.
    on: Vec<String>,
    /// The tree the patches are resolved over, once every level is read.
    #[cfg(feature = "native")]
    tree: Option<super::patch_store::over::TreeFrom>,
    /// The open map, which stands in for the tree.
    #[cfg(feature = "native")]
    open: Option<String>,
    #[cfg(not(feature = "native"))]
    over: Over,
}

/// What was read.
pub(super) struct Found {
    pub(super) list: Vec<Patch>,
    pub(super) rows: PackageRows,
    pub(super) over: Vec<Override>,
    pub(super) disc: Arc<Result<DiscView, String>>,
    /// The tree as it was made for this, for the next that asks.
    #[cfg(feature = "native")]
    pub(super) tree: Option<super::patch_store::over::Tree>,
}

impl Reading {
    pub(super) fn read(self) -> Found {
        let mut on = super::package_doc::read_patches_of(&self.data, &self.on);
        let read = super::package_doc::read_patches(&self.data, &self.package).map_err(|e| e.to_string());
        let list = read.as_deref().unwrap_or_default();
        #[cfg(feature = "native")]
        let tree = self.tree.and_then(super::patch_store::over::TreeFrom::make);
        #[cfg(feature = "native")]
        let over = match &tree {
            Some(tree) => tree.over(),
            None => Over { world: Arc::new(super::patch_store::over::open_world(self.open, list)), tree: None },
        };
        #[cfg(not(feature = "native"))]
        let over = self.over;
        let mut guard = over.guard();
        let view = over.view(&self.package, read.as_deref().map_err(Clone::clone), &mut guard);
        let rows = rows_of(view, &self.data);
        let disc = read.as_deref().map_err(Clone::clone).and_then(|list| {
            let items = items_of(&self.data, &self.package)?;
            Ok(against_disc(list, &items, &over.world, over.tree.is_some(), &mut *guard))
        });
        on.retain(|(_, list)| !list.is_empty());
        Found {
            over: overrides(&on),
            rows,
            disc: Arc::new(disc),
            #[cfg(feature = "native")]
            tree,
            list: read.unwrap_or_default(),
        }
    }
}

/// The items of package `pkg` as its manifest has them.
pub(super) fn items_of(data: &std::path::Path, pkg: &str) -> Result<Vec<Item>, String> {
    let dir = package_journal::dir_of(data, pkg)?;
    Ok(dir.and_then(|dir| super::changes::read_dir(&dir).1).map_or_else(Vec::new, |m| m.items))
}

/// The changes made to package `pkg`, the oldest first, and its items.
pub(super) fn past_of(data: &std::path::Path, pkg: &str) -> Result<(Vec<Change>, Vec<Item>), String> {
    let changes = match package_journal::dir_of(data, pkg)? {
        Some(dir) => ::workspace::journal::read(&dir)?.changes,
        None => Vec::new(),
    };
    Ok((changes, items_of(data, pkg)?))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What reading package `pkg` takes.
    pub(super) fn reading_of(&mut self, pkg: &str) -> Reading {
        let on = self.package_set().listed.iter().filter(|l| l.on && l.dir.is_some()).map(|l| l.id.clone()).collect();
        #[cfg(not(feature = "native"))]
        let over = {
            let list = self.patches_read(pkg).unwrap_or_default();
            self.patches_over(&list)
        };
        Reading {
            data: self.data_root(),
            package: pkg.to_owned(),
            on,
            #[cfg(feature = "native")]
            tree: self.tree_from(),
            #[cfg(feature = "native")]
            open: self.loaded_map().map(str::to_owned),
            #[cfg(not(feature = "native"))]
            over,
        }
    }
}
