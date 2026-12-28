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
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use crate::package::{self, SavedPackage};
use crate::save::{self, MapSource};
use crate::scenario::Scenario;
use crate::{Error, RawPatch, Result};

/// Where a save goes.
pub(crate) enum SaveTo {
    /// The whole map to a file, never its source.
    File(PathBuf),
    /// The map patch of package `dir` under `maps`, its other contents
    /// kept.
    Package { maps: PathBuf, dir: String, map: String, derived: bool },
}

/// Finishes the bytes of a map a save wrote: a build over them, which adds
/// what a map writer cannot ([`SaveJob::with_finish`]).
pub type Finish = dyn Fn(Vec<u8>) -> std::result::Result<Vec<u8>, String> + Send + Sync;

/// One save, ready to write.
pub struct SaveJob {
    /// The open map's revision when it was asked for.
    pub(crate) rev: u64,
    pub(crate) source: MapSource,
    pub(crate) scenario: Scenario,
    /// See [`Self::with_mouths`].
    pub(crate) mouths: Vec<RawPatch>,
    /// See [`Self::with_finish`].
    pub(crate) finish: Option<Arc<Finish>>,
    /// See [`Self::with_plants`].
    pub(crate) plants: bool,
    /// What a build adds, as it was when the save was asked for
    /// ([`crate::Session::set_added`]).
    pub(crate) added: u64,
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
    /// The same save with `mouths` written over the map's own mouth curves:
    /// for a copy of a map whose package has them. They are no edit of the
    /// map, so [`Session::landed`] does not count them.
    ///
    /// [`Session::landed`]: crate::Session::landed
    #[must_use]
    pub fn with_mouths(self, mouths: Vec<RawPatch>) -> Self {
        Self { mouths, ..self }
    }

    /// The same save with `finish` run over the map's bytes before they are
    /// written. The map is written without what it cannot hold
    /// (`Scenario::playable`), and `finish` puts all of that in: the caller
    /// has checked that it does.
    #[must_use]
    pub fn with_finish(mut self, finish: Arc<Finish>) -> Self {
        // What a play copy would have built in, the writer of a kept map
        // does not: it leaves those out too.
        self.scenario.set_play_tags(None);
        Self { finish: Some(finish), ..self }
    }

    /// The same save, which writes the plants laid on the level too: its
    /// [`Self::with_finish`] lays them. A map's writer alone does not, so
    /// [`Session::landed`] leaves them unsaved without this.
    ///
    /// [`Session::landed`]: crate::Session::landed
    #[must_use]
    pub fn with_plants(self) -> Self {
        Self { plants: true, ..self }
    }

    /// Whether it writes the plants ([`Self::with_plants`]).
    pub fn has_plants(&self) -> bool {
        self.plants
    }

    /// The map as it was asked to be saved.
    pub fn level(&self) -> &Scenario {
        &self.scenario
    }

    /// The map to write.
    fn scenario(&self) -> Result<Cow<'_, Scenario>> {
        let level = match &self.finish {
            Some(_) => self.scenario.playable()?.map_or(Cow::Borrowed(&self.scenario), Cow::Owned),
            None => Cow::Borrowed(&self.scenario),
        };
        if self.mouths.is_empty() {
            return Ok(level);
        }
        let mut with = level.into_owned();
        let mut sounds = with.sound_changes().clone();
        sounds.raw_patches.extend(self.mouths.iter().cloned());
        with.set_sound_changes(sounds)?;
        Ok(Cow::Owned(with))
    }

    /// What it writes, for a writer that has the map's bytes and not this
    /// document (`save::carry`): Studio in the browser hands it to the
    /// page's disc worker, and counts it with [`Session::landed`] once the
    /// copy is written.
    ///
    /// [`Session::landed`]: crate::Session::landed
    pub fn carried(&self) -> Result<Vec<u8>> {
        if self.finish.is_some() {
            return Err(Error::Refused("the page writes a map without a build, and this one has tags for a build to add"));
        }
        let scenario = self.scenario()?;
        save::carry::carry(&scenario)
    }

    /// Write it. Reads the source and writes the destination; touches no
    /// session.
    pub fn write(&self) -> Result<Saved> {
        let scenario = self.scenario()?;
        match &self.to {
            SaveTo::File(path) => match &self.finish {
                None => save::save_as(&self.source, &scenario, path).map(Saved::File),
                Some(finish) => {
                    save::refuse_source(&self.source, &[path])?;
                    let bytes = package::finished_bytes(&self.source, &scenario, Some(&**finish))?;
                    content::store::write_atomic(path, &bytes)
                        .map_err(|e| Error::Package(format!("{}: {e}", path.display())))?;
                    Ok(Saved::File(bytes.len() as u64))
                }
            },
            SaveTo::Package { maps, dir, map, derived } => {
                let existing = package::packages_for(maps, map)
                    .into_iter()
                    .find(|p| p.dir_name() == dir)
                    .filter(|p| p.manifest.variants.is_empty())
                    .ok_or_else(|| Error::Package(format!("no writable package {dir} in {}", maps.display())))?;
                package::rewrite_package(maps, map, &self.source, &scenario, &existing, *derived, self.finish.as_deref())
                    .map(Saved::Package)
            }
        }
    }
}
