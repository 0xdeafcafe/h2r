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
