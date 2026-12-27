//! The mist over the open map (docs/tools/scenario-edit/mist-document.md):
//! changed as undo steps, and read from and written to a package's mist
//! document.
use content::mist_doc::{LevelMist, MistDoc};

use super::*;

impl Session {
    /// The mist over the open map, besides any it has itself.
    pub fn mist(&self) -> Option<&LevelMist> {
        self.doc.as_ref()?.scenario.mist()
    }

    /// The mist document of the open map: none with no mist.
    pub fn mist_doc(&self) -> Result<Option<MistDoc>> {
        let doc = self.doc.as_ref().ok_or(Error::Save("no map is open"))?;
        doc.scenario.mist_doc(&doc.name)
    }

    /// Lay what `mist` says over the map just opened. It counts as saved,
    /// and undo stops at it. A document that does not fit the map is refused
    /// and the map stays as it opened.
    pub fn open_mist(&mut self, mist: &MistDoc) -> Result<()> {
        let doc = self.doc.as_mut().ok_or(Error::Save("no map is open"))?;
        doc.scenario.load_mist(mist)?;
        doc.saved_mist = doc.scenario.mist().cloned();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Op;
    use crate::fixture::fixture;

    #[test]
    fn a_map_with_a_mist_is_unsaved_until_a_package_has_it() {
        let dir = std::env::temp_dir().join(format!("scenario-edit-mist-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("source.map");
        std::fs::write(&path, fixture()).unwrap();
        let mut ed = Session::new();
        ed.build_scenes = false;
        ed.open(MapSource::file(&path)).unwrap();
        assert!(ed.mist().is_none() && ed.mist_doc().unwrap().is_none());
        let mist = LevelMist {
            height: 1.0,
            colour: [0.5; 3],
            thickest: 0.5,
            sight: 10.0,
            deep: 2.0,
            sheets: None,
        };
        ed.apply(Command {
            label: "Mist".into(),
            ops: vec![Op::Mist(Some(mist.clone()))],
            merge: None,
        })
        .unwrap();
        assert!(ed.is_dirty());
        let doc = ed.mist_doc().unwrap().unwrap();
        ed.mark_saved();
        assert!(!ed.is_dirty());
        assert!(ed.undo());
        assert!(ed.is_dirty(), "the package still has it");

        ed.open(MapSource::file(&path)).unwrap();
        assert_eq!(ed.mist(), None);
        ed.open_mist(&doc).unwrap();
        assert_eq!(ed.mist(), Some(&mist));
        assert!(!ed.is_dirty() && !ed.undo(), "undo stops at the level as it opened");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
