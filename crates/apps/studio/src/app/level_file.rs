//! The open level's document in a package
//! (docs/tools/scenario-edit/level-document.md, "In Studio"). Save writes
//! the level's placements, names and volumes as the package's `level` item,
//! `levels/<map>.level.toml`, and opening the map reads them back. The
//! paths' recipes lie beside it.
//!
//! A level has one home: the package its document was read from, or the
//! write target at its first save. A map takes one document
//! (`workspace`'s `level` builder), so another package's is named and not
//! shown.
use std::path::PathBuf;

use ::content::level_doc::{self, LevelDoc};
use ::content::package::{Kind, Maps};

use super::{App, package_doc, path_tool};

/// Where the open level is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelFile {
    /// The package that has its document.
    pub package: Option<String>,
    /// Why that document is not the level shown. Save leaves it alone.
    pub unread: Option<String>,
}

/// What a level save did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Did {
    Wrote,
    /// The level is the map's own again: the package no longer has one.
    TookOut,
}

impl App {
    /// Whether the open level's placements go to a package: Studio's do. A
    /// test's document that did not ask for it goes nowhere.
    pub fn level_goes_to_package(&self) -> bool {
        self.edits.uses_target()
    }

    /// What package saves hold, for the messages that name what they do
    /// not.
    pub fn package_holds(&self) -> &'static str {
        if self.level_goes_to_package() {
            "tag edits, placements and level geometry only"
        } else {
            "tag edits and level geometry only"
        }
    }

    /// The level documents the enabled local packages have for `map`, in
    /// load order: each one's package, and the document or why it does not
    /// read.
    fn level_docs(&self, map: &str) -> Vec<(String, Result<LevelDoc, String>)> {
        let data = self.data_root();
        let mut out = Vec::new();
        for pkg in self.stack_packages() {
            // A package that does not load is named by the packages list.
            let Ok((loaded, _)) = package_doc::loaded_local(&data, &pkg) else {
                continue;
            };
            for item in &loaded.package.manifest.items {
                if item.kind != Kind::Level || !item.maps.takes(map) {
                    continue;
                }
                let source = item.source.as_deref().unwrap_or_default();
                let doc = loaded
                    .files
                    .get(source)
                    .ok_or_else(|| format!("{source} is not in the package"))
                    .and_then(|b| std::str::from_utf8(b).map_err(|e| e.to_string()))
                    .and_then(LevelDoc::parse);
                out.push((pkg.clone(), doc));
            }
        }
        out
    }

    /// Give the map just opened the level its package has. What cannot be
    /// shown is said, and stays in its package as it is.
    pub(super) fn open_saved_level(&mut self) {
        self.level_file = LevelFile::default();
        if !self.level_goes_to_package() {
            return;
        }
        let Some(map) = self.session.map_name().map(str::to_owned) else {
            return;
        };
        let mut docs = self.level_docs(&map).into_iter();
        let Some((pkg, doc)) = docs.next() else {
            return;
        };
        let read = doc.and_then(|d| self.session.open_level(&d).map_err(|e| e.to_string()));
        match &read {
            Ok(()) => self.info(format!("{map}: the level saved in {pkg}")),
            Err(why) => self.notice(format!(
                "{map}: the level saved in {pkg} is not shown ({why}). Save leaves it as it is"
            )),
        }
        self.level_file = LevelFile {
            package: Some(pkg.clone()),
            unread: read.err(),
        };
        for (other, _) in docs {
            self.notice(format!(
                "{map}: {other} also has a level for it. A map takes one, so {pkg}'s is used"
            ));
        }
    }

    /// The recipe file of the open level's paths in its package.
    pub(super) fn level_paths_file(&self) -> Option<PathBuf> {
        let pkg = self.level_file.package.as_deref()?;
        let (_, dir) = package_doc::loaded_local(&self.data_root(), pkg).ok()?;
        let map = self.session.map_name()?.to_ascii_lowercase();
        Some(path_tool::paths_file_beside(&dir.join("levels").join(map)))
    }

    /// Save the open level's placements as a level document: in the package
    /// that has it, else in `target`. Answers what to say of it; none when
    /// there was nothing to write.
    pub(super) fn save_level(&mut self, target: &str) -> Result<Option<String>, String> {
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let doc = self.session.level_doc().map_err(|e| e.to_string())?;
        let home = self.level_file.package.clone();
        if doc.is_none() && home.is_none() {
            return Ok(None);
        }
        if home.is_none()
            && let Some((other, _)) = self.level_docs(&map).first()
        {
            return Err(format!(
                "the placements: {other} already has a level for {map}, which is not the one shown. Open {map} again to edit it"
            ));
        }
        let pkg = home.unwrap_or_else(|| target.to_owned());
        if let Some(why) = &self.level_file.unread {
            // The level shown is the map's own: with no edits there is
            // nothing to save, and the package keeps what it has.
            return match doc {
                None => Ok(None),
                Some(_) => Err(format!(
                    "the placements: {pkg} has a level for {map} that did not open ({why}), and saving would replace it. Take its level item out of {pkg} first"
                )),
            };
        }
        let did = if doc.is_some() {
            Did::Wrote
        } else {
            Did::TookOut
        };
        let text = doc.map(|d| d.to_toml()).transpose()?.unwrap_or_default();
        let data = self.data_root();
        if pkg == super::patch_store::SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let maps = Maps::Names(vec![map.clone()]);
        let changed = package_doc::put_item_file(
            &data,
            &pkg,
            Kind::Level,
            &level_doc::file(&map),
            maps,
            &text,
        )
        .map_err(|e| e.to_string())?;
        self.level_file.package = Some(pkg.clone());
        if changed {
            self.packages_changed();
        }
        let baked = self.paths_unsaved();
        let recipes = self.paths_now();
        if let Some(file) = self.level_paths_file() {
            if !self.paths_saved(&file, &recipes) {
                return Err(format!(
                    "the paths' recipes, which could not be written to {}",
                    file.display()
                ));
            }
            self.paths_landed(&recipes);
        }
        if did == Did::TookOut {
            self.level_file = LevelFile::default();
        }
        if !changed && baked {
            return Ok(Some(format!("saved {map}'s paths in {pkg}")));
        }
        Ok(changed.then(|| match did {
            Did::Wrote => format!("saved {map}'s placements in {pkg}"),
            Did::TookOut => {
                format!("{map}'s placements are the map's own again: took them out of {pkg}")
            }
        }))
    }
}

#[cfg(test)]
#[path = "level_file_tests.rs"]
mod tests;
