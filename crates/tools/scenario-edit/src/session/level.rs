//! The open map's level document (docs/tools/scenario-edit/level-document.md):
//! the placements as a package keeps them, and the map opened with them.
use content::level_doc::LevelDoc;

use super::*;

impl Session {
    /// The level document of the open map's placements, names and volumes:
    /// none when they are the map's own.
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
    pub fn open_level(&mut self, level: &LevelDoc) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.load_level(level)?;
        doc.saved = doc.scenario.changes();
        self.refresh_markers();
        Ok(())
    }
}
