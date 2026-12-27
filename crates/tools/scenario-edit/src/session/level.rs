//! The open map's level document (docs/tools/scenario-edit/level-document.md):
//! the placements as a package keeps them, and the map opened with them.
use content::level_doc::LevelDoc;

use super::*;

/// What a level document says in words of its own that a session has no
/// reader for, as the bytes to write: patches by guest address, and the
/// blocks that grew. Their readers are `workspace::level_scripts` and
/// `workspace::level_recordings`.
#[derive(Clone, Debug, Default)]
pub struct LevelWrites {
    /// [`LevelDoc::scripts`], as [`Session::set_script_changes`] takes it.
    pub scripts: Option<(Vec<(u32, Vec<u8>)>, Vec<crate::TagGrown>)>,
    /// [`LevelDoc::recordings`], as [`Session::set_recording_changes`] takes
    /// it.
    pub recordings: Option<(Vec<(u32, Vec<u8>)>, Vec<crate::TagGrown>)>,
}

impl Session {
    /// The open scenario as `level` makes it, to look up the names its
    /// scripts say. The session does not change.
    pub fn level_with(&self, level: &LevelDoc) -> Result<Scenario> {
        let mut with = self.scenario().ok_or(Error::Save("no map is open"))?.clone();
        with.load_level(level)?;
        Ok(with)
    }

    /// Say what the script tables' writes are in the level document
    /// ([`Scenario::keep_scripts`]), or that no document says them.
    pub fn keep_scripts(&mut self, said: std::result::Result<Option<content::level_doc::ScriptsDoc>, ()>) {
        let Some(doc) = &mut self.doc else { return };
        match said {
            Ok(scripts) => doc.scenario.keep_scripts(scripts),
            Err(()) => doc.scenario.scripts_unsaid(),
        }
    }

    /// Say what the recordings' writes are in the level document
    /// ([`Scenario::keep_recordings`]).
    pub fn keep_recordings(&mut self, said: Option<content::level_doc::RecordingsDoc>) {
        if let Some(doc) = &mut self.doc {
            doc.scenario.keep_recordings(said);
        }
    }

    /// The level document of the open map: none when it is the map's own
    /// level.
    pub fn level_doc(&mut self) -> Result<Option<LevelDoc>> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.level_doc(&doc.name)
    }

    /// Name a tag the open map does not hold and a package adds
    /// ([`Scenario::expect_tag`]).
    pub fn expect_tag(&mut self, group: map::FourCC, path: &str) -> Result<map::TagId> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        Ok(doc.scenario.expect_tag(group, path))
    }

    /// [`Self::expect_tag`] under an id a tag document has for it already
    /// ([`Scenario::expect_tag_as`]).
    pub fn expect_tag_as(&mut self, id: map::TagId, group: map::FourCC, path: &str) -> Result<bool> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        Ok(doc.scenario.expect_tag_as(id, group, path))
    }

    /// Say what builds the tags to come of the open map's play copies
    /// ([`Scenario::set_play_tags`]).
    pub fn set_play_tags(&mut self, tags: Option<crate::scenario::play_tags::PlayTags>) {
        if let Some(doc) = &mut self.doc {
            doc.scenario.set_play_tags(tags);
        }
    }

    /// Give the map just opened the level `level` says. It counts as
    /// saved, and undo stops at it. A document that does not fit the map
    /// is refused and the map stays as it opened.
    ///
    /// `writes` has all of the document that needs a reader. The level is
    /// the package's already, so a table that grew is taken with growth
    /// off.
    pub fn open_level(&mut self, level: &LevelDoc, writes: LevelWrites) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        if writes.scripts.is_some() != level.scripts.is_some() {
            return Err(Error::Save("the level's scripts are not compiled"));
        }
        if writes.recordings.is_some() != level.recordings.is_some() {
            return Err(Error::Save("the level's recordings are not read"));
        }
        let mut with = doc.scenario.clone();
        with.load_level(level)?;
        if let Some((patches, grown)) = writes.scripts {
            with.set_script_changes(patches, grown)?;
        }
        if let Some((patches, grown)) = writes.recordings {
            with.set_recording_changes(patches, grown)?;
        }
        doc.scenario = with;
        doc.saved = doc.scenario.changes();
        doc.saved_level = SavedLevel::of(&doc.scenario);
        self.refresh_markers();
        Ok(())
    }
}
