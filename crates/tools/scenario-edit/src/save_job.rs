//! A save of the open map that any thread can write: the map as it was
//! when the save was asked for ([`Session::file_save`],
//! [`Session::package_save`]), written by
//! [`SaveJob::write`] and counted as saved by [`Session::landed`]. Edits
//! made while it is written stay unsaved (docs/apps/studio/loading.md,
//! "Saves").
//!
//! [`Session::file_save`]: crate::Session::file_save
//! [`Session::package_save`]: crate::Session::package_save
//! [`Session::landed`]: crate::Session::landed
use std::path::PathBuf;

use crate::package::{self, SavedPackage};
use crate::save::{self, MapSource};
use crate::scenario::Scenario;
use crate::{Error, Result};

/// Where a save goes.
pub(crate) enum SaveTo {
    /// The whole map to a file, never its source.
    File(PathBuf),
    /// The map patch of package `dir` under `maps`, its other contents
    /// kept.
    Package { maps: PathBuf, dir: String, map: String, derived: bool },
}

/// One save, ready to write.
pub struct SaveJob {
    /// The open map's revision when it was asked for.
    pub(crate) rev: u64,
    pub(crate) source: MapSource,
    pub(crate) scenario: Scenario,
    pub(crate) to: SaveTo,
}

/// What a [`SaveJob`] wrote.
#[derive(Clone, Debug)]
pub enum Saved {
    /// The file's length.
    File(u64),
    Package(SavedPackage),
}

impl Saved {
    /// The bytes written: the file's, or the map patch's.
    pub fn bytes(&self) -> u64 {
        match self {
            Saved::File(n) => *n,
            Saved::Package(p) => p.patch_len as u64,
        }
    }
}

impl SaveJob {
    /// What it writes, for a writer that has the map's bytes and not this
    /// document (`save::carry`): Studio in the browser hands it to the
    /// page's disc worker, and counts it with [`Session::landed`] once the
    /// copy is written.
    ///
    /// [`Session::landed`]: crate::Session::landed
    pub fn carried(&self) -> Result<Vec<u8>> {
        save::carry::carry(&self.scenario)
    }

    /// Write it. Reads the source and writes the destination; touches no
    /// session.
    pub fn write(&self) -> Result<Saved> {
        match &self.to {
            SaveTo::File(path) => save::save_as(&self.source, &self.scenario, path).map(Saved::File),
            SaveTo::Package { maps, dir, map, derived } => {
                let existing = package::packages_for(maps, map)
                    .into_iter()
                    .find(|p| p.dir_name() == dir)
                    .filter(|p| p.manifest.variants.is_empty())
                    .ok_or_else(|| Error::Package(format!("no writable package {dir} in {}", maps.display())))?;
                package::rewrite_package(maps, map, &self.source, &self.scenario, &existing, *derived)
                    .map(Saved::Package)
            }
        }
    }
}
